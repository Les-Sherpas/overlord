//! Lenses over the API: read, remove, the frame's read bridge, and a refresh script run by the real loop code on a
//! condition token that reaches the public API of its workspace and nothing else.

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, send, sign_in};
use crate::lenses::questions::Question;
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
fn release_question() -> Question {
    serde_json::from_value::<Question>(json!({
        "id": "ship", "title": "Ship v2?", "context": ["CI is green"], "recommendation": "Ship it before the demo",
        "template": "choice",
        "options": [{"id": "go", "label": "Ship now", "why": null}, {"id": "wait", "label": "Wait", "why": "QA first"}],
        "recommended": "go"
    }))
    .unwrap()
    .checked()
    .unwrap()
}

/// A question is no lens: it leaves no lens row, the ask is read in the Questions list, and the user's answer reaches
/// the asker as `[ask <id>]` with what they chose.
#[tokio::test]
async fn a_question_is_no_lens_and_its_answer_reaches_the_agent() {
    let f = Fixture::new();
    let now = T0 + 5.0;
    let row =
        store::set_question(&f.open_db(), KEY, "Lead", &release_question(), None, T0).unwrap();
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let missing = send(
        &api,
        Method::GET,
        &format!("/api/lenses/ship?{}", q()),
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    let browser = As::Session(sign_in(&f.open_db(), now));
    let answer = json!({ "data": { "choice": "wait", "note": "after the demo" }, "lines": "Wait" });
    let res = send(
        &api,
        Method::POST,
        &format!("/api/asks/{row}/answer"),
        &browser,
        Some(&answer.to_string()),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let steered = f.rpc.calls().last().cloned().unwrap();
    let text = steered[2].as_str().unwrap();
    assert!(
        text.starts_with(
            "[ask ship] the user answered \"Ship v2?\":\nChose: Wait (`wait`)\nNote: after the demo"
        ),
        "{text}"
    );
    let settled = crate::store::asks::ask_of(&f.open_db(), row)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(settled.answer.as_deref().unwrap()).unwrap(),
        json!({"choice": "wait", "note": "after the demo"})
    );
}

const CONTROLS: &str = r#"[
  {"kind":"radio","id":"view","label":"View","options":[{"id":"bar","label":"Bars"},{"id":"line","label":"Line"}]},
  {"kind":"slider","id":"bins","label":"Bins","min":5,"max":50,"step":5,"value":20},
  {"kind":"button","id":"apply","label":"Apply","default":true}
]"#;

/// A press on a chat lens's controls is checked against them and reaches the lens's session as `[lens <id>] …`; one
/// that does not fit (an unknown button, a value out of range) is refused and reaches nobody.
#[tokio::test]
async fn a_press_on_a_lens_reaches_its_session_and_a_press_that_does_not_fit_reaches_nobody() {
    let f = Fixture::new();
    let now = T0 + 5.0;
    let controls = crate::lenses::actions::parse_controls(CONTROLS).unwrap();
    let chat = NewLens {
        placement: LensPlacement::Chat,
        session: Some("Lead"),
        actions: &controls,
        ..plain("sales", "<p>sales</p>")
    };
    store::set(&f.open_db(), KEY, &chat, "Lead", T0).unwrap();
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let browser = As::Session(sign_in(&f.open_db(), now));
    let press = |body: serde_json::Value| {
        let (api, browser) = (&api, &browser);
        async move {
            send(
                api,
                Method::POST,
                &format!("/api/lenses/sales/act?{}", q()),
                browser,
                Some(&body.to_string()),
            )
            .await
        }
    };
    let bad = press(json!({"action": "apply", "values": {"bins": 51}})).await;
    assert_ne!(bad.status, StatusCode::OK, "{}", bad.text);
    let unknown = press(json!({"action": "nope"})).await;
    assert_ne!(unknown.status, StatusCode::OK, "{}", unknown.text);
    assert!(f.rpc.calls().is_empty(), "a refused press reaches nobody");
    let ok = press(json!({"action": "apply", "values": {"view": "line"}})).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text);
    assert_eq!(ok.json()["sent_to"], json!("Lead"));
    let steered = f.rpc.calls().last().cloned().unwrap();
    assert_eq!(
        steered[2].as_str().unwrap(),
        "[lens sales] the user pressed \"Apply\" on \"Deploys\"\n- View: Line (`line`)\n- Bins: 20"
    );
}

