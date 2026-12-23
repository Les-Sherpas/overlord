//! The call: who may make it, what holds it (dependencies, `merge.auto-merge`, the base's other calls, shared changes)
//! and how it is recorded. A slot is `ready` only when the newest review on its head left no finding open
//! (`slots::refresh`), so a call checks no review itself.

use super::rows::{Slot, SlotState, event, event_kind, json_list, slot_of_no, slots_where};
use super::transitions::{live_or_refused, minutes_to_seconds};
use crate::merge::facts::{HeadFacts, head_facts};
use crate::merge::policy::{AutoMerge, auto_merge, deploys};
use crate::sha::short;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

/// Refused unless `session` is the workspace's orchestrator: `does` names what only it does.
pub fn require_orchestrator(db: &Db, key: &str, session: &str, does: &str) -> Result<(), Error> {
    if crate::store::sessions::profile_name(db, key, session)?
        .as_deref()
        .is_some_and(crate::store::sessions::is_orchestrator)
    {
        return Ok(());
    }
    Err(Error::refused(format!(
        "only the orchestrator {does} (you are {session}): order a slot with `merge order`, open your pull \
         request, review its exact head and record the verdict with `merge_review`. Overlord marks it ready when \
         the owner review is clean and its ready gate passes, and lands it once called"
    )))
}

/// What a call checks the slot against: who calls, the PR's head as GitHub reads it now, and for how long.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub slot_no: i64,
    /// The orchestrator's session: a call to its own slot is refused.
    pub caller: &'a str,
    /// The attached PR's current head, as GitHub reads it now.
    pub current_head: &'a str,
    /// The PR's body names a pull request it depends on: it is never called beside another slot of its base.
    pub depends: bool,
    pub ttl_minutes: i64,
}

/// Call a `ready` slot: overlord lands it ([`crate::merge::land`]) until `expires_ts`. Refused for a slot that is not ready, `merge.auto-merge`
/// being `no` (or `ask`, or `deploys-ask` on a repository `merge.deploys` lists, while the user has not approved the
/// slot), a head that is no longer the PR's, a dependency that has not merged, a slot of the same base already called
/// whose files this one's share, a slot riding a merge train, and a slot the calling session holds itself.
pub fn call(db: &Db, key: &str, c: &Call<'_>, now: f64) -> Result<Slot, Error> {
    db.tx(|_| call_in(db, key, c, now))
}

fn call_in(db: &Db, key: &str, c: &Call<'_>, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, c.slot_no)?;
    callable(db, key, &s, c.caller)?;
    auto_merge_allows(db, key, &s)?;
    if s.head_sha != c.current_head {
        return Err(Error::refused(format!(
            "slot {} was marked ready on {} but its head is now {}: its session refreshes it on the new head",
            s.label(),
            short(&s.head_sha),
            short(c.current_head)
        )));
    }
    base_disjoint(db, key, &s, c.depends)?;
    dependencies_merged(db, key, &s)?;
    record_call(db, key, s, c.ttl_minutes, now)
}

/// The slot called at `now` for `ttl_minutes`, with its `called` event.
fn record_call(db: &Db, key: &str, s: Slot, ttl_minutes: i64, now: f64) -> Result<Slot, Error> {
    let expires = now + minutes_to_seconds(ttl_minutes)?;
    db.conn().execute(
        "UPDATE merge_slot SET state=?5, called_ts=?1, expires_ts=?2, note=NULL, phase_ts=?1, updated_ts=?1,
                call_ttl_minutes=?6
         WHERE workspace=?3 AND slot_no=?4",
        params![
            now,
            expires,
            key,
            s.slot_no,
            SlotState::Called.as_str(),
            ttl_minutes
        ],
    )?;
    event(db, key, s.slot_no, now, event_kind::CALLED, &s.head_sha)?;
    Ok(Slot {
        state: SlotState::Called,
        called_ts: Some(now),
        expires_ts: Some(expires),
        call_ttl_minutes: Some(ttl_minutes),
        note: None,
        updated_ts: now,
        ..s
    })
}

