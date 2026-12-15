//! The ticket history's writers and its migration: what a note, a summary revision, a wait declared or released, a
//! merge event, a review, an assignment, a start and a close append, that appending the same fact twice stores it once,
//! that a row is never updated, and that step 54 fills the table from what a db held before it, from step 52 or 53.

use crate::watcher::state::{Confidence, TicketState};
use crate::watcher::store::{ReadTo, Success};
use overlord_db::Db;
use overlord_db::history;
use rusqlite::params;

const KEY: &str = "/test/workspace";

/// A db with the workspace, its main session Lead and a ticket of Ann.
fn base_db() -> Db {
    let db = overlord_db::testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?, 0, 0)",
            [KEY],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, created_ts) VALUES (?, 'Ann', 0)",
            [KEY],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, created_ts, main, profile)
             VALUES (?, 'Lead', 0, 1, 'lead')",
            [KEY],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, id, title, session, created_ts)
             VALUES (?, 'fix-login', 'F', 'Fix the login redirect', 'Ann', 5.0)",
            [KEY],
        )
        .unwrap();
    db
}

/// The workspace's history entries (each test holds one ticket), oldest first.
fn texts(db: &Db) -> Vec<(String, String, String)> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT kind, tier, text FROM ticket_history WHERE workspace=?
              ORDER BY ts, id",
        )
        .unwrap();
    stmt.query_map([KEY], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_note_appends_one_milestone_entry_and_keeps_the_whole_note_in_its_detail() {
    let db = base_db();
    crate::store::notes::add_note(
        &db,
        KEY,
        "fix-login",
        "Ann",
        "Moved the guard.\n\nThen ran `just check`.",
        10.0,
    )
    .unwrap();
    let rows = texts(&db);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0],
        ("note".into(), "milestone".into(), "Moved the guard.".into())
    );
    let detail: String = db
        .conn()
        .query_row(
            "SELECT detail FROM ticket_history WHERE workspace=? AND slug='fix-login'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(detail, "Moved the guard.\n\nThen ran `just check`.");
    let by: String = db
        .conn()
        .query_row(
            "SELECT author FROM ticket_history WHERE workspace=?",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(by, "Ann");
}

#[test]
fn a_summary_revision_is_the_patch_against_the_state_before_it() {
    let db = base_db();
    watcher(&db);
    let before = state("implementing", 0.6, "Cutover C1 done. Data intact.");
    crate::watcher::store::record_success(
        &db,
        KEY,
        "fix-login",
        &Success {
            state: &before,
            read: ReadTo {
                session: Some("Ann"),
                cursor: Some("c1"),
            },
            model: "m",
            next: 20.0,
        },
        20.0,
    )
    .unwrap();
    let first = texts(&db);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].0, "summary");

    let after = state("implementing", 0.9, "Data intact. Queue unpaused.");
    crate::watcher::store::record_success(
        &db,
        KEY,
        "fix-login",
        &Success {
            state: &after,
            read: ReadTo {
                session: Some("Ann"),
                cursor: Some("c2"),
            },
            model: "m",
            next: 40.0,
        },
        40.0,
    )
    .unwrap();
    let rows = texts(&db);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[1].2, "Queue unpaused.");
    let data: String = db
        .conn()
        .query_row(
            "SELECT data FROM ticket_history WHERE workspace=? AND kind='summary' ORDER BY ts DESC LIMIT 1",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(data["patch"]["add"], serde_json::json!(["Queue unpaused."]));
    assert_eq!(
        data["patch"]["del"],
        serde_json::json!(["Cutover C1 done."])
    );
    assert_eq!(data["progress"], serde_json::json!([0.6, 0.9]));

    // The same summary a second time appends nothing.
    crate::watcher::store::record_success(
        &db,
        KEY,
        "fix-login",
        &Success {
            state: &after,
            read: ReadTo {
                session: Some("Ann"),
                cursor: Some("c3"),
            },
            model: "m",
            next: 60.0,
        },
        60.0,
    )
    .unwrap();
    assert_eq!(texts(&db).len(), 2);
}

/// A watcher's reading of a ticket, at `progress` and with `summary`.
fn state(status: &str, progress: f64, summary: &str) -> TicketState {
    TicketState {
        confidence: Confidence {
            reason: "Read from the turns.".to_owned(),
            value: 0.8,
        },
        current_status: status.to_owned(),
        previous_status: "implementing".to_owned(),
        progress,
        remaining: "the review".to_owned(),
        remaining_minutes: Some(10.0),
        summary: summary.to_owned(),
        updated_at: "2026-12-08T10:00:00Z".to_owned(),
        waiting_on: String::new(),
    }
}

