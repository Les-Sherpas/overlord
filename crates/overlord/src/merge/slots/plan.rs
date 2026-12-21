//! The plan: the order the orchestrator calls slots in, and why a slot waits.

use super::calls::{
    SharedChange, approved, areas_meet, deploy_effect, shared_area, shared_change, slot_head_facts,
    train_lands_together,
};
use super::rows::{Slot, SlotState, live_slots};
use super::self_review::self_review_label;
use crate::merge::facts::HeadFacts;
use crate::merge::policy::{AutoMerge, auto_merge};
use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;
use std::collections::BTreeMap;

/// Why a live slot is not in the plan, or is waiting for its turn: what the orchestrator and the board read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub slot_no: i64,
    pub label: String,
    pub repo: String,
    pub base: String,
    pub slug: String,
    pub session: String,
    pub state: String,
    pub pr: Option<i64>,
    pub areas: Vec<String>,
    pub size: String,
    pub eta_minutes: Option<i64>,
    pub depends: Vec<i64>,
    /// Its turn in the order of its repository and base; `None` when it is not in the order at all.
    pub position: Option<usize>,
    /// One line on what it waits for, or why it is not callable.
    pub waiting: String,
    /// The slot it waits behind, structured: a ready or called one ahead it shares a change with, or a dependency its
    /// session named that has not merged; `None` when it waits behind no slot.
    pub after: Option<SlotAfter>,
}

/// The slot a slot waits behind, and the change they share: a file both heads change, or an area both declared (neither
/// for a dependency its session named).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct SlotAfter {
    pub slot: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub area: Option<String>,
}

/// Everything a plan read needs, once: the live slots with their drives, `merge.auto-merge` and the calls in flight.
#[derive(Debug)]
pub struct Plan {
    pub places: Vec<Place>,
    /// The slots that can be called now, in the order to call them.
    pub callable: Vec<i64>,
}

/// The workspace's plan: every live slot (`ordered` … `expired`), per repository and base, in the order the orchestrator should call
/// them. Called slots come first by call time; then ready, small before large, then oldest; a ready slot that shares a
/// change ([`shared_change`]: a file both heads change once both were read, else a declared area) with an already placed
/// ready or called slot of its base is deferred behind it (and noted as such); preparing and ordered slots follow, so
/// the board shows where work in flight will land. Overlap only orders slots that hold a pull request: a
/// slot with none (`ordered`) never holds a ready one back, whatever areas it declared. Out of the order, each with its
/// reason: `merge.auto-merge` being `no`, a dependency its session named that is not merged or cancelled (a cycle is said so, and
/// `merge waive` is the way out; one on a slot with no pull request yet says for how long, as of `now`), and a slot
/// riding a merge train.
pub fn plan(db: &Db, key: &str, now: f64) -> Result<Plan, Error> {
    let slots = live_slots(db, key)?;
    let states: BTreeMap<i64, SlotState> = slots.iter().map(|s| (s.slot_no, s.state)).collect();
    let ordered_of: BTreeMap<i64, f64> = slots
        .iter()
        .filter(|s| s.state == SlotState::Ordered)
        .map(|s| (s.slot_no, s.ordered_ts))
        .collect();
    let depends_of: BTreeMap<i64, Vec<i64>> = slots
        .iter()
        .map(|s| (s.slot_no, s.depends.clone()))
        .collect();
    let mode = auto_merge(db, key)?;
    let mut queues: BTreeMap<(String, String), Vec<Slot>> = BTreeMap::new();
    let mut out_of_order: Vec<Place> = Vec::new();
    let read = DependsRead {
        states: &states,
        depends_of: &depends_of,
        ordered_of: &ordered_of,
        now,
    };
    for slot in slots {
        if let Some((waiting, after)) = out_of_order_reason(db, key, &slot, mode, &read)? {
            out_of_order.push(Place {
                waiting,
                after,
                ..base_place(&slot)
            });
            continue;
        }
        queues
            .entry((slot.repo.clone(), slot.base.clone()))
            .or_default()
            .push(slot);
    }
    let mut places = Vec::new();
    let mut callable = Vec::new();
    for (_, mut queue) in queues {
        queue.sort_by(queue_order);
        place_queue(db, key, queue, mode, now, &mut places, &mut callable)?;
    }
    places.extend(out_of_order);
    // One queue across repositories and bases, by turn; the slots out of the order last, by number.
    places.sort_by(|a, b| {
        a.position
            .is_none()
            .cmp(&b.position.is_none())
            .then_with(|| a.position.cmp(&b.position))
            .then_with(|| a.repo.cmp(&b.repo))
            .then_with(|| a.slot_no.cmp(&b.slot_no))
    });
    Ok(Plan { places, callable })
}

