//! The carriages of a train: registering slots on it, taking one out, a train that ends without merging, and how a
//! carried slot settles when its train merges (or its own pull request merges or closes first).

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use super::holds::{RETIRED, carriage_hold, retired_slot};
use super::rows::row_of_train;
use super::{
    Member, Train, carrying_slot, ensure_train_of_slot, members_of_train, train_of_id,
    train_of_slot_no,
};
use crate::merge::slots::{
    Slot, SlotState, event, event_kind, move_head, set_head, set_state, settle_outside_in,
    slot_of_no, slot_of_pr,
};

/// The slots the pull requests `named` belong to, each one's live slot; refused naming the first pull request with no
/// slot attached.
fn slots_of_prs(db: &Db, key: &str, repo: &str, named: &[i64]) -> Result<Vec<Slot>, Error> {
    let mut out = Vec::new();
    for &pr in named {
        let Some(s) = slot_of_pr(db, key, repo, pr)? else {
            return Err(Error::refused(format!(
                "{repo}#{pr} has no slot: a train carries slots whose sessions ordered them (attach its pull request \
                 to its slot), or their pull requests on the `Carries` line"
            )));
        };
        out.push(s);
    }
    Ok(out)
}

/// Register the pull requests `named` as carried by the train of slot `train`: each one's slot rides it. A slot the
/// train already carries is left as it is, and so is one it dropped (unless `explicit`, `merge_train_add`), so a
/// re-attach never undoes a drop; one that left with a dissolved or finished train is carried afresh. Refused naming
/// the first slot that cannot be carried: held, no attached pull request, another base, called, already on another
/// train, or the train's own. Returns the slots newly carried. Runs inside the caller's transaction.
pub fn register_in(
    db: &Db,
    key: &str,
    train: &Slot,
    named: &[i64],
    explicit: bool,
    now: f64,
) -> Result<Vec<Slot>, Error> {
    if named.is_empty() {
        return Ok(Vec::new());
    }
    current_slot(db, key, train)?;
    let row = ensure_train_of_slot(db, key, train, now)?;
    let carried = slots_of_prs(db, key, &train.repo, named)?;
    register_carried(db, key, &row, &carried, explicit, now)
}

/// Register `carried` as carried by the train `train` names, whatever it is: a train with a pull request, or one only
/// declared. Refused if the train changed or ended. Joins the caller's transaction.
pub fn register_carried(
    db: &Db,
    key: &str,
    train: &Train,
    carried: &[Slot],
    explicit: bool,
    now: f64,
) -> Result<Vec<Slot>, Error> {
    db.atomically(|| {
        let current = train_of_id(db, key, train.id)?;
        if let Some(t) = &current
            && !t.state.is_open()
        {
            return Err(Error::refused(format!(
                "{} is {}: a train is changed only while it is open",
                t.name(),
                t.state.as_str()
            )));
        }
        if current.as_ref() != Some(train) {
            return Err(Error::refused(format!(
                "{} changed before its carriages could be registered; try again",
                train.name()
            )));
        }
        register_carried_in(db, key, train, carried, explicit, now)
    })
}

fn register_carried_in(
    db: &Db,
    key: &str,
    train: &Train,
    carried: &[Slot],
    explicit: bool,
    now: f64,
) -> Result<Vec<Slot>, Error> {
    if let Some(slot_no) = train.slot_no {
        refuse_carried_train(db, key, slot_no)?;
    }
    let mut taken = Vec::new();
    for s in carried {
        refuse_own_slot(train.slot_no, s)?;
        if explicit {
            refuse_held_carriage(db, s)?;
        }
        if let Some((active, outcome)) = row_of_train(db, key, train.id, s.slot_no)? {
            let left = matches!(
                outcome.as_deref(),
                Some("dropped" | "merged-outside" | "closed-outside")
            );
            if active || (left && !explicit) {
                continue;
            }
            db.conn().execute(
                "DELETE FROM merge_train_member
                 WHERE workspace=?1 AND train_id=?2 AND slot_no=?3 AND ended_ts IS NOT NULL",
                params![key, train.id, s.slot_no],
            )?;
        }
        refuse_wrong_lane(&train.repo, &train.base, train.train_pr, s)?;
        if !explicit {
            refuse_held_carriage(db, s)?;
        }
        refuse_uncarriable(db, key, s)?;
        let pos: i64 = db.conn().query_row(
            "SELECT COALESCE(MAX(pos), 0) + 1 FROM merge_train_member
             WHERE workspace=?1 AND train_id=?2",
            params![key, train.id],
            |r| r.get(0),
        )?;
        db.conn().execute(
            "INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
             VALUES (?1,lower(?2),?3,?4,?5,?6,?7)",
            params![key, train.repo, train.id, s.slot_no, pos, s.head_sha, now],
        )?;
        event(
            db,
            key,
            s.slot_no,
            now,
            "carried",
            &format!("in merge train {}", train.label()),
        )?;
        if let Some(train_slot) = train.slot_no.filter(|_| train.train_pr.is_some()) {
            event(
                db,
                key,
                train_slot,
                now,
                "carries",
                &format!("slot {} ({})", s.label(), s.name()),
            )?;
        }
        taken.push(s.clone());
    }
    if let Some(train_slot) = train.slot_no {
        let numbers: Vec<i64> = taken.iter().map(|s| s.slot_no).collect();
        crate::merge::slots::drop_carried_depends(db, key, train_slot, &numbers, now)?;
    }
    Ok(taken)
}

