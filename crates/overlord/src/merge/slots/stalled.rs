//! A slot held back by a dependency its session named (`depends`) on a slot that has no pull request yet (`ordered`)
//! must not block in silence. [`no_pr_wait`] is the line the plan shows for such a hold, [`blocked_by_chains`] the
//! chain of slots a ticket's row shows it waits behind, and [`tell_no_pr_blockers`], run by the slots pass every
//! round, tells the blocking slot's session once it has had no pull request for [`OWNER_TOLD_AFTER_SECONDS`] and the
//! main session once for [`MAIN_TOLD_AFTER_SECONDS`]. Each is logged on the blocking slot in `merge_event`
//! ([`OWNER_TOLD`], [`MAIN_TOLD`]), so neither a restart nor the next round repeats it; a notice that failed is sent
//! again next round. A dependency on a slot with a pull request attached is none of this: its session is at work.

use super::calls::train_lands_together;
use super::rows::{Slot, SlotState, event, live_slots};
use super::views::minutes;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell_main};
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// How long a slot depended on may hold no pull request before its session is told it blocks others.
pub const OWNER_TOLD_AFTER_SECONDS: f64 = 3600.0;
/// How long a slot depended on may hold no pull request before the main session is told it blocks others.
pub const MAIN_TOLD_AFTER_SECONDS: f64 = 3.0 * 3600.0;
/// The blocking slot's session was told (or no live session held it) that the slot blocks others with no pull request.
pub const OWNER_TOLD: &str = "no-pr-blocker-owner-told";
/// The main session was told that the slot blocks others with no pull request.
pub const MAIN_TOLD: &str = "no-pr-blocker-main-told";

/// A span of `seconds` as a person reads it: `45m`, `1h 20m`. Negative spans read `0m`.
pub fn age_text(seconds: f64) -> String {
    let m = minutes(seconds).max(0);
    if m < 60 {
        format!("{m}m")
    } else {
        format!("{}h {}m", m / 60, m % 60)
    }
}

/// The plan line of a slot held by a dependency on slot `blocking`, an `ordered` one ordered at `ordered_ts`:
/// `waiting on slot #959: its session has opened no PR for 1h 20m`.
pub fn no_pr_wait(blocking: i64, ordered_ts: f64, now: f64) -> String {
    format!(
        "waiting on slot {}: its session has opened no PR for {}",
        super::rows::slot_label(blocking),
        age_text(now - ordered_ts)
    )
}

/// The live slots `slot` still waits behind among `live` (by number): the dependencies its session named that have not
/// merged and that no merge train lands together with it, in the order it named them.
fn unmet_depends(
    db: &Db,
    key: &str,
    slot: &Slot,
    live: &BTreeMap<i64, &Slot>,
) -> Result<Vec<i64>, Error> {
    let mut unmet = Vec::new();
    for dep in slot.depends.iter().filter(|d| live.contains_key(d)) {
        if *dep != slot.slot_no && !train_lands_together(db, key, slot.slot_no, *dep)? {
            unmet.push(*dep);
        }
    }
    Ok(unmet)
}

/// The first dependency a slot's session named that still holds it back, as a ticket's waiting fact says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependsHold {
    pub slot: i64,
    /// The ticket the slot waited behind is for.
    pub slug: String,
    /// `waiting on slot #959: its session has opened no PR for 1h 20m` for one with no pull request, else `must land
    /// after slot #959 (ready), which has not merged`.
    pub line: String,
}

