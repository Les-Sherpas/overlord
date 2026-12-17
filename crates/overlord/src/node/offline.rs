//! A node gone silent, its return, and the user's choice for its sessions (docs/design/distributed-overlord, README
//! section 10, decision D14).
//!
//! A node is silent once its last `load` (or the central's start, for a node not heard from since) is older than
//! [`LOAD_STALE`] (three heartbeats missed), connected or not:
//! [`settle`] parks every session placed on it ([`PlacedSessions::park_node`]) and sets each open ticket those sessions
//! hold to wait on that node: a `node-online` card on each ticket (`store::blockers`), which the Tasks page says and the
//! engine (`idleness::engine`) ends, telling the session, once the node is back. Nothing
//! moves on its own: the user chooses ([`OfflineChoice`], `overlord node choose`) wait (the default), move (refused
//! while the node is away: a move reads the transcript off its holder, so the session moves with `overlord node move`
//! once its node is back) or fail.
//!
//! Once the node is online again (linked, with a fresh `load`), its parked sessions resume where they stood: its
//! outbox replays its frames after the central's last ack, and a session's events after the last `seq` the central took
//! ([`PlacedSessions::event`] drops the others). [`settle`] then leaves the engine to end the `node-online` cards of its
//! sessions' tickets. A session failed while its node slept is stopped there (`stop`, kill) once the node is back.
//!
//! A revoked node ([`Links::unlink`]) parks its sessions for good: its id never links again, so they never resume and
//! their tickets' `node-online` cards never end; the user fails them.

use std::collections::BTreeSet;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::ticket_history::{Kind, NewEntry, Tier, wait_declared_entry};
use overlord_db::Db;
use overlord_node_proto::{Body, NodeId, StopBody, StopMode};
use serde::{Deserialize, Serialize};

use super::link::{LOAD_STALE, Links, LiveNode};
use super::placed::{PlacedSessions, PlacedView};
use crate::notice::OVERLORD;
use crate::store::blockers::{self, BlockerKind, NewBlocker};

/// The name of the card a ticket on a parked session holds: `wait-node-online`, ended once that node is back.
pub const WAIT_NAME: &str = "node-online";

/// Why a placed session is parked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParkReason {
    /// Its node's last `load` is older than [`LOAD_STALE`]: it resumes once the node is back.
    Silent,
    /// Its node was revoked: it never resumes.
    Revoked,
}

impl ParkReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ParkReason::Silent => "silent",
            ParkReason::Revoked => "revoked",
        }
    }
}

/// What the user chose for a parked session (decision D14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineChoice {
    /// Wait for its node to come back: the default.
    Wait,
    /// Move it to another machine: refused while its node is away, as a move reads the transcript off the node
    /// ([`super::r#move`]); `overlord node move` once it is back.
    Move,
    /// Give it up: it is no longer placed, its tickets' waits are dropped, and its child is stopped once its node is
    /// back.
    Fail,
}