/// What the plan reads of the live slots to say why a dependency holds one back.
struct DependsRead<'a> {
    /// Every live slot's state, by number.
    states: &'a BTreeMap<i64, SlotState>,
    /// Every live slot's `depends`, by number.
    depends_of: &'a BTreeMap<i64, Vec<i64>>,
    /// When each live slot with no pull request yet (`ordered`) was ordered, by number.
    ordered_of: &'a BTreeMap<i64, f64>,
    now: f64,
}

/// Why a live slot stays out of the order, as its plan line says it, with the unmerged dependency it waits behind; None
/// when it joins its queue.
fn out_of_order_reason(
    db: &Db,
    key: &str,
    slot: &Slot,
    mode: AutoMerge,
    read: &DependsRead<'_>,
) -> Result<Option<(String, Option<SlotAfter>)>, Error> {
    let DependsRead {
        states,
        depends_of,
        ordered_of,
        now,
    } = *read;
    if mode == AutoMerge::No {
        return Ok(Some((
            format!(
                "merge.auto-merge is no: the user sets it to yes or ask ({}); tell the main session once, naming the \
                 slots that wait",
                deploy_effect(db, key, slot)?
            ),
            None,
        )));
    }
    if crate::merge::train::carrying_slot(db, key, slot.slot_no)?.is_some() {
        return Ok(Some((
            String::from("rides a merge train: the train's own slot is called"),
            None,
        )));
    }
    // The plan reads live slots only: a dependency among them has not merged, one absent merged or was cancelled.
    let mut unmet = None;
    for dep in slot.depends.iter().filter(|d| states.contains_key(d)) {
        if !train_lands_together(db, key, slot.slot_no, *dep)? {
            unmet = Some(*dep);
            break;
        }
    }
    let Some(unmet) = unmet else {
        return Ok(None);
    };
    let held = states.get(&unmet).map_or("live", |st| st.as_str());
    let after = SlotAfter {
        slot: unmet,
        file: None,
        area: None,
    };
    let line = if depends_loop(depends_of, slot.slot_no) {
        format!(
            "must land after slot #{unmet} ({held}), which has not merged: its dependencies loop back to this \
             slot, so none can move until the orchestrator drops one (`merge waive`)"
        )
    } else if let Some(ordered_ts) = ordered_of.get(&unmet) {
        // A dependency with no pull request waits on its session's work, not on the merge: say whose and for how long.
        super::stalled::no_pr_wait(unmet, *ordered_ts, now)
    } else {
        format!(
            "must land after slot #{unmet} ({held}), which has not merged: its session named it in depends"
        )
    };
    Ok(Some((line, Some(after))))
}

