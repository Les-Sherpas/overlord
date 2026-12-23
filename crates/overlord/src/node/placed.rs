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
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};

use overlord_core::Error;
use overlord_db::Db;
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{EventBody, NodeId, SessionEvent};
use rusqlite::Connection;
use tokio::sync::mpsc::{UnboundedSender, WeakUnboundedSender, unbounded_channel};

use super::offline::{OfflineChoice, ParkReason, Parked};
use crate::rpc::backend::WatchStream;
use crate::rpc::watch::{Queue, WatchFrame};

/// What becomes of a placement after a stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterStop {
    /// Legacy stop: drop the placement on a stopped report, without confirming home removal.
    Forget,
    /// A stop for a relaunch: it stays placed for its next start, on the same node and replica.
    Keep,
}

/// A routing or review incarnation within this central process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlacementId(u64);

/// Identifies one reservation, independently of other stops of the same claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StopAttempt(u64);

pub(crate) enum PlacementCall {
    Spawn,
    Stop(StopAttempt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReviewPlacement {
    Start,
    Reply,
    Receipt,
}

#[derive(Debug, Clone, Copy)]
enum ReviewIncarnation {
    Active(PlacementId),
    Fenced,
    AwaitingChild,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum StopObservation {
    #[default]
    Awaiting,
    Stopped,
    Ambiguous,
}

impl StopObservation {
    /// A sparse report cannot erase the known identity; seeing a different child leaves this
    /// attempt unresolved rather than letting an old terminal report authorize removal.
    fn observe(&mut self, before: Option<&SessionStatus>, status: &SessionStatus) -> bool {
        if *self == Self::Ambiguous {
            return false;
        }
        // A terminal report does not supply its own identity: compare it to an
        // independently observed child within this routing claim.
        if !status.running && before.is_none_or(|before| before.pid.is_none()) {
            *self = Self::Awaiting;
            return false;
        }
        if let Some(before) = before {
            if before.pid.zip(status.pid).is_some_and(|(a, b)| a != b)
                || before
                    .session
                    .as_ref()
                    .zip(status.session.as_ref())
                    .is_some_and(|(a, b)| a != b)
            {
                *self = Self::Ambiguous;
                return false;
            }
            if (before.pid.is_some() && status.pid.is_none())
                || (before.session.is_some() && status.session.is_none())
            {
                *self = Self::Awaiting;
                return false;
            }
        }
        *self = if status.running {
            Self::Awaiting
        } else {
            Self::Stopped
        };
        true
    }
}

#[derive(Debug, Clone, Copy)]
enum StopAdmission {
    Reserved,
    Sent(StopObservation),
    Acknowledged(StopObservation),
}

#[derive(Debug, Clone, Copy)]
struct PendingStop {
    attempt: StopAttempt,
    admission: StopAdmission,
}

enum StopDisposition<'a> {
    Legacy(AfterStop),
    Member { workspace: &'a str, generation: i64 },
}

impl StopDisposition<'_> {
    fn after(&self) -> AfterStop {
        match self {
            Self::Legacy(after) => *after,
            Self::Member { .. } => AfterStop::Forget,
        }
    }
}

/// A stop lease. Dropping the caller releases its attempt, never an ACK's review fence.
pub(crate) struct NodeStop<'a> {
    placements: &'a PlacedSessions,
    session: &'a str,
    claim: PlacementId,
    attempt: StopAttempt,
    disposition: StopDisposition<'a>,
    finished: bool,
}

impl NodeStop<'_> {
    pub(crate) fn attempt(&self) -> StopAttempt {
        self.attempt
    }