/// A slot a call may go to: `ready`, not carried by a train, and held by a session other than the calling one.
fn callable(db: &Db, key: &str, slot: &Slot, caller: &str) -> Result<(), Error> {
    if slot.pr.is_none() {
        return Err(Error::refused(format!(
            "slot {} holds no pull request yet: a slot is called once its pull request is attached and ready",
            slot.label()
        )));
    }
    if crate::merge::train::carrying_slot(db, key, slot.slot_no)?.is_some() {
        return Err(Error::refused(format!(
            "slot {} rides a merge train: the train's own slot is the one called",
            slot.label()
        )));
    }
    if let Some(reason) = crate::merge::train::hold_blocker(db, slot)? {
        return Err(Error::refused(format!(
            "train slot {} cannot be called: {reason}",
            slot.label()
        )));
    }
    match slot.state {
        SlotState::Ready => {}
        SlotState::Called => {
            return Err(Error::refused(format!(
                "slot {} is already called: extend it, or revoke the call first",
                slot.label()
            )));
        }
        other => {
            return Err(Error::refused(format!(
                "slot {} is {}: only a ready slot is called",
                slot.label(),
                other.as_str()
            )));
        }
    }
    if slot.session == caller {
        return Err(Error::refused(format!(
            "slot {} is the orchestrator's own: it never calls itself a merge",
            slot.label()
        )));
    }
    Ok(())
}

/// Drop `carried` from the `depends` of `train_slot`, the slot of the train that carries them: one call merges them
/// all, so waiting for them would never end. Logged `dependency-waived` on the train's slot when any was there. Runs
/// inside the caller's transaction.
pub fn drop_carried_depends(
    db: &Db,
    key: &str,
    train_slot: i64,
    carried: &[i64],
    now: f64,
) -> Result<(), Error> {
    let Some(s) = slot_of_no(db, key, train_slot)? else {
        return Ok(());
    };
    let (dropped, kept): (Vec<i64>, Vec<i64>) = s.depends.iter().partition(|d| carried.contains(d));
    if dropped.is_empty() {
        return Ok(());
    }
    db.conn().execute(
        "UPDATE merge_slot SET depends=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
        params![json_list(&kept), now, key, train_slot],
    )?;
    let list = dropped
        .iter()
        .map(|d| format!("#{d}"))
        .collect::<Vec<_>>()
        .join(", ");
    event(
        db,
        key,
        train_slot,
        now,
        "dependency-waived",
        &format!("{list}: its own train carries them"),
    )
}

/// Whether one merge train lands both slots: it carries one of them and has the other as its own slot, or carries both.
/// Waiting for each other would never end, so a dependency between them is no wait at all.
pub fn train_lands_together(db: &Db, key: &str, a: i64, b: i64) -> Result<bool, Error> {
    TrainDependencies::new(db, key).lands_together(a, b)
}

#[derive(Clone, Copy)]
struct TrainSlot {
    id: i64,
    own_slot: Option<i64>,
}

impl From<crate::merge::train::Train> for TrainSlot {
    fn from(train: crate::merge::train::Train) -> Self {
        Self {
            id: train.id,
            own_slot: train.slot_no,
        }
    }
}

/// One operation's train lookups, including absent memberships. Repeated graph traversals
/// reuse both the slots' train identities and each train's active members.
pub(super) struct TrainDependencies<'a> {
    db: &'a Db,
    key: &'a str,
    carried: BTreeMap<i64, Option<TrainSlot>>,
    owned: BTreeMap<i64, Option<TrainSlot>>,
    members: BTreeMap<i64, BTreeSet<i64>>,
}

impl<'a> TrainDependencies<'a> {
    pub(super) fn new(db: &'a Db, key: &'a str) -> Self {
        Self {
            db,
            key,
            carried: BTreeMap::new(),
            owned: BTreeMap::new(),
            members: BTreeMap::new(),
        }
    }

