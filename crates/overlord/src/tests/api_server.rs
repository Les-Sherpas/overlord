//! overlordd's read and action API in-process, against a test db and a fake session host.
//!
//! Left out: `GET /sessions/:id/events streams a prompted turn from a real child` (it spawns the real
//! supervisor on the fake the agent; the SSE join is `api_events.rs`'s, over the fake host's frames).

use crate::tests::api_support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

use crate::api::ApiDeps;
use crate::api::token::ensure_api_token;
use crate::lenses::questions::{Question, QuestionKind, QuestionOption, answer_text, render_html};
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::{Backend, BoxFuture, WatchStream};
use crate::rpc::protocol::{Foreground, StatusReply};
use crate::rpc::watch::WatchCursor;
use crate::session_files::session::SessionModel;
use crate::store::asks::{
    Ask, AskState, add_ask, ask_of, gone_asks, keep_ask, raise_question, withdraw_ask,
    withdraw_question,
};
use crate::store::overrides::{ModelOverride, override_of, put_override};
use crate::store::sessions::{NewSession, add_worker, session_load};
use crate::store::tickets::{self, NewTicket};
use api_support::{As, FakeBackend, Fixture, KEY, T0, TOKEN, app, get, post, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_node_proto::session::{
    AskReply, ImageContent, SessionStatus, SpawnSpec, StreamingBehavior,
};

use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::state::StateDir;
use overlord_core::{Error, FakeClock};
use overlord_db::Db;
use serde_json::{Value, json};

/// A home the host knows with no child running in it.
fn home() -> SessionStatus {
    SessionStatus {
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
        pid: None,
        ready: false,
        running: false,
        session: None,
        settled: None,
    }
}

/// `encodeURIComponent`.
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn project() -> String {
    format!("project={}", enc(KEY))
}

fn worker(db: &Db, key: &str, name: &str) {
    add_worker(
        db,
        key,
        NewSession {
            name,
            pane: None,
            home: None,
            brief: None,
            model: None,
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
}

fn ask(db: &Db, session: &str, pid: i64, request: &str, html: &str) -> i64 {
    add_ask(
        db,
        &Ask {
            session,
            pid,
            request,
            html,
        },
        T0,
    )
    .unwrap()
}

/// A session file with one user line and one assistant line.
fn session(f: &Fixture, name: &str) -> String {
    let path = f.world.dir.path().join(name);
    let lines = [
        json!({
            "id": "a1",
            "message": { "content": "go", "role": "user" },
            "timestamp": "2026-11-23T10:00:01Z",
            "type": "message",
        }),
        json!({
            "id": "a2",
            "message": { "content": [{ "text": "going", "type": "text" }], "role": "assistant" },
            "timestamp": "2026-11-23T10:00:02Z",
            "type": "message",
        }),
    ];
    let text: String = lines
        .iter()
        .flat_map(|l| [l.to_string(), "\n".to_owned()])
        .collect();
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

/// The host knows `name`, its child as `status`.
fn knows(f: &Fixture, name: &str, status: SessionStatus) {
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert(name.to_owned(), Some(status));
}

async fn as_nobody(api: &Router, path: &str) -> api_support::Answer {
    send(api, Method::GET, path, &As::Nobody, None).await
}

/// The API over `deps` with the user's web panel signed in, and that panel: the one caller that speaks to a session as
/// the user (prompt, steer, deliver a queued message, answer an ask).
fn with_panel(f: &Fixture, mut deps: ApiDeps) -> (Router, As) {
    deps.web = Some(Fixture::web());
    (app(deps), As::Session(sign_in(&f.open_db(), T0)))
}

/// A POST of `body`'s JSON as `who`.
async fn post_as(api: &Router, who: &As, path: &str, body: &Value) -> api_support::Answer {
    send(api, Method::POST, path, who, Some(&body.to_string())).await
}

/// The deps over the fixture with a clock the test moves.
fn deps_on(f: &Fixture, clock: &FakeClock) -> ApiDeps {
    let mut swarm = f.swarm(T0);
    swarm.clock = Arc::new(clock.clone());
    let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
    ApiDeps::new(swarm, Arc::new(f.rpc.clone()), TOKEN, nodes)
}

// ---- reads ----

#[tokio::test]
async fn tickets_returns_the_tables_rows_no_token_is_401_no_project_400() {
    let f = Fixture::new();
    tickets::add(
        &f.open_db(),
        KEY,
        &NewTicket {
            slug: "s1",
            title: "s1",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let api = app(f.deps_at(T0 + 1.0));
    let ok = get(&api, &format!("/api/tickets?{}", project())).await;
    assert_eq!(ok.status, StatusCode::OK);
    let slugs: Vec<Value> = ok
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["slug"].clone())
        .collect();
    assert_eq!(slugs, vec![json!("s1")]);
    let path = format!("/api/tickets?{}", project());
    assert_eq!(
        as_nobody(&api, &path).await.status,
        StatusCode::UNAUTHORIZED
    );
    let wrong = send(
        &api,
        Method::GET,
        &path,
        &As::Header("Bearer nope".into()),
        None,
    )
    .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        get(&api, "/api/tickets").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(&api, "/api/nothing").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn workspaces_lists_every_workspaces_key_and_name_needing_no_project() {
    let f = Fixture::new();
    init_workspace(
        &f.open_db(),
        "/other",
        "Q2",
        T0,
        &WorkspaceFields {
            name: Some("Other"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let api = app(f.deps());
    let listed = get(&api, "/api/workspaces").await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(
        listed.json(),
        json!([{ "key": "/other", "name": "Other" }, { "key": KEY, "name": null }])
    );
    assert_eq!(
        as_nobody(&api, "/api/workspaces").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn serves_the_api_only_under_api() {
    let f = Fixture::new();
    let api = app(f.deps());
    assert_eq!(
        get(&api, &format!("/tickets?{}", project())).await.status,
        StatusCode::NOT_FOUND
    );
    let missing = get(&api, "/api/nope").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.json(), json!({ "error": "no such route" }));
    assert_eq!(
        as_nobody(&api, "/api/nope").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn snapshot_is_the_panel_read_plus_dismissals() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0 + 1.0));
    let snap = get(&api, &format!("/api/snapshot?{}", project()))
        .await
        .json();
    let mut keys: Vec<&str> = snap
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    let mut want = vec![
        "asks",
        "blockers",
        "coordinators",
        "crons",
        "dismissed",
        "host_alerts",
        "interval",
        "main_now",
        "projects",
        "researchers",
        "sections",
        "status",
        "table",
        "usage_reset",
        "vigie",
        "vocab",
    ];
    want.sort_unstable();
    assert_eq!(keys, want);
}

#[tokio::test]
async fn the_todos_section_shows_only_while_vigie_is_on_and_the_user_has_not_switched_it_off() {
    let f = Fixture::new();
    let mut deps = f.deps_at(T0 + 1.0);
    deps.web = Some(Fixture::web());
    let user = As::Session(sign_in(&f.open_db(), T0));
    let api = app(deps);
    let todos = |api: &Router| {
        let api = api.clone();
        async move {
            let snapshot = get(&api, &format!("/api/snapshot?{}", project()))
                .await
                .json();
            (
                snapshot["sections"]["todos"].clone(),
                snapshot["vigie"].clone(),
            )
        }
    };
    assert_eq!(
        todos(&api).await,
        (json!(false), json!(false)),
        "Vigie is off"
    );
    let _fake = f.vigie();
    assert_eq!(todos(&api).await, (json!(true), json!(true)), "Vigie is on");
    let off = send(
        &api,
        Method::PUT,
        &format!("/api/settings/panel.section.todos?{}", project()),
        &user,
        Some(&json!({"value": "off"}).to_string()),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    assert_eq!(
        todos(&api).await,
        (json!(false), json!(true)),
        "the user switched it off"
    );
}

#[tokio::test]
async fn agent_counts_cover_every_workspace_s_sessions_their_live_agents_and_subagents() {
    let f = Fixture::new();
    init_workspace(
        &f.open_db(),
        "/other",
        "Q2",
        T0,
        &WorkspaceFields::default(),
    )
    .unwrap();
    // Lead, Ann and Bob in the base workspace, Q2 in the other; `Gone` runs outside every roster.
    f.rpc.0.lock().unwrap().live_agents = BTreeMap::from([
        ("Lead".to_owned(), Some(2)),
        ("Q2".to_owned(), Some(1)),
        ("Gone".to_owned(), Some(7)),
    ]);
    let api = app(f.deps());
    let path = format!("/api/agent-counts?{}", project());
    let counts = get(&api, &path).await;
    assert_eq!(counts.status, StatusCode::OK, "{}", counts.text);
    assert_eq!(
        counts.json(),
        json!({"sessions": 4, "agents": 2, "subagents": 3})
    );
    f.rpc
        .0
        .lock()
        .unwrap()
        .live_agents
        .insert("Ann".to_owned(), None);
    assert_eq!(
        get(&api, &path).await.json(),
        json!({"sessions": 4, "agents": 3, "subagents": null})
    );
    assert_eq!(
        as_nobody(&api, &path).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn usage_status_relays_mimics_cut_status_and_none_when_no_mimic_answers() {
    let f = Fixture::new();
    let clock = FakeClock::new(T0);
    let path = format!("/api/usage/status?{}", project());
    // The world's home holds no Mimic control file: no Mimic on this host.
    let api = app(deps_on(&f, &clock));
    let none = get(&api, &path).await;
    assert_eq!(none.status, StatusCode::OK);
    assert_eq!(
        none.json(),
        json!({ "at": 1_800_000_000_000_i64, "status": null })
    );
    assert_eq!(
        as_nobody(&api, &path).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&api, "/api/usage/status").await.status,
        StatusCode::BAD_REQUEST
    );
    // Mimic answering: its status cut to `Status`, its API key never past it.
    let mut deps = deps_on(&f, &clock);
    deps.seams.reads.mimic = Some(Arc::new(Mimic(Some(json!({
        "proxyRunning": true,
        "apiKey": "sk-local-secret",
        "poolLocked": false,
        "usage": null,
    })))));
    assert_eq!(
        get(&app(deps), &path).await.json(),
        json!({
            "at": 1_800_000_000_000_i64,
            "status": { "proxyRunning": true, "poolLocked": false, "usage": null },
        })
    );
}

/// Mimic answering with `status`, or not answering at all.
#[derive(Debug)]
struct Mimic(Option<Value>);

impl crate::usage::status::MimicRead for Mimic {
    fn read(&self) -> crate::usage::status::BoxFuture<'_, Option<crate::usage::status::Status>> {
        let answer = self
            .0
            .as_ref()
            .and_then(crate::usage::status::Status::parse);
        Box::pin(async move { answer })
    }
}

#[tokio::test]
async fn mimic_says_where_it_is_whether_it_answers_and_what_it_serves() {
    let f = Fixture::new();
    let clock = FakeClock::new(T0);
    let path = format!("/api/mimic?{}", project());
    let none = get(&app(deps_on(&f, &clock)), &path).await.json();
    assert_eq!(
        (&none["status"], &none["models"], &none["checkedAt"]),
        (
            &json!("not-configured"),
            &json!([]),
            &json!(1_800_000_000_000_i64)
        )
    );
    assert!(none.get("delegated").is_none() && none.get("tier").is_none());
    let fake =
        overlord_testkit::fake_anthropic::FakeAnthropic::start(&overlord_core::Env::for_tests());
    fake.set_models(&["auto", "claude-sonnet-5-5"], 10);
    let dir = tempfile::tempdir().unwrap();
    let mut deps = deps_on(&f, &clock);
    deps.env = fake.mimic_env(dir.path());
    deps.seams.reads.mimic = Some(Arc::new(Mimic(Some(
        json!({ "proxyRunning": true, "poolLocked": true }),
    ))));
    let running = get(&app(deps), &path).await.json();
    assert_eq!(
        (
            &running["status"],
            &running["url"],
            &running["models"],
            &running["poolLocked"]
        ),
        (
            &json!("running"),
            &json!(fake.url()),
            &json!(["auto", "claude-sonnet-5-5"]),
            &json!(true)
        )
    );
    fake.require_key("another-key-1");
    let mut deps = deps_on(&f, &clock);
    deps.env = fake.mimic_env(dir.path());
    let refused = get(&app(deps), &path).await.json();
    assert_eq!(refused["status"], "unreachable");
    assert!(
        refused["detail"]
            .as_str()
            .unwrap()
            .contains("refused its key"),
        "{refused}"
    );
    // A hub that takes the key but has no Claude account is its own state: the card offers the sign-in.
    fake.require_key(overlord_testkit::fake_anthropic::API_KEY);
    fake.serve_no_account();
    let mut deps = deps_on(&f, &clock);
    deps.env = fake.mimic_env(dir.path());
    let empty = get(&app(deps), &path).await.json();
    assert_eq!(
        (&empty["status"], &empty["models"]),
        (&json!("no-account"), &json!([])),
        "{empty}"
    );
    assert!(
        empty["detail"]
            .as_str()
            .unwrap()
            .contains("has no Claude account connected: connect one in Settings › Models"),
        "{empty}"
    );
    fake.fail_models(None);
    // A key file that is no key is a fault to show, not "not configured".
    let mut deps = deps_on(&f, &clock);
    deps.env = fake.mimic_env(dir.path());
    std::fs::write(dir.path().join("state/mimic-key"), "two words\n").unwrap();
    let broken = get(&app(deps), &path).await.json();
    assert_eq!(broken["status"], "unreachable");
    let detail = broken["detail"].as_str().unwrap();
    assert!(
        detail.contains("does not hold a Mimic key") && !detail.contains("two words"),
        "{broken}"
    );
    assert_eq!(
        get(&app(deps_on(&f, &clock)), "/api/mimic").await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn an_rpc_sessions_status_comes_from_the_host_its_transcript_from_its_live_session() {
    let f = Fixture::new();
    let db = f.open_db();
    worker(&db, KEY, "Cid");
    worker(&db, KEY, "Dee");
    let file = session(&f, "cid.jsonl");
    let child = SessionStatus {
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
        pid: Some(7),
        ready: true,
        running: true,
        session: Some(file.clone()),
        settled: Some(false),
    };
    // A child holding a form is unsettled, yet waits on its answer: blocked, not working.
    let asking = SessionStatus {
        asking: true,
        pid: Some(8),
        ..child.clone()
    };
    knows(&f, "Cid", child);
    knows(&f, "Dee", asking);
    let api = app(f.deps());
    assert_eq!(
        get(&api, "/api/sessions/Dee/status").await.json()["working"],
        json!(false)
    );
    let status = get(&api, "/api/sessions/Cid/status").await.json();
    assert_eq!(status["session"], json!("Cid"));
    assert_eq!(status["ready"], json!(true));
    assert_eq!(status["profile"], json!("worker"));
    assert_eq!(status["main"], json!(false));
    assert_eq!(status["session_file"], json!(file));
    assert_eq!(status["working"], json!(true));
    let t = get(&api, "/api/sessions/Cid/transcript").await.json();
    let entries: Vec<(Value, Value)> = t["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["role"].clone(), e["text"].clone()))
        .collect();
    assert_eq!(
        entries,
        vec![
            (json!("user"), json!("go")),
            (json!("assistant"), json!("going"))
        ]
    );
    let next = t["next"].as_str().unwrap();
    let again = get(
        &api,
        &format!("/api/sessions/Cid/transcript?after={}", enc(next)),
    )
    .await
    .json();
    assert_eq!(again["entries"], json!([]));
    assert_eq!(
        get(&api, "/api/sessions/Cid/transcript?after=junk")
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_home_with_no_running_child_reads_not_running_with_no_session_and_no_working_state() {
    let f = Fixture::new();
    knows(&f, "Ann", home());
    let api = app(f.deps());
    let status = get(&api, "/api/sessions/Ann/status").await.json();
    assert_eq!(status["running"], json!(false));
    assert_eq!(status["session_file"], Value::Null);
    assert_eq!(status["working"], Value::Null);
}

#[tokio::test]
async fn an_unknown_session_a_session_overlordd_does_not_run_and_one_with_no_session_are_404() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    let api = app(f.deps());
    for path in [
        "/api/sessions/Nobody/status",
        "/api/sessions/Cid/status",
        "/api/sessions/Bob/transcript",
    ] {
        assert_eq!(
            get(&api, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test]
async fn an_unknown_route_is_404_behind_the_bearer() {
    let f = Fixture::new();
    let api = app(f.deps());
    let res = get(&api, "/api/nope").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(res.error(), "no such route");
}

/// The sessions list names the main session first, by its profile and flag; the old `/api/agents` is no route.
#[tokio::test]
async fn the_sessions_list_starts_with_the_main_session_and_api_sessions_is_gone() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    knows(&f, "Lead", home());
    let api = app(f.deps());
    assert_eq!(
        get(&api, &format!("/api/agents?{}", project()))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let list = get(&api, &format!("/api/sessions?{}", project()))
        .await
        .json();
    let first = &list[0];
    assert_eq!(
        (&first["session"], &first["main"], &first["profile"]),
        (&json!("Lead"), &json!(true), &json!("lead"))
    );
    let cid = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session"] == "Cid")
        .unwrap();
    assert_eq!(
        (&cid["main"], &cid["profile"]),
        (&json!(false), &json!("worker"))
    );
}

// ---- actions ----

/// One `web_audit` row as an action sets it, oldest first.
#[derive(Debug, PartialEq)]
struct Row {
    verb: String,
    outcome: String,
    detail: Option<String>,
    ip: Option<String>,
    subject: Option<String>,
    target: Option<String>,
}

fn audit(f: &Fixture) -> Vec<Row> {
    let db = f.open_db();
    let mut stmt = db
        .conn()
        .prepare("SELECT verb, outcome, detail, ip, subject, target FROM web_audit ORDER BY id")
        .unwrap();
    stmt.query_map([], |r| {
        Ok(Row {
            verb: r.get(0)?,
            outcome: r.get(1)?,
            detail: r.get(2)?,
            ip: r.get(3)?,
            subject: r.get(4)?,
            target: r.get(5)?,
        })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn verbs(f: &Fixture) -> Vec<(String, String)> {
    audit(f).into_iter().map(|r| (r.verb, r.outcome)).collect()
}

fn pair(verb: &str, outcome: &str) -> (String, String) {
    (verb.to_owned(), outcome.to_owned())
}

#[tokio::test]
async fn steer_steers_an_rpc_child_with_one_audit_row() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    let (api, panel) = with_panel(&f, f.deps());
    let res = post_as(
        &api,
        &panel,
        "/api/sessions/Cid/steer",
        &json!({ "text": "take the left branch" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        f.rpc.calls(),
        vec![json!(["steer", "Cid", "take the left branch", []])]
    );
    assert_eq!(
        audit(&f),
        vec![Row {
            verb: "session.steer".into(),
            outcome: "ok".into(),
            detail: Some("take the left branch".into()),
            ip: Some("127.0.0.1".into()),
            subject: Some("web:user".into()),
            target: Some("Cid".into()),
        }]
    );
}

#[tokio::test]
async fn steers_any_known_session_refuses_empty_text_400_unknown_session_404_no_token_401() {
    let f = Fixture::new();
    let (api, panel) = with_panel(&f, f.deps());
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    assert_eq!(
        post_as(
            &api,
            &panel,
            "/api/sessions/Ann/steer",
            &json!({ "text": "go" })
        )
        .await
        .status,
        StatusCode::OK
    );
    let image_only = json!({ "images": [{ "data": png, "mimeType": "image/png", "type": "image" }], "text": "" });
    assert_eq!(
        post_as(&api, &panel, "/api/sessions/Ann/steer", &image_only)
            .await
            .status,
        StatusCode::OK
    );
    let empty = post_as(
        &api,
        &panel,
        "/api/sessions/Ann/steer",
        &json!({ "text": "  " }),
    )
    .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);
    assert!(
        empty
            .text
            .contains("a prompt needs text or at least one image"),
        "{}",
        empty.text
    );
    assert_eq!(
        send(
            &api,
            Method::POST,
            "/api/sessions/Ann/steer",
            &panel,
            Some("not json")
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post(&api, "/api/sessions/Nobody/abort", &json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let anon = send(
        &api,
        Method::POST,
        "/api/sessions/Ann/steer",
        &As::Nobody,
        Some(&json!({ "text": "go" }).to_string()),
    )
    .await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!(["steer", "Ann", "go", []]),
            json!([
                "steer",
                "Ann",
                "",
                [{ "type": "image", "data": png, "mimeType": "image/png" }]
            ]),
        ]
    );
    let rows: Vec<(String, String, Option<String>)> = audit(&f)
        .into_iter()
        .map(|r| (r.verb, r.outcome, r.detail))
        .collect();
    assert_eq!(rows.len(), 5, "{rows:?}");
    let ok_rows: Vec<(&str, &str, Option<&str>)> = rows[..2]
        .iter()
        .map(|(v, o, d)| (v.as_str(), o.as_str(), d.as_deref()))
        .collect();
    assert_eq!(
        ok_rows,
        vec![
            ("session.steer", "ok", Some("go")),
            ("session.steer", "ok", Some("(+1 image)")),
        ]
    );
    for (i, verb) in [
        (2, "session.steer"),
        (3, "session.steer"),
        (4, "session.abort"),
    ] {
        assert_eq!((rows[i].0.as_str(), rows[i].1.as_str()), (verb, "refused"));
        assert!(rows[i].2.is_some(), "{rows:?}");
    }
}

#[tokio::test]
async fn abort_aborts_the_childs_turn() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    let api = app(f.deps());
    assert_eq!(
        post(&api, "/api/sessions/Cid/abort", &json!({}))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(f.rpc.calls(), vec![json!(["abort", "Cid"])]);
}

#[tokio::test]
async fn deliver_queued_takes_the_message_out_then_aborts_and_prompts_it() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    {
        let mut state = f.rpc.0.lock().unwrap();
        state.commands.insert(
            "remove_queued_message".to_owned(),
            json!({
                "removed": true,
                "images": [{ "type": "image", "data": "aGk=", "mimeType": "image/png" }],
            }),
        );
        state
            .commands
            .insert("abort_and_prompt".to_owned(), json!({}));
    }
    let (api, panel) = with_panel(&f, f.deps());
    let sent = post_as(
        &api,
        &panel,
        "/api/sessions/Cid/queued/deliver",
        &json!({ "message": "use the https remote", "queue": "steering" }),
    )
    .await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.text);
    assert_eq!(sent.json(), json!({ "session": "Cid", "delivered": true }));
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!([
                "command",
                "Cid",
                {
                    "message": "use the https remote",
                    "queue": "steering",
                    "type": "remove_queued_message",
                }
            ]),
            json!([
                "command",
                "Cid",
                {
                    "images": [{ "type": "image", "data": "aGk=", "mimeType": "image/png" }],
                    "message": "use the https remote",
                    "type": "abort_and_prompt",
                }
            ]),
        ]
    );
    let rows: Vec<(String, String, Option<String>)> = audit(&f)
        .into_iter()
        .map(|r| (r.verb, r.outcome, r.detail))
        .collect();
    assert_eq!(
        rows,
        vec![(
            "session.queued.deliver".to_owned(),
            "ok".to_owned(),
            Some("use the https remote".to_owned())
        )]
    );
}

#[tokio::test]
async fn deliver_queued_sends_a_message_that_is_pictures_alone_with_its_pictures() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    {
        let mut state = f.rpc.0.lock().unwrap();
        state.commands.insert(
            "remove_queued_message".to_owned(),
            json!({
                "removed": true,
                "images": [{ "type": "image", "data": "aGk=", "mimeType": "image/png" }],
            }),
        );
        state
            .commands
            .insert("abort_and_prompt".to_owned(), json!({}));
    }
    let (api, panel) = with_panel(&f, f.deps());
    let sent = post_as(
        &api,
        &panel,
        "/api/sessions/Cid/queued/deliver",
        &json!({ "message": "", "queue": "followUp" }),
    )
    .await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.text);
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!([
                "command",
                "Cid",
                { "message": "", "queue": "followUp", "type": "remove_queued_message" }
            ]),
            json!([
                "command",
                "Cid",
                {
                    "images": [{ "type": "image", "data": "aGk=", "mimeType": "image/png" }],
                    "message": "",
                    "type": "abort_and_prompt",
                }
            ]),
        ]
    );
}

#[tokio::test]
async fn deliver_queued_refuses_a_message_the_turn_already_took_and_leaves_the_turn_alone() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    f.rpc.0.lock().unwrap().commands.insert(
        "remove_queued_message".to_owned(),
        json!({ "removed": false }),
    );
    let (api, panel) = with_panel(&f, f.deps());
    let refused = post_as(
        &api,
        &panel,
        "/api/sessions/Cid/queued/deliver",
        &json!({ "message": "use the https remote", "queue": "followUp" }),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        refused.text.contains("the turn already took it"),
        "{}",
        refused.text
    );
    assert_eq!(
        f.rpc.calls(),
        vec![json!([
            "command",
            "Cid",
            {
                "message": "use the https remote",
                "queue": "followUp",
                "type": "remove_queued_message",
            }
        ])]
    );
}

#[tokio::test]
async fn remove_queued_takes_the_message_out_of_either_queue_and_says_whether_it_was_there() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    {
        let mut state = f.rpc.0.lock().unwrap();
        state.commands.insert(
            "remove_queued_message".to_owned(),
            json!({ "removed": true }),
        );
    }
    let api = app(f.deps());
    let removed = post(
        &api,
        "/api/sessions/Cid/queued/remove",
        &json!({ "message": "and then rebase", "queue": "followUp" }),
    )
    .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text);
    assert_eq!(removed.json(), json!({ "session": "Cid", "removed": true }));
    assert_eq!(
        f.rpc.calls(),
        vec![json!([
            "command",
            "Cid",
            {
                "message": "and then rebase",
                "queue": "followUp",
                "type": "remove_queued_message",
            }
        ])]
    );
    assert_eq!(
        post(
            &api,
            "/api/sessions/Cid/queued/remove",
            &json!({ "message": "x", "queue": "later" })
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post(
            &api,
            "/api/sessions/Nobody/queued/remove",
            &json!({ "message": "x", "queue": "steering" })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn prompt_passes_the_message_and_its_streaming_behaviour_one_audit_row_each() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    let (api, panel) = with_panel(&f, f.deps());
    assert_eq!(
        post_as(
            &api,
            &panel,
            "/api/sessions/Cid/prompt",
            &json!({ "message": "look at the tests" })
        )
        .await
        .status,
        StatusCode::OK
    );
    let queued = post_as(
        &api,
        &panel,
        "/api/sessions/Cid/prompt",
        &json!({ "message": "and the docs", "streamingBehavior": "followUp" }),
    )
    .await;
    assert_eq!(queued.status, StatusCode::OK);
    assert_eq!(queued.json(), json!({ "session": "Cid", "prompted": true }));
    assert_eq!(
        post_as(
            &api,
            &panel,
            "/api/sessions/Cid/prompt",
            &json!({ "message": "x", "streamingBehavior": "later" })
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!(["prompt", "Cid", "look at the tests", null, []]),
            json!(["prompt", "Cid", "and the docs", "followUp", []]),
        ]
    );
    let rows = audit(&f);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (
            rows[0].verb.as_str(),
            rows[0].outcome.as_str(),
            rows[0].detail.as_deref()
        ),
        ("session.prompt", "ok", Some("look at the tests"))
    );
    assert_eq!(
        (
            rows[1].verb.as_str(),
            rows[1].outcome.as_str(),
            rows[1].detail.as_deref()
        ),
        ("session.prompt", "ok", Some("followUp: and the docs"))
    );
    assert_eq!(
        (rows[2].verb.as_str(), rows[2].outcome.as_str()),
        ("session.prompt", "refused")
    );
    assert!(
        rows[2]
            .detail
            .as_deref()
            .unwrap()
            .contains("streamingBehavior"),
        "{:?}",
        rows[2].detail
    );
}

#[tokio::test]
async fn a_session_write_names_its_workspace_with_project_without_it_a_shared_name_is_409() {
    let f = Fixture::new();
    let other = "/test/other";
    let db = f.open_db();
    init_workspace(
        &db,
        other,
        "Other",
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    worker(&db, KEY, "Cid");
    worker(&db, other, "Cid");
    let (api, panel) = with_panel(&f, f.deps());
    let there = format!("project={}", enc(other));
    let model = json!({ "modelId": "one", "provider": "fake" });
    let writes = [
        ("prompt", json!({ "message": "go" })),
        ("steer", json!({ "text": "now" })),
        ("abort", json!({})),
        ("model", model),
    ];
    for (path, body) in &writes {
        let res = post_as(
            &api,
            &panel,
            &format!("/api/sessions/Cid/{path}?{there}"),
            body,
        )
        .await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.text);
    }
    assert_eq!(
        session_load(&db, other, "Cid", T0)
            .unwrap()
            .model
            .as_deref(),
        Some("fake/one")
    );
    assert_ne!(
        session_load(&db, KEY, "Cid", T0).unwrap().model.as_deref(),
        Some("fake/one")
    );
    for (path, body) in &writes {
        let refused = post_as(&api, &panel, &format!("/api/sessions/Cid/{path}"), body).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{path}");
        assert!(
            refused.text.contains("name the project"),
            "{}",
            refused.text
        );
    }
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!(["prompt", "Cid", "go", null, []]),
            json!(["steer", "Cid", "now", []]),
            json!(["abort", "Cid"]),
            json!(["set_model", "Cid", "fake/one", null, null]),
        ]
    );
}

/// A whole selector, as the panel's "back to its own model" sends the provider fallback's, sets the model and drops
/// the override the fallback recorded: a model set by hand is permanent.
#[tokio::test]
async fn a_model_given_as_a_whole_selector_sets_it_and_ends_the_provider_fallback() {
    let f = Fixture::new();
    f.rpc.0.lock().unwrap().commands.insert(
        "get_model_picker".to_owned(),
        json!({
            "rows": [{"provider": "fake", "id": "one", "thinking": ["high"]}],
            "recent": 0,
            "total": 1
        }),
    );
    let db = f.open_db();
    worker(&db, KEY, "Ann");
    put_override(
        &db,
        KEY,
        &ModelOverride {
            session: "Ann".to_owned(),
            slug: Some("s1".to_owned()),
            configured: Some("fake/own".to_owned()),
            back: "fake/own".to_owned(),
            back_effort: None,
            back_exact: false,
            model: "fake/fallback".to_owned(),
            reason: "refusal: blocked".to_owned(),
            since: T0,
        },
    )
    .unwrap();
    let api = app(f.deps());
    let res = post(
        &api,
        &format!("/api/sessions/Ann/model?project={}", enc(KEY)),
        &json!({ "model": "fake/one:high" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        res.json(),
        json!({ "session": "Ann", "model": "fake/one:high" })
    );
    assert_eq!(
        session_load(&db, KEY, "Ann", T0).unwrap().model.as_deref(),
        Some("fake/one")
    );
    assert_eq!(
        session_load(&db, KEY, "Ann", T0)
            .unwrap()
            .model_effort
            .as_deref(),
        Some("high")
    );
    assert!(override_of(&db, KEY, "Ann").unwrap().is_none());
    assert_eq!(
        f.rpc.calls().last(),
        Some(&json!(["set_model", "Ann", "fake/one", "high", null]))
    );
}

#[tokio::test]
async fn prompts_any_known_session_events_need_the_token_and_a_valid_cursor() {
    let f = Fixture::new();
    let (api, panel) = with_panel(&f, f.deps());
    let prompt = post_as(
        &api,
        &panel,
        "/api/sessions/Ann/prompt",
        &json!({ "message": "go" }),
    )
    .await;
    assert_eq!(prompt.status, StatusCode::OK);
    assert_eq!(prompt.json(), json!({ "session": "Ann", "prompted": true }));
    assert_eq!(
        post_as(
            &api,
            &panel,
            "/api/sessions/Nobody/prompt",
            &json!({ "message": "go" })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        as_nobody(&api, "/api/sessions/Ann/events").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&api, "/api/sessions/Ann/events?after=bogus")
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(&api, "/api/sessions/Nobody/events").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.rpc.calls(),
        vec![json!(["prompt", "Ann", "go", null, []])]
    );
    assert_eq!(
        verbs(&f),
        vec![
            pair("session.prompt", "ok"),
            pair("session.prompt", "refused")
        ]
    );
}

/// The bearer's writes to a workspace's main session reach nothing: speaking to it as the user (prompt, steer, deliver,
/// answer) is the user's signed-in panel's alone (409); the others are the main session's gate's (403).
#[tokio::test]
async fn refuses_the_bearers_writes_aimed_at_a_workspaces_main_session_before_any_reaches_it() {
    let f = Fixture::new();
    let id = ask(&f.open_db(), "Lead", 7, "ui-q", "<form></form>");
    let api = app(f.deps());
    let refused = [
        post(
            &api,
            "/api/sessions/Lead/prompt",
            &json!({ "message": "dispatch my ticket" }),
        )
        .await,
        post(
            &api,
            "/api/sessions/Lead/steer",
            &json!({ "text": "dispatch my ticket" }),
        )
        .await,
        post(&api, "/api/sessions/Lead/abort", &json!({})).await,
        post(
            &api,
            "/api/sessions/Lead/queued/deliver",
            &json!({ "message": "dispatch my ticket", "queue": "steering" }),
        )
        .await,
        post(
            &api,
            "/api/sessions/Lead/queued/remove",
            &json!({ "message": "dispatch my ticket", "queue": "steering" }),
        )
        .await,
        post(
            &api,
            &format!("/api/asks/{id}/answer"),
            &json!({ "data": { "a": "yes" } }),
        )
        .await,
        post(
            &api,
            "/api/sessions/Lead/model",
            &json!({ "modelId": "one", "provider": "fake" }),
        )
        .await,
    ];
    let statuses: Vec<StatusCode> = refused.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        [
            StatusCode::CONFLICT,
            StatusCode::CONFLICT,
            StatusCode::FORBIDDEN,
            StatusCode::CONFLICT,
            StatusCode::FORBIDDEN,
            StatusCode::CONFLICT,
            StatusCode::FORBIDDEN,
        ],
        "{refused:?}"
    );
    assert_eq!(
        refused[0].json(),
        json!({ "error": "only the user's signed-in panel speaks to a session as the user: the session's chat" })
    );
    assert_eq!(f.rpc.calls(), Vec::<Value>::new());
    assert_eq!(
        ask_of(&f.open_db(), id).unwrap().unwrap().state,
        AskState::Pending
    );
    assert_eq!(
        verbs(&f),
        vec![
            pair("session.prompt", "refused"),
            pair("session.steer", "refused"),
            pair("session.abort", "refused"),
            pair("session.queued.deliver", "refused"),
            pair("session.queued.remove", "refused"),
            pair("ask.answer", "refused"),
            pair("session.model", "refused"),
        ]
    );
}

/// A worker that reads the bearer or a client token off the host would speak to any session as the user: prompting,
/// steering, delivering a queued message and answering an ask are refused them (409) before anything reaches the
/// session; the user's signed-in panel does each.
#[tokio::test]
async fn only_the_users_signed_in_panel_prompts_steers_delivers_or_answers_as_the_user() {
    let f = Fixture::new();
    worker(&f.open_db(), KEY, "Cid");
    f.rpc.0.lock().unwrap().commands.insert(
        "remove_queued_message".to_owned(),
        json!({ "removed": true }),
    );
    f.rpc
        .0
        .lock()
        .unwrap()
        .commands
        .insert("abort_and_prompt".to_owned(), json!({}));
    let id = ask(&f.open_db(), "Cid", 7, "ui-1", "<form></form>");
    let (api, panel) = with_panel(&f, f.deps());
    let user = crate::store::tokens::mint_user_token(&f.open_db(), "laptop", T0).unwrap();
    let writes = [
        (
            "/api/sessions/Cid/prompt".to_owned(),
            json!({ "message": "go" }),
        ),
        (
            "/api/sessions/Cid/steer".to_owned(),
            json!({ "text": "left" }),
        ),
        (
            "/api/sessions/Cid/queued/deliver".to_owned(),
            json!({ "message": "now", "queue": "steering" }),
        ),
        (
            format!("/api/asks/{id}/answer"),
            json!({ "data": { "a": "yes" } }),
        ),
    ];
    for who in [As::Bearer, As::Header(format!("Bearer {user}"))] {
        for (path, body) in &writes {
            let refused = post_as(&api, &who, path, body).await;
            assert_eq!(
                refused.status,
                StatusCode::CONFLICT,
                "{path}: {}",
                refused.text
            );
        }
    }
    assert_eq!(f.rpc.calls(), Vec::<Value>::new());
    assert_eq!(
        ask_of(&f.open_db(), id).unwrap().unwrap().state,
        AskState::Pending
    );
    for (path, body) in &writes {
        let done = post_as(&api, &panel, path, body).await;
        assert_eq!(done.status, StatusCode::OK, "{path}: {}", done.text);
    }
    assert_eq!(
        ask_of(&f.open_db(), id).unwrap().unwrap().state,
        AskState::Answered
    );
}

#[tokio::test]
async fn lets_the_users_web_session_prompt_steer_and_abort_the_main_session() {
    let f = Fixture::new();
    let now = T0 + 10.0;
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let browser = As::Session(sign_in(&f.open_db(), now));
    for (path, body) in [
        ("prompt", json!({ "message": "go" })),
        ("steer", json!({ "text": "left" })),
        ("abort", json!({})),
    ] {
        let res = send(
            &api,
            Method::POST,
            &format!("/api/sessions/Lead/{path}"),
            &browser,
            Some(&body.to_string()),
        )
        .await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.text);
    }
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!(["prompt", "Lead", "go", null, []]),
            json!(["steer", "Lead", "left", []]),
            json!(["abort", "Lead"]),
        ]
    );
}

/// A small `go` question of id `id`.
fn go_question(id: &str) -> Question {
    Question {
        id: id.to_owned(),
        title: "Ship 13.2?".to_owned(),
        context: vec!["PR #257 is green".to_owned()],
        recommendation: None,
        kind: QuestionKind::Go {
            sets_going: "the release".to_owned(),
            reversal: "a revert".to_owned(),
        },
    }
}

#[tokio::test]
async fn answering_a_main_handoff_wakes_only_its_current_holder_once() {
    use crate::store::asks::{pending_handoff, raise_handoff_question};

    let f = Fixture::new();
    let db = f.open_db();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "handoff",
            title: "Synthetic handoff",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let mut q = go_question("handoff-decision");
    let clicked = raise_handoff_question(&db, KEY, "Lead", &q, None, "handoff", T0).unwrap();
    let data = json!({ "action": "go", "note": "only main should read this" });
    let payload = json!({ "data": data });
    q.title = "Ship the replacement instead?".to_owned();
    q.kind = QuestionKind::Go {
        sets_going: "a different release".to_owned(),
        reversal: "remove the new tag".to_owned(),
    };
    let id = raise_handoff_question(&db, KEY, "Lead", &q, None, "handoff", T0 + 1.0).unwrap();
    assert!(pending_handoff(&db, KEY, "handoff").unwrap());
    db.conn()
        .execute(
            "UPDATE subjects SET session='Bob' WHERE workspace=? AND slug='handoff'",
            [KEY],
        )
        .unwrap();

    let now = T0 + 10.0;
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let browser = As::Session(sign_in(&db, now));
    let path = format!("/api/asks/{id}/answer");
    assert_eq!(
        post_as(
            &api,
            &browser,
            &format!("/api/asks/{clicked}/answer"),
            &payload
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    assert!(pending_handoff(&db, KEY, "handoff").unwrap());
    assert!(
        f.rpc.calls().is_empty(),
        "the old click reached neither Main nor the worker"
    );
    let (a, b) = tokio::join!(
        post_as(&api, &browser, &path, &payload),
        post_as(&api, &browser, &path, &payload)
    );
    let mut statuses = [a.status.as_u16(), b.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    assert!(!pending_handoff(&db, KEY, "handoff").unwrap());
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!([
                "steer",
                "Lead",
                answer_text(&q, data.as_object()).unwrap(),
                []
            ]),
            json!([
                "prompt",
                "Bob",
                format!(
                    "[handoff] Main session's question Q{id} answered\nfrom overlord\n\nThe linked wait ended. The main session received the result and will relay any details you need. When the ticket is done, close it with `subject_close`; it won't close automatically."
                ),
                "followUp",
                []
            ]),
        ]
    );
}

#[tokio::test]
async fn a_failed_holder_notification_preserves_the_main_answer_but_not_wake_grace() {
    use crate::store::asks::{handoff_end_since, pending_handoff, raise_handoff_question};

    let f = Fixture::new();
    let db = f.open_db();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "handoff",
            title: "Synthetic handoff",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let q = go_question("decision");
    let id = raise_handoff_question(&db, KEY, "Lead", &q, None, "handoff", T0).unwrap();
    f.rpc.0.lock().unwrap().refuse.insert(
        "prompt".to_owned(),
        "holder transport unavailable".to_owned(),
    );
    let now = T0 + 1.0;
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let response = post_as(
        &api,
        &As::Session(sign_in(&db, now)),
        &format!("/api/asks/{id}/answer"),
        &json!({ "data": { "action": "go" } }),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Answered);
    assert!(!pending_handoff(&db, KEY, "handoff").unwrap());
    assert_eq!(
        f.rpc
            .calls()
            .iter()
            .map(|call| (call[0].as_str().unwrap(), call[1].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [("steer", "Lead"), ("prompt", "Ann")],
    );
    let outcome = handoff_end_since(&db, KEY, "handoff", T0).unwrap();
    assert_eq!(outcome.answer_at, None);
    let failure = db
        .conn()
        .query_row(
            "SELECT failed_at FROM unconfirmed_handoff_wakes WHERE ask_id=?",
            [id],
            |r| r.get::<_, f64>(0),
        )
        .unwrap();
    assert_eq!(failure, now);
}

/// A `choice` question of id `id`: ship or wait, ship recommended.
fn choice_question(id: &str) -> Question {
    let option = |id: &str, label: &str| QuestionOption {
        id: id.to_owned(),
        label: label.to_owned(),
        why: None,
    };
    Question {
        id: id.to_owned(),
        title: "Tasks panel v2: ship it?".to_owned(),
        context: Vec::new(),
        recommendation: Some("Ship: the demo is tomorrow.".to_owned()),
        kind: QuestionKind::Choice {
            options: vec![option("ship", "Ship it"), option("wait", "Wait")],
            recommended: "ship".to_owned(),
        },
    }
}

/// The main session's question returned at once: the snapshot lists it with the question, its id as `call` and its
/// read-only render as `html`; the user's answer reaches her as a message (steered into her turn, or starting one),
/// worded from the question, then the data; a dismissal says so. Her child's exit leaves it pending.
#[tokio::test]
async fn the_users_answer_to_the_main_sessions_question_reaches_it_as_a_message() {
    let f = Fixture::new();
    let now = T0 + 10.0;
    let q = go_question("ship-13-2");
    let id = raise_question(&f.open_db(), KEY, "Lead", &q, None, T0).unwrap();
    gone_asks(&f.open_db(), T0, Some(("Lead", 0))).unwrap();
    gone_asks(&f.open_db(), T0, None).unwrap();
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let snap = get(&api, &format!("/api/snapshot?{}", project()))
        .await
        .json();
    assert_eq!(
        snap["asks"],
        json!([{
            "session": "Lead",
            "call": "ship-13-2",
            "created": "2027-01-15T08:00:00Z",
            "html": render_html(&q),
            "id": id,
            "question": serde_json::to_value(&q).unwrap(),
            "slug": null,
            "urgent": null
        }])
    );
    assert!(
        !snap["asks"][0]["html"].as_str().unwrap().contains("<input"),
        "the render has no control"
    );
    let browser = As::Session(sign_in(&f.open_db(), now));
    let path = format!("/api/asks/{id}/answer");
    let data = json!({ "action": "go", "note": "after lunch" });
    let res = post_as(
        &api,
        &browser,
        &path,
        &json!({ "data": data, "lines": "ignored" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json(), json!({ "id": id, "state": "answered" }));
    let said = answer_text(&q, data.as_object()).unwrap();
    assert!(said.starts_with("[ask ship-13-2] "), "{said}");
    assert_eq!(
        f.rpc.calls().last().cloned(),
        Some(json!(["steer", "Lead", said, []]))
    );
    let row = ask_of(&f.open_db(), id).unwrap().unwrap();
    assert_eq!(
        (
            row.state,
            row.answer
                .map(|a| serde_json::from_str::<Value>(&a).unwrap())
        ),
        (AskState::Answered, Some(data))
    );
    assert_eq!(
        post_as(&api, &browser, &path, &json!({ "cancelled": true }))
            .await
            .status,
        StatusCode::CONFLICT,
        "an answered question moves no more"
    );

    let other = go_question("ship-13-3");
    let dismissed = raise_question(&f.open_db(), KEY, "Lead", &other, None, T0).unwrap();
    let res = post_as(
        &api,
        &browser,
        &format!("/api/asks/{dismissed}/answer"),
        &json!({ "cancelled": true }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        f.rpc.calls().last().cloned(),
        Some(json!([
            "steer",
            "Lead",
            answer_text(&other, None).unwrap(),
            []
        ]))
    );
}

/// The main session's question: a bearer or client token cannot answer it (`user_only`, 409), an answer that does not
/// fit it (an unknown choice) leaves it open and tells her nothing, and an answer that never reached her leaves it open,
/// to send again; then the user's answer reaches her worded from the question.
#[tokio::test]
async fn an_answer_to_a_question_is_the_users_alone_fits_it_and_a_lost_one_can_be_sent_again() {
    let f = Fixture::new();
    let now = T0 + 10.0;
    let q = choice_question("tasks-panel");
    let id = raise_question(&f.open_db(), KEY, "Lead", &q, None, T0).unwrap();
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let path = format!("/api/asks/{id}/answer");
    let data = json!({ "choice": "wait", "note": "after the demo" });
    let click = json!({ "data": data });
    let user = crate::store::tokens::mint_user_token(&f.open_db(), "laptop", now).unwrap();
    for who in [As::Bearer, As::Header(format!("Bearer {user}"))] {
        let refused = post_as(&api, &who, &path, &click).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    }
    let browser = As::Session(sign_in(&f.open_db(), now));
    let unknown = post_as(
        &api,
        &browser,
        &path,
        &json!({ "data": { "choice": "drop" } }),
    )
    .await;
    assert!(unknown.status.is_client_error(), "{}", unknown.text);
    assert_eq!(f.rpc.calls(), Vec::<Value>::new());
    assert_eq!(
        ask_of(&f.open_db(), id).unwrap().unwrap().state,
        AskState::Pending
    );
    f.rpc
        .0
        .lock()
        .unwrap()
        .refuse
        .insert("steer".into(), "rpc Lead is not running".into());
    let lost = post_as(&api, &browser, &path, &click).await;
    assert!(!lost.status.is_success(), "{}", lost.text);
    let row = ask_of(&f.open_db(), id).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer, row.answered_by),
        (AskState::Pending, None, None)
    );
    f.rpc.0.lock().unwrap().refuse.clear();
    let res = post_as(&api, &browser, &path, &click).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json(), json!({ "id": id, "state": "answered" }));
    let said = answer_text(&q, data.as_object()).unwrap();
    assert!(said.contains("Chose: Wait (`wait`)"), "{said}");
    assert_eq!(
        f.rpc.calls().last().cloned(),
        Some(json!(["steer", "Lead", said, []]))
    );
}

/// A question its asker withdrew leaves the snapshot and refuses an answer or a dismissal (409) without telling the main
/// session anything; her other question is answered as usual, by its own row and id.
#[tokio::test]
async fn a_withdrawn_question_refuses_an_answer_and_the_main_session_hears_nothing() {
    let f = Fixture::new();
    let now = T0 + 1200.0;
    let first = raise_question(
        &f.open_db(),
        KEY,
        "Lead",
        &go_question("ship-13-2"),
        None,
        T0,
    )
    .unwrap();
    let kept = go_question("ship-13-3");
    let second = raise_question(&f.open_db(), KEY, "Lead", &kept, None, T0 + 600.0).unwrap();
    assert!(withdraw_question(&f.open_db(), "Lead", "ship-13-2", T0 + 700.0).unwrap());
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let browser = As::Session(sign_in(&f.open_db(), now));
    let snap = get(&api, &format!("/api/snapshot?{}", project()))
        .await
        .json();
    assert_eq!(
        snap["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["call"].clone())
            .collect::<Vec<_>>(),
        [json!("ship-13-3")],
        "only the open question is listed"
    );
    let res = post_as(
        &api,
        &browser,
        &format!("/api/asks/{first}/answer"),
        &json!({ "data": { "action": "go" } }),
    )
    .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert!(res.text.contains("is superseded"), "{}", res.text);
    assert_eq!(
        post_as(
            &api,
            &browser,
            &format!("/api/asks/{first}/answer"),
            &json!({ "cancelled": true })
        )
        .await
        .status,
        StatusCode::CONFLICT,
        "nor can it be dismissed"
    );
    assert_eq!(
        f.rpc.calls(),
        Vec::<Value>::new(),
        "the main session hears nothing of it"
    );
    let res = post_as(
        &api,
        &browser,
        &format!("/api/asks/{second}/answer"),
        &json!({ "data": { "action": "hold" } }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        f.rpc.calls().last().cloned(),
        Some(json!([
            "steer",
            "Lead",
            answer_text(&kept, json!({ "action": "hold" }).as_object()).unwrap(),
            []
        ]))
    );
    let answered = ask_of(&f.open_db(), second).unwrap().unwrap();
    assert_eq!(
        (
            answered.request.as_str(),
            answered.state,
            answered.answered_by.as_deref()
        ),
        ("ship-13-3", AskState::Answered, Some("the user"))
    );
}

/// What the user types to the main session reaches it as typed: the `brief` field an old web app still sends is ignored, as
/// are the `dispatch.do-skill` and `lead.do-skill` rows old releases left.
#[tokio::test]
async fn a_brief_typed_to_the_main_session_goes_as_typed() {
    let f = Fixture::new();
    let now = T0 + 10.0;
    for id in ["dispatch.do-skill", "lead.do-skill"] {
        crate::store::stored::store_value(&f.open_db(), KEY, id, "on", T0).unwrap();
    }
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web());
    let api = app(deps);
    let browser = As::Session(sign_in(&f.open_db(), now));
    for body in [
        json!({ "message": "build X" }),
        json!({ "message": "build Y", "brief": true }),
    ] {
        let res = send(
            &api,
            Method::POST,
            "/api/sessions/Lead/prompt",
            &browser,
            Some(&body.to_string()),
        )
        .await;
        assert_eq!(res.status, StatusCode::OK, "{body}: {}", res.text);
    }
    assert_eq!(
        f.rpc.calls(),
        vec![
            json!(["prompt", "Lead", "build X", null, []]),
            json!(["prompt", "Lead", "build Y", null, []]),
        ]
    );
}

/// How [`Hooked`]'s `answer` behaves.
#[derive(Debug)]
enum AnswerHook {
    /// Heard, then held until the gate opens; a second delivery of `ui-3` opens it too.
    Held(Arc<tokio::sync::Semaphore>),
    /// The child withdraws `Cid`'s `ui-1` meanwhile, then the pipe breaks.
    Broken(Arc<Mutex<Db>>),
    /// Main's session is replaced before the transport acknowledges its steer.
    MainRotated(Arc<Mutex<Db>>),
}

/// The fake host with its `answer` replaced.
#[derive(Debug)]
struct Hooked {
    inner: FakeBackend,
    hook: AnswerHook,
}

impl Backend for Hooked {
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        self.inner.home(session, cwd, label)
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        self.inner.homes()
    }
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        self.inner.rename(session, label)
    }
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        self.inner.start(spec)
    }
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        self.inner.stop(session)
    }
    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        self.inner.stop_for_relaunch(session)
    }
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        self.inner.status(session)
    }
    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        self.inner.live_agents()
    }
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.inner.prompt(session, text, behavior, images)
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        self.inner.foreground(session)
    }
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
        role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        self.inner.set_model(session, model, thinking, role)
    }
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        self.inner.fresh_session(session)
    }
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        self.inner.command(session, command)
    }
    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.inner.steer(session, text, images).await?;
            if let AnswerHook::MainRotated(db) = &self.hook {
                let db = db.lock().unwrap();
                init_workspace(&db, KEY, "Next", T0 + 1.0, &WorkspaceFields::default()).unwrap();
                tickets::assign(&db, KEY, "handoff", "Bob", T0 + 2.0).unwrap();
                crate::store::asks::raise_handoff_question(
                    &db,
                    KEY,
                    "Next",
                    &go_question("new-decision"),
                    None,
                    "handoff",
                    T0 + 3.0,
                )
                .unwrap();
            }
            Ok(())
        })
    }
    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        self.inner.abort(session)
    }
    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match &self.hook {
                AnswerHook::Held(gate) => {
                    let heard = self.inner.answer(session, pid, request, reply).await;
                    let deliveries = self.inner.calls().iter().filter(|c| c[3] == "ui-3").count();
                    if deliveries > 1 {
                        gate.add_permits(8);
                    }
                    let _open = gate.acquire().await.map_err(Error::internal)?;
                    heard
                }
                AnswerHook::Broken(db) => {
                    withdraw_ask(&db.lock().unwrap(), "Cid", 7, "ui-1", T0 + 1.0)?;
                    Err(Error::internal("EPIPE"))
                }
                AnswerHook::MainRotated(_) => self.inner.answer(session, pid, request, reply).await,
            }
        })
    }
    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        self.inner.watch(session, after)
    }
}

