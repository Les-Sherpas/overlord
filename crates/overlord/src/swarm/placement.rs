//! Where a ticket session runs, decided by `overlord_core::placement` on the workspace's `nodes.placement.*` policy
//! before the session is named and started.
//!
//! The node registry (nodes, their `load`, their replicas) and the remote backend that starts a session on a node are
//! later layers of docs/design/distributed-overlord/plan.md (T2, T4): until they land no node is enrolled, a ticket
//! carries no target, estimate or needed tool, and every ticket session is placed on the central, where it starts
//! exactly as before.

use overlord_core::Error;
use overlord_core::placement::{
    NodeState, Placement, PlacementPolicy, ReplicaState, SpawnRequest, place,
};
use overlord_db::Db;

use crate::config::stored::{PLACEMENT_LONG_TASK_SETTING, PLACEMENT_MIN_DISK_SETTING};
use crate::store::stored::stored_int;

/// The workspace's placement policy, its code defaults where it stores nothing.
pub fn placement_policy(db: &Db, key: &str) -> Result<PlacementPolicy, Error> {
    let long_task_minutes = stored_int(
        db,
        key,
        PLACEMENT_LONG_TASK_SETTING,
        overlord_core::placement::LONG_TASK_MINUTES_DEFAULT,
    )?;
    let min_disk_free_gib = stored_int(
        db,
        key,
        PLACEMENT_MIN_DISK_SETTING,
        overlord_core::placement::MIN_DISK_FREE_GIB_DEFAULT,
    )?;
    Ok(PlacementPolicy::from_settings(
        long_task_minutes,
        min_disk_free_gib,
    ))
}

/// Place a ticket session of `key`: `Ok` when it runs on the central, a refusal naming the node otherwise.
pub fn place_ticket_session(
    db: &Db,
    key: &str,
    request: &SpawnRequest,
    nodes: &[NodeState],
    replicas: &[ReplicaState],
) -> Result<(), Error> {
    let policy = placement_policy(db, key)?;
    match place(request, nodes, replicas, &policy) {
        Ok(Placement::Central) => Ok(()),
        Ok(Placement::Node(node)) => Err(Error::refused(format!(
            "placement chose node {}, but this overlordd starts sessions on the central only: running one on a node \
             needs the remote session backend (docs/design/distributed-overlord/plan.md T4)",
            node.0
        ))),
        Err(refusal) => Err(Error::refused(refusal.to_string())),
    }
}
