//! The sessions the central placed on its nodes, as the central knows them (docs/design/distributed-overlord,
//! README sections 4 and 8): which node runs each, in which replica, its home and label, and its status and agent
//! events as the node's `event` frames report them.
//!
//! Only the central places a session ([`PlacedSessions::place`]): an event of a session the central did not place on
//! that node is dropped, whatever the node says, so no node can take a session of the central's. Placements are kept in
//! the db ([`store`]) as they change and read back when the central starts ([`PlacedSessions::load`]): a restarted
//! central reaches a node's sessions again, parked or not, and takes their events after the last `seq` it saved. The
//! `seq` of a session's last agent event is saved in batches ([`PlacedSessions::flush_events_through`]); its status,
//! park, stop and home at once.
//!
//! A session's events are taken in its own `seq` order: one at or below the last taken is a duplicate and dropped. A
//! node numbers a session's events from 1 each time it starts reporting it (its process started), so an event 1 starts
//! the session's count again.
//!
//! A session whose node went silent or was revoked is parked ([`PlacedSessions::park_node`], README section 10): it
//! keeps its placement, its last status and the `seq` of its last event, and waits for the user's choice
//! ([`OfflineChoice`]). A silent node's sessions resume where they stood once it is back
//! ([`PlacedSessions::resume_node`]); a revoked node's never do. A session the user fails while its node sleeps is no
//! longer placed, and is listed until its child is stopped on the node back ([`PlacedSessions::abandoned`]).
//!
//! What watches a session ([`PlacedSessions::watch`]) gets a `hello`, then each agent event as it comes, then a `reset`
//! when the session's child stops or changes.
//!
//! Locks are taken in one order: the sessions, then the abandoned set, then the db.

pub(crate) mod store;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use overlord_core::Error;
use overlord_db::Db;
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{EventBody, NodeId, SessionEvent};
use rusqlite::Connection;
use tokio::sync::mpsc::{UnboundedSender, WeakUnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use super::offline::{OfflineChoice, ParkReason, Parked};
use crate::rpc::backend::WatchStream;
use crate::rpc::watch::{Queue, WatchFrame};

/// What becomes of a placement once its node reports its child stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterStop {
    /// A stop: the session is no longer placed.
    Forget,
    /// A stop for a relaunch: it stays placed for its next start, on the same node and replica.
    Keep,
}

/// A placement's identity within this central process, independent of status, home and node name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlacementId(u64);

/// One spawn attempt on a placement that can be reused by later starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpawnAttempt(u64);

#[derive(Debug)]
struct PendingSpawn {
    attempt: SpawnAttempt,
    previous: Option<SessionStatus>,
}

/// Only a move that still owns its destination can restore this source placement.
#[derive(Debug)]
pub(crate) struct Relocation {
    previous: Option<Placed>,
    pub(crate) destination: Option<PlacementId>,
}

/// One placed session.
#[derive(Debug)]
struct Placed {
    id: PlacementId,
    node: NodeId,
    node_name: String,
    replica: String,
    cwd: Option<String>,
    label: String,
    status: Option<SessionStatus>,
    pending_spawn: Option<PendingSpawn>,
    /// A stop the central sent: it ends when the node reports the child not running.
    stopping: Option<AfterStop>,
    /// The caller of a confirmed stop, tied to this placement, not to the session name alone.
    retirement: Option<oneshot::Sender<Result<(), Error>>>,
    /// Its node went silent or was revoked.
    parked: Option<Parked>,
    /// The `seq` of the last event taken.
    events_through: u64,
    /// The `events_through` its row holds.
    saved_events_through: u64,
    watchers: Vec<UnboundedSender<WatchFrame>>,
    /// The `seq` of the last agent event handed to the watchers.
    watch_seq: u64,
}

impl Placed {
    fn new(node: NodeId, node_name: &str, replica: &str) -> Placed {
        Placed {
            // Loaded rows predate any in-flight move in this process.
            id: PlacementId(0),
            node,
            node_name: node_name.to_owned(),
            replica: replica.to_owned(),
            cwd: None,
            label: String::new(),
            status: None,
            pending_spawn: None,
            stopping: None,
            retirement: None,
            parked: None,
            events_through: 0,
            saved_events_through: 0,
            watchers: Vec::new(),
            watch_seq: 0,
        }
    }

