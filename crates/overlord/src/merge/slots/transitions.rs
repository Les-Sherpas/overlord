//! The state changes a slot goes through besides its call: order, attach, refresh, cancel, revoke, waive, extend.

use super::dependencies::{Dependencies, cycle_label};
use super::rows::{
    HOLDER_MOVED, Size, Slot, SlotState, event, event_kind, json_list, live_slots, slot_of_no,
    slot_of_pr, slots_where,
};
use super::settle::{completes_head, outside_settlement};
use crate::config::stored::{TICKET_TTL_MINUTES, TICKET_TTL_SETTING};
use crate::store::stored::stored_int;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

/// The minutes a call lasts when the orchestrator names none (`merge.ticket-ttl-minutes`).
pub fn ttl_minutes(db: &Db, key: &str) -> Result<i64, Error> {
    stored_int(db, key, TICKET_TTL_SETTING, TICKET_TTL_MINUTES)
}

/// When called `slot`'s deadline lands if a land step restarts it at `now`: the TTL its call or last extension named,
/// else (a slot called before that was recorded) the workspace's.
pub fn restarted_deadline(db: &Db, slot: &Slot, now: f64) -> Result<f64, Error> {
    let ttl = match slot.call_ttl_minutes {
        Some(ttl) => ttl,
        None => ttl_minutes(db, &slot.workspace)?,
    };
    Ok(now + minutes_to_seconds(ttl)?)
}

/// A call's TTL of `minutes` in seconds, refused past `i32`: the orchestrator named it, and is told it is too long. The
/// ladder's window converts every stored value instead (`merge::ladder`).
pub(crate) fn minutes_to_seconds(minutes: i64) -> Result<f64, Error> {
    i32::try_from(minutes)
        .map(|m| f64::from(m) * 60.0)
        .map_err(|_| Error::refused(format!("{minutes} minutes is too long a call")))
}

/// What `merge order` records: the repository and the base it is expected to merge into, the work ticket, the head
/// branch its pull request will have, and what the plan reads about the coming pull request.
#[derive(Debug, Clone, Copy)]
pub struct NewOrder<'a> {
    pub repo: &'a str,
    pub repo_id: Option<i64>,
    pub base: &'a str,
    /// The repository's default branch, read at the order.
    pub default_base: &'a str,
    pub slug: &'a str,
    pub session: &'a str,
    /// The head branch its pull request will have: the slot's pending link (`store::task_links`), by which the slots
    /// pass attaches the pull request once it opens (`merge::attach::attach_found`).
    pub branch: &'a str,
    pub areas: &'a [String],
    pub size: Size,
    pub eta_minutes: Option<i64>,
    pub depends: &'a [i64],
    pub note: Option<&'a str>,
}

/// Refused for a `depends` entry a live merge train carries: that slot lands with the train, so the dependency resolves
/// only when the train merges, and the slot is ordered without it (it is called once the train landed).
fn no_carried_depends(
    db: &Db,
    key: &str,
    slot: Option<&Slot>,
    depends: &[i64],
) -> Result<(), Error> {
    for dep in depends {
        let Some(train) = crate::merge::train::carrying_slot(db, key, *dep)? else {
            continue;
        };
        let who = slot.map_or_else(
            || String::from("--depends names"),
            |s| format!("slot {} depends on", s.label()),
        );
        return Err(Error::refused(format!(
            "{who} slot #{dep}, which rides the merge train `{}`: it lands when the train merges, so name \
             the dependency only once the train merged (a slot ordered now without it is called then)",
            train.name()
        )));
    }
    Ok(())
}

