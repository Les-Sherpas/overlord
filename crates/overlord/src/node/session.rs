//! A node's sessions (docs/design/distributed-overlord, plan T5): the central's `spawn`, `send` and `stop` frames run
//! on the node's own session host (the same [`Backend`] overlordd runs its children on, no second engine), and what
//! happens in each session goes back to the central as `event` frames: its status when it changes, its agent's events
//! as they come.
//!
//! - `spawn`: the session gets its home in its replica under the node's home, and starts there with its session
//!   layer from the central (`bind::session_layer`: its name, workspace and own session token; a spawn without it is
//!   refused before it is taken, `node::uplink`) and `OVERLORD_URL` bound to the central's URL as this node reaches
//!   it: its Overlord extensions, its merge guard and its `overlord` MCP entry reach the central with its token.
//! - `send`: a notice goes through the session host's `notify` (the local omp mesh, as `overlord`), a prompt, an
//!   abort and a form's answer as the central's own do.
//! - `stop`: `quiet` waits for the turn to end (the agent settled and holds no form), at most the frame's deadline,
//!   then stops the child; `kill` stops it at once.
//!
//! A session's events are numbered from 1 in this process, its status first: the central starts its count again on
//! an event 1.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use overlord_node_proto::{
    Body, EventBody, Frame, SendBody, SendMessage, SessionEvent, SpawnBody, StopBody, StopMode,
};

use super::uplink::{OutboxFull, UplinkSender};
use crate::rpc::backend::Backend;
use crate::rpc::watch::WatchFrame;

/// How often a quiet stop reads whether the session's turn ended.
pub const QUIET_POLL: Duration = Duration::from_secs(1);

/// Where the node's frames to the central go: its uplink ([`UplinkSender`]), a channel in a test.
pub trait Outgoing: Send + Sync + std::fmt::Debug {
    fn send(&self, body: Body) -> Result<u64, OutboxFull>;
}

impl Outgoing for UplinkSender {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        UplinkSender::send(self, body)
    }
}

/// What the node knows of its sessions.
#[derive(Debug, Default)]
struct State {
    /// Each session's last event `seq`.
    seqs: BTreeMap<String, u64>,
    /// Each session's status as last reported; a session the node stopped is gone.
    reported: BTreeMap<String, Option<SessionStatus>>,
    /// The sessions whose agent events are being forwarded.
    watching: BTreeSet<String>,
    /// The sessions a stop of the central's is under way for.
    stopping: BTreeSet<String>,
    /// The sessions a spawn of the central's is under way for: a poll leaves them to it.
    spawning: BTreeSet<String>,
    /// How many spawns of each session began.
    spawns_begun: BTreeMap<String, u64>,
}