/// The value the sealed store holds for the weather lens: it must never come back out of overlordd.
const WEATHER_KEY: &str = "s3cr3t-weather-value";
const WEATHER: &str = "https://api.weather.test";

/// An age key in `f`'s env and `secret:perso/WEATHER_KEY` sealed with it.
fn with_weather_key(f: &mut Fixture) {
    #[expect(
        deprecated,
        reason = "the code under test opens X25519 identities only, so test keys are X25519"
    )]
    let identity = age::x25519::Identity::generate();
    let keys = f.world.root().join("keys.txt");
    std::fs::write(
        &keys,
        format!(
            "{}\n",
            age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
        ),
    )
    .unwrap();
    f.env = f
        .env
        .clone()
        .with("SOPS_AGE_KEY_FILE", keys.to_string_lossy())
        .with(
            "OVERLORD_BACKUP_RECIPIENT",
            identity.to_public().to_string(),
        );
    crate::secrets::SecretStore::new(&f.open_db(), &f.env)
        .put(
            crate::secrets::Scope::Perso,
            "WEATHER_KEY",
            WEATHER_KEY,
            T0,
            crate::secrets::PutKind::Set,
            false,
        )
        .unwrap();
}

type Heard = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// The external weather API, in process: it records each request's query and `x-api-key`, and echoes the query back
/// with a cookie, as a careless API would.
fn weather_api(f: &Fixture) -> Heard {
    let heard: Heard = std::sync::Arc::default();
    let log = std::sync::Arc::clone(&heard);
    f.env.http_routes().serve(
        WEATHER,
        overlord_core::http::HttpRoute::from_fn(move |request| {
            let query = request.uri().query().unwrap_or_default().to_owned();
            let key = request
                .headers()
                .get("x-api-key")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            log.lock().unwrap().push(format!("{query}|{key}"));
            http::Response::builder()
                .status(200)
                .header("content-type", "application/json")
                .header("set-cookie", "session=1")
                .body(
                    json!({ "temp": 21, "echo": query, "key": key })
                        .to_string()
                        .into_bytes(),
                )
                .unwrap()
        }),
    );
    heard
}

fn with_secret(url: &str, placement: &serde_json::Value) -> serde_json::Value {
    let mut secret = json!({ "ref": "secret:perso/WEATHER_KEY" });
    for (k, v) in placement.as_object().unwrap() {
        secret[k] = v.clone();
    }
    json!({ "url": url, "secret": secret })
}