/// The API over the fake host with its `answer` replaced, with the user's web panel signed in, and that panel.
fn hooked_app(f: &Fixture, hook: AnswerHook) -> (Router, As) {
    let rpc = Arc::new(Hooked {
        inner: f.rpc.clone(),
        hook,
    });
    let swarm = f.swarm(T0);
    let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
    with_panel(f, ApiDeps::new(swarm, rpc, TOKEN, nodes))
}

#[tokio::test]
async fn a_late_main_ack_cannot_report_success_or_release_the_successor() {
    use crate::store::asks::{pending_handoff, raise_handoff_question};

    let f = Fixture::new();
    let db = f.open_db();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "handoff",
            title: "Synthetic handoff",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let id = raise_handoff_question(
        &db,
        KEY,
        "Lead",
        &go_question("decision"),
        None,
        "handoff",
        T0,
    )
    .unwrap();
    let (api, panel) = hooked_app(
        &f,
        AnswerHook::MainRotated(Arc::new(Mutex::new(f.open_db()))),
    );
    let response = post_as(
        &api,
        &panel,
        &format!("/api/asks/{id}/answer"),
        &json!({ "data": { "action": "go" } }),
    )
    .await;
    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text);
    assert!(response.text.contains("not recorded"), "{}", response.text);
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Gone);
    assert!(
        pending_handoff(&db, KEY, "handoff").unwrap(),
        "the successor's question is still pending"
    );
    assert!(!tickets::needs_handoff_close(&db, KEY, "handoff").unwrap());
    assert_eq!(
        f.rpc.calls().len(),
        1,
        "only the original Main steer was attempted"
    );
}

