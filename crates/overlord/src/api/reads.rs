//! What the API reads about one session (whether it runs and works), about every session of a
//! workspace, and how many sessions, agents and subagents run across every workspace. The transcript read is
//! `api::transcript`'s.

use std::collections::BTreeMap;

use futures_util::future::join_all;
use overlord_core::Error;
use overlord_core::json::repr;
use overlord_db::Db;
use serde::Serialize;
use utoipa::ToSchema;

use super::ApiDeps;
use super::http::ApiError;
use super::schema::{SessionSummaries, SessionSummariesItem};
use crate::profile::Profile;
use crate::store::asks::{AskJson, pending_ask_json};
use crate::store::sessions::{
    ListOptions, ListScope, Session, find_session, list_sessions, main_session, standing_sessions,
};
use crate::store::workspaces::workspace_keys;
use overlord_node_proto::session::SessionStatus;

/// The session `name` (in `key` when given); an unknown one is 404.
pub fn record_of(deps: &ApiDeps, name: &str, key: Option<&str>) -> Result<Session, ApiError> {
    find_session(&deps.db(), name, key)?.ok_or_else(|| {
        let place = key.map_or_default(|k| format!(" in {}", repr(k)));
        Error::NotFound(format!("no session {}{place}", repr(name))).into()
    })
}

/// In a turn, from its host's status; `None` when the host cannot say. A child holding a form waits on its answer.
pub fn working_of(status: Option<&SessionStatus>) -> Option<bool> {
    let status = status?;
    status.settled.map(|settled| !(settled || status.asking))
}

/// The pid of the session's omp child while it runs: the `agent://<pid>` other sessions message it at. `None` once the
/// child is gone, whose last pid the host keeps but another process may hold by now.
pub fn pid_of(status: Option<&SessionStatus>) -> Option<u32> {
    status.filter(|s| s.running).and_then(|s| s.pid)
}

/// How much of the model's context window a session fills, as its host reports it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = Context)]
pub struct SessionContext {
    /// The tokens the window holds now; null while the agent cannot say.
    #[schema(required = true)]
    pub tokens: Option<u64>,
    pub window: u64,
    pub percent: f64,
}

/// The session as its host reports it now (`GET /sessions/{id}/status`).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = SessionStatus)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the wire's flags, one per key"
)]
pub struct SessionStatusView {
    pub session: String,
    pub asks: Vec<AskJson>,
    pub workspace: String,
    #[schema(inline, required = true)]
    pub profile: Option<Profile>,
    pub main: bool,
    pub ready: bool,
    pub running: bool,
    #[schema(required = true)]
    pub session_file: Option<String>,
    #[schema(required = true)]
    pub working: Option<bool>,
    pub compacting: bool,
    #[schema(required = true)]
    pub context: Option<SessionContext>,
}

/// Every workspace's sessions, how many of their omp agents run, and how many subagents (`task` children) those agents
/// run now; `subagents` is null when omp's agent mesh cannot say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AgentCounts {
    pub sessions: usize,
    pub agents: usize,
    #[schema(required = true)]
    pub subagents: Option<usize>,
}

/// The session as its host reports it now; 404 when overlordd runs no child for it.
pub async fn status_of(deps: &ApiDeps, rec: &Session) -> Result<SessionStatusView, ApiError> {
    let asks = pending_ask_json(&deps.db(), std::slice::from_ref(&rec.name))?;
    let reply = deps.rpc.status(&rec.name).await?;
    if !reply.known {
        return Err(
            Error::NotFound(format!("overlordd runs no child for {}", repr(&rec.name))).into(),
        );
    }
    let status = reply.status.as_ref();
    Ok(SessionStatusView {
        session: rec.name.clone(),
        asks,
        workspace: rec.workspace.clone(),
        profile: rec.profile,
        main: rec.main,
        ready: status.is_some_and(|s| s.ready),
        running: status.is_some_and(|s| s.running),
        session_file: status.and_then(|s| s.session.clone()),
        working: working_of(status),
        compacting: status.is_some_and(|s| s.compacting),
        context: status.and_then(|s| s.context).map(|c| SessionContext {
            tokens: c.tokens,
            window: c.context_window,
            percent: c.percent,
        }),
    })
}

/// `sessionStatus`: the session `name` (in `key` when given) as its host reports it now.
pub async fn session_status(
    deps: &ApiDeps,
    name: &str,
    key: Option<&str>,
) -> Result<SessionStatusView, ApiError> {
    let rec = record_of(deps, name, key)?;
    status_of(deps, &rec).await
}

/// Every session of workspace `key` with the ticket it holds: the main session first, then the workers and bare
/// sessions, then the standing ones.
pub(crate) fn roster(
    db: &Db,
    key: &str,
    now: f64,
) -> Result<Vec<(Session, Option<String>)>, Error> {
    let mut roster = vec![(main_session(db, key)?, None)];
    let every = ListOptions {
        scope: ListScope::Every,
        ..ListOptions::default()
    };
    for w in list_sessions(db, key, now, every)? {
        if w.profile.is_some_and(Profile::is_standing) {
            continue;
        }
        let ticket = w
            .open_subjects
            .split(' ')
            .find(|s| !s.is_empty())
            .map(|s| s.split(':').next().unwrap_or(s).to_owned());
        roster.push((w.session, ticket));
    }
    roster.extend(standing_sessions(db, key)?.into_iter().map(|s| (s, None)));
    Ok(roster)
}

