//! Pins that end on a to-do while Vigie is on (design spec §4.5), over the fake Vigie: `pin add|edit
//! --until todo:<id>` checks the id with `GET /v1/todos/{id}` (404 refused, the canonical id stored); the pins pass ends
//! a pin whose to-do Vigie holds closed or does not know ("todo closed"), leaves it while Vigie says nothing (503, not
//! answering); and while Vigie is off `--until todo:<id>` is refused and the pass asks Vigie nothing. The webhook `todo.closed` that
//! ends them at once is `vigie_events`'.

use crate::tests::api_support::{Fixture, KEY, T0};
use crate::tests::vigie_verbs::{Who, World};

use std::sync::Arc;

use crate::config::daemon::DaemonFile;
use crate::daemon::boot::Pass;
use crate::pins::{PinInput, Store as Pins, Until};
use crate::pins_pass::PinsPass;
use crate::vigie::config;
use overlord_core::FakeExec;
use overlord_core::levels::parse_level;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const OTHER: &str = "/test/other";

fn vigie_todo(id: &str, state: &str) -> Value {
    json!({
        "id": id, "title": "Answer Ann", "text": "Answer Ann", "source": "panel", "sources": [],
        "subjects": [], "state": state, "level": "MEDIUM", "postponed_until": null, "note": "",
        "recorded_by": "panel", "created_ts": 1.0, "state_ts": 1.0, "seen_ts": null, "tickets": []
    })
}

fn pin_add(todo: &str) -> Vec<String> {
    [
        "pin",
        "add",
        "--project",
        KEY,
        "--title",
        "wait for it",
        "--level",
        "LOW",
        "--until",
        todo,
    ]
    .map(str::to_owned)
    .to_vec()
}

async fn run(w: &World, argv: &[String]) -> crate::tests::vigie_verbs::Ran {
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    w.run(Who::Main, &argv).await
}

#[tokio::test]
async fn pin_add_until_a_todo_checks_it_with_vigie_and_stores_its_canonical_id() {
    let w = World::new();
    w.fake.route(
        "GET",
        "/v1/todos/ab12",
        Answer::json(200, &vigie_todo("01JAB12CD", "new")),
    );
    let ran = run(&w, &pin_add("todo:ab12")).await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(
        ran.json()["until"],
        json!({"kind": "todo", "ref": "01JAB12CD"})
    );
    let asked = w.fake.requests_to("GET", "/v1/todos/ab12");
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].query_pairs(),
        [("viewer".to_owned(), KEY.to_owned())]
    );
    assert_eq!(
        asked[0].header("vigie-caller"),
        Some(format!("main@{KEY}").as_str())
    );
    // A to-do Vigie does not know is refused, as an unknown id is against Overlord's own table; no pin is made.
    w.fake.route(
        "GET",
        "/v1/todos/nope",
        Answer::json(404, &json!({"error": "no todo nope"})),
    );
    let ran = run(&w, &pin_add("todo:nope")).await;
    assert_ne!(ran.code, 0, "{}", ran.out);
    assert!(ran.error().contains("no todo nope"), "{}", ran.out);
    // Vigie that cannot say is no refusal of the id: the verb fails with Vigie's own words.
    w.fake.route(
        "GET",
        "/v1/todos/busy",
        Answer::json(503, &json!({"error": "the database is busy"})),
    );
    let ran = run(&w, &pin_add("todo:busy")).await;
    assert_ne!(ran.code, 0);
    assert!(ran.error().contains("the database is busy"), "{}", ran.out);
    let pins = Pins::new(&w.f.open_db(), KEY).list(true).unwrap();
    assert_eq!(pins.len(), 1);
    // A condition that is no to-do asks Vigie nothing.
    let before = w.fake.requests().len();
    let ran = run(&w, &pin_add("pr:o/r#7")).await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test]
async fn pin_edit_until_a_todo_resolves_it_with_vigie_too() {
    let w = World::new();
    let ran = run(&w, &pin_add("pr:o/r#7")).await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let id = ran.json()["id"].as_str().unwrap().to_owned();
    w.fake.route(
        "GET",
        "/v1/todos/cd34",
        Answer::json(200, &vigie_todo("01JCD34EF", "new")),
    );
    let edit = [
        "pin",
        "edit",
        "--project",
        KEY,
        "--id",
        &id,
        "--until",
        "todo:cd34",
    ];
    let ran = w.run(Who::Main, &edit).await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(
        ran.json()["until"],
        json!({"kind": "todo", "ref": "01JCD34EF"})
    );
    w.fake.route(
        "GET",
        "/v1/todos/nope",
        Answer::json(404, &json!({"error": "no todo nope"})),
    );
    let edit = [
        "pin",
        "edit",
        "--project",
        KEY,
        "--id",
        &id,
        "--until",
        "todo:nope",
    ];
    let ran = w.run(Who::Main, &edit).await;
    assert_ne!(ran.code, 0);
    let pins = Pins::new(&w.f.open_db(), KEY).list(false).unwrap();
    assert_eq!(pins[0].until.as_ref().unwrap().reference, "01JCD34EF");
}

