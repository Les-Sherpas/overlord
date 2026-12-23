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
    /// The land brought the branch up to date: the deadline restarts.
    Updated { expires: f64, note: &'a str },
    /// Back to `preparing`, for its session to fix.
    SendBack { note: &'a str },
    /// Back to `ready`, its call over.
    Blocked { note: &'a str },
}

/// Apply `change` to `slot` while it is still called on `slot.head_sha`; true when the row was written.
pub(crate) fn change_called(
    db: &Db,
    slot: &Slot,
    change: CalledChange<'_>,
    now: f64,
) -> Result<bool, Error> {
    let (ws, no, head) = (&slot.workspace, slot.slot_no, &slot.head_sha);
    let written = match change {
        CalledChange::Note(note) => db.conn().execute(
            "UPDATE merge_slot SET note=?1 WHERE workspace=?2 AND slot_no=?3 AND state='called' AND head_sha=?4",
            params![note, ws, no, head],
        )?,
        CalledChange::Deadline { expires, note } => db.conn().execute(
            "UPDATE merge_slot SET expires_ts=?1, note=?2
              WHERE workspace=?3 AND slot_no=?4 AND state='called' AND head_sha=?5",
            params![expires, note, ws, no, head],
        )?,
        CalledChange::Updated { expires, note } => db.conn().execute(
            "UPDATE merge_slot SET expires_ts=?1, updated_ts=?2, note=?3
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6",
            params![expires, now, note, ws, no, head],
        )?,
        CalledChange::SendBack { note } => db.conn().execute(
            "UPDATE merge_slot SET state=?1, note=?2, phase_ts=?3, updated_ts=?3
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6",
            params![SlotState::Preparing.as_str(), note, now, ws, no, head],
        )?,
        CalledChange::Blocked { note } => db.conn().execute(
            "UPDATE merge_slot SET state=?1, called_ts=NULL, expires_ts=NULL, note=?2, phase_ts=?3, updated_ts=?3
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6",
            params![SlotState::Ready.as_str(), note, now, ws, no, head],
        )?,
    };
    Ok(written > 0)
}

/// Adopt a head attributed to a branch update or renumber. The owner must ready it again; its review and any CI
/// override are still tied to their original commits. The caller owns the transaction and records the attribution.
pub(crate) fn adopt_head(
    db: &Db,
    slot: &Slot,
    head: &str,
    note: &str,
    now: f64,
) -> Result<bool, Error> {
    let written = db.conn().execute(
        "UPDATE merge_slot SET head_sha=?1, state='preparing', called_ts=NULL, expires_ts=NULL,
                call_ttl_minutes=NULL, note=?2, phase_ts=?3, updated_ts=?3
          WHERE workspace=?4 AND slot_no=?5 AND state=?6 AND head_sha=?7 AND updated_ts=?8",
        params![
            head,
            note,
            now,
            slot.workspace,
            slot.slot_no,
            slot.state.as_str(),
            slot.head_sha,
            slot.updated_ts,
        ],
    )?;
    Ok(written > 0)
}
