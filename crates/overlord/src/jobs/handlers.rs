//! The job tables a handler builds from nothing but its job's deps, gathered for
//! [`JobTables::compose`](super::JobTables::compose). A table whose handlers need the daemon's runtime (its session host
//! client, its exec, the merge waker) is pushed by `daemon::compose::parts` after these instead. The bodies live in
//! their domain.

use super::JobHandler;
use crate::backup::handlers::backup_handlers;
use crate::hindsight::handlers::hindsight_handlers;
use crate::lavish::clean::lavish_handlers;
use crate::memory::index::memory_handlers;
use crate::sweeper::pass::sweeper_handlers;
use crate::upgrade::handlers::upgrade_handlers;

/// The runtime-free domain tables, in TS's `PARTS` order, then layer 18's, the upgrade advisor's and the artifacts' clean.
pub fn tables() -> Vec<Vec<(&'static str, JobHandler)>> {
    vec![
        backup_handlers(),
        hindsight_handlers(),
        memory_handlers(),
        upgrade_handlers(),
        lavish_handlers(),
        sweeper_handlers(),
    ]
}