pub(super) fn refuse_carried_train(db: &Db, key: &str, slot_no: i64) -> Result<(), Error> {
    if let Some(slot) = slot_of_no(db, key, slot_no)?
        && super::holds::output_rides_train(db, &slot)?
    {
        return Err(Error::refused(format!(
            "slot #{slot_no} or another slot for its pull request rides a train and cannot carry other slots: a train never carries a train",
        )));
    }
    Ok(())
}

fn refuse_own_slot(slot_no: Option<i64>, s: &Slot) -> Result<(), Error> {
    if Some(s.slot_no) == slot_no {
        return Err(Error::refused(format!(
            "slot {} cannot carry itself: the train's own slot is not on its `Carries` line",
            s.label()
        )));
    }
    Ok(())
}

/// The lane and membership a carriage must fit, including a train not yet written.
pub(crate) enum CarriageTarget<'a> {
    Recorded(&'a Train, Option<i64>),
    Prospective(&'a Slot),
}

impl CarriageTarget<'_> {
    /// Check an explicit add without changing any row, even when the train does not exist yet.
    pub(crate) fn check_add(&self, db: &Db, key: &str, s: &Slot) -> Result<(), Error> {
        refuse_held_carriage(db, s)?;
        match self {
            Self::Recorded(t, slot_no) => {
                refuse_own_slot(slot_no.or(t.slot_no), s)?;
                refuse_wrong_lane(&t.repo, &t.base, t.train_pr, s)?;
                if row_of_train(db, key, t.id, s.slot_no)?.is_some_and(|(active, _)| active) {
                    return Ok(());
                }
            }
            Self::Prospective(slot) => {
                refuse_own_slot(Some(slot.slot_no), s)?;
                refuse_wrong_lane(&slot.repo, &slot.base, slot.pr, s)?;
            }
        }
        refuse_uncarriable(db, key, s)
    }
}

pub(crate) fn refuse_held_carriage(db: &Db, slot: &Slot) -> Result<(), Error> {
    if let Some(reason) = carriage_hold(db, slot)? {
        return Err(Error::refused(format!(
            "{reason}; its holder must release the hold before the slot can be added to a train"
        )));
    }
    if retired_slot(db, slot)? {
        return Err(Error::refused(RETIRED));
    }
    if super::holds::train_output(db, slot)? {
        return Err(Error::refused(format!(
            "slot {} is a train itself: a train never carries a train",
            slot.label(),
        )));
    }
    Ok(())
}

/// Refuse `s` as a carriage, naming why: carried by another train, no pull request yet unless only
/// ordered, called, not ready, or a train itself.
fn refuse_uncarriable(db: &Db, key: &str, s: &Slot) -> Result<(), Error> {
    if let Some(other) = carrying_slot(db, key, s.slot_no)? {
        return Err(Error::refused(format!(
            "slot {} is already carried by {}: `merge_train_drop` takes it out there first",
            s.label(),
            other.name()
        )));
    }
    if s.pr.is_none() {
        // A slot ordered before its pull request: the train takes it, and it rides once the pull request exists.
        if s.state != SlotState::Ordered {
            return Err(Error::refused(format!(
                "slot {} is {}: only an ordered or ready slot is carried",
                s.label(),
                s.state.as_str()
            )));
        }
    } else {
        match s.state {
            SlotState::Ready | SlotState::Preparing => {}
            SlotState::Called => {
                return Err(Error::refused(format!(
                    "slot {} is called: it merges on its own call; the orchestrator revokes the call before a \
                     train carries it",
                    s.label()
                )));
            }
            other => {
                return Err(Error::refused(format!(
                    "slot {} is {}: only a ready or ordered slot is carried",
                    s.label(),
                    other.as_str()
                )));
            }
        }
    }
    if super::holds::train_output(db, s)? {
        return Err(Error::refused(format!(
            "slot {} is a train itself: a train never carries a train",
            s.label()
        )));
    }
    Ok(())
}

