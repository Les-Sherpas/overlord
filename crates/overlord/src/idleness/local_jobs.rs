//! `wait-local-jobs-done`: a session ends its turn while its own omp work runs on, its sub-agents (omp `task`
//! children) or its background jobs (omp bash jobs). Read from omp alone, never tracked here:
//! - sub-agents: the agent's rpc `get_subagents` (omp lists the running ones, with id, agent, description, status,
//!   last update and progress);
//! - background jobs: `get_state.hasPendingAsyncWork`, one bit. omp 19.7 lists no job over rpc, so the card says
//!   "background jobs" without naming them.
//!
//! The card ends `settled` once no sub-agent runs and the bit is false, and `died` when the omp child the jobs ran in is
//! gone or was relaunched (its jobs died with it, without a result); a wait past `idleness.local-jobs-bound-minutes`
//! opens a [`CAUSE_OVERRAN`] alert naming what still runs.

use overlord_core::Error;
use overlord_core::state::iso;
use serde_json::Value;

use crate::clip::clip_chars;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::Backend;

/// The broken-agent card a wait past its bound opens beside its wait card; it ends with the wait.
pub const CAUSE_OVERRAN: &str = "local-jobs-overran";
/// The broken-infra card a wait whose omp child went opens: its jobs died without a result.
pub const CAUSE_DIED: &str = "local-jobs-died";
/// The longest description a card line quotes.
const DESCRIPTION_MAX: usize = 80;

/// One sub-agent as omp's `get_subagents` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Subagent {
    pub id: String,
    /// The agent definition it runs (`task`, `scout`, …).
    pub agent: String,
    pub description: Option<String>,
    /// omp's `SubagentStatus`: `pending` or `running` while it is listed.
    pub status: String,
    /// Epoch seconds it started: its last update less its run's duration; none when omp reported no progress yet.
    pub started: Option<f64>,
}

/// A session's own omp work, as omp reports it now.
#[derive(Debug, Clone, PartialEq)]
pub enum LocalJobs {
    /// No omp child runs for the session: gone, between starts, or its host gave up restarting it.
    Gone,
    Live {
        /// The child's pid; none for a hibernated session (settled, so it runs nothing).
        pid: Option<u32>,
        subagents: Vec<Subagent>,
        /// `hasPendingAsyncWork`: a background job, its delivery or a queued wake can still wake the session.
        background: bool,
    },
}

impl LocalJobs {
    /// Something still runs: a listed sub-agent, or the background bit.
    pub fn pending(&self) -> bool {
        match self {
            LocalJobs::Gone => false,
            LocalJobs::Live {
                subagents,
                background,
                ..
            } => *background || !subagents.is_empty(),
        }
    }

