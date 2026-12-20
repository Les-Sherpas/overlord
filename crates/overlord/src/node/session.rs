//! A node's sessions (docs/design/distributed-overlord): the central's `spawn`, `send` and `stop` frames run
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
//! - `session`: a session's transcript, read off this node or written onto it, for a move ([`super::transfer`]).
//!   Handled in the frame loop itself, not in a task: a transfer is synchronous end to end, so its frames stay in
//!   order — a piece can never overtake the `put` that names it, or a `done` race the piece before it.
//! - `op`: refused with `stale_epoch` when an op of a later lease epoch of its replica came first
//!   ([`EpochFloor`]); a `snapshot` answers the replica's manifest ([`replica::snapshot`]) as `artifact` frames,
//!   its `git bundle` kept under the node's state dir.
//! - `ask_approval`: a session's machine-change request, asked through its overlord MCP tool on the central, made a
//!   request of this node's ([`NodeApprovals::ask`]).
//! - `approve`, `deny` and `op` `run`: the answers to the sessions' machine-change requests ([`NodeApprovals`]); an
//!   approved run goes on beside the frames, which it never holds.
//! - `exec`: one command the central runs here directly, with no session ([`NodeExecs`]): it runs beside the frames
//!   and its `exec_result` goes back on the uplink.
//! - `vault`: refused `unavailable`: a node that runs sessions holds no vault; only a vault node
//!   (`overlord daemon --node <central> --vault-only`) answers it.
//! - `peers`, `irc` and `irc_result`: the mesh bridge's ([`NodeMeshRelay`]): the sessions elsewhere this node's mesh
//!   shows, and the messages between them and this node's sessions.
//! - `tail`: the central's copy of a session's session file, fed as `transcript` events ([`NodeTails`]) on each of
//!   the session's agent events, on each poll and before its last status. A spawn's `restore` relative to the sessions
//!   root (how the central names a file it holds a copy of) is read under it.
//!
//! A session's events are numbered from 1 in this process, its status first: the central starts its count again on
//! an event 1.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::exec::Exec;
use overlord_core::{Clock, Env, Error};
use overlord_node_proto::host_exec::{HostExecAnswer, HostExecRefusal, HostExecResultBody};
use overlord_node_proto::replica::GeneratedEntry;
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use overlord_node_proto::vault::{VaultAnswer, VaultRefusal, VaultResultBody};
use overlord_node_proto::{
    Body, ErrorCode, EventBody, Frame, FrameId, Op, OpBody, Refusal, SendBody, SendMessage,
    SessionEvent, SpawnBody, StopBody, StopMode,
};

use super::approval::NodeApprovals;
use super::follow::Follow;
use super::lease::EpochFloor;
use super::local_approval::NodeLocal;
use super::mesh_relay::NodeMeshRelay;
use super::node_exec::NodeExecs;
use super::replica;
use super::tail::NodeTails;
use super::transcript;
use super::transfer::{Sends, Transfers};
use super::uplink::{OutboxFull, UplinkSender};
use crate::rpc::backend::Backend;
use crate::rpc::watch::WatchFrame;

/// How often a quiet stop reads whether the session's turn ended.
pub const QUIET_POLL: Duration = Duration::from_secs(1);

/// Where the node's frames to the central go: its uplink ([`UplinkSender`]), a channel in a test.
pub trait Outgoing: Send + Sync + std::fmt::Debug {
    fn send(&self, body: Body) -> Result<u64, OutboxFull>;

    /// The bytes queued and not acknowledged yet: a transcript tail waits while they are many ([`NodeTails`]).
    fn backlog_bytes(&self) -> usize {
        0
    }
}

impl Outgoing for UplinkSender {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        UplinkSender::send(self, body)
    }

    fn backlog_bytes(&self) -> usize {
        UplinkSender::backlog_bytes(self)
    }
}

/// The frames a transcript transfer sends the central: the node's uplink, through its [`Outgoing`], with the outbox's
/// `full` as the error a transfer cannot carry on past.
#[derive(Debug)]
struct UplinkSends(Arc<dyn Outgoing>);

