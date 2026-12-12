//! A worker session lives as long as its ticket: when the ticket closes, the session is retired (home closed, brief
//! deleted), by whoever closed it. The main session, the orchestrator and the reviewers hold no ticket of theirs and
//! are never touched; a worker still holding another open ticket (one from before this rule) goes when its last one
//! closes.

use super::Swarm;
use super::sessions_life::retire;
use super::tickets::{CloseHook, HookFuture};
use crate::profile::Profile;
use crate::store::sessions::{read_session, session_load};
use crate::store::tickets::Closed;

/// The close hook that retires the closed ticket's worker session.
#[derive(Debug)]
pub struct RetireSession;

impl CloseHook for RetireSession {
    fn name(&self) -> &'static str {
        "retire-session"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> HookFuture<'a> {
        Box::pin(async move {
            let Some(name) = closed.ticket.session.as_deref() else {
                return Ok(());
            };
            let Some(s) = read_session(&swarm.db(), key, name)? else {
                return Ok(());
            };
            let worker = s.profile.is_none_or(Profile::is_ticket_session);
            if s.main || !worker || s.retired_ts.is_some() {
                return Ok(());
            }
            let idle = session_load(&swarm.db(), key, name, swarm.now())?.idle;
            if idle {
                retire(swarm, key, name).await?;
            }
            Ok(())
        })
    }
}
