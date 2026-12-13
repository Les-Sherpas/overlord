//! The daily retention pass (`retention::prune`): the four rules that bound `memory_docs`, `web_audit`,
//! `watcher_history` and `ticket_history`, each on an injected frozen clock, and the fact that the `artifacts.clean`
//! job runs them.

use crate::api::auth::audit::AUDIT_DAYS;
use crate::lavish::clean::clean;
use crate::memory::index::SESSION_DOCS_MAX;
use crate::memory::store;
use crate::retention::{ROUTINE_PER_TICKET, prune};
use crate::store::history;
use overlord_db::Db;

const KEY: &str = "/test/workspace";
/// 2026-12-13T00:00:00Z: the pass's frozen clock, an arbitrary instant.
const NOW: f64 = 1_797_120_000.0;
const DAY: f64 = 86_400.0;

/// A db with one workspace and nothing else.
fn base_db() -> Db {
    let db = overlord_db::testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?, 0, 0)",
            [KEY],
        )
        .unwrap();
    db
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn strings(db: &Db, sql: &str) -> Vec<String> {
    db.conn()
        .prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn doc(db: &Db, source: &str, reference: &str, ts: f64) {
    db.conn()
        .execute(
            "INSERT INTO memory_docs (workspace, source, ref, text, tags, ts) VALUES (?, ?, ?, ?, '[]', ?)",
            rusqlite::params![KEY, source, reference, format!("text of {reference}"), ts],
        )
        .unwrap();
}

/// Past the cap the oldest session docs go and the newest stay; at the cap nothing does. The cap is 20 000, which a
/// test cannot reach with real rows, so the rule is exercised at its own cap.
#[test]
fn memory_docs_past_the_session_cap_drops_the_oldest_and_keeps_the_newest() {
    let db = base_db();
    let cap = 4;
    // Six docs, oldest first: `a.jsonl:1#0` is five days old, `a.jsonl:6#0` is today's.
    for i in 0..6 {
        doc(
            &db,
            "session",
            &format!("a.jsonl:{}#0", i + 1),
            NOW - f64::from(5 - i) * DAY,
        );
    }
    for source in ["subject", "note", "pin", "retain"] {
        doc(&db, source, "r", NOW - 100.0 * DAY);
    }
    // A vector and an embedding model on the session docs, to prove the pass never reads one.
    db.conn()
        .execute(
            "UPDATE memory_docs SET embedding=x'0000', embedding_model='m' WHERE source='session'",
            [],
        )
        .unwrap();

    // At the cap, nothing goes.
    assert_eq!(store::prune(&db, KEY, 6).unwrap(), 0);
    assert_eq!(
        store::prune(&db, KEY, cap).unwrap(),
        2,
        "the two oldest of six go"
    );

    assert_eq!(
        strings(
            &db,
            "SELECT ref FROM memory_docs WHERE source='session' ORDER BY ts"
        ),
        ["a.jsonl:3#0", "a.jsonl:4#0", "a.jsonl:5#0", "a.jsonl:6#0"],
        "the newest conversation is what a recall wants back"
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM memory_docs WHERE source IN ('subject','note','pin','retain')"
        ),
        4,
        "curated rows are never touched, whatever their age"
    );
    // The three triggers kept the external-content FTS index true through the deletes; `integrity-check` is FTS5's own
    // verdict on that, and it errors (never returns a row) on a mismatch.
    db.conn()
        .execute(
            "INSERT INTO memory_fts(memory_fts) VALUES('integrity-check')",
            [],
        )
        .unwrap();
    // The pass applies the shipped cap, which this corpus is far under.
    assert_eq!(SESSION_DOCS_MAX, 20_000);
    assert_eq!(
        prune(&db, NOW).unwrap().memory_docs,
        0,
        "six is far under it"
    );
}

/// `web_audit` keeps the row at the boundary and drops the one past it.
#[test]
fn web_audit_drops_rows_past_ninety_days_and_keeps_the_boundary() {
    let db = base_db();
    for (verb, ts) in [
        ("gone", NOW - (AUDIT_DAYS + 1.0) * DAY),
        ("boundary", NOW - AUDIT_DAYS * DAY),
        ("fresh", NOW),
    ] {
        db.conn()
            .execute(
                "INSERT INTO web_audit (ts, verb, outcome) VALUES (?, ?, 'ok')",
                rusqlite::params![ts, verb],
            )
            .unwrap();
    }

    let report = prune(&db, NOW).unwrap();

    assert_eq!(report.web_audit, 1);
    assert_eq!(
        strings(&db, "SELECT verb FROM web_audit ORDER BY ts"),
        ["boundary", "fresh"]
    );
}