/// The node's sessions, run on `backend`, reported on the uplink.
#[derive(Debug)]
pub struct NodeSessions {
    backend: Arc<dyn Backend>,
    /// The node's home: every replica is a path under it.
    home: PathBuf,
    /// The central's URL as this node reaches it (its identity's): its sessions' `OVERLORD_URL`.
    central: String,
    uplink: Arc<dyn Outgoing>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

impl NodeSessions {
    pub fn new(
        backend: Arc<dyn Backend>,
        home: PathBuf,
        central: &str,
        uplink: Arc<dyn Outgoing>,
        clock: Arc<dyn Clock>,
    ) -> Arc<NodeSessions> {
        Arc::new(NodeSessions {
            backend,
            home,
            central: central.trim_end_matches('/').to_owned(),
            uplink,
            clock,
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sessions whose child runs, as last reported: the `load`'s.
    pub fn running(&self) -> Vec<String> {
        self.state()
            .reported
            .iter()
            .filter(|(_, status)| status.as_ref().is_some_and(|s| s.running))
            .map(|(session, _)| session.clone())
            .collect()
    }

    /// Queue `event` of `session` as its next event frame.
    fn emit(&self, session: &str, event: SessionEvent) {
        let seq = {
            let mut state = self.state();
            let seq = state.seqs.entry(session.to_owned()).or_default();
            *seq += 1;
            *seq
        };
        let body = Body::Event(EventBody {
            session: session.to_owned(),
            seq,
            event,
        });
        if let Err(full) = self.uplink.send(body) {
            tracing::warn!("node: an event of {session} is dropped: {full}");
        }
    }

    /// One frame of the central's.
    pub async fn handle(self: &Arc<Self>, frame: Frame) {
        let t = frame.body.frame_type().as_str();
        let done = match frame.body {
            Body::Spawn(spawn) => self.spawn(spawn).await,
            Body::Send(send) => self.send(send).await,
            Body::Stop(stop) => {
                self.state().stopping.insert(stop.session.clone());
                let this = Arc::clone(self);
                tokio::spawn(async move {
                    let session = stop.session.clone();
                    if let Err(e) = this.stop(stop).await {
                        tracing::warn!("node: stop {session}: {}", e.message());
                    }
                    this.state().stopping.remove(&session);
                });
                Ok(())
            }
            _ => Err(Error::refused(format!(
                "a node does not run {t} frames yet"
            ))),
        };
        if let Err(e) = done {
            tracing::warn!("node: the central's {t}: {}", e.message());
        }
    }

    /// The replica's directory under the home, made when missing. Refused outside the home: an absolute path, a
    /// `..`, or a symlink on the way (checked before anything is made, so none is made through one).
    fn replica_dir(&self, replica: &str) -> Result<PathBuf, Error> {
        let outside = || {
            Error::refused(format!(
                "replica {replica:?}: a path inside the node's home {}, e.g. folders/notes, with no `..` and no symlink",
                self.home.display()
            ))
        };
        let path = Path::new(replica);
        if replica.is_empty() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(outside());
        }
        std::fs::create_dir_all(&self.home)?;
        let mut dir = self.home.clone();
        for component in path.components() {
            dir.push(component);
            match std::fs::symlink_metadata(&dir) {
                Ok(meta) if meta.file_type().is_symlink() => return Err(outside()),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&dir)?,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(dir)
    }

    async fn spawn(self: &Arc<Self>, spawn: SpawnBody) -> Result<(), Error> {
        let session = spawn.spec.session.clone();
        // The central starts a session again only once its stop ended: one under way here is a central that
        // restarted, and the child it stops must not be the new one. The stop's last status tells the central.
        if self.state().stopping.contains(&session) {
            return Err(Error::refused(format!(
                "{session} is stopping on this node: spawn it again once it stopped"
            )));
        }
        let cwd = match self.replica_dir(&spawn.replica) {
            Ok(cwd) => cwd,
            Err(e) => {
                self.emit(
                    &session,
                    SessionEvent::Status {
                        status: SessionStatus::not_running(None),
                    },
                );
                return Err(e);
            }
        };
        let cwd = cwd.to_string_lossy().into_owned();
        let label = spawn.spec.label.clone().unwrap_or_else(|| session.clone());
        {
            let mut state = self.state();
            state.reported.insert(session.clone(), None);
            state.spawning.insert(session.clone());
            *state.spawns_begun.entry(session.clone()).or_default() += 1;
        }
        let started = match self.backend.home(&session, &cwd, &label).await {
            Ok(()) => {
                let mut env = spawn.spec.env;
                env.insert("OVERLORD_URL".to_owned(), self.central.clone());
                let spec = SpawnSpec {
                    cwd: Some(cwd),
                    env,
                    ..spawn.spec
                };
                self.backend.start(&spec).await
            }
            Err(e) => Err(e),
        };
        self.state().spawning.remove(&session);
        self.report(&session, None).await;
        started
    }

    async fn send(&self, send: SendBody) -> Result<(), Error> {
        let session = send.session;
        match send.message {
            SendMessage::Notice { text } => self.backend.notify(&session, &text).await,
            SendMessage::Prompt {
                text,
                behavior,
                images,
            } => {
                self.backend
                    .prompt(&session, &text, behavior, &images)
                    .await
            }
            SendMessage::Abort => self.backend.abort(&session).await,
            SendMessage::AskReply {
                pid,
                request,
                reply,
            } => self.backend.answer(&session, pid, &request, &reply).await,
        }
    }

    /// End `stop.session`: at its quiet point within the deadline, or at once. Once no child runs, the central hears
    /// it as a last status, not running, whatever the session was (an unknown one included): its placement waits on
    /// it.
    pub async fn stop(&self, stop: StopBody) -> Result<(), Error> {
        let session = stop.session;
        if stop.mode == StopMode::Quiet {
            let deadline =
                self.clock.monotonic() + Duration::from_secs(u64::from(stop.deadline_secs));
            loop {
                let status = self
                    .backend
                    .status(&session)
                    .await
                    .ok()
                    .and_then(|reply| reply.status);
                let quiet = status
                    .as_ref()
                    .is_none_or(|s| !s.running || (s.settled == Some(true) && !s.asking));
                if quiet || self.clock.monotonic() >= deadline {
                    break;
                }
                self.clock.sleep(QUIET_POLL).await;
            }
        }
        let stopped = self.backend.stop(&session).await;
        let runs = self
            .backend
            .status(&session)
            .await
            .is_ok_and(|reply| reply.status.is_some_and(|s| s.running));
        if !runs {
            let last = {
                let mut state = self.state();
                state.watching.remove(&session);
                state.reported.remove(&session).flatten()
            };
            self.emit(
                &session,
                SessionEvent::Status {
                    status: SessionStatus::not_running(last),
                },
            );
        }
        match stopped? {
            None => Ok(()),
            Some(why) => Err(Error::refused(format!("{session} did not exit: {why}"))),
        }
    }

    /// Report `session`'s status when it changed, and forward its agent's events while its child runs. A session
    /// the node reported and its host no longer knows (its spawn failed, it went) is reported not running, once.
    /// `polled`: how many spawns of `session` had begun when a poll read it; the read is dropped when a spawn of it
    /// began since or runs, as it may say not running of a child a spawn is starting. `None`: a spawn's own report.
    async fn report(self: &Arc<Self>, session: &str, polled: Option<u64>) {
        let reply = match self.backend.status(session).await {
            Ok(reply) => reply,
            Err(e) => {
                tracing::warn!("node: status of {session}: {}", e.message());
                return;
            }
        };
        let outdated = |state: &State| {
            polled.is_some_and(|begun| {
                state.spawning.contains(session)
                    || state.spawns_begun.get(session).copied().unwrap_or(0) != begun
            })
        };
        if !reply.known {
            let gone = {
                let mut state = self.state();
                if outdated(&state) {
                    return;
                }
                state.watching.remove(session);
                state.reported.remove(session)
            };
            if let Some(last) = gone {
                self.emit(
                    session,
                    SessionEvent::Status {
                        status: SessionStatus::not_running(last),
                    },
                );
            }
            return;
        }
        let status = reply.status;
        let changed = {
            let mut state = self.state();
            if outdated(&state) {
                return;
            }
            let before = state.reported.get(session).cloned().flatten();
            let changed = before != status || !state.seqs.contains_key(session);
            state.reported.insert(session.to_owned(), status.clone());
            changed
        };
        let Some(status) = status else { return };
        let running = status.running;
        if changed {
            self.emit(session, SessionEvent::Status { status });
        }
        if running {
            self.forward(session).await;
        }
    }

    /// Forward `session`'s agent events until its watch resets; once.
    async fn forward(self: &Arc<Self>, session: &str) {
        if !self.state().watching.insert(session.to_owned()) {
            return;
        }
        let mut stream = match self.backend.watch(session, None).await {
            Ok(stream) => stream,
            Err(e) => {
                self.state().watching.remove(session);
                tracing::warn!("node: watch {session}: {}", e.message());
                return;
            }
        };
        let this = Arc::clone(self);
        let session = session.to_owned();
        tokio::spawn(async move {
            while let Some(frame) = stream.next().await {
                match frame {
                    WatchFrame::Event { pid, event, .. } => {
                        this.emit(&session, SessionEvent::Agent { pid, event });
                    }
                    WatchFrame::Reset { .. } => break,
                    WatchFrame::Hello { .. } => {}
                }
            }
            this.state().watching.remove(&session);
        });
    }

    /// Report every session the node hosts whose status changed: the ones it started, and those its session host
    /// resumed at its start.
    pub async fn poll(self: &Arc<Self>) {
        let mut sessions: BTreeSet<String> = self.state().reported.keys().cloned().collect();
        match self.backend.homes().await {
            Ok(homes) => sessions.extend(homes.into_keys()),
            Err(e) => tracing::warn!("node: homes: {}", e.message()),
        }
        for session in sessions {
            let begun = {
                let state = self.state();
                if state.spawning.contains(&session) {
                    continue;
                }
                state.spawns_begun.get(&session).copied().unwrap_or(0)
            };
            self.report(&session, Some(begun)).await;
        }
    }
}

#[cfg(test)]
mod tests;
