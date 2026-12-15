//! Merge trains: one pull request (the train) carries several slots that were ready or waiting on the same base. Its
//! session built the train branch from the base with each carried pull request merged on in order, and its own slot
//! holds the train's pull request. The train's slot is an ordinary one (one review of the train diff, one call, one
//! squash merge); `merge_train_member` records the slots it carries, which may have been ordered before their pull
//! requests existed. A carried slot keeps its own state (typically `ready`): it is never called, reviewed apart from the
//! train by nobody, and keeps the verdict it had. When the train merges, overlord marks each carried slot `merged`
//! (`merged-in-train`, remembering the commit) and closes the carried pull request on GitHub with "Merged in #<train>"
//! (`train_pass`). A carried slot taken out ([`drop_carried`]) or left behind when its train's slot is cancelled or its pull request closed
//! ([`dissolve_in`]) is `ready` again on its own head, with its verdict.
//!
//! The train's body names what it carries on a line `Carries #a, #b, #c`; an attach registers each named pull request's
//! slot not already carried (or dropped) by it. Taking one out is `merge_train_drop`, never an edit of the body.

use std::collections::HashMap;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Serialize;

use super::slots::{
    Slot, SlotState, Verdict, counted_verdict, event, newest_slot_of_pr, slot_of_no, slot_of_pr,
};
use crate::store::sessions::{GONE_SECONDS, read_session};

/// One slot a train carries, as its `merge_train_member` row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub repo: String,
    /// The train's row (`merge_train.id`): what a carriage hangs off, whether or not the train has a pull request.
    pub train_id: i64,
    /// The train's pull request, `None` while the train is only declared.
    pub train_pr: Option<i64>,
    pub slot_no: i64,
    /// The carried slot's pull request, absent while only ordered.
    pub pr: Option<i64>,
    pub pos: i64,
    /// The carried pull request's head when the train took it: what the train branch contains of it.
    pub head_sha: String,
}

impl Member {
    /// `#452`: the carried slot.
    pub fn label(&self) -> String {
        format!("#{}", self.slot_no)
    }

    /// `owner/repo#n`: the carried pull request, or `owner/repo (ordered)` while the slot has none.
    pub fn name(&self) -> String {
        match self.pr {
            Some(pr) => format!("{}#{}", self.repo, pr),
            None => format!("{} (ordered)", self.repo),
        }
    }

    /// `owner/repo#n`: the train, or `owner/repo (assembling)` while it has no pull request.
    pub fn train_name(&self) -> String {
        match self.train_pr {
            Some(pr) => format!("{}#{}", self.repo, pr),
            None => format!("{} (assembling)", self.repo),
        }
    }
}

/// `#972, #982, #981`.
pub fn pr_list(prs: &[i64]) -> String {
    prs.iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The pull requests a body's `Carries …` lines name, in order, each once. A line is one when it starts with the word
/// `Carries` (a list marker, bold or quote mark before it is fine), an optional `:`, then only bare `#n` references
/// separated by commas, `and` or `&`: prose that merely starts with "Carries" is no line, and the list ends at the first
/// word that is no reference (so `owner/repo#n`, another repository's, ends it). Lines inside a code fence are skipped.
pub fn parse_carries(body: &str) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    let mut fenced = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let lead = line
            .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '>' | '-' | '*' | '_'));
        let Some(word) = lead.get(..7).filter(|w| w.eq_ignore_ascii_case("carries")) else {
            continue;
        };
        if fenced {
            continue;
        }
        let rest = lead[word.len()..].trim_start_matches([':', '*', '_']);
        if rest.starts_with(|c: char| c.is_alphanumeric()) {
            continue;
        }
        for token in rest.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&')) {
            if token.is_empty() || token.eq_ignore_ascii_case("and") {
                continue;
            }
            let Some(n) = token
                .strip_prefix('#')
                .and_then(|digits| digits.parse::<i64>().ok())
            else {
                break;
            };
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn member_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    Ok(Member {
        repo: row.get(0)?,
        train_pr: row.get(1)?,
        train_id: row.get(2)?,
        slot_no: row.get(3)?,
        pr: row.get(4)?,
        pos: row.get(5)?,
        head_sha: row.get(6)?,
    })
}

