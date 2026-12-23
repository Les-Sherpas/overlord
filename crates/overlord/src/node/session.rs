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
use overlord_node_proto::session::{OwnerReviewRequest, SessionStatus, SpawnSpec};
use overlord_node_proto::vault::{VaultAnswer, VaultRefusal, VaultResultBody};
use overlord_node_proto::{
    Body, ErrorCode, EventBody, Frame, FrameId, Op, OpBody, OwnerReviewBody, Refusal, SendBody,
    SendMessage, SessionEvent, SpawnBody, StopBody, StopMode,
};
use tokio::sync::watch;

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
use crate::rpc::protocol::StatusReply;
use crate::rpc::watch::WatchFrame;

/// How often a quiet stop reads whether the session's turn ended.
pub const QUIET_POLL: Duration = Duration::from_secs(1);

/// Where the node's frames to the central go: its uplink ([`UplinkSender`]), a channel in a test.
pub trait Outgoing: Send + Sync + std::fmt::Debug {
    fn send(&self, body: Body) -> Result<u64, OutboxFull>;

    /// Only the real uplink has the shared reserve required for native owner review dispatch.
    fn review_sender(&self) -> Option<&UplinkSender> {
        None
    }

    /// The bytes queued and not acknowledged yet: a transcript tail waits while they are many ([`NodeTails`]).
    fn backlog_bytes(&self) -> usize {
        0
    }
}

