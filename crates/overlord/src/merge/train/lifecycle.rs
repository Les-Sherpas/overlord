//! A train's own life: made for a slot whose pull request carries something, declared before its pull request
//! exists, adopted by the attach of its pull request, handed to another driver, ended, merged; and whether its driver
//! still lives.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use super::carried::{CarriageExit, requeue_carried};
use super::{
    Train, TrainState, assembling_of, members_of_train, register_carried, train_of_id, train_of_pr,
    train_of_slot_no,
};
use crate::merge::slots::{Slot, SlotState, drop_carried_depends, event, event_kind, slot_of_no};
use crate::store::sessions::{GONE_SECONDS, read_session};

/// Write and return the train row of slot `slot`: the one recorded (reopened, or re-pointed to `slot`), else a new one
/// (`live`), when its pull request is a train. A train already recorded,
/// carrying anything, keeps its rows and its `landed_sha`s. Runs inside the caller's transaction. A declared train of
/// the session that owns the slot adopts it and becomes `live`; that is [`attach_in`]'s job, so this only makes one.
pub fn ensure_train_of_slot(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<Train, Error> {
    if super::holds::retired_slot(db, slot)? {
        return Err(Error::refused(super::holds::RETIRED));
    }
    super::carried::refuse_carried_train(db, key, slot.slot_no)?;
    // The slot's own train, else the train of its pull request: a pull request that comes back on a new slot (the
    // old one cancelled, or closed and reopened) is the same train, and `merge_train_pr` allows one row per pull request.
    if let Some(row) = train_matching_slot(db, key, slot)? {
        // A cancelled or closed train attached again is the same pull request's train again.
        if row.state == TrainState::Ended || row.slot_no != Some(slot.slot_no) {
            let state = if row.state == TrainState::Ended {
                TrainState::Live.as_str()
            } else {
                row.state.as_str()
            };
            db.conn().execute(
                &format!(
                    "UPDATE merge_train SET state=?1, slot_no=?2, ended_ts=CASE WHEN ?1='{live}' THEN NULL ELSE ended_ts END,
                            updated_ts=?3 WHERE id=?4",
                    live = TrainState::Live.as_str(),
                ),
                params![state, slot.slot_no, now, row.id],
            )?;
            return train_of_id(db, key, row.id)?.ok_or_else(|| {
                Error::internal(format!(
                    "slot {}: the train just reopened is gone",
                    slot.label()
                ))
            });
        }
        return Ok(row);
    }
    db.conn().execute(
        &format!(
            "INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, slot_no, created_ts, updated_ts)
             VALUES (?1,lower(?2),?3,?4,'{live}',?5,?6,?7,?7)",
            live = TrainState::Live.as_str(),
        ),
        params![key, slot.repo, slot.base, slot.session, slot.pr, slot.slot_no, now],
    )?;
    let id = db.conn().last_insert_rowid();
    train_of_id(db, key, id)?.ok_or_else(|| {
        Error::internal(format!(
            "slot {}: the train just written is gone",
            slot.label()
        ))
    })
}

/// The row of this slot or its PR, without creating, reopening or repointing the train.
pub(crate) fn train_matching_slot(db: &Db, key: &str, slot: &Slot) -> Result<Option<Train>, Error> {
    if let Some(row) = train_of_slot_no(db, key, slot.slot_no)? {
        return Ok(Some(row));
    }
    match slot.pr {
        Some(pr) => train_of_pr(db, key, &slot.repo, pr),
        None => Ok(None),
    }
}

/// A train as a slot (for the notices that speak of one): the slot of its own pull request, else its driver's slot.
pub fn train_slot(db: &Db, key: &str, t: &Train) -> Result<Option<Slot>, Error> {
    match t.slot_no {
        Some(slot_no) => slot_of_no(db, key, slot_no),
        None => Ok(None),
    }
}

/// The session that owns the slot of `repo#pr` attached the pull request: the train it had declared on that base
/// adopts it and becomes `live`. True when a declared train was adopted. Runs inside the caller's transaction.
#[allow(
    clippy::too_many_arguments,
    reason = "the base, the driver and the slot that adopt the declared train"
)]
pub fn attach_in(
    db: &Db,
    key: &str,
    repo: &str,
    base: &str,
    session: &str,
    slot_no: i64,
    pr: i64,
    now: f64,
) -> Result<bool, Error> {
    super::carried::refuse_carried_train(db, key, slot_no)?;
    let declared = assembling_of(db, key, repo, base, session)?;
    let adopted = db.conn().execute(
        &format!(
            "UPDATE merge_train SET state='{live}', train_pr=?1, slot_no=?2, updated_ts=?3
             WHERE workspace=?4 AND repo=lower(?5) AND base=?6 AND driver=?7 AND state='{assembling}'",
            live = TrainState::Live.as_str(),
            assembling = TrainState::Assembling.as_str(),
        ),
        params![pr, slot_no, now, key, repo, base, session],
    )?;
    if let Some(declared) = declared.filter(|_| adopted > 0) {
        let carried: Vec<i64> = members_of_train(db, key, declared.id)?
            .iter()
            .map(|m| m.slot_no)
            .collect();
        drop_carried_depends(db, key, slot_no, &carried, now)?;
        if let Some(attached) = slot_of_no(db, key, slot_no)?
            && super::hold_blocker(db, &attached)?.is_some()
            && super::holds::land_dispatched(db, &attached)?
        {
            return Err(Error::refused(format!(
                "{} already entered a landing lane: the held declaration needs a new pull request",
                attached.name()
            )));
        }
        return Ok(true);
    }
    // A train of this pull request on an earlier slot (cancelled and re-ordered, closed and reopened) moves to the new
    // slot and runs again; `merge_train_pr` allows one row per pull request.
    if let Some(row) = train_of_pr(db, key, repo, pr)?.filter(|r| r.slot_no != Some(slot_no)) {
        db.conn().execute(
            &format!(
                "UPDATE merge_train SET state='{live}', slot_no=?1, ended_ts=NULL, updated_ts=?2 WHERE id=?3",
                live = TrainState::Live.as_str(),
            ),
            params![slot_no, now, row.id],
        )?;
        return Ok(true);
    }
    Ok(false)
}