/// Order a slot: a row `ordered` with the next id of the workspace, and its `ordered` event. Refused for a `depends`
/// entry that names no slot of the workspace, or the slot's own (not yet assigned) id.
pub fn order(db: &Db, key: &str, o: &NewOrder<'_>, now: f64) -> Result<Slot, Error> {
    db.tx(|_| {
        for dep in o.depends {
            if slot_of_no(db, key, *dep)?.is_none() {
                return Err(Error::refused(format!(
                    "--depends names slot #{dep}, which this workspace has no slot for"
                )));
            }
        }
        no_carried_depends(db, key, None, o.depends)?;
        let last: i64 = db.conn().query_row(
            "SELECT COALESCE((SELECT last_no FROM merge_slot_numbers WHERE workspace=?1), 0)",
            [key],
            |r| r.get(0),
        )?;
        let next = last.checked_add(1).ok_or_else(|| {
            Error::refused("this workspace has no merge slot numbers left")
        })?;
        db.conn().execute(
             "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, areas, size,
                                     eta_minutes, depends, note, ordered_ts, updated_ts, phase_ts, default_base)
             VALUES (?1,?2,lower(?3),?4,?5,?6,NULL,'',?14,?7,?8,?9,?10,?11,?12,?12,?12,?13)",
            params![
                key,
                next,
                o.repo,
                o.base,
                o.slug,
                o.session,
                json_list(o.areas),
                o.size.as_str(),
                o.eta_minutes,
                json_list(o.depends),
                o.note,
                now,
                o.default_base,
                SlotState::Ordered.as_str()
            ],
        )?;
        event(db, key, next, now, event_kind::ORDERED, &o.head_detail())?;
        crate::store::task_links::insert_pending(db, key, o.slug, o.repo, o.repo_id, o.base, o.branch, next, now)?;
        slot_of_no(db, key, next)?.ok_or_else(|| {
            Error::internal(format!("slot #{next}: the row just written is gone"))
        })
    })
}

impl NewOrder<'_> {
    /// What the `ordered` event's detail says: the base, as there is no pull request yet.
    fn head_detail(&self) -> String {
        self.base.to_owned()
    }
}

pub(crate) fn live_or_refused(db: &Db, key: &str, slot_no: i64) -> Result<Slot, Error> {
    match slot_of_no(db, key, slot_no)? {
        Some(s) if s.state.is_open() => Ok(s),
        Some(s) => Err(Error::refused(format!(
            "slot {} is {}: no live slot to change",
            s.label(),
            s.state.as_str()
        ))),
        None => Err(Error::refused(format!(
            "no slot #{slot_no} in this workspace"
        ))),
    }
}

/// Write `slot`'s `state` and `note`, its phase starting at `now`, and answer the slot as it now is. No event: the
/// caller logs the one its transition is.
pub(crate) fn set_state(
    db: &Db,
    slot: &Slot,
    state: SlotState,
    note: Option<&str>,
    now: f64,
) -> Result<Slot, Error> {
    db.conn().execute(
        "UPDATE merge_slot SET state=?1, note=?2, phase_ts=?3, updated_ts=?3 WHERE workspace=?4 AND slot_no=?5",
        params![state.as_str(), note, now, slot.workspace, slot.slot_no],
    )?;
    Ok(Slot {
        state,
        note: note.map(str::to_owned),
        updated_ts: now,
        ..slot.clone()
    })
}

/// Settle `slot` as its pull request merged (`merged`) or closed outside any call, as [`super::settle`] does, with no
/// check that the row is still the one `slot` read: for a caller that read it inside its own transaction (a carried
/// slot whose train had not merged yet). Its event is logged and its task link settled.
pub(crate) fn settle_outside_in(
    db: &Db,
    key: &str,
    slot: &Slot,
    merged: bool,
    now: f64,
) -> Result<(), Error> {
    let (state, kind, link) = outside_settlement(merged);
    set_state(db, slot, state, None, now)?;
    event(db, key, slot.slot_no, now, kind, &slot.head_sha)?;
    crate::store::task_links::settle_slot_link(db, key, slot.slot_no, link, now)
}

/// A `merge_slot` column a refresh or a waive sets on its own.
#[derive(Debug, Clone, Copy)]
enum Column {
    HeadSha,
    Areas,
    Size,
    EtaMinutes,
    Depends,
    Note,
    Hold,
}

impl Column {
    const fn name(self) -> &'static str {
        match self {
            Column::HeadSha => "head_sha",
            Column::Areas => "areas",
            Column::Size => "size",
            Column::EtaMinutes => "eta_minutes",
            Column::Depends => "depends",
            Column::Note => "note",
            Column::Hold => "hold_reason",
        }
    }
}