#[tokio::test]
async fn a_lens_fetches_an_external_api_and_its_secret_is_asked_once_injected_server_side_and_never_returned()
 {
    let mut f = Fixture::new();
    with_weather_key(&mut f);
    let heard = weather_api(&f);
    store::set(&f.open_db(), KEY, &plain("weather", "<p/>"), "Ann", T0).unwrap();
    let mut deps = f.deps_at(T0);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let web = As::Session(sign_in(&f.open_db(), T0));
    let fetch = |body: serde_json::Value| {
        let (api, web) = (api.clone(), web.clone());
        async move {
            send(
                &api,
                Method::POST,
                &format!("/api/lenses/weather/fetch?{}", q()),
                &web,
                Some(&body.to_string()),
            )
            .await
        }
    };

    let plain_call = fetch(json!({ "url": format!("{WEATHER}/now?city=Paris") })).await;
    assert_eq!(plain_call.status, StatusCode::OK, "{}", plain_call.text);
    let answer = plain_call.json();
    assert_eq!(answer["status"], json!(200));
    assert!(answer["body"].as_str().unwrap().contains("\"temp\":21"));
    assert!(
        answer["headers"].get("set-cookie").is_none(),
        "no cookie reaches the frame"
    );
    assert_eq!(
        heard.lock().unwrap().len(),
        1,
        "a call with no secret needs no approval"
    );

    let keyed = with_secret(&format!("{WEATHER}/now"), &json!({ "query": "appid" }));
    let first = fetch(keyed.clone()).await;
    assert_eq!(first.status, StatusCode::FORBIDDEN, "{}", first.text);
    assert!(first.text.contains("approval #"), "{}", first.text);
    assert_eq!(fetch(keyed.clone()).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        heard.lock().unwrap().len(),
        1,
        "nothing is sent before the user's yes"
    );
    let cards: Vec<serde_json::Value> = send(&api, Method::GET, "/api/approvals", &web, None)
        .await
        .json()["approvals"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["requester_kind"] == json!("lens"))
        .cloned()
        .collect();
    assert_eq!(cards.len(), 1, "the first use asks once");
    assert_eq!(cards[0]["requester"], json!("weather"));
    let id = cards[0]["id"].as_i64().unwrap();
    let approved = send(
        &api,
        Method::POST,
        &format!("/api/approvals/{id}"),
        &web,
        Some(r#"{"decision":"approve"}"#),
    )
    .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.text);

    for _ in 0..2 {
        let done = fetch(keyed.clone()).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.text);
        assert!(
            !done.text.contains(WEATHER_KEY),
            "the value never comes back: {}",
            done.text
        );
        assert!(
            done.text.contains("[secret]"),
            "an echoed value reads masked: {}",
            done.text
        );
    }
    assert_eq!(
        heard.lock().unwrap().last().unwrap(),
        &format!("appid={WEATHER_KEY}|"),
        "overlordd put the value where the lens said"
    );
    let header = fetch(with_secret(
        &format!("{WEATHER}/now"),
        &json!({ "header": "X-Api-Key" }),
    ))
    .await;
    assert_eq!(header.status, StatusCode::OK, "{}", header.text);
    assert_eq!(
        heard.lock().unwrap().last().unwrap(),
        &format!("|{WEATHER_KEY}"),
        "the consent is the ref and the host"
    );
    let all_approvals = send(&api, Method::GET, "/api/approvals", &web, None).await;
    assert_eq!(
        all_approvals.json()["approvals"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["requester_kind"] == json!("lens"))
            .count(),
        1,
        "a granted secret does not ask again"
    );

    let access_path = format!("/api/egress?{}&owner=lens%3Aweather", q());
    let access = send(&api, Method::GET, &access_path, &web, None).await;
    assert_eq!(access.status, StatusCode::OK, "{}", access.text);
    assert_eq!(access.json()["hosts"][0]["host"], json!("api.weather.test"));
    assert_eq!(access.json()["secrets"][0]["state"], json!("granted"));
    for shown in [&access.text, &all_approvals.text] {
        assert!(!shown.contains(WEATHER_KEY), "{shown}");
    }
    for row in crate::tests::api_support::audit_rows(&f.open_db()) {
        assert!(!format!("{row:?}").contains(WEATHER_KEY), "{row:?}");
    }

    let removed = send(
        &api,
        Method::DELETE,
        &format!("/api/egress/secrets?{}&owner=lens%3Aweather&ref=secret%3Aperso%2FWEATHER_KEY&host=api.weather.test", q()),
        &web,
        None,
    )
    .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text);
    assert_eq!(
        fetch(keyed.clone()).await.status,
        StatusCode::FORBIDDEN,
        "removed, it asks again"
    );

    let revoked = send(
        &api,
        Method::PUT,
        &format!(
            "/api/egress/hosts?{}&owner=lens%3Aweather&host=api.weather.test",
            q()
        ),
        &web,
        Some(r#"{"revoked":true}"#),
    )
    .await;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.text);
    let sent_before = heard.lock().unwrap().len();
    let refused = fetch(json!({ "url": format!("{WEATHER}/now") })).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    assert_eq!(
        heard.lock().unwrap().len(),
        sent_before,
        "a revoked host is never called"
    );

    let private = fetch(json!({ "url": "https://169.254.169.254/latest" })).await;
    assert_eq!(private.status, StatusCode::BAD_REQUEST, "{}", private.text);
    let bearer_revoke = send(
        &api,
        Method::PUT,
        &format!(
            "/api/egress/hosts?{}&owner=lens%3Aweather&host=api.weather.test",
            q()
        ),
        &As::Bearer,
        Some(r#"{"revoked":false}"#),
    )
    .await;
    assert_eq!(
        bearer_revoke.status,
        StatusCode::CONFLICT,
        "only the user's panel revokes"
    );
}

