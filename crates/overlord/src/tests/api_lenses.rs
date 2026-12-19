//! Lenses over the API: read, remove, the frame's read bridge, and a refresh script run by the real loop code on a
//! condition token that reaches the public API of its workspace and nothing else.

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, send, sign_in};
use crate::lenses::actions::{LensAction, parse_actions};
use crate::lenses::refresh::refresh_one;
use crate::lenses::store::{self, LensPlacement, NewLens, NewScript};
use crate::store::blockers::review_probe;

fn q() -> String {
    format!("project={}", KEY.replace('/', "%2F"))
}

fn plain<'a>(id: &'a str, body: &'a str) -> NewLens<'a> {
    NewLens {
        id,
        title: "Deploys",
        placement: LensPlacement::Dashboard,
        session: None,
        body: Some(body),
        template: None,
        fields: None,
        script: None,
        actions: &[],
    }
}

fn scripted<'a>(id: &'a str, script: &'a str) -> NewLens<'a> {
    NewLens {
        body: None,
        script: Some(NewScript {
            script,
            description: "Status codes.",
            every_s: 30,
            shell: false,
        }),
        ..plain(id, "")
    }
}

/// The real router on a loopback port: what a script and the read bridge reach over the wire.
async fn serve(f: &Fixture) -> (axum::Router, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mut deps = f.deps_at(T0);
    deps.env = deps.env.with("OVERLORD_URL", &url);
    let router = app(deps);
    let served = router.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    (router, url)
}