fn watcher(db: &Db) {
    db.conn()
        .execute(
            "INSERT INTO watchers (workspace, slug, next_run_ts) VALUES (?, 'fix-login', 0)",
            [KEY],
        )
        .unwrap();
}

#[test]
fn a_wait_appends_its_block_and_its_release_and_a_second_replay_appends_neither() {
    let db = base_db();
    let entry = overlord_core::ticket_history::wait_declared_entry(
        10.0,
        "main",
        "",
        "Ann",
        "wait:main::10",
    );
    assert!(history::insert(db.conn(), KEY, "fix-login", &entry).unwrap());
    assert!(!history::insert(db.conn(), KEY, "fix-login", &entry).unwrap());
    let released = overlord_core::ticket_history::wait_released_entry(
        12.0,
        "main",
        "",
        "Lead answered",
        "wait:main::10:released",
    );
    assert!(history::insert(db.conn(), KEY, "fix-login", &released).unwrap());
    let rows = texts(&db);
    assert_eq!(rows[0].0, "blocked");
    assert_eq!(rows[1].0, "unblocked");
    assert_eq!(
        rows[1].2,
        "No longer waiting on the main session: Lead answered."
    );
}

#[test]
fn a_slot_event_appends_the_entry_its_kind_names_to_its_ticket_and_skips_the_rest() {
    use crate::merge::slots::{event, slot_of_pr};
    use crate::tests::slot_support::{ReadySlot, ready_slot};
    let db = base_db();
    let slot = ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: "acme/app",
            base: "main",
            pr: 7,
            slug: "fix-login",
            session: "Ann",
            head: "abc",
        },
        1.0,
    );
    event(&db, KEY, slot.slot_no, 10.0, "called", "abc").unwrap();
    event(&db, KEY, slot.slot_no, 11.0, "reviewer", "Ann").unwrap();
    event(&db, KEY, slot.slot_no, 12.0, "merged", "abc").unwrap();
    let rows = texts(&db);
    // `ready_slot` logs its own ordered, attached and ready events, and its attach records the pull request's link,
    // opened, as a real attach does: four before the two this test appends.
    assert_eq!(rows.len(), 6, "{rows:?}");
    assert_eq!(rows[1].0, "pr_opened");
    assert_eq!(
        rows[4],
        (
            "merge_ticket".into(),
            "routine".into(),
            "Merge slot #1 called for acme/app #7.".into()
        )
    );
    assert_eq!(rows[5].0, "pr_merged");
    assert!(slot_of_pr(&db, KEY, "acme/app", 7).unwrap().is_some());
}

#[test]
fn a_review_verdict_on_a_slots_pull_request_lands_in_its_tickets_history() {
    use crate::merge::slots::{NewVerdict, Verdict, record_verdict};
    use crate::tests::slot_support::{ReadySlot, ready_slot};
    let db = base_db();
    ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: "acme/app",
            base: "main",
            pr: 7,
            slug: "fix-login",
            session: "Ann",
            head: "abc",
        },
        1.0,
    );
    record_verdict(
        &db,
        KEY,
        &NewVerdict {
            repo: "acme/app",
            pr: 7,
            sha: "abc",
            reviewer: "Bob",
            verdict: Verdict::Approved,
            note: "ok",
            severe: false,
        },
        20.0,
    )
    .unwrap();
    let rows = texts(&db);
    assert_eq!(
        rows.last().cloned(),
        Some((
            "review".into(),
            "milestone".into(),
            "Review of acme/app #7: approved.".into()
        )),
        "{rows:?}"
    );
}

#[test]
fn an_entry_is_never_updated_and_its_head_is_the_newest_id() {
    let db = base_db();
    crate::store::notes::add_note(&db, KEY, "fix-login", "Ann", "One.", 10.0).unwrap();
    crate::store::notes::add_note(&db, KEY, "fix-login", "Ann", "Two.", 11.0).unwrap();
    let refused = db
        .conn()
        .execute(
            "UPDATE ticket_history SET text='rewritten' WHERE workspace=?",
            [KEY],
        )
        .unwrap_err();
    assert!(refused.to_string().contains("append-only"), "{refused}");
    let heads = crate::store::history::heads(&db, KEY).unwrap();
    let newest: i64 = db
        .conn()
        .query_row("SELECT MAX(id) FROM ticket_history", [], |r| r.get(0))
        .unwrap();
    assert_eq!(heads.get("fix-login"), Some(&newest));
}

