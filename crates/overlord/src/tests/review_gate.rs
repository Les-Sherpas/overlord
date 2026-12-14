//! Delta reviews and the green gate. A head an approval of its pull request precedes is asked a delta review of what
//! changed since that approval, and a delta its reviewer finds outside the approved intent becomes a full review; every
//! verdict records which review it closed. A review goes to a reviewer only once its head's checks are green: a red,
//! running or unread head waits, a push meanwhile replaces the waiting request, and a review under way on a head that
//! turns red is cancelled and its reviewer told to drop it. `merge::slots::ask_review`, `reviewer::requests`,
//! `reviewer::dispatch`, `merge::ci::head_checks`.

use std::sync::Mutex;

use overlord_core::github::RollupItem;
use overlord_db::{Db, testdb};
use rusqlite::params;

use crate::merge::ci::{NO_CHECKS_SETTLE_SECONDS, record_ci};
use crate::merge::slots::{
    NewVerdict, ReviewKind, ReviewState, Verdict, ask_review, count_events, record_verdict,
    review_gate, review_state, slot_of_pr, verdict_on,
};
use crate::notice::RecordingNotify;
use crate::reviewer::dispatch::dispatch_reviews;
use crate::reviewer::requests::{
    RequestState, ReviewRequest, assign, fall_back_to_full, open_requests, request_by_id, settle,
    waited_for_reviewer,
};
use crate::store::sessions::{NewSession, add_worker};
use crate::store::tickets::{NewTicket, add as add_ticket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::slot_support::{ReadySlot, ready_slot};

const KEY: &str = "/test/review-gate";
const REPO: &str = "Les-Sherpas/overlord";
/// The slug as the db stores it (migration step 95).
const STORED: &str = "les-sherpas/overlord";
const T0: f64 = 1_800_000_000.0;
const PR: i64 = 1;

/// A workspace with Ann building `#1` (slot on `h1`, its checks green) and one idle pool reviewer, Rex.
fn base() -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    add_reviewer(&db, "Rex", "1");
    add_ticket(
        &db,
        KEY,
        &NewTicket {
            slug: "s1",
            title: "s1",
            body: "",
            session: Some("Ann"),
            repo: None,
            worktree: None,
            branch: None,
            opened_by: None,
        },
        T0,
    )
    .unwrap();
    ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: REPO,
            base: "main",
            pr: PR,
            slug: "s1",
            session: "Ann",
            head: "h1",
        },
        T0,
    );
    db
}

fn add_reviewer(db: &Db, name: &str, slot: &str) {
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts)
             VALUES ('reviewer', ?1, ?2, ?3, ?4, ?5, ?5)",
            params![KEY, slot, name, format!("pane-{slot}"), T0 - 60.0],
        )
        .unwrap();
}

fn slot_no(db: &Db) -> i64 {
    slot_of_pr(db, KEY, REPO, PR).unwrap().unwrap().slot_no
}

/// GitHub's checks on a head: `(name, conclusion)`, `PENDING` for one still running.
fn checks(states: &[(&str, &str)]) -> Vec<RollupItem> {
    states
        .iter()
        .map(|(name, state)| RollupItem {
            name: Some((*name).to_owned()),
            status: Some(
                if *state == "PENDING" {
                    "IN_PROGRESS"
                } else {
                    "COMPLETED"
                }
                .to_owned(),
            ),
            conclusion: (*state != "PENDING").then(|| (*state).to_owned()),
            ..RollupItem::default()
        })
        .collect()
}

fn green() -> Vec<RollupItem> {
    checks(&[("pr / rust", "SUCCESS"), ("pr / web", "SUCCESS")])
}

/// A push to `head` as the slots pass settles it: the slot back to `preparing` on the new head.
fn push(db: &Db, head: &str, now: f64) {
    db.conn()
        .execute(
            "UPDATE merge_slot SET head_sha=?1, state='preparing', updated_ts=?2 WHERE workspace=?3 AND pr=?4",
            params![head, now, KEY, PR],
        )
        .unwrap();
}