impl OfflineChoice {
    pub fn parse(text: &str) -> Result<OfflineChoice, Error> {
        match text {
            "wait" => Ok(OfflineChoice::Wait),
            "move" => Ok(OfflineChoice::Move),
            "fail" => Ok(OfflineChoice::Fail),
            other => Err(Error::refused(format!(
                "choice {other:?}: one of wait, move or fail"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OfflineChoice::Wait => "wait",
            OfflineChoice::Move => "move",
            OfflineChoice::Fail => "fail",
        }
    }
}

/// A parked session: since when, why, the user's choice, and the `seq` of its last event the central took, where it
/// resumes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Parked {
    pub since: f64,
    pub reason: ParkReason,
    pub choice: OfflineChoice,
    pub events_through: u64,
}

/// Whether `node`'s last `load` is within [`LOAD_STALE`] of `now`; a node with none since the central `started` counts
/// from that start, so a central that just restarted gives its nodes their time to link again.
pub fn heard_from(node: &LiveNode, started: f64, now: f64) -> bool {
    now - node.load_ts.unwrap_or(started) <= LOAD_STALE.as_secs_f64()
}

/// What one look at the nodes and their sessions calls for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sweep {
    /// Silent nodes with a session not parked yet.
    pub park: Vec<NodeId>,
    /// Nodes online again with a session parked as silent.
    pub resume: Vec<NodeId>,
    /// Sessions failed while their node slept, on a node online again: to stop there.
    pub stop_abandoned: Vec<(NodeId, String)>,
}

/// What `live` (the uplinks) and `placed` (the placements) call for at `now`, for a central `started` then; `abandoned`
/// lists the sessions failed while their node slept, with that node. A node whose uplink dropped but whose last `load`
/// is fresh is neither: a reconnect within [`LOAD_STALE`] parks nothing; nor is a node not linked yet within
/// [`LOAD_STALE`] of the central's start.
pub fn sweep(
    now: f64,
    started: f64,
    live: &[LiveNode],
    placed: &[PlacedView],
    abandoned: &[(String, NodeId)],
) -> Sweep {
    let find = |id: &NodeId| live.iter().find(|n| &n.id == id);
    let mut out = Sweep::default();
    let nodes: BTreeSet<&NodeId> = placed.iter().map(|p| &p.node).collect();
    for node in nodes {
        let on = || placed.iter().filter(move |p| &p.node == node);
        let silent = match find(node) {
            Some(n) if n.online => {
                if on().any(|p| p.parked.is_some_and(|k| k.reason == ParkReason::Silent)) {
                    out.resume.push(node.clone());
                }
                false
            }
            Some(n) => !heard_from(n, started, now),
            None => now - started > LOAD_STALE.as_secs_f64(),
        };
        if silent && on().any(|p| p.parked.is_none()) {
            out.park.push(node.clone());
        }
    }
    for (session, node) in abandoned {
        if find(node).is_some_and(|n| n.online) {
            out.stop_abandoned.push((node.clone(), session.clone()));
        }
    }
    out
}

/// The open tickets `session` holds, in any workspace: `(workspace, slug)`.
fn open_tickets(db: &Db, session: &str) -> Result<Vec<(String, String)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT workspace, slug FROM subjects WHERE session=? AND closed_ts IS NULL ORDER BY workspace, slug",
    )?;
    let rows = stmt
        .query_map([session], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Every open ticket `session` holds waits on node `node`: a `node-online` card joins its Blockers (the engine,
/// `idleness::engine`, ends it once the node is back). A ticket whose write fails is logged and skipped, so one ticket
/// never stops the pass. The slugs that gained the card.
pub fn wait_on_node(db: &Db, session: &str, node: &str, now: f64) -> Result<Vec<String>, Error> {
    let mut declared = Vec::new();
    for (key, slug) in open_tickets(db, session)? {
        match wait_one_on_node(db, &key, &slug, session, node, now) {
            Ok(true) => declared.push(slug),
            Ok(false) => {}
            Err(e) => tracing::warn!(
                "nodes: {key} {slug}: its wait on node {node} not set: {}",
                e.message()
            ),
        }
    }
    Ok(declared)
}

/// One ticket of [`wait_on_node`]: whether it gained a card. Nothing when `session` is no longer parked as its row
/// reads now: a choice of fail made since the pass read the placements dropped its cards ([`drop_waits`], after the
/// row went), and must not see one come back. The caller holds the db's lock, so no choice lands in between.
fn wait_one_on_node(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    node: &str,
    now: f64,
) -> Result<bool, Error> {
    if !super::placed::store::is_parked(db.conn(), session)? {
        return Ok(false);
    }
    let (_, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name: WAIT_NAME,
            target: Some(node),
            prose: &format!("Waits for node {node} to come back online"),
            detail: None,
            owner: None,
            raised_by: OVERLORD,
            next_ts: None,
            every_s: None,
        },
        now,
    )?;
    if fresh {
        crate::store::history::append(
            db.conn(),
            key,
            slug,
            &wait_declared_entry(
                now,
                WAIT_NAME,
                node,
                OVERLORD,
                format!("wait:{WAIT_NAME}:{node}:{now}"),
            ),
        )?;
    }
    Ok(fresh)
}

/// End the `node-online` cards of every open ticket `session` holds: the user failed it. How many cards went.
pub fn drop_waits(db: &Db, session: &str, node: &str, now: f64) -> Result<usize, Error> {
    let mut dropped = 0;
    for (key, slug) in open_tickets(db, session)? {
        let mut gone = 0;
        for card in blockers::open_of(db, &key, &slug)? {
            if card.kind == BlockerKind::Wait
                && card.name == WAIT_NAME
                && blockers::clear(db, &key, card.id, "user", "dropped", now)?
            {
                gone += 1;
            }
        }
        if gone > 0 {
            crate::store::history::append(
                db.conn(),
                &key,
                &slug,
                &NewEntry::new(
                    now,
                    Kind::Unblocked,
                    Tier::Routine,
                    &format!(
                        "The user failed {session}, parked on node {node}: its wait is dropped."
                    ),
                    format!("wait-fail:{session}:{now}"),
                ),
            )?;
        }
        dropped += gone;
    }
    Ok(dropped)
}

/// What one [`settle`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// Sessions parked now.
    pub parked: Vec<String>,
    /// Sessions resumed now.
    pub resumed: Vec<String>,
    /// Sessions failed while their node slept, stopped on it now.
    pub stopped: Vec<String>,
    /// Tickets that gained a `node-online` card.
    pub waiting: Vec<String>,
}

