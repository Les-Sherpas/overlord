//! Settling a slot from what GitHub says of its pull request.

use super::rows::{Slot, SlotState, event};
use crate::sha::short;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

/// What GitHub says of a slot's PR now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrNow<'a> {
    pub state: overlord_core::github::PrState,
    pub head: Option<&'a str>,
    /// What the checks on `head` say.
    pub ci: Option<&'a overlord_core::github::Ci>,
}

/// How a live slot settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// Merged: under its call (`called`), or by someone outside one.
    Merged {
        called: bool,
    },
    Closed,
    /// A call past its deadline.
    Expired,
    /// A slot whose PR's head moved (a push, also while it was landing): it now waits on the new head's review.
    HeadMoved {
        from: String,
        to: String,
    },
    /// A ready or landing slot whose head's checks are red: back to `preparing` until its session fixes and marks it
    /// ready again.
    CiRed {
        head: String,
        checks: Vec<overlord_core::github::CiCheck>,
    },
    /// A slot whose stored head named GitHub's head short (`725db9c`) or named no commit (`placeholder`): it now holds
    /// the full sha, its state, reviewer and review untouched, as the commit did not change.
    HeadCompleted {
        to: String,
    },
}

/// Whether a stored head that differs from GitHub's full `head` names it all the same: an abbreviation of it, or a
/// value that is no commit at all (a session once stored `placeholder`). Completing it is no move: the review stands.
pub(super) fn completes_head(stored: &str, head: &str) -> bool {
    stored != head && (crate::sha::same_commit(stored, head) || !crate::sha::is_sha_abbrev(stored))
}

/// How a live slot settles on its PR's state (`None` when GitHub could not be read): merged → `merged`, closed →
/// `cancelled`, a call past `expires_ts` → `expired`, a slot whose head moved → `preparing` on the new head, a stored
/// head that names GitHub's short or not at all → completed to its full sha, a ready or called slot whose head is red
/// → `preparing`. `None` when nothing changes, or when GitHub's head is no full sha. A slot with no pull request never
/// settles. A called slot's head that the land's own branch update made is adopted before this reads it
/// ([`crate::merge::land::adopt_update`]).
pub fn settlement(slot: &Slot, pr: Option<PrNow<'_>>, now: f64) -> Option<Settled> {
    if !slot.state.is_live() || slot.pr.is_none() {
        return None;
    }
    match pr.map(|p| p.state) {
        Some(overlord_core::github::PrState::Merged) => {
            return Some(Settled::Merged {
                called: slot.state == SlotState::Called,
            });
        }
        Some(overlord_core::github::PrState::Closed) => return Some(Settled::Closed),
        Some(overlord_core::github::PrState::Open) | None => {}
    }
    if slot.state == SlotState::Called && slot.expires_ts.is_some_and(|e| now >= e) {
        return Some(Settled::Expired);
    }
    let pr = pr?;
    let head = pr.head.filter(|h| crate::sha::is_sha40(h))?;
    if completes_head(&slot.head_sha, head) {
        return Some(Settled::HeadCompleted {
            to: head.to_owned(),
        });
    }
    if matches!(
        slot.state,
        SlotState::Preparing | SlotState::Ready | SlotState::Called
    ) && head != slot.head_sha
    {
        return Some(Settled::HeadMoved {
            from: slot.head_sha.clone(),
            to: head.to_owned(),
        });
    }
    let ci = pr.ci.filter(|ci| ci.is_red())?;
    matches!(slot.state, SlotState::Ready | SlotState::Called).then(|| Settled::CiRed {
        head: head.to_owned(),
        checks: ci.red.clone(),
    })
}

/// Record a slot's settlement, its event logged: a head that moved drops the old head's reviewer, a completed one keeps
/// it. Written only while the row is still the one `slot` read (its state and `updated_ts`): false, nothing written, when a
/// call, an extension or a refresh landed since.
pub fn settle(db: &Db, key: &str, slot: &Slot, settled: &Settled, now: f64) -> Result<bool, Error> {
    let ci_note = match settled {
        Settled::CiRed { head, checks } => Some(format!(
            "CI red on {}: {}",
            short(head),
            crate::merge::ci::names(checks)
        )),
        _ => None,
    };
    let (state, kind, detail) = match settled {
        Settled::Merged { called: true } => (SlotState::Merged, "merged", slot.head_sha.as_str()),
        Settled::Merged { called: false } => {
            (SlotState::Merged, "merged-outside", slot.head_sha.as_str())
        }
        Settled::Closed => (
            SlotState::Cancelled,
            "closed-outside",
            slot.head_sha.as_str(),
        ),
        Settled::Expired => (SlotState::Expired, "expired", slot.head_sha.as_str()),
        Settled::HeadMoved { to, .. } => (SlotState::Preparing, "head-moved", to.as_str()),
        Settled::CiRed { head, .. } => (SlotState::Preparing, "ci-red", head.as_str()),
        Settled::HeadCompleted { to } => (slot.state, "head-completed", to.as_str()),
    };
    db.tx(|_| {
        let written = match settled {
            Settled::HeadMoved { to, .. } => db.conn().execute(
                "UPDATE merge_slot SET head_sha=?1, reviewer=NULL, state='preparing', updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                params![
                    to,
                    now,
                    key,
                    slot.slot_no,
                    slot.state.as_str(),
                    slot.updated_ts
                ],
            )?,
            Settled::HeadCompleted { to } => db.conn().execute(
                "UPDATE merge_slot SET head_sha=?1, updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                params![
                    to,
                    now,
                    key,
                    slot.slot_no,
                    slot.state.as_str(),
                    slot.updated_ts
                ],
            )?,
            Settled::Merged { .. } | Settled::Closed | Settled::Expired | Settled::CiRed { .. } => {
                db.conn().execute(
                    "UPDATE merge_slot SET state=?1, note=?7, phase_ts=?2, updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                    params![
                        state.as_str(),
                        now,
                        key,
                        slot.slot_no,
                        slot.state.as_str(),
                        slot.updated_ts,
                        ci_note
                    ],
                )?
            }
        };
        if written == 0 {
            return Ok(false);
        }
        event(db, key, slot.slot_no, now, kind, detail)?;
        match settled {
            Settled::Merged { .. } => crate::store::task_links::settle_slot_link(
                db,
                key,
                slot.slot_no,
                overlord_core::github::PrState::Merged,
                now,
            )?,
            Settled::Closed => {
                crate::store::task_links::settle_slot_link(
                    db,
                    key,
                    slot.slot_no,
                    overlord_core::github::PrState::Closed,
                    now,
                )?;
                crate::merge::train::dissolve_in(
                    db,
                    key,
                    slot,
                    "its pull request was closed",
                    now,
                )?;
            }
            _ => {}
        }
        Ok(true)
    })
}