fn refuse_wrong_lane(repo: &str, base: &str, pr: Option<i64>, s: &Slot) -> Result<(), Error> {
    if !s.repo.eq_ignore_ascii_case(repo) {
        return Err(Error::refused(format!(
            "slot {} is for {}, the train {} is for {repo}: a train carries slots of its own repository",
            s.label(),
            s.repo,
            super::train_name(repo, pr)
        )));
    }
    if s.base != base {
        return Err(Error::refused(format!(
            "slot {} targets {}, the train {} targets {base}: a train carries one base",
            s.label(),
            s.base,
            super::train_name(repo, pr)
        )));
    }
    Ok(())
}

/// The slot `train` names as it is now, refused unless it is still a slot to change: called, ready or preparing.
/// Read inside the caller's transaction, so a train that merged meanwhile is never changed.
fn current_slot(db: &Db, key: &str, train: &Slot) -> Result<Slot, Error> {
    match slot_of_no(db, key, train.slot_no)? {
        Some(now) if now.state.is_live() => Ok(now),
        Some(now) => Err(Error::refused(format!(
            "slot {} is {}: a train is changed only while it is live",
            now.label(),
            now.state.as_str()
        ))),
        None => Err(Error::refused(format!("slot {} is gone", train.label()))),
    }
}

/// End a member row. Non-landing exits of held carriages retire their train before releasing its other members.
pub fn end_member(db: &Db, key: &str, m: &Member, outcome: &str, now: f64) -> Result<(), Error> {
    end_member_in(db, key, m.train_id, m.slot_no, outcome, now)
}

fn end_member_in(
    db: &Db,
    key: &str,
    train_id: i64,
    slot_no: i64,
    outcome: &str,
    now: f64,
) -> Result<(), Error> {
    db.atomically(|| {
        if outcome != "merged"
            && train_of_id(db, key, train_id)?.is_some_and(|t| t.state.is_open())
            && row_of_train(db, key, train_id, slot_no)?.is_some_and(|(active, _)| active)
            && departure_requires_end(db, key, slot_no)?
        {
            super::end_train(db, key, train_id, RETIRED, now)?;
            return Ok(());
        }
        db.conn().execute(
            "UPDATE merge_train_member SET ended_ts=?1, outcome=?2
             WHERE workspace=?3 AND train_id=?4 AND slot_no=?5 AND ended_ts IS NULL",
            params![now, outcome, key, train_id, slot_no],
        )?;
        Ok(())
    })
}

pub(super) fn departure_requires_end(db: &Db, key: &str, slot_no: i64) -> Result<bool, Error> {
    let Some(slot) = slot_of_no(db, key, slot_no)? else {
        return Ok(true); // Missing historical membership is not proof its commits were cleared.
    };
    Ok(carriage_hold(db, &slot)?.is_some()
        || retired_slot(db, &slot)?
        || super::holds::train_output(db, &slot)?)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CarriageExit<'a> {
    pub outcome: &'a str,
    pub kind: &'a str,
    pub why: &'a str,
}

/// A carried slot back in the queue on its own, on the head it had and in the state it was (`ready` once its gate was
/// green, `ordered` or `preparing` before): the row ended with `outcome`, its log says `kind` and `why`. Public because
/// [`drop_carried`] is not its only caller.
pub(super) fn requeue_carried(
    db: &Db,
    key: &str,
    m: &Member,
    exit: CarriageExit<'_>,
    now: f64,
) -> Result<Option<Slot>, Error> {
    end_member_in(db, key, m.train_id, m.slot_no, exit.outcome, now)?;
    let Some(s) = slot_of_no(db, key, m.slot_no)? else {
        return Ok(None);
    };
    let back = set_state(db, &s, s.state, Some(exit.why), now)?;
    event(db, key, s.slot_no, now, exit.kind, exit.why)?;
    Ok(Some(back))
}