/// One look at the nodes: save the frames and events taken, park the sessions of the silent ones, resume those of the
/// nodes back, stop on them what the user failed meanwhile, and keep each parked session's tickets waiting on its node
/// (a `node-online` card). A failed stop is tried again at the next look. The placements and
/// the uplinks are read before `db` is locked: their own writes take their locks before the db's.
pub async fn settle(links: &Links, db: &Mutex<Db>, now: f64) -> Result<Settled, Error> {
    let placed: &PlacedSessions = &links.placed;
    links.flush();
    unlink_revoked(links, db)?;
    let look = sweep(
        now,
        links.started(),
        &links.live(),
        &placed.all(),
        &placed.abandoned(),
    );
    let mut out = Settled::default();
    for node in &look.park {
        out.parked
            .extend(placed.park_node(node, ParkReason::Silent, now));
    }
    for node in &look.resume {
        out.resumed.extend(placed.resume_node(node));
    }
    // At once, not one after the other: each waits up to `CALL_WITHIN` for a node that does not answer.
    let stops = look
        .stop_abandoned
        .into_iter()
        .map(|(node, session)| async move {
            let stop = Body::Stop(StopBody {
                session: session.clone(),
                mode: StopMode::Kill,
                deadline_secs: 0,
            });
            let sent = links.call(&node, stop).await;
            (node, session, sent)
        });
    for (node, session, sent) in futures_util::future::join_all(stops).await {
        match sent {
            Ok(()) => {
                placed.stopped_abandoned(&session, &node);
                out.stopped.push(session);
            }
            Err(e) => tracing::info!(
                "nodes: {session}, failed while its node slept: not stopped yet: {}",
                e.message()
            ),
        }
    }
    let views = placed.all();
    let db = crate::locks::lock(db);
    for view in views.iter().filter(|p| p.parked.is_some()) {
        out.waiting
            .extend(wait_on_node(&db, &view.session, &view.node_name, now)?);
    }
    Ok(out)
}

/// Unlink every node with a session placed on it that the registry no longer holds live: revoked while it was away
/// (its uplink, the other place a revocation is read, is down), its sessions are parked for good.
fn unlink_revoked(links: &Links, db: &Mutex<Db>) -> Result<(), Error> {
    let nodes: BTreeSet<NodeId> = links
        .placed
        .all()
        .into_iter()
        .filter(|p| p.parked.is_none_or(|k| k.reason != ParkReason::Revoked))
        .map(|p| p.node)
        .collect();
    let revoked: Vec<NodeId> = {
        let db = crate::locks::lock(db);
        let mut revoked = Vec::new();
        for node in nodes {
            if !super::registry::is_live(&db, &node)? {
                revoked.push(node);
            }
        }
        revoked
    };
    for node in &revoked {
        links.unlink(node);
    }
    Ok(())
}

/// The boot loop's `nodes` pass: [`settle`] on the daemon's uplinks, before the blockers pass ends the cards of the nodes
/// back.
#[derive(Debug)]
pub struct NodesPass {
    links: std::sync::Arc<Links>,
}

impl NodesPass {
    pub fn new(links: std::sync::Arc<Links>) -> NodesPass {
        NodesPass { links }
    }
}

impl crate::daemon::boot::Pass for NodesPass {
    fn run<'a>(&'a mut self, s: &'a crate::swarm::Swarm) -> crate::rpc::backend::BoxFuture<'a, ()> {
        Box::pin(async move {
            super::upgrade_failures::tell_upgrade_failures(&self.links, s).await?;
            let out = settle(&self.links, &s.db, s.now()).await?;
            if !out.parked.is_empty() {
                tracing::info!(
                    "nodes: parked {}: their node is silent",
                    out.parked.join(", ")
                );
            }
            if !out.resumed.is_empty() {
                tracing::info!(
                    "nodes: resumed {}: their node is back",
                    out.resumed.join(", ")
                );
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