/// The 30-day window keeps 30 days exactly and drops 30 days and one second.
#[test]
fn watcher_history_keeps_thirty_days_and_drops_a_second_past_it() {
    let db = base_db();
    for (slug, ts) in [
        ("gone", NOW - 30.0 * DAY - 1.0),
        ("boundary", NOW - 30.0 * DAY),
        ("kept", NOW - 29.0 * DAY),
    ] {
        db.conn()
            .execute(
                "INSERT INTO watcher_history (workspace, slug, ts, state) VALUES (?, ?, ?, '{}')",
                rusqlite::params![KEY, slug, ts],
            )
            .unwrap();
    }

    let report = prune(&db, NOW).unwrap();

    assert_eq!(report.watcher_history, 1, "the 30-day cap fires");
    assert_eq!(
        strings(&db, "SELECT slug FROM watcher_history ORDER BY ts"),
        ["boundary", "kept"]
    );
}

/// A ticket's routine entries are capped, newest kept; every milestone entry stays, so the panel keeps the story's
/// start, its counts and its "jump to start".
#[test]
fn ticket_history_caps_a_tickets_routine_entries_and_never_drops_a_milestone() {
    let db = base_db();
    let insert = |slug: &str, tier: &str, source: &str, ts: f64| {
        db.conn()
            .execute(
                "INSERT INTO ticket_history (workspace, slug, ts, kind, tier, text, source)
                 VALUES (?, ?, ?, 'summary', ?, ?, ?)",
                rusqlite::params![KEY, slug, ts, tier, source, source],
            )
            .unwrap();
    };
    // One long ticket: its creation, then the cap plus two routine revisions.
    for i in 0..(ROUTINE_PER_TICKET + 2) {
        insert(
            "long",
            "routine",
            &format!("watcher:{i}"),
            1_000.0 + f64::from(i32::try_from(i).unwrap()),
        );
    }
    insert("long", "milestone", "created", 500.0);
    // A short ticket: nothing to trim.
    for i in 0..3 {
        insert(
            "short",
            "routine",
            &format!("short:{i}"),
            1_000.0 + f64::from(i),
        );
    }

    let report = prune(&db, NOW).unwrap();

    assert_eq!(report.ticket_history, 2, "the two oldest routine revisions");
    let page = history::page(&db, KEY, "long", None, 200).unwrap();
    assert_eq!(
        page.entries.iter().filter(|e| e.tier == "routine").count(),
        usize::try_from(ROUTINE_PER_TICKET).unwrap()
    );
    assert!(
        page.entries
            .iter()
            .any(|e| e.tier == "milestone" && e.text == "created"),
        "the story's start stays"
    );
    let newest = format!("watcher:{}", ROUTINE_PER_TICKET + 1);
    assert_eq!(
        page.entries.first().map(|e| e.text.as_str()),
        Some(newest.as_str()),
        "the newest routine revision stays"
    );
    assert_eq!(
        history::page(&db, KEY, "short", None, 200)
            .unwrap()
            .entries
            .len(),
        3
    );
    assert_eq!(prune(&db, NOW).unwrap().ticket_history, 0, "idempotent");
}

/// The daily job runs the pass on its own handle and reports each rule's count, so an operator sees what it dropped.
#[test]
fn the_artifacts_job_runs_the_retention_pass() {
    let db = base_db();
    let state = tempfile::tempdir().unwrap();
    db.conn()
        .execute(
            "INSERT INTO watcher_history (workspace, slug, ts, state) VALUES (?, 'old', ?, '{}')",
            rusqlite::params![KEY, NOW - 31.0 * DAY],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO web_audit (ts, verb, outcome) VALUES (?, 'old', 'ok')",
            [NOW - 91.0 * DAY],
        )
        .unwrap();
    doc(&db, "session", "gone.jsonl:1#0", NOW - 20.0 * DAY);

    let out = clean(&db, state.path(), NOW).unwrap();

    assert_eq!(out["rows"], 0);
    assert_eq!(out["archives"], 0);
    assert_eq!(out["retention"]["watcher_history"], 1);
    assert_eq!(out["retention"]["web_audit"], 1);
    assert_eq!(out["retention"]["ticket_history"], 0);
    assert_eq!(
        out["retention"]["memory_docs"], 0,
        "one doc is far under the 20 000 cap; the other rules are what fire here"
    );
}
