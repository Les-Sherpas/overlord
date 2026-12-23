//! `overlord subject reassign`, the manual replace of a stalled session. The session holding a ticket is stopped
//! mid-work and the ticket, with its worktree, goes to another session.
//!
//! Light ticket model: a closed ticket is refused as every session move refuses it; no coordinator check, no `after`
//! wait. The new session gets the ticket as its start prompt (`swarm::start`): the supervisor's pass moves it into
//! the worktree and prompts it once it is idle.

use std::time::Duration;

use overlord_core::Error;
use overlord_db::Db;
use serde_json::{Value, json};

use super::Swarm;
use super::set_model::stop_agent::{StopFn, stop_and_wait};
use super::start::{Checkpoint, start_prompt, write_pending};
use crate::merge::slots::{MovedSlot, tell_slots_moved};
use crate::rpc::backend::ReassignTarget;
use crate::store::sessions::{is_member, main_session, node_sessions, read_session, session_load};
use crate::store::tickets::{self, TicketRecord, record_of};
use crate::vocab::{Say, TermId, vocabulary, word};

/// Who takes the ticket, and why.
#[derive(Debug, Clone, Copy)]
pub struct ReassignTo<'a> {
    pub session: &'a str,
    pub reason: Option<&'a str>,
}

/// Stop `from`'s agent in its recorded pane: the pid stopped, or none when no agent of its runs there (no pane, the
/// main session's, gone, or an empty home). Refused when `from` is no longer a session of the workspace (the agent in
/// its pane is not its own), or the agent outlives `timeout`.
async fn stop_holder(
    s: &Swarm,
    plan: &Transfer<'_>,
    timeout: Duration,
    stop: &StopFn,
) -> Result<Option<u32>, Error> {
    let Transfer {
        key, slug, from, ..
    } = plan;
    let main_pane = main_session(&s.db(), key)?.pane;
    let Some(pane) = plan
        .pane
        .as_deref()
        .filter(|p| !p.is_empty() && Some(*p) != main_pane.as_deref())
    else {
        return Ok(None);
    };
    let target = s.host.reassign_target(pane).await?;
    if target == ReassignTarget::NoChild {
        return Ok(None);
    }
    let Some(p) = s.host.status(pane).await? else {
        if matches!(target, ReassignTarget::Local(_)) {
            return Err(Error::refused(format!(
                "{pane}: the selected local child is no longer available; nothing stopped or moved"
            )));
        }
        return Ok(None);
    };
    if s.host.is_main(&p).await? {
        return Ok(None);
    }
    let before_signal = || {
        let db = s.db();
        db.rolled_back(|| {
            if !is_member(&db, key, from)? {
                return Err(Error::refused(format!(
                    "{from} is not a session of {key}: its agent is not {from}'s; nothing stopped or moved"
                )));
            }
            plan.require_current(&db)?;
            plan.preview(&db, s.now())
        })
    };
    match target {
        ReassignTarget::Local(child) => {
            before_signal()?;
            s.host
                .term_for_reassign(pane, child, timeout)
                .await
                .map(Some)
                .map_err(|error| match error {
                    Error::Unanswered(why) => Error::Unanswered(format!("{why}; {slug} not moved")),
                    other => other,
                })
        }
        ReassignTarget::Remote => {
            let Some(pid) = s.host.remote_reassign_pid(pane).await? else {
                return Ok(None);
            };
            before_signal()?;
            if !stop_and_wait(s, pane, pid, timeout.as_secs_f64(), stop).await? {
                return Err(Error::refused(format!(
                    "{from}'s agent pid {pid} in {pane} did not exit within {}s after SIGTERM; {slug} not moved, and it may still be running",
                    timeout.as_secs()
                )));
            }
            Ok(Some(pid))
        }
        ReassignTarget::NoChild => Ok(None),
    }
}

/// The new session's start prompt ([`start_prompt`]), stored for the supervisor's pass to type once the session is
/// idle: where the work is, the merge slots that came with it, and how to take it up.
fn reassigned_prompt(
    db: &Db,
    plan: &Transfer<'_>,
    found: &TicketRecord,
    moved: &[MovedSlot],
) -> Result<String, Error> {
    let Transfer {
        key,
        slug,
        from,
        to,
        ..
    } = plan;
    let title = if found.title.is_empty() {
        *slug
    } else {
        found.title.as_str()
    };
    let why = to
        .reason
        .filter(|r| !r.is_empty())
        .map_or_else(String::new, |r| format!(" ({r})"));
    let ticket = word(&vocabulary(db, key)?, TermId::Ticket, Say::ONE);
    let dir = found
        .worktree
        .as_deref()
        .map_or_else(|| "(none recorded)".to_owned(), |w| format!("`{w}`"));
    let body = [
        format!(
            "Reassigned to you: `{slug}`: {title}. It was taken from {from}{why}, whose session was stopped."
        ),
        String::new(),
        format!(
            "Your directory: {dir}. Your session runs in it once this ticket starts. Keep its branch and commits: read `git log` and `git status` there before changing anything.{}",
            slots_note(moved)
        ),
        format!(
            "Your {ticket} is this prompt. Anything only the user can decide is a `question`; every stop leaves one record (brief rule `ticket`); Overlord reads when it is done."
        ),
        String::new(),
        found.body.clone(),
    ]
    .join("\n");
    Ok(start_prompt(slug, title, &body))
}

/// What the start prompt says of the live merge slots that moved with the ticket: nothing when none did.
fn slots_note(moved: &[MovedSlot]) -> String {
    if moved.is_empty() {
        return String::new();
    }
    let slots: Vec<String> = moved
        .iter()
        .map(|m| format!("{} ({})", m.slot.label(), m.slot.state.as_str()))
        .collect();
    format!(
        " Its merge slots are now yours: {}. Update, mark ready and merge them (`merge_update`); never order another for the same pull request.",
        slots.join(", ")
    )
}