/// A member row with its train's pull request resolved, whatever the train is.
const MEMBER_COLUMNS: &str = "m.repo, t.train_pr, m.train_id, m.slot_no, s.pr, m.pos, m.head_sha";
const MEMBER_FROM: &str = "merge_train_member m
    JOIN merge_train t ON t.workspace = m.workspace AND t.id = m.train_id
    LEFT JOIN merge_slot s ON s.workspace = m.workspace AND s.slot_no = m.slot_no";

/// The pull requests train `repo#train_pr` carries now, in the order its branch merged them on.
pub fn carried_prs(db: &Db, key: &str, repo: &str, train_pr: i64) -> Result<Vec<i64>, Error> {
    Ok(members_of(db, key, repo, train_pr)?
        .into_iter()
        .filter_map(|m| m.pr)
        .collect())
}

/// The slots the train `train_id` names carries now, in order: a declared train's too.
pub fn carried_slots_of_train(db: &Db, key: &str, train_id: i64) -> Result<Vec<i64>, Error> {
    Ok(members_of_train(db, key, train_id)?
        .into_iter()
        .map(|m| m.slot_no)
        .collect())
}

/// The active members of train `repo#train_pr`, in order.
pub fn members_of(db: &Db, key: &str, repo: &str, train_pr: i64) -> Result<Vec<Member>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {MEMBER_COLUMNS} FROM {MEMBER_FROM}
         WHERE m.workspace=?1 AND m.repo=lower(?2) AND t.train_pr=?3 AND m.ended_ts IS NULL ORDER BY m.pos"
    ))?;
    let rows = stmt
        .query_map(params![key, repo, train_pr], member_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The active members of the train `train_id` names, in order; a train with no pull request has them too.
pub fn members_of_train(db: &Db, key: &str, train_id: i64) -> Result<Vec<Member>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {MEMBER_COLUMNS} FROM {MEMBER_FROM}
         WHERE m.workspace=?1 AND m.train_id=?2 AND m.ended_ts IS NULL ORDER BY m.pos"
    ))?;
    let rows = stmt
        .query_map(params![key, train_id], member_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Every active member of the workspace's trains, by train then order.
pub fn active_members(db: &Db, key: &str) -> Result<Vec<Member>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {MEMBER_COLUMNS} FROM {MEMBER_FROM}
         WHERE m.workspace=?1 AND m.ended_ts IS NULL ORDER BY m.repo, m.train_id, m.pos"
    ))?;
    let rows = stmt
        .query_map([key], member_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The train slot that carries slot `slot_no` now; `None` for a slot riding no train.
pub fn carried_by_slot(db: &Db, key: &str, slot_no: i64) -> Result<Option<i64>, Error> {
    Ok(carrying_slot(db, key, slot_no)?.map(|t| t.slot_no.unwrap_or(0)))
}

/// The slots riding a train now, on every base of the workspace.
pub fn carrying_slot_rows(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    let mut out = Vec::new();
    for m in active_members(db, key)? {
        if let Some(s) = slot_of_no(db, key, m.slot_no)? {
            out.push(s);
        }
    }
    Ok(out)
}

/// The merged slots whose patch landed with a train: their own pull request may still be open and redundant, so a
/// work ticket that waits on one says it landed instead of waiting on nothing.
pub fn landed_slot_rows(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT s.slot_no FROM merge_train_member m
           JOIN merge_slot s ON s.workspace = m.workspace AND s.slot_no = m.slot_no
          WHERE m.workspace=?1 AND m.landed_sha IS NOT NULL",
    )?;
    let named = stmt
        .query_map([key], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for slot_no in named {
        if let Some(s) = slot_of_no(db, key, slot_no)?.filter(|s| s.state == SlotState::Merged) {
            out.push(s);
        }
    }
    Ok(out)
}

/// The train that carries slot `slot_no` now, a declared one too.
pub fn carrying_slot(db: &Db, key: &str, slot_no: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {TRAIN_COLUMNS_T} FROM merge_train t
                 JOIN merge_train_member m ON m.workspace = t.workspace AND m.train_id = t.id
                 WHERE t.workspace=?1 AND m.slot_no=?2 AND m.ended_ts IS NULL"
            ),
            params![key, slot_no],
            train_row,
        )
        .optional()?)
}