/// The open trains that follow `slot` to its new session (`slot.session`) when its ticket moved from `from`: the train
/// whose own slot it is, else the train `from` declared on its base and has not attached, when `slot` is the one meant
/// to become its pull request ([`is_train_candidate`]). A train the new session already declares on that base stays
/// `from`'s: one declared train per driver per base. Returns the ids moved. Runs inside the caller's transaction, after
/// the slot's own move.
pub fn move_driver_in(
    db: &Db,
    key: &str,
    from: &str,
    slot: &Slot,
    now: f64,
) -> Result<Vec<i64>, Error> {
    let to = slot.session.as_str();
    let own = train_of_slot_no(db, key, slot.slot_no)?.filter(|t| t.state.is_open());
    let train = match own {
        Some(t) => Some(t),
        None => match assembling_of(db, key, &slot.repo, &slot.base, from)? {
            Some(t) if t.slot_no.is_none() && is_train_candidate(db, key, from, slot)? => Some(t),
            _ => None,
        },
    };
    let Some(train) = train.filter(|t| t.driver != to) else {
        return Ok(Vec::new());
    };
    let changed = db.conn().execute(
        "UPDATE OR IGNORE merge_train SET driver=?1, updated_ts=?2 WHERE id=?3",
        params![to, now, train.id],
    )?;
    Ok(if changed > 0 {
        vec![train.id]
    } else {
        Vec::new()
    })
}

