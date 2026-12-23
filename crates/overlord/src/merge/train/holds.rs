//! Carriage holds gate the train's exact head without copying a member's hold onto the driver's slot.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{Train, carrying_slot, train_of_id, train_slot};
use crate::merge::slots::{Slot, SlotState, event, event_kind};

const HELD_MEMBER_REMOVED: &str = "held-member-removed";
const HELD_MEMBER_REMOVED_BEFORE_ATTACH: &str = "held-member-removed-before-attach";
const LAND_DISPATCHED: &str = "land-dispatched";
const CLEANUP_REQUIRED: &str = "a held carriage was removed: remove its commits from the train branch, then push and review the new head";

/// Reserve the handoff before submitting a native merge or an Écluse queue label. Record it for every PR: a
/// dispatched slot can acquire carriages later. The ownership check and this event share a write transaction.
pub(crate) fn record_land_dispatch_in(db: &Db, slot: &Slot, now: f64) -> Result<(), Error> {
    let key = slot.workspace.as_str();
    if !crate::merge::slots::event_logged(db, key, slot.slot_no, LAND_DISPATCHED, &slot.head_sha)? {
        event(db, key, slot.slot_no, now, LAND_DISPATCHED, &slot.head_sha)?;
    }
    Ok(())
}

fn land_dispatched(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot s
         JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.repo=lower(?1) AND s.pr=?2 AND e.kind IN (?3,?4))",
        params![
            slot.repo,
            slot.pr,
            LAND_DISPATCHED,
            crate::merge::ecluse::LABELLED
        ],
        |r| r.get(0),
    )?)
}

pub(super) fn member_hold_reason(slot: i64, holder: &str, reason: &str) -> String {
    format!("slot #{slot} is held by {holder}: {reason}")
}

/// The current member hold or a held carriage taken off this exact train head without removing its commits yet.
pub(crate) fn hold_blocker(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    let Some(pr) = slot.pr else { return Ok(None) };
    if let Some(reason) = db
        .conn()
        .query_row(
            "SELECT s.workspace=?1, s.slot_no, s.session, s.hold_reason FROM merge_train t
         JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
         JOIN merge_slot s ON s.workspace=m.workspace AND s.slot_no=m.slot_no
         WHERE t.repo=lower(?2) AND t.train_pr=?3
           AND m.ended_ts IS NULL AND s.hold_reason IS NOT NULL
         ORDER BY (s.workspace=?1) DESC, t.id, m.pos LIMIT 1",
            params![slot.workspace, slot.repo, pr],
            |r| {
                if r.get::<_, bool>(0)? {
                    let holder: String = r.get(2)?;
                    let reason: String = r.get(3)?;
                    Ok(member_hold_reason(r.get(1)?, &holder, &reason))
                } else {
                    Ok("a carriage of this pull request is held in another workspace".to_owned())
                }
            },
        )
        .optional()?
    {
        return Ok(Some(reason));
    }
    let removed = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot s
         JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.repo=lower(?1) AND s.pr=?2 AND e.kind=?3 AND e.detail=?4)",
        params![slot.repo, pr, HELD_MEMBER_REMOVED, slot.head_sha],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(removed.then(|| CLEANUP_REQUIRED.to_owned()))
}

/// In the member's hold transaction, retire the train's readiness and any exact call already made.
pub(crate) fn member_held_in(db: &Db, member: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    let key = &member.workspace;
    if let Some(train) = carrying_slot(db, key, member.slot_no)?
        && let Some(slot) = train_slot(db, key, &train)?
    {
        // The native request cannot be recalled, and the admission label can apply to any revision of the PR.
        // Neither a local head change nor even a confirmed DELETE proves Écluse never picked up the new head.
        if land_dispatched(db, &slot)? {
            return Err(Error::refused(format!(
                "train slot {} already handed this pull request off to GitHub or Écluse; a hold cannot stop a merge \
                 already dispatched. If it has not landed, take the pull request out of the landing lane and rebuild \
                 the train on a new pull request without the held changes",
                slot.label()
            )));
        }
        pause_in(
            db,
            &slot,
            &member_hold_reason(member.slot_no, &member.session, reason),
            now,
        )?;
    }
    Ok(())
}

/// The train's existing PR still has the old head after a held carriage leaves. Do not let a membership-only
/// change reauthorize that head, including if the train's PR is attached to a different slot later.
pub(super) fn member_removed_in(
    db: &Db,
    key: &str,
    train_id: i64,
    member: i64,
    now: f64,
) -> Result<(), Error> {
    let held = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot WHERE workspace=?1 AND slot_no=?2 AND hold_reason IS NOT NULL)",
        params![key, member],
        |r| r.get::<_, bool>(0),
    )?;
    if held && let Some(train) = train_of_id(db, key, train_id)? {
        if let Some(slot) = train_slot(db, key, &train)?.filter(|s| s.pr.is_some()) {
            fence_removed_head_in(db, &slot, &slot.head_sha, now)?;
        } else {
            event(
                db,
                key,
                member,
                now,
                HELD_MEMBER_REMOVED_BEFORE_ATTACH,
                &train_id.to_string(),
            )?;
        }
    }
    Ok(())
}

fn fence_removed_head_in(db: &Db, slot: &Slot, head: &str, now: f64) -> Result<(), Error> {
    event(
        db,
        &slot.workspace,
        slot.slot_no,
        now,
        HELD_MEMBER_REMOVED,
        head,
    )?;
    pause_in(db, slot, CLEANUP_REQUIRED, now)
}

/// The observed GitHub head may be newer than the train slot's cached head. Fence it in the removal transaction.
pub(crate) fn fence_observed_drop_in(
    db: &Db,
    train: &Train,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    if let Some(slot) = train_slot(db, &train.workspace, train)?.filter(|s| s.head_sha != head) {
        fence_removed_head_in(db, &slot, head, now)?;
    }
    Ok(())
}

/// If a carriage was removed before the train had a PR, its first attached head is not evidence of cleanup.
pub(super) fn fence_declared_drop_at_attach_in(
    db: &Db,
    train_id: i64,
    attached: &Slot,
    now: f64,
) -> Result<(), Error> {
    let pending = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train_member m
         JOIN merge_event e ON e.workspace=m.workspace AND e.slot_no=m.slot_no
         WHERE m.workspace=?1 AND m.train_id=?2 AND m.ended_ts IS NOT NULL AND e.kind=?3 AND e.detail=?4)",
        params![attached.workspace, train_id, HELD_MEMBER_REMOVED_BEFORE_ATTACH, train_id.to_string()],
        |r| r.get::<_, bool>(0),
    )?;
    if pending {
        fence_removed_head_in(db, attached, &attached.head_sha, now)?;
    }
    Ok(())
}

/// The caller owns the write transaction and read `slot` in it.
pub(crate) fn pause_in(db: &Db, slot: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    if !matches!(slot.state, SlotState::Ready | SlotState::Called) {
        return Ok(());
    }
    db.conn().execute(
        "UPDATE merge_slot SET state='preparing', called_ts=NULL, expires_ts=NULL, call_ttl_minutes=NULL,
                phase_ts=?1, updated_ts=?1, note=?2 WHERE workspace=?3 AND slot_no=?4",
        params![now, reason, slot.workspace, slot.slot_no],
    )?;
    if slot.state == SlotState::Called {
        event(
            db,
            &slot.workspace,
            slot.slot_no,
            now,
            event_kind::REVOKED,
            reason,
        )?;
    }
    Ok(())
}