impl Sends for UplinkSends {
    fn send(&self, body: Body) -> Result<(), Error> {
        self.0
            .send(body)
            .map(|_| ())
            .map_err(|full| Error::refused(format!("the node's outbox: {full}")))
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
    /// The highest lease epoch of each replica an op came at.
    epochs: EpochFloor,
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
    /// Runs git for a snapshot.
    exec: Arc<dyn Exec>,
    /// Where each replica's latest bundle is kept ([`overlord_core::state::StateDir::node_snapshots_dir`]).
    snapshots: PathBuf,
    /// Held while a snapshot runs.
    snapshotting: tokio::sync::Mutex<()>,
    /// The transcript transfers the central asked for (a session's move).
    transfers: Transfers,
    /// The central's copies of the sessions' session files, each fed from here.
    tails: NodeTails,
    /// This machine's sessions root (`<agent dir>/sessions`), where a transcript is read and written: the same tree
    /// omp writes a session file under.
    sessions_root: PathBuf,
    state: Mutex<State>,
    /// The sessions' machine-change requests, each waiting for the central's answer.
    approvals: NodeApprovals,
    /// The central's direct commands running here.
    execs: Arc<NodeExecs>,
    /// How the node moves to the central's release; none ignores the `upgrade` frames.
    follow: Option<Arc<Follow>>,
    /// The node's end of the mesh bridge; none refuses the `peers`, `irc` and `irc_result` frames.
    mesh_relay: Option<Arc<NodeMeshRelay>>,
}

/// What [`NodeSessions::new`] runs a node's sessions with.
#[derive(Debug)]
pub struct NodeSessionsConfig {
    /// The node's session host.
    pub backend: Arc<dyn Backend>,
    /// The node's home: every replica is a path under it.
    pub home: PathBuf,
    /// The central's URL as this node reaches it (its identity's), a trailing `/` or not.
    pub central: String,
    pub uplink: Arc<dyn Outgoing>,
    pub clock: Arc<dyn Clock>,
    /// Runs git for a snapshot, and the approved commands.
    pub exec: Arc<dyn Exec>,
    /// Where each replica's latest bundle is kept ([`overlord_core::state::StateDir::node_snapshots_dir`]).
    pub snapshots: PathBuf,
    /// This machine's omp sessions root (`<agent dir>/sessions`), where a move reads and writes a transcript.
    pub sessions_root: PathBuf,
    /// The node's own confirm of what the central asks it to run, and its `node exec` audit log
    /// ([`NodeLocal::for_node`]).
    pub local: NodeLocal,
    /// The node's follower: the `upgrade` frames go to it.
    pub follow: Option<Arc<Follow>>,
    /// The node's end of the mesh bridge: the `peers`, `irc` and `irc_result` frames go to it.
    pub mesh_relay: Option<Arc<NodeMeshRelay>>,
}

impl NodeSessions {
    /// A node's sessions run on `config`'s host; `env` is the node daemon's environment.
    pub fn new(config: NodeSessionsConfig, env: &Env) -> Arc<NodeSessions> {
        let NodeSessionsConfig {
            backend,
            home,
            central,
            uplink,
            clock,
            exec,
            snapshots,
            sessions_root,
            local,
            follow,
            mesh_relay,
        } = config;
        let approvals = NodeApprovals::new(
            Arc::clone(&backend),
            Arc::clone(&uplink),
            Arc::clone(&exec),
            Arc::clone(&clock),
            Arc::clone(&local.approver),
            env,
        );
        let central = central.trim_end_matches('/').to_owned();
        let execs = Arc::new(NodeExecs::new(env.clone(), &central, local));
        Arc::new(NodeSessions {
            backend,
            home,
            central,
            uplink,
            clock,
            exec,
            snapshots,
            snapshotting: tokio::sync::Mutex::new(()),
            transfers: Transfers::new(),
            tails: NodeTails::new(),
            sessions_root,
            state: Mutex::new(State::default()),
            approvals,
            execs,
            follow,
            mesh_relay,
        })
    }

    /// The sessions' machine-change requests.
    pub fn approvals(&self) -> &NodeApprovals {
        &self.approvals
    }

    fn state(&self) -> MutexGuard<'_, State> {
        crate::locks::lock(&self.state)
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

    /// Queue `event` of `session` as its next event frame: false when the outbox is full and it was dropped.
    fn emit(&self, session: &str, event: SessionEvent) -> bool {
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
        match self.uplink.send(body) {
            Ok(_) => true,
            Err(full) => {
                tracing::warn!("node: an event of {session} is dropped: {full}");
                false
            }
        }
    }