    pub(crate) fn admitted(mut self, now: f64) -> Result<(), Error> {
        self.placements.finish_node_stop(&self, now)?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for NodeStop<'_> {
    fn drop(&mut self) {
        if !self.finished
            && let Some(placed) = self.placements.sessions().get_mut(self.session)
            && placed.id == self.claim
            && placed
                .pending_stop
                .is_some_and(|stop| stop.attempt == self.attempt)
        {
            placed.pending_stop = None;
        }
    }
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
    /// Durable routing disposition, settled by a qualified stopped status.
    stopping: Option<AfterStop>,
    routing_observation: StopObservation,
    pending_stop: Option<PendingStop>,
    /// An ACK fenced reviews, but its caller did not commit the disposition.
    stop_uncommitted: bool,
    review: ReviewIncarnation,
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
            stopping: None,
            routing_observation: StopObservation::Awaiting,
            pending_stop: None,
            stop_uncommitted: false,
            review: ReviewIncarnation::Active(PlacementId(0)),
            parked: None,
            events_through: 0,
            saved_events_through: 0,
            watchers: Vec::new(),
            watch_seq: 0,
        }
    }

    fn stopping(&self) -> bool {
        self.stopping.is_some() || self.pending_stop.is_some() || self.stop_uncommitted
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
    /// A stop the central sent, until it learns its outcome.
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
    fn persist_one(&self, session: &str, placed: &mut Placed) -> bool {
        let saved = self.persist(&format!("session {session}'s placement"), |c| {
            store::save(c, session, placed)
        });
        if saved {
            placed.saved_events_through = placed.events_through;
        }
        saved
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
            // Only a committed Forget hides the session from name-based status.
            stopping: placed
                .stopping
                .or_else(|| placed.stopping().then_some(AfterStop::Keep)),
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
            let why = match (placed.parked, placed.stopping(), &placed.status) {
                (Some(parked), _, _) => Some(format!(
                    "session {session} is parked: node {on} is {}; `overlord node choose {session} --choice fail` first",
                    asleep_or_revoked(parked.reason)
                )),
                (None, true, _) => Some(format!(
                    "session {session} is stopping on node {on}: place it again once its node reports it stopped"
                )),
                (None, false, Some(status)) if status.running => {
                    Some(format!("session {session} runs on node {on} already"))
                }
                (None, false, Some(_)) => None,
                (None, false, None) => Some(format!(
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
        placed.id = self.next_placement_id();
        placed.review = ReviewIncarnation::Active(placed.id);
        Ok(placed)
    }

    fn next_placement_id(&self) -> PlacementId {
        PlacementId(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn claimed(&self, session: &str) -> Option<(PlacementId, PlacedView)> {
        self.sessions()
            .get(session)
            .map(|placed| (placed.id, Self::view(session, placed)))
    }

    pub(crate) fn has_claim(&self, session: &str, expected: Option<PlacementId>) -> bool {
        self.sessions().get(session).map(|p| p.id) == expected
    }

    pub(crate) fn claimed_owner_review(
        &self,
        owner: &str,
    ) -> Result<(PlacementId, PlacedView), Error> {
        let sessions = self.sessions();
        let placed = sessions
            .get(owner)
            .ok_or_else(|| Error::refused(format!("rpc {owner} is not placed on a node")))?;
        let ReviewIncarnation::Active(incarnation) = placed.review else {
            return Err(Error::refused(format!(
                "{owner}'s placement has no active review incarnation"
            )));
        };
        Ok((incarnation, Self::view(owner, placed)))
    }

    /// Replies may replay before a silent park resumes. A stop revokes replies at its ACK, not
    /// at reservation or enqueue. A receipt can defer rather than wait behind a placement write.
    pub(crate) fn with_owner_review<T>(
        &self,
        owner: &str,
        incarnation: PlacementId,
        node: &NodeId,
        phase: ReviewPlacement,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let sessions = if phase == ReviewPlacement::Receipt {
            match self.sessions.try_lock() {
                Ok(sessions) => sessions,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    return Err(Error::internal("owner review placement is busy"));
                }
            }
        } else {
            self.sessions()
        };
        let start = phase == ReviewPlacement::Start;
        let allowed = sessions.get(owner).is_some_and(|placed| {
            matches!(placed.review, ReviewIncarnation::Active(id) if id == incarnation)
                && &placed.node == node
                && placed
                    .parked
                    .is_none_or(|park| !start && park.reason == ParkReason::Silent)
                && placed.stopping.is_none()
                && (!start || placed.pending_stop.is_none())
        });
        if !allowed {
            return Err(Error::refused(format!(
                "{owner}'s owner review placement changed"
            )));
        }
        op()
    }

    /// Enqueue only for the exact claim; a queued spawn invalidates a prior stopped projection.
    pub(crate) fn with_spawn<T>(
        &self,
        session: &str,
        claim: PlacementId,
        enqueue: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .filter(|p| p.id == claim)
            .ok_or_else(|| {
                Error::refused(format!("{session}'s placement changed before its spawn"))
            })?;
        if placed.parked.is_some() || placed.stopping() {
            return Err(Error::refused(format!(
                "rpc {session} cannot start on node {}: its placement is parked or stopping",
                placed.node_name
            )));
        }
        let sent = enqueue()?;
        let was_stopped = placed.status.as_ref().is_some_and(|status| !status.running);
        if was_stopped || matches!(placed.review, ReviewIncarnation::Fenced) {
            placed.review = ReviewIncarnation::AwaitingChild;
        }
        if was_stopped {
            placed.status = None;
            self.persist_one(session, placed);
        }
        Ok(sent)
    }

    /// The node refused admission of a spawn on this placement. An execution outcome is reported separately.
    pub(crate) fn spawn_refused(&self, session: &str, claim: PlacementId) {
        if let Some(placed) = self.sessions().get_mut(session)
            && placed.id == claim
            && placed.status.is_none()
            && placed.parked.is_none()
            && !placed.stopping()
        {
            placed.status = Some(SessionStatus::not_running(None));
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
            || current.is_some_and(|p| p.stopping() || p.status.as_ref().is_some_and(|s| s.running))
        {
            return Ok(false);
        }
        self.write(|c| match &moved.previous {
            Some(previous) => store::save(c, session, previous),
            None => store::delete(c, session),
        })?;
        let gone = match moved.previous {
            Some(mut previous) => {
                // Restore the move's routing claim for recovery, never its old review authority.
                previous.review = ReviewIncarnation::Fenced;
                sessions.insert(session.to_owned(), previous)
            }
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
    #[cfg(test)]
    pub fn forget(&self, session: &str) {
        self.forget_if(session, None);
    }

    pub(crate) fn forget_if(&self, session: &str, expected: Option<PlacementId>) {
        let mut sessions = self.sessions();
        if expected.is_none_or(|expected| sessions.get(session).is_some_and(|p| p.id == expected))
            && let Some(mut placed) = sessions.remove(session)
        {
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
            || placed.stopping()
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

    pub(crate) fn begin_legacy_stop<'a>(
        &'a self,
        session: &'a str,
        claim: PlacementId,
        after: AfterStop,
    ) -> Result<NodeStop<'a>, Error> {
        self.begin_stop(session, claim, |_| Ok(StopDisposition::Legacy(after)))
    }

    /// Capture the durable membership generation while the exact routing claim is held.
    pub(crate) fn begin_node_stop<'a>(
        &'a self,
        session: &'a str,
        claim: PlacementId,
        workspace: &'a str,
    ) -> Result<NodeStop<'a>, Error> {
        self.begin_stop(session, claim, |placed| {
            let db = crate::locks::lock(&self.db);
            let generation = crate::store::sessions::node_member_generation(
                &db,
                workspace,
                session,
                &placed.node_name,
            )?
            .ok_or_else(|| {
                Error::refused(format!(
                    "{session}: node membership changed before the stop"
                ))
            })?;
            Ok(StopDisposition::Member {
                workspace,
                generation,
            })
        })
    }

    fn begin_stop<'a>(
        &'a self,
        session: &'a str,
        claim: PlacementId,
        disposition: impl FnOnce(&Placed) -> Result<StopDisposition<'a>, Error>,
    ) -> Result<NodeStop<'a>, Error> {
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .filter(|p| p.id == claim && p.parked.is_none())
            .ok_or_else(|| {
                Error::refused(format!("{session}: placement changed before the node stop"))
            })?;
        if placed.pending_stop.is_some() {
            return Err(Error::refused(format!(
                "{session}: a node stop is already in progress"
            )));
        }
        let disposition = disposition(placed)?;
        let attempt = StopAttempt(self.next_id.fetch_add(1, Ordering::Relaxed));
        placed.pending_stop = Some(PendingStop {
            attempt,
            admission: StopAdmission::Reserved,
        });
        Ok(NodeStop {
            placements: self,
            session,
            claim,
            attempt,
            disposition,
            finished: false,
        })
    }

    pub(crate) fn with_stop<T>(
        &self,
        session: &str,
        claim: PlacementId,
        attempt: StopAttempt,
        enqueue: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut sessions = self.sessions();
        let stop = sessions
            .get_mut(session)
            .filter(|p| p.id == claim && p.parked.is_none())
            .and_then(|p| p.pending_stop.as_mut())
            .filter(|stop| {
                stop.attempt == attempt && matches!(stop.admission, StopAdmission::Reserved)
            })
            .ok_or_else(|| {
                Error::refused(format!(
                    "{session}: placement changed before the node stop was sent"
                ))
            })?;
        let frame = enqueue()?;
        stop.admission = StopAdmission::Sent(StopObservation::Awaiting);
        Ok(frame)
    }

    /// Fence this review incarnation in receive order without touching the database.
    pub(crate) fn acknowledge_stop(
        &self,
        session: &str,
        claim: PlacementId,
        attempt: StopAttempt,
    ) -> Result<(), Error> {
        let changed = || {
            Error::refused(format!(
                "{session}: placement or attempt changed before the node stop was acknowledged"
            ))
        };
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .filter(|p| {
                p.id == claim
                    && p.parked
                        .is_none_or(|park| park.reason == ParkReason::Silent)
            })
            .ok_or_else(changed)?;
        let stop = placed
            .pending_stop
            .as_mut()
            .filter(|stop| stop.attempt == attempt)
            .ok_or_else(changed)?;
        let StopAdmission::Sent(observation) = stop.admission else {
            return Err(changed());
        };
        stop.admission = StopAdmission::Acknowledged(observation);
        placed.review = ReviewIncarnation::Fenced;
        placed.stop_uncommitted = true;
        placed.routing_observation = observation;
        Ok(())
    }

    /// Commit only the acknowledged disposition; a transport ACK does not prove child exit.
    fn finish_node_stop(&self, stop: &NodeStop<'_>, now: f64) -> Result<(), Error> {
        let session = stop.session;
        let mut sessions = self.sessions();
        let placed = sessions
            .get_mut(session)
            .filter(|p| {
                p.id == stop.claim
                    && p.parked
                        .is_none_or(|park| park.reason == ParkReason::Silent)
            })
            .ok_or_else(|| {
                Error::refused(format!("{session}: placement changed during the node stop"))
            })?;
        let Some(PendingStop {
            attempt,
            admission: StopAdmission::Acknowledged(observation),
        }) = placed.pending_stop
        else {
            return Err(Error::refused(format!(
                "{session}: the node stop was not acknowledged"
            )));
        };
        if attempt != stop.attempt {
            return Err(Error::refused(format!(
                "{session}: the node stop attempt changed"
            )));
        }
        let after = stop.disposition.after();
        let stopped = observation == StopObservation::Stopped;
        let forget = stopped && after == AfterStop::Forget;
        let prior = std::mem::replace(&mut placed.stopping, (!stopped).then_some(after));
        let saved = self.write(|c| {
            if let StopDisposition::Member {
                workspace,
                generation,
            } = &stop.disposition
            {
                crate::store::sessions::retire_node_session_in(
                    c,
                    workspace,
                    session,
                    &placed.node_name,
                    *generation,
                    now,
                )?;
            }
            if forget {
                store::delete(c, session)
            } else {
                store::save(c, session, placed)
            }
        });
        if let Err(e) = saved {
            placed.stopping = prior;
            return Err(e);
        }
        placed.pending_stop = None;
        placed.stop_uncommitted = false;
        placed.routing_observation = observation;
        if forget {
            placed.reset("the session stopped");
            sessions.remove(session);
        } else {
            placed.saved_events_through = placed.events_through;
        }
        Ok(())
    }

    /// `session`'s node refused its spawn: no child runs, and the session may be placed again.
    #[cfg(test)]
    fn not_started(&self, session: &str) {
        if let Some((claim, _)) = self.claimed(session) {
            self.spawn_refused(session, claim);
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
        if body.seq == 1 {
            placed.events_through = 0;
        }
        if body.seq <= placed.events_through {
            return EventTaken::Nothing;
        }
        placed.events_through = body.seq;
        match body.event {
            SessionEvent::Status { status } => {
                let mut complete_stop = false;
                let mut same_child = true;
                if placed
                    .parked
                    .is_none_or(|park| park.reason == ParkReason::Silent)
                {
                    match placed.pending_stop.as_mut().map(|stop| &mut stop.admission) {
                        Some(StopAdmission::Sent(observation)) => {
                            same_child = observation.observe(placed.status.as_ref(), &status);
                        }
                        Some(StopAdmission::Acknowledged(observation)) => {
                            same_child = observation.observe(placed.status.as_ref(), &status);
                            placed.routing_observation = *observation;
                        }
                        None if placed.stopping.is_some() || placed.stop_uncommitted => {
                            same_child = placed
                                .routing_observation
                                .observe(placed.status.as_ref(), &status);
                            complete_stop = !placed.stop_uncommitted
                                && placed.routing_observation == StopObservation::Stopped;
                        }
                        Some(StopAdmission::Reserved) | None => {}
                    }
                }
                if !same_child {
                    // A conflicting terminal report cannot erase the target's identity. A running
                    // replacement does invalidate that identity, but cannot settle the stop.
                    if !status.running || status.pid.is_none() {
                        return EventTaken::Nothing;
                    }
                    placed.review = ReviewIncarnation::Fenced;
                }
                let before = placed.status.as_ref().and_then(|s| s.pid);
                if before.is_some() && (!status.running || status.pid != before) {
                    placed.reset("the session's child stopped or changed");
                }
                let stopping = placed.stopping;
                if complete_stop {
                    match stopping {
                        Some(AfterStop::Forget) => {
                            if self.persist(&format!("session {}'s end", body.session), |c| {
                                store::delete(c, &body.session)
                            }) {
                                placed.reset("the session stopped");
                                sessions.remove(&body.session);
                                return EventTaken::Nothing;
                            }
                        }
                        Some(AfterStop::Keep) => placed.stopping = None,
                        None => {}
                    }
                }
                if status.running && matches!(placed.review, ReviewIncarnation::AwaitingChild) {
                    placed.review = ReviewIncarnation::Active(self.next_placement_id());
                }
                let file = status.session.clone().filter(|f| !f.is_empty());
                placed.status = Some(status);
                if !self.persist_one(&body.session, placed) {
                    placed.stopping = stopping;
                }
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