/// The order of one queue: by [`order_rank`], called slots in the order they were called, then small before large,
/// then oldest, then by number.
fn queue_order(left: &Slot, right: &Slot) -> std::cmp::Ordering {
    order_rank(left)
        .cmp(&order_rank(right))
        .then_with(|| {
            // A call in flight is not reordered: called slots keep the order they were called in.
            if left.state == SlotState::Called && right.state == SlotState::Called {
                left.called_ts
                    .unwrap_or(0.0)
                    .total_cmp(&right.called_ts.unwrap_or(0.0))
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .then_with(|| left.size.rank().cmp(&right.size.rank()))
        .then_with(|| left.ordered_ts.total_cmp(&right.ordered_ts))
        .then_with(|| left.slot_no.cmp(&right.slot_no))
}

/// Place one sorted queue of a repository and base: each slot gets its turn and its waiting line, and the ready slots
/// nothing ahead holds back join `callable`. `now` dates overlord's review of a preparing slot's head.
fn place_queue(
    db: &Db,
    key: &str,
    queue: Vec<Slot>,
    mode: AutoMerge,
    now: f64,
    places: &mut Vec<Place>,
    callable: &mut Vec<i64>,
) -> Result<(), Error> {
    // The slots that can never hold one back: no pull request, whatever they say they touch.
    let unattached: Vec<(String, Vec<String>)> = queue
        .iter()
        .filter(|o| o.pr.is_none())
        .map(|o| (o.label(), o.areas.clone()))
        .collect();
    let mut ahead: Vec<(Slot, Option<HeadFacts>)> = Vec::new();
    for slot in queue {
        let facts = slot_head_facts(db, key, &slot)?;
        // A ready slot waits behind the first ready or called slot ahead of it it shares a change with; sharing
        // none, it is callable beside a call in flight, as `call` checks the same.
        let blocker = ahead
            .iter()
            .filter(|(p, _)| matches!(p.state, SlotState::Ready | SlotState::Called))
            .find_map(|(p, p_facts)| {
                shared_change(p, p_facts.as_ref(), &slot, facts.as_ref()).map(|shared| (p, shared))
            });
        let after = blocker
            .as_ref()
            .filter(|_| slot.state == SlotState::Ready)
            .map(|(earlier, shared)| {
                let (file, area) = match shared {
                    SharedChange::File(file) => (Some(file.clone()), None),
                    SharedChange::Area(area) => (None, Some(area.clone())),
                };
                SlotAfter {
                    slot: earlier.slot_no,
                    file,
                    area,
                }
            });
        let waiting = match (slot.state, blocker) {
            (SlotState::Ordered, _) => String::from("no pull request attached yet"),
            (SlotState::Preparing, _) => match slot.hold.as_deref() {
                Some(reason) => format!("held by its session: {reason}"),
                None => preparing_waiting(db, key, &slot, now)?,
            },
            (SlotState::Expired, _) => {
                String::from("its call ran out: its session marks it ready again to requeue it")
            }
            (SlotState::Called, _) => String::from("called"),
            (SlotState::Ready, Some((earlier, shared))) => {
                format!("after slot {}: {}", earlier.label(), shared.reason())
            }
            (SlotState::Ready, None) => {
                callable.push(slot.slot_no);
                ready_waiting(db, key, &slot, mode, &unattached)?
            }
            (SlotState::Merged | SlotState::Cancelled, _) => String::new(),
        };
        let place = Place {
            position: Some(ahead.len() + 1),
            waiting,
            after,
            ..base_place(&slot)
        };
        ahead.push((slot, facts));
        places.push(place);
    }
    Ok(())
}

/// The plan line of an unheld `preparing` slot: the review its holder owes when it is green with none clean on its head
/// and none of overlord's in flight (`review missing: …`), otherwise what runs on its head, its self-review and
/// overlord's review as the board says them.
fn preparing_waiting(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<String, Error> {
    if let Some(reason) = crate::merge::head_review::review_missing(db, key, slot)? {
        return Ok(format!("review missing: {reason}"));
    }
    let overlords = crate::merge::head_review::review_label(db, key, slot, now)?
        .map_or_else(String::new, |label| format!("; {label}"));
    Ok(format!(
        "attached: CI and overlord's review run (self-review: {}{overlords})",
        self_review_label(db, key, slot)?
    ))
}

/// The plan line of a callable `ready` slot: whether `merge.auto-merge` makes the orchestrator ask first (`ask`, or
/// `deploys-ask` on a repository `merge.deploys` lists), and any
/// `unattached` slot of its queue (label, areas) that declares an area it touches.
fn ready_waiting(
    db: &Db,
    key: &str,
    slot: &Slot,
    mode: AutoMerge,
    unattached: &[(String, Vec<String>)],
) -> Result<String, Error> {
    let line = match unattached
        .iter()
        .find(|(_, areas)| areas_meet(areas, &slot.areas))
    {
        Some((label, areas)) => format!(
            "ready to call: slot {label} says it touches {} too but holds no pull request yet, so \
             it never holds this one back",
            shared_area(areas, &slot.areas)
        ),
        None => String::from("ready to call"),
    };
    if mode.for_repo(db, key, &slot.repo)? == AutoMerge::Ask && !approved(db, key, slot)? {
        return Ok(format!(
            "ready; {}: the orchestrator asks the user first ({})",
            mode.asks_because(),
            deploy_effect(db, key, slot)?
        ));
    }
    Ok(line)
}

/// Whether the live slots' `depends` lead from `start` back to `start`.
fn depends_loop(depends: &BTreeMap<i64, Vec<i64>>, start: i64) -> bool {
    let mut seen = vec![start];
    let mut todo = depends.get(&start).cloned().unwrap_or_default();
    while let Some(next) = todo.pop() {
        if next == start {
            return true;
        }
        if seen.contains(&next) {
            continue;
        }
        seen.push(next);
        todo.extend(depends.get(&next).into_iter().flatten().copied());
    }
    false
}

/// Where a slot reads in its queue's order: called first, then ready, preparing, ordered, and an expired call last.
const fn order_rank(slot: &Slot) -> i64 {
    match slot.state {
        SlotState::Called => 0,
        SlotState::Ready => 1,
        SlotState::Preparing => 2,
        SlotState::Ordered => 3,
        _ => 4,
    }
}

fn base_place(slot: &Slot) -> Place {
    Place {
        slot_no: slot.slot_no,
        label: slot.label(),
        repo: slot.repo.clone(),
        base: slot.base.clone(),
        slug: slot.slug.clone(),
        session: slot.session.clone(),
        state: slot.state.as_str().to_owned(),
        pr: slot.pr,
        areas: slot.areas.clone(),
        size: slot.size.as_str().to_owned(),
        eta_minutes: slot.eta_minutes,
        depends: slot.depends.clone(),
        position: None,
        waiting: String::new(),
        after: None,
    }
}
