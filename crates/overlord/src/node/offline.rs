//! A node gone silent, its return, and the user's choice for its sessions (docs/design/distributed-overlord, README
//! section 10, decision D14, plan T10).
//!
//! A node is silent once its last `load` (or the central's start, for a node not heard from since) is older than
//! [`LOAD_STALE`] (three heartbeats missed), connected or not:
//! [`settle`] parks every session placed on it ([`PlacedSessions::park_node`]) and sets each open ticket those sessions
//! hold to wait on `node:<name>`, one more fact of the ticket's wait set (`swarm::waits`, the set `subject wait`
//! declares): the Tasks page says it, and the waits pass tells the session once every fact of its set holds. Nothing
//! moves on its own: the user chooses ([`OfflineChoice`], `overlord node choose`) wait (the default), move (refused
//! while the node is away: a move reads the transcript off its holder, so the session moves with `overlord node move`
//! once its node is back) or fail.
//!
//! Once the node is online again (linked, with a fresh `load`), its parked sessions resume where they stood: its
//! outbox replays its frames after the central's last ack, and a session's events after the last `seq` the central took
//! ([`PlacedSessions::event`] drops the others). [`settle`] then holds the `node:<name>` facts of its sessions'
//! tickets. A session failed while its node slept is stopped there (`stop`, kill) once the node is back.
//!
//! A revoked node ([`Links::unlink`]) parks its sessions for good: its id never links again, so they never resume and
//! their tickets' `node:<name>` facts never hold; the user fails them.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::ticket_history::{Kind, NewEntry, Tier, wait_declared_entry};
use overlord_db::Db;
use overlord_node_proto::{Body, NodeId, StopBody, StopMode};
use serde::{Deserialize, Serialize};

use super::link::{LOAD_STALE, Links, LiveNode, UpgradeFailure};
use super::placed::{PlacedSessions, PlacedView};
use crate::notice::OVERLORD;

/// The wait fact's kind in the `waits` table: `node:<name>` holds once that node is back.
pub const WAIT_KIND: &str = "node";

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