    fn carrying(&mut self, slot: i64) -> Result<Option<TrainSlot>, Error> {
        Ok(*match self.carried.entry(slot) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(
                crate::merge::train::carrying_slot(self.db, self.key, slot)?.map(TrainSlot::from),
            ),
        })
    }

    pub(super) fn is_carried(&mut self, slot: i64) -> Result<bool, Error> {
        Ok(self.carrying(slot)?.is_some())
    }

    fn lands(&mut self, train: TrainSlot, slot: i64) -> Result<bool, Error> {
        if train.own_slot == Some(slot) {
            return Ok(true);
        }
        let members = match self.members.entry(train.id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(
                crate::merge::train::members_of_train(self.db, self.key, train.id)?
                    .into_iter()
                    .map(|member| member.slot_no)
                    .collect(),
            ),
        };
        Ok(members.contains(&slot))
    }

    pub(super) fn lands_together(&mut self, a: i64, b: i64) -> Result<bool, Error> {
        if let Some(train) = self.carrying(a)?
            && self.lands(train, b)?
        {
            return Ok(true);
        }
        let own = *match self.owned.entry(a) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(
                crate::merge::train::train_of_slot_no(self.db, self.key, a)?.map(TrainSlot::from),
            ),
        };
        match own {
            Some(train) => self.lands(train, b),
            None => Ok(false),
        }
    }
}

/// The slot's dependencies all merged (or were cancelled): nothing is called before what it must land after. A slot
/// its own train lands with it is no dependency: the same call merges both.
fn dependencies_merged(db: &Db, key: &str, slot: &Slot) -> Result<(), Error> {
    let mut trains = TrainDependencies::new(db, key);
    for dep in &slot.depends {
        if trains.lands_together(slot.slot_no, *dep)? {
            continue;
        }
        let Some(d) = slot_of_no(db, key, *dep)? else {
            return Err(Error::refused(format!(
                "slot {} depends on slot #{dep}, which this workspace no longer has",
                slot.label()
            )));
        };
        if !matches!(d.state, SlotState::Merged | SlotState::Cancelled) {
            return Err(Error::refused(format!(
                "slot {} must land after slot {} ({}): call it once that one merged, or `merge waive` the dependency",
                slot.label(),
                d.label(),
                d.state.as_str()
            )));
        }
    }
    Ok(())
}

/// Whether the user approved a call of the slot's current head and no call was made since.
pub fn approved(db: &Db, key: &str, slot: &Slot) -> Result<bool, Error> {
    let at: Option<f64> = db.conn().query_row(
        "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
        params![key, slot.slot_no, event_kind::APPROVED, slot.head_sha],
        |r| r.get(0),
    )?;
    let Some(at) = at else {
        return Ok(false);
    };
    let called: Option<f64> = db.conn().query_row(
        "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3",
        params![key, slot.slot_no, event_kind::CALLED],
        |r| r.get(0),
    )?;
    Ok(called.is_none_or(|c| c < at))
}

/// Record the user's approval to call a ready slot's head, read from the main session or the user. Refused unless
/// `merge.auto-merge` asks for this slot (`ask`, or `deploys-ask` on a repository `merge.deploys` lists), and for a
/// slot that is not ready.
pub fn approve(db: &Db, key: &str, slot_no: i64, now: f64) -> Result<Slot, Error> {
    db.tx(|_| {
        let s = live_or_refused(db, key, slot_no)?;
        let mode = auto_merge(db, key)?;
        if mode.for_repo(db, key, &s.repo)? != AutoMerge::Ask {
            return Err(Error::refused(if mode == AutoMerge::DeploysAsk {
                format!(
                    "merge.auto-merge is deploys-ask and merge.deploys does not list {}: its slots are called \
                     without an approval",
                    s.repo
                )
            } else {
                format!(
                    "merge.auto-merge is {}: only `ask` waits for an approval",
                    mode.as_str()
                )
            }));
        }
        if s.state != SlotState::Ready {
            return Err(Error::refused(format!(
                "slot {} is {}: only a ready slot is approved for a call",
                s.label(),
                s.state.as_str()
            )));
        }
        event(db, key, slot_no, now, event_kind::APPROVED, &s.head_sha)?;
        Ok(s)
    })
}