    /// Tell every watcher `frame`; the ones gone are dropped.
    fn tell(&mut self, frame: &WatchFrame) {
        self.watchers.retain(|w| w.send(frame.clone()).is_ok());
    }

    fn reset(&mut self, reason: &str) {
        let frame = WatchFrame::Reset {
            reason: reason.to_owned(),
        };
        self.tell(&frame);
        self.watchers.clear();
    }
}

/// A placed session as the central knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedView {
    pub session: String,
    pub node: NodeId,
    /// The node's name (`laptop-work-fpwffdbk`): the session's node badge.
    pub node_name: String,
    /// Where it runs on the node, relative to the node's home.
    pub replica: String,
    pub cwd: Option<String>,
    pub label: String,
    /// Its child's status, from the node's last `status` event; `None` before the first.
    pub status: Option<SessionStatus>,
    /// A stop the central sent, until the node reports the child not running.
    pub stopping: Option<AfterStop>,
    /// Its node went silent or was revoked: since when, why, and the user's choice.
    pub parked: Option<Parked>,
}

type Sessions = Mutex<BTreeMap<String, Placed>>;

/// Remove just this watch when its stream is dropped, without keeping the placement or the channel alive.
struct Unwatch {
    sessions: Weak<Sessions>,
    name: String,
    sender: WeakUnboundedSender<WatchFrame>,
}

impl Drop for Unwatch {
    fn drop(&mut self) {
        if let (Some(sessions), Some(sender)) = (self.sessions.upgrade(), self.sender.upgrade())
            && let Some(placed) = crate::locks::lock(&sessions).get_mut(&self.name)
        {
            placed.watchers.retain(|other| !other.same_channel(&sender));
        }
    }
}

/// Every session placed on a node, by name, kept in the db.
#[derive(Debug)]
pub struct PlacedSessions {
    sessions: Arc<Sessions>,
    next_id: AtomicU64,
    /// Sessions the user failed while their node slept, each with that node: their child there is stopped once it is
    /// back. One session may be failed on several nodes in turn.
    abandoned: Mutex<BTreeSet<(String, NodeId)>>,
    db: Arc<Mutex<Db>>,
}

impl PlacedSessions {
    /// The placements and abandoned sessions `db` holds, kept there from now on.
    pub fn load(db: Arc<Mutex<Db>>) -> Result<PlacedSessions, Error> {
        let (rows, abandoned) = {
            let db = crate::locks::lock(&db);
            (store::placements(&db)?, store::abandoned(&db)?)
        };
        Ok(PlacedSessions {
            sessions: Arc::new(Mutex::new(
                rows.into_iter()
                    .map(|row| (row.session, row.placed))
                    .collect(),
            )),
            next_id: AtomicU64::new(1),
            abandoned: Mutex::new(abandoned.into_iter().collect()),
            db,
        })
    }