/// Set one column of slot `slot_no` to `value`, and its `updated_ts` to `now`; nothing else of the row changes.
fn set_column(
    db: &Db,
    key: &str,
    slot_no: i64,
    column: Column,
    value: &dyn rusqlite::ToSql,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        &format!(
            "UPDATE merge_slot SET {}=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
            column.name()
        ),
        params![value, now, key, slot_no],
    )?;
    Ok(())
}

/// Set slot `slot_no`'s head to `head`, its state untouched: the same commit named in full, or the
/// head a merge train's branch holds of a carried slot. No event.
pub(crate) fn set_head(
    db: &Db,
    key: &str,
    slot_no: i64,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    set_column(db, key, slot_no, Column::HeadSha, &head, now)
}

/// A new commit on slot `s`'s pull request: the slot is `preparing` again on `head`, its note dropped; the new head
/// needs its own self-review.
pub(crate) fn move_head(db: &Db, key: &str, s: &Slot, head: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET head_sha=?1, state=?5, note=NULL, phase_ts=?2, \
         updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
        params![head, now, key, s.slot_no, SlotState::Preparing.as_str()],
    )?;
    event(db, key, s.slot_no, now, event_kind::HEAD_MOVED, head)
}

/// A live slot that followed its work ticket to another session ([`move_live_slots`]): who held it before, and the
/// merge trains whose driver it took along.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedSlot {
    pub from: String,
    pub slot: Slot,
    pub trains: Vec<i64>,
}

/// Give `slug`'s live slots (ordered … expired) to `session`, the ticket's new holder, each logging [`HOLDER_MOVED`]: a
/// slot's session is who updates it and marks it ready, and whom its notices reach. A called slot goes on landing:
/// overlord lands it whoever holds it. The trains the old session drove for a moved slot follow it
/// ([`crate::merge::train::move_driver_in`]). Merged and cancelled slots keep the session that held them. Joins the caller's
/// transaction.
pub fn move_live_slots(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    now: f64,
) -> Result<Vec<MovedSlot>, Error> {
    db.atomically(|| {
        let held = slots_where(
            db,
            &format!(
                "workspace=?1 AND slug=?2 AND session<>?3 AND state IN {}",
                SlotState::LIVE_SQL
            ),
            &[&key, &slug, &session],
        )?;
        let mut moved = Vec::with_capacity(held.len());
        for s in held {
            db.conn().execute(
                "UPDATE merge_slot SET session=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![session, now, key, s.slot_no],
            )?;
            let from = if s.session.is_empty() {
                "nobody"
            } else {
                s.session.as_str()
            };
            event(
                db,
                key,
                s.slot_no,
                now,
                HOLDER_MOVED,
                &format!("from {from} to {session}"),
            )?;
            let slot = live_or_refused(db, key, s.slot_no)?;
            let trains = crate::merge::train::move_driver_in(db, key, &s.session, &slot, now)?;
            moved.push(MovedSlot {
                from: s.session,
                slot,
                trains,
            });
        }
        Ok(moved)
    })
}

