//! The panel's actions as API routes: each change read back, audited once, 404 on an unknown
//! id, gated.
//!
//! Left out: "pauses a ticket…", "start assigns a ticket, and resumes a paused one…" and "start lifts Bun's idle
//! timeout…": the light ticket model has no ticket state, and `POST /tickets/{slug}/pause|start` are not ported.
//! Deviations kept in the ported cases: a change is read back through the stores rather than `GET /tickets`,
//! `/todos` and `/snapshot` (other groups' routes); delete takes an open held ticket off its session first, in one go
//! (where TS said `pause first`); the aside and hand-off cases read the notices off a recording notify; investigate's
//! status line is the new ticket's body.

use crate::tests::api_support;
use crate::vigie::client::VIGIE_USER_CALLER;

use std::sync::Arc;

use crate::api::ApiDeps;
use crate::notice::RecordingNotify;
use crate::pins::{PinInput, Store};
use crate::processes::files::{
    Admit, Heartbeat, Request, list_requests, processes_dir, write_admit, write_heartbeat,
    write_request,
};
use crate::processes::load::Load;
use crate::processes::measure::HostLoad;
use crate::store::sessions::record_pane_read;
use crate::store::tickets::{self, NewTicket};
use api_support::{
    As, Fixture, KEY, Session, T0, TOKEN, app, audit_rows, get, post, send, sign_in,
};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::levels::Level;
use overlord_db::Db;
use overlord_node_proto::session::SessionStatus;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const P: &str = "project=%2Ftest%2Fworkspace";
const NOW: f64 = T0 + 10.0;

/// The notices the panel sends, by `(session, text)`.
type Told = Arc<RecordingNotify>;

/// A child running and in a turn.
fn working() -> SessionStatus {
    SessionStatus {
        running: true,
        ready: true,
        session: None,
        settled: Some(false),
        pid: Some(7),
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
    }
}

/// A home with none running.
fn stopped() -> SessionStatus {
    SessionStatus {
        running: false,
        ready: false,
        session: None,
        settled: None,
        pid: None,
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
    }
}

struct T {
    f: Fixture,
    app: Router,
    db: Db,
    told: Told,
    session: Session,
}

impl T {
    fn new() -> T {
        let f = Fixture::new();
        {
            let mut s = f.rpc.0.lock().unwrap();
            s.children.insert("Ann".into(), Some(stopped()));
            s.children.insert("Lead".into(), Some(working()));
        }
        let told = Told::default();
        let mut swarm = f.swarm(NOW);
        swarm.notify = Arc::<RecordingNotify>::clone(&told);
        let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
        let mut deps = ApiDeps::new(swarm, Arc::new(f.rpc.clone()), TOKEN, nodes);
        deps.web = Some(Fixture::web(true));
        let db = f.open_db();
        let session = sign_in(&db, NOW);
        T {
            app: app(deps),
            db,
            told,
            session,
            f,
        }
    }

    async fn get(&self, path: &str) -> Value {
        let res = get(&self.app, &format!("/api{path}")).await;
        assert_eq!(res.status, StatusCode::OK, "GET {path}: {}", res.text);
        res.json()
    }

    async fn post(&self, path: &str, body: &Value) -> api_support::Answer {
        post(&self.app, &format!("/api{path}"), body).await
    }

    async fn as_user(&self, path: &str, body: &Value) -> api_support::Answer {
        send(
            &self.app,
            Method::POST,
            &format!("/api{path}"),
            &As::Session(self.session.clone()),
            Some(&body.to_string()),
        )
        .await
    }

    /// The newest audit row: `(verb, target, outcome)`.
    fn last_audit(&self) -> (String, Option<String>, String) {
        let (_, verb, target, outcome, _) = audit_rows(&self.db).into_iter().next().unwrap();
        (verb, target, outcome)
    }

    fn ticket(&self, slug: &str, title: &str, session: Option<&str>) {
        tickets::add(
            &self.db,
            KEY,
            &NewTicket {
                slug,
                title,
                session,
                ..NewTicket::default()
            },
            T0,
        )
        .unwrap();
    }
}

fn empty() -> Value {
    json!({})
}

fn audited(verb: &str, outcome: &str) -> (String, String) {
    (verb.to_owned(), outcome.to_owned())
}

fn verb_outcome(t: &T) -> (String, String) {
    let (verb, _, outcome) = t.last_audit();
    (verb, outcome)
}