/// What holds a ready slot's call by policy rather than by stall: the states the supervisor's stuck rule must not
/// count. `no` holds every slot, `ask` holds one until the user approved its head, and `deploys-ask` holds one the
/// same way only on a repository `merge.deploys` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallHeld {
    /// `merge.auto-merge` is `no`: no slot is called until the user sets it to `yes` or `ask`.
    AutoMergeOff,
    /// `merge.auto-merge` asks for this slot (`ask`, or `deploys-ask` on a repository that deploys) and the user has
    /// not approved this head's call.
    AwaitingApproval,
}

/// What `merge.auto-merge` holds of a call of `slot`, if anything: `no` for any slot, `ask` until the user approved this
/// head, `deploys-ask` as `ask` on a repository `merge.deploys` lists and as `yes` elsewhere. The one place the policy
/// is decided: [`auto_merge_allows`] refuses on it, and the supervisor's stuck rule reads it (`ready_held_by_policy`),
/// so the two can never disagree.
pub fn call_held_by_policy(db: &Db, key: &str, slot: &Slot) -> Result<Option<CallHeld>, Error> {
    Ok(match auto_merge(db, key)?.for_repo(db, key, &slot.repo)? {
        AutoMerge::Yes | AutoMerge::DeploysAsk => None,
        AutoMerge::No => Some(CallHeld::AutoMergeOff),
        AutoMerge::Ask if approved(db, key, slot)? => None,
        AutoMerge::Ask => Some(CallHeld::AwaitingApproval),
    })
}

/// Whether the ready slot `slot_no` cannot be called by policy, so it is held by design and never a stall: `no` holds
/// any ready slot, `ask` holds one until the user approved its head. False for a slot that is not ready (a call is
/// made or gone: [`call`] decides) or one this workspace no longer holds. The supervisor's stuck rule reads this, and
/// [`call_in`] refuses on the same [`call_held_by_policy`].
pub fn ready_held_by_policy(db: &Db, key: &str, slot_no: i64) -> Result<bool, Error> {
    let Some(s) = slot_of_no(db, key, slot_no)? else {
        return Ok(false);
    };
    Ok(s.state == SlotState::Ready && call_held_by_policy(db, key, &s)?.is_some())
}

/// `merge.auto-merge` lets the orchestrator call this slot: `yes` always, `ask` once the user approved it, `deploys-ask`
/// as `ask` on a repository that deploys and as `yes` elsewhere; `no` never. The refusal names the option and what the
/// user does.
fn auto_merge_allows(db: &Db, key: &str, slot: &Slot) -> Result<(), Error> {
    match call_held_by_policy(db, key, slot)? {
        None => Ok(()),
        Some(CallHeld::AutoMergeOff) => Err(Error::refused(format!(
            "merge.auto-merge is no: slot {} waits for the user, who sets it to yes or ask; tell the main session \
             once, naming the slots that wait",
            slot.label()
        ))),
        Some(CallHeld::AwaitingApproval) => Err(Error::refused(format!(
            "{}: slot {} is called once the user approved it; message the main session a \
             `QUESTION:` naming {}, its base {} and {}, and call it when told it was approved",
            auto_merge(db, key)?.asks_because(),
            slot.label(),
            slot.name(),
            slot.base,
            deploy_effect(db, key, slot)?
        ))),
    }
}

/// What merging the slot does to a deployment: its repository deploys (`merge.deploys`) or not.
pub fn deploy_effect(db: &Db, key: &str, slot: &Slot) -> Result<&'static str, Error> {
    Ok(if deploys(db, key, &slot.repo)? {
        "a merge there deploys"
    } else {
        "no deploy listed for it"
    })
}

