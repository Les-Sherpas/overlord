//! The sessions the central placed on its nodes, as the central knows them (docs/design/distributed-overlord,
//! README sections 4 and 8): which node runs each, in which replica, its home and label, and its status and agent
//! events as the node's `event` frames report them.
//!
//! Only the central places a session ([`PlacedSessions::place`]): an event of a session the central did not place on
//! that node is dropped, whatever the node says, so no node can take a session of the central's. Placements live in
//! memory: after the central restarts, a node's sessions run on but are not reached until placed again (reconciling
//! them is plan T10).
//!
//! A session's events are taken in its own `seq` order: one at or below the last taken is a duplicate and dropped. A
//! node numbers a session's events from 1 each time it starts reporting it (its process started), so an event 1 starts
//! the session's count again.
//!
//! What watches a session ([`PlacedSessions::watch`]) gets a `hello`, then each agent event as it comes, then a `reset`
//! when the session's child stops or changes.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{EventBody, NodeId, SessionEvent};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::rpc::backend::WatchStream;
use crate::rpc::watch::{Queue, WatchFrame};

/// One placed session.
#[derive(Debug)]
struct Placed {
    node: NodeId,
    node_name: String,
    replica: String,
    cwd: Option<String>,
    label: String,
    status: Option<SessionStatus>,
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
}

/// Every session placed on a node, by name.
#[derive(Debug, Default)]
pub struct PlacedSessions {
    sessions: Mutex<BTreeMap<String, Placed>>,
}

impl PlacedSessions {
    fn sessions(&self) -> MutexGuard<'_, BTreeMap<String, Placed>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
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
        }
    }

    /// `session` runs on `node` from now on, in `replica`; a session placed already is refused.
    pub fn place(
        &self,
        session: &str,
        node: &NodeId,
        node_name: &str,
        replica: &str,
    ) -> Result<(), Error> {
        let mut sessions = self.sessions();
        if let Some(placed) = sessions.get(session) {
            return Err(Error::refused(format!(
                "session {session} is placed on node {} already",
                placed.node_name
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

    /// `session`'s child stopped and the session stays placed for its next start: its status is gone and its watchers
    /// are reset.
    pub fn stopped(&self, session: &str) {
        if let Some(placed) = self.sessions().get_mut(session) {
            placed.status = None;
            placed.reset("the session stopped");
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

#[cfg(test)]
mod tests;
