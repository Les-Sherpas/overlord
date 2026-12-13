//! Declaring and clearing a ticket's waits: what is refused, what is deduplicated, and who may clear.

use super::*;
use crate::swarm::waits::{Fact, clear_wait, declare_wait};

fn fact(kind: &'static str, target: &str) -> Fact {
    Fact {
        kind,
        target: target.to_owned(),
    }
}

const SHA: &str = "67516a8e0af64fcc0a1a78a409b75494e8ee1abc";

#[test]
fn a_wait_needs_a_fact_and_a_sha_overlord_can_see() {
    let fx = waits_fx();
    let db = fx.db();
    let err = declare_wait(&db, KEY, "a", "Ann", &[], T0, &|_| true).unwrap_err();
    assert!(
        err.message()
            .starts_with("a wait needs at least one --on fact: "),
        "{}",
        err.message()
    );
    let err = declare_wait(&db, KEY, "a", "Ann", &[fact("live", SHA)], T0, &|_| false).unwrap_err();
    assert!(
        err.message().starts_with(&format!("`live:{SHA}`: ")),
        "{}",
        err.message()
    );
    assert!(
        err.message()
            .ends_with("a sha fact is only ever read there. Wait on live:<owner/repo>#<n> instead")
    );
    assert_eq!(
        crate::swarm::waits::waits_of(&db, KEY, "a").unwrap(),
        vec![],
        "a refused declaration leaves no wait behind"
    );
}

/// A fact re-declared unchanged while open keeps its first declaration, so the supervisor's one reminder keyed on it is
/// not sent again; a changed fact (a new question) and a fact already held start afresh.
#[test]
fn an_open_fact_declared_again_keeps_its_declaration_and_a_new_or_held_one_starts_afresh() {
    let fx = waits_fx();
    let db = fx.db();
    let declared = |db: &overlord_db::Db| {
        crate::swarm::waits::waits_of(db, KEY, "a").unwrap()[0]
            .declared
            .clone()
    };
    let first_question = [fact("main", "2026-12-13T10:02:00Z")];
    declare_wait(&db, KEY, "a", "Ann", &first_question, T0, &|_| true).unwrap();
    let at_first = declared(&db);
    declare_wait(&db, KEY, "a", "Ann", &first_question, T0 + 900.0, &|_| true).unwrap();
    assert_eq!(
        declared(&db),
        at_first,
        "same open question, same declaration"
    );

    let new_question = [fact("main", "2026-12-13T10:30:00Z")];
    declare_wait(&db, KEY, "a", "Ann", &new_question, T0 + 1800.0, &|_| true).unwrap();
    let at_new = declared(&db);
    assert_ne!(at_new, at_first, "a new question is a new wait");

    db.conn()
        .execute(
            "UPDATE waits SET held_ts=? WHERE kind='main'",
            [T0 + 1900.0],
        )
        .unwrap();
    declare_wait(&db, KEY, "a", "Ann", &new_question, T0 + 2700.0, &|_| true).unwrap();
    assert_ne!(
        declared(&db),
        at_new,
        "a fact already held is declared afresh"
    );
}

#[test]
fn only_the_ticket_holder_declares_and_clears_and_a_declaration_replaces_the_set_without_repeats() {
    let fx = waits_fx();
    fx.session("Bob");
    let db = fx.db();
    let facts = [fact("merged", PR), fact("merged", PR), fact("live", SHA)];
    let err = declare_wait(&db, KEY, "a", "Bob", &facts, T0, &|_| true).unwrap_err();
    assert_eq!(err.message(), "a is assigned to Ann, not Bob");
    let rows = declare_wait(&db, KEY, "a", "Ann", &facts, T0, &|_| true).unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| (r.kind.as_str(), r.target.as_str()))
            .collect::<Vec<_>>(),
        [("live", SHA), ("merged", PR)],
        "a repeated fact is one wait"
    );
    let rows = declare_wait(
        &db,
        KEY,
        "a",
        "Ann",
        &[fact("merged", PR_8)],
        T0 + 1.0,
        &|_| true,
    )
    .unwrap();
    assert_eq!(rows.len(), 1, "a new declaration replaces the old set");

    let err = clear_wait(&db, KEY, "a", "Bob", 9.0).unwrap_err();
    assert_eq!(err.message(), "a is assigned to Ann, not Bob");
    assert_eq!(clear_wait(&db, KEY, "a", "Ann", 9.0).unwrap(), 1);
    assert_eq!(clear_wait(&db, KEY, "a", "Ann", 9.0).unwrap(), 0);
}
