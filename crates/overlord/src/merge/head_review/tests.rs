#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use overlord_db::{Db, testdb};

use super::*;
use crate::merge::facts::{HeadFacts, save_head_facts};
use crate::merge::slots::slot_of_no;
use crate::store::workspaces::{WorkspaceFields, init_workspace};

const KEY: &str = "/w";
const T0: f64 = 1_800_000_000.0;
const REPO: &str = "Acme/App";
const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// A workspace with slot #1 holding `REPO#5` on `head`, preparing.
fn fixture(head: &str) -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    db.conn()
        .execute_batch(&format!(
            "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('worker', '{KEY}', 'Ann', {T0});
             INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES ('{KEY}', 'fix', '', 'Ann', {T0});
             INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts,
                                     phase_ts, updated_ts)
             VALUES ('{KEY}', 1, '{REPO}', 5, 'main', 'fix', 'Ann', '{head}', 'preparing', {T0}, {T0}, {T0});
             INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
             VALUES ('{KEY}', 'fix', lower('{REPO}'), 'main', 'fix', 5, 'open', 'merge-slot', 1, {T0});"
        ))
        .unwrap();
    db
}

fn slot(db: &Db) -> Slot {
    slot_of_no(db, KEY, 1).unwrap().unwrap()
}

fn push(db: &Db, head: &str) {
    db.conn()
        .execute("UPDATE merge_slot SET head_sha=?1 WHERE slot_no=1", [head])
        .unwrap();
}

fn state_of(db: &Db, sha: &str) -> Option<ReviewState> {
    review_of_head(db, KEY, REPO, 5, sha)
        .unwrap()
        .map(|r| r.state)
}

fn jobs(db: &Db) -> i64 {
    db.conn()
        .query_row(
            "SELECT COUNT(*) FROM jobs WHERE type='merge.review'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

fn facts(db: &Db, sha: &str, patch_id: &str, lines: i64) {
    save_head_facts(
        db,
        KEY,
        REPO,
        5,
        sha,
        &HeadFacts {
            patch_id: patch_id.to_owned(),
            files: vec!["src/a.rs".to_owned()],
            changed_lines: lines,
        },
        T0,
    )
    .unwrap();
}

fn reviewed(db: &Db, sha: &str, findings: i64, at: f64) {
    let on = Slot {
        head_sha: sha.to_owned(),
        ..slot(db)
    };
    record_self_review(
        db,
        KEY,
        &on,
        &NewSelfReview {
            sha,
            tool: ReviewTool::OmpReview,
            findings,
            summary: "reviewed",
            session: "Ann",
        },
        at,
    )
    .unwrap();
}

#[test]
fn a_second_sighting_of_a_head_schedules_nothing() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    ensure_head_review(&db, KEY, &slot(&db), T0 + 10.0).unwrap();
    let rows: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM merge_head_reviews", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1);
    assert_eq!(state_of(&db, A), Some(ReviewState::Waiting));
    assert_eq!(jobs(&db), 0, "still inside the debounce");
}

#[test]
fn a_stale_slot_snapshot_cannot_queue_or_announce_a_review() {
    let db = fixture(A);
    let stale = slot(&db);
    ensure_head_review(&db, KEY, &stale, T0).unwrap();
    push(&db, B);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 10.0).unwrap();

    ensure_head_review(&db, KEY, &stale, T0 + 200.0).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Superseded));
    assert_eq!(state_of(&db, B), Some(ReviewState::Waiting));
    assert_eq!(jobs(&db), 0);

    for _ in 0..2 {
        ensure_head_review(&db, KEY, &slot(&db), T0 + 200.0).unwrap();
    }
    assert_eq!(state_of(&db, B), Some(ReviewState::Queued));
    assert_eq!(jobs(&db), 1);
    assert_eq!(
        crate::merge::slots::count_events(&db, KEY, 1, review_event::QUEUED).unwrap(),
        1
    );
}

#[test]
fn a_newer_head_supersedes_a_waiting_or_queued_review_of_the_older_one() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    ensure_head_review(&db, KEY, &slot(&db), T0 + DEBOUNCE_SECONDS).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Queued));
    push(&db, B);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 100.0).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Superseded));
    assert_eq!(state_of(&db, B), Some(ReviewState::Waiting));
}

#[test]
fn a_head_pushed_back_to_after_a_newer_one_is_reviewed_again() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    push(&db, B);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 30.0).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Superseded));
    push(&db, A);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 60.0).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Waiting));
    ensure_head_review(&db, KEY, &slot(&db), T0 + 60.0 + DEBOUNCE_SECONDS).unwrap();
    assert_eq!(
        [state_of(&db, A), state_of(&db, B)],
        [Some(ReviewState::Queued), Some(ReviewState::Superseded)]
    );
}

#[test]
fn a_burst_of_pushes_inside_the_debounce_queues_only_the_last_head() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    push(&db, B);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 30.0).unwrap();
    push(&db, C);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 60.0).unwrap();
    ensure_head_review(&db, KEY, &slot(&db), T0 + 60.0 + DEBOUNCE_SECONDS).unwrap();
    assert_eq!(
        [state_of(&db, A), state_of(&db, B), state_of(&db, C)],
        [
            Some(ReviewState::Superseded),
            Some(ReviewState::Superseded),
            Some(ReviewState::Queued)
        ]
    );
    assert_eq!(jobs(&db), 1);
}

