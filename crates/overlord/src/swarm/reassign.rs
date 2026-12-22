//! `overlord subject reassign`, the manual replace of a stalled session. The session holding a ticket is stopped
//! mid-work and the ticket, with its worktree, goes to another session.
//!
//! Light ticket model: a closed ticket is refused as every session move refuses it; no coordinator check, no `after`
//! wait. The new session gets the ticket as its start prompt (`swarm::start`): the supervisor's pass moves it into
//! the worktree and prompts it once it is idle.

use std::time::Duration;

use overlord_core::Error;
use serde_json::{Value, json};

use super::Swarm;
use super::set_model::stop_agent::{StopFn, stop_and_wait};
use super::start::{clear_starting, mark_starting, set_pending, start_prompt};
use crate::merge::slots::{MovedSlot, tell_slots_moved};
use crate::rpc::backend::ReassignTarget;
use crate::store::sessions::{is_member, main_session, session_load};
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
    key: &str,
    from: &str,
    pane: Option<&str>,
    slug: &str,
    timeout: Duration,
    stop: &StopFn,
) -> Result<Option<u32>, Error> {
    let main_pane = main_session(&s.db(), key)?.pane;
    let Some(pane) = pane.filter(|p| !p.is_empty() && Some(*p) != main_pane.as_deref()) else {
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
    let require_member = || {
        if is_member(&s.db(), key, from)? {
            Ok(())
        } else {
            Err(Error::refused(format!(
                "{from} is not a session of {key}: its agent is not {from}'s; nothing stopped or moved"
            )))
        }
    };
    match target {
        ReassignTarget::Local(child) => {
            require_member()?;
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
            require_member()?;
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
fn store_start(
    s: &Swarm,
    key: &str,
    found: &TicketRecord,
    to: ReassignTo<'_>,
    moved: &[MovedSlot],
) -> Result<(), Error> {
    let slug = found.slug.as_str();
    let from = found.session.as_deref().unwrap_or_default();
    let title = if found.title.is_empty() {
        slug
    } else {
        found.title.as_str()
    };
    let why = to
        .reason
        .filter(|r| !r.is_empty())
        .map_or_else(String::new, |r| format!(" ({r})"));
    let db = s.db();
    let ticket = word(&vocabulary(&db, key)?, TermId::Ticket, Say::ONE);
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
    set_pending(&db, key, slug, &start_prompt(slug, title, &body))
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

/// Stop the agent of the session holding `slug`, then give the ticket to `to`, whose start prompt names its worktree.
/// For a local holder, SIGTERM targets the selected child and only its confirmed exit allows the move. Remote holders
/// still use the legacy stop adapter. This does not reserve the ticket against other assignment writers.
/// Refused before any kill when the ticket is closed or unassigned, when `to` already holds it or is retired, or when
/// its holder is no longer a session of the workspace: killing its pane's agent would stop someone else.
pub async fn reassign_ticket(
    s: &Swarm,
    key: &str,
    slug: &str,
    to: ReassignTo<'_>,
    timeout: Duration,
    stop: &StopFn,
) -> Result<Value, Error> {
    let (found, pane) = {
        let db = s.db();
        let found = record_of(&db, key, slug)?;
        if !found.is_open() {
            return Err(Error::refused(format!(
                "{slug} is closed: a closed ticket never reopens; dispatch a new one"
            )));
        }
        let Some(from) = found.session.as_deref() else {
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
        if session_load(&db, key, to.session, s.now())?
            .session
            .retired_ts
            .is_some()
        {
            return Err(Error::refused(format!("{} is retired", to.session)));
        }
        let pane = session_load(&db, key, from, s.now())?.session.pane;
        (found, pane)
    };
    let from = found.session.clone().unwrap_or_default();
    let stopped = stop_holder(s, key, &from, pane.as_deref(), slug, timeout, stop).await?;
    // The new session starts it (a fresh session in its worktree) once it is idle: the supervisor's pass, which leaves
    // it where it is until the start prompt is stored.
    mark_starting(&s.db(), key, to.session, slug, s.now())?;
    let assigned = tickets::assign(&s.db(), key, slug, to.session, s.now());
    let moved = assigned
        .as_ref()
        .map_or_else(|_| Vec::new(), |a| a.moved_slots.clone());
    let stored = assigned.and_then(|a| store_start(s, key, &found, to, &a.moved_slots));
    let cleared = clear_starting(&s.db(), key, to.session, slug);
    // The slots moved once the assign committed: the orchestrator hears of it whatever the start prompt's fate.
    tell_slots_moved(&s.db, s.notify.as_ref(), &moved, None).await;
    stored?;
    cleared?;
    let slots: Vec<i64> = moved.iter().map(|m| m.slot.slot_no).collect();
    Ok(json!({
        "slug": slug,
        "from": from,
        "to": to.session,
        "stopped": stopped,
        "worktree": found.worktree,
        "slots": slots,
    }))
}
