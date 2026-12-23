//! Carriage holds gate the train's exact head without copying a member's hold onto the driver's slot.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{carrying_slot, train_of_id, train_slot};
use crate::merge::slots::{Slot, SlotState, event, event_kind};

const HELD_MEMBER_REMOVED: &str = "held-member-removed";
const HELD_MEMBER_REMOVED_BEFORE_ATTACH: &str = "held-member-removed-before-attach";
const HELD_REMOVAL_UNOBSERVED: &str = "held-removal-unobserved";
const HELD_REMOVAL_OBSERVED: &str = "held-removal-observed";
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

pub(super) fn land_dispatched(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot s
         JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.repo=lower(?1) AND s.pr=?2 AND e.kind IN (?3,?4,?5))",
        params![
            slot.repo,
            slot.pr,
            LAND_DISPATCHED,
            crate::merge::ecluse::LABELLED,
            crate::merge::land::MERGED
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
         WHERE m.ended_ts IS NULL AND s.hold_reason IS NOT NULL
           AND ((t.repo=lower(?2) AND t.train_pr=?3) OR (s.repo=lower(?2) AND s.pr=?3))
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
    let nested: bool = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train t
         JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
         JOIN merge_train child ON child.workspace=m.workspace AND child.slot_no=m.slot_no
         JOIN merge_train_member c ON c.workspace=child.workspace AND c.train_id=child.id
         WHERE t.repo=lower(?1) AND t.train_pr=?2 AND m.ended_ts IS NULL AND c.ended_ts IS NULL)",
        params![slot.repo, pr],
        |r| r.get(0),
    )?;
    if nested {
        return Ok(Some(
            "this train carries another train; drop the nested train and remove its commits"
                .to_owned(),
        ));
    }
    if pending_removal(db, slot)?.is_some() {
        return Ok(Some(
            "a held carriage was removed; waiting to reconcile the train head on GitHub".to_owned(),
        ));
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
    if let Some(train) = carrying_slot(db, key, member.slot_no)? {
        refuse_dispatched_hold(db, member)?;
        let reason = member_hold_reason(member.slot_no, &member.session, reason);
        pause_pr_in(db, member, &reason, now)?;
        let Some(slot) = train_slot(db, key, &train)? else {
            return Ok(());
        };
        super::carried::refuse_carried_train(db, key, slot.slot_no)?;
        // The native request cannot be recalled, and the admission label can apply to any revision of the PR.
        // Neither a local head change nor even a confirmed DELETE proves Écluse never picked up the new head.
        refuse_dispatched_hold(db, &slot)?;
        pause_pr_in(db, &slot, &reason, now)?;
    }
    Ok(())
}

fn refuse_dispatched_hold(db: &Db, slot: &Slot) -> Result<(), Error> {
    if land_dispatched(db, slot)? {
        return Err(Error::refused(format!(
            "slot {} already handed this pull request off to GitHub or Écluse; a hold cannot stop a merge \
             already dispatched. If it has not landed, take the pull request out of the landing lane and rebuild \
             the train on a new pull request without the held changes",
            slot.label()
        )));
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
    observed_head: Option<&str>,
    now: f64,
) -> Result<(), Error> {
    let member_is_held = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_slot WHERE workspace=?1 AND slot_no=?2 AND hold_reason IS NOT NULL)",
        params![key, member],
        |r| r.get::<_, bool>(0),
    )?;
    if (member_is_held || super::rows::carries_any(db, key, member)?)
        && let Some(train) = train_of_id(db, key, train_id)?
    {
        if let Some(slot) = train_slot(db, key, &train)?.filter(|s| s.pr.is_some()) {
            fence_removed_head_in(db, &slot, &slot.head_sha, now)?;
            match observed_head {
                Some(head) if head != slot.head_sha => fence_removed_head_in(db, &slot, head, now)?,
                Some(_) => {}
                None => event(db, key, slot.slot_no, now, HELD_REMOVAL_UNOBSERVED, "")?,
            }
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
    pause_pr_in(db, slot, CLEANUP_REQUIRED, now)
}

/// The newest unresolved removal of a held member. The daemon captures its id *before* reading GitHub.
pub(crate) fn pending_removal(db: &Db, slot: &Slot) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(CASE WHEN e.kind=?3 THEN e.id END) FROM merge_slot s
         JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.repo=lower(?1) AND s.pr=?2 AND e.kind IN (?3,?4)
         HAVING MAX(CASE WHEN e.kind=?3 THEN e.id END) >
           COALESCE(MAX(CASE WHEN e.kind=?4 THEN CAST(e.detail AS INTEGER) END),0)",
            params![
                slot.repo,
                slot.pr,
                HELD_REMOVAL_UNOBSERVED,
                HELD_REMOVAL_OBSERVED
            ],
            |r| r.get(0),
        )
        .optional()?)
}

/// Finish only removals known before the remote read; a later removal still blocks dispatch.
pub(crate) fn reconcile_removal_in(
    db: &Db,
    slot: &Slot,
    head: &str,
    through: i64,
    now: f64,
) -> Result<(), Error> {
    fence_removed_head_in(db, slot, head, now)?;
    event(
        db,
        &slot.workspace,
        slot.slot_no,
        now,
        HELD_REMOVAL_OBSERVED,
        &through.to_string(),
    )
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

fn pause_pr_in(db: &Db, slot: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    let Some(pr) = slot.pr else {
        return pause_in(db, slot, reason, now);
    };
    let mut stmt = db.conn().prepare(
        "SELECT workspace, slot_no FROM merge_slot WHERE repo=lower(?1) AND pr=?2
           AND state IN ('ready','called')",
    )?;
    let slots = stmt
        .query_map(params![slot.repo, pr], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (workspace, no) in slots {
        if let Some(current) = crate::merge::slots::slot_of_no(db, &workspace, no)? {
            let reason = if workspace == slot.workspace {
                reason
            } else {
                "a carriage of this pull request is held or was removed in another workspace"
            };
            pause_in(db, &current, reason, now)?;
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