#[tokio::test]
async fn lenses_are_read_by_placement_and_removed_and_a_missing_one_is_404() {
    let f = Fixture::new();
    let db = f.open_db();
    store::set(&db, KEY, &plain("deploys", "<p>3</p>"), "Ann", T0).unwrap();
    let chat = NewLens {
        placement: LensPlacement::Chat,
        session: Some("Ann"),
        ..plain("note", "<p>hi</p>")
    };
    store::set(&db, KEY, &chat, "Ann", T0).unwrap();
    let api = app(f.deps_at(T0));
    let list = |query: String| {
        let api = api.clone();
        async move {
            send(
                &api,
                Method::GET,
                &format!("/api/lenses?{}{query}", q()),
                &As::Bearer,
                None,
            )
            .await
            .json()
        }
    };
    assert_eq!(
        list(String::new()).await["lenses"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let board = list("&placement=dashboard".into()).await;
    assert_eq!(board["lenses"][0]["id"], json!("deploys"));
    assert_eq!(board["lenses"][0]["html"], json!("<p>3</p>"));
    let ann = list("&placement=chat&session=Ann".into()).await;
    assert_eq!(ann["lenses"][0]["id"], json!("note"));
    let one = send(
        &api,
        Method::GET,
        &format!("/api/lenses/note?{}", q()),
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(one.json()["session"], json!("Ann"));

    let path = format!("/api/lenses/deploys?{}", q());
    let gone = send(&api, Method::DELETE, &path, &As::Bearer, None).await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.text);
    let again = send(&api, Method::DELETE, &path, &As::Bearer, None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(
        list("&placement=dashboard".into()).await,
        json!({ "lenses": [] })
    );
}

#[tokio::test]
async fn a_frame_reads_the_public_api_through_the_bridge_and_nothing_else() {
    let f = Fixture::new();
    store::set(&f.open_db(), KEY, &plain("deploys", "<p/>"), "Ann", T0).unwrap();
    let (api, _) = serve(&f).await;
    let read = |path: &str| {
        let url = format!(
            "/api/lenses/deploys/read?{}&path={}",
            q(),
            url::form_urlencoded::byte_serialize(path.as_bytes()).collect::<String>()
        );
        let api = api.clone();
        async move {
            send(&api, Method::GET, &url, &As::Bearer, None)
                .await
                .json()
        }
    };
    assert_eq!(
        read("/api/ticket-states/none").await["status"],
        json!(404),
        "a public read passes"
    );
    assert_eq!(read("/api/settings").await["status"], json!(403));
    assert_eq!(read("/api/dashboard/layout").await["status"], json!(403));
    assert_eq!(read("/etc/passwd").await["status"], json!(403));
}

#[tokio::test]
async fn a_refresh_script_reads_the_public_api_and_is_refused_everywhere_else() {
    let f = Fixture::new();
    let (_, url) = serve(&f).await;
    let script = format!(
        r#"#!/usr/bin/env python3
import os, urllib.request, urllib.error
base, token, project = os.environ["OVERLORD_URL"], os.environ["OVERLORD_TOKEN"], "{project}"
def code(method, path, body=None):
    req = urllib.request.Request(f"{{base}}/api/{{path}}?project={{project}}", method=method, data=body,
                                 headers={{"authorization": f"Bearer {{token}}", "content-type": "application/json"}})
    try:
        return urllib.request.urlopen(req).status
    except urllib.error.HTTPError as e:
        return e.code
for method, path, body in [("GET", "ticket-states/none", None), ("PUT", "dashboard/layout", b'{{"cards":[]}}'),
                           ("DELETE", "lenses/probe", None), ("GET", "settings", None)]:
    print(f"<p>{{code(method, path, body)}}</p>")
"#,
        project = KEY.replace('/', "%2F")
    );
    let db = f.open_db();
    store::set(&db, KEY, &scripted("probe", &script), "Ann", T0).unwrap();
    assert!(
        store::due(&db, KEY, T0).unwrap().is_empty(),
        "a script waits for its review"
    );
    review_probe(&db, KEY, &store::probe_name("probe"), true, None, "Rev", T0).unwrap();
    let due = store::due(&db, KEY, T0).unwrap();
    assert_eq!(due.len(), 1);
    let env = overlord_core::Env::for_tests().with("OVERLORD_URL", &url);
    let shared = std::sync::Mutex::new(f.open_db());
    refresh_one(&env, &shared, KEY, &due[0], &|| T0 + 1.0)
        .await
        .unwrap();
    let lens = store::lenses(&shared.lock().unwrap(), KEY, store::Filter::default())
        .unwrap()
        .lenses
        .remove(0);
    let script = lens.script.unwrap();
    assert_eq!(script.error, None);
    let html = lens.html.unwrap();
    let codes: Vec<&str> = html.lines().collect();
    assert_eq!(
        codes,
        ["<p>404</p>", "<p>403</p>", "<p>403</p>", "<p>403</p>"],
        "the public read passes; a write, a delete and a read outside the public API are refused"
    );
}

#[tokio::test]
async fn a_template_renders_each_run_and_a_failing_run_keeps_the_last_good_output() {
    let f = Fixture::new();
    let db = f.open_db();
    let good = NewLens {
        template: Some("stat"),
        ..scripted(
            "count",
            "#!/usr/bin/env python3\nimport json\nprint(json.dumps({\"value\": 7, \"label\": \"open\"}))",
        )
    };
    store::set(&db, KEY, &good, "Ann", T0).unwrap();
    review_probe(&db, KEY, &store::probe_name("count"), true, None, "Rev", T0).unwrap();
    let env = overlord_core::Env::for_tests();
    let shared = std::sync::Mutex::new(f.open_db());
    let due = store::due(&db, KEY, T0).unwrap();
    refresh_one(&env, &shared, KEY, &due[0], &|| T0 + 1.0)
        .await
        .unwrap();
    let html = store::get(&db, KEY, "count")
        .unwrap()
        .unwrap()
        .shown
        .unwrap();
    assert!(html.contains("ov-stat-count\">7<"), "{html}");

    let failing = scripted(
        "flaky",
        "#!/usr/bin/env python3\nprint('oops')\nraise SystemExit(2)",
    );
    store::set(
        &db,
        KEY,
        &NewLens {
            body: Some("<p>body</p>"),
            ..failing
        },
        "Ann",
        T0,
    )
    .unwrap();
    review_probe(&db, KEY, &store::probe_name("flaky"), true, None, "Rev", T0).unwrap();
    let due = store::due(&db, KEY, T0 + 1.0).unwrap();
    let flaky = due.iter().find(|r| r.id == "flaky").unwrap();
    refresh_one(&env, &shared, KEY, flaky, &|| T0 + 2.0)
        .await
        .unwrap();
    let lens = store::lens(&db, KEY, store::get(&db, KEY, "flaky").unwrap().unwrap()).unwrap();
    assert_eq!(lens.html.as_deref(), Some("<p>body</p>"));
    assert!(lens.script.unwrap().error.unwrap().starts_with("exit 2"));
}

fn go_or_wait() -> Vec<LensAction> {
    parse_actions(
        r#"[{"id": "go", "label": "Go", "default": true}, {"id": "wait", "label": "Wait", "danger": true}]"#,
    )
    .unwrap()
}

#[tokio::test]
async fn a_chat_lens_with_actions_is_read_with_its_ask_and_a_click_reaches_the_agent() {
    let f = Fixture::new();
    let now = T0 + 5.0;
    let go = go_or_wait();
    let lens = NewLens {
        placement: LensPlacement::Chat,
        session: Some("Lead"),
        actions: &go,
        ..plain("ship", "<p>Ship v2?</p>")
    };
    store::set(&f.open_db(), KEY, &lens, "Lead", T0).unwrap();
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let shown = send(
        &api,
        Method::GET,
        &format!("/api/lenses/ship?{}", q()),
        &As::Bearer,
        None,
    )
    .await
    .json();
    assert_eq!(
        shown["actions"],
        json!([
            {"id": "go", "label": "Go", "default": true, "danger": false},
            {"id": "wait", "label": "Wait", "default": false, "danger": true}
        ])
    );
    let row = shown["ask"]["row"].as_i64().unwrap();
    assert_eq!(
        (
            shown["ask"]["id"].clone(),
            shown["ask"]["state"].clone(),
            shown["ask"]["choice"].clone()
        ),
        (json!("ship"), json!("open"), json!(null))
    );
    let browser = As::Session(sign_in(&f.open_db(), now));
    let click = json!({ "data": { "action": "wait", "note": "after the demo" }, "lines": "Wait" });
    let res = send(
        &api,
        Method::POST,
        &format!("/api/asks/{row}/answer"),
        &browser,
        Some(&click.to_string()),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        f.rpc.calls().last().cloned(),
        Some(json!([
            "steer",
            "Lead",
            "[ask ship] Card \"Deploys\": the user chose \"Wait\" (wait).\nTheir note: after the demo",
            []
        ]))
    );
    let after = send(
        &api,
        Method::GET,
        &format!("/api/lenses/ship?{}", q()),
        &As::Bearer,
        None,
    )
    .await
    .json();
    assert_eq!(
        after["ask"],
        json!({"id": "ship", "row": row, "state": "answered", "choice": "wait", "note": "after the demo"})
    );
}

#[test]
fn a_dashboard_lens_with_actions_and_actions_that_break_the_rule_are_refused() {
    let f = Fixture::new();
    let go = go_or_wait();
    let on_dashboard = NewLens {
        actions: &go,
        ..plain("board", "<p>x</p>")
    };
    let e = store::set(&f.open_db(), KEY, &on_dashboard, "Lead", T0).unwrap_err();
    assert!(
        e.message().contains("set `placement` chat"),
        "{}",
        e.message()
    );
    for (text, why) in [
        (
            r#"[{"id": "go", "label": "Go", "default": true}]"#,
            "2 to 3 actions, not 1",
        ),
        (
            r#"[{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]"#,
            "exactly one default, not 0",
        ),
        (
            r#"[{"id": "a", "label": "A", "default": true}, {"id": "a", "label": "B"}]"#,
            "named twice",
        ),
        (
            r#"[{"id": "A", "label": "A", "default": true}, {"id": "b", "label": "B"}]"#,
            "not kebab-case",
        ),
        (r#"{"id": "a"}"#, "no list"),
        ("not json", "JSON array"),
    ] {
        let e = parse_actions(text).unwrap_err();
        assert!(e.message().contains(why), "{text}: {}", e.message());
    }
}
