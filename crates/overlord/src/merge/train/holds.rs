//! Carriage holds gate the train's exact head without copying a member's hold onto the driver's slot.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{carrying_slot, train_of_id, train_of_pr, train_slot};
use crate::merge::slots::{Slot, SlotState, event, event_kind};

const HELD_MEMBER_REMOVED: &str = "held-member-removed";
const LAND_DISPATCHED: &str = "train-land-dispatched";

/// Record the handoff of this exact train head before submitting a native merge or an Écluse queue label.
/// Must share the transaction that checks the call/readiness and member holds.
pub(crate) fn record_land_dispatch_in(db: &Db, slot: &Slot, now: f64) -> Result<(), Error> {
    let Some(pr) = slot.pr else { return Ok(()) };
    let key = slot.workspace.as_str();
    if train_of_pr(db, key, &slot.repo, pr)?.is_some()
        && !crate::merge::slots::event_logged(
            db,
            key,
            slot.slot_no,
            LAND_DISPATCHED,
            &slot.head_sha,
        )?
    {
        event(db, key, slot.slot_no, now, LAND_DISPATCHED, &slot.head_sha)?;
    }
    Ok(())
}

fn land_dispatched(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot s
         JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.workspace=?1 AND s.repo=lower(?2) AND s.pr=?3
           AND ((e.kind=?4 AND e.detail=?5)
             OR (e.kind=?6 AND instr(e.detail, ?5 || ' ')=1)))",
        params![
            slot.workspace,
            slot.repo,
            slot.pr,
            LAND_DISPATCHED,
            slot.head_sha,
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
            "SELECT s.slot_no, s.session, s.hold_reason FROM merge_train t
         JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
         JOIN merge_slot s ON s.workspace=m.workspace AND s.slot_no=m.slot_no
         WHERE t.workspace=?1 AND t.repo=lower(?2) AND t.train_pr=?3
           AND m.ended_ts IS NULL AND s.hold_reason IS NOT NULL
         ORDER BY m.pos LIMIT 1",
            params![slot.workspace, slot.repo, pr],
            |r| {
                let holder: String = r.get(1)?;
                let reason: String = r.get(2)?;
                Ok(member_hold_reason(r.get(0)?, &holder, &reason))
            },
        )
        .optional()?
    {
        return Ok(Some(reason));
    }
    let removed = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot s
         JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.workspace=?1 AND s.repo=lower(?2) AND s.pr=?3 AND e.kind=?4 AND e.detail=?5)",
        params![
            slot.workspace,
            slot.repo,
            pr,
            HELD_MEMBER_REMOVED,
            slot.head_sha
        ],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(removed.then(|| "a held carriage was removed: remove its commits from the train branch, then push and review the new head".to_owned()))
}

/// In the member's hold transaction, retire the train's readiness and any exact call already made.
pub(crate) fn member_held_in(db: &Db, member: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    let key = &member.workspace;
    if let Some(train) = carrying_slot(db, key, member.slot_no)?
        && let Some(slot) = train_slot(db, key, &train)?
    {
        // Neither the native GitHub request nor Écluse's admitted merge can be recalled at this boundary. A
        // new remote head fences off the old handoff (both lanes land an exact SHA); unlabelling alone doesn't.
        if land_dispatched(db, &slot)? || crate::merge::ecluse::label_on_pr(db, &slot)? {
            return Err(Error::refused(format!(
                "train slot {} already handed this head off to GitHub or Écluse; a hold cannot stop a merge \
                 already dispatched. Have the driver push a new train head if the PR is still open, and wait \
                 for any Écluse label to come off before setting the hold",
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
    if held
        && let Some(train) = train_of_id(db, key, train_id)?
        && let Some(slot) = train_slot(db, key, &train)?
        && slot.pr.is_some()
    {
        event(
            db,
            key,
            slot.slot_no,
            now,
            HELD_MEMBER_REMOVED,
            &slot.head_sha,
        )?;
        if let Some(reason) = hold_blocker(db, &slot)? {
            pause_in(db, &slot, &reason, now)?;
        }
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