/// The slots pass reading `head`'s checks.
fn read_checks(db: &Db, head: &str, rollup: &[RollupItem], now: f64) {
    record_ci(db, KEY, slot_no(db), head, rollup, now).unwrap();
}

/// The slots pass asking the review of the slot's head.
fn ask(db: &Db, now: f64) -> bool {
    let s = slot_of_pr(db, KEY, REPO, PR).unwrap().unwrap();
    let gate = review_gate(db, KEY, REPO).unwrap();
    ask_review(db, KEY, &s, gate, now).unwrap()
}

fn verdict(db: &Db, sha: &str, verdict: Verdict, note: &str, now: f64) {
    record_verdict(
        db,
        KEY,
        &NewVerdict {
            repo: REPO,
            pr: PR,
            sha,
            reviewer: "Rex",
            verdict,
            note,
            severe: false,
        },
        now,
    )
    .unwrap();
}

/// The newest request asked for `sha`, open or closed.
fn request_of(db: &Db, sha: &str) -> ReviewRequest {
    let id: i64 = db
        .conn()
        .query_row(
            "SELECT id FROM review_requests WHERE sha=?1 ORDER BY id DESC LIMIT 1",
            [sha],
            |r| r.get(0),
        )
        .unwrap();
    request_by_id(db, id).unwrap().unwrap()
}

/// What the pool's pass hands out at `now`, `<sha> → <reviewer>`: it settles what ended first, so a verdict frees its
/// reviewer.
fn handed(db: &Db, now: f64) -> Vec<String> {
    settle(db, KEY, now).unwrap();
    assign(db, KEY, now)
        .unwrap()
        .into_iter()
        .map(|a| format!("{} → {}", a.request.sha.unwrap(), a.reviewer))
        .collect()
}

/// `h1` asked, handed to Rex and approved; then a push to `h2` whose checks are green.
fn approved_then_pushed(db: &Db) {
    assert!(ask(db, T0 + 1.0));
    assert_eq!(handed(db, T0 + 2.0), ["h1 → Rex"]);
    verdict(db, "h1", Verdict::Approved, "checked the flow", T0 + 10.0);
    push(db, "h2", T0 + 20.0);
    read_checks(db, "h2", &green(), T0 + 21.0);
}

#[test]
fn a_first_head_gets_a_full_review_and_a_head_after_an_approval_a_delta_review_of_what_changed_since()
 {
    let db = base();
    assert!(ask(&db, T0 + 1.0));
    let first = request_of(&db, "h1");
    assert_eq!(first.delta_from, None, "a first head is reviewed whole");
    assert_eq!(first.subject, "[s1] review: les-sherpas/overlord#1 h1");
    assert!(first.body.contains("Review h1."), "{}", first.body);
    assert_eq!(handed(&db, T0 + 2.0), ["h1 → Rex"]);
    verdict(&db, "h1", Verdict::Approved, "checked the flow", T0 + 10.0);
    assert_eq!(
        verdict_on(&db, KEY, REPO, PR, "h1").unwrap().unwrap().kind,
        ReviewKind::Full
    );

    push(&db, "h2", T0 + 20.0);
    read_checks(&db, "h2", &green(), T0 + 21.0);
    assert!(ask(&db, T0 + 22.0));
    let delta = request_of(&db, "h2");
    assert_eq!(delta.delta_from.as_deref(), Some("h1"));
    assert_eq!(
        delta.subject,
        "[s1] delta review: les-sherpas/overlord#1 h2"
    );
    assert!(
        delta.body.contains(
            "`git range-diff $(git merge-base origin/main h1)..h1 $(git merge-base origin/main h2)..h2`"
        ),
        "the ask names the range from the approved head to the new one: {}",
        delta.body
    );
    assert!(
        delta.body.contains("(Rex: checked the flow)"),
        "{}",
        delta.body
    );
    assert!(delta.body.contains("`full_review`"), "{}", delta.body);

    assert_eq!(handed(&db, T0 + 23.0), ["h2 → Rex"]);
    verdict(&db, "h2", Verdict::Approved, "conflict fix only", T0 + 30.0);
    let recorded = verdict_on(&db, KEY, REPO, PR, "h2").unwrap().unwrap();
    assert_eq!(
        (recorded.kind, recorded.delta_from.as_deref()),
        (ReviewKind::Delta, Some("h1"))
    );
    let s = slot_of_pr(&db, KEY, REPO, PR).unwrap().unwrap();
    assert_eq!(
        review_state(&db, KEY, &s, review_gate(&db, KEY, REPO).unwrap()).unwrap(),
        ReviewState::Approved,
        "a delta approval approves the new head"
    );
}