/// Attach pull request `read.pr` of `read.repo` to a slot: its base and head (`read.sha`) read off GitHub, the slot
/// `preparing`. Refused for a slot that is called (merge it or wait), merged, cancelled, or one that already holds
/// another pull request. Joins the caller's transaction.
pub fn attach(
    db: &Db,
    key: &str,
    slot_no: i64,
    read: &crate::merge::facts::HeadOf<'_>,
    now: f64,
) -> Result<Slot, Error> {
    let &crate::merge::facts::HeadOf {
        repo,
        pr,
        base,
        sha: head,
    } = read;
    db.atomically(|| {
        let s = live_or_refused(db, key, slot_no)?;
        if !crate::sha::is_sha40(head) {
            return Err(Error::refused(format!(
                "{repo}#{pr}: GitHub gave {head:?} as its head, no full commit sha: attach it again once GitHub shows \
                 the head your push landed"
            )));
        }
        if let Some(held) = s.pr.filter(|n| *n != pr) {
            return Err(Error::refused(format!(
                "slot {} already holds {}#{held}: `merge_cancel` it to order a slot for another pull request",
                s.label(),
                s.repo
            )));
        }
        if s.state == SlotState::Called {
            return Err(Error::refused(format!(
                "slot {} is called: merge it, or have the orchestrator revoke the call before changing its pull request",
                s.label()
            )));
        }
        if !s.repo.eq_ignore_ascii_case(repo) {
            return Err(Error::refused(format!(
                "slot {} is for {}, not {repo}: order a slot for that repository",
                s.label(),
                s.repo
            )));
        }
        if let Some(other) = slot_of_pr(db, key, repo, pr)?.filter(|o| o.slot_no != slot_no) {
            return Err(Error::refused(format!(
                "{repo}#{pr} already rides slot {} ({}): a pull request has one slot",
                other.label(),
                other.session
            )));
        }
        db.conn().execute(
            "UPDATE merge_slot SET pr=?1, head_sha=?2, base=?6, state=?7, note=NULL, phase_ts=?3, updated_ts=?3,
                    called_ts=NULL, expires_ts=NULL
             WHERE workspace=?4 AND slot_no=?5",
            params![
                pr,
                head,
                now,
                key,
                slot_no,
                base,
                SlotState::Preparing.as_str()
            ],
        )?;
        event(
            db,
            key,
            slot_no,
            now,
            event_kind::ATTACHED,
            &format!("{}#{pr} {head}", s.repo),
        )?;
        crate::store::task_links::drop_pending(db, key, slot_no)?;
        slot_of_no(db, key, slot_no)?.ok_or_else(|| {
            Error::internal(format!("slot #{slot_no}: the row just attached is gone"))
        })
    })
}

/// What `merge update` changes: the head it read off GitHub, the edits the plan reads, and whether its gate and CI are
/// green and its head self-reviewed.
#[derive(Debug, Clone, Default)]
pub struct Update {
    pub head: Option<String>,
    pub ready: bool,
    pub areas: Option<Vec<String>>,
    pub size: Option<Size>,
    pub eta_minutes: Option<i64>,
    pub depends: Option<Vec<i64>>,
    pub note: Option<String>,
    /// The reason the session marks the slot ready although checks on its head are red (`ready_gate::not_ready`), and
    /// their names: logged as a `ci-override` event when `ready` takes effect, and recorded as the checks it covers.
    pub ci_override: Option<(String, Vec<String>)>,
    /// The head passed the ready gate with no check because its repository runs no CI (`ready_gate::NO_CI`): logged as
    /// a `no-ci` event when `ready` takes effect.
    pub no_ci: bool,
    /// Hold the slot back, or release it.
    pub hold: Option<HoldEdit>,
}

/// What `merge update` does to a slot's hold ([`Slot::hold`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldEdit {
    /// Hold it, for this reason: a ready slot goes back to `preparing`, and nothing marks it ready until released.
    Hold(String),
    /// Release the hold: overlordd marks it ready again once its gate passes ([`crate::merge::auto_ready`]).
    Release,
}

/// Refresh a slot: a new attached head (which sends it back to `preparing`, a landing one included), the edits the plan
/// reads, its hold, and `ready` when the gate is green. `ready` is refused unless the head it lands on holds a
/// review that left no finding open ([`super::self_review_refusal`]); the caller checked its CI
/// (`crate::merge::ready_gate`). A `ready` on an expired slot requeues it, keeping its age and place; a `ready` on a held
/// slot is refused. A called slot refuses every change but a new head, which ends its land; a terminal one refuses all.
/// Joins the caller's transaction.
pub fn refresh(db: &Db, key: &str, slot_no: i64, u: &Update, now: f64) -> Result<Slot, Error> {
    db.atomically(|| refresh_in(db, key, slot_no, u, now))
}

impl Update {
    /// A different commit, not the current head spelled in full. Even a ready or called slot goes back to preparing.
    pub(crate) fn moves_head(&self, slot: &Slot) -> bool {
        self.head
            .as_deref()
            .is_some_and(|h| h != slot.head_sha && !completes_head(&slot.head_sha, h))
    }
}