#[tokio::test]
async fn sessions_lists_the_main_session_and_every_session_a_stopped_or_unknown_one_as_not_running()
{
    let t = T::new();
    t.ticket("s1", "", Some("Ann"));
    assert_eq!(
        t.get(&format!("/sessions?{P}")).await,
        json!([
            { "session": "Lead", "profile": "lead", "main": true, "ticket": null, "running": true, "working": true, "pid": 7 },
            { "session": "Ann", "profile": "worker", "main": false, "ticket": "s1", "running": false, "working": null, "pid": null },
            { "session": "Bob", "profile": "worker", "main": false, "ticket": null, "running": false, "working": null, "pid": null },
        ])
    );
}

#[tokio::test]
async fn deallocates_a_ticket_back_to_the_queue() {
    let t = T::new();
    t.ticket("s1", "", Some("Ann"));
    let res = t
        .post(&format!("/tickets/s1/deallocate?{P}"), &empty())
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["session"], Value::Null);
    assert_eq!(tickets::get(&t.db, KEY, "s1").unwrap().session, None);
    assert_eq!(verb_outcome(&t), audited("ticket.deallocate", "ok"));
    let missing = t
        .post(&format!("/tickets/nope/deallocate?{P}"), &empty())
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deletes_a_held_ticket_taking_it_off_its_session_first() {
    let t = T::new();
    t.ticket("s1", "", Some("Ann"));
    let res = t.post(&format!("/tickets/s1/delete?{P}"), &empty()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json(), json!({ "removed": "s1" }));
    // The session is released, and the ticket is gone, in one action.
    assert_eq!(tickets::list(&t.db, KEY).unwrap(), []);
    assert_eq!(tickets::open_of_session(&t.db, KEY, "Ann").unwrap(), []);
    assert_eq!(verb_outcome(&t), audited("ticket.delete", "ok"));
    let gone = t.post(&format!("/tickets/s1/delete?{P}"), &empty()).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deletes_a_free_ticket_and_a_closed_held_one() {
    let t = T::new();
    t.ticket("s1", "", None);
    t.ticket("s2", "", Some("Ann"));
    tickets::close(&t.db, KEY, "s2", "Lead", "done", NOW).unwrap();
    assert_eq!(
        t.post(&format!("/tickets/s1/delete?{P}"), &empty())
            .await
            .json(),
        json!({ "removed": "s1" })
    );
    // A closed ticket deletes without a session dance: closing already freed it.
    let res = t.post(&format!("/tickets/s2/delete?{P}"), &empty()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json(), json!({ "removed": "s2" }));
    assert_eq!(tickets::list(&t.db, KEY).unwrap(), []);
}

#[tokio::test]
async fn an_unknown_ticket_is_404_audited_refused() {
    let t = T::new();
    let res = t
        .post(&format!("/tickets/nope/deallocate?{P}"), &empty())
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(
        t.last_audit(),
        (
            "ticket.deallocate".to_owned(),
            Some("nope".to_owned()),
            "refused".to_owned()
        )
    );
}

#[tokio::test]
async fn an_aside_close_tells_the_main_session_one_line() {
    let t = T::new();
    t.ticket("s1", "Fix it", Some("Ann"));
    let res = t
        .post(
            &format!("/tickets/s1/aside?{P}"),
            &json!({ "action": "close" }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json(), json!({ "sent": true }));
    let told = t.told.sent.lock().unwrap().clone();
    assert_eq!(
        told,
        [(
            "Lead".to_owned(),
            "[panel] close s1: Fix it\nfrom the user".to_owned()
        )]
    );
    assert_eq!(verb_outcome(&t), audited("ticket.aside", "ok"));
    let missing = t
        .post(
            &format!("/tickets/nope/aside?{P}"),
            &json!({ "action": "close" }),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

/// A to-do as Vigie answers it: with its `tickets`.
fn todo_json(id: &str, state: &str) -> Value {
    let mut todo = api_support::todo(id, state);
    todo["tickets"] = json!([{"workspace": "/other", "slug": "fix-it", "closed": false}]);
    todo
}

/// `T` with a fake Vigie on.
fn vigie_t() -> (T, FakeVigie) {
    let t = T::new();
    let fake = t.f.vigie();
    (t, fake)
}

fn not_found(fake: &FakeVigie, method: &str, path: &str) {
    fake.route(
        method,
        path,
        Answer::json(404, &json!({ "error": "no such todo ZZZ" })),
    );
}

#[tokio::test]
async fn a_todo_action_is_refused_while_vigie_is_off_and_audited_refused() {
    let t = T::new();
    let res = t
        .post(&format!("/todos/a1/state?{P}"), &json!({ "state": "done" }))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert!(res.error().starts_with("to-dos are off"), "{}", res.error());
    assert_eq!(verb_outcome(&t), audited("todo.state", "refused"));
}

#[tokio::test]
async fn sets_a_todo_s_state_forwards_it_audits_it_and_passes_a_refusal_through() {
    let (t, fake) = vigie_t();
    fake.route(
        "POST",
        "/v1/todos/a1/state",
        Answer::json(200, &todo_json("a1", "done")),
    );
    let res = t
        .post(&format!("/todos/a1/state?{P}"), &json!({ "state": "done" }))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json()["state"], "done");
    assert!(!res.text.contains("tickets"), "{}", res.text);
    let sent = fake.requests_to("POST", "/v1/todos/a1/state");
    assert_eq!(sent[0].json(), json!({ "state": "done" }));
    assert_eq!(sent[0].header("vigie-caller"), Some(VIGIE_USER_CALLER));
    let (_, verb, target, outcome, detail) = audit_rows(&t.db).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), target, outcome.as_str(), detail.as_deref()),
        ("todo.state", Some("todo a1".to_owned()), "ok", Some("done"))
    );

    not_found(&fake, "POST", "/v1/todos/ZZZ/state");
    let missing = t
        .post(
            &format!("/todos/ZZZ/state?{P}"),
            &json!({ "state": "done" }),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(verb_outcome(&t), audited("todo.state", "refused"));

    let before = fake.requests().len();
    let delegating = t
        .post(
            &format!("/todos/a1/state?{P}"),
            &json!({ "state": "delegating" }),
        )
        .await;
    assert_eq!(delegating.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        fake.requests().len(),
        before,
        "a bad state is not forwarded"
    );
}

#[tokio::test]
async fn postpones_a_todo_audits_the_window_and_passes_a_refusal_through() {
    let (t, fake) = vigie_t();
    fake.route(
        "POST",
        "/v1/todos/a1/postpone",
        Answer::json(200, &todo_json("a1", "postponed")),
    );
    let res = t
        .post(
            &format!("/todos/a1/postpone?{P}"),
            &json!({ "window": "1d" }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        fake.requests_to("POST", "/v1/todos/a1/postpone")[0].json(),
        json!({ "window": "1d" })
    );
    let (_, verb, _, outcome, detail) = audit_rows(&t.db).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), outcome.as_str(), detail.as_deref()),
        ("todo.postpone", "ok", Some("1d"))
    );
    not_found(&fake, "POST", "/v1/todos/ZZZ/postpone");
    let missing = t
        .post(
            &format!("/todos/ZZZ/postpone?{P}"),
            &json!({ "window": "1d" }),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sets_a_todo_s_level_audits_the_move_and_undo_is_forwarded() {
    let (t, fake) = vigie_t();
    let mut high = todo_json("a1", "new");
    high["level"] = json!("HIGH");
    fake.route("POST", "/v1/todos/a1/level", Answer::json(200, &high));
    let res = t
        .post(&format!("/todos/a1/level?{P}"), &json!({ "level": "HIGH" }))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json()["level"], json!("HIGH"));
    let (_, verb, target, outcome, detail) = audit_rows(&t.db).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), target, outcome.as_str(), detail.as_deref()),
        (
            "todo.level",
            Some("todo a1".to_owned()),
            "ok",
            Some("→HIGH")
        )
    );
    fake.route(
        "POST",
        "/v1/todos/a1/undo",
        Answer::json(200, &todo_json("a1", "new")),
    );
    let undone = t.post(&format!("/todos/a1/undo?{P}"), &empty()).await;
    assert_eq!(undone.status, StatusCode::OK, "{}", undone.text);
    assert_eq!(fake.requests_to("POST", "/v1/todos/a1/undo")[0].body, "");
    assert_eq!(verb_outcome(&t), audited("todo.undo", "ok"));
    let bad = t
        .post(
            &format!("/todos/a1/level?{P}"),
            &json!({ "level": "URGENT" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    not_found(&fake, "POST", "/v1/todos/ZZZ/level");
    let missing = t
        .post(&format!("/todos/ZZZ/level?{P}"), &json!({ "level": "LOW" }))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

async fn bulk(t: &T, body: Value) -> api_support::Answer {
    t.post(&format!("/todos/bulk?{P}"), &body).await
}

/// Every audit row, oldest first: `(verb, target, outcome, detail)`.
fn bulk_rows(t: &T) -> Vec<(String, String, String, String)> {
    let mut rows: Vec<_> = audit_rows(&t.db)
        .into_iter()
        .map(|(_, verb, target, outcome, detail)| {
            (
                verb,
                target.unwrap_or_default(),
                outcome,
                detail.unwrap_or_default(),
            )
        })
        .collect();
    rows.reverse();
    rows
}

#[tokio::test]
async fn a_bulk_action_is_forwarded_whole_and_audits_each_id_as_its_own_route_would() {
    let (t, fake) = vigie_t();
    fake.route(
        "POST",
        "/v1/todos/bulk",
        Answer::json(
            200,
            &json!({ "results": [
                { "id": "a", "ok": true, "todo": todo_json("a", "done") },
                { "id": "ZZZ", "ok": false, "status": 404, "error": "no such todo ZZZ" },
                { "id": "b", "ok": true, "todo": todo_json("b", "done") },
            ] }),
        ),
    );
    let res = bulk(
        &t,
        json!({ "action": "state", "ids": ["a", "ZZZ", "b"], "state": "done" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        fake.requests_to("POST", "/v1/todos/bulk")[0].json(),
        json!({ "action": "state", "ids": ["a", "ZZZ", "b"], "state": "done" })
    );
    let results = res.json()["results"].as_array().unwrap().clone();
    assert_eq!(results[1]["status"], 404);
    assert!(!res.text.contains("tickets"), "{}", res.text);
    let rows = bulk_rows(&t);
    assert_eq!(
        rows.iter()
            .map(|(verb, target, outcome, detail)| (
                verb.as_str(),
                target.as_str(),
                outcome.as_str(),
                detail.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("todo.state", "todo a", "ok", "done"),
            ("todo.state", "todo ZZZ", "refused", "no such todo ZZZ"),
            ("todo.state", "todo b", "ok", "done"),
        ]
    );

    // Level: each id's audit detail is the move's target.
    fake.route(
        "POST",
        "/v1/todos/bulk",
        Answer::json(
            200,
            &json!({ "results": [{ "id": "a", "ok": true, "todo": todo_json("a", "new") }] }),
        ),
    );
    bulk(
        &t,
        json!({ "action": "level", "ids": ["a"], "level": "HIGH" }),
    )
    .await;
    assert_eq!(bulk_rows(&t).last().unwrap().3, "→HIGH");

    // A field that does not go with its action, a missing one, and too many ids for a hand-off are the whole call's 400.
    let before = fake.requests().len();
    for body in [
        json!({ "action": "state", "ids": ["a"] }),
        json!({ "action": "undo", "ids": ["a"], "window": "1d" }),
        json!({ "action": "level", "ids": ["a"], "level": "HIGH", "note": "x" }),
        json!({ "action": "undo", "ids": [] }),
        json!({ "action": "delete", "ids": ["a"] }),
        json!({ "action": "hand-off", "ids": (0..21).map(|n| n.to_string()).collect::<Vec<_>>() }),
    ] {
        let res = bulk(&t, body.clone()).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{body}: {}", res.text);
    }
    assert_eq!(fake.requests().len(), before);

    // An unknown workspace is 404 for the whole call.
    let res = t
        .post(
            "/todos/bulk?project=%2Fnowhere",
            &json!({ "action": "undo", "ids": ["a"] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_bulk_hand_off_runs_here_one_notice_per_todo_and_a_refused_id_does_not_stop_the_others() {
    let (t, fake) = vigie_t();
    fake.push(
        "GET",
        "/v1/todos/c",
        Answer::json(200, &todo_json("c", "new")),
    );
    let mut handed = todo_json("c", "in_progress");
    handed["note"] = json!("sent to the lead 2027-01-15T08:00:10Z");
    fake.route("GET", "/v1/todos/c", Answer::json(200, &handed));
    fake.route("POST", "/v1/todos/c/state", Answer::json(200, &handed));
    not_found(&fake, "GET", "/v1/todos/ZZZ");

    let res = bulk(&t, json!({ "action": "hand-off", "ids": ["c", "ZZZ"] })).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let results = res.json()["results"].as_array().unwrap().clone();
    assert_eq!(results[0]["ok"], true);
    assert_eq!(results[0]["todo"]["state"], "in_progress");
    assert_eq!(
        (&results[1]["ok"], &results[1]["status"]),
        (&json!(false), &json!(404))
    );
    assert_eq!(fake.requests_to("POST", "/v1/todos/bulk").len(), 0);
    assert_eq!(t.told.sent.lock().unwrap().len(), 1);
    let rows = bulk_rows(&t);
    assert_eq!(
        rows.iter()
            .map(|(verb, target, outcome, _)| (verb.as_str(), target.as_str(), outcome.as_str()))
            .collect::<Vec<_>>(),
        [
            ("todo.hand-off", "todo c", "ok"),
            ("todo.hand-off", "todo ZZZ", "refused"),
        ]
    );
    let again = bulk(&t, json!({ "action": "hand-off", "ids": ["c"] })).await;
    assert_eq!(again.json()["results"][0]["status"], 409);
    assert_eq!(t.told.sent.lock().unwrap().len(), 1, "told once");
}

#[tokio::test]
async fn sends_a_todo_from_the_panel_recorded_as_the_panel() {
    let (t, fake) = vigie_t();
    fake.route(
        "POST",
        "/v1/todos",
        Answer::json(200, &todo_json("n1", "new")),
    );
    let res = t
        .post(
            &format!("/todos/send?{P}"),
            &json!({ "text": "the finding", "title": "Look at it" }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        fake.requests_to("POST", "/v1/todos")[0].json(),
        json!({ "title": "Look at it", "text": "the finding", "source": "panel", "recorded_by": "panel" })
    );
    let (_, verb, _, outcome, detail) = audit_rows(&t.db).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), outcome.as_str(), detail.as_deref()),
        ("todo.send", "ok", Some("n1"))
    );
}

#[tokio::test]
async fn investigates_a_todo_a_ticket_with_its_id_and_cut_text_then_vigie_moves_the_todo() {
    let (t, fake) = vigie_t();
    let text = "a".repeat(70);
    let mut found = todo_json("a1", "new");
    found["text"] = json!(text);
    fake.route("GET", "/v1/todos/a1", Answer::json(200, &found));
    fake.route(
        "POST",
        "/v1/todos/a1/investigate",
        Answer::json(
            200,
            &json!({ "slug": "investigate-a1", "todo": todo_json("a1", "in_progress") }),
        ),
    );
    let res = t
        .post(&format!("/todos/a1/investigate?{P}"), &empty())
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let body = res.json();
    assert_eq!(body["slug"], json!("investigate-a1"));
    assert_eq!(body["todo"]["state"], "in_progress");
    assert_eq!(
        fake.requests_to("POST", "/v1/todos/a1/investigate")[0].json(),
        json!({ "workspace": KEY, "slug": "investigate-a1" })
    );
    let ticket = tickets::get(&t.db, KEY, "investigate-a1").unwrap();
    assert_eq!(
        ticket.body,
        format!("investigate: a1 — {}…", "a".repeat(60))
    );
    assert_eq!(ticket.title, text);
    assert_eq!(verb_outcome(&t), audited("todo.investigate", "ok"));
    not_found(&fake, "GET", "/v1/todos/ZZZ");
    let missing = t
        .post(&format!("/todos/ZZZ/investigate?{P}"), &empty())
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_investigation_whose_todo_vigie_did_not_move_says_the_ticket_is_open() {
    let (t, fake) = vigie_t();
    fake.route(
        "GET",
        "/v1/todos/a1",
        Answer::json(200, &todo_json("a1", "new")),
    );
    fake.route(
        "POST",
        "/v1/todos/a1/investigate",
        Answer::json(500, &json!({ "error": "disk full" })),
    );
    let res = t
        .post(&format!("/todos/a1/investigate?{P}"), &empty())
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.text);
    assert!(
        res.error()
            .starts_with("ticket investigate-a1 opened, todo not moved"),
        "{}",
        res.error()
    );
    assert!(tickets::get(&t.db, KEY, "investigate-a1").is_ok());
}

#[tokio::test]
async fn hands_a_todo_to_the_main_session_the_whole_finding_in_one_notice_then_in_progress() {
    let (t, fake) = vigie_t();
    let mut found = todo_json("a1", "new");
    found["sources"] = json!([{
        "channel": "slack", "msg_id": "C0ALERTS:1761813033.000200",
        "permalink": "https://example.slack.com/archives/C0ALERTS/p1",
        "sender": "Marie", "msg_ts": 1_761_813_033.0, "chat": "C0ALERTS",
    }]);
    fake.route("GET", "/v1/todos/a1", Answer::json(200, &found));
    fake.route(
        "POST",
        "/v1/todos/a1/state",
        Answer::json(200, &todo_json("a1", "in_progress")),
    );
    let res = t.post(&format!("/todos/a1/hand-off?{P}"), &empty()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let body = res.json();
    assert_eq!(
        (&body["state"], &body["todo"]),
        (&json!("in_progress"), &json!("a1"))
    );
    let state = fake.requests_to("POST", "/v1/todos/a1/state")[0].json();
    assert_eq!(state["state"], "in_progress");
    assert!(
        state["note"]
            .as_str()
            .unwrap()
            .starts_with("sent to the lead 20"),
        "{state}"
    );
    let told = t.told.sent.lock().unwrap().clone();
    let [(to, text)] = told.as_slice() else {
        panic!("one notice to the main session: {told:?}");
    };
    assert_eq!(to, "Lead");
    assert!(text.starts_with("[todo a1] "), "{text}");
    assert!(text.contains("\nfrom the user\n"), "{text}");
    for part in [
        "Answer Marie",
        "Marie asks for the Q3 invoice",
        "slack from Marie, sent 2025-10-30T",
        "chat C0ALERTS",
        "https://example.slack.com/archives/C0ALERTS/p1",
    ] {
        assert!(text.contains(part), "{part} missing from {text}");
    }
    assert_eq!(verb_outcome(&t), audited("todo.hand-off", "ok"));

    let mut handed = todo_json("a1", "in_progress");
    handed["note"] = json!("sent to the lead 2027-01-15T08:00:10Z");
    fake.route("GET", "/v1/todos/a1", Answer::json(200, &handed));
    let again = t.post(&format!("/todos/a1/hand-off?{P}"), &empty()).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    not_found(&fake, "GET", "/v1/todos/ZZZ");
    let missing = t.post(&format!("/todos/ZZZ/hand-off?{P}"), &empty()).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(
        t.told.sent.lock().unwrap().len(),
        1,
        "a refused hand-off tells no one"
    );
}

#[tokio::test]
async fn a_hand_off_whose_state_write_failed_says_the_main_session_was_told() {
    let (t, fake) = vigie_t();
    fake.route(
        "GET",
        "/v1/todos/a1",
        Answer::json(200, &todo_json("a1", "new")),
    );
    fake.route(
        "POST",
        "/v1/todos/a1/state",
        Answer::json(500, &json!({ "error": "disk full" })),
    );
    let res = t.post(&format!("/todos/a1/hand-off?{P}"), &empty()).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert!(
        res.error().contains("the main session was told"),
        "{}",
        res.error()
    );
    assert_eq!(t.told.sent.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn marks_todos_seen_for_the_user_s_panel_only() {
    let (t, fake) = vigie_t();
    fake.route(
        "POST",
        "/v1/todos/seen",
        Answer::json(200, &json!({ "seen": 1 })),
    );
    let refused = t
        .post(&format!("/todos/seen?{P}"), &json!({ "ids": ["a1"] }))
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(verb_outcome(&t), audited("todo.seen", "refused"));
    assert!(
        fake.requests().is_empty(),
        "nothing is forwarded for the bearer"
    );
    let res = t
        .as_user(
            &format!("/todos/seen?{P}"),
            &json!({ "ids": ["a1", "ZZZ"] }),
        )
        .await;
    assert_eq!(res.json(), json!({ "seen": 1 }));
    assert_eq!(
        fake.requests_to("POST", "/v1/todos/seen")[0].json(),
        json!({ "ids": ["a1", "ZZZ"] })
    );
    assert_eq!(verb_outcome(&t), audited("todo.seen", "ok"));
}

#[tokio::test]
async fn a_session_marks_a_pin_done_the_bearer_is_refused_and_a_done_pin_refused_again() {
    let t = T::new();
    let pins = Store::new(&t.db, KEY);
    let id = pins
        .add(
            T0,
            &PinInput {
                title: "Jitsi room".into(),
                text: String::new(),
                links: Vec::new(),
                cmd: None,
                level: Level::Low,
                until: None,
                expires_in: None,
                doc: None,
            },
        )
        .unwrap()
        .id;
    let refused = t.post(&format!("/pins/{id}/done?{P}"), &empty()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(verb_outcome(&t), audited("pin.done", "refused"));
    let res = t.as_user(&format!("/pins/{id}/done?{P}"), &empty()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let done = res.json();
    assert_eq!(
        (&done["id"], &done["kind"], &done["done"], &done["source"]),
        (
            &json!(id),
            &json!("note"),
            &json!("2027-01-15T08:00:10Z"),
            &Value::Null
        )
    );
    assert_eq!(pins.list(false).unwrap(), []);
    assert_eq!(
        t.last_audit(),
        (
            "pin.done".to_owned(),
            Some(format!("pin {id}")),
            "ok".to_owned()
        )
    );
    let again = t.as_user(&format!("/pins/{id}/done?{P}"), &empty()).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);
    assert_eq!(
        again.json()["error"],
        json!(format!("pin {id} is already done"))
    );
    let missing = t.as_user(&format!("/pins/ZZZ/done?{P}"), &empty()).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_users_panel_brings_a_done_pin_back_and_is_refused_an_open_or_unknown_one() {
    let t = T::new();
    let pins = Store::new(&t.db, KEY);
    let pin = pins
        .add(
            T0,
            &PinInput {
                title: "Jitsi room".into(),
                text: String::new(),
                links: Vec::new(),
                cmd: None,
                level: Level::Low,
                until: None,
                expires_in: Some(3_600),
                doc: None,
            },
        )
        .unwrap();
    let id = pin.id.clone();
    let open = t.as_user(&format!("/pins/{id}/undone?{P}"), &empty()).await;
    assert_eq!(open.status, StatusCode::CONFLICT, "{}", open.text);
    assert_eq!(open.json()["error"], json!(format!("pin {id} is not done")));
    assert_eq!(verb_outcome(&t), audited("pin.undone", "refused"));
    pins.done(&id, T0 + 1.0).unwrap();
    let refused = t.post(&format!("/pins/{id}/undone?{P}"), &empty()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    let res = t.as_user(&format!("/pins/{id}/undone?{P}"), &empty()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let back = res.json();
    assert_eq!(
        (&back["id"], &back["done"], &back["expires"]),
        (&json!(id), &Value::Null, &json!(pin.expires))
    );
    assert_eq!(pins.list(false).unwrap().len(), 1);
    assert_eq!(
        t.last_audit(),
        (
            "pin.undone".to_owned(),
            Some(format!("pin {id}")),
            "ok".to_owned()
        )
    );
    let missing = t.as_user(&format!("/pins/ZZZ/undone?{P}"), &empty()).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

mod alerts {
    use crate::api::dismissals::{read_dismissed, write_dismissed};
    use overlord_core::StateDir;

    use super::*;

    /// Ann's pane has read absent since long before `GONE_SECONDS`: her pane alert is live.
    fn with_gone_pane() -> T {
        let t = T::new();
        record_pane_read(&t.db, KEY, "Ann", true, 0.0).unwrap();
        t
    }

    #[tokio::test]
    async fn a_session_dismisses_an_alert_the_bearer_is_refused() {
        let t = with_gone_pane();
        let refused = t
            .post(&format!("/alerts/pane:Ann/dismiss?{P}"), &empty())
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT);
        let res = t
            .as_user(&format!("/alerts/pane:Ann/dismiss?{P}"), &empty())
            .await;
        assert_eq!(res.json(), json!({ "dismissed": true, "id": "pane:Ann" }));
        let dir = StateDir::at(t.f.world.state_dir());
        assert_eq!(read_dismissed(&dir, KEY), ["pane:Ann"]);
        assert_eq!(
            t.last_audit(),
            (
                "alert.dismiss".to_owned(),
                Some("alert pane:Ann".to_owned()),
                "ok".to_owned()
            )
        );
    }

    #[tokio::test]
    async fn a_dismissal_whose_alert_cleared_is_forgotten_at_the_next_dismiss() {
        let t = with_gone_pane();
        let dir = StateDir::at(t.f.world.state_dir());
        write_dismissed(&dir, KEY, &["pane:Ann".to_owned(), "pane:Gone".to_owned()]).unwrap();
        let res = t
            .as_user(&format!("/alerts/pane:Nobody/dismiss?{P}"), &empty())
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(read_dismissed(&dir, KEY), ["pane:Ann"]);
    }
}

mod processes {
    use std::path::PathBuf;

    use super::*;

    fn dir(t: &T) -> PathBuf {
        processes_dir(&t.f.world.state_dir())
    }

    fn ask(t: &T, id: &str, command: &str, at: f64) {
        write_request(
            &dir(t),
            id,
            &Request {
                session: Some("Ann".to_owned()),
                at,
                command: command.into(),
                cwd: "/repo".into(),
                pid: std::process::id(),
                port: None,
                service: false,
                ticket: None,
                workspace: KEY.into(),
                on_move: None,
            },
        )
        .unwrap();
    }

    #[tokio::test]
    async fn draws_running_then_queued_each_session_s_process_with_its_ticket() {
        let t = T::new();
        t.ticket("s1", "Wire it", Some("Ann"));
        ask(&t, "a.r1", "bun test ./test", 1.0);
        write_admit(
            &dir(&t),
            "a.r1",
            &Admit {
                at: 5.0,
                by: None,
                load: Load::Heavy,
            },
        )
        .unwrap();
        ask(&t, "a.r2", "biome check", 2.0);
        let view = t.get(&format!("/processes?{P}")).await;
        let entries: Vec<Value> = view["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| json!([e["id"], e["running"], e["position"], e["ticket"]["title"]]))
            .collect();
        assert_eq!(
            entries,
            [
                json!(["a.r1", true, 0, "Wire it"]),
                json!(["a.r2", false, 1, "Wire it"]),
            ]
        );
    }

    #[tokio::test]
    async fn cancels_a_session_s_process_for_user() {
        let t = T::new();
        ask(&t, "a.r1", "bun test", 1.0);
        let refused = t
            .post(&format!("/processes/a.r1/cancel?{P}"), &empty())
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT);
        let res = t
            .as_user(&format!("/processes/a.r1/cancel?{P}"), &empty())
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let listed = list_requests(&dir(&t)).requests;
        assert!(listed.iter().find(|r| r.id == "a.r1").unwrap().cancelled);
        assert_eq!(
            t.last_audit(),
            (
                "processes.cancel".to_owned(),
                Some("a.r1".to_owned()),
                "ok".to_owned()
            )
        );
        let missing = t
            .as_user(&format!("/processes/nope/cancel?{P}"), &empty())
            .await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn untracks_a_session_s_process_for_user() {
        let t = T::new();
        ask(&t, "a.r1", "bun test", 1.0);
        let refused = t
            .post(&format!("/processes/a.r1/untrack?{P}"), &empty())
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT);
        assert!(
            list_requests(&dir(&t))
                .requests
                .iter()
                .all(|r| r.untracked.is_none())
        );
        let res = t
            .as_user(&format!("/processes/a.r1/untrack?{P}"), &empty())
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(res.json()["untrackedBy"], "user");
        let listed = list_requests(&dir(&t)).requests;
        let untracked = listed
            .iter()
            .find(|r| r.id == "a.r1")
            .unwrap()
            .untracked
            .clone()
            .unwrap();
        assert_eq!(untracked.by, "user");
        assert_eq!(
            t.last_audit(),
            (
                "processes.untrack".to_owned(),
                Some("a.r1".to_owned()),
                "ok".to_owned()
            )
        );
        let missing = t
            .as_user(&format!("/processes/nope/untrack?{P}"), &empty())
            .await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn forces_a_queued_process_for_a_session_admitted_at_its_price() {
        let t = T::new();
        ask(&t, "a.r1", "bun test", 1.0);
        let refused = t
            .post(&format!("/processes/a.r1/force?{P}"), &empty())
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT);
        let res = t
            .as_user(&format!("/processes/a.r1/force?{P}"), &empty())
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let listed = list_requests(&dir(&t)).requests;
        let admit = listed
            .iter()
            .find(|r| r.id == "a.r1")
            .unwrap()
            .admit
            .clone()
            .unwrap();
        assert_eq!((admit.by, admit.load), (None, Load::Heavy));
        assert_eq!(
            t.last_audit(),
            (
                "processes.force".to_owned(),
                Some("a.r1".to_owned()),
                "ok".to_owned()
            )
        );
        let running = t
            .as_user(&format!("/processes/a.r1/force?{P}"), &empty())
            .await;
        assert_eq!(running.status, StatusCode::CONFLICT);
        let missing = t
            .as_user(&format!("/processes/nope/force?{P}"), &empty())
            .await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_pool_shows_the_host_load_the_pass_admitted_by_while_its_heartbeat_is_fresh() {
        let t = T::new();
        std::fs::create_dir_all(dir(&t)).unwrap();
        let beat = |at: f64| Heartbeat {
            sessions: 0.0,
            at_ms: at,
            enabled: true,
            host: HostLoad::Measured {
                cpu: 3000,
                ram: 20_480,
            },
        };
        write_heartbeat(&dir(&t), &beat(NOW * 1000.0)).unwrap();
        let view = t.get(&format!("/processes?{P}")).await;
        assert_eq!(view["source"], "measured");
        assert_eq!(
            (&view["cpu"]["measured"], &view["ram"]["measured"]),
            (&json!(3000), &json!(20_480))
        );
        // Nothing of the queue runs and no session works: all the Mac holds is the rest of it.
        assert_eq!(view["cpu"]["other"], 3000);
        write_heartbeat(&dir(&t), &beat(NOW * 1000.0 - 60_000.0)).unwrap();
        let stale = t.get(&format!("/processes?{P}")).await;
        assert_eq!(stale["source"], "unsampled");
        assert_eq!(stale["cpu"]["measured"], Value::Null);
    }
}