#[test]
fn a_delta_review_starts_from_the_newest_approval_and_names_the_changes_asked_since() {
    let db = base();
    approved_then_pushed(&db);
    assert!(ask(&db, T0 + 22.0));
    assert_eq!(handed(&db, T0 + 23.0), ["h2 → Rex"]);
    verdict(
        &db,
        "h2",
        Verdict::Changes,
        "src/a.rs:3 drops the guard",
        T0 + 30.0,
    );
    push(&db, "h3", T0 + 40.0);
    read_checks(&db, "h3", &green(), T0 + 41.0);
    assert!(ask(&db, T0 + 42.0));
    let delta = request_of(&db, "h3");
    assert_eq!(
        delta.delta_from.as_deref(),
        Some("h1"),
        "from the approved head, not the one sent back"
    );
    assert!(
        delta
            .body
            .contains("- Rex on h2: src/a.rs:3 drops the guard"),
        "{}",
        delta.body
    );
}

#[test]
fn a_delta_review_beyond_the_approved_intent_falls_back_to_a_full_review_recorded_as_such() {
    let db = base();
    approved_then_pushed(&db);
    assert!(ask(&db, T0 + 22.0));
    assert_eq!(handed(&db, T0 + 23.0), ["h2 → Rex"]);

    let refused =
        fall_back_to_full(&db, KEY, (REPO, PR, "h2"), "Sam", "new module", T0 + 24.0).unwrap_err();
    assert!(
        refused.message().contains("held by Rex, not Sam"),
        "{}",
        refused.message()
    );
    let none = fall_back_to_full(&db, KEY, (REPO, PR, "h9"), "Rex", "x", T0 + 24.0).unwrap_err();
    assert!(
        none.message().contains("no review of"),
        "{}",
        none.message()
    );

    let full = fall_back_to_full(
        &db,
        KEY,
        (REPO, PR, "h2"),
        "Rex",
        "adds a new verb",
        T0 + 25.0,
    )
    .unwrap();
    assert_eq!(
        (full.delta_from, full.fell_back.as_deref()),
        (None, Some("adds a new verb"))
    );
    assert_eq!(
        count_events(&db, KEY, slot_no(&db), "review-fell-back").unwrap(),
        1
    );
    let again =
        fall_back_to_full(&db, KEY, (REPO, PR, "h2"), "Rex", "still", T0 + 26.0).unwrap_err();
    assert!(
        again.message().contains("already a full review"),
        "{}",
        again.message()
    );

    verdict(
        &db,
        "h2",
        Verdict::Approved,
        "read the whole diff",
        T0 + 40.0,
    );
    let recorded = verdict_on(&db, KEY, REPO, PR, "h2").unwrap().unwrap();
    assert_eq!(
        (recorded.kind, recorded.delta_from),
        (ReviewKind::Fallback, None)
    );
}

