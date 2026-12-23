//! Merge slots as a test needs them: a slot ordered, holding its pull request on a head, and marked ready, so a test of a
//! reader (the panel, a pass) starts from a slot a session would hold. Its review is never asked here: a test
//! that needs one asks it (`slots::ask_review`, `requests::request_merge`) with the subject and pin it checks.

use overlord_db::Db;
use rusqlite::params;

use crate::merge::slots::{NewOrder, Size, Slot, event, order, slot_of_no};

/// The slot [`ready_slot`] builds: its lane, its work ticket and session, and the pull request it holds on `head`.
#[derive(Debug, Clone, Copy)]
pub struct ReadySlot<'a> {
    pub repo: &'a str,
    pub base: &'a str,
    pub pr: i64,
    pub slug: &'a str,
    pub session: &'a str,
    pub head: &'a str,
}

/// A slot ordered at `now`, holding `r.pr` on `r.head` (its task's link, as an attach records it) and marked ready, with
/// its `ordered`, `attached` and `ready` events and its head's checks read green (`pr / rust` passed), as it must be to be
/// ready; no review asked.
#[allow(
    clippy::expect_used,
    reason = "test support: a slot that cannot be built is the test's failure"
)]
pub fn ready_slot(db: &Db, key: &str, r: &ReadySlot<'_>, now: f64) -> Slot {
    let ordered = order(
        db,
        key,
        &NewOrder {
            repo: r.repo,
            repo_id: None,
            base: r.base,
            default_base: r.base,
            slug: r.slug,
            session: r.session,
            branch: "feat/x",
            areas: &[],
            size: Size::Medium,
            eta_minutes: None,
            depends: &[],
            note: None,
        },
        now,
    )
    .expect("order the slot");
    db.conn()
        .execute(
            "UPDATE merge_slot SET pr=?1, head_sha=?2, state='ready', phase_ts=?3, updated_ts=?3
              WHERE workspace=?4 AND slot_no=?5",
            params![r.pr, r.head, now, key, ordered.slot_no],
        )
        .expect("attach its pull request");
    crate::store::task_links::attach_link(
        db,
        key,
        ordered.slot_no,
        &crate::store::task_links::Row {
            slug: r.slug,
            repo: r.repo,
            pr: r.pr,
            state: overlord_core::github::PrState::Open,
            head: "feat/x",
            how: crate::store::task_links::How::MergeSlot,
            slot_no: Some(ordered.slot_no),
            repo_id: None,
        },
        now,
    )
    .expect("its pull request's link");
    crate::merge::ci::record_ci(
        db,
        key,
        ordered.slot_no,
        r.head,
        &[overlord_core::github::RollupItem {
            name: Some("pr / rust".to_owned()),
            status: Some("COMPLETED".to_owned()),
            conclusion: Some("SUCCESS".to_owned()),
            ..overlord_core::github::RollupItem::default()
        }],
        now,
    )
    .expect("its head's checks, read green");
    let attached = format!("{}#{} {}", r.repo, r.pr, r.head);
    event(db, key, ordered.slot_no, now, "attached", &attached).expect("log the attach");
    event(db, key, ordered.slot_no, now, "ready", r.head).expect("log the ready");
    slot_of_no(db, key, ordered.slot_no)
        .expect("read the slot")
        .expect("the slot just written")
}