#[tokio::test]
async fn a_refresh_script_fetches_through_its_own_lens_and_no_other() {
    let mut f = Fixture::new();
    with_weather_key(&mut f);
    let heard = weather_api(&f);
    let (_, url) = serve(&f).await;
    let script = format!(
        r#"#!/usr/bin/env python3
import os, urllib.request, urllib.error
answer = ovl_fetch("{WEATHER}/now", secret={{"ref": "secret:perso/WEATHER_KEY", "query": "appid"}})
req = urllib.request.Request(f"{{os.environ['OVERLORD_URL']}}/api/lenses/other/fetch?project={project}", method="POST",
                             data=b'{{"url": "{WEATHER}/x"}}', headers={{"authorization": f"Bearer {{os.environ['OVERLORD_TOKEN']}}",
                                                                      "content-type": "application/json"}})
try:
    other = urllib.request.urlopen(req).status
except urllib.error.HTTPError as e:
    other = e.code
print(f"<p>{{answer['status']}} {{'masked' if '[secret]' in answer['body'] else 'plain'}} {{other}}</p>")
"#,
        project = KEY.replace('/', "%2F")
    );
    let db = f.open_db();
    store::set(&db, KEY, &plain("other", "<p/>"), "Ann", T0).unwrap();
    store::set(&db, KEY, &scripted("weather", &script), "Ann", T0).unwrap();
    review_probe(
        &db,
        KEY,
        &store::probe_name("weather"),
        true,
        None,
        "Rev",
        T0,
    )
    .unwrap();
    let owner = crate::egress::Owner::Lens("weather".into());
    let crate::egress::store::Consent::Pending(id) = crate::egress::store::consent(
        &db,
        KEY,
        &owner,
        "secret:perso/WEATHER_KEY",
        "api.weather.test",
        "query appid",
        T0,
    )
    .unwrap() else {
        panic!("the first use asks");
    };
    crate::approvals::decide(&db, id, true, T0).unwrap();
    let due = store::due(&db, KEY, T0).unwrap();
    let env = f.env.clone().with("OVERLORD_URL", &url);
    let shared = std::sync::Mutex::new(f.open_db());
    refresh_one(&env, &shared, KEY, &due[0], &|| T0 + 1.0)
        .await
        .unwrap();
    let lens = store::lenses(&shared.lock().unwrap(), KEY, store::Filter::default())
        .unwrap()
        .lenses
        .into_iter()
        .find(|l| l.id == "weather")
        .unwrap();
    assert_eq!(lens.script.unwrap().error, None);
    assert_eq!(
        lens.html.unwrap().trim(),
        "<p>200 masked 403</p>",
        "its own lens's fetch passes with the secret injected; another lens's is refused"
    );
    assert_eq!(
        heard.lock().unwrap().clone(),
        [format!("appid={WEATHER_KEY}|")]
    );
}