/// The train that carries `repo#pr` now, a declared one too.
pub fn carrying(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Train>, Error> {
    let Some(s) = slot_of_pr(db, key, repo, pr)? else {
        return Ok(None);
    };
    carrying_slot(db, key, s.slot_no)
}

/// The train pull request that carries `repo#pr` now; `None` for a carriage of a declared train, which has none yet.
pub fn carried_by(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<i64>, Error> {
    Ok(carrying(db, key, repo, pr)?.and_then(|t| t.train_pr))
}

/// What landed the carriage of slot `slot_no`: the train's pull request and the commit the train merged as. `None`
/// while the carriage has not landed, so a rewritten squash still says which train's merge carried its patch.
pub fn landed_member(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
) -> Result<Option<(Option<i64>, String, f64)>, Error> {
    let Some(s) = slot_of_pr(db, key, repo, pr)?.or(newest_slot_of_pr(db, key, repo, pr)?) else {
        return Ok(None);
    };
    landed_of_slot(db, key, s.slot_no)
}

/// [`landed_member`] for one slot.
pub fn landed_of_slot(
    db: &Db,
    key: &str,
    slot_no: i64,
) -> Result<Option<(Option<i64>, String, f64)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT t.train_pr, m.landed_sha, m.landed_ts FROM merge_train_member m
             JOIN merge_train t ON t.workspace = m.workspace AND t.id = m.train_id
             WHERE m.workspace=?1 AND m.slot_no=?2 AND m.landed_sha IS NOT NULL
             ORDER BY m.landed_ts DESC LIMIT 1",
            params![key, slot_no],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// How train `train_id` last held slot `slot_no`: `None` when it never took it, else whether the row is still active
/// and the outcome it ended with.
fn row_of_train(
    db: &Db,
    key: &str,
    train_id: i64,
    slot_no: i64,
) -> Result<Option<(bool, Option<String>)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT ended_ts IS NULL, outcome FROM merge_train_member
             WHERE workspace=?1 AND train_id=?2 AND slot_no=?3",
            params![key, train_id, slot_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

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
/// the first slot that cannot be carried: no attached pull request, another base, called, already on another train,
/// the train's own, or reviewed `changes`. Returns the slots newly carried. Runs inside the caller's transaction.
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
/// declared. Refused for a train that ended. Runs inside the caller's transaction.
pub fn register_carried(
    db: &Db,
    key: &str,
    train: &Train,
    carried: &[Slot],
    explicit: bool,
    now: f64,
) -> Result<Vec<Slot>, Error> {
    if !train.state.is_open() {
        return Err(Error::refused(format!(
            "{} is {}: a train is changed only while it is open",
            train.name(),
            train.state.as_str()
        )));
    }
    let mut taken = Vec::new();
    for s in carried {
        if Some(s.slot_no) == train.slot_no {
            return Err(Error::refused(format!(
                "slot {} cannot carry itself: the train's own slot is not on its `Carries` line",
                s.label()
            )));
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
        refuse_uncarriable(db, key, train, s)?;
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
        super::slots::drop_carried_depends(db, key, train_slot, &numbers, now)?;
    }
    Ok(taken)
}

/// Refuse `s` as a carriage of `train`, naming why: carried by another train, no pull request yet unless only
/// ordered, called, not ready, another repository or base, a train itself, or reviewed `changes`.
fn refuse_uncarriable(db: &Db, key: &str, train: &Train, s: &Slot) -> Result<(), Error> {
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
    if !s.repo.eq_ignore_ascii_case(&train.repo) {
        return Err(Error::refused(format!(
            "slot {} is for {}, the train {} is for {}: a train carries slots of its own repository",
            s.label(),
            s.repo,
            train.name(),
            train.repo
        )));
    }
    if s.base != train.base {
        return Err(Error::refused(format!(
            "slot {} targets {}, the train {} targets {}: a train carries one base",
            s.label(),
            s.base,
            train.name(),
            train.base
        )));
    }
    if carries_any(db, key, s.slot_no)? {
        return Err(Error::refused(format!(
            "slot {} is a train itself: a train never carries a train",
            s.label()
        )));
    }
    if counted_verdict(db, key, s)?.is_some_and(|v| v.verdict == Verdict::Changes) {
        return Err(Error::refused(format!(
            "slot {}: its review found changes on {}: its session fixes it before a train carries it",
            s.label(),
            s.head_sha.get(..7).unwrap_or(&s.head_sha)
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

/// End a member row with `outcome`.
pub fn end_member(db: &Db, key: &str, m: &Member, outcome: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_train_member SET ended_ts=?1, outcome=?2
         WHERE workspace=?3 AND train_id=?4 AND slot_no=?5 AND ended_ts IS NULL",
        params![now, outcome, key, m.train_id, m.slot_no],
    )?;
    Ok(())
}

/// A carried slot back in the queue on its own, on the head it had and in the state it was (`ready` once its gate was
/// green, `ordered` or `preparing` before): the row ended with `outcome`, its log says `kind` and `why`. Public because
/// [`drop_carried`] is not its only caller.
pub fn requeue_carried(
    db: &Db,
    key: &str,
    m: &Member,
    outcome: &str,
    kind: &str,
    why: &str,
    now: f64,
) -> Result<Option<Slot>, Error> {
    end_member(db, key, m, outcome, now)?;
    let Some(s) = slot_of_no(db, key, m.slot_no)? else {
        return Ok(None);
    };
    db.conn().execute(
        "UPDATE merge_slot SET note=?1, phase_ts=?2, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
        params![why, now, key, s.slot_no],
    )?;
    event(db, key, s.slot_no, now, kind, why)?;
    Ok(Some(Slot {
        note: Some(why.to_owned()),
        phase_ts: Some(now),
        updated_ts: now,
        ..s
    }))
}

/// A cancelled slot leaves the train that carries it: its carriage ends `cancelled`. Nothing for a slot no train
/// carries. Runs inside the caller's transaction.
pub fn leave_train_in(db: &Db, key: &str, slot_no: i64, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_train_member SET ended_ts=?1, outcome='cancelled'
         WHERE workspace=?2 AND slot_no=?3 AND ended_ts IS NULL",
        params![now, key, slot_no],
    )?;
    Ok(())
}

/// Take slot `slot_no` out of `train`: it is `ready` again on its own head, keeping its verdict. A train with no pull
/// request yet is dropped from the same way. Refused for a slot the train does not carry, and for its only one (end
/// the train instead).
pub fn drop_carried(
    db: &Db,
    key: &str,
    train: &Train,
    slot_no: i64,
    note: &str,
    now: f64,
) -> Result<Slot, Error> {
    db.tx(|_| {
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
        let back = requeue_carried(db, key, m, "dropped", "dropped-from-train", note, now)?;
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
        back.ok_or_else(|| {
            Error::internal(format!(
                "slot #{slot_no} was carried by {} without a slot",
                train.name()
            ))
        })
    })
}

/// A train that ended without merging (its slot cancelled, or its pull request closed): every slot it carried is `ready` again
/// on its own head, and its row says `ended`. Runs inside the caller's transaction; nothing for a slot that carries
/// nothing.
pub fn dissolve_in(db: &Db, key: &str, slot: &Slot, why: &str, now: f64) -> Result<(), Error> {
    let Some(row) = train_of_slot_no(db, key, slot.slot_no)? else {
        return Ok(());
    };
    for m in members_of_train(db, key, row.id)? {
        requeue_carried(
            db,
            key,
            &m,
            "dissolved",
            "train-dissolved",
            &format!("{}: {why}", slot.label()),
            now,
        )?;
    }
    if row.state.is_open() {
        db.conn().execute(
            "UPDATE merge_train SET state='ended', ended_ts=?1, updated_ts=?1 WHERE id=?2",
            params![now, row.id],
        )?;
    }
    Ok(())
}

/// Set the carried slot `slot_no`'s head to what the train branch now holds of it, once the driver merged its new
/// commits in. Works for an ordered slot, whose pull request exists but may not be attached: its slot learns the head.
pub fn set_carried_head(
    db: &Db,
    key: &str,
    train: &Train,
    slot_no: i64,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    db.tx(|_| {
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
        db.conn().execute(
            "UPDATE merge_slot SET head_sha=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
            params![head, now, key, slot_no],
        )?;
        event(db, key, slot_no, now, "carried-head", head)
    })
}

/// The train merged and `m`'s commits went with it: its slot is `merged` (`merged-in-train`, naming the train and the
/// commit it merged as), and its row remembers what landed it (`landed_sha`). Nothing for a slot that is no longer
/// riding it (an earlier pass did it); the landed mapping is written all the same, so a carriage closed later still
/// says which commit carried its patch.
pub fn carried_merged(db: &Db, key: &str, m: &Member, sha: &str, now: f64) -> Result<(), Error> {
    db.tx(|_| {
        db.conn().execute(
            "UPDATE merge_train_member SET landed_sha=?1, landed_ts=?2 WHERE workspace=?3 AND train_id=?4 AND slot_no=?5",
            params![sha, now, key, m.train_id, m.slot_no],
        )?;
        let Some(s) = slot_of_no(db, key, m.slot_no)? else {
            return Ok(());
        };
        if s.state != SlotState::Merged {
            db.conn().execute(
                "UPDATE merge_slot SET state='merged', note=?1, phase_ts=?2, updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4",
                params![
                    format!("merged in {}", m.train_name()),
                    now,
                    key,
                    s.slot_no
                ],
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
            "merged-in-train",
            &format!("{} {sha}", m.train_name()),
        )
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
        let (state, kind) = if merged {
            (SlotState::Merged, "merged-outside")
        } else {
            (SlotState::Cancelled, "closed-outside")
        };
        db.conn().execute(
            "UPDATE merge_slot SET state=?1, note=NULL, phase_ts=?2, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
            params![state.as_str(), now, key, s.slot_no],
        )?;
        event(db, key, s.slot_no, now, kind, &s.head_sha)?;
        crate::store::task_links::settle_slot_link(
            db,
            key,
            s.slot_no,
            if merged {
                overlord_core::github::PrState::Merged
            } else {
                overlord_core::github::PrState::Closed
            },
            now,
        )?;
        Ok(true)
    })
}

/// A carried slot that gained commits the train does not contain, when its train merged: back to `ready` on its new
/// head, its row ended.
pub fn carried_left_behind(
    db: &Db,
    key: &str,
    m: &Member,
    head: &str,
    now: f64,
) -> Result<Option<Slot>, Error> {
    db.tx(|_| {
        let why = format!("{} merged without its commits {head}", m.train_name());
        let back = requeue_carried(db, key, m, "head-moved", "left-behind", &why, now)?;
        if let Some(s) = &back {
            db.conn().execute(
                "UPDATE merge_slot SET head_sha=?1 WHERE workspace=?2 AND slot_no=?3",
                params![head, key, s.slot_no],
            )?;
        }
        Ok(back)
    })
}

/// The pull requests of the workspace merged in a train, by lower-cased `https://github.com/<repo>/pull/<n>`, with the
/// commit their train merged as: closed on GitHub with a comment, they count as merged for whoever waits on them. A
/// carriage's own row says which commit landed its patch; the log is the fallback for a row written before it did.
pub fn merged_in_train_commits(db: &Db, key: &str) -> Result<HashMap<String, String>, Error> {
    let mut out: HashMap<String, String> = HashMap::new();
    let mut landed = db.conn().prepare(
        "SELECT s.repo, s.pr, m.landed_sha FROM merge_train_member m
           JOIN merge_slot s ON s.workspace = m.workspace AND s.slot_no = m.slot_no
          WHERE m.workspace=?1 AND m.landed_sha IS NOT NULL AND s.pr IS NOT NULL",
    )?;
    let rows = landed
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (repo, pr, sha) in rows {
        out.insert(
            format!("https://github.com/{repo}/pull/{pr}").to_lowercase(),
            sha,
        );
    }
    let mut stmt = db.conn().prepare(
        "SELECT s.repo, s.pr, e.detail FROM merge_event e
           JOIN merge_slot s ON s.workspace = e.workspace AND s.slot_no = e.slot_no
          WHERE e.workspace=?1 AND e.kind='merged-in-train' AND s.pr IS NOT NULL",
    )?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (repo, pr, detail) in rows {
        let Some(sha) = detail.split_whitespace().last() else {
            continue;
        };
        out.insert(
            format!("https://github.com/{repo}/pull/{pr}").to_lowercase(),
            sha.to_owned(),
        );
    }
    Ok(out)
}

/// `merge_train.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TrainState {
    /// Declared by its driver, no pull request yet: what it carries is recorded and visible, and none of it is called
    /// until the train's own slot is attached and ready.
    Assembling,
    /// Its pull request exists: an ordinary slot, one call merges everything it carries.
    Live,
    /// Its pull request merged; what it carried settles against the commit it merged as.
    Merged,
    /// Ended without merging: what it carried is `ready` again on its own head.
    Ended,
}

impl TrainState {
    pub const fn as_str(self) -> &'static str {
        match self {
            TrainState::Assembling => "assembling",
            TrainState::Live => "live",
            TrainState::Merged => "merged",
            TrainState::Ended => "ended",
        }
    }

    fn parse(text: &str) -> Option<TrainState> {
        [
            TrainState::Assembling,
            TrainState::Live,
            TrainState::Merged,
            TrainState::Ended,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
    }

    /// Still a train a verb may change: declared, or holding its own slot.
    pub const fn is_open(self) -> bool {
        matches!(self, TrainState::Assembling | TrainState::Live)
    }
}

/// One `merge_train` row: a merge train, from the moment its driver declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct Train {
    pub id: i64,
    pub workspace: String,
    pub repo: String,
    pub base: String,
    /// The session that declared it and builds the train branch.
    pub driver: String,
    pub state: TrainState,
    /// Its pull request, `None` until the driver attaches it to its slot.
    pub train_pr: Option<i64>,
    /// Its own slot, once the driver ordered one.
    pub slot_no: Option<i64>,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub ended_ts: Option<f64>,
    pub note: Option<String>,
}

impl Train {
    /// `owner/repo#n`: the train, or `owner/repo (assembling)` while it has no pull request.
    pub fn name(&self) -> String {
        match self.train_pr {
            Some(pr) => format!("{}#{}", self.repo, pr),
            None => format!("{} (assembling)", self.repo),
        }
    }

    /// `#20` for a train that has its pull request, `(assembling)` for one that does not: how a carriage's note and
    /// the panel say which train it rides.
    pub fn label(&self) -> String {
        match self.train_pr {
            Some(pr) => format!("#{pr}"),
            None => "(assembling)".to_owned(),
        }
    }

    /// The train as a slot, for its notices: the driver's slot while it has none (a declared train is told through
    /// the driver's name alone).
    pub fn driver_slot(&self) -> Slot {
        Slot {
            workspace: self.workspace.clone(),
            slot_no: self.slot_no.unwrap_or(0),
            repo: self.repo.clone(),
            base: self.base.clone(),
            slug: String::new(),
            session: self.driver.clone(),
            pr: self.train_pr,
            head_sha: String::new(),
            state: match self.state {
                TrainState::Assembling => SlotState::Ordered,
                TrainState::Live => SlotState::Preparing,
                TrainState::Merged => SlotState::Merged,
                TrainState::Ended => SlotState::Cancelled,
            },
            areas: Vec::new(),
            size: super::slots::Size::Medium,
            eta_minutes: None,
            depends: Vec::new(),
            note: self.note.clone(),
            reviewer: None,
            called_ts: None,
            expires_ts: None,
            phase_ts: None,
            ordered_ts: self.created_ts,
            updated_ts: self.updated_ts,
            async_review: false,
            default_base: String::new(),
            async_settled_ts: None,
        }
    }
}

const TRAIN_COLUMNS: &str = "id, workspace, repo, base, driver, state, train_pr, slot_no, created_ts, updated_ts, \
                             ended_ts, note";
const TRAIN_COLUMNS_T: &str = "t.id, t.workspace, t.repo, t.base, t.driver, t.state, t.train_pr, t.slot_no, \
                               t.created_ts, t.updated_ts, t.ended_ts, t.note";

fn train_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Train> {
    let state: String = r.get(5)?;
    let state = TrainState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            5,
            rusqlite::types::Type::Text,
            format!("unknown merge_train.state: {state}").into(),
        )
    })?;
    Ok(Train {
        id: r.get(0)?,
        workspace: r.get(1)?,
        repo: r.get(2)?,
        base: r.get(3)?,
        driver: r.get(4)?,
        state,
        train_pr: r.get(6)?,
        slot_no: r.get(7)?,
        created_ts: r.get(8)?,
        updated_ts: r.get(9)?,
        ended_ts: r.get(10)?,
        note: r.get(11)?,
    })
}

/// The train `id` names.
pub fn train_of_id(db: &Db, key: &str, id: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {TRAIN_COLUMNS} FROM merge_train WHERE workspace=?1 AND id=?2"),
            params![key, id],
            train_row,
        )
        .optional()?)
}

/// The train pull request `repo#pr` is the train of.
pub fn train_of_pr(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {TRAIN_COLUMNS} FROM merge_train
                 WHERE workspace=?1 AND repo=lower(?2) AND train_pr=?3"
            ),
            params![key, repo, pr],
            train_row,
        )
        .optional()?)
}