/// A pin of workspace `key` ending on to-do `todo`, made through the store that trusts the caller's id.
fn pin(db: &overlord_db::Db, key: &str, todo: &str) -> String {
    Pins::new(db, key)
        .add(
            T0,
            &PinInput {
                title: format!("waits on {todo}"),
                text: String::new(),
                links: Vec::new(),
                cmd: None,
                level: parse_level("LOW").unwrap(),
                until: Some(Until::Todo(todo.to_owned())),
                expires_in: None,
                doc: None,
            },
        )
        .unwrap()
        .id
}

fn open(db: &overlord_db::Db, key: &str) -> Vec<String> {
    let mut texts: Vec<String> = Pins::new(db, key)
        .list(false)
        .unwrap()
        .into_iter()
        .map(|p| p.title)
        .collect();
    texts.sort();
    texts
}

#[tokio::test]
async fn end_due_resolves_through_vigie() {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    let file = DaemonFile::of(&f.env);
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    file.write(config::ENABLED_SETTING, "on").unwrap();
    config::write_token(&f.env, "vigie-service-token-5").unwrap();
    let db = f.open_db();
    crate::store::workspaces::init_workspace(
        &db,
        OTHER,
        "Boss",
        T0,
        &crate::store::workspaces::WorkspaceFields::default(),
    )
    .unwrap();
    for todo in [
        "t-done",
        "t-cancelled",
        "t-noise",
        "t-stale",
        "t-gone",
        "t-open",
        "t-busy",
    ] {
        pin(&db, KEY, todo);
    }
    // The same to-do waited on in another workspace is asked of Vigie once.
    pin(&db, OTHER, "t-done");
    for (todo, state) in [
        ("t-done", "done"),
        ("t-cancelled", "cancelled"),
        ("t-noise", "noise"),
        ("t-stale", "stale"),
        ("t-open", "in_progress"),
    ] {
        fake.route(
            "GET",
            &format!("/v1/todos/{todo}"),
            Answer::json(200, &vigie_todo(todo, state)),
        );
    }
    fake.route(
        "GET",
        "/v1/todos/t-gone",
        Answer::json(404, &json!({"error": "no todo t-gone"})),
    );
    fake.route(
        "GET",
        "/v1/todos/t-busy",
        Answer::json(503, &json!({"error": "the database is busy"})),
    );
    let swarm = f.swarm(T0 + 100.0);
    let mut pass = PinsPass::new(Arc::new(FakeExec::new()));
    pass.run(&swarm).await.unwrap();
    // Closed, and unknown, end ("todo closed"); open, and Vigie saying nothing, are left for the next pass.
    assert_eq!(open(&db, KEY), ["waits on t-busy", "waits on t-open"]);
    assert_eq!(open(&db, OTHER), Vec::<String>::new());
    assert_eq!(fake.requests_to("GET", "/v1/todos/t-done").len(), 1);
    // Vigie answers later: the pin that was left ends.
    fake.route(
        "GET",
        "/v1/todos/t-busy",
        Answer::json(200, &vigie_todo("t-busy", "done")),
    );
    pass.run(&swarm).await.unwrap();
    assert_eq!(open(&db, KEY), ["waits on t-open"]);
}

#[tokio::test]
async fn vigie_not_answering_leaves_every_pin_and_does_not_fail_the_round() {
    let f = Fixture::new();
    let file = DaemonFile::of(&f.env);
    file.write(config::URL_SETTING, "http://127.0.0.1:1")
        .unwrap();
    file.write(config::ENABLED_SETTING, "on").unwrap();
    config::write_token(&f.env, "vigie-service-token-5").unwrap();
    let db = f.open_db();
    pin(&db, KEY, "t-1");
    pin(&db, KEY, "t-2");
    let swarm = f.swarm(T0 + 100.0);
    PinsPass::new(Arc::new(FakeExec::new()))
        .run(&swarm)
        .await
        .unwrap();
    assert_eq!(open(&db, KEY), ["waits on t-1", "waits on t-2"]);
}

#[tokio::test]
async fn while_vigie_is_off_a_pin_on_a_todo_is_refused_and_the_pass_asks_vigie_nothing() {
    let w = World::off();
    let ran = run(&w, &pin_add("todo:ab12")).await;
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.error().starts_with("to-dos are off"), "{}", ran.out);
    assert_eq!(Pins::new(&w.f.open_db(), KEY).list(false).unwrap().len(), 0);
    // A pin made while Vigie was on waits for it to come back: nothing ends it, nothing is asked.
    let db = w.f.open_db();
    pin(&db, KEY, "t-done");
    let swarm = w.f.swarm(T0 + 100.0);
    PinsPass::new(Arc::new(FakeExec::new()))
        .run(&swarm)
        .await
        .unwrap();
    assert_eq!(open(&db, KEY), ["waits on t-done"]);
    assert_eq!(w.fake.requests().len(), 0);
}
