//! Where a ticket session runs, decided by `overlord_core::placement` on the workspace's `nodes.placement.*` policy
//! before the session is named and started.
//!
//! The nodes placement reads are the registry's enrolled nodes ([`crate::node::registry`]), each with what its uplink
//! said since overlordd started ([`crate::node::link::Links::live`]), as `node list` shows them ([`node_states`]). No
//! node holds a replica yet (plan T8): placement gets none, so replica locality never picks a node. With no node
//! enrolled every ticket session is placed on the central, where it starts exactly as before (plan T13).

use overlord_core::Error;
use overlord_core::placement::{
    NodeState, Placement, PlacementPolicy, ReplicaState, SpawnRequest, place,
};
use overlord_db::Db;

use crate::config::stored::{PLACEMENT_LONG_TASK_SETTING, PLACEMENT_MIN_DISK_SETTING};
use crate::node::link::LiveNode;
use crate::node::registry::{self, NodeState as Registered};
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

/// Every enrolled node as placement reads it: online as `node list` says, its last `load`'s queue, free memory and
/// free disk (its `hello`'s disk before any `load`), its `hello`'s tools. A pending or revoked node is left out; an
/// enrolled node that never linked since overlordd started is offline with nothing reported, and so is one on
/// another release than the central's until it moved to it ([`crate::node::follow`]), and one whose `hello` says it
/// runs no session (`session_layer` 0: a vault-only node), which never takes one.
pub fn node_states(db: &Db, live: &[LiveNode]) -> Result<Vec<NodeState>, Error> {
    Ok(registry::list(db)?
        .into_iter()
        .filter(|view| view.state == Registered::Enrolled)
        .map(|view| {
            let link = live.iter().find(|node| node.id == view.id);
            let hello = link.and_then(|node| node.hello.as_ref());
            let load = link.and_then(|node| node.load.as_ref());
            NodeState {
                online: link.is_some_and(|node| node.online && node.on_central_release)
                    && hello.is_none_or(|h| h.caps.session_layer != 0),
                tools: hello.map_or_else(Vec::new, |h| h.host.tools.clone()),
                queue_len: load.map_or(0, |l| l.queue_len),
                memory_free_bytes: load.map_or(0, |l| l.memory_free_bytes),
                disk_free_bytes: load
                    .map(|l| l.disk_free_bytes)
                    .or_else(|| hello.map(|h| h.host.disk_free_bytes))
                    .unwrap_or(0),
                id: view.id,
                name: view.name,
            }
        })
        .collect())
}

/// Place a ticket session of `key`: `None` when it runs on the central, the name of the node it runs on otherwise, a
/// refusal when the node it names is offline or not enrolled (never moved elsewhere).
pub fn place_ticket_session(
    db: &Db,
    key: &str,
    request: &SpawnRequest,
    nodes: &[NodeState],
    replicas: &[ReplicaState],
) -> Result<Option<String>, Error> {
    let policy = placement_policy(db, key)?;
    match place(request, nodes, replicas, &policy) {
        Ok(Placement::Central) => Ok(None),
        Ok(Placement::Node(id)) => nodes
            .iter()
            .find(|node| node.id == id)
            .map(|node| Some(node.name.clone()))
            .ok_or_else(|| {
                Error::internal(format!(
                    "placement chose node {}, which is not among the nodes it was given",
                    id.0
                ))
            }),
        Err(refusal) => Err(Error::refused(refusal.to_string())),
    }
}

#[cfg(test)]
mod tests;