    pub fn pid(&self) -> Option<u32> {
        match self {
            LocalJobs::Gone => None,
            LocalJobs::Live { pid, .. } => *pid,
        }
    }
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// `get_subagents`' answer, `{subagents: [...]}` or the bare array; an entry with no id is skipped.
pub fn subagents_of(data: &Value) -> Vec<Subagent> {
    let list = data.get("subagents").unwrap_or(data);
    list.as_array().map_or_else(Vec::new, |items| {
        items
            .iter()
            .filter_map(|s| {
                let last_ms = s.get("lastUpdate").and_then(Value::as_f64);
                let ran_ms = s
                    .get("progress")
                    .and_then(|p| p.get("durationMs"))
                    .and_then(Value::as_f64);
                Some(Subagent {
                    id: text(s, "id")?,
                    agent: text(s, "agent").unwrap_or_else(|| "task".to_owned()),
                    description: text(s, "description"),
                    status: text(s, "status").unwrap_or_else(|| "running".to_owned()),
                    started: last_ms
                        .zip(ran_ms)
                        .map(|(last, ran)| ((last - ran) / 1000.0).floor()),
                })
            })
            .collect()
    })
}

/// `get_state.hasPendingAsyncWork`; absent (an omp that predates it) reads false.
pub fn background_of(state: &Value) -> bool {
    state
        .get("hasPendingAsyncWork")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// What `pane`'s session runs of its own now. A settled agent runs nothing (omp's `isSettled`: idle with nothing
/// queued or pending), and is not asked again: a hibernated one is not woken.
pub async fn read(backend: &dyn Backend, pane: &str) -> Result<LocalJobs, Error> {
    let reply = backend.status(pane).await?;
    let Some(status) = reply.status.filter(|s| reply.known && s.running) else {
        return Ok(LocalJobs::Gone);
    };
    if status.failed.is_some() {
        return Ok(LocalJobs::Gone);
    }
    if status.settled == Some(true) {
        return Ok(LocalJobs::Live {
            pid: status.pid,
            subagents: Vec::new(),
            background: false,
        });
    }
    let state = backend.command(pane, &AgentCommand::GetState).await?;
    let subagents = backend.command(pane, &AgentCommand::GetSubagents).await?;
    Ok(LocalJobs::Live {
        pid: status.pid,
        subagents: subagents_of(&subagents),
        background: background_of(&state),
    })
}

/// What the wait's card stands on now: `declared_pid` is the omp child's pid the card was raised on (its `target`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobsVerdict {
    /// Something still runs in the same child.
    Holds,
    /// Nothing runs any more: every sub-agent and background job settled.
    Settled,
    /// The child the jobs ran in is gone, or another one runs now (a relaunch): they died without a result.
    Died,
}

pub fn verdict(jobs: &LocalJobs, declared_pid: Option<&str>) -> JobsVerdict {
    let declared = declared_pid.and_then(|p| p.parse::<u32>().ok());
    match jobs {
        LocalJobs::Gone => JobsVerdict::Died,
        LocalJobs::Live { pid: Some(p), .. } if declared.is_some_and(|d| d != *p) => {
            JobsVerdict::Died
        }
        live @ LocalJobs::Live { .. } if live.pending() => JobsVerdict::Holds,
        LocalJobs::Live { .. } => JobsVerdict::Settled,
    }
}

/// Whether a wait raised at `raised` has run past `bound_s`.
pub fn overran(raised: f64, now: f64, bound_s: f64) -> bool {
    now - raised > bound_s
}

/// Whether `session` holds an open ticket with an open `wait-local-jobs-done` card: it ended its turn on purpose, its
/// own omp work still running, so a session that does not grow is waiting, never stalled.
pub fn waits_on_local_jobs(db: &overlord_db::Db, key: &str, session: &str) -> Result<bool, Error> {
    let name = super::cases::Case::LocalJobsDone.name();
    for ticket in crate::store::tickets::open_of_session(db, key, session)? {
        if crate::store::blockers::open_of(db, key, &ticket.slug)?
            .iter()
            .any(|c| c.kind == crate::store::blockers::BlockerKind::Wait && c.name == name)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What still runs, in a few words: `2 sub-agents and background jobs`.
pub fn summary(subagents: &[Subagent], background: bool) -> String {
    let agents = match subagents.len() {
        0 => None,
        1 => Some("1 sub-agent".to_owned()),
        n => Some(format!("{n} sub-agents")),
    };
    match (agents, background) {
        (Some(a), true) => format!("{a} and background jobs"),
        (Some(a), false) => a,
        (None, true) => "background jobs".to_owned(),
        (None, false) => "nothing".to_owned(),
    }
}

/// The card's sentence.
pub fn prose(subagents: &[Subagent], background: bool) -> String {
    format!("Waits for its {} to settle", summary(subagents, background))
}

/// The card's detail: one line per sub-agent (`sub-agent 0-Scout (scout, running, started 2026-12-18T18:40:00Z):
/// <description>`), and one for the background bit. `raised` stands in for a start omp did not report.
pub fn detail(subagents: &[Subagent], background: bool, raised: f64) -> String {
    let mut lines: Vec<String> = subagents
        .iter()
        .map(|s| {
            let started = iso(Some(s.started.unwrap_or(raised))).unwrap_or_default();
            let head = format!(
                "sub-agent {} ({}, {}, started {started})",
                s.id, s.agent, s.status
            );
            match &s.description {
                Some(d) => format!("{head}: {}", clip_chars(d, DESCRIPTION_MAX)),
                None => head,
            }
        })
        .collect();
    if background {
        lines.push("background jobs pending (omp names none)".to_owned());
    }
    lines.join("\n")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn subagents_are_read_from_get_subagents_with_their_start_from_progress() {
        let data = json!({"subagents": [
            {"id": "0-Scout", "index": 0, "agent": "scout", "status": "running", "description": "Find callers",
             "lastUpdate": 1_797_620_000_000_i64, "progress": {"durationMs": 600_000}},
            {"id": "1-Fix", "agent": "task", "status": "pending", "lastUpdate": 5},
            {"agent": "no id"}
        ]});
        let subs = subagents_of(&data);
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].started, Some(1_797_619_400.0));
        assert_eq!(subs[0].description.as_deref(), Some("Find callers"));
        assert_eq!(subs[1].started, None);
        assert_eq!(subs[1].status, "pending");
    }

    #[test]
    fn the_background_bit_is_has_pending_async_work_and_absent_is_false() {
        assert!(background_of(&json!({"hasPendingAsyncWork": true})));
        assert!(!background_of(&json!({"isSettled": true})));
    }

    #[test]
    fn the_card_names_each_sub_agent_and_the_background_jobs() {
        let subs = subagents_of(&json!([
            {"id": "0-Scout", "agent": "scout", "status": "running", "description": "Find callers"}
        ]));
        assert_eq!(
            prose(&subs, true),
            "Waits for its 1 sub-agent and background jobs to settle"
        );
        assert_eq!(
            detail(&subs, true, 1_797_619_400.0),
            "sub-agent 0-Scout (scout, running, started 2026-12-18T18:43:20Z): Find callers\n\
             background jobs pending (omp names none)"
        );
        assert_eq!(prose(&[], true), "Waits for its background jobs to settle");
    }
}
