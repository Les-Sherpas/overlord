//! The ticket lookups `store::tickets` owns: by slug (id, label, holder, pull request) and by id, new before old.

use crate::store::tickets::{
    holds_other_open_ticket, ticket_held_by, ticket_id_of, ticket_label, ticket_session_of,
    ticket_slug_of,
};
use overlord_db::{Db, testdb};

const KEY: &str = "/test/r";
const T0: f64 = 1_800_000_000.0;

fn world() -> Db {
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    for (name, main) in [("Lead", 1), ("Ann", 0), ("Bob", 0)] {
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES (?1, ?2, 'lead', ?3, ?4)",
                rusqlite::params![KEY, name, main, T0],
            )
            .unwrap();
    }
    for (slug, id, old_id, session, closed) in [
        ("m1", Some("B"), Some("3a0f"), Some("Ann"), None),
        ("m2", Some("C"), None, Some("Ann"), None),
        ("m3", None, None, None, None),
        ("m4", Some("D"), None, Some("Bob"), Some(T0)),
    ] {
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, created_ts, id, old_id, session, closed_ts)
                 VALUES (?1, ?2, '', ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![KEY, slug, T0, id, old_id, session, closed],
            )
            .unwrap();
    }
    db
}

#[test]
fn a_ticket_is_found_by_its_new_id_then_its_old_one() {
    let db = world();
    assert_eq!(ticket_slug_of(&db, KEY, "B").unwrap(), "m1");
    assert_eq!(ticket_slug_of(&db, KEY, "3a0f").unwrap(), "m1");
    let none = ticket_slug_of(&db, KEY, "b").unwrap_err();
    assert_eq!(
        none.message(),
        "no task 'b' in workspace '/test/r': ids are case-sensitive, did you mean B?"
    );
}

#[test]
fn a_new_id_wins_over_an_old_id_equal_to_it() {
    let db = world();
    db.conn()
        .execute("UPDATE subjects SET old_id='C' WHERE slug='m1'", [])
        .unwrap();
    assert_eq!(ticket_slug_of(&db, KEY, "C").unwrap(), "m2");
}

#[test]
fn a_ticket_label_is_its_id_else_its_slug() {
    let db = world();
    assert_eq!(ticket_id_of(&db, KEY, "m1").unwrap().as_deref(), Some("B"));
    assert_eq!(ticket_label(&db, KEY, "m1").unwrap(), "B");
    assert_eq!(ticket_id_of(&db, KEY, "m3").unwrap(), None);
    assert_eq!(ticket_label(&db, KEY, "m3").unwrap(), "m3");
    assert_eq!(ticket_label(&db, KEY, "nope").unwrap(), "nope");
}

#[test]
fn a_ticket_is_held_by_the_session_it_is_assigned_to() {
    let db = world();
    assert_eq!(
        ticket_session_of(&db, KEY, "m1").unwrap().as_deref(),
        Some("Ann")
    );
    assert!(ticket_held_by(&db, KEY, "m1", "Ann").unwrap());
    assert!(!ticket_held_by(&db, KEY, "m1", "Bob").unwrap());
    assert!(!ticket_held_by(&db, KEY, "m3", "Ann").unwrap());
}

#[test]
fn only_another_open_ticket_keeps_a_session_busy() {
    let db = world();
    assert!(holds_other_open_ticket(&db, KEY, "Ann", "m1").unwrap());
    db.conn()
        .execute("UPDATE subjects SET closed_ts=?1 WHERE slug='m2'", [T0])
        .unwrap();
    assert!(!holds_other_open_ticket(&db, KEY, "Ann", "m1").unwrap());
    // Bob's only ticket is closed.
    assert!(!holds_other_open_ticket(&db, KEY, "Bob", "m9").unwrap());
}
