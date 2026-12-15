//! Settling a slot from what GitHub says of its pull request.

use super::rows::{Slot, SlotState, event, event_kind};
use crate::sha::short;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;
use std::borrow::Cow;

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

/// How a slot whose pull request merged (`merged`) or closed outside any call settles: its state, its event's kind, and
/// what its task link records.
pub(crate) const fn outside_settlement(
    merged: bool,
) -> (SlotState, &'static str, overlord_core::github::PrState) {
    if merged {
        (
            SlotState::Merged,
            event_kind::MERGED_OUTSIDE,
            overlord_core::github::PrState::Merged,
        )
    } else {
        (
            SlotState::Cancelled,
            event_kind::CLOSED_OUTSIDE,
            overlord_core::github::PrState::Closed,
        )
    }
}

/// What a settlement writes: its event, the `SET` terms of the slot's row update (`?1` is `value`), and what its task
/// link records.
struct Decision<'a> {
    kind: &'static str,
    detail: &'a str,
    set: String,
    value: Option<Cow<'a, str>>,
    link: Option<overlord_core::github::PrState>,
}

impl<'a> Decision<'a> {
    /// A settlement that changes the slot's state: the new state, its `note` (`?1`), its phase starting now.
    fn state(
        state: SlotState,
        kind: &'static str,
        detail: &'a str,
        note: Option<Cow<'a, str>>,
        link: Option<overlord_core::github::PrState>,
    ) -> Self {
        Decision {
            kind,
            detail,
            set: format!("state='{}', note=?1, phase_ts=?2", state.as_str()),
            value: note,
            link,
        }
    }
}

impl Settled {
    /// What settling `slot` this way writes.
    fn decision<'a>(&'a self, slot: &'a Slot) -> Decision<'a> {
        let head = slot.head_sha.as_str();
        match self {
            Settled::Merged { called: true } => Decision::state(
                SlotState::Merged,
                event_kind::MERGED,
                head,
                None,
                Some(overlord_core::github::PrState::Merged),
            ),
            Settled::Merged { called: false } => {
                let (state, kind, link) = outside_settlement(true);
                Decision::state(state, kind, head, None, Some(link))
            }
            Settled::Closed => {
                let (state, kind, link) = outside_settlement(false);
                Decision::state(state, kind, head, None, Some(link))
            }
            Settled::Expired => Decision::state(SlotState::Expired, "expired", head, None, None),
            Settled::CiRed { head: red, checks } => Decision::state(
                SlotState::Preparing,
                "ci-red",
                red,
                Some(Cow::Owned(format!(
                    "CI red on {}: {}",
                    short(red),
                    crate::merge::ci::names(checks)
                ))),
                None,
            ),
            Settled::HeadMoved { to, .. } => Decision {
                kind: event_kind::HEAD_MOVED,
                detail: to,
                set: format!(
                    "head_sha=?1, reviewer=NULL, state='{}'",
                    SlotState::Preparing.as_str()
                ),
                value: Some(Cow::Borrowed(to)),
                link: None,
            },
            Settled::HeadCompleted { to } => Decision {
                kind: event_kind::HEAD_COMPLETED,
                detail: to,
                set: "head_sha=?1".to_owned(),
                value: Some(Cow::Borrowed(to)),
                link: None,
            },
        }
    }
}

/// Record a slot's settlement, its event logged: a head that moved drops the old head's reviewer, a completed one keeps
/// it. Written only while the row is still the one `slot` read (its state and `updated_ts`): false, nothing written, when a
/// call, an extension or a refresh landed since.
pub fn settle(db: &Db, key: &str, slot: &Slot, settled: &Settled, now: f64) -> Result<bool, Error> {
    let d = settled.decision(slot);
    db.tx(|_| {
        let written = db.conn().execute(
            &format!(
                "UPDATE merge_slot SET {}, updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                d.set
            ),
            params![
                d.value,
                now,
                key,
                slot.slot_no,
                slot.state.as_str(),
                slot.updated_ts
            ],
        )?;
        if written == 0 {
            return Ok(false);
        }
        event(db, key, slot.slot_no, now, d.kind, d.detail)?;
        if let Some(link) = d.link {
            crate::store::task_links::settle_slot_link(db, key, slot.slot_no, link, now)?;
        }
        if matches!(settled, Settled::Closed) {
            crate::merge::train::dissolve_in(db, key, slot, "its pull request was closed", now)?;
        }
        Ok(true)
    })
}