/// The first of `slot`'s `depends` that is live in `live` (merged and cancelled rows ignored) and lands apart from it,
/// as of `now`; `None` when none holds it back.
pub fn depends_hold(
    db: &Db,
    key: &str,
    slot: &Slot,
    live: &[Slot],
    now: f64,
) -> Result<Option<DependsHold>, Error> {
    let live: BTreeMap<i64, &Slot> = live
        .iter()
        .filter(|s| !matches!(s.state, SlotState::Merged | SlotState::Cancelled))
        .map(|s| (s.slot_no, s))
        .collect();
    let Some(first) = unmet_depends(db, key, slot, &live)?.into_iter().next() else {
        return Ok(None);
    };
    let Some(dep) = live.get(&first) else {
        return Ok(None);
    };
    let said = if dep.state == SlotState::Ordered {
        no_pr_wait(dep.slot_no, dep.ordered_ts, now)
    } else {
        format!(
            "must land after slot {} ({}), which has not merged",
            dep.label(),
            dep.state.as_str()
        )
    };
    Ok(Some(DependsHold {
        slot: dep.slot_no,
        slug: dep.slug.clone(),
        line: said,
    }))
}

/// One slot of a ticket's blocked-by chain: the slot its own slot waits behind, directly or through another, the ticket
/// that slot is for, and why it has not merged (`no PR for 3h 10m`, `ready, not merged yet`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct BlockedBy {
    pub slot: i64,
    pub slug: String,
    pub reason: String,
}

/// Why `slot`, waited behind, has not merged at `now`.
fn blocked_reason(slot: &Slot, now: f64) -> String {
    if slot.state == SlotState::Ordered {
        format!("no PR for {}", age_text(now - slot.ordered_ts))
    } else {
        format!("{}, not merged yet", slot.state.as_str())
    }
}

/// Every ticket's blocked-by chain, by slug: from the ticket's newest live slot, the slots its unmet dependencies name,
/// then theirs, breadth first, each once. A ticket whose slot waits behind no slot has no entry.
pub fn blocked_by_chains(
    db: &Db,
    key: &str,
    now: f64,
) -> Result<HashMap<String, Vec<BlockedBy>>, Error> {
    let slots = live_slots(db, key)?;
    let live: BTreeMap<i64, &Slot> = slots.iter().map(|s| (s.slot_no, s)).collect();
    let mut newest: HashMap<&str, &Slot> = HashMap::new();
    for s in &slots {
        let entry = newest.entry(s.slug.as_str()).or_insert(s);
        if s.ordered_ts > entry.ordered_ts {
            *entry = s;
        }
    }
    let mut chains = HashMap::new();
    for (slug, own) in newest {
        let mut seen = vec![own.slot_no];
        let mut todo = std::collections::VecDeque::from(unmet_depends(db, key, own, &live)?);
        let mut chain = Vec::new();
        while let Some(next) = todo.pop_front() {
            if seen.contains(&next) {
                continue;
            }
            seen.push(next);
            let Some(slot) = live.get(&next) else {
                continue;
            };
            chain.push(BlockedBy {
                slot: slot.slot_no,
                slug: slot.slug.clone(),
                reason: blocked_reason(slot, now),
            });
            todo.extend(unmet_depends(db, key, slot, &live)?);
        }
        if !chain.is_empty() {
            chains.insert(slug.to_owned(), chain);
        }
    }
    Ok(chains)
}

/// An `ordered` slot (no pull request) that live slots wait behind: they named it in their `depends`.
#[derive(Debug, Clone)]
pub struct NoPrBlocker {
    pub slot: Slot,
    /// The live slots that wait behind it, by number.
    pub held: Vec<Slot>,
}

/// Every `ordered` live slot of workspace `key` that at least one other live slot waits behind.
pub fn no_pr_blockers(db: &Db, key: &str) -> Result<Vec<NoPrBlocker>, Error> {
    let slots = live_slots(db, key)?;
    let live: BTreeMap<i64, &Slot> = slots.iter().map(|s| (s.slot_no, s)).collect();
    let mut held_by: BTreeMap<i64, Vec<Slot>> = BTreeMap::new();
    for s in &slots {
        for dep in unmet_depends(db, key, s, &live)? {
            if live
                .get(&dep)
                .is_some_and(|d| d.state == SlotState::Ordered)
            {
                held_by.entry(dep).or_default().push(s.clone());
            }
        }
    }
    Ok(held_by
        .into_iter()
        .filter_map(|(no, mut held)| {
            held.sort_by_key(|h| h.slot_no);
            live.get(&no).map(|slot| NoPrBlocker {
                slot: (*slot).clone(),
                held,
            })
        })
        .collect())
}