    /// Send what the tailed session files (only `session`'s, when given) grew by.
    fn push_tails(&self, session: Option<&str>) {
        self.tails.push(
            session,
            &|| self.uplink.backlog_bytes(),
            &mut |session, event| self.emit(session, event),
        );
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
            Body::Op(op) => self.op(frame.id, op),
            Body::AskApproval(ask) => {
                self.approvals.ask(ask).await;
                Ok(())
            }
            Body::Exec(exec) => {
                let (execs, uplink) = (Arc::clone(&self.execs), Arc::clone(&self.uplink));
                tokio::spawn(async move {
                    let result = execs.answer(&exec).await;
                    if let Err(full) = uplink.send(Body::ExecResult(result)) {
                        tracing::warn!(
                            "node: the result of exec {} is dropped: {full}",
                            exec.request
                        );
                    }
                });
                Ok(())
            }
            Body::ExecMode(change) => {
                let (execs, uplink) = (Arc::clone(&self.execs), Arc::clone(&self.uplink));
                tokio::spawn(async move {
                    let result = execs.set_mode(&change).await;
                    if let Err(full) = uplink.send(Body::ExecModeResult(result)) {
                        tracing::warn!(
                            "node: the result of exec_mode {} is dropped: {full}",
                            change.request
                        );
                    }
                });
                Ok(())
            }
            Body::Vault(vault) => {
                let answer = Body::VaultResult(VaultResultBody {
                    request: Some(vault.request),
                    answer: VaultAnswer::Refused {
                        code: VaultRefusal::Unavailable,
                        detail: "this node runs sessions and holds no vault: only a vault node (--vault-only) does"
                            .to_owned(),
                    },
                });
                if let Err(full) = self.uplink.send(answer) {
                    tracing::warn!("node: a vault refusal is dropped: {full}");
                }
                Ok(())
            }
            // A node that runs sessions never runs a command on its Mac: its sessions could read whatever token it
            // would need. Only the vault node, which runs none, does.
            Body::HostExec(call) => {
                let answer = Body::HostExecResult(HostExecResultBody {
                    request: call.request,
                    answer: HostExecAnswer::Refused {
                        code: HostExecRefusal::Unavailable,
                        mode: None,
                        detail: "this node runs sessions and runs no command on its Mac: only a vault node \
                                 (--vault-only) does"
                            .to_owned(),
                    },
                });
                if let Err(full) = self.uplink.send(answer) {
                    tracing::warn!("node: a host_exec refusal is dropped: {full}");
                }
                Ok(())
            }
            Body::Session(session) => {
                // Synchronous: a piece of a large transcript is written where the frame is handled, so the
                // uplink's order is kept and a second frame never races the first.
                let sends = UplinkSends(Arc::clone(&self.uplink));
                self.transfers
                    .handle_frame(&self.sessions_root, &sends, session);
                Ok(())
            }
            Body::Tail(tail) => {
                let session = tail.session.clone();
                self.tails
                    .ask(&self.sessions_root, tail)
                    .map(|()| self.push_tails(Some(&session)))
            }
            Body::Upgrade(upgrade) => {
                if let Some(follow) = &self.follow {
                    follow.want(&upgrade.version);
                } else {
                    tracing::warn!(
                        "node: the central runs {}: this node does not follow it",
                        upgrade.version
                    );
                }
                Ok(())
            }
            Body::Approve(approve) => {
                self.approvals.approve(&frame.id, &approve);
                Ok(())
            }
            Body::Deny(deny) => {
                self.approvals.deny(&deny).await;
                Ok(())
            }
            body @ (Body::Peers(_) | Body::Irc(_) | Body::IrcResult(_)) => match &self.mesh_relay {
                Some(relay) => {
                    relay.deliver(body);
                    Ok(())
                }
                None => Err(Error::refused("this node bridges no mesh")),
            },
            _ => Err(Error::refused(format!(
                "a node does not run {t} frames yet"
            ))),
        };
        if let Err(e) = done {
            tracing::warn!("node: the central's {t}: {}", e.message());
        }
    }