#[test]
fn a_review_goes_out_only_once_its_heads_checks_are_green_and_a_push_meanwhile_replaces_it() {
    let db = base();
    push(&db, "h2", T0 + 10.0);
    read_checks(&db, "h2", &checks(&[("pr / rust", "PENDING")]), T0 + 11.0);
    assert!(ask(&db, T0 + 12.0));
    assert_eq!(
        handed(&db, T0 + 13.0),
        Vec::<String>::new(),
        "running checks hold it"
    );
    assert_eq!(
        waited_for_reviewer(&db, KEY, &request_of(&db, "h2"), T0 + 9_999.0).unwrap(),
        None,
        "a head held on CI is not waiting for a reviewer"
    );

    // A push before the checks finished: the new head's request replaces the old one, which no reviewer ever held.
    push(&db, "h3", T0 + 20.0);
    assert!(ask(&db, T0 + 21.0));
    let replaced = request_of(&db, "h2");
    assert_eq!(replaced.state, RequestState::Closed);
    assert!(
        replaced.note.starts_with("superseded by request"),
        "{}",
        replaced.note
    );
    assert!(!replaced.drop_due, "nobody held it: nobody to tell");
    assert_eq!(
        handed(&db, T0 + 22.0),
        Vec::<String>::new(),
        "a head not read yet waits"
    );

    read_checks(&db, "h3", &checks(&[("pr / rust", "FAILURE")]), T0 + 30.0);
    assert_eq!(
        handed(&db, T0 + 31.0),
        Vec::<String>::new(),
        "a red head waits"
    );

    read_checks(&db, "h3", &green(), T0 + 40.0);
    assert_eq!(handed(&db, T0 + 41.0), ["h3 → Rex"]);
    let open: Vec<String> = open_requests(&db, KEY)
        .unwrap()
        .into_iter()
        .filter_map(|r| r.sha)
        .collect();
    assert_eq!(open, ["h3"], "no review of a stale head stays open");
}

#[test]
fn a_head_read_with_no_check_at_all_is_green_once_the_settle_window_passed() {
    let db = base();
    push(&db, "h2", T0 + 10.0);
    read_checks(&db, "h2", &[], T0 + 10.0);
    assert!(ask(&db, T0 + 11.0));
    assert_eq!(
        handed(&db, T0 + 10.0 + NO_CHECKS_SETTLE_SECONDS - 1.0),
        Vec::<String>::new(),
        "GitHub may not show a fresh push's checks yet"
    );
    read_checks(&db, "h2", &[], T0 + 10.0 + NO_CHECKS_SETTLE_SECONDS);
    assert_eq!(
        handed(&db, T0 + 10.0 + NO_CHECKS_SETTLE_SECONDS),
        ["h2 → Rex"]
    );
}

fn notices_to(notify: &RecordingNotify, who: &str) -> Vec<String> {
    notify
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(to, _)| to == who)
        .map(|(_, text)| text.lines().next().unwrap_or("").to_owned())
        .collect()
}

#[tokio::test]
async fn a_review_under_way_on_a_head_that_turns_red_is_cancelled_and_its_reviewer_told_to_drop_it()
{
    let db = base();
    assert!(ask(&db, T0 + 1.0));
    let db = Mutex::new(db);
    let notify = RecordingNotify::default();
    dispatch_reviews(&db, KEY, &notify, T0 + 2.0).await.unwrap();
    assert_eq!(
        notices_to(&notify, "Rex"),
        ["[s1] review: les-sherpas/overlord#1 h1"]
    );

    read_checks(
        &db.lock().unwrap(),
        "h1",
        &checks(&[("pr / rust", "FAILURE")]),
        T0 + 30.0,
    );
    let sent = dispatch_reviews(&db, KEY, &notify, T0 + 40.0)
        .await
        .unwrap();
    assert_eq!(sent, [format!("{STORED}#1 h1: dropped by Rex")]);
    assert_eq!(
        notices_to(&notify, "Rex")[1],
        "[s1] review dropped: les-sherpas/overlord#1 h1"
    );
    let cancelled = request_of(&db.lock().unwrap(), "h1");
    assert_eq!(cancelled.state, RequestState::Closed);
    assert_eq!(cancelled.note, "checks red on h1: review cancelled");
    // Told once.
    dispatch_reviews(&db, KEY, &notify, T0 + 50.0)
        .await
        .unwrap();
    assert_eq!(notices_to(&notify, "Rex").len(), 2);

    // The checks rerun green on the same head: it is asked again and goes back to Rex.
    read_checks(&db.lock().unwrap(), "h1", &green(), T0 + 60.0);
    assert!(ask(&db.lock().unwrap(), T0 + 61.0));
    dispatch_reviews(&db, KEY, &notify, T0 + 62.0)
        .await
        .unwrap();
    assert_eq!(
        notices_to(&notify, "Rex")[2],
        "[s1] review: les-sherpas/overlord#1 h1"
    );
}

