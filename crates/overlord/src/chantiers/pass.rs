//! The pass that ticks the Chantiers card's steps whose ticket closed: a step carrying `[ticket:<slug>]` moves to the done
//! file once that ticket is closed, as a click on it would.

use super::tick_closed_tickets;
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;

/// One round: each workspace with both chantiers files set, its closed tickets' steps ticked. A workspace whose file
/// cannot be read or written is logged and left for the next round; it never stops the others.
#[derive(Debug, Default)]
pub struct ChantiersPass;

impl Pass for ChantiersPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let home = s.env.home();
            // Bound first: a guard in the `for` head would hold the db lock across the loop, which locks it again.
            let workspaces = list_workspaces(&s.db())?;
            for workspace in workspaces {
                match tick_closed_tickets(&s.db(), &workspace.key, &home) {
                    Ok(ticked) if !ticked.is_empty() => tracing::info!(
                        "overlordd: chantiers {}: ticked {} (ticket closed)",
                        workspace.key,
                        ticked.join(", ")
                    ),
                    Ok(_) => {}
                    Err(e) => tracing::info!(
                        "overlordd: chantiers {}: can't tick closed tickets: {}",
                        workspace.key,
                        e.message()
                    ),
                }
            }
            Ok(())
        })
    }
}