/// overlordd's own `ready` on slot `slot_no` ([`crate::merge::auto_ready`], after its gate passed on `head`): the same
/// [`refresh`] a session's `ready` runs (`no_ci`: the gate passed a checkless head because its repository runs no CI),
/// then a [`event_kind::READY_AUTO`] event. `None`, nothing written, when the slot
/// is no longer `preparing` on `head` with a pull request, or is held: its row changed since the gate read it.
pub fn auto_ready(
    db: &Db,
    key: &str,
    slot_no: i64,
    head: &str,
    no_ci: bool,
    now: f64,
) -> Result<Option<Slot>, Error> {
    db.tx(|_| {
        let Some(s) = slot_of_no(db, key, slot_no)? else {
            return Ok(None);
        };
        if s.state != SlotState::Preparing
            || s.pr.is_none()
            || s.hold.is_some()
            || s.head_sha != head
            || crate::merge::train::hold_blocker(db, &s)?.is_some()
        {
            return Ok(None);
        }
        let ready = Update {
            ready: true,
            no_ci,
            ..Update::default()
        };
        let s = refresh_in(db, key, slot_no, &ready, now)?;
        event(db, key, slot_no, now, event_kind::READY_AUTO, head)?;
        Ok(Some(s))
    })
}

/// Hold slot `s` back for `reason`, or release it, logging [`event_kind::HELD`] or [`event_kind::RELEASED`]. A ready
/// slot held goes back to `preparing`, its note the hold; releasing a slot that is not held is refused.
fn apply_hold(db: &Db, key: &str, s: &Slot, edit: &HoldEdit, now: f64) -> Result<(), Error> {
    match edit {
        HoldEdit::Hold(reason) => {
            set_column(db, key, s.slot_no, Column::Hold, reason, now)?;
            if s.state == SlotState::Ready {
                let note = format!("held by its session: {reason}");
                set_state(db, s, SlotState::Preparing, Some(&note), now)?;
            }
            crate::merge::train::member_held_in(db, s, reason, now)?;
            event(db, key, s.slot_no, now, event_kind::HELD, reason)
        }
        HoldEdit::Release => {
            if s.hold.is_none() {
                return Err(Error::refused(format!(
                    "slot {} is not held: nothing to release",
                    s.label()
                )));
            }
            set_column(db, key, s.slot_no, Column::Hold, &None::<String>, now)?;
            event(db, key, s.slot_no, now, event_kind::RELEASED, "")
        }
    }
}

fn validate_dependency_edit(db: &Db, key: &str, s: &Slot, u: &Update) -> Result<(), Error> {
    let reactivated = s.state == SlotState::Called && u.moves_head(s);
    let mut added = Vec::new();
    if let Some(depends) = &u.depends {
        for &dep in depends.iter().filter(|dep| !s.depends.contains(dep)) {
            if dep == s.slot_no {
                return Err(dependency_loop(s, &[dep, dep]));
            }
            let target = slot_of_no(db, key, dep)?.ok_or_else(|| {
                Error::refused(format!(
                    "--depends names slot #{dep}, which this workspace has no slot for"
                ))
            })?;
            no_carried_depends(db, key, Some(s), &[dep])?;
            if !reactivated && target.state.is_open() {
                added.push(dep);
            }
        }
    }
    let first: &[i64] = if reactivated {
        u.depends.as_deref().unwrap_or(&s.depends)
    } else if s.state == SlotState::Called {
        &[]
    } else {
        &added
    };
    if first.is_empty() || crate::merge::train::carrying_slot(db, key, s.slot_no)?.is_some() {
        return Ok(());
    }
    let live = live_slots(db, key)?;
    if let Some(path) = Dependencies::new(db, key, &live).cycle(s.slot_no, first)? {
        return Err(dependency_loop(s, &path));
    }
    Ok(())
}

fn dependency_loop(s: &Slot, path: &[i64]) -> Error {
    Error::refused(format!(
        "slot {}: merge slot dependencies would loop: {}",
        s.label(),
        cycle_label(path)
    ))
}

