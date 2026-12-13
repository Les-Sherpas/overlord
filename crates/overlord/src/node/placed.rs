//! The sessions the central placed on its nodes, as the central knows them (docs/design/distributed-overlord,
//! README sections 4 and 8): which node runs each, in which replica, its home and label, and its status and agent
//! events as the node's `event` frames report them.
//!
//! Only the central places a session ([`PlacedSessions::place`]): an event of a session the central did not place on
//! that node is dropped, whatever the node says, so no node can take a session of the central's. Placements live in
//! memory: after the central restarts, a node's sessions run on but are not reached until placed again.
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

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{EventBody, NodeId, SessionEvent};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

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

/// One placed session.
#[derive(Debug)]
struct Placed {
    node: NodeId,
    node_name: String,
    replica: String,
    cwd: Option<String>,
    label: String,
    status: Option<SessionStatus>,
    /// A stop the central sent: it ends when the node reports the child not running.
    stopping: Option<AfterStop>,
    /// Its node went silent or was revoked.
    parked: Option<Parked>,
    /// The `seq` of the last event taken.
    events_through: u64,
    watchers: Vec<UnboundedSender<WatchFrame>>,
    /// The `seq` of the last agent event handed to the watchers.
    watch_seq: u64,
}

impl Placed {
    fn new(node: NodeId, node_name: &str, replica: &str) -> Placed {
        Placed {
            node,
            node_name: node_name.to_owned(),
            replica: replica.to_owned(),
            cwd: None,
            label: String::new(),
            status: None,
            stopping: None,
            parked: None,
            events_through: 0,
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

/// Every session placed on a node, by name.
#[derive(Debug, Default)]
pub struct PlacedSessions {
    sessions: Mutex<BTreeMap<String, Placed>>,
    /// Sessions the user failed while their node slept, each with that node: their child there is stopped once it is
    /// back. One session may be failed on several nodes in turn.
    abandoned: Mutex<BTreeSet<(String, NodeId)>>,
}

impl PlacedSessions {
    fn sessions(&self) -> MutexGuard<'_, BTreeMap<String, Placed>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn abandoned_set(&self) -> MutexGuard<'_, BTreeSet<(String, NodeId)>> {
        self.abandoned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
    /// the session while it slept, until its old child is stopped there.
    pub fn place(
        &self,
        session: &str,
        node: &NodeId,
        node_name: &str,
        replica: &str,
    ) -> Result<(), Error> {
        let mut sessions = self.sessions();
        if let Some(placed) = sessions.get(session) {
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
                (None, None, None) => Some(format!(
                    "session {session} is placed on node {on}, which has not reported it yet (its spawn may be under way): `overlord node stop {session}` first"
                )),
            };
            if let Some(why) = why {
                return Err(Error::refused(why));
            }
        }
        if self
            .abandoned_set()
            .contains(&(session.to_owned(), node.clone()))
        {
            return Err(Error::refused(format!(
                "session {session} was failed while node {node_name} slept: its child there is stopped once the node is back, then it may be placed on it again"
            )));
        }
        sessions.insert(
            session.to_owned(),
            Placed::new(node.clone(), node_name, replica),
        );
        Ok(())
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
        let mut sessions = self.sessions();
        let Some(placed) = sessions.get_mut(session) else {
            return false;
        };
        placed.cwd = Some(cwd.to_owned());
        label.clone_into(&mut placed.label);
        true
    }

    /// `session`'s new label; false when it is not placed.
    pub fn rename(&self, session: &str, label: &str) -> bool {
        let mut sessions = self.sessions();
        let Some(placed) = sessions.get_mut(session) else {
            return false;
        };
        label.clone_into(&mut placed.label);
        true
    }

    /// `session` is no longer placed: its watchers are reset.
    pub fn forget(&self, session: &str) {
        if let Some(mut placed) = self.sessions().remove(session) {
            placed.reset("the session stopped");
        }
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
        drop(sessions);
        if reason == ParkReason::Revoked {
            self.abandoned_set().retain(|(_, on)| on != node);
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
                resumed.push(session.clone());
            }
        }
        resumed
    }

    /// The user's choice for the parked `session`: the placement after it. Wait keeps it parked (refused for a
    /// revoked node, which never comes back); move is refused until session move (plan T9) exists; fail forgets the
    /// placement, and on a silent node lists the session until its child is stopped there.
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
                "rpc {session} cannot move off node {on} yet: session move (plan T9) is not built; choose wait or fail"
            ))),
            OfflineChoice::Wait if park.reason == ParkReason::Revoked => Err(Error::refused(
                format!("node {on} was revoked: rpc {session} never resumes; choose fail"),
            )),
            OfflineChoice::Wait => {
                park.choice = OfflineChoice::Wait;
                Ok(PlacedSessions::view(session, placed))
            }
            OfflineChoice::Fail => {
                park.choice = OfflineChoice::Fail;
                let silent = park.reason == ParkReason::Silent;
                let view = PlacedSessions::view(session, placed);
                if let Some(mut gone) = sessions.remove(session) {
                    gone.reset("the user failed the session");
                }
                drop(sessions);
                if silent {
                    self.abandoned_set()
                        .insert((session.to_owned(), view.node.clone()));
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
    }

    /// The central sends `session`'s node a stop: until the node reports the child not running, the session is
    /// neither placed again nor started; then `after` says what becomes of it. False when it is not placed.
    pub fn stopping(&self, session: &str, after: AfterStop) -> bool {
        let mut sessions = self.sessions();
        let Some(placed) = sessions.get_mut(session) else {
            return false;
        };
        placed.stopping = Some(after);
        true
    }

    /// The stop never reached `session`'s node: it stays as it was.
    pub fn stop_failed(&self, session: &str) {
        if let Some(placed) = self.sessions().get_mut(session) {
            placed.stopping = None;
        }
    }

    /// `session`'s node refused its spawn: no child runs, and the session may be placed again.
    pub fn not_started(&self, session: &str) {
        if let Some(placed) = self.sessions().get_mut(session)
            && placed.status.is_none()
        {
            placed.status = Some(SessionStatus::not_running(None));
        }
    }

    /// One `event` of `node`'s, in its session's `seq` order; dropped unless the central placed that session on it.
    pub fn event(&self, node: &NodeId, node_name: &str, body: EventBody) {
        let mut sessions = self.sessions();
        let Some(placed) = sessions
            .get_mut(&body.session)
            .filter(|placed| &placed.node == node)
        else {
            tracing::warn!(
                "node {node_name}: an event of session {}, which the central did not place on it: dropped",
                body.session
            );
            return;
        };
        if body.seq == 1 {
            placed.events_through = 0;
        }
        if body.seq <= placed.events_through {
            return;
        }
        placed.events_through = body.seq;
        match body.event {
            SessionEvent::Status { status } => {
                let before = placed.status.as_ref().and_then(|s| s.pid);
                if before.is_some() && (!status.running || status.pid != before) {
                    placed.reset("the session's child stopped or changed");
                }
                if !status.running && placed.stopping.take() == Some(AfterStop::Forget) {
                    placed.reset("the session stopped");
                    sessions.remove(&body.session);
                    return;
                }
                placed.status = Some(status);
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
    }

    /// Watch `session`'s agent: a `hello` now, then its events as they come. Refused when it is not placed or its
    /// child does not run.
    pub fn watch(&self, session: &str) -> Result<WatchStream, Error> {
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
            session: status.session.clone(),
            from: 0,
        };
        // The receiver is alive: the send cannot fail.
        let _ = tx.send(hello);
        placed.watchers.push(tx);
        Ok(WatchStream::new(rx, Box::new(())))
    }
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