    fn sessions(&self) -> MutexGuard<'_, BTreeMap<String, Placed>> {
        crate::locks::lock(&self.sessions)
    }

    fn abandoned_set(&self) -> MutexGuard<'_, BTreeSet<(String, NodeId)>> {
        crate::locks::lock(&self.abandoned)
    }

    /// `write` in one transaction of the db.
    fn write(&self, write: impl FnOnce(&Connection) -> Result<(), Error>) -> Result<(), Error> {
        crate::locks::lock(&self.db).tx(write)
    }

    /// [`PlacedSessions::write`] for a change already made in memory: whether it was saved. A failure is logged, and a
    /// restarted central reads the row as it last was.
    fn persist(&self, what: &str, write: impl FnOnce(&Connection) -> Result<(), Error>) -> bool {
        match self.write(write) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("nodes: {what} not saved: {}", e.message());
                false
            }
        }
    }

    /// Save `session`'s row as `placed` stands; its saved `seq` moves only once the row holds it.
    fn persist_one(&self, session: &str, placed: &mut Placed) {
        let through = placed.events_through;
        if self.persist(&format!("session {session}'s placement"), |c| {
            store::save(c, session, placed)
        }) {
            placed.saved_events_through = through;
        }
    }

    fn view(session: &str, placed: &Placed) -> PlacedView {
        PlacedView {
            session: session.to_owned(),
            node: placed.node.clone(),
            node_name: placed.node_name.clone(),
            replica: placed.replica.clone(),
            cwd: placed.cwd.clone(),
            label: placed.label.clone(),
            status: placed.status.clone(),
            stopping: placed.stopping,
            parked: placed.parked,
        }
    }

    /// `session` runs on `node` from now on, in `replica`. A placement is replaced only once its node reported its
    /// child not running: while its spawn may be in flight (no status yet), it runs, it is stopping or it is parked,
    /// the session would run on two nodes, one of them out of reach. Refused too on the node where the user failed
    /// the session while it slept, until its old child is stopped there, and when its row cannot be written.
    pub fn place(
        &self,
        session: &str,
        node: &NodeId,
        node_name: &str,
        replica: &str,
    ) -> Result<(), Error> {
        let mut sessions = self.sessions();
        Self::check_replaceable(session, sessions.get(session))?;
        let placed = self.new_placement(session, node, node_name, replica)?;
        self.write(|c| store::save(c, session, &placed))?;
        sessions.insert(session.to_owned(), placed);
        Ok(())
    }

    fn check_replaceable(session: &str, placed: Option<&Placed>) -> Result<(), Error> {
        if let Some(placed) = placed {
            let on = &placed.node_name;
            let why = match (placed.parked, placed.stopping, &placed.status) {
                (Some(parked), _, _) => Some(format!(
                    "session {session} is parked: node {on} is {}; `overlord node choose {session} --choice fail` first",
                    asleep_or_revoked(parked.reason)
                )),
                (None, Some(_), _) => Some(format!(
                    "session {session} is stopping on node {on}: place it again once its node reports it stopped"
                )),
                (None, None, Some(status)) if status.running => {
                    Some(format!("session {session} runs on node {on} already"))
                }
                (None, None, Some(_)) => None,
                (None, None, None) if placed.pending_spawn.is_some() => Some(format!(
                    "session {session}'s spawn on node {on} may be under way"
                )),
                (None, None, None) => Some(format!(
                    "session {session} is placed on node {on}, which has not reported it yet (its spawn may be under way): `overlord node stop {session}` first"
                )),
            };
            if let Some(why) = why {
                return Err(Error::refused(why));
            }
        }
        Ok(())
    }

    fn new_placement(
        &self,
        session: &str,
        node: &NodeId,
        node_name: &str,
        replica: &str,
    ) -> Result<Placed, Error> {
        if self
            .abandoned_set()
            .contains(&(session.to_owned(), node.clone()))
        {
            return Err(Error::refused(format!(
                "session {session} was failed while node {node_name} slept: its child there is stopped once the node is back, then it may be placed on it again"
            )));
        }
        let mut placed = Placed::new(node.clone(), node_name, replica);
        placed.id = PlacementId(self.next_id.fetch_add(1, Ordering::Relaxed));
        Ok(placed)
    }

    pub(crate) fn claimed(&self, session: &str) -> Option<(PlacementId, PlacedView)> {
        self.sessions()
            .get(session)
            .map(|placed| (placed.id, Self::view(session, placed)))
    }

    pub(crate) fn has_claim(&self, session: &str, expected: Option<PlacementId>) -> bool {
        self.sessions().get(session).map(|p| p.id) == expected
    }

    /// Pin the exact claim before sending a spawn. Save a status-less projection so the old stopped status
    /// does not make the child replaceable if the central restarts before it learns what happened.
    pub(crate) fn reserve_spawn(
        &self,
        session: &str,
        claim: PlacementId,
    ) -> Result<SpawnAttempt, Error> {
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .filter(|p| p.id == claim)
            .ok_or_else(|| {
                Error::refused(format!("{session}'s placement changed before its spawn"))
            })?;
        if placed.pending_spawn.is_some()
            || placed.parked.is_some()
            || placed.stopping.is_some()
            || placed.status.as_ref().is_some_and(|s| s.running)
        {
            return Err(Error::refused(format!(
                "rpc {session} cannot start on node {}: its placement is parked, running, stopping, or already starting",
                placed.node_name
            )));
        }
        let previous = placed.status.take();
        if previous.is_some() {
            if let Err(e) = self.write(|c| store::save(c, session, placed)) {
                placed.status = previous;
                return Err(e);
            }
            placed.saved_events_through = placed.events_through;
        }
        let attempt = SpawnAttempt(self.next_id.fetch_add(1, Ordering::Relaxed));
        placed.pending_spawn = Some(PendingSpawn { attempt, previous });
        Ok(attempt)
    }

    /// Restore the previous status only when the exact attempt definitely did not reach a child.
    pub(crate) fn spawn_refused(
        &self,
        session: &str,
        claim: PlacementId,
        attempt: SpawnAttempt,
        remote_refusal: bool,
    ) {
        if let Some(placed) = self.sessions().get_mut(session)
            && placed.id == claim
            && placed
                .pending_spawn
                .as_ref()
                .is_some_and(|p| p.attempt == attempt)
            && let Some(pending) = placed.pending_spawn.take()
        {
            placed.status = pending
                .previous
                .or_else(|| remote_refusal.then(|| SessionStatus::not_running(None)));
            self.persist_one(session, placed);
        }
    }

    /// Run final move bookkeeping only while its destination claim is current (sessions lock before db).
    pub(crate) fn with_claim<T>(
        &self,
        session: &str,
        expected: Option<PlacementId>,
        finish: impl FnOnce() -> T,
    ) -> Option<T> {
        let sessions = self.sessions();
        (sessions.get(session).map(|p| p.id) == expected).then(finish)
    }

    /// Replace the move's stopped source placement, or remove it for a move to this machine.
    pub(crate) fn relocate(
        &self,
        session: &str,
        source: Option<PlacementId>,
        to: Option<(&NodeId, &str, &str)>,
    ) -> Result<Relocation, Error> {
        let mut sessions = self.sessions();
        let current = sessions.get(session);
        if current.map(|p| p.id) != source {
            return Err(Error::refused(format!(
                "{session}'s placement changed during the move"
            )));
        }
        Self::check_replaceable(session, current)?;
        let placed = to
            .map(|(node, name, replica)| self.new_placement(session, node, name, replica))
            .transpose()?;
        self.write(|c| match &placed {
            Some(placed) => store::save(c, session, placed),
            None => store::delete(c, session),
        })?;
        let destination = placed.as_ref().map(|p| p.id);
        let previous = match placed {
            Some(placed) => sessions.insert(session.to_owned(), placed),
            None => sessions.remove(session),
        };
        Ok(Relocation {
            previous,
            destination,
        })
    }

    /// Only after a definite non-start: restore the old placement and row if the move's exact destination remains.
    pub(crate) fn undo_relocation(&self, session: &str, moved: Relocation) -> Result<bool, Error> {
        let mut sessions = self.sessions();
        let current = sessions.get(session);
        if current.map(|p| p.id) != moved.destination
            || current.is_some_and(|p| {
                p.pending_spawn.is_some()
                    || p.stopping.is_some()
                    || p.status.as_ref().is_some_and(|s| s.running)
            })
        {
            return Ok(false);
        }
        self.write(|c| match &moved.previous {
            Some(previous) => store::save(c, session, previous),
            None => store::delete(c, session),
        })?;
        let gone = match moved.previous {
            Some(previous) => sessions.insert(session.to_owned(), previous),
            None => sessions.remove(session),
        };
        if let Some(mut gone) = gone {
            gone.reset("the move did not start the session on this node");
        }
        Ok(true)
    }

    pub fn get(&self, session: &str) -> Option<PlacedView> {
        self.sessions()
            .get(session)
            .map(|placed| PlacedSessions::view(session, placed))
    }

    /// Every placed session, by name.
    pub fn all(&self) -> Vec<PlacedView> {
        self.sessions()
            .iter()
            .map(|(session, placed)| PlacedSessions::view(session, placed))
            .collect()
    }

    /// Record `session`'s home and label; false when it is not placed.
    pub fn home(&self, session: &str, cwd: &str, label: &str) -> bool {
        self.home_if(session, cwd, label, None)
    }

    pub(crate) fn home_if(
        &self,
        session: &str,
        cwd: &str,
        label: &str,
        expected: Option<PlacementId>,
    ) -> bool {
        let mut sessions = self.sessions();
        let Some(placed) = sessions
            .get_mut(session)
            .filter(|p| expected.is_none_or(|id| p.id == id))
        else {
            return false;
        };
        placed.cwd = Some(cwd.to_owned());
        label.clone_into(&mut placed.label);
        self.persist_one(session, placed);
        true
    }

    /// `session`'s new label; false when it is not placed.
    pub fn rename(&self, session: &str, label: &str) -> bool {
        let mut sessions = self.sessions();
        let Some(placed) = sessions.get_mut(session) else {
            return false;
        };
        label.clone_into(&mut placed.label);
        self.persist_one(session, placed);
        true
    }

    /// `session` is no longer placed: its watchers are reset.
    pub fn forget(&self, session: &str) {
        let mut sessions = self.sessions();
        if let Some(mut placed) = sessions.remove(session) {
            placed.reset("the session stopped");
            self.persist(&format!("session {session}'s end"), |c| {
                store::delete(c, session)
            });
        }
    }

    /// Forget `session`'s placement when its spawn never reached a child: refused while the node reports its child
    /// running, while a stop is under way and while it is parked, where a child may run on the node. Nothing to do when
    /// it is not placed.
    pub fn unplace(&self, session: &str) -> Result<(), Error> {
        let mut sessions = self.sessions();
        let Some(placed) = sessions.get(session) else {
            return Ok(());
        };
        let on = &placed.node_name;
        if placed.status.as_ref().is_some_and(|s| s.running)
            || placed.pending_spawn.is_some()
            || placed.stopping.is_some()
            || placed.parked.is_some()
        {
            return Err(Error::refused(format!(
                "session {session}'s child may run on node {on}: `overlord node stop {session}` ends it"
            )));
        }
        self.write(|c| store::delete(c, session))?;
        sessions.remove(session);
        Ok(())
    }

    /// Park every session placed on `node`, for `reason`, at `now`: the sessions parked now. A session parked already
    /// keeps its park, but a revocation turns a silent park into a revoked one. A revoked node's watchers are reset,
    /// and its abandoned sessions dropped: it never comes back to stop them.
    pub fn park_node(&self, node: &NodeId, reason: ParkReason, now: f64) -> Vec<String> {
        let mut sessions = self.sessions();
        let mut parked = Vec::new();
        for (session, placed) in sessions.iter_mut().filter(|(_, p)| &p.node == node) {
            if let Some(park) = &mut placed.parked {
                if reason == ParkReason::Revoked && park.reason != ParkReason::Revoked {
                    park.reason = ParkReason::Revoked;
                    parked.push(session.clone());
                }
            } else {
                placed.parked = Some(Parked {
                    since: now,
                    reason,
                    choice: OfflineChoice::Wait,
                    events_through: placed.events_through,
                });
                parked.push(session.clone());
            }
            if reason == ParkReason::Revoked {
                placed.reset("the session's node was revoked");
            }
        }
        for session in &parked {
            if let Some(placed) = sessions.get_mut(session) {
                self.persist_one(session, placed);
            }
        }
        if reason == ParkReason::Revoked {
            self.abandoned_set().retain(|(_, on)| on != node);
            self.persist(&format!("node {}'s abandoned sessions", node.0), |c| {
                store::unabandon_node(c, node)
            });
        }
        parked
    }

    /// Every session parked as silent on `node` takes frames again: its node is back. The sessions resumed.
    pub fn resume_node(&self, node: &NodeId) -> Vec<String> {
        let mut sessions = self.sessions();
        let mut resumed = Vec::new();
        for (session, placed) in sessions.iter_mut().filter(|(_, p)| &p.node == node) {
            if placed
                .parked
                .is_some_and(|park| park.reason == ParkReason::Silent)
            {
                placed.parked = None;
                self.persist_one(session, placed);
                resumed.push(session.clone());
            }
        }
        resumed
    }

    /// The user's choice for the parked `session`: the placement after it. Wait keeps it parked (refused for a
    /// revoked node, which never comes back); move is refused, as a move reads the transcript off its node
    /// ([`super::r#move`]), which is away; fail forgets the
    /// placement, and on a silent node lists the session until its child is stopped there: both before the sessions
    /// are let go, so no placement on that node slips in between.
    pub fn choose(&self, session: &str, choice: OfflineChoice) -> Result<PlacedView, Error> {
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .ok_or_else(|| Error::refused(format!("rpc {session} is not placed on a node")))?;
        let on = placed.node_name.clone();
        let Some(park) = placed.parked.as_mut() else {
            return Err(Error::refused(format!(
                "rpc {session} is not parked: node {on} is online; a choice is for a session whose node went silent or was revoked"
            )));
        };
        match choice {
            OfflineChoice::Move => Err(Error::refused(format!(
                "rpc {session} cannot move off node {on} while it is away: a move reads its transcript off the node. Choose wait, then `overlord node move {session} --to <node or central>` once node {on} is back; or fail"
            ))),
            OfflineChoice::Wait if park.reason == ParkReason::Revoked => Err(Error::refused(
                format!("node {on} was revoked: rpc {session} never resumes; choose fail"),
            )),
            OfflineChoice::Wait => {
                park.choice = OfflineChoice::Wait;
                self.persist_one(session, placed);
                Ok(PlacedSessions::view(session, placed))
            }
            OfflineChoice::Fail => {
                let silent = park.reason == ParkReason::Silent;
                let mut view = PlacedSessions::view(session, placed);
                if let Some(park) = view.parked.as_mut() {
                    park.choice = OfflineChoice::Fail;
                }
                self.write(|c| {
                    store::delete(c, session)?;
                    if silent {
                        store::abandon(c, session, &view.node)?;
                    }
                    Ok(())
                })?;
                if silent {
                    self.abandoned_set()
                        .insert((session.to_owned(), view.node.clone()));
                }
                if let Some(mut gone) = sessions.remove(session) {
                    gone.reset("the user failed the session");
                }
                Ok(view)
            }
        }
    }

    /// The sessions failed while their node slept, each with that node.
    pub fn abandoned(&self) -> Vec<(String, NodeId)> {
        self.abandoned_set().iter().cloned().collect()
    }

    /// The failed `session`'s child is stopped on `node`.
    pub fn stopped_abandoned(&self, session: &str, node: &NodeId) {
        self.abandoned_set()
            .remove(&(session.to_owned(), node.clone()));
        self.persist(
            &format!("session {session}'s stop on node {}", node.0),
            |c| store::unabandon(c, session, node),
        );
    }

    /// The central sends `session`'s node a stop: until the node reports the child not running, the session is
    /// neither placed again nor started; then `after` says what becomes of it. False when it is not placed.
    pub fn stopping(&self, session: &str, after: AfterStop) -> bool {
        self.stopping_if(session, after, None)
    }

    pub(crate) fn stopping_if(
        &self,
        session: &str,
        after: AfterStop,
        expected: Option<PlacementId>,
    ) -> bool {
        let mut sessions = self.sessions();
        let Some(placed) = sessions.get_mut(session).filter(|p| {
            expected.is_none_or(|id| p.id == id)
                && p.retirement.as_ref().is_none_or(oneshot::Sender::is_closed)
        }) else {
            return false;
        };
        placed.retirement = None;
        placed.stopping = Some(after);
        self.persist_one(session, placed);
        true
    }

    /// Install the receipt before sending the stop, so a report can arrive before delivery is acknowledged.
    pub(crate) fn begin_retirement(
        &self,
        session: &str,
        claim: PlacementId,
    ) -> Result<oneshot::Receiver<Result<(), Error>>, Error> {
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .filter(|p| p.id == claim)
            .ok_or_else(|| Error::refused(format!("{session}: home changed before retirement")))?;
        if placed.stopping.is_some()
            && !placed
                .retirement
                .as_ref()
                .is_some_and(oneshot::Sender::is_closed)
        {
            return Err(Error::refused(format!(
                "{session}: a stop is already in progress"
            )));
        }
        let (send, receive) = oneshot::channel();
        placed.stopping = Some(AfterStop::Forget);
        placed.retirement = Some(send);
        self.persist_one(session, placed);
        Ok(receive)
    }

    /// Keep a replacement from taking the name between validating the retirement claim and enqueueing its stop.
    pub(crate) fn with_retirement<T>(
        &self,
        session: &str,
        claim: PlacementId,
        enqueue: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let sessions = self.sessions();
        if !sessions.get(session).is_some_and(|placed| {
            placed.id == claim
                && placed.parked.is_none()
                && placed
                    .retirement
                    .as_ref()
                    .is_some_and(|receipt| !receipt.is_closed())
        }) {
            return Err(Error::refused(format!(
                "{session}: home changed before the retirement stop was sent"
            )));
        }
        let result = enqueue();
        drop(sessions);
        result
    }

    /// The node definitely did not take this retirement stop. A lost delivery answer is not this case.
    pub(crate) fn cancel_retirement(&self, session: &str, claim: PlacementId) {
        if let Some(placed) = self.sessions().get_mut(session)
            && placed.id == claim
            && placed.retirement.take().is_some()
        {
            placed.stopping = None;
            self.persist_one(session, placed);
        }
    }

    /// The stop never reached `session`'s node: it stays as it was.
    pub fn stop_failed(&self, session: &str) {
        self.stop_failed_if(session, None);
    }

    pub(crate) fn stop_failed_if(&self, session: &str, expected: Option<PlacementId>) {
        if let Some(placed) = self.sessions().get_mut(session)
            && expected.is_none_or(|id| placed.id == id)
            && placed.retirement.is_none()
        {
            placed.stopping = None;
            self.persist_one(session, placed);
        }
    }

    /// `session`'s node refused its spawn: no child runs, and the session may be placed again.
    #[cfg(test)]
    fn not_started(&self, session: &str) {
        if let Some((claim, _)) = self.claimed(session)
            && let Ok(attempt) = self.reserve_spawn(session, claim)
        {
            self.spawn_refused(session, claim, attempt, true);
        }
    }

    /// Save the `seq` of every session's last event its row does not hold yet.
    pub fn flush_events_through(&self) {
        let mut sessions = self.sessions();
        let behind: Vec<(String, u64)> = sessions
            .iter()
            .filter(|(_, p)| p.events_through != p.saved_events_through)
            .map(|(session, p)| (session.clone(), p.events_through))
            .collect();
        if behind.is_empty() {
            return;
        }
        let saved = store::save_events_through(&crate::locks::lock(&self.db), &behind);
        match saved {
            Ok(()) => {
                for (session, through) in behind {
                    if let Some(placed) = sessions.get_mut(&session) {
                        placed.saved_events_through = through;
                    }
                }
            }
            Err(e) => tracing::warn!(
                "nodes: the sessions' last event seqs not saved: {}",
                e.message()
            ),
        }
    }

    /// One `event` of `node`'s, in its session's `seq` order; dropped unless the central placed that session on it.
    /// What the central's copy of the session's file needs of it comes back ([`EventTaken`]).
    pub fn event(&self, node: &NodeId, node_name: &str, body: EventBody) -> EventTaken {
        let mut sessions = self.sessions();
        let Some(placed) = sessions
            .get_mut(&body.session)
            .filter(|placed| &placed.node == node)
        else {
            tracing::warn!(
                "node {node_name}: an event of session {}, which the central did not place on it: dropped",
                body.session
            );
            return EventTaken::Nothing;
        };
        // Status has no spawn identity. While a spawn may still be in flight, a stopped report
        // cannot prove it did not start, and a reset must not replay a pre-spawn running report.
        if placed.pending_spawn.is_some()
            && matches!(&body.event, SessionEvent::Status { status } if !status.running)
        {
            return EventTaken::Nothing;
        }
        if body.seq == 1 && placed.pending_spawn.is_none() {
            placed.events_through = 0;
        }
        if body.seq <= placed.events_through {
            return EventTaken::Nothing;
        }
        placed.events_through = body.seq;
        match body.event {
            SessionEvent::Status { status } => {
                placed.pending_spawn = None;
                let before = placed.status.as_ref().and_then(|s| s.pid);
                if before.is_some() && (!status.running || status.pid != before) {
                    placed.reset("the session's child stopped or changed");
                }
                if !status.running && placed.stopping.take() == Some(AfterStop::Forget) {
                    if let Some(receipt) = placed.retirement.take() {
                        let deleted = self.write(|c| store::delete(c, &body.session));
                        if deleted.is_ok() {
                            placed.reset("the session stopped");
                            sessions.remove(&body.session);
                        } else {
                            placed.status = Some(status);
                        }
                        // The caller can have timed out; the status still closes the home.
                        drop(receipt.send(deleted));
                    } else {
                        placed.reset("the session stopped");
                        sessions.remove(&body.session);
                        self.persist(&format!("session {}'s end", body.session), |c| {
                            store::delete(c, &body.session)
                        });
                    }
                    return EventTaken::Nothing;
                }
                let file = status.session.clone().filter(|f| !f.is_empty());
                placed.status = Some(status);
                self.persist_one(&body.session, placed);
                if let Some(file) = file {
                    return EventTaken::File {
                        session: body.session,
                        file,
                    };
                }
            }
            SessionEvent::Transcript { file, offset, data } => {
                return EventTaken::Transcript {
                    session: body.session,
                    file,
                    offset,
                    data,
                };
            }
            SessionEvent::Agent { pid, event } => {
                placed.watch_seq += 1;
                let frame = WatchFrame::Event {
                    pid,
                    seq: placed.watch_seq,
                    event,
                };
                placed.tell(&frame);
            }
            SessionEvent::AskWithdrawn { .. } => {}
        }
        EventTaken::Nothing
    }

    /// The session file each session placed on `node` last reported, by session: what the central keeps a copy of.
    pub fn files_on(&self, node: &NodeId) -> Vec<(String, String)> {
        self.sessions()
            .iter()
            .filter(|(_, placed)| &placed.node == node)
            .filter_map(|(session, placed)| {
                let file = placed.status.as_ref()?.session.clone()?;
                (!file.is_empty()).then(|| (session.clone(), file))
            })
            .collect()
    }

    /// Watch `session`'s agent: a `hello` now, its session file the one `local` names for the node's (the central's
    /// copy), else the node's; then its events as they come. Refused when it is not placed or its child does not run.
    pub fn watch(
        &self,
        session: &str,
        local: impl FnOnce(&str) -> Option<String>,
    ) -> Result<WatchStream, Error> {
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .ok_or_else(|| Error::refused(format!("rpc {session} is not placed on a node")))?;
        let Some(status) = placed.status.as_ref().filter(|s| s.running) else {
            return Err(Error::refused(format!("rpc {session} is not running")));
        };
        let (tx, rx) = unbounded_channel();
        let hello = WatchFrame::Hello {
            pid: status.pid.unwrap_or_default(),
            busy: status.settled != Some(true),
            queue: Queue::default(),
            session: status
                .session
                .as_deref()
                .map(|file| local(file).unwrap_or_else(|| file.to_owned())),
            resumed: false,
        };
        // The receiver is alive: the send cannot fail.
        let _ = tx.send(hello);
        let guard = Unwatch {
            sessions: Arc::downgrade(&self.sessions),
            name: session.to_owned(),
            sender: tx.downgrade(),
        };
        placed.watchers.push(tx);
        Ok(WatchStream::new(rx, Box::new(guard)))
    }
}

/// What an `event` the central took means for its copy of the session's file ([`super::mirror`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventTaken {
    Nothing,
    /// A status naming the session file the node's child runs on.
    File {
        session: String,
        file: String,
    },
    /// A piece of that file.
    Transcript {
        session: String,
        file: String,
        offset: u64,
        data: String,
    },
}

/// How a parked session's node stands, in a sentence.
pub fn asleep_or_revoked(reason: ParkReason) -> &'static str {
    match reason {
        ParkReason::Silent => "asleep (silent)",
        ParkReason::Revoked => "revoked",
    }
}

#[cfg(test)]
mod tests;