impl Outgoing for UplinkSender {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        UplinkSender::send(self, body)
    }

    fn review_sender(&self) -> Option<&UplinkSender> {
        Some(self)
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

#[derive(Debug)]
enum Operation {
    Spawn,
    Stop(watch::Sender<StopProgress>),
}

#[derive(Debug)]
struct StopProgress {
    kill: bool,
    outcome: Option<Result<(), Error>>,
}

#[derive(Debug, Default)]
struct Session {
    /// The last event accepted by the outbox.
    seq: u64,
    /// Invalidates an outstanding status probe when another probe or a lifecycle operation starts.
    revision: u64,
    operation: Option<Operation>,
    /// A spawn/stop still needs its outcome reported, even if the host no longer lists the name.
    needs_status: bool,
    reported: Option<SessionStatus>,
    /// A proven stop whose transcript or final status has not yet been queued.
    terminal: Option<SessionStatus>,
    /// Identity of the task forwarding this child's watch, including while its open is in flight.
    watch: Option<Arc<()>>,
}

impl Session {
    fn begin(&mut self, operation: Operation) -> u64 {
        self.operation = Some(operation);
        self.needs_status = true;
        self.next_probe()
    }

    fn next_probe(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    fn running(&self) -> bool {
        self.terminal.is_none() && self.reported.as_ref().is_some_and(|s| s.running)
    }

    fn owns_watch(&self, watch: &Arc<()>) -> bool {
        self.watch.as_ref().is_some_and(|w| Arc::ptr_eq(w, watch))
    }
}

/// What the node knows of its sessions.
#[derive(Debug, Default)]
struct State {
    sessions: BTreeMap<String, Session>,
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

    /// The sessions last reported running and not since confirmed stopped: the `load`'s.
    pub fn running(&self) -> Vec<String> {
        self.state()
            .sessions
            .iter()
            .filter(|(_, session)| session.running())
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Sequence assignment, enqueue and publication of the accepted status all use the session state lock.
    /// When a tail is involved, the lock order is session state -> tails -> outbox.
    fn enqueue(&self, name: &str, session: &mut Session, event: SessionEvent) -> bool {
        let seq = session.seq + 1;
        let body = Body::Event(EventBody {
            session: name.to_owned(),
            seq,
            event,
        });
        match self.uplink.send(body) {
            Ok(_) => {
                session.seq = seq;
                true
            }
            Err(full) => {
                tracing::warn!("node: an event of {name} was not queued: {full}");
                false
            }
        }
    }

    /// Send regular tail growth; only the lifecycle report drains a pending terminal tail.
    fn push_tails(&self, state: &mut State, name: Option<&str>) {
        self.tails
            .push(name, &|| self.uplink.backlog_bytes(), &mut |name, event| {
                state.sessions.get_mut(name).is_some_and(|session| {
                    !matches!(session.operation, Some(Operation::Spawn))
                        && session.terminal.is_none()
                        && (!session.needs_status || session.reported.is_some())
                        && self.enqueue(name, session, event)
                })
            });
    }

    fn start_owner_review(
        &self,
        start: FrameId,
        owner: String,
        run_id: String,
        request: OwnerReviewRequest,
        expires_at_ms: u64,
    ) {
        let Some(uplink) = self.uplink.review_sender() else {
            tracing::warn!(%owner, %run_id, "node: owner review refused before dispatch: no reply reserve");
            return;
        };
        match uplink.reserve_review(&owner, &run_id) {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(%owner, %run_id, "node: duplicate owner review start ignored");
                return;
            }
            Err(reason) => {
                tracing::warn!(%owner, %run_id, %reason, "node: owner review refused before dispatch");
                if let Err(error) = uplink.reject_review_start(start, &reason) {
                    tracing::warn!(%owner, %run_id, %error, "node: owner review non-dispatch not reported");
                }
                return;
            }
        }

        let (backend, uplink) = (Arc::clone(&self.backend), uplink.clone());
        tokio::spawn(async move {
            let result = backend
                .node_owner_review(&owner, &request, &run_id, expires_at_ms)
                .await;
            let reply = match result {
                Ok(_) => OwnerReviewBody::Started { owner, run_id },
                Err(error @ Error::Unanswered(_)) => {
                    tracing::warn!(%owner, %run_id, %error, "node: owner review admission is uncertain");
                    if let Err(error) = uplink.review_start_uncertain(&owner, &run_id) {
                        tracing::warn!(%owner, %run_id, %error, "node: owner review admission progression failed");
                    }
                    return;
                }
                Err(error) => OwnerReviewBody::Refused {
                    owner,
                    run_id,
                    detail: error.message().to_owned(),
                },
            };
            if let Err(error) = uplink.send_review(reply) {
                tracing::warn!(start_frame = %start.0, %error, "node: owner review admission reply not queued");
            }
        });
    }

    /// One frame of the central's.
    pub async fn handle(self: &Arc<Self>, frame: Frame) {
        let t = frame.body.frame_type().as_str();
        let done = match frame.body {
            Body::Spawn(spawn) => self.spawn(spawn).await,
            Body::Send(send) => self.send(send).await,
            Body::OwnerReview(OwnerReviewBody::Start {
                owner,
                run_id,
                request,
                expires_at_ms,
            }) => {
                self.start_owner_review(frame.id, owner, run_id, request, expires_at_ms);
                Ok(())
            }
            Body::Stop(stop) => {
                let name = stop.session.clone();
                let done = self.stop(stop);
                tokio::spawn(async move {
                    if let Err(e) = done.await {
                        tracing::warn!("node: stop {name}: {}", e.message());
                    }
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
                let name = tail.session.clone();
                let mut state = self.state();
                self.tails.ask(&self.sessions_root, tail).map(|()| {
                    state.sessions.entry(name.clone()).or_default();
                    self.push_tails(&mut state, Some(&name));
                })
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
        let name = spawn.spec.session.clone();
        let revision = {
            let mut state = self.state();
            let session = state.sessions.entry(name.clone()).or_default();
            if let Some(operation) = &session.operation {
                let doing = match operation {
                    Operation::Spawn => "starting",
                    Operation::Stop(_) => "stopping",
                };
                return Err(Error::refused(format!(
                    "{name} is already {doing} on this node"
                )));
            }
            session.begin(Operation::Spawn)
        };
        let started = self.start(spawn, &name).await;
        if started.is_ok() {
            let mut state = self.state();
            if let Some(session) = state.sessions.get_mut(&name) {
                session.reported = None;
                session.watch = None;
                session.terminal = None;
            }
        }
        let reported = self.report(&name, revision).await;
        if let Err(e) = reported {
            tracing::warn!("node: status of {name}: {}", e.message());
        }
        started
    }

    async fn start(&self, spawn: SpawnBody, name: &str) -> Result<(), Error> {
        if let Some(to) = self
            .follow
            .as_ref()
            .filter(|f| f.moving())
            .and_then(|f| f.upgrade())
        {
            return Err(Error::refused(format!(
                "{name} not started: this node is moving to the central's release {}",
                to.version
            )));
        }
        let cwd = self
            .replica_dir(&spawn.replica, true)?
            .to_string_lossy()
            .into_owned();
        let label = spawn.spec.label.as_deref().unwrap_or(name);
        self.backend.home(name, &cwd, label).await?;
        let mut env = spawn.spec.env;
        env.insert("OVERLORD_URL".to_owned(), self.central.clone());
        let restore = spawn
            .spec
            .restore
            .as_deref()
            .map(|r| transcript::restore_on(&self.sessions_root, r))
            .transpose()?;
        self.backend
            .start(&SpawnSpec {
                cwd: Some(cwd),
                env,
                restore,
                ..spawn.spec
            })
            .await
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

    /// Reserve the stop before dispatching it: the frame loop must not admit another start while it is under way.
    /// A kill skips any remaining quiet wait; all callers await the same operation's outcome.
    pub fn stop(
        self: &Arc<Self>,
        stop: StopBody,
    ) -> impl Future<Output = Result<(), Error>> + 'static {
        let progress = {
            let mut state = self.state();
            let session = state.sessions.entry(stop.session.clone()).or_default();
            let kill = stop.mode == StopMode::Kill;
            match &session.operation {
                Some(Operation::Spawn) => Err(Error::refused(format!(
                    "{} is still starting on this node",
                    stop.session
                ))),
                Some(Operation::Stop(progress)) => {
                    if kill {
                        progress.send_if_modified(|progress| {
                            let changed = !progress.kill;
                            progress.kill = true;
                            changed
                        });
                    }
                    Ok(progress.subscribe())
                }
                None => {
                    let (progress, outcome) = watch::channel(StopProgress {
                        kill,
                        outcome: None,
                    });
                    let revision = session.begin(Operation::Stop(progress.clone()));
                    let this = Arc::clone(self);
                    // The stop belongs to the node, not to whichever caller awaits its result.
                    tokio::spawn(async move { this.stop_child(stop, revision, progress).await });
                    Ok(outcome)
                }
            }
        };
        async move {
            let mut progress = progress?;
            progress
                .wait_for(|progress| progress.outcome.is_some())
                .await
                .ok()
                .and_then(|progress| progress.outcome.clone())
                .unwrap_or_else(|| {
                    Err(Error::internal(
                        "the node's stop task ended without an outcome",
                    ))
                })
        }
    }

    async fn wait_quiet(&self, name: &str, deadline_secs: u32) {
        let deadline = self.clock.monotonic() + Duration::from_secs(u64::from(deadline_secs));
        loop {
            let quiet = self.backend.status(name).await.is_ok_and(|reply| {
                !reply.known
                    || reply
                        .status
                        .is_some_and(|s| !s.running || (s.settled == Some(true) && !s.asking))
            });
            if quiet || self.clock.monotonic() >= deadline {
                return;
            }
            self.clock.sleep(QUIET_POLL).await;
        }
    }

    async fn stop_child(
        self: &Arc<Self>,
        stop: StopBody,
        revision: u64,
        progress: watch::Sender<StopProgress>,
    ) {
        let name = stop.session;
        if stop.mode == StopMode::Quiet {
            let mut expedite = progress.subscribe();
            tokio::select! {
                biased;
                _ = expedite.wait_for(|progress| progress.kill) => {},
                () = self.wait_quiet(&name, stop.deadline_secs) => {},
            }
        }
        let stopped = self.backend.stop(&name).await.and_then(|why| match why {
            None => Ok(()),
            Some(why) => Err(Error::refused(format!("{name} did not exit: {why}"))),
        });
        let reply = self.backend.status(&name).await;
        let watch = {
            let mut state = self.state();
            let (reported, watch) = match self.publish_report(&mut state, &name, revision, reply) {
                Ok(watch) => (Ok(()), watch),
                Err(e) => (Err(e), None),
            };
            progress.send_modify(|progress| progress.outcome = Some(stopped.and(reported)));
            watch
        };
        if let Some(watch) = watch {
            self.forward(&name, watch).await;
        }
    }

    async fn report(self: &Arc<Self>, name: &str, revision: u64) -> Result<(), Error> {
        let reply = self.backend.status(name).await;
        let watch = self.publish_report(&mut self.state(), name, revision, reply)?;
        if let Some(watch) = watch {
            self.forward(name, watch).await;
        }
        Ok(())
    }

    /// A probe can only publish while it is still the newest read of this session.
    fn publish_report(
        &self,
        state: &mut State,
        name: &str,
        revision: u64,
        reply: Result<StatusReply, Error>,
    ) -> Result<Option<Arc<()>>, Error> {
        let Some(session) = state
            .sessions
            .get_mut(name)
            .filter(|s| s.revision == revision)
        else {
            return Ok(None);
        };
        session.operation = None;
        Ok(self.observe(name, session, reply?))
    }

    fn observe(&self, name: &str, session: &mut Session, reply: StatusReply) -> Option<Arc<()>> {
        let status = if reply.known {
            reply.status?
        } else if let Some(terminal) = session.terminal.take() {
            terminal
        } else if session.needs_status || session.running() {
            SessionStatus::not_running(session.reported.clone())
        } else {
            return None;
        };

        if !status.running {
            if let Some(pending) = session.terminal.take() {
                self.finish_status(name, session, pending);
            } else if session.needs_status || session.reported.as_ref() != Some(&status) {
                self.finish_status(name, session, status);
            }
            return None;
        }

        // Even a fresh running status that hits backpressure supersedes the older stopped status.
        let was_ending = session.terminal.take().is_some();
        let new_child = session.reported.as_ref().is_some_and(|last| {
            last.running && last.pid.is_some() && status.pid.is_some() && last.pid != status.pid
        });
        if was_ending || new_child {
            session.reported = None;
            session.watch = None;
        }
        if session.reported.as_ref() != Some(&status) {
            session.needs_status = true;
            if let Some(file) = &status.session
                && session.reported.as_ref().and_then(|s| s.session.as_ref()) != Some(file)
            {
                self.tails.forget_other_file(name, file);
            }
            if !self.enqueue(
                name,
                session,
                SessionEvent::Status {
                    status: status.clone(),
                },
            ) {
                return None;
            }
            session.reported = Some(status);
        }
        session.needs_status = false;
        if session.watch.is_some() {
            return None;
        }
        let watch = Arc::new(());
        session.watch = Some(Arc::clone(&watch));
        Some(watch)
    }

    fn finish_status(&self, name: &str, session: &mut Session, status: SessionStatus) {
        session.watch = None;
        // Queue remaining transcript bytes before the stopped status. Outbox pressure can clear later;
        // a stopped child cannot repair an unreadable tail.
        match self
            .tails
            .flush(name, &|| self.uplink.backlog_bytes(), &mut |name, event| {
                self.enqueue(name, session, event)
            }) {
            Ok(true) => {}
            Ok(false) => {
                session.terminal = Some(status);
                return;
            }
            Err(e) => tracing::warn!(
                "node: stopped {name} with an incomplete transcript tail: {}",
                e.message()
            ),
        }
        if self.enqueue(
            name,
            session,
            SessionEvent::Status {
                status: status.clone(),
            },
        ) {
            self.tails.forget(name);
            session.terminal = None;
            session.reported = Some(status);
            session.needs_status = false;
        } else {
            session.terminal = Some(status);
        }
    }

    /// Forward agent events until the watch resets or a lifecycle report replaces this registration.
    async fn forward(self: &Arc<Self>, name: &str, watch: Arc<()>) {
        let mut stream = match self.backend.watch(name, None).await {
            Ok(stream) => stream,
            Err(e) => {
                self.unwatch(name, &watch);
                tracing::warn!("node: watch {name}: {}", e.message());
                return;
            }
        };
        if !self
            .state()
            .sessions
            .get(name)
            .is_some_and(|s| s.owns_watch(&watch))
        {
            return;
        }
        let this = Arc::clone(self);
        let name = name.to_owned();
        tokio::spawn(async move {
            while let Some(frame) = stream.next().await {
                match frame {
                    WatchFrame::Event { pid, event, .. } => {
                        let mut state = this.state();
                        let Some(session) = state
                            .sessions
                            .get_mut(&name)
                            .filter(|s| s.owns_watch(&watch))
                        else {
                            break;
                        };
                        if matches!(session.operation, Some(Operation::Spawn)) {
                            continue;
                        }
                        this.enqueue(&name, session, SessionEvent::Agent { pid, event });
                        this.push_tails(&mut state, Some(&name));
                    }
                    WatchFrame::Reset { .. } => break,
                    WatchFrame::Hello { .. } => {}
                }
            }
            this.unwatch(&name, &watch);
        });
    }

    fn unwatch(&self, name: &str, watch: &Arc<()>) {
        if let Some(session) = self
            .state()
            .sessions
            .get_mut(name)
            .filter(|s| s.owns_watch(watch))
        {
            session.watch = None;
        }
    }

    /// Report changed status, including outcomes not yet queued even after their home disappeared.
    pub async fn poll(self: &Arc<Self>) {
        let mut sessions: BTreeSet<String> = self
            .state()
            .sessions
            .iter()
            .filter(|(_, s)| s.needs_status || s.terminal.is_some() || s.running())
            .map(|(name, _)| name.clone())
            .collect();
        match self.backend.homes().await {
            Ok(homes) => sessions.extend(homes.into_keys()),
            Err(e) => tracing::warn!("node: homes: {}", e.message()),
        }
        for name in sessions {
            let revision = {
                let mut state = self.state();
                let session = state.sessions.entry(name.clone()).or_default();
                if session.operation.is_some() {
                    continue;
                }
                session.next_probe()
            };
            if let Err(e) = self.report(&name, revision).await {
                tracing::warn!("node: status of {name}: {}", e.message());
            }
        }
        self.push_tails(&mut self.state(), None);
    }
}

#[cfg(test)]
mod tests;
