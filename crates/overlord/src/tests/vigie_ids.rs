//! `overlord id` while Vigie is on (design spec §5, §10.2 item 1): Overlord's hits first, then Vigie's,
//! each led by its kind; `todo:<id>` asks only Vigie; Vigie unreachable leaves Overlord's hits and a note.

use crate::tests::api_support::KEY;
use crate::tests::vigie_verbs::{Who, World};
use crate::vigie::client::VIGIE_USER_CALLER;

use crate::vigie::config;
use overlord_testkit::fake_vigie::{Answer, Recorded};
use serde_json::{Value, json};

fn seed_ticket(w: &World, id: &str, slug: &str) {
    w.f.open_db()
        .conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, created_ts, id, old_id) VALUES (?, ?, 'a ticket', 1, ?, NULL)",
            rusqlite::params![KEY, slug, id],
        )
        .unwrap();
}

/// A todo Vigie names for `id`.
fn vigie_names(w: &World, id: &str) {
    w.fake.route(
        "GET",
        &format!("/v1/ids/{id}"),
        Answer::json(
            200,
            &json!([
                {"kind": "todo", "id": id, "old_id": null, "title": "Pay the bill"},
            ]),
        ),
    );
}

fn kinds(hits: &Value) -> Vec<(String, String, String)> {
    hits.as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["kind"].as_str().unwrap().to_owned(),
                h["id"].as_str().unwrap().to_owned(),
                h["key"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn row(kind: &str, id: &str, key: &str) -> (String, String, String) {
    (kind.to_owned(), id.to_owned(), key.to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn both_kinds_print() {
    let w = World::new();
    seed_ticket(&w, "B", "m1");
    vigie_names(&w, "B");
    let ran = w
        .run(Who::User, &["id", "--project", KEY, "--id", "B"])
        .await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    // Overlord's hit first, then Vigie's to-do, each led by its kind.
    assert_eq!(
        kinds(&ran.json()),
        [row("subject", "B", "m1"), row("todo", "B", "todo:B"),]
    );
    assert_eq!(ran.json()[1]["title"], "Pay the bill");
    let sent = w.only();
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        ("GET", "/v1/ids/B")
    );
    assert_eq!(sent.header("vigie-caller"), Some(VIGIE_USER_CALLER));

    // What only Vigie names prints alone, and an old id of a to-do is said.
    w.fake.route(
        "GET",
        "/v1/ids/old1",
        Answer::json(
            200,
            &json!([{"kind": "todo", "id": "C", "old_id": "old1", "title": "T"}]),
        ),
    );
    let old = w.run(Who::Main, &["id", "--id", "old1"]).await;
    assert_eq!(kinds(&old.json()), [row("todo", "C", "todo:C")]);
    assert!(
        old.err.contains("old1 is the old id of todo C"),
        "{}",
        old.err
    );

    // Named by neither: Overlord's refusal, with the near ids.
    w.fake.route(
        "GET",
        "/v1/ids/zz",
        Answer::json(404, &json!({"error": "no to-do 'zz'"})),
    );
    let none = w
        .run(Who::User, &["id", "--project", KEY, "--id", "zz"])
        .await;
    assert_eq!(none.code, 1);
    assert!(
        none.error()
            .contains(&format!("no id 'zz' in workspace '{KEY}'")),
        "{}",
        none.out
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_only_vigie_names_prints_alone() {
    let w = World::new();
    vigie_names(&w, "C");
    let ran = w
        .run(Who::User, &["id", "--project", KEY, "--id", "C"])
        .await;
    assert_eq!(kinds(&ran.json()), [row("todo", "C", "todo:C")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn todo_prefix_asks_vigie_only() {
    let w = World::new();
    // A ticket with the same id exists in Overlord: `todo:B` is the to-do, never the ticket.
    seed_ticket(&w, "B", "m1");
    vigie_names(&w, "B");
    let ran = w
        .run(Who::User, &["id", "--project", KEY, "--id", "todo:B"])
        .await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(kinds(&ran.json()), [row("todo", "B", "todo:B")]);
    let sent = w.only();
    assert_eq!(sent.path, "/v1/ids/B");

    // No such to-do: refused.
    w.fake
        .route("GET", "/v1/ids/P", Answer::json(200, &json!([])));
    let none = w
        .run(Who::User, &["id", "--project", KEY, "--id", "todo:P"])
        .await;
    assert_eq!(none.code, 1);
    assert_eq!(none.error(), "no to-do 'P' in Vigie");

    // While Vigie is off the prefix names nothing Overlord has.
    w.set(config::ENABLED_SETTING, "off");
    let before = w.fake.requests().len();
    let local = w
        .run(Who::User, &["id", "--project", KEY, "--id", "todo:B"])
        .await;
    assert_eq!(local.code, 1);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn vigie_down_note() {
    let w = World::new();
    seed_ticket(&w, "B", "m1");
    w.set(config::URL_SETTING, "http://127.0.0.1:1");
    let ran = w
        .run(Who::User, &["id", "--project", KEY, "--id", "B"])
        .await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(kinds(&ran.json()), [row("subject", "B", "m1")]);
    assert!(
        ran.err.contains("to-dos not searched: Vigie unreachable"),
        "{}",
        ran.err
    );

    // Nothing of Overlord's either: the refusal, and the note.
    let none = w
        .run(Who::User, &["id", "--project", KEY, "--id", "nothing"])
        .await;
    assert_eq!(none.code, 1);
    assert!(
        none.err.contains("to-dos not searched: Vigie unreachable"),
        "{}",
        none.err
    );

    // `todo:<id>` has only Vigie to ask: its 503 is the answer.
    let todo = w
        .run(Who::User, &["id", "--project", KEY, "--id", "todo:B"])
        .await;
    assert_eq!(todo.code, 1);
    assert!(
        todo.error()
            .starts_with("Vigie unreachable at http://127.0.0.1:1: "),
        "{}",
        todo.out
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn while_vigie_is_off_overlord_id_searches_overlord_s_tables_alone() {
    let w = World::off();
    seed_ticket(&w, "B", "m1");
    let ran = w
        .run(Who::User, &["id", "--project", KEY, "--id", "B"])
        .await;
    assert_eq!(
        ran.json(),
        json!([{"kind": "subject", "id": "B", "key": "m1", "old_id": null, "title": "a ticket"}])
    );
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
}
