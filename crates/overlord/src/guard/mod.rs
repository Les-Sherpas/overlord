//! The merge guard in the `overlord` binary (the checker itself is `overlord_core::guard`, layer 08). The session's
//! guard and its host probe, and the hook entry the agent's guard calls (`check`).

pub mod check;
pub mod facts;
pub mod host;
pub mod node_exec;
pub mod rule_grants;
pub mod session;

use std::time::Duration;

/// The bound of each of the guard's host probes (git, gh, the merge slot facts).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// The bound of the guard's rc probe: an interactive bash runs every rc file, and some (nvm, conda) start slowly.
pub const RC_TIMEOUT: Duration = Duration::from_secs(5);
/// The files whose change makes an rc snapshot stale.
pub const RC_FILES: [&str; 4] = [".bashrc", ".bash_profile", ".bash_aliases", ".profile"];
/// What the rc probe prints right before the definitions: whatever an rc file printed comes before it.
pub const DEFS_MARKER: &str = "__overlord_rc_definitions__";