fn refresh_in(db: &Db, key: &str, slot_no: i64, u: &Update, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, slot_no)?;
    if s.state == SlotState::Called && u.head.as_deref().is_none_or(|h| h == s.head_sha) {
        if u.ready {
            refuse_held_train_readiness(db, &s)?;
            return Ok(s);
        }
        return Err(Error::refused(format!(
            "slot {} is called: overlord is landing it. Change nothing; a push of a fix to its branch (then \
                 `merge_update` with the new `head`) sends it back to preparing",
            s.label()
        )));
    }
    let head_change = u.head.as_deref().filter(|&head| head != s.head_sha);
    if let Some(head) = head_change {
        if s.pr.is_none() {
            return Err(Error::refused(format!(
                "slot {} holds no pull request yet: `merge_attach` it before naming its head",
                s.label()
            )));
        }
        if !crate::sha::is_sha40(head) {
            return Err(Error::refused(format!(
                "slot {}: a head is the full 40-hex commit sha the pull request has, not {head:?}",
                s.label()
            )));
        }
    }
    validate_dependency_edit(db, key, &s, u)?;
    if let Some(head) = head_change {
        if completes_head(&s.head_sha, head) {
            set_head(db, key, slot_no, head, now)?;
            event(db, key, slot_no, now, event_kind::HEAD_COMPLETED, head)?;
        } else {
            move_head(db, key, &s, head, now)?;
        }
    }
    if let Some(areas) = u.areas.as_deref() {
        set_column(db, key, slot_no, Column::Areas, &json_list(areas), now)?;
    }
    if let Some(size) = u.size {
        set_column(db, key, slot_no, Column::Size, &size.as_str(), now)?;
    }
    if u.eta_minutes.is_some() {
        set_column(db, key, slot_no, Column::EtaMinutes, &u.eta_minutes, now)?;
    }
    if let Some(depends) = u.depends.as_deref() {
        set_column(db, key, slot_no, Column::Depends, &json_list(depends), now)?;
    }
    if let Some(note) = u.note.as_deref() {
        set_column(db, key, slot_no, Column::Note, &note, now)?;
    }
    if let Some(edit) = &u.hold {
        let s = slot_of_no(db, key, slot_no)?
            .ok_or_else(|| Error::internal(format!("slot #{slot_no} vanished as it updated")))?;
        apply_hold(db, key, &s, edit, now)?;
    }
    let s = slot_of_no(db, key, slot_no)?
        .ok_or_else(|| Error::internal(format!("slot #{slot_no} vanished as it updated")))?;
    if u.ready {
        if s.pr.is_none() {
            return Err(Error::refused(format!(
                "slot {} holds no pull request yet: `merge_attach` it, then mark it ready",
                s.label()
            )));
        }
        if let Some(reason) = s.hold.as_deref() {
            return Err(Error::refused(format!(
                "slot {} is held ({reason}): `merge_update` with `hold: false` first; overlordd then marks it \
                     ready once its gate passes",
                s.label()
            )));
        }
        refuse_held_train_readiness(db, &s)?;
        if matches!(
            s.state,
            SlotState::Preparing | SlotState::Expired | SlotState::Ordered
        ) {
            if let Some(refusal) = super::self_review_refusal(db, key, &s)? {
                return Err(refusal);
            }
            let s = set_state(db, &s, SlotState::Ready, None, now)?;
            if let Some((reason, checks)) = &u.ci_override {
                super::rows::set_ci_override(db, key, slot_no, checks)?;
                event(db, key, slot_no, now, event_kind::CI_OVERRIDE, reason)?;
            }
            if u.no_ci {
                event(
                    db,
                    key,
                    slot_no,
                    now,
                    event_kind::NO_CI,
                    crate::merge::ready_gate::NO_CI,
                )?;
            }
            event(db, key, slot_no, now, event_kind::READY, &s.head_sha)?;
            return Ok(s);
        }
    }
    Ok(s)
}

fn refuse_held_train_readiness(db: &Db, slot: &Slot) -> Result<(), Error> {
    if let Some(reason) = crate::merge::train::hold_blocker(db, slot)? {
        return Err(Error::refused(format!(
            "train slot {} cannot be marked ready: {reason}",
            slot.label()
        )));
    }
    Ok(())
}

