//! What a node says of its machine: the `hello` facts placement reads (os, arch, cpus, memory, free disk, tools) and
//! each `load`, with the vault grants it can open and holds. Read from the host itself ([`HostProbe`]).

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use overlord_core::Env;
use overlord_node_proto::{
    ExecMode, HelloBody, HostFacts, LoadBody, MAJOR, MeshPeer, NodeCaps, NodeUpgrade,
};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

use super::node_vault::NodeVaultFacts;
use super::uplink::Probe;
use crate::doctor::host::which_on_path;

/// The tools a node looks for on its `PATH` and reports in `hello`: what placement matches a task's needs against.
pub const TOOLS: [&str; 11] = [
    "brew",
    "bun",
    "cargo",
    "docker",
    "gh",
    "git",
    "node",
    "omp",
    "python3",
    "swift",
    "xcodebuild",
];

/// The node's sessions whose child runs now, by name.
pub type RunningSessions = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// What the node's vault can grant and the grants open on it ([`super::node_vault::NodeVault::facts`]).
pub type VaultFacts = Arc<dyn Fn() -> NodeVaultFacts + Send + Sync>;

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
    vault: VaultFacts,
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
        vault: VaultFacts,
        version: String,
        upgrade: UpgradeFacts,
        peers: MeshPeersFacts,
    ) -> HostProbe {
        HostProbe {
            env,
            home,
            sessions,
            vault,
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
        let NodeVaultFacts {
            capabilities,
            grants,
            windows,
        } = (self.vault)();
        LoadBody {
            sessions: (self.sessions)(),
            load_average: System::load_average().map_or(0.0, |load| load.one),
            memory_free_bytes: HostProbe::memory().1,
            disk_free_bytes: self.disk_free(),
            queue_len: 0,
            capabilities,
            grants,
            windows,
            upgrade: (self.upgrade)(),
            peers: (self.peers)(),
            exec_mode: Some(
                crate::config::daemon::node_exec_mode(&self.env).unwrap_or(ExecMode::Off),
            ),
        }
    }
}
