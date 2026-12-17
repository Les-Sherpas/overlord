//! The pass that ticks the Chantiers card's steps whose ticket closed: a step carrying `[ticket:<slug>]` moves to the done
//! file once that ticket is closed, as a click on it would. It also dates the done file's lines others wrote without a
//! date (` · fait <today>`), so the weekly knows the week each one was done in.

use super::{UndatedByFile, date_new_done_steps, tick_closed_tickets, today};
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;

/// One round: each workspace with both chantiers files set, its closed tickets' steps ticked and its done file's new
/// undated lines dated. A workspace whose file cannot be read or written is logged and left for the next round; it never
/// stops the others. The undated lines of each done file live here between rounds: a restart learns them again.
#[derive(Debug, Default)]
pub struct ChantiersPass {
    undated: UndatedByFile,
}

impl Pass for ChantiersPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let home = s.env.home();
            let today = today();
            // Bound first: a guard in the `for` head would hold the db lock across the loop, which locks it again.
            let workspaces = list_workspaces(&s.db())?;
            for workspace in workspaces {
                match tick_closed_tickets(&s.db(), &workspace.key, &home, today) {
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
                match date_new_done_steps(&s.db(), &workspace.key, &home, &mut self.undated, today)
                {
                    Ok(0) => {}
                    Ok(dated) => tracing::info!(
                        "overlordd: chantiers {}: dated {dated} done step(s) written without a date",
                        workspace.key
                    ),
                    Err(e) => tracing::info!(
                        "overlordd: chantiers {}: can't date the done file: {}",
                        workspace.key,
                        e.message()
                    ),
                }
            }
            Ok(())
        })
    }
}