/// Every open ticket `session` holds waits on `node:<node>`: the fact joins its wait set, unheld. Rows of a session that
/// no longer holds the ticket go first, as the waits pass drops them (the primary key has no session: such a row would
/// refuse the fact). A set released and told is done and replaced; one released but not told yet is left for the
/// waits pass to tell. A ticket whose write fails is logged and skipped, so one ticket never stops the pass. The slugs
/// whose set gained the fact.
pub fn wait_on_node(db: &Db, session: &str, node: &str, now: f64) -> Result<Vec<String>, Error> {
    let mut declared = Vec::new();
    for (key, slug) in open_tickets(db, session)? {
        match db.tx(|conn| wait_one_on_node(conn, &key, &slug, session, node, now)) {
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

/// One ticket of [`wait_on_node`]: whether its set gained `node:<node>`. Nothing when `session` is no longer parked as
/// its row reads inside this transaction: a choice of fail made since the pass read the placements dropped its waits
/// (`drop_waits`, after the row went), and must not see one come back.
fn wait_one_on_node(
    conn: &rusqlite::Connection,
    key: &str,
    slug: &str,
    session: &str,
    node: &str,
    now: f64,
) -> Result<bool, Error> {
    if !super::placed::store::is_parked(conn, session)? {
        return Ok(false);
    }
    conn.execute(
        "DELETE FROM waits WHERE workspace=? AND slug=? AND session<>?",
        rusqlite::params![key, slug, session],
    )?;
    let (released, untold): (bool, bool) = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM waits WHERE workspace=?1 AND slug=?2 AND released_ts IS NOT NULL),
                EXISTS (SELECT 1 FROM waits WHERE workspace=?1 AND slug=?2 AND released_ts IS NOT NULL
                        AND woken_ts IS NULL)",
        rusqlite::params![key, slug],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if untold {
        return Ok(false);
    }
    if released {
        conn.execute(
            "DELETE FROM waits WHERE workspace=? AND slug=?",
            rusqlite::params![key, slug],
        )?;
    }
    let kept = conn.execute(
        "UPDATE waits SET held_ts=NULL, evidence=NULL, checked_ts=NULL
          WHERE workspace=? AND slug=? AND kind=? AND target=?",
        rusqlite::params![key, slug, WAIT_KIND, node],
    )?;
    if kept > 0 {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES (?,?,?,?,?,?)",
        rusqlite::params![key, slug, session, WAIT_KIND, node, now],
    )?;
    crate::store::history::append(
        conn,
        key,
        slug,
        &wait_declared_entry(
            now,
            WAIT_KIND,
            node,
            OVERLORD,
            format!("wait:{WAIT_KIND}:{node}:{now}"),
        ),
    )?;
    Ok(true)
}

/// Hold every unheld `node:<name>` fact of an open ticket for which `back(name, session)` says the node is back for
/// that session: the waits pass releases the set, and tells its session, once all its facts hold. The slugs held.
pub fn hold_node_waits(
    db: &Db,
    now: f64,
    back: impl Fn(&str, &str) -> bool,
) -> Result<Vec<String>, Error> {
    let rows: Vec<(String, String, String, String)> = {
        let mut stmt = db.conn().prepare(
            "SELECT w.workspace, w.slug, w.session, w.target FROM waits w
               JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug AND s.session=w.session
              WHERE w.kind=? AND w.held_ts IS NULL AND w.released_ts IS NULL AND s.closed_ts IS NULL
              ORDER BY w.workspace, w.slug",
        )?;
        stmt.query_map([WAIT_KIND], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut held = Vec::new();
    for (key, slug, session, node) in rows {
        if !back(&node, &session) {
            continue;
        }
        db.conn().execute(
            "UPDATE waits SET held_ts=?, evidence=? WHERE workspace=? AND slug=? AND session=? AND kind=? AND target=?",
            rusqlite::params![now, format!("node {node} is back"), key, slug, session, WAIT_KIND, node],
        )?;
        held.push(slug);
    }
    Ok(held)
}

/// Drop the wait sets of every open ticket `session` holds: the user failed it. How many waits went.
pub fn drop_waits(db: &Db, session: &str, node: &str, now: f64) -> Result<usize, Error> {
    let mut dropped = 0;
    for (key, slug) in open_tickets(db, session)? {
        dropped += db.tx(|conn| -> Result<usize, Error> {
            let gone = conn.execute(
                "DELETE FROM waits WHERE workspace=? AND slug=? AND session=?",
                rusqlite::params![key, slug, session],
            )?;
            if gone > 0 {
                crate::store::history::append(
                    conn,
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
            Ok(gone)
        })?;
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
    /// Tickets whose wait set gained `node:<name>`.
    pub waiting: Vec<String>,
    /// Tickets whose `node:<name>` fact holds now.
    pub held: Vec<String>,
}

/// One look at the nodes: save the frames and events taken, park the sessions of the silent ones, resume those of the
/// nodes back, stop on them what the user failed meanwhile, keep each parked session's tickets waiting on its node, and
/// hold the `node:<name>` facts of the nodes back. A failed stop is tried again at the next look. The placements and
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
    let online: BTreeSet<String> = links
        .live()
        .into_iter()
        .filter(|n| n.online)
        .map(|n| n.name)
        .collect();
    let parked: BTreeSet<&str> = views
        .iter()
        .filter(|p| p.parked.is_some())
        .map(|p| p.session.as_str())
        .collect();
    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
    for view in views.iter().filter(|p| p.parked.is_some()) {
        out.waiting
            .extend(wait_on_node(&db, &view.session, &view.node_name, now)?);
    }
    out.held = hold_node_waits(&db, now, |node, session| {
        online.contains(node) && !parked.contains(session)
    })?;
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
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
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

/// The boot loop's `nodes` pass: [`settle`] on the daemon's uplinks, before the waits pass releases what it held.
#[derive(Debug)]
pub struct NodesPass {
    links: std::sync::Arc<Links>,
}

impl NodesPass {
    pub fn new(links: std::sync::Arc<Links>) -> NodesPass {
        NodesPass { links }
    }
}

/// The notice that tells the main session a node did not move to the central's release.
fn upgrade_failure_notice(failure: &UpgradeFailure) -> (String, String) {
    let upgrade = &failure.upgrade;
    let subject = format!("node {} did not move to {}", failure.name, upgrade.version);
    let body = format!(
        "It runs {} still and takes no session until it moves: {}\n\nIt tries again on its next connection to the central, or on the central's next release. `overlord node list` shows its state.",
        failure.running.as_deref().unwrap_or("its own release"),
        upgrade.detail.as_deref().unwrap_or("no detail"),
    );
    (subject, body)
}

/// Tell the host workspace's main session each failed move `links` heard of since the last pass.
async fn tell_upgrade_failures(links: &Links, s: &crate::swarm::Swarm) -> Result<(), Error> {
    let failures = links.take_upgrade_failures();
    if failures.is_empty() {
        return Ok(());
    }
    let key = {
        let db = s.db.lock().unwrap_or_else(PoisonError::into_inner);
        crate::store::workspaces::host_workspace(&db, &s.env, "OVERLORD_UPGRADE_WORKSPACE")?
    };
    if key.is_empty() {
        return Ok(());
    }
    for failure in &failures {
        let (subject, body) = upgrade_failure_notice(failure);
        let notice = crate::notice::Notice {
            tag: "node",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        if let Err(e) = crate::notice::tell_main(s.notify.as_ref(), &s.db, &key, &notice).await {
            tracing::warn!(
                "nodes: {subject}: the main session was not told: {}",
                e.message()
            );
        }
    }
    Ok(())
}

impl crate::daemon::boot::Pass for NodesPass {
    fn run<'a>(&'a mut self, s: &'a crate::swarm::Swarm) -> crate::rpc::backend::BoxFuture<'a, ()> {
        Box::pin(async move {
            tell_upgrade_failures(&self.links, s).await?;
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