/// Cancel a live slot: it leaves the queue and the plan. Refused for a merged or already cancelled one. Joins the
/// caller's transaction.
pub fn cancel(
    db: &Db,
    key: &str,
    slot_no: i64,
    note: Option<&str>,
    now: f64,
) -> Result<Slot, Error> {
    db.atomically(|| {
        let s = live_or_refused(db, key, slot_no)?;
        crate::merge::train::preserve_legacy_before_cancel_in(db, &s, now)?;
        let out = set_state(db, &s, SlotState::Cancelled, note, now)?;
        event(
            db,
            key,
            slot_no,
            now,
            event_kind::CANCELLED,
            s.head_sha.as_str(),
        )?;
        crate::merge::train::leave_train_in(db, key, slot_no, now)?;
        crate::merge::train::dissolve_in(db, key, &out, "its slot was cancelled", now)?;
        crate::store::task_links::drop_pending(db, key, slot_no)?;
        Ok(out)
    })
}

/// Take a call back: `called` → `expired`, with the reason. What `merge revoke` does; the settle pass uses the same
/// state for a deadline that passed.
pub fn revoke(db: &Db, key: &str, slot_no: i64, reason: &str, now: f64) -> Result<Slot, Error> {
    db.tx(|_| revoke_in(db, key, slot_no, reason, now))
}

fn revoke_in(db: &Db, key: &str, slot_no: i64, reason: &str, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, slot_no)?;
    if s.state != SlotState::Called {
        return Err(Error::refused(format!(
            "slot {} is {}: only a called slot is revoked",
            s.label(),
            s.state.as_str()
        )));
    }
    let out = set_state(db, &s, SlotState::Expired, Some(reason), now)?;
    event(db, key, slot_no, now, event_kind::REVOKED, reason)?;
    Ok(out)
}

/// Drop `dependency` (default: every one) from a live slot's `depends`, logging `dependency-waived` with the reason: the
/// way out of a cycle, of a holder that stalled, or of a dependency its session set by mistake. Returns the slot and the
/// numbers dropped. Refused for a slot that waits for nothing, or not for that dependency.
pub fn waive(
    db: &Db,
    key: &str,
    slot_no: i64,
    dependency: Option<i64>,
    reason: &str,
    now: f64,
) -> Result<(Slot, Vec<i64>), Error> {
    db.tx(|_| {
        let s = live_or_refused(db, key, slot_no)?;
        let (dropped, kept): (Vec<i64>, Vec<i64>) = s
            .depends
            .iter()
            .partition(|d| dependency.is_none_or(|only| **d == only));
        if dropped.is_empty() {
            return Err(Error::refused(match dependency {
                Some(d) => format!("slot {} does not depend on slot #{d}", s.label()),
                None => format!("slot {} depends on no slot", s.label()),
            }));
        }
        set_column(db, key, slot_no, Column::Depends, &json_list(&kept), now)?;
        let list = dropped
            .iter()
            .map(|d| format!("#{d}"))
            .collect::<Vec<_>>()
            .join(", ");
        event(
            db,
            key,
            slot_no,
            now,
            "dependency-waived",
            &format!("{list}: {reason}"),
        )?;
        let out = slot_of_no(db, key, slot_no)?
            .ok_or_else(|| Error::internal(format!("slot #{slot_no} vanished as it was waived")))?;
        Ok((out, dropped))
    })
}

/// Renew a live call for `ttl_minutes` from now.
pub fn extend(db: &Db, key: &str, slot_no: i64, ttl_minutes: i64, now: f64) -> Result<Slot, Error> {
    db.tx(|_| extend_in(db, key, slot_no, ttl_minutes, now))
}

fn extend_in(db: &Db, key: &str, slot_no: i64, ttl_minutes: i64, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, slot_no)?;
    if !s.called_at(now) {
        return Err(Error::refused(format!(
            "slot {} holds no live call to extend",
            s.label()
        )));
    }
    let expires = now + minutes_to_seconds(ttl_minutes)?;
    db.conn().execute(
        "UPDATE merge_slot SET expires_ts=?1, updated_ts=?2, call_ttl_minutes=?5 WHERE workspace=?3 AND slot_no=?4",
        params![expires, now, key, slot_no, ttl_minutes],
    )?;
    event(
        db,
        key,
        slot_no,
        now,
        event_kind::EXTENDED,
        &expires.to_string(),
    )?;
    Ok(Slot {
        expires_ts: Some(expires),
        call_ttl_minutes: Some(ttl_minutes),
        updated_ts: now,
        ..s
    })
}