/// A cancelled slot leaves the train that carries it: its carriage ends `cancelled`. Nothing for a slot no train
/// carries. Runs inside the caller's transaction.
pub fn leave_train_in(db: &Db, key: &str, slot_no: i64, now: f64) -> Result<(), Error> {
    if let Some(train) = carrying_slot(db, key, slot_no)? {
        end_member_in(db, key, train.id, slot_no, "cancelled", now)?;
    }
    Ok(())
}

#[derive(Debug)]
pub struct DroppedCarriage {
    pub slot: Slot,
    /// When a held departure ended this train, the other slots released with it.
    pub ended: Option<Vec<Slot>>,
}

/// Take a slot out of the train; a held slot ends the train and retires its combined output instead.
/// Applies before or after attachment. To remove the only unheld carriage, end the train directly.
/// Joins the caller's transaction.
pub fn drop_carried(
    db: &Db,
    key: &str,
    train: &Train,
    slot_no: i64,
    note: &str,
    now: f64,
) -> Result<DroppedCarriage, Error> {
    db.atomically(|| {
        if !train.state.is_open() {
            return Err(Error::refused(format!(
                "{} is {}: a train is changed only while it is open",
                train.name(),
                train.state.as_str()
            )));
        }
        let members = members_of_train(db, key, train.id)?;
        let Some(m) = members.iter().find(|m| m.slot_no == slot_no) else {
            return Err(Error::refused(format!(
                "slot #{slot_no} is not carried by {}: `merge_status` lists what a train carries",
                train.name()
            )));
        };
        if departure_requires_end(db, key, slot_no)? {
            let (_, mut released) = super::end_train(db, key, train.id, RETIRED, now)?;
            let index = released
                .iter()
                .position(|s| s.slot_no == slot_no)
                .ok_or_else(|| {
                    Error::internal(format!("carriage #{slot_no} disappeared during retirement"))
                })?;
            let slot = released.remove(index);
            return Ok(DroppedCarriage {
                slot,
                ended: Some(released),
            });
        }
        if members.len() == 1 {
            return Err(Error::refused(format!(
                "slot #{slot_no} is all {} carries: {} the train instead",
                train.name(),
                if train.train_pr.is_some() {
                    "cancel the train's own slot, or end"
                } else {
                    "end"
                }
            )));
        }
        let back = requeue_carried(
            db,
            key,
            m,
            CarriageExit {
                outcome: "dropped",
                kind: "dropped-from-train",
                why: note,
            },
            now,
        )?;
        if let Some(train_slot) = train.slot_no.filter(|_| train.train_pr.is_some()) {
            event(
                db,
                key,
                train_slot,
                now,
                "drops",
                &format!("#{slot_no}: {note}"),
            )?;
        }
        let slot = back.ok_or_else(|| {
            Error::internal(format!(
                "slot #{slot_no} was carried by {} without a slot",
                train.name()
            ))
        })?;
        Ok(DroppedCarriage { slot, ended: None })
    })
}

/// A train that ended without merging (its slot cancelled, or its pull request closed): every slot it carried is `ready` again
/// on its own head, and its row says `ended`. Runs inside the caller's transaction; nothing for a slot that carries
/// nothing.
pub fn dissolve_in(db: &Db, key: &str, slot: &Slot, why: &str, now: f64) -> Result<(), Error> {
    let Some(row) = train_of_slot_no(db, key, slot.slot_no)? else {
        return Ok(());
    };
    if row.state.is_open() {
        let note = format!("{}: {why}", slot.label());
        super::lifecycle::finish_train_in(db, key, &row, &note, "train-dissolved", now)?;
    }
    Ok(())
}

/// Set the carried slot `slot_no`'s head to what the train branch now holds of it, once the driver merged its new
/// commits in. Works for an ordered slot, whose pull request exists but may not be attached: its slot learns the head.
/// Joins the caller's transaction.
pub fn set_carried_head(
    db: &Db,
    key: &str,
    train: &Train,
    slot_no: i64,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    db.atomically(|| {
        if !train.state.is_open() {
            return Err(Error::refused(format!(
                "{} is {}: a train is changed only while it is open",
                train.name(),
                train.state.as_str()
            )));
        }
        let updated = db.conn().execute(
            "UPDATE merge_train_member SET head_sha=?1
             WHERE workspace=?2 AND train_id=?3 AND slot_no=?4 AND ended_ts IS NULL",
            params![head, key, train.id, slot_no],
        )?;
        if updated == 0 {
            return Err(Error::refused(format!(
                "slot #{slot_no} is not carried by {}",
                train.name()
            )));
        }
        update_member_slot_head(db, key, slot_no, head, now)?;
        event(db, key, slot_no, now, event_kind::CARRIED_HEAD, head)
    })
}