/// Whether `kind` was logged on slot `slot_no`, whatever its detail.
fn told(db: &Db, key: &str, slot_no: i64, kind: &str) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3",
            rusqlite::params![key, slot_no, kind],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// `#964, #960`: the held slots' labels.
fn held_labels(held: &[Slot]) -> String {
    held.iter().map(Slot::label).collect::<Vec<_>>().join(", ")
}

/// `#964 (fix-one), #960 (fix-two)`: the held slots with their tickets.
fn held_named(held: &[Slot]) -> String {
    held.iter()
        .map(|h| format!("{} ({})", h.label(), h.slug))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Tell who must act on each `ordered` slot of workspace `key` that other slots wait behind ([`no_pr_blockers`]): its
/// session once it has had no pull request for [`OWNER_TOLD_AFTER_SECONDS`] (`[<slug>] slot #N blocks #a, #b: open its
/// pull request or merge_cancel it`), the main session once for [`MAIN_TOLD_AFTER_SECONDS`]. Each is sent once per
/// blocking slot ([`OWNER_TOLD`], [`MAIN_TOLD`]); a slot no live session holds is logged told, since no session would
/// act on it, and a notice that failed is sent again next round.
pub async fn tell_no_pr_blockers(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    key: &str,
    now: f64,
) -> Result<(), Error> {
    let blockers = no_pr_blockers(&lock(db), key)?;
    for NoPrBlocker { slot, held } in blockers {
        let waited = now - slot.ordered_ts;
        let age = age_text(waited);
        let labels = held_labels(&held);
        let named = held_named(&held);
        if waited >= OWNER_TOLD_AFTER_SECONDS && !told(&lock(db), key, slot.slot_no, OWNER_TOLD)? {
            let subject = format!(
                "slot {} blocks {labels}: open its pull request or merge_cancel it",
                slot.label()
            );
            let body = format!(
                "Slot {} ({}) was ordered {age} ago and still has no pull request attached, and {named} named it in \
                 their depends: none of them can be called until it merges or is cancelled. Open its pull request \
                 and attach it (`merge_attach`), or `merge_cancel` the slot if it will get none.",
                slot.label(),
                slot.repo
            );
            match super::notices::tell_holder(db, notify, &slot, &subject, None, &body).await {
                Ok(_) => event(&lock(db), key, slot.slot_no, now, OWNER_TOLD, &labels)?,
                Err(e) => tracing::warn!(
                    "overlordd: slots {key}: {}: blocks {labels} with no pull request: its session not told, next \
                     round tries again: {}",
                    slot.label(),
                    e.message()
                ),
            }
        }
        if waited >= MAIN_TOLD_AFTER_SECONDS && !told(&lock(db), key, slot.slot_no, MAIN_TOLD)? {
            let session = if slot.session.is_empty() {
                "No session"
            } else {
                slot.session.as_str()
            };
            let subject = format!(
                "slot {} blocks {labels}: no pull request for {age}",
                slot.label()
            );
            let body = format!(
                "Slot {} ({}, ticket {}) was ordered {age} ago and still has no pull request attached, and {named} \
                 named it in their depends: none of them can be called. {session} holds it and was told after {}. \
                 Ask it to open its pull request or `merge_cancel` the slot, or `merge waive` the dependency.",
                slot.label(),
                slot.repo,
                slot.slug,
                age_text(OWNER_TOLD_AFTER_SECONDS)
            );
            let notice = Notice {
                tag: &slot.slug,
                subject: &subject,
                from: OVERLORD,
                body: &body,
            };
            match tell_main(notify, db, key, &notice).await {
                Ok(()) => event(&lock(db), key, slot.slot_no, now, MAIN_TOLD, &labels)?,
                Err(e) => tracing::warn!(
                    "overlordd: slots {key}: {}: blocks {labels} with no pull request: the main session not told, \
                     next round tries again: {}",
                    slot.label(),
                    e.message()
                ),
            }
        }
    }
    Ok(())
}