/// `sessionSummaries`: every session of workspace `key`, each as its host reports it now: the main session first,
/// then the workers and bare sessions, then the standing ones. A session overlordd runs no child for reads as stopped,
/// never as a failure.
pub async fn session_summaries(
    deps: &ApiDeps,
    key: &str,
    now: f64,
) -> Result<SessionSummaries, ApiError> {
    let roster = roster(&deps.db(), key, now)?;
    // All the statuses at once: one child slow to answer never holds back the others. `join_all` keeps the order.
    let replies = join_all(
        roster
            .iter()
            .map(|(session, _)| deps.rpc.status(&session.name)),
    )
    .await;
    roster
        .into_iter()
        .zip(replies)
        .map(|((session, ticket), reply)| -> Result<_, ApiError> {
            let reply = reply?;
            let status = reply.status.as_ref();
            Ok(SessionSummariesItem {
                session: session.name,
                profile: session.profile,
                main: session.main,
                ticket,
                running: status.is_some_and(|s| s.running),
                working: working_of(status),
                pid: pid_of(status),
            })
        })
        .collect::<Result<_, _>>()
        .map(SessionSummaries)
}

/// The counts of `sessions` (every workspace's [`roster`], by name): `sessions` all of them, `agents` those whose omp
/// child runs (`live`, the session host's [`crate::rpc::backend::Backend::live_agents`]), `subagents` the subagents
/// those agents run now, null when the mesh cannot say for one of them.
pub fn agent_counts<'a>(
    sessions: impl IntoIterator<Item = &'a str>,
    live: &BTreeMap<String, Option<usize>>,
) -> AgentCounts {
    let (mut sessions_n, mut agents, mut subagents) = (0, 0, Some(0));
    for session in sessions {
        sessions_n += 1;
        if let Some(running) = live.get(session) {
            agents += 1;
            subagents = subagents.zip(*running).map(|(sum, n)| sum + n);
        }
    }
    AgentCounts {
        sessions: sessions_n,
        agents,
        subagents,
    }
}

/// `GET /agent-counts`'s answer, the host's, which the change stream's `agent-counts` topic fingerprints: the
/// [`agent_counts`] of every workspace's roster.
pub async fn agent_counts_json(deps: &ApiDeps) -> Result<AgentCounts, ApiError> {
    let now = deps.now();
    let sessions = {
        let db = deps.db();
        let mut sessions = Vec::new();
        for key in workspace_keys(&db)? {
            sessions.extend(roster(&db, &key, now)?.into_iter().map(|(s, _)| s.name));
        }
        sessions
    };
    let live = deps.rpc.live_agents().await?;
    Ok(agent_counts(sessions.iter().map(String::as_str), &live))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn live(pairs: &[(&str, Option<usize>)]) -> BTreeMap<String, Option<usize>> {
        pairs.iter().map(|(s, n)| ((*s).to_owned(), *n)).collect()
    }

    fn status(running: bool, pid: Option<u32>) -> SessionStatus {
        SessionStatus {
            running,
            pid,
            ..SessionStatus::not_running(None)
        }
    }

    #[test]
    fn a_session_s_pid_is_its_running_child_s_and_none_once_the_child_is_gone() {
        assert_eq!(pid_of(Some(&status(true, Some(75372)))), Some(75372));
        assert_eq!(pid_of(Some(&status(false, Some(75372)))), None);
        assert_eq!(pid_of(Some(&status(true, None))), None);
        assert_eq!(pid_of(None), None);
    }

    #[test]
    fn agents_are_the_sessions_whose_child_runs_and_subagents_sum_theirs() {
        let counts = agent_counts(
            ["Lead", "Ann", "Bob", "Rev"],
            &live(&[("Lead", Some(2)), ("Ann", Some(0)), ("Rev", Some(3))]),
        );
        assert_eq!(
            serde_json::to_value(counts).unwrap(),
            json!({"sessions": 4, "agents": 3, "subagents": 5})
        );
    }

    #[test]
    fn a_live_child_outside_every_roster_counts_for_nothing() {
        let counts = agent_counts(["Lead"], &live(&[("Lead", Some(1)), ("Retired", Some(4))]));
        assert_eq!(
            serde_json::to_value(counts).unwrap(),
            json!({"sessions": 1, "agents": 1, "subagents": 1})
        );
    }

    #[test]
    fn subagents_are_null_when_the_mesh_cannot_say_for_a_live_agent() {
        let counts = agent_counts(["Lead", "Ann"], &live(&[("Lead", None), ("Ann", Some(2))]));
        assert_eq!(
            serde_json::to_value(counts).unwrap(),
            json!({"sessions": 2, "agents": 2, "subagents": null})
        );
    }

    #[test]
    fn no_live_agent_runs_no_subagent_whatever_the_mesh_says() {
        let counts = agent_counts(["Lead", "Ann"], &BTreeMap::new());
        assert_eq!(
            serde_json::to_value(counts).unwrap(),
            json!({"sessions": 2, "agents": 0, "subagents": 0})
        );
    }
}