/// The train still needs its own review. The member cannot keep its old readiness if it later comes off the train.
fn update_member_slot_head(
    db: &Db,
    key: &str,
    slot_no: i64,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    let Some(slot) = slot_of_no(db, key, slot_no)? else {
        return Ok(());
    };
    if slot.head_sha == head {
        return Ok(());
    }
    if slot.state == SlotState::Ready && !crate::sha::same_commit(&slot.head_sha, head) {
        move_head(db, key, &slot, head, now)
    } else {
        set_head(db, key, slot_no, head, now)
    }
}

/// Record what landed `m`, settle its slot and task link, and end its membership in one transaction.
/// False if the carriage changed or its landing was already recorded.
pub fn carried_merged(db: &Db, key: &str, m: &Member, sha: &str, now: f64) -> Result<bool, Error> {
    db.tx(|_| {
        if !super::rows::member_matches(db, key, m)? {
            return Ok(false);
        }
        let Some(s) = slot_of_no(db, key, m.slot_no)? else {
            return Ok(false);
        };
        let landed = db.conn().execute(
            "UPDATE merge_train_member SET landed_sha=?1, landed_ts=?2
             WHERE workspace=?3 AND train_id=?4 AND slot_no=?5 AND landed_sha IS NULL",
            params![sha, now, key, m.train_id, m.slot_no],
        )?;
        end_member(db, key, m, "merged", now)?;
        if landed == 0 {
            return Ok(false);
        }
        if s.state != SlotState::Merged {
            set_state(
                db,
                &s,
                SlotState::Merged,
                Some(&format!("merged in {}", m.train_name())),
                now,
            )?;
        }
        // Its patch landed in the train's merge: the task's link is merged, whatever GitHub says of the carried one.
        crate::store::task_links::settle_slot_link(
            db,
            key,
            s.slot_no,
            overlord_core::github::PrState::Merged,
            now,
        )?;
        crate::store::task_links::record_merge_sha(db, key, s.slot_no, sha)?;
        event(
            db,
            key,
            s.slot_no,
            now,
            event_kind::MERGED_IN_TRAIN,
            &format!("{} {sha}", m.train_name()),
        )?;
        Ok(true)
    })
}

/// The carried pull request merged or closed on GitHub by someone else before its train did: its slot settles as any
/// outside merge or close, and its row ends. False when its slot was no longer riding the train: nothing to tell.
pub fn carried_settled_outside(
    db: &Db,
    key: &str,
    m: &Member,
    merged: bool,
    now: f64,
) -> Result<bool, Error> {
    db.tx(|_| {
        if !super::rows::member_matches(db, key, m)? {
            return Ok(false);
        }
        end_member(
            db,
            key,
            m,
            if merged {
                "merged-outside"
            } else {
                "closed-outside"
            },
            now,
        )?;
        let Some(s) = slot_of_no(db, key, m.slot_no)? else {
            return Ok(false);
        };
        settle_outside_in(db, key, &s, merged, now)?;
        Ok(true)
    })
}

/// End a carriage on a head the train did not carry, unless the membership or attachment changed since it was read.
pub fn carried_left_behind(
    db: &Db,
    key: &str,
    m: &Member,
    head: &str,
    now: f64,
) -> Result<Option<Slot>, Error> {
    db.tx(|_| {
        if !super::rows::member_matches(db, key, m)? {
            return Ok(None);
        }
        let why = format!("{} merged without its commits {head}", m.train_name());
        update_member_slot_head(db, key, m.slot_no, head, now)?;
        requeue_carried(
            db,
            key,
            m,
            CarriageExit {
                outcome: "head-moved",
                kind: "left-behind",
                why: &why,
            },
            now,
        )
    })
}

/// Follow a live train's existing member. A stale background observation never creates or reopens a train.
pub fn refresh_head(
    db: &Db,
    key: &str,
    train: &Slot,
    slot_no: i64,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    db.atomically(|| {
        let current = current_slot(db, key, train)?;
        let row = train_of_slot_no(db, key, current.slot_no)?
            .filter(|t| t.state.is_open() && t.train_pr == current.pr)
            .ok_or_else(|| Error::refused("the observed train is no longer live"))?;
        if retired_slot(db, &current)? {
            return Err(Error::refused(RETIRED));
        }
        set_carried_head(db, key, &row, slot_no, head, now)
    })
}