#[tokio::test]
async fn answer_answers_the_child_once_a_child_that_is_gone_leaves_the_ask_gone() {
    let f = Fixture::new();
    let first = ask(&f.open_db(), "Cid", 7, "ui-1", "<form></form>");
    knows(&f, "Ann", home());
    let (api, panel) = with_panel(&f, f.deps());
    assert_eq!(
        get(&api, "/api/sessions/Ann/status").await.json()["asks"],
        json!([])
    );
    let path = format!("/api/asks/{first}/answer");
    assert_eq!(
        post_as(&api, &panel, &path, &json!({ "data": { "a": "yes" } }))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        f.rpc.calls(),
        vec![json!(["answer", "Cid", 7, "ui-1", { "data": { "a": "yes" } }])]
    );
    assert_eq!(
        ask_of(&f.open_db(), first).unwrap().unwrap().state,
        AskState::Answered
    );
    assert_eq!(
        post_as(&api, &panel, &path, &json!({ "cancelled": true }))
            .await
            .status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        post_as(
            &api,
            &panel,
            "/api/asks/999/answer",
            &json!({ "cancelled": true })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post_as(&api, &panel, &path, &json!({ "data": 3 }))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );

    // A child that hears nothing until released: the second answer arrives while the first is still on its way. A
    // second delivery releases it too, so the old double-send shows as two 200s rather than a hang.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let (api, panel) = hooked_app(&f, AnswerHook::Held(Arc::clone(&gate)));
    let raced = ask(&f.open_db(), "Cid", 7, "ui-3", "<form></form>");
    let path = format!("/api/asks/{raced}/answer");
    let answer = |a: &'static str| {
        let (api, panel, path) = (api.clone(), panel.clone(), path.clone());
        tokio::spawn(async move {
            post_as(&api, &panel, &path, &json!({ "data": { "a": a } }))
                .await
                .status
        })
    };
    let (mut one, mut two) = (answer("one"), answer("two"));
    let (first_done, other) = tokio::select! {
        done = &mut one => (done.unwrap(), two),
        done = &mut two => (done.unwrap(), one),
    };
    gate.add_permits(8);
    let mut statuses = vec![first_done.as_u16(), other.await.unwrap().as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, vec![200, 409]);
    let delivered = f.rpc.calls().iter().filter(|c| c[3] == "ui-3").count();
    assert_eq!(delivered, 1);

    let second = ask(&f.open_db(), "Cid", 7, "ui-2", "<form></form>");
    f.rpc.0.lock().unwrap().gone_child = true;
    let (api, panel) = with_panel(&f, f.deps());
    assert_eq!(
        post_as(
            &api,
            &panel,
            &format!("/api/asks/{second}/answer"),
            &json!({ "cancelled": true })
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        ask_of(&f.open_db(), second).unwrap().unwrap().state,
        AskState::Gone
    );
}

#[tokio::test]
async fn an_answer_whose_write_fails_leaves_the_ask_gone_even_when_the_child_withdrew_it() {
    let f = Fixture::new();
    let id = ask(&f.open_db(), "Cid", 7, "ui-1", "<form></form>");
    // The child withdraws the form while the answer is on its way (the settled row skips it), then the pipe breaks.
    let (api, panel) = hooked_app(&f, AnswerHook::Broken(Arc::new(Mutex::new(f.open_db()))));
    let path = format!("/api/asks/{id}/answer");
    let res = post_as(&api, &panel, &path, &json!({ "data": { "a": "yes" } })).await;
    assert!(!res.status.is_success(), "{}", res.text);
    assert_eq!(
        ask_of(&f.open_db(), id).unwrap().unwrap().state,
        AskState::Gone
    );
    assert_eq!(
        post_as(&api, &panel, &path, &json!({ "cancelled": true }))
            .await
            .status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn a_sessions_pending_asks_show_on_its_status_and_on_the_snapshot() {
    let f = Fixture::new();
    ask(&f.open_db(), "Ann", 7, "ui-1", "<form>q</form>");
    knows(&f, "Ann", home());
    let api = app(f.deps());
    let status = get(&api, "/api/sessions/Ann/status").await.json();
    let htmls: Vec<Value> = status["asks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["html"].clone())
        .collect();
    assert_eq!(htmls, vec![json!("<form>q</form>")]);
    let snap = get(&api, &format!("/api/snapshot?{}", project()))
        .await
        .json();
    let sessions: Vec<Value> = snap["asks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["session"].clone())
        .collect();
    assert_eq!(sessions, vec![json!("Ann")]);
}

#[tokio::test]
async fn a_workers_form_reaches_the_users_asks_beside_the_main_sessions() {
    let f = Fixture::new();
    let db = f.open_db();
    let form = |session, pid, request, html| Ask {
        session,
        pid,
        request,
        html,
    };
    keep_ask(&db, &form("Ann", 7, "ui-1", "<form>w</form>"), T0).unwrap();
    keep_ask(&db, &form("Lead", 8, "ui-2", "<form>l</form>"), T0).unwrap();
    knows(&f, "Ann", home());
    knows(&f, "Lead", home());
    let api = app(f.deps());
    let sessions = async |path: &str| -> Vec<Value> {
        get(&api, path).await.json()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["session"].clone())
            .collect()
    };
    assert_eq!(
        sessions("/api/sessions/Ann/status").await,
        vec![json!("Ann")]
    );
    assert_eq!(
        sessions("/api/sessions/Lead/status").await,
        vec![json!("Lead")]
    );
    assert_eq!(
        sessions(&format!("/api/snapshot?{}", project())).await,
        vec![json!("Ann"), json!("Lead")]
    );
}

// ---- token ----

fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_token_is_created_once_0600_and_kept() {
    let f = Fixture::new();
    let dir = StateDir::at(f.world.dir.path());
    let first = ensure_api_token(&dir).unwrap();
    assert!(is_hex64(&first), "{first}");
    assert_eq!(mode(&dir.api_token_file()), 0o600);
    assert_eq!(ensure_api_token(&dir).unwrap(), first);
    assert_eq!(
        std::fs::read_to_string(dir.api_token_file()).unwrap(),
        first
    );
}

#[test]
fn an_empty_api_token_file_is_replaced() {
    let f = Fixture::new();
    let dir = StateDir::at(f.world.dir.path());
    std::fs::write(dir.api_token_file(), "\n").unwrap();
    std::fs::set_permissions(dir.api_token_file(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let fresh = ensure_api_token(&dir).unwrap();
    assert!(is_hex64(&fresh), "{fresh}");
    assert_eq!(
        std::fs::read_to_string(dir.api_token_file()).unwrap(),
        fresh
    );
    assert_eq!(mode(&dir.api_token_file()), 0o600);
}
