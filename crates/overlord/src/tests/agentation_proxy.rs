//! `/agentation/{project}/…`: who reaches the agentation-mcp server through the panel's proxy, what of their request it
//! sees, what of its answer they get back, and the notice the main session gets for a batch of annotations.

use crate::tests::api_support;

use std::sync::{Arc, Mutex};

use api_support::{As, Fixture, KEY, T0, app, send_with, sign_in};
use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse as _, Response};

use crate::agentation::{Agentation, NOTICE_DELAY};
use crate::store::stored::store_value;

/// One request the fake agentation-mcp server got: method, path and query, headers.
#[derive(Debug, Clone)]
struct Seen {
    method: Method,
    uri: String,
    headers: Vec<(String, String)>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find_map(|(n, v)| (n == name).then_some(v.as_str()))
    }
}

/// A fake agentation-mcp server on 127.0.0.1: it records every request and answers a session, an annotation and an
/// events stream, each with headers the proxy must not carry back.
async fn fake_upstream() -> (String, Arc<Mutex<Vec<Seen>>>) {
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let recorded = Arc::clone(&seen);
    let router = Router::new().fallback(move |req: Request| {
        let recorded = Arc::clone(&recorded);
        async move {
            recorded.lock().unwrap().push(Seen {
                method: req.method().clone(),
                uri: req.uri().to_string(),
                headers: req
                    .headers()
                    .iter()
                    .map(|(n, v)| (n.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
                    .collect(),
            });
            let path = req.uri().path().to_owned();
            let (status, content_type, body) = if path.ends_with("/events") {
                (
                    StatusCode::OK,
                    "text/event-stream",
                    "data: {\"type\":\"ping\"}\n\n",
                )
            } else if path.ends_with("/annotations") {
                (StatusCode::CREATED, "application/json", "{\"id\":\"a1\"}")
            } else {
                (
                    StatusCode::CREATED,
                    "application/json",
                    "{\"id\":\"s1\",\"url\":\"overlord://lens/l1\"}",
                )
            };
            let mut response: Response = (status, body).into_response();
            let headers = response.headers_mut();
            headers.insert("content-type", content_type.parse().unwrap());
            headers.insert("cache-control", "no-cache".parse().unwrap());
            headers.insert("set-cookie", "upstream=1".parse().unwrap());
            headers.insert("access-control-allow-origin", "*".parse().unwrap());
            response
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, seen)
}

struct Rig {
    fixture: Fixture,
    app: Router,
    seen: Arc<Mutex<Vec<Seen>>>,
}

/// The API with the web app at `ORIGIN`, the proxy pointed at a fake upstream, `panel.section.agentation` as `flag`.
async fn rig(flag: &str) -> Rig {
    let fixture = Fixture::new();
    let (url, seen) = fake_upstream().await;
    store_value(
        &fixture.open_db(),
        KEY,
        "panel.section.agentation",
        flag,
        T0,
    )
    .unwrap();
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web());
    deps.agentation = Arc::new(Agentation::new(&url));
    Rig {
        fixture,
        app: app(deps),
        seen,
    }
}

/// The proxy's base path for the test workspace: its key percent-encoded, as the panel builds it.
fn base() -> String {
    format!("/agentation/{}", KEY.replace('/', "%2F"))
}

/// The notices the main session (`Lead`) got: the follow-up prompts the fake host recorded for it.
fn notices_to_lead(fixture: &Fixture) -> Vec<String> {
    fixture
        .rpc
        .calls()
        .into_iter()
        .filter(|c| c[0] == "prompt" && c[1] == "Lead")
        .map(|c| c[2].as_str().unwrap_or("").to_owned())
        .collect()
}

#[tokio::test]
async fn the_flag_off_answers_404_naming_it_and_on_proxies_upstreams_answer() {
    let off = rig("off").await;
    let res = send_with(
        &off.app,
        Method::POST,
        &format!("{}/sessions", base()),
        &As::Bearer,
        Some("{\"url\":\"overlord://lens/l1\"}"),
        &[("content-type", "application/json")],
    )
    .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert!(
        res.error().contains("panel.section.agentation"),
        "{}",
        res.text
    );
    assert!(off.seen.lock().unwrap().is_empty());

    let on = rig("on").await;
    let res = send_with(
        &on.app,
        Method::POST,
        &format!("{}/sessions", base()),
        &As::Bearer,
        Some("{\"url\":\"overlord://lens/l1\"}"),
        &[("content-type", "application/json")],
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text);
    assert_eq!(res.json()["id"], "s1");
    assert_eq!(res.header("content-type"), Some("application/json"));
    assert_eq!(res.header("cache-control"), Some("no-cache"));
    assert_eq!(res.header("set-cookie"), None);
    assert_eq!(res.header("access-control-allow-origin"), None);
    let seen = on.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (seen[0].method.clone(), seen[0].uri.as_str()),
        (Method::POST, "/sessions")
    );
}

#[tokio::test]
async fn the_events_stream_comes_through_as_server_sent_events() {
    let rig = rig("on").await;
    let res = send_with(
        &rig.app,
        Method::GET,
        &format!("{}/sessions/s1/events", base()),
        &As::Bearer,
        None,
        &[("accept", "text/event-stream"), ("last-event-id", "7")],
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.header("content-type"), Some("text/event-stream"));
    assert_eq!(res.text, "data: {\"type\":\"ping\"}\n\n");
    let seen = rig.seen.lock().unwrap().clone();
    assert_eq!(seen[0].header("last-event-id"), Some("7"));
    assert_eq!(seen[0].header("accept"), Some("text/event-stream"));
}

#[tokio::test]
async fn nobody_is_401_the_bearer_passes_and_a_web_session_mutates_only_from_a_listed_origin() {
    let rig = rig("on").await;
    let path = format!("{}/sessions", base());
    let body = Some("{\"url\":\"overlord://lens/l1\"}");
    let nobody = send_with(&rig.app, Method::POST, &path, &As::Nobody, body, &[]).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    let bearer = send_with(&rig.app, Method::POST, &path, &As::Bearer, body, &[]).await;
    assert_eq!(bearer.status, StatusCode::CREATED);

    let session = sign_in(&rig.fixture.open_db(), T0);
    let cookie_only = As::Nobody;
    let foreign = send_with(
        &rig.app,
        Method::POST,
        &path,
        &cookie_only,
        body,
        &[("cookie", &session.cookie), ("origin", "http://evil.test")],
    )
    .await;
    assert_eq!(foreign.status, StatusCode::FORBIDDEN);
    assert_eq!(foreign.error(), "origin check failed");
    let no_origin = send_with(
        &rig.app,
        Method::POST,
        &path,
        &cookie_only,
        body,
        &[("cookie", &session.cookie)],
    )
    .await;
    assert_eq!(no_origin.status, StatusCode::FORBIDDEN);
    // A read needs no Origin: an EventSource sends none.
    let read = send_with(
        &rig.app,
        Method::GET,
        &format!("{}/sessions/s1", base()),
        &cookie_only,
        None,
        &[("cookie", &session.cookie)],
    )
    .await;
    assert_eq!(read.status, StatusCode::CREATED);
    let listed = send_with(
        &rig.app,
        Method::POST,
        &path,
        &As::Session(session),
        body,
        &[],
    )
    .await;
    assert_eq!(listed.status, StatusCode::CREATED);
    // Two refused calls never reached upstream.
    assert_eq!(rig.seen.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn what_the_toolbar_never_calls_is_404_and_never_reaches_upstream() {
    let rig = rig("on").await;
    for (method, rest) in [
        (Method::POST, "mcp"),
        (Method::GET, "mcp"),
        (Method::GET, "sessions"),
        (Method::GET, "pending"),
        (Method::GET, "events"),
        (Method::OPTIONS, "sessions"),
        (Method::GET, "sessions/s1/pending"),
        (Method::GET, "sessions/..%2Fpending"),
    ] {
        let res = send_with(
            &rig.app,
            method.clone(),
            &format!("{}/{rest}", base()),
            &As::Bearer,
            None,
            &[],
        )
        .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{method} {rest}");
    }
    assert!(rig.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_browsers_cookie_authorization_origin_and_referer_never_reach_upstream() {
    let rig = rig("on").await;
    let session = sign_in(&rig.fixture.open_db(), T0);
    let res = send_with(
        &rig.app,
        Method::POST,
        &format!("{}/sessions/s1/annotations?x=1", base()),
        &As::Session(session),
        Some("{\"comment\":\"bigger\"}"),
        &[
            ("content-type", "application/json"),
            ("referer", "http://workspace.test/lenses"),
        ],
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text);
    let seen = rig.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].uri, "/sessions/s1/annotations");
    assert_eq!(seen[0].header("content-type"), Some("application/json"));
    for name in [
        "cookie",
        "authorization",
        "origin",
        "referer",
        "x-overlord-csrf",
    ] {
        assert_eq!(seen[0].header(name), None, "{name}");
    }
    let host = seen[0].header("host").unwrap();
    assert!(host.starts_with("127.0.0.1:"), "{host}");
    let bearer = send_with(
        &rig.app,
        Method::GET,
        &format!("{}/health", base()),
        &As::Bearer,
        None,
        &[],
    )
    .await;
    assert_eq!(bearer.status, StatusCode::CREATED);
    assert_eq!(rig.seen.lock().unwrap()[1].header("authorization"), None);
}

#[tokio::test]
async fn two_annotations_within_the_delay_make_one_notice_to_the_main_session_counting_both() {
    let rig = rig("on").await;
    let path = format!("{}/sessions/s1/annotations", base());
    let body = Some("{\"comment\":\"secret comment text\"}");
    for _ in 0..2 {
        let res = send_with(&rig.app, Method::POST, &path, &As::Bearer, body, &[]).await;
        assert_eq!(res.status, StatusCode::CREATED);
    }
    assert!(
        notices_to_lead(&rig.fixture).is_empty(),
        "told before the delay"
    );
    tokio::time::sleep(NOTICE_DELAY * 3).await;
    let notices = notices_to_lead(&rig.fixture);
    assert_eq!(notices.len(), 1, "{notices:?}");
    let text = &notices[0];
    assert!(
        text.starts_with("[agentation] 2 new annotations from the panel\nfrom overlord"),
        "{text}"
    );
    assert!(text.contains("mcp__agentation_get_all_pending"), "{text}");
    assert!(!text.contains("secret comment text"), "{text}");

    // The next annotation opens a new batch.
    send_with(&rig.app, Method::POST, &path, &As::Bearer, body, &[]).await;
    tokio::time::sleep(NOTICE_DELAY * 3).await;
    let notices = notices_to_lead(&rig.fixture);
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(notices[1].starts_with("[agentation] 1 new annotation from the panel"));
}

#[tokio::test]
async fn upstream_down_is_502_naming_the_server() {
    let fixture = Fixture::new();
    store_value(
        &fixture.open_db(),
        KEY,
        "panel.section.agentation",
        "on",
        T0,
    )
    .unwrap();
    // A port bound then released: nothing listens there.
    let url = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let mut deps = fixture.deps();
    deps.agentation = Arc::new(Agentation::new(&url));
    let app = app(deps);
    let res = send_with(
        &app,
        Method::GET,
        &format!("{}/health", base()),
        &As::Bearer,
        None,
        &[],
    )
    .await;
    assert_eq!(res.status, StatusCode::BAD_GATEWAY);
    let error = res.error();
    assert!(
        error.contains(&url) && error.contains("not running"),
        "{error}"
    );
}