#[tokio::test]
async fn a_push_supersedes_a_held_review_and_its_reviewer_is_told_to_drop_it_unless_handed_the_new_head()
 {
    let db = base();
    assert!(ask(&db, T0 + 1.0));
    let db = Mutex::new(db);
    let notify = RecordingNotify::default();
    dispatch_reviews(&db, KEY, &notify, T0 + 2.0).await.unwrap();

    // The new head's checks still run: Rex is told to stop on h1, and h2 waits.
    {
        let db = db.lock().unwrap();
        push(&db, "h2", T0 + 10.0);
        read_checks(&db, "h2", &checks(&[("pr / rust", "PENDING")]), T0 + 11.0);
        assert!(ask(&db, T0 + 12.0));
    }
    let sent = dispatch_reviews(&db, KEY, &notify, T0 + 13.0)
        .await
        .unwrap();
    assert_eq!(sent, [format!("{STORED}#1 h1: dropped by Rex")]);

    // The next head is green at once: Rex is handed it, and that ask says it replaces h2's; no separate drop.
    {
        let db = db.lock().unwrap();
        push(&db, "h3", T0 + 20.0);
        read_checks(&db, "h3", &green(), T0 + 21.0);
        assert!(ask(&db, T0 + 22.0));
    }
    let sent = dispatch_reviews(&db, KEY, &notify, T0 + 23.0)
        .await
        .unwrap();
    assert_eq!(sent, [format!("{STORED}#1 h3 → Rex")]);
    assert_eq!(
        notices_to(&notify, "Rex"),
        [
            "[s1] review: les-sherpas/overlord#1 h1",
            "[s1] review dropped: les-sherpas/overlord#1 h1",
            "[s1] review: les-sherpas/overlord#1 h3",
        ]
    );
}

#[tokio::test]
async fn a_review_held_on_ci_counts_its_wait_for_a_reviewer_from_when_its_checks_turned_green() {
    let db = base();
    db.conn()
        .execute("DELETE FROM sessions WHERE name='Rex'", [])
        .unwrap();
    push(&db, "h2", T0);
    read_checks(&db, "h2", &checks(&[("pr / rust", "PENDING")]), T0);
    assert!(ask(&db, T0));
    let db = Mutex::new(db);
    let notify = RecordingNotify::default();
    let at_ten = dispatch_reviews(&db, KEY, &notify, T0 + 600.0)
        .await
        .unwrap();
    assert_eq!(
        at_ten,
        Vec::<String>::new(),
        "ten minutes on CI is no wait for a reviewer"
    );

    read_checks(&db.lock().unwrap(), "h2", &green(), T0 + 600.0);
    let at_four = dispatch_reviews(&db, KEY, &notify, T0 + 600.0 + 299.0)
        .await
        .unwrap();
    assert_eq!(at_four, Vec::<String>::new());
    let at_five = dispatch_reviews(&db, KEY, &notify, T0 + 600.0 + 300.0)
        .await
        .unwrap();
    assert_eq!(at_five, [format!("{STORED}#1 h2: waited 5 min")]);
}
