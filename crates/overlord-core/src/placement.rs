//! Where a spawned session runs: on the central or on an enrolled node (docs/design/distributed-overlord/README.md,
//! section 5). Pure: the caller hands in the request, each node's last `hello` and `load`, the replicas the nodes hold
//! and the workspace's policy (`nodes.placement.*`). With no node enrolled every request lands on the central, so a
//! user who never adds a node sees today's behaviour.
//!
//! Rules, first match wins:
//! 1. explicit target: that node when online, else [`Refusal::NodeUnavailable`]; never moved elsewhere;
//! 3. long-running (over [`PlacementPolicy::long_task`], or `durable`): the central. It is checked before rule 2
//!    because the README makes locality yield to it ("unless it is long");
//! 2. replica locality: the one node holding a current replica of the request's replica;
//! 4. capabilities: the nodes reporting every tool the request needs;
//! 5. load: among those, the lowest queue, then the most free memory; a shared best goes to the central.
//!
//! A node takes work only through rules 1, 2 and 4: a plain request stays on the central however idle a node is,
//! because its worktree lives there. Rules 2, 4 and 5 skip a node that is offline or under
//! [`PlacementPolicy::min_disk_free_bytes`]; the explicit target of rule 1 only has to be online (the user's choice).

use std::cmp::Reverse;
use std::fmt;
use std::time::Duration;

use overlord_node_proto::NodeId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Minutes over which a task is long and goes to the central (N2: more than one hour).
pub const LONG_TASK_MINUTES_DEFAULT: i64 = 60;
/// Free disk, in GiB, under which a node takes no work by rules 2, 4 and 5.
pub const MIN_DISK_FREE_GIB_DEFAULT: i64 = 5;

const GIB: u64 = 1 << 30;

/// The word that names the central as a target, where a node's name goes otherwise (`dispatch --on central`).
pub const CENTRAL_TARGET: &str = "central";

/// Where the user asked the work to run. JSON: `"central"`, or `{"node": "laptop"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The central's own host, on the central's omp.
    Central,
    /// The enrolled node of this name (`laptop`).
    Node(String),
}

impl Target {
    /// The target a user names: [`CENTRAL_TARGET`] for the central, any other word for the node of that name.
    pub fn named(name: &str) -> Target {
        if name == CENTRAL_TARGET {
            Target::Central
        } else {
            Target::Node(name.to_owned())
        }
    }
}

/// What a ticket asks of placement: what `dispatch` takes and the ticket records. Every field empty lets the rules
/// place it, on the central unless a node holds its replica.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PlacementInputs {
    /// Where the user asked it to run; null lets the rules decide.
    #[schema(required = true)]
    pub target: Option<Target>,
    /// The planner's estimate of its duration, in minutes; null when none was given.
    #[schema(required = true)]
    pub estimate_minutes: Option<u32>,
    /// It must not stop with a laptop: it runs on the central unless a node is named.
    pub durable: bool,
    /// Tools it needs on its host (`brew`, `xcodebuild`), as nodes report them in `hello`.
    pub needs: Vec<String>,
}

/// What a ticket that asks nothing of placement carries: a dispatch from overlordd's own passes.
pub static NO_PLACEMENT_INPUTS: PlacementInputs = PlacementInputs {
    target: None,
    estimate_minutes: None,
    durable: false,
    needs: Vec::new(),
};

impl PlacementInputs {
    /// Nothing asked: every field empty.
    pub fn is_empty(&self) -> bool {
        *self == NO_PLACEMENT_INPUTS
    }

    /// The request placement decides on, for a session working in `replica` (the key of [`SpawnRequest::replica`]).
    pub fn request(&self, replica: Option<String>) -> SpawnRequest {
        SpawnRequest {
            target: self.target.clone(),
            replica,
            estimate: self
                .estimate_minutes
                .map(|minutes| Duration::from_secs(u64::from(minutes) * 60)),
            durable: self.durable,
            needs: self.needs.clone(),
        }
    }
}

/// What is being placed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnRequest {
    /// The user's explicit choice; `None` lets the rules decide.
    pub target: Option<Target>,
    /// The replica the session works in: `<owner>/<name>` for a repository, the folder's name for a plain folder.
    pub replica: Option<String>,
    /// The planner's estimate of the task's duration.
    pub estimate: Option<Duration>,
    /// The planner's `durable` flag: the task must not stop with a laptop.
    pub durable: bool,
    /// Tools the task needs on its host (`brew`, a GUI, a macOS-only binary), as nodes report them in `hello`.
    pub needs: Vec<String>,
}