/// The train whose own slot is `slot_no`.
pub fn train_of_slot_no(db: &Db, key: &str, slot_no: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {TRAIN_COLUMNS} FROM merge_train WHERE workspace=?1 AND slot_no=?2"),
            params![key, slot_no],
            train_row,
        )
        .optional()?)
}

/// The trains still open (declared or holding their pull request), oldest first.
pub fn open_trains_of(db: &Db, key: &str) -> Result<Vec<Train>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {TRAIN_COLUMNS} FROM merge_train
         WHERE workspace=?1 AND state IN ('assembling','live') ORDER BY id"
    ))?;
    let rows = stmt
        .query_map([key], train_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The train `driver` declared and has not ended on `repo`'s `base`: what a declaration refuses to double.
pub fn assembling_of(
    db: &Db,
    key: &str,
    repo: &str,
    base: &str,
    driver: &str,
) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {TRAIN_COLUMNS} FROM merge_train
                 WHERE workspace=?1 AND repo=lower(?2) AND base=?3 AND driver=?4 AND state='assembling'"
            ),
            params![key, repo, base, driver],
            train_row,
        )
        .optional()?)
}

/// Whether slot `slot_no` is a train carrying something: a slot whose pull request carries another is a train, never a
/// carriage.
fn carries_any(db: &Db, key: &str, slot_no: i64) -> Result<bool, Error> {
    let Some(row) = train_of_slot_no(db, key, slot_no)? else {
        return Ok(false);
    };
    Ok(!members_of_train(db, key, row.id)?.is_empty())
}