/// Whether `slot` is the one slot that becomes the pull request of the train `from` declared on its base: among the
/// live slots on that base no train carries, held by `from` or of `slot`'s ticket, the one on branch `train/<slug>`
/// (its pending link's or its pull request's, the branch `merge_train_declare` tells the driver to build; the lowest
/// number if several are), else the only one. The set counts the ticket's slots whether moved yet or not, so the
/// answer never depends on the order a ticket's slots move in.
fn is_train_candidate(db: &Db, key: &str, from: &str, slot: &Slot) -> Result<bool, Error> {
    let rows: Vec<(i64, bool)> = db
        .conn()
        .prepare(&format!(
            "SELECT s.slot_no,
                    EXISTS (SELECT 1 FROM task_links l
                             WHERE l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.branch='train/' || s.slug)
               FROM merge_slot s
              WHERE s.workspace=?1 AND s.repo=lower(?2) AND s.base=?3 AND (s.session=?4 OR s.slug=?5)
                AND s.state IN {live}
                AND NOT EXISTS (SELECT 1 FROM merge_train_member m
                                 WHERE m.workspace=s.workspace AND m.slot_no=s.slot_no AND m.ended_ts IS NULL)
              ORDER BY s.slot_no",
            live = SlotState::LIVE_SQL,
        ))?
        .query_map(
            params![key, slot.repo, slot.base, from, slot.slug],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
        .collect::<rusqlite::Result<_>>()?;
    let chosen = match rows.iter().find(|(_, on_train)| *on_train) {
        Some((n, _)) => Some(*n),
        None => match rows.as_slice() {
            [(n, _)] => Some(*n),
            _ => None,
        },
    };
    Ok(chosen == Some(slot.slot_no))
}

/// End the trains `from` declares (`assembling`) on a base where `to` declares one too, each with `note`: what a rename
/// of `from` to `to` cannot hand over (one declared train per driver per base), and what would otherwise stay under a
/// name no session holds. What they carry returns to its own head ([`end_train`]). Must run inside the caller's
/// transaction: outside one, each train's end would commit on its own.
pub fn end_trains_shadowed_in(
    db: &Db,
    key: &str,
    from: &str,
    to: &str,
    note: &str,
    now: f64,
) -> Result<Vec<(Train, Vec<Slot>)>, Error> {
    let ids: Vec<i64> = db
        .conn()
        .prepare(&format!(
            "SELECT o.id FROM merge_train o
              WHERE o.workspace=?1 AND o.driver=?2 AND o.state='{assembling}'
                AND EXISTS (SELECT 1 FROM merge_train n
                             WHERE n.workspace=o.workspace AND n.repo=o.repo AND n.base=o.base AND n.driver=?3
                               AND n.state='{assembling}')
              ORDER BY o.id",
            assembling = TrainState::Assembling.as_str(),
        ))?
        .query_map(params![key, from, to], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.into_iter()
        .map(|id| end_train(db, key, id, note, now))
        .collect()
}

/// Hand the open trains (`assembling`, `live`) session `from` drives to the name `to`, after ending the ones `to`
/// already shadows with `note` ([`end_trains_shadowed_in`]): a session renamed in place drives on under its new name.
/// Returns the trains ended, each with the slots it carried. Inside the caller's transaction.
pub fn rename_driver_in(
    db: &Db,
    key: &str,
    from: &str,
    to: &str,
    note: &str,
    now: f64,
) -> Result<Vec<(Train, Vec<Slot>)>, Error> {
    let ended = end_trains_shadowed_in(db, key, from, to, note, now)?;
    db.conn().execute(
        &format!(
            "UPDATE merge_train SET driver=?1, updated_ts=?4 WHERE workspace=?2 AND driver=?3
               AND state IN {open}",
            open = TrainState::OPEN_SQL,
        ),
        params![to, key, from, now],
    )?;
    Ok(ended)
}

/// What a declaration records: the base, the session that drives the train, the slots it carries (in the order the
/// train merges them on), and an optional line on why. A slot may be only ordered: the train takes it before its pull
/// request exists.
#[derive(Debug, Clone, Copy)]
pub struct NewTrain<'a> {
    pub repo: &'a str,
    pub repo_id: Option<i64>,
    pub base: &'a str,
    pub driver: &'a str,
    pub branch: Option<&'a str>,
    pub slots: &'a [i64],
    pub note: Option<&'a str>,
}

/// Declare a merge train before its pull request exists: a row keyed by the repository, base and `driver`, `assembling`, carrying
/// `slots` (each of that base). Refused for a driver who already declares one there.
pub fn declare_train(
    db: &Db,
    key: &str,
    new: &NewTrain<'_>,
    now: f64,
) -> Result<(Train, Vec<Slot>), Error> {
    let NewTrain {
        repo,
        repo_id,
        base,
        driver,
        branch,
        slots: named,
        note,
    } = *new;
    db.tx(|_| {
        if let Some(existing) = assembling_of(db, key, repo, base, driver)? {
            return Err(Error::refused(format!(
                "{driver} already declares a train on {repo} {base} ({}): `merge_train_add` puts more slots on it, \
                 and its pull request goes to it when attached",
                existing.name()
            )));
        }
        db.conn().execute(
            &format!(
                "INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, created_ts, updated_ts, note)
                 VALUES (?1,lower(?2),?3,?4,'{assembling}',NULL,?5,?5,?6)",
                assembling = TrainState::Assembling.as_str(),
            ),
            params![key, repo, base, driver, now, note],
        )?;
        let id = db.conn().last_insert_rowid();
        let row = train_of_id(db, key, id)?.ok_or_else(|| {
            Error::internal(format!("{repo} {base}: the train just declared is gone"))
        })?;
        let mut carried = Vec::new();
        for slot_no in named {
            let Some(s) = slot_of_no(db, key, *slot_no)? else {
                return Err(Error::refused(format!(
                    "no slot #{slot_no} in this workspace: a train carries slots that were ordered"
                )));
            };
            carried.push(s);
        }
        let taken = register_carried(db, key, &row, &carried, true, now)?;
        super::holds::record_declared_branch_in(db, &row, branch, repo_id, &taken, now)?;
        Ok((row, taken))
    })
}

/// End the train `id`: every slot it carries is `ready` again on its own head, and its row says `ended` with `note`.
/// Refused for a train that already ended or merged. Returns the slots the train had. Joins the caller's transaction.
pub fn end_train(
    db: &Db,
    key: &str,
    id: i64,
    note: &str,
    now: f64,
) -> Result<(Train, Vec<Slot>), Error> {
    db.atomically(|| {
        let Some(row) = train_of_id(db, key, id)? else {
            return Err(Error::refused(format!("no merge train {id}")));
        };
        if !row.state.is_open() {
            return Err(Error::refused(format!(
                "{} is {}: nothing to end",
                row.name(),
                row.state.as_str()
            )));
        }
        finish_train_in(db, key, &row, note, "train-ended", now)
    })
}

/// End first, then release membership in the same writer. An automatic member exit cannot recurse once ended.
pub(super) fn finish_train_in(
    db: &Db,
    key: &str,
    row: &Train,
    note: &str,
    kind: &str,
    now: f64,
) -> Result<(Train, Vec<Slot>), Error> {
    let members = members_of_train(db, key, row.id)?;
    for m in &members {
        if super::carried::departure_requires_end(db, key, m.slot_no)? {
            super::holds::retire_output_in(db, row, now)?;
            break;
        }
    }
    db.conn().execute(
        &format!(
            "UPDATE merge_train SET state='{ended}', ended_ts=?1, updated_ts=?1, note=?2 WHERE id=?3",
            ended = TrainState::Ended.as_str(),
        ),
        params![now, note, row.id],
    )?;
    let why = format!("{}: {note}", row.name());
    let mut out = Vec::with_capacity(members.len());
    for m in members {
        if let Some(back) = requeue_carried(
            db,
            key,
            &m,
            CarriageExit {
                outcome: "dissolved",
                kind,
                why: &why,
            },
            now,
        )? {
            out.push(back);
        }
    }
    if let Some(slot_no) = row.slot_no {
        event(db, key, slot_no, now, event_kind::TRAIN_ENDED, note)?;
    }
    let ended = train_of_id(db, key, row.id)?
        .ok_or_else(|| Error::internal(format!("train {} vanished during end", row.id)))?;
    Ok((ended, out))
}

/// The train merged: its row says `merged`, which is what a carriage's `landed_sha` hangs off.
pub fn merged_in(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<(), Error> {
    db.conn().execute(
        &format!(
            "UPDATE merge_train SET state='{merged}', ended_ts=?1, updated_ts=?1
             WHERE workspace=?2 AND slot_no=?3 AND state IN {open}",
            merged = TrainState::Merged.as_str(),
            open = TrainState::OPEN_SQL,
        ),
        params![now, key, slot.slot_no],
    )?;
    Ok(())
}

/// Whether `driver` no longer holds a live session: a declared train whose driver is gone never gets its pull request,
/// and what it carries must not wait on it.
pub fn driver_live(db: &Db, key: &str, driver: &str, now: f64) -> Result<bool, Error> {
    Ok(read_session(db, key, driver)?.is_some_and(|s| {
        s.retired_ts.is_none() && s.gone_ts.is_none_or(|g| now - g < GONE_SECONDS)
    }))
}

/// Whether `driver`'s session is retired or has no row: its task closed, so a train it declared never gets its pull
/// request. A session whose home is only gone for now (a crash the supervisor restarts) is not.
pub fn driver_retired(db: &Db, key: &str, driver: &str) -> Result<bool, Error> {
    Ok(read_session(db, key, driver)?.is_none_or(|s| s.retired_ts.is_some()))
}

/// Whether the train is a declaration nothing will finish: `assembling` with no live driver session.
pub fn stale(db: &Db, key: &str, t: &Train, now: f64) -> Result<bool, Error> {
    Ok(t.state == TrainState::Assembling && !driver_live(db, key, &t.driver, now)?)
}