#[test]
fn the_page_reads_newest_first_and_names_the_cursor_of_the_older_one() {
    let db = base_db();
    for i in 0..5 {
        crate::store::notes::add_note(
            &db,
            KEY,
            "fix-login",
            "Ann",
            &format!("Entry {i}."),
            10.0 + f64::from(i),
        )
        .unwrap();
    }
    let first = crate::store::history::page(&db, KEY, "fix-login", None, 2).unwrap();
    assert_eq!(
        first
            .entries
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>(),
        vec!["Entry 4.", "Entry 3."]
    );
    let cursor = first
        .next_before
        .expect("a page with more behind it names the next");
    let second = crate::store::history::page(&db, KEY, "fix-login", Some(&cursor), 2).unwrap();
    assert_eq!(
        second
            .entries
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>(),
        vec!["Entry 2.", "Entry 1."]
    );
    let last = crate::store::history::page(
        &db,
        KEY,
        "fix-login",
        Some(&second.next_before.clone().unwrap()),
        2,
    )
    .unwrap();
    assert_eq!(last.entries.len(), 1);
    assert_eq!(last.next_before, None);
    assert!(crate::store::history::page(&db, KEY, "fix-login", Some("nope"), 2).is_err());
}

/// A db migrated through `done` steps, holding a ticket's notes, watcher history, waits, merge facts and stamps; then
/// every remaining step runs, step 54 filling the history. Returns its kinds and the db.
fn backfilled_from(done: usize) -> (Vec<String>, rusqlite::Connection) {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    overlord_db::migrate(&conn, &overlord_db::MIGRATIONS[..done]).unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('{KEY}', 0, 0);
         INSERT INTO sessions (workspace, name, created_ts) VALUES ('{KEY}', 'Ann', 0);
         INSERT INTO subjects (workspace, slug, id, title, session, created_ts, started_ts, closed_ts, opened_by)
           VALUES ('{KEY}', 't', 'T', 'T', 'Ann', 5, 6, 40, 'Lead');
         INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('{KEY}', 't', 'Ann', 'A note.', 10);
         INSERT INTO watchers (workspace, slug) VALUES ('{KEY}', 't');
         INSERT INTO watcher_history (workspace, slug, ts, state) VALUES
           ('{KEY}', 't', 20, '{{\"current_status\":\"working\",\"summary\":\"Read the router.\",\"progress\":0.2}}'),
           ('{KEY}', 't', 30, '{{\"current_status\":\"working\",\"summary\":\"Wrote the test.\",\"progress\":0.5}}');
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts, released_ts, evidence)
           VALUES ('{KEY}', 't', 'Ann', 'main', '', 22, 25, 'Lead answered');
         INSERT INTO merge_event (workspace, repo, pr, ts, kind, detail) VALUES ('{KEY}', 'acme/app', 7, 35, 'merged', 'abc');
         INSERT INTO merge_ticket (workspace, repo, base, pr, slug, session, head_sha, state, requested_ts, updated_ts)
           VALUES ('{KEY}', 'acme/app', 'main', 7, 't', 'Ann', 'abc', 'merged', 30, 35);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts)
           VALUES ('{KEY}', 'acme/app', 7, 'abc', 'Bob', 'approved', '', 33);"
    ))
    .unwrap();
    overlord_db::migrate(&conn, overlord_db::MIGRATIONS).unwrap();
    let kinds = conn
        .prepare("SELECT kind FROM ticket_history WHERE workspace=? ORDER BY ts, id")
        .unwrap()
        .query_map([KEY], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    (kinds, conn)
}

#[test]
fn step_54_fills_the_history_from_a_db_at_step_52_or_53() {
    // Oldest first, each fact at its own timestamp.
    let expected = vec![
        "created",    // 5
        "dispatched", // 6
        "note",       // 10
        "summary",    // 20
        "blocked",    // 22
        "unblocked",  // 25
        "summary",    // 30
        "review",     // 33
        "pr_merged",  // 35
        "closed",     // 40
    ];
    // 52: the strike tables are still there and step 53 drops them first; 53: they are gone already.
    for done in [52, 53] {
        let (kinds, conn) = backfilled_from(done);
        assert_eq!(kinds, expected, "from step {done}");
        // The two revisions are patches against one another.
        let second: String = conn
            .query_row(
                "SELECT data FROM ticket_history WHERE kind='summary' ORDER BY ts DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let second: serde_json::Value = serde_json::from_str(&second).unwrap();
        assert_eq!(
            second["patch"]["add"],
            serde_json::json!(["Wrote the test."])
        );
        assert_eq!(
            second["patch"]["del"],
            serde_json::json!(["Read the router."])
        );
        let blocked_ts: f64 = conn
            .query_row(
                "SELECT ts FROM ticket_history WHERE kind=? ORDER BY ts LIMIT 1",
                params!["blocked"],
                |r| r.get(0),
            )
            .unwrap();
        assert!((blocked_ts - 22.0).abs() < f64::EPSILON);
    }
}
