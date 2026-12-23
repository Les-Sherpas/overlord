//! The writes the land ([`crate::merge::land`]) makes to a slot it holds called: each one a compare-and-set that
//! applies only while the slot is still `called` on the head the land read, so a settle or a push that moved the row
//! since wins. The caller logs the event and owns the transaction.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use super::rows::{Slot, SlotState};

/// What a write to a called slot changes. Every variant sets `note`; the others name what else changes.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CalledChange<'a> {
    /// Only the note: `updated_ts` stays, so a settle that read the row before still applies.
    Note(&'a str),
    /// The call's deadline restarts; `updated_ts` stays.
    Deadline { expires: f64, note: &'a str },
    /// Old-wire comparison: the land brought the branch up to date and restarted the deadline.
    #[cfg(test)]
    Updated { expires: f64, note: &'a str },
    /// The merge commit the land's update made becomes the head; an override of red checks on the old head carries over.
    AdoptUpdate {
        head: &'a str,
        expires: f64,
        note: &'a str,
    },
    /// The orchestrator's renumber fix-up becomes the head: the land merges it once its checks are green.
    AdoptRenumber {
        head: &'a str,
        expires: f64,
        note: &'a str,
    },
    /// Back to `preparing`, for its session to fix.
    SendBack { note: &'a str },
    /// Back to `ready`, its call over.
    Blocked { note: &'a str },
}

/// Apply `change` only to the same call on the same head; true when the row was written.
pub(crate) fn change_called(
    db: &Db,
    slot: &Slot,
    change: CalledChange<'_>,
    now: f64,
) -> Result<bool, Error> {
    let (ws, no, head, call) = (
        &slot.workspace,
        slot.slot_no,
        &slot.head_sha,
        slot.called_ts,
    );
    let written = match change {
        CalledChange::Note(note) => db.conn().execute(
            "UPDATE merge_slot SET note=?1
              WHERE workspace=?2 AND slot_no=?3 AND state='called' AND head_sha=?4 AND called_ts IS ?5",
            params![note, ws, no, head, call],
        )?,
        CalledChange::Deadline { expires, note } => db.conn().execute(
            "UPDATE merge_slot SET expires_ts=?1, note=?2
              WHERE workspace=?3 AND slot_no=?4 AND state='called' AND head_sha=?5 AND called_ts IS ?6",
            params![expires, note, ws, no, head, call],
        )?,
        #[cfg(test)]
        CalledChange::Updated { expires, note } => db.conn().execute(
            "UPDATE merge_slot SET expires_ts=?1, updated_ts=?2, note=?3
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6 AND called_ts IS ?7",
            params![expires, now, note, ws, no, head, call],
        )?,
        CalledChange::AdoptUpdate {
            head: new_head,
            expires,
            note,
        } => db.conn().execute(
            "UPDATE merge_slot SET head_sha=?1, expires_ts=?2, updated_ts=?3,
                    ci_override_head=CASE WHEN ci_override_head=?4 THEN ?1 ELSE ci_override_head END,
                    note=?7
              WHERE workspace=?5 AND slot_no=?6 AND state='called' AND head_sha=?4 AND called_ts IS ?8",
            params![new_head, expires, now, head, ws, no, note, call],
        )?,
        CalledChange::AdoptRenumber {
            head: new_head,
            expires,
            note,
        } => db.conn().execute(
            "UPDATE merge_slot SET head_sha=?1, expires_ts=?2, updated_ts=?3, note=?7
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6 AND called_ts IS ?8",
            params![new_head, expires, now, ws, no, head, note, call],
        )?,
        CalledChange::SendBack { note } => db.conn().execute(
            "UPDATE merge_slot SET state=?1, note=?2, phase_ts=?3, updated_ts=?3
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6 AND called_ts IS ?7",
            params![SlotState::Preparing.as_str(), note, now, ws, no, head, call],
        )?,
        CalledChange::Blocked { note } => db.conn().execute(
            "UPDATE merge_slot SET state=?1, called_ts=NULL, expires_ts=NULL, note=?2, phase_ts=?3, updated_ts=?3
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6 AND called_ts IS ?7",
            params![SlotState::Ready.as_str(), note, now, ws, no, head, call],
        )?,
    };
    Ok(written > 0)
}