    /// The replica's directory under the home, made when missing with `make`, else refused. Refused outside the
    /// home: an absolute path, a `..`, or a symlink on the way (checked before anything is made, so none is made
    /// through one).
    fn replica_dir(&self, replica: &str, make: bool) -> Result<PathBuf, Error> {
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
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && make => {
                    std::fs::create_dir(&dir)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(Error::refused(format!(
                        "replica {replica:?} is not on this node: {} does not exist",
                        dir.display()
                    )));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(dir)
    }

    /// Tell the central its frame was refused.
    fn refuse(&self, refusal: &Refusal) {
        if let Err(full) = self.uplink.send(Body::Error(refusal.to_body())) {
            tracing::warn!("node: a refusal is dropped: {full}");
        }
    }

    /// An op of the central's: its epoch checked here, in frame order; a snapshot then runs in a task of its own, so
    /// a large tree being hashed or bundled holds no other session's frame. A `run` is an approved command
    /// ([`NodeApprovals::take_run`]): it runs beside the frames too.
    fn op(self: &Arc<Self>, of: FrameId, op: OpBody) -> Result<(), Error> {
        let admitted = self.state().epochs.admit(&op, Some(of.clone()));
        if let Err(refusal) = admitted {
            self.refuse(&refusal);
            return Err(Error::refused(refusal.to_string()));
        }
        let kind = match op.op {
            Op::Snapshot { generated } => {
                let this = Arc::clone(self);
                tokio::spawn(async move {
                    if let Err(e) = this.snapshot(&op.replica, generated).await {
                        tracing::warn!("node: snapshot {}: {}", op.replica, e.message());
                        this.refuse(&Refusal {
                            code: ErrorCode::OpFailed,
                            of: Some(of),
                            detail: format!("the snapshot of {}: {}", op.replica, e.message()),
                        });
                    }
                });
                return Ok(());
            }
            Op::Restore { .. } => "restore",
            Op::Fetch { .. } => "fetch",
            Op::Run { request, command } => {
                if let Some(run) = self.approvals.take_run(&of, &request, &command) {
                    let this = Arc::clone(self);
                    tokio::spawn(async move { this.approvals.execute(run).await });
                }
                return Ok(());
            }
        };
        Err(Error::refused(format!(
            "a node does not run {kind} ops yet"
        )))
    }

    /// The replica's manifest, sent as `artifact` frames; its bundles replace the ones kept of the replica. One
    /// snapshot at a time, so two never write one bundle file.
    async fn snapshot(&self, replica: &str, generated: Vec<GeneratedEntry>) -> Result<(), Error> {
        let _one_at_a_time = self.snapshotting.lock().await;
        let root = self.replica_dir(replica, false)?;
        let exec = Arc::clone(&self.exec);
        let bundles = self
            .snapshots
            .join(crate::digest::sha256_hex(replica.as_bytes()));
        let manifest = tokio::task::spawn_blocking(move || {
            replica::snapshot(exec.as_ref(), &root, &generated, &bundles)
        })
        .await
        .map_err(|e| Error::internal(format!("the snapshot of {replica} stopped: {e}")))??;
        let bytes = serde_json::to_vec(&manifest).map_err(Error::internal)?;
        for piece in replica::artifact_pieces(&bytes) {
            self.uplink
                .send(Body::Artifact(piece))
                .map_err(|full| Error::refused(format!("the manifest of {replica}: {full}")))?;
        }
        Ok(())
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
        if let Some(to) = self
            .follow
            .as_ref()
            .filter(|f| f.moving())
            .and_then(|f| f.upgrade())
        {
            self.emit(
                &session,
                SessionEvent::Status {
                    status: SessionStatus::not_running(None),
                },
            );
            return Err(Error::refused(format!(
                "{session} not started: this node is moving to the central's release {}",
                to.version
            )));
        }
        let cwd = match self.replica_dir(&spawn.replica, true) {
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
                match spawn
                    .spec
                    .restore
                    .as_deref()
                    .map(|r| transcript::restore_on(&self.sessions_root, r))
                    .transpose()
                {
                    Ok(restore) => {
                        let spec = SpawnSpec {
                            cwd: Some(cwd),
                            env,
                            restore,
                            ..spawn.spec
                        };
                        self.backend.start(&spec).await
                    }
                    Err(e) => Err(e),
                }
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
            // The file's last lines reach the central before the status that says no child writes it any more.
            self.push_tails(Some(&session));
            self.tails.forget(&session);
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
                        this.push_tails(Some(&session));
                    }
                    WatchFrame::Reset { .. } => break,
                    WatchFrame::Hello { .. } => {}
                }
            }
            this.state().watching.remove(&session);
        });
    }

    /// Report every session the node hosts whose status changed: the ones it started, and those its session host
    /// resumed at its start; then send what the tailed session files grew by.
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
        self.push_tails(None);
    }
}

#[cfg(test)]
mod tests;