struct Transfer<'a> {
    key: &'a str,
    slug: &'a str,
    to: ReassignTo<'a>,
    from: String,
    pane: Option<String>,
    checkpoint: Checkpoint,
}

impl<'a> Transfer<'a> {
    fn prepare(
        db: &Db,
        key: &'a str,
        slug: &'a str,
        to: ReassignTo<'a>,
        now: f64,
    ) -> Result<Self, Error> {
        let found = record_of(db, key, slug)?;
        if !found.is_open() {
            return Err(Error::refused(format!(
                "{slug} is closed: a closed ticket never reopens; dispatch a new one"
            )));
        }
        let Some(from) = found.session else {
            return Err(Error::refused(format!(
                "subject {slug} has no session to take it from: use `overlord subject assign`"
            )));
        };
        if from == to.session {
            return Err(Error::refused(format!(
                "{} already holds {slug}",
                to.session
            )));
        }
        // Validates the new session before anything is stopped: an unknown or retired name must not cost a kill.
        if session_load(db, key, to.session, now)?
            .session
            .retired_ts
            .is_some()
        {
            return Err(Error::refused(format!("{} is retired", to.session)));
        }
        let pane = session_load(db, key, &from, now)?.session.pane;
        let checkpoint = Checkpoint::of(db.conn(), key, slug)?
            .ok_or_else(|| Error::internal(format!("{slug} has no live start checkpoint")))?;
        let plan = Self {
            key,
            slug,
            to,
            from,
            pane,
            checkpoint,
        };
        plan.preview(db, now)?;
        Ok(plan)
    }

    fn preview(&self, db: &Db, now: f64) -> Result<(), Error> {
        tickets::preview_queued_assignment(db, self.key, self.slug, self.to.session, now)
    }

    fn require_current(&self, db: &Db) -> Result<TicketRecord, Error> {
        let changed = || {
            Error::refused(format!(
                "{}'s assignment or start checkpoint changed during reassignment; not moved by this attempt",
                self.slug
            ))
        };
        if Checkpoint::of(db.conn(), self.key, self.slug)? != Some(self.checkpoint) {
            return Err(changed());
        }
        let found = record_of(db, self.key, self.slug)?;
        if found.session.as_deref() != Some(self.from.as_str())
            || read_session(db, self.key, &self.from)?.is_none_or(|s| s.pane != self.pane)
        {
            return Err(changed());
        }
        Ok(found)
    }

    fn commit(&self, db: &Db, now: f64) -> Result<tickets::Assigned, Error> {
        db.tx(|conn| {
            let found = self.require_current(db)?;
            tickets::assign_with(db, self.key, self.slug, self.to.session, now, |_, moved| {
                let prompt = reassigned_prompt(db, self, &found, moved)?;
                write_pending(conn, self.key, self.slug, &prompt)
            })
        })
    }

    /// Leave the durable assignment and brief as the recovery point. Relaunching automatically
    /// could race an assignment between the ownership read and the host launch.
    fn stopped_refusal(&self, db: &Db, pid: u32, error: &Error) -> Error {
        let held = || -> Result<bool, Error> {
            Ok(Checkpoint::of(db.conn(), self.key, self.slug)?
                .is_some_and(|current| self.checkpoint.same_ticket(current))
                && tickets::ticket_held_by(db, self.key, self.slug, &self.from)?)
        };
        let recovery = match held() {
            Ok(true) => match node_sessions(db, self.key) {
                Ok(nodes) => match nodes.get(&self.from) {
                    Some(node) => format!(
                        "restart the holder with `overlord node stop {}` then `overlord node spawn {node} {}`",
                        self.from, self.from
                    ),
                    None => "resume the holder with `overlord restore`".to_owned(),
                },
                Err(e) => format!("could not read the holder's node: {}", e.message()),
            },
            Ok(false) => "inspect the current assignment before retrying".to_owned(),
            Err(e) => format!("could not read the current assignment: {}", e.message()),
        };
        Error::refused(format!(
            "{}; stopped {}'s child pid {pid}, but this attempt did not move {}: {recovery}",
            error.message(),
            self.from,
            self.slug
        ))
    }
}

/// Check the queued transfer before signaling, then commit against the exact old assignment and
/// current graph after the host call. A stopped holder left with its ticket is recoverable on refusal.
pub async fn reassign_ticket(
    s: &Swarm,
    key: &str,
    slug: &str,
    to: ReassignTo<'_>,
    timeout: Duration,
    stop: &StopFn,
) -> Result<Value, Error> {
    let plan = {
        let db = s.db();
        db.rolled_back(|| Transfer::prepare(&db, key, slug, to, s.now()))?
    };
    let stopped = stop_holder(s, &plan, timeout, stop).await?;
    let assigned = plan.commit(&s.db(), s.now());
    let assigned = match assigned {
        Ok(assigned) => assigned,
        Err(error) => {
            return Err(match stopped {
                Some(pid) => plan.stopped_refusal(&s.db(), pid, &error),
                None => error,
            });
        }
    };
    tell_slots_moved(&s.db, s.notify.as_ref(), &assigned.moved_slots, None).await;
    let slots: Vec<i64> = assigned
        .moved_slots
        .iter()
        .map(|m| m.slot.slot_no)
        .collect();
    Ok(json!({
        "slug": slug,
        "from": plan.from,
        "to": to.session,
        "stopped": stopped,
        "worktree": assigned.ticket.worktree,
        "slots": slots,
    }))
}
