//! The indexes step 98 adds and the ones the lowercased `repo` makes reachable: each is the index the planner picks for
//! the shape the code's reads use, on a db that holds rows. A plan is what the index buys: a scan or a temp b-tree where
//! the index is missing, the index where it is there.
//!
//! The `SQL` of each case is the statement the product runs, copied from the site named above it: a plan test cannot
//! reach a query a function builds inline, so the copy stands for it. What it pins is the schema, not the Rust — the
//! index's absence, or a `repo` stored in a second spelling, is what turns these plans back into scans.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::{Db, testdb};

/// One case's parameters: a boxed list so a string and a number sit in the same `Vec`.
type Params = Vec<Box<dyn rusqlite::ToSql>>;

fn param<T: rusqlite::ToSql + 'static>(v: T) -> Box<dyn rusqlite::ToSql> {
    Box::new(v)
}

macro_rules! sql {
    ($($v:expr),* $(,)?) => { vec![$(param($v)),*] };
}

/// The plan SQLite reads for `sql` under `params`, its detail column only: `SEARCH … USING INDEX …`, `SCAN …`,
/// `USE TEMP B-TREE …`, one line each.
fn plan(db: &Db, sql: &str, params: &Params) -> Vec<String> {
    let borrowed: Vec<&dyn rusqlite::ToSql> =
        params.iter().map(std::convert::AsRef::as_ref).collect();
    db.conn()
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .query_map(borrowed.as_slice(), |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

/// The same, for a case whose parameters are already references (a `&str` and a `&str`).
fn plan_of(db: &Db, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Vec<String> {
    db.conn()
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .query_map(params, |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

/// Whether the plan reaches `index`, whatever SQLite calls the step (`SEARCH`, `SCAN`, with or without `COVERING`).
fn uses(plan: &[String], index: &str) -> bool {
    plan.iter().any(|l| l.contains(index))
}

/// A db with one workspace and one row of each kind the cases read: a slot, its events, its link, its train and its
/// self-reviews, plus the standing sessions `standing_sessions` walks.
fn world() -> Db {
    let db = testdb();
    db.conn()
        .execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
             INSERT INTO sessions (workspace, name, profile, instance, created_ts) VALUES
               ('/w', 'Scout1', 'scout', '1', 0), ('/w', 'Scout2', 'scout', '2', 0),
               ('/w', 'Orch', 'orchestrator', NULL, 0), ('/w', 'Retired', 'scout', '3', 0);
             UPDATE sessions SET retired_ts=1 WHERE name='Retired';
             -- A slot and a link are their ticket's work (`merge_slot`/`task_links` name its slug, step 102).
             INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 't', 0);
             INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, ordered_ts, updated_ts)
               VALUES ('/w', 1, 'acme/one', 'main', 't', 'Ann', 10, 'h', 'called', 0, 0);
             INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES
               ('/w', 1, 0, 'ordered', ''), ('/w', 1, 1, 'called', '');
             INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
               VALUES ('/w', 't', 'acme/one', 10, 'open', 'b', 'branch', 0);
             INSERT INTO merge_train (id, workspace, repo, base, driver, state, train_pr, created_ts, updated_ts)
               VALUES (1, '/w', 'acme/one', 'main', 'Ann', 'live', 10, 0, 0);
             INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
               VALUES ('/w', 'acme/one', 1, 1, 1, 'h', 0);
             INSERT INTO merge_self_reviews (workspace, repo, pr, sha, tool, findings, summary, session, ts)
               VALUES ('/w', 'acme/one', 10, 'h', 'omp-review', 0, 'clean', 'Ann', 0);
             INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts)
               VALUES ('/w', 'acme/one', 10, 'h', 'p', '[]', 3, 0);",
        )
        .unwrap();
    db
}

/// F22: `merge_event` had no index and every one of its readers filters by `(workspace, slot_no)`. The slot is the
/// index's last column, so the id-range folds keep rowid order and need no sort.
#[test]
fn the_event_readers_search_by_their_slots_index_and_the_id_folds_need_no_sort() {
    let db = world();
    // `merge/slots.rs:520` (count of a kind), `:1537` (latest of a kind and detail), `:1545` (`head_moved`'s latest
    // call) and `:2271` (the last of three kinds): all lead with the slot.
    for (sql, params) in [
        (
            "SELECT COUNT(*) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3",
            sql!("/w", 1, "called"),
        ),
        (
            "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
            sql!("/w", 1, "called", ""),
        ),
        (
            "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind='called'",
            sql!("/w", 1),
        ),
        (
            "SELECT kind, detail FROM merge_event WHERE workspace=?1 AND slot_no=?2
               AND kind IN ('ci-override','head-moved','ci-red') ORDER BY id DESC LIMIT 1",
            sql!("/w", 1),
        ),
    ] {
        let p = plan(&db, sql, &params);
        assert!(uses(&p, "merge_event_slot"), "{sql}\n{p:#?}");
    }
    // `telemetry/pass.rs:87`: a slot's events between two ids, in id order. The index carries the slot, so no sort.
    let folded = plan_of(
        &db,
        "SELECT kind, ts FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND id>?3 AND id<?4 ORDER BY id",
        &[&"/w", &1, &0, &1_000],
    );
    assert!(uses(&folded, "USING INDEX merge_event_slot"), "{folded:#?}");
    assert!(
        !uses(&folded, "TEMP B-TREE"),
        "the fold reads its rows in id order: {folded:#?}"
    );
}

/// F6(b): `sessions_instance` guards a uniqueness nothing can look up through (its predicate names literal profiles a
/// bound `profile=?` cannot be proven to belong to), so the live-instance lookup has its own index.
#[test]
fn the_standing_session_lookups_use_the_live_instance_index() {
    let db = world();
    // `store/sessions.rs:295` and its `record_standing` update: `(workspace, profile, instance)` over the live rows.
    let standing = plan_of(
        &db,
        "SELECT * FROM sessions WHERE workspace=?1 AND profile=?2 AND retired_ts IS NULL ORDER BY instance",
        &[&"/w", &"scout"],
    );
    assert!(
        uses(&standing, "USING INDEX sessions_live_instance"),
        "{standing:#?}"
    );
    assert!(
        !uses(&standing, "TEMP B-TREE"),
        "the index is on `instance`, so the order is free: {standing:#?}"
    );
    // `store/sessions.rs:437`: `by_instance` binds `instance IS ?`, a NULL one included.
    let by_instance = plan_of(
        &db,
        "SELECT * FROM sessions WHERE workspace=?1 AND profile=?2 AND instance IS ? AND retired_ts IS NULL",
        &[&"/w", &"orchestrator", &None::<String>],
    );
    assert!(
        uses(&by_instance, "USING INDEX sessions_live_instance"),
        "{by_instance:#?}"
    );
    // The unique index cannot serve it: its predicate is a literal `profile IN (…)` list (three profiles at step 24,
    // five since `one-live-singleton-session`'s step 97), so forcing it onto the same statement is refused outright
    // (`no query solution`) rather than answered — the reason this lookup index exists beside it.
    let refused = db.conn().prepare(
        "EXPLAIN QUERY PLAN SELECT 1 FROM sessions INDEXED BY sessions_instance
          WHERE workspace=?1 AND profile=?2 AND retired_ts IS NULL",
    );
    let err = match refused {
        Err(e) => e.to_string(),
        Ok(mut s) => s
            .query_map(["/w", "scout"], |r| r.get::<_, String>(3))
            .err()
            .map_or_else(String::new, |e| e.to_string()),
    };
    assert!(
        err.contains("no query solution"),
        "sessions_instance must not serve a bound profile, but it did: {err:?}"
    );
}

/// F15: `subject_alerts_open` is partial, so a reader that omits `cleared_ts IS NULL` scans the table. Every reader in
/// `swarm/alerts.rs` and `supervisor/stagnation.rs`'s `clear_recovered` carries it; this pins what dropping it costs,
/// since the plans are the only thing that changes.
#[test]
fn a_subject_alert_reader_without_the_open_predicate_scans_the_table() {
    let db = world();
    db.conn()
        .execute_batch(
            "INSERT INTO subject_alerts (workspace, slug, kind, since_ts, detail, opened_ts, cleared_ts) VALUES
               ('/w', 't', 'stagnant', 0, '', 0, NULL), ('/w', 't', 'stagnant', 0, '', 0, 1);",
        )
        .unwrap();
    // `supervisor/stagnation.rs:948` as it stands, and `swarm/alerts.rs:199`.
    for (sql, params) in [
        (
            "SELECT a.slug, COALESCE(s.closed_ts IS NOT NULL, 1) FROM subject_alerts a
               LEFT JOIN subjects s ON s.workspace=a.workspace AND s.slug=a.slug
              WHERE a.workspace=?1 AND a.kind=?2 AND a.cleared_ts IS NULL",
            sql!("/w", "stagnant"),
        ),
        (
            "SELECT slug, kind, since_ts, detail FROM subject_alerts
              WHERE workspace=?1 AND cleared_ts IS NULL AND kind IN ('stagnant') ORDER BY slug, kind",
            sql!("/w"),
        ),
    ] {
        let p = plan(&db, sql, &params);
        assert!(uses(&p, "subject_alerts_open"), "{sql}\n{p:#?}");
    }
    // Without it the partial index does not apply: the reader walks every row, cleared ones included.
    let without = plan_of(
        &db,
        "SELECT a.slug, COALESCE(s.closed_ts IS NOT NULL, 1) FROM subject_alerts a
           LEFT JOIN subjects s ON s.workspace=a.workspace AND s.slug=a.slug
          WHERE a.workspace=?1 AND a.kind=?2",
        &[&"/w", &"stagnant"],
    );
    assert!(
        uses(&without, "SCAN a") && !uses(&without, "subject_alerts_open"),
        "dropping the predicate is a full scan: {without:#?}"
    );
}

/// F9: with `repo` stored in one spelling, `repo=lower(?N)` reaches the bare-column indexes the six defeated reads
/// could not use; six expression indexes would be needed for the same effect otherwise.
#[test]
fn a_lowercased_repo_reaches_the_indexes_built_on_the_column() {
    let db = world();
    let cases: [(&str, Params, &str); 5] = [
        (
            // `merge/slots/self_review.rs`: the newest self-review on a head.
            "SELECT sha FROM merge_self_reviews WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4
               ORDER BY ts DESC, id DESC LIMIT 1",
            sql!("/w", "acme/one", 10, "h"),
            "merge_self_reviews_head",
        ),
        (
            // `store/task_links.rs:262`, `:605`, `merge/slots.rs:150`.
            "SELECT slug FROM task_links WHERE workspace=?1 AND repo=lower(?2) AND pr=?3",
            sql!("/w", "acme/one", 10),
            "task_links_pr",
        ),
        (
            // `merge/train.rs:1011`, `:1067`, `:1166`.
            "SELECT id FROM merge_train WHERE workspace=?1 AND repo=lower(?2) AND train_pr=?3",
            sql!("/w", "acme/one", 10),
            "merge_train_pr",
        ),
        (
            // `merge/facts.rs:354`.
            "SELECT patch_id FROM merge_head_facts WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4",
            sql!("/w", "acme/one", 10, "h"),
            "sqlite_autoindex_merge_head_facts_1",
        ),
        (
            // `merge/slots.rs:318`: the partial index covers the live states.
            "SELECT slot_no FROM merge_slot WHERE workspace=?1 AND repo=lower(?2) AND pr=?3
               AND state IN ('preparing','ready','called','expired') ORDER BY slot_no LIMIT 1",
            sql!("/w", "acme/one", 10),
            "merge_slot_pr",
        ),
    ];
    for (sql, params, index) in cases {
        let p = plan(&db, sql, &params);
        assert!(
            uses(&p, index),
            "the planner must reach {index}: {sql}\n{p:#?}"
        );
    }
}