/// The called slots of one base change disjoint files, so each rebases onto what the others leave and none conflicts
/// with another's. Refused naming the slot that holds the base and why this one cannot go beside it.
fn base_disjoint(db: &Db, key: &str, slot: &Slot, depends: bool) -> Result<(), Error> {
    let others = slots_where(
        db,
        "workspace=?1 AND repo=lower(?2) AND base=?3 AND state=?5 AND slot_no<>?4",
        &[
            &key,
            &slot.repo,
            &slot.base,
            &slot.slot_no,
            &SlotState::Called.as_str(),
        ],
    )?;
    let Some(first) = others.first() else {
        return Ok(());
    };
    let wait = |why: String| {
        Error::refused(format!(
            "slot {} cannot be called beside {}: {why}; call it once that slot merged or was revoked",
            slot.label(),
            first.label()
        ))
    };
    if depends {
        return Err(wait("its pull request names one it depends on".to_owned()));
    }
    let Some(mine) = slot_head_facts(db, key, slot)? else {
        return Err(wait(format!(
            "the files {} changes are not read yet (overlord reads them on its next slots pass)",
            short(&slot.head_sha)
        )));
    };
    for other in &others {
        let theirs = slot_head_facts(db, key, other)?;
        if other.pr.is_some() && theirs.is_none() {
            return Err(wait(format!(
                "the files {} changes are not read yet",
                other.label()
            )));
        }
        if let Some(shared) = shared_change(slot, Some(&mine), other, theirs.as_ref()) {
            return Err(Error::refused(format!(
                "slot {} cannot be called beside {}: {}; call it once that slot merged or was revoked",
                slot.label(),
                other.label(),
                shared.reason()
            )));
        }
    }
    Ok(())
}

/// What the slot's attached head changes, once overlord read it; `None` for a slot with no pull request or a head not
/// read yet.
pub(super) fn slot_head_facts(db: &Db, key: &str, slot: &Slot) -> Result<Option<HeadFacts>, Error> {
    match slot.pr {
        Some(pr) => head_facts(db, key, &slot.repo, pr, &slot.head_sha),
        None => Ok(None),
    }
}

/// What two slots of one base both touch, which keeps them from running side by side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SharedChange {
    /// A file both heads change, read off their diffs.
    File(String),
    /// A path prefix both sessions declared in `areas`, for a slot whose head's files are not known.
    Area(String),
}

impl SharedChange {
    /// The plan line's and the refusal's words: `both change src/a.rs`.
    pub(super) fn reason(&self) -> String {
        match self {
            SharedChange::File(file) => format!("both change {file}"),
            SharedChange::Area(area) => format!("both say they touch {area}"),
        }
    }
}

/// Whether two slots overlap. Both heads' files read: the files alone decide, whatever areas were declared (a slot
/// declaring `crates` holds back nothing its diff does not touch). Either one unread or without a pull request: the
/// areas the sessions declared decide, as they were known before the diff.
pub(super) fn shared_change(
    mine: &Slot,
    my_facts: Option<&HeadFacts>,
    theirs: &Slot,
    their_facts: Option<&HeadFacts>,
) -> Option<SharedChange> {
    match (my_facts, their_facts) {
        (Some(a), Some(b)) => a
            .files
            .iter()
            .find(|f| b.files.contains(f))
            .map(|f| SharedChange::File(f.clone())),
        _ => areas_meet(&mine.areas, &theirs.areas)
            .then(|| SharedChange::Area(shared_area(&mine.areas, &theirs.areas))),
    }
}

/// Whether two path prefixes name the same tree: one is a prefix of the other, at a `/` or whole.
fn area_meets(a: &str, b: &str) -> bool {
    let a = a.trim_end_matches('/');
    let b = b.trim_end_matches('/');
    a == b
        || a.strip_prefix(b).is_some_and(|rest| rest.starts_with('/'))
        || b.strip_prefix(a).is_some_and(|rest| rest.starts_with('/'))
}

/// Whether any prefix of `mine` meets any of `theirs`.
pub(super) fn areas_meet(mine: &[String], theirs: &[String]) -> bool {
    mine.iter().any(|a| theirs.iter().any(|b| area_meets(a, b)))
}

/// The prefix two lists of areas share, for a plan line: `crates/overlord`.
pub(super) fn shared_area(mine: &[String], theirs: &[String]) -> String {
    mine.iter()
        .find(|a| theirs.iter().any(|b| area_meets(a, b)))
        .cloned()
        .unwrap_or_default()
}