/// One enrolled node, from its last `hello` (tools) and `load` (queue, memory, disk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeState {
    pub id: NodeId,
    /// The name the user calls it by (`laptop`), unique among nodes.
    pub name: String,
    /// Connected, with a `load` recent enough to trust.
    pub online: bool,
    pub tools: Vec<String>,
    pub queue_len: u32,
    pub memory_free_bytes: u64,
    pub disk_free_bytes: u64,
}

/// One replica a node holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaState {
    /// Same key as [`SpawnRequest::replica`].
    pub replica: String,
    pub node: NodeId,
    /// At the central's committed head and holding the latest uncommitted snapshot.
    pub current: bool,
}

/// The workspace's tunable part of the rules; their order is fixed (decisions.md D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementPolicy {
    /// A task whose estimate is over this goes to the central (rule 3).
    pub long_task: Duration,
    /// A node with less free disk takes no work by rules 2, 4 and 5.
    pub min_disk_free_bytes: u64,
}

impl PlacementPolicy {
    /// The policy from its stored settings: minutes and GiB, as `nodes.placement.*` holds them.
    pub fn from_settings(long_task_minutes: i64, min_disk_free_gib: i64) -> Self {
        Self {
            long_task: Duration::from_secs(
                u64::try_from(long_task_minutes)
                    .unwrap_or(0)
                    .saturating_mul(60),
            ),
            min_disk_free_bytes: u64::try_from(min_disk_free_gib)
                .unwrap_or(0)
                .saturating_mul(GIB),
        }
    }
}

impl Default for PlacementPolicy {
    fn default() -> Self {
        Self::from_settings(LONG_TASK_MINUTES_DEFAULT, MIN_DISK_FREE_GIB_DEFAULT)
    }
}

/// Where the session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Node(NodeId),
    Central,
}

/// Why a request cannot run anywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The explicit target is not enrolled or offline (protocol error code `node_unavailable`).
    NodeUnavailable(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeUnavailable(name) => write!(
                f,
                "node {name} is offline or not enrolled: the work was asked to run there and is never moved elsewhere"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Decide where `request` runs, by the rules of this module's doc, first match wins.
pub fn place(
    request: &SpawnRequest,
    nodes: &[NodeState],
    replicas: &[ReplicaState],
    policy: &PlacementPolicy,
) -> Result<Placement, Refusal> {
    match &request.target {
        Some(Target::Central) => return Ok(Placement::Central),
        Some(Target::Node(name)) => {
            return nodes
                .iter()
                .find(|node| node.name == *name && node.online)
                .map(|node| Placement::Node(node.id.clone()))
                .ok_or_else(|| Refusal::NodeUnavailable(name.clone()));
        }
        None => {}
    }
    if request.durable || request.estimate.is_some_and(|e| e > policy.long_task) {
        return Ok(Placement::Central);
    }
    let fits = |node: &&NodeState| {
        node.online
            && node.disk_free_bytes >= policy.min_disk_free_bytes
            && request.needs.iter().all(|tool| node.tools.contains(tool))
    };
    if let Some(holder) = sole_current_holder(request, replicas)
        && let Some(node) = nodes.iter().filter(fits).find(|node| node.id == *holder)
    {
        return Ok(Placement::Node(node.id.clone()));
    }
    if request.needs.is_empty() {
        return Ok(Placement::Central);
    }
    let load = |node: &NodeState| (node.queue_len, Reverse(node.memory_free_bytes));
    let mut capable = nodes.iter().filter(fits);
    let Some(first) = capable.next() else {
        return Ok(Placement::Central);
    };
    let mut best = first;
    let mut tied = false;
    for node in capable {
        match load(node).cmp(&load(best)) {
            std::cmp::Ordering::Less => {
                best = node;
                tied = false;
            }
            std::cmp::Ordering::Equal => tied = true,
            std::cmp::Ordering::Greater => {}
        }
    }
    Ok(if tied {
        Placement::Central
    } else {
        Placement::Node(best.id.clone())
    })
}

/// The node holding the request's replica current, when exactly one node does.
fn sole_current_holder<'r>(
    request: &SpawnRequest,
    replicas: &'r [ReplicaState],
) -> Option<&'r NodeId> {
    let wanted = request.replica.as_deref()?;
    let mut holders = replicas
        .iter()
        .filter(|r| r.current && r.replica == wanted)
        .map(|r| &r.node);
    let first = holders.next()?;
    holders.all(|node| node == first).then_some(first)
}
