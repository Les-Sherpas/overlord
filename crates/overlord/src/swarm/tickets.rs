//! The close seam (master plan "Seams", `TicketHooks`): what every close runs once it is committed, in order:
//! Hindsight's retain (layer 18, TS `onDone`), the linked-todo move (15, TS `syncTodoLinks`), and retiring the
//! holder, whose session ends with its ticket. A
//! hook's error is logged and neither undoes the close nor skips a later hook. `subject close` (10) and the
//! close-by-facts loop (13a) both close through [`crate::store::tickets::close`] then [`TicketHooks::closed`].

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use overlord_core::Error;

use super::Swarm;
use crate::store::tickets::Closed;

pub type HookFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

/// One step run after a close.
pub trait CloseHook: Send + Sync + std::fmt::Debug {
    /// Its name in the log line of a failure.
    fn name(&self) -> &'static str;
    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> HookFuture<'a>;
}

/// The hooks a close runs, in order. One value on [`Swarm`]; tests replace it.
#[derive(Debug, Clone)]
pub struct TicketHooks {
    pub on_close: Vec<Arc<dyn CloseHook>>,
}

impl TicketHooks {
    /// The hooks of the layers landed so far, in slot order: retain (18), todos (15), the ticket's artifacts' archive, the holder's retirement,
    /// then the worktree's build caches queued for removal. Each layer inserts its hook at its slot here. A close mails the main session
    /// nothing: the ticket's state is hers to read when asked.
    pub fn baseline() -> TicketHooks {
        TicketHooks {
            on_close: vec![
                Arc::new(crate::memory::hooks::RetainOutcome),
                Arc::new(crate::vigie::reconcile::LinkEvents),
                Arc::new(crate::lavish::archive::ArchiveArtifacts::default()),
                Arc::new(crate::swarm::retire_on_close::RetireSession::default()),
                Arc::new(crate::swarm::build_cache::FreeBuildCaches::default()),
            ],
        }
    }

    /// Run every hook on a committed close, in order; a failure is logged (`close <slug>: <hook>: <message>`) and the
    /// next hook runs.
    pub async fn closed(&self, swarm: &Swarm, key: &str, closed: &Closed) {
        for hook in &self.on_close {
            if let Err(e) = hook.run(swarm, key, closed).await {
                tracing::info!(
                    "close {}: {}: {}",
                    closed.ticket.slug,
                    hook.name(),
                    e.message()
                );
            }
        }
    }
}