#[test]
fn a_head_with_the_patch_id_of_a_clean_reviewed_head_carries_its_review() {
    let db = fixture(A);
    facts(&db, A, "p1", 10);
    reviewed(&db, A, 0, T0);
    push(&db, B);
    facts(&db, B, "p1", 10);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 10.0).unwrap();
    assert_eq!(state_of(&db, B), Some(ReviewState::Carried));
    let carried = self_review_on(&db, KEY, &slot(&db)).unwrap().unwrap();
    assert_eq!(
        (carried.findings, carried.session.as_str()),
        (0, "overlord")
    );
    assert!(
        carried.summary.contains("carried from aaaaaaa"),
        "{}",
        carried.summary
    );
    assert_eq!(jobs(&db), 0, "a pure rebase costs no review");
}

#[test]
fn a_rebase_that_resolved_a_conflict_is_reviewed_again() {
    let db = fixture(A);
    facts(&db, A, "p1", 10);
    reviewed(&db, A, 0, T0);
    push(&db, B);
    facts(&db, B, "p2", 12);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 10.0).unwrap();
    ensure_head_review(&db, KEY, &slot(&db), T0 + 10.0 + DEBOUNCE_SECONDS).unwrap();
    assert_eq!(state_of(&db, B), Some(ReviewState::Queued));
    assert!(self_review_on(&db, KEY, &slot(&db)).unwrap().is_none());
}

#[test]
fn a_head_reviewed_with_findings_left_is_never_carried() {
    let db = fixture(A);
    facts(&db, A, "p1", 10);
    reviewed(&db, A, 0, T0);
    reviewed(&db, A, 2, T0 + 1.0);
    push(&db, B);
    facts(&db, B, "p1", 10);
    ensure_head_review(&db, KEY, &slot(&db), T0 + 10.0).unwrap();
    assert_eq!(state_of(&db, B), Some(ReviewState::Waiting));
}

#[test]
fn a_hand_review_covers_a_waiting_review_and_none_is_queued() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    reviewed(&db, A, 0, T0 + 5.0);
    ensure_head_review(&db, KEY, &slot(&db), T0 + DEBOUNCE_SECONDS).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Covered));
    assert_eq!(jobs(&db), 0);
}

#[test]
fn a_head_over_the_line_limit_is_skipped_once() {
    let db = fixture(A);
    facts(&db, A, "p1", MAX_LINES + 1);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    let skipped = ensure_head_review(&db, KEY, &slot(&db), T0 + DEBOUNCE_SECONDS).unwrap();
    assert_eq!(
        skipped,
        Ensured::Skipped {
            lines: MAX_LINES + 1
        }
    );
    assert_eq!(
        ensure_head_review(&db, KEY, &slot(&db), T0 + 200.0).unwrap(),
        Ensured::Quiet,
        "told once"
    );
    assert_eq!(state_of(&db, A), Some(ReviewState::Skipped));
    assert_eq!(jobs(&db), 0);
}

#[test]
fn a_queued_review_whose_job_is_lost_fails_once() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    ensure_head_review(&db, KEY, &slot(&db), T0 + DEBOUNCE_SECONDS).unwrap();
    db.conn().execute_batch("DELETE FROM jobs").unwrap();
    let failed = ensure_head_review(&db, KEY, &slot(&db), T0 + 200.0).unwrap();
    assert_eq!(
        failed,
        Ensured::Failed {
            error: "its job was lost".to_owned()
        }
    );
    assert_eq!(
        ensure_head_review(&db, KEY, &slot(&db), T0 + 300.0).unwrap(),
        Ensured::Quiet
    );
}

#[test]
fn a_slot_that_moved_on_leaves_no_live_review_behind() {
    let db = fixture(A);
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    db.conn()
        .execute_batch("UPDATE merge_slot SET state='cancelled' WHERE slot_no=1")
        .unwrap();
    sweep_orphans(&db, KEY, T0 + 60.0).unwrap();
    assert_eq!(state_of(&db, A), Some(ReviewState::Superseded));
}

#[test]
fn review_missing_names_a_green_head_whose_review_failed_and_never_one_in_flight() {
    let db = fixture(A);
    let green: Vec<overlord_core::github::RollupItem> = serde_json::from_value(serde_json::json!([
        {"name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS"}
    ]))
    .unwrap();
    crate::merge::ci::record_ci(&db, KEY, 1, A, &green, T0).unwrap();
    assert_eq!(
        review_missing(&db, KEY, &slot(&db)).unwrap(),
        None,
        "not seen yet"
    );
    ensure_head_review(&db, KEY, &slot(&db), T0).unwrap();
    assert_eq!(
        review_missing(&db, KEY, &slot(&db)).unwrap(),
        None,
        "in flight"
    );
    ensure_head_review(&db, KEY, &slot(&db), T0 + DEBOUNCE_SECONDS).unwrap();
    db.conn().execute_batch("DELETE FROM jobs").unwrap();
    ensure_head_review(&db, KEY, &slot(&db), T0 + 200.0).unwrap();
    let missing = review_missing(&db, KEY, &slot(&db)).unwrap().unwrap();
    assert!(missing.contains("failed"), "{missing}");
    reviewed(&db, A, 1, T0 + 300.0);
    let missing = review_missing(&db, KEY, &slot(&db)).unwrap().unwrap();
    assert!(missing.contains("1 finding open"), "{missing}");
    reviewed(&db, A, 0, T0 + 400.0);
    assert_eq!(review_missing(&db, KEY, &slot(&db)).unwrap(), None);
}
