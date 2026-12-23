//! What a node says of its machine: the `hello` facts placement reads (os, arch, cpus, memory, free disk, tools) and
//! each `load`. Read from the host itself ([`HostProbe`]). A node that runs sessions holds no vault: its `load`
//! advertises no `vault:` capability and no window.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use overlord_core::Env;
use overlord_node_proto::{
    CAPABILITY_OWNER_REVIEW, ExecMode, HelloBody, HostFacts, LoadBody, MAJOR, MeshPeer, NodeCaps,
    NodeUpgrade,
};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

use super::uplink::Probe;
use crate::doctor::host::which_on_path;

/// The tools a node looks for on its `PATH` and reports in `hello`: what placement matches a task's needs against.
/// `aws`, `session-manager-plugin` and `mysql` are the production database's path (an SSM tunnel, then the client;
/// docs/specs/2026-12-15-server-compose-stack.md §9); the server image's `mariadb-client-core` installs `mysql`.
pub const TOOLS: [&str; 14] = [
    "aws",
    "brew",
    "bun",
    "cargo",
    "docker",
    "gh",
    "git",
    "mysql",
    "node",
    "omp",
    "python3",
    "session-manager-plugin",
    "swift",
    "xcodebuild",
];

/// The node's sessions whose child runs now, by name.
pub type RunningSessions = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// Where the node's move to the central's release stands ([`super::follow::Follow::upgrade`]).
pub type UpgradeFacts = Arc<dyn Fn() -> Option<NodeUpgrade> + Send + Sync>;

/// The node's sessions on its omp mesh ([`crate::mesh_bridge::MeshBridge::local`]).
pub type MeshPeersFacts = Arc<dyn Fn() -> Vec<MeshPeer> + Send + Sync>;

/// The host's own reading.
pub struct HostProbe {
    env: Env,
    /// Where the node keeps its replicas: the disk whose free space it reports.
    home: PathBuf,
    sessions: RunningSessions,
    /// The release this process runs.
    version: String,
    upgrade: UpgradeFacts,
    peers: MeshPeersFacts,
}

impl fmt::Debug for HostProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostProbe")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

impl HostProbe {
    pub fn new(
        env: Env,
        home: PathBuf,
        sessions: RunningSessions,
        version: String,
        upgrade: UpgradeFacts,
        peers: MeshPeersFacts,
    ) -> HostProbe {
        HostProbe {
            env,
            home,
            sessions,
            version,
            upgrade,
            peers,
        }
    }

    fn memory() -> (u64, u64) {
        let kind = RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
        System::new_with_specifics(kind)
            .ok()
            .map_or((0, 0), |system| {
                (system.total_memory(), system.available_memory())
            })
    }

    fn disk_free(&self) -> u64 {
        rustix::fs::statvfs(&self.home).map_or(0, |fs| fs.f_bavail.saturating_mul(fs.f_frsize))
    }
}

impl Probe for HostProbe {
    fn hello(&self) -> HelloBody {
        let cpus = std::thread::available_parallelism()
            .map_or(1, |n| u32::try_from(n.get()).unwrap_or(u32::MAX));
        HelloBody {
            majors: vec![MAJOR],
            caps: NodeCaps {
                nodes: 1,
                session_layer: 1,
                ask_approval: 1,
                exec: 1,
                session_move: 2,
                transcript_tail: 1,
                self_upgrade: 1,
                mesh_bridge: 1,
                exec_mode: 1,
            },
            host: HostFacts {
                os: std::env::consts::OS.to_owned(),
                arch: std::env::consts::ARCH.to_owned(),
                cpus,
                memory_total_bytes: HostProbe::memory().0,
                disk_free_bytes: self.disk_free(),
                tools: TOOLS
                    .iter()
                    .filter(|tool| which_on_path(&self.env, tool).is_some())
                    .map(|tool| (*tool).to_owned())
                    .collect(),
            },
            version: Some(self.version.clone()),
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            sessions: (self.sessions)(),
            load_average: System::load_average().map_or(0.0, |load| load.one),
            memory_free_bytes: HostProbe::memory().1,
            disk_free_bytes: self.disk_free(),
            queue_len: 0,
            capabilities: vec![CAPABILITY_OWNER_REVIEW.to_owned()],
            grants: Vec::new(),
            windows: Vec::new(),
            upgrade: (self.upgrade)(),
            peers: (self.peers)(),
            exec_mode: Some(
                crate::config::daemon::node_exec_mode(&self.env).unwrap_or(ExecMode::Off),
            ),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;

    use overlord_core::Env;

    use super::{HostProbe, Probe};

    /// A probe reading `env`, its home `home`.
    fn probe(env: Env, home: &std::path::Path) -> HostProbe {
        HostProbe::new(
            env,
            home.to_path_buf(),
            Arc::new(Vec::new),
            "0.0.0".to_owned(),
            Arc::new(|| None),
            Arc::new(Vec::new),
        )
    }

    #[test]
    fn hello_reports_the_database_tools_on_path_and_skips_what_is_not_executable_or_not_listed() {
        let bin = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let tool = |dir: &std::path::Path, name: &str, mode: u32| {
            let path = dir.join(name);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        // What the server image puts on a node container's PATH for the production database.
        tool(bin.path(), "aws", 0o755);
        tool(bin.path(), "session-manager-plugin", 0o755);
        tool(other.path(), "mysql", 0o755);
        tool(other.path(), "git", 0o755);
        // On PATH but not executable, and executable but not a tool placement asks for.
        tool(bin.path(), "bun", 0o644);
        tool(bin.path(), "mariadb", 0o755);
        let path = format!("{}:{}", bin.path().display(), other.path().display());

        let hello = probe(Env::empty().with("PATH", path), bin.path()).hello();

        assert_eq!(
            hello.host.tools,
            ["aws", "git", "mysql", "session-manager-plugin"],
            "the tools reported, in TOOLS order"
        );
    }
}