/// Write and return the train row of slot `slot`: the one recorded (reopened, or re-pointed to `slot`), else a new one
/// (`live`), when its pull request is a train. A train already recorded,
/// carrying anything, keeps its rows and its `landed_sha`s. Runs inside the caller's transaction. A declared train of
/// the session that owns the slot adopts it and becomes `live`; that is [`attach_in`]'s job, so this only makes one.
pub fn ensure_train_of_slot(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<Train, Error> {
    // The slot's own train, else the train of its pull request: a pull request that comes back on a new slot (the
    // old one cancelled, or closed and reopened) is the same train, and `merge_train_pr` allows one row per pull request.
    let found = match train_of_slot_no(db, key, slot.slot_no)? {
        Some(row) => Some(row),
        None => match slot.pr {
            Some(pr) => train_of_pr(db, key, &slot.repo, pr)?,
            None => None,
        },
    };
    if let Some(row) = found {
        // A cancelled or closed train attached again is the same pull request's train again.
        if row.state == TrainState::Ended || row.slot_no != Some(slot.slot_no) {
            let state = if row.state == TrainState::Ended {
                TrainState::Live.as_str()
            } else {
                row.state.as_str()
            };
            db.conn().execute(
                "UPDATE merge_train SET state=?1, slot_no=?2, ended_ts=CASE WHEN ?1='live' THEN NULL ELSE ended_ts END,
                        updated_ts=?3 WHERE id=?4",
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
        "INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, slot_no, created_ts, updated_ts)
         VALUES (?1,lower(?2),?3,?4,'live',?5,?6,?7,?7)",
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

/// [`ensure_train_of_slot`] in its own transaction: a pull request becomes a train the moment something is put on it.
pub fn ensure_train_for_slot(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<Train, Error> {
    db.tx(|_| ensure_train_of_slot(db, key, slot, now))
}

/// The name `cli/merge.rs` calls [`ensure_train_for_slot`] by, until that file is free to edit.
pub use ensure_train_for_slot as train_for_slot;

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
    let declared = assembling_of(db, key, repo, base, session)?;
    let adopted = db.conn().execute(
        "UPDATE merge_train SET state='live', train_pr=?1, slot_no=?2, updated_ts=?3
         WHERE workspace=?4 AND repo=lower(?5) AND base=?6 AND driver=?7 AND state='assembling'",
        params![pr, slot_no, now, key, repo, base, session],
    )?;
    if adopted > 0 {
        if let Some(train) = declared {
            let carried: Vec<i64> = members_of_train(db, key, train.id)?
                .iter()
                .map(|m| m.slot_no)
                .collect();
            super::slots::drop_carried_depends(db, key, slot_no, &carried, now)?;
        }
        return Ok(true);
    }
    // A train of this pull request on an earlier slot (cancelled and re-ordered, closed and reopened) moves to the new
    // slot and runs again; `merge_train_pr` allows one row per pull request.
    if let Some(row) = train_of_pr(db, key, repo, pr)?.filter(|r| r.slot_no != Some(slot_no)) {
        db.conn().execute(
            "UPDATE merge_train SET state='live', slot_no=?1, ended_ts=NULL, updated_ts=?2 WHERE id=?3",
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
/// (its pending link's or its pull request's, the branch brief rule `merge-train` builds on; the lowest number if
/// several are), else the only one. The set counts the ticket's slots whether moved yet or not, so the answer never
/// depends on the order a ticket's slots move in.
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
/// name no session holds. What they carry is ready again on its own head ([`end_train`]). Must run inside the caller's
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
        .prepare(
            "SELECT o.id FROM merge_train o
              WHERE o.workspace=?1 AND o.driver=?2 AND o.state='assembling'
                AND EXISTS (SELECT 1 FROM merge_train n
                             WHERE n.workspace=o.workspace AND n.repo=o.repo AND n.base=o.base AND n.driver=?3
                               AND n.state='assembling')
              ORDER BY o.id",
        )?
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
        "UPDATE merge_train SET driver=?1, updated_ts=?4 WHERE workspace=?2 AND driver=?3
           AND state IN ('assembling','live')",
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
    pub base: &'a str,
    pub driver: &'a str,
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
        base,
        driver,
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
            "INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, created_ts, updated_ts, note)
             VALUES (?1,lower(?2),?3,?4,'assembling',NULL,?5,?5,?6)",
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
        let mut out = Vec::new();
        for m in members_of_train(db, key, row.id)? {
            let why = format!("{}: {note}", row.name());
            if let Some(back) = requeue_carried(db, key, &m, "dissolved", "train-ended", &why, now)?
            {
                out.push(back);
            }
        }
        db.conn().execute(
            "UPDATE merge_train SET state='ended', ended_ts=?1, updated_ts=?1, note=?2 WHERE id=?3",
            params![now, note, row.id],
        )?;
        let ended = train_of_id(db, key, id)?.unwrap_or(row);
        if let Some(slot_no) = ended.slot_no {
            event(db, key, slot_no, now, "train-ended", note)?;
        }
        Ok((ended, out))
    })
}

/// The train merged: its row says `merged`, which is what a carriage's `landed_sha` hangs off.
pub fn merged_in(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_train SET state='merged', ended_ts=?1, updated_ts=?1
         WHERE workspace=?2 AND slot_no=?3 AND state IN ('assembling','live')",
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

/// One train as `merge train declare|add|end` and the panel's `status.merge_trains` show it: its base and driver, its
/// state, its pull request while it has one, what it carries, whether its driver is gone (a declaration nothing will
/// finish) and, in one line, what it waits for.
pub fn train_view(db: &Db, key: &str, t: &Train, now: f64) -> Result<TrainView, Error> {
    let carries = carried_slots_of_train(db, key, t.id)?;
    let stale = stale(db, key, t, now)?;
    let waiting = match t.state {
        TrainState::Assembling if stale => format!(
            "its driver {} is gone: `merge_train_end` it (`id` {}), and what it carries goes back to the queue",
            t.driver, t.id
        ),
        TrainState::Assembling => format!("the train's pull request from {}", t.driver),
        TrainState::Live => "its own slot: review, then the orchestrator's call".to_owned(),
        TrainState::Merged => "nothing: merged".to_owned(),
        TrainState::Ended => "nothing: ended".to_owned(),
    };
    Ok(TrainView {
        id: t.id,
        repo: t.repo.clone(),
        base: t.base.clone(),
        driver: t.driver.clone(),
        state: t.state,
        pr: t.train_pr,
        slot: t.slot_no,
        carries,
        created: overlord_core::state::iso(Some(t.created_ts)),
        note: t.note.clone(),
        stale,
        waiting,
    })
}

/// One train as [`train_view`] reads it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct TrainView {
    pub id: i64,
    pub repo: String,
    pub base: String,
    /// The session that declared it and builds the train branch.
    pub driver: String,
    pub state: TrainState,
    /// Its pull request, once attached.
    #[schema(required = true)]
    pub pr: Option<i64>,
    /// Its own slot, once ordered.
    #[schema(required = true)]
    pub slot: Option<i64>,
    /// The slots it carries.
    pub carries: Vec<i64>,
    #[schema(required = true)]
    pub created: Option<String>,
    #[schema(required = true)]
    pub note: Option<String>,
    /// Whether its driver is gone: a declaration nothing will finish.
    pub stale: bool,
    /// What it waits for, in one line.
    pub waiting: String,
}

/// [`set_carried_head`] for the train whose slot `train` is: refused unless that slot is still a train to change.
pub fn refresh_head(
    db: &Db,
    key: &str,
    train: &Slot,
    slot_no: i64,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    current_slot(db, key, train)?;
    let row = ensure_train_of_slot(db, key, train, now)?;
    set_carried_head(db, key, &row, slot_no, head, now)
}
