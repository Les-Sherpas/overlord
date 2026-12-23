//! The session host's seam for sessions that run on a node (docs/design/distributed-overlord, plan T4).
//! [`RemoteBackend`] is a [`Backend`] whose every call is a frame to the session's node over its uplink
//! ([`Links::call`]): `start` a `spawn`, `prompt`, `notify`, `steer`, `abort` and `answer` a `send`, `stop` a `stop`.
//! What it reads (`status`, `foreground`, `watch`) comes from the node's `event` frames ([`crate::node::placed`]). The
//! session file `status` and `watch` name is the central's copy of the node's once it holds one
//! ([`crate::node::mirror`]), so what reads a session's file here reads a node session's too; a `start` whose
//! `restore` is that copy resumes the node's own file.
//!
//! [`Routed`] is overlordd's session host: a session [`Backend::place`]d on a node goes to [`RemoteBackend`], every
//! other to the local one, so a node's session is addressed by name like any other. Only `place` puts a session on a
//! node: what a node reports never does ([`crate::node::placed`]).
//!
//! What `overlord-node/1` carries no frame for (switching the model, a fresh session, an agent command, the agent's
//! own `/move` of its cwd) is refused for a node's session; a move between holders is `node::r#move`'s. A node
//! session starts with its session layer (`bind::node_session_env`: who it is,
//! its workspace and its own session token, so its Overlord extensions and merge guard run and its `overlord` MCP
//! entry reaches this central through the URL the node binds), and nothing else of the central's: no other variable
//! and no central-side file (the spec's system prompt file, config overlays and plugin dirs are paths on the
//! central); its cwd is the node's replica. A start without the layer is refused before any frame leaves.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_node_proto::session::{
    AskReply, ImageContent, OwnerReviewRequest, SessionStatus, SpawnSpec, StreamingBehavior,
};
use overlord_node_proto::{
    AskApprovalBody, Body, NodeId, NodeUpgrade, NodeUpgradeState, SendBody, SendMessage, SpawnBody,
    StopBody, StopMode,
};
use serde_json::Value;

use super::agent_commands::AgentCommand;
use super::backend::{
    Backend, BoxFuture, ReassignChild, ReassignTarget, SecretCommand, WatchStream,
};
use super::protocol::{Foreground, StatusReply};
use super::supervisor::Quiet;
use super::watch::WatchCursor;
use crate::node::approval::{command_problem, why_problem};
use crate::node::link::{Links, LiveNode};
use crate::node::offline::{OfflineChoice, Parked};
use crate::node::placed::{
    AfterStop, NodeStop, PlacedView, PlacementCall, PlacementId, asleep_or_revoked,
};
use crate::session_files::session::SessionModel;

/// How long a `stop` lets the node wait for the session's turn to end before it kills the child.
pub const STOP_DEADLINE_SECS: u32 = 60;

/// The sessions placed on nodes, driven over their uplinks.
#[derive(Debug, Clone)]
pub struct RemoteBackend {
    links: Arc<Links>,
}

fn not_placed(session: &str) -> Error {
    Error::refused(format!("rpc {session} is not placed on a node"))
}

fn no_frame(session: &str, what: &str) -> Error {
    Error::refused(format!(
        "rpc {session} runs on a node, and overlord-node/1 carries no frame to {what}"
    ))
}

impl RemoteBackend {
    pub fn new(links: Arc<Links>) -> RemoteBackend {
        RemoteBackend { links }
    }

    fn placed(&self, session: &str) -> Result<PlacedView, Error> {
        self.links
            .placed
            .get(session)
            .ok_or_else(|| not_placed(session))
    }

    /// `placed`'s status, its session file the central's copy of it once that exists.
    fn status_here(&self, placed: PlacedView) -> Option<SessionStatus> {
        let mut status = placed.status?;
        if let Some(held) = status
            .session
            .as_deref()
            .and_then(|file| self.links.mirrors.held(&placed.node, file))
        {
            status.session = Some(held);
        }
        Some(status)
    }

    /// `spec` as `placed`'s node runs it: its env bound to the central, its restore file mapped to the node's mirror,
    /// its label kept, and the central-only fields (cwd, system prompt, config, plugin dirs) dropped.
    fn node_spec(&self, spec: &SpawnSpec, placed: &PlacedView) -> Result<SpawnSpec, Error> {
        let restore = spec.restore.as_deref().map(|restore| {
            self.links
                .mirrors
                .on_node(&placed.node, restore)
                .unwrap_or_else(|| restore.to_owned())
        });
        Ok(SpawnSpec {
            cwd: None,
            env: crate::bind::node_session_env(&spec.session, &spec.env)?,
            label: spec.label.clone().or_else(|| Some(placed.label.clone())),
            restore,
            append_system_prompt: Vec::new(),
            config: Vec::new(),
            plugin_dirs: Vec::new(),
            fork: None,
            ..spec.clone()
        })
    }

    /// `session`'s placement, refused while it is parked: its node takes no frame until it is back.
    fn awake(&self, session: &str) -> Result<PlacedView, Error> {
        Self::require_awake(session, self.placed(session)?)
    }

    fn require_awake(session: &str, placed: PlacedView) -> Result<PlacedView, Error> {
        if let Some(parked) = placed.parked {
            return Err(Error::Unavailable(format!(
                "node_unavailable: rpc {session} is parked: node {} is {}; the user chooses wait, move or fail (`overlord node choose {session} --choice …`)",
                placed.node_name,
                asleep_or_revoked(parked.reason)
            )));
        }
        Ok(placed)
    }

    fn claim_view(&self, session: &str, claim: PlacementId) -> Result<PlacedView, Error> {
        let (_, placed) = self
            .links
            .placed
            .claimed(session)
            .filter(|(id, _)| *id == claim)
            .ok_or_else(|| {
                Error::refused(format!(
                    "{session}'s placement changed before its node request"
                ))
            })?;
        Ok(placed)
    }

    /// The move addresses only the placement it claimed, never a new placement that took its name.
    pub(crate) async fn start_claimed(
        &self,
        spec: &SpawnSpec,
        claim: PlacementId,
    ) -> Result<(), Error> {
        let placed = Self::require_awake(&spec.session, self.claim_view(&spec.session, claim)?)?;
        self.start_on(spec, claim, &placed).await
    }

    async fn start_on(
        &self,
        spec: &SpawnSpec,
        claim: PlacementId,
        placed: &PlacedView,
    ) -> Result<(), Error> {
        let session = &spec.session;
        let body = self.spawn_body(spec, placed)?;
        let sent = self
            .links
            .call_placed(&placed.node, session, claim, PlacementCall::Spawn, body)
            .await;
        if matches!(&sent, Err(Error::Refused { .. })) {
            self.links.placed.spawn_refused(session, claim);
        }
        sent
    }

    fn spawn_body(&self, spec: &SpawnSpec, placed: &PlacedView) -> Result<Body, Error> {
        refuse_unless_startable(
            &spec.session,
            placed,
            &self.links.live(),
            self.links.release(),
        )?;
        Ok(Body::Spawn(SpawnBody {
            replica: placed.replica.clone(),
            ticket: None,
            spec: self.node_spec(spec, placed)?,
        }))
    }

    async fn send(&self, session: &str, message: SendMessage) -> Result<(), Error> {
        let placed = self.awake(session)?;
        self.links
            .call(
                &placed.node,
                Body::Send(SendBody {
                    session: session.to_owned(),
                    message,
                }),
            )
            .await
    }

    /// Place `session` on the online node named `node`, in `replica`.
    fn place_now(&self, session: &str, node: &str, replica: &str) -> Result<(), Error> {
        let live = self
            .links
            .node_named(node)
            .filter(|n| n.online)
            .ok_or_else(|| {
                Error::Unavailable(format!(
                    "node_unavailable: node {node} is not online: it never linked to this central since its start, or its last load is older than {} s",
                    crate::node::link::LOAD_STALE.as_secs()
                ))
            })?;
        check_replica(replica)?;
        self.links
            .placed
            .place(session, &live.id, &live.name, replica)
    }
}

/// Refuses a start of `session` on its placed node while that node cannot take it: the session still stopping or
/// running there, the node on another release than the central's (`central_release`), or one older than the
/// session layer.
fn refuse_unless_startable(
    session: &str,
    placed: &PlacedView,
    live: &[LiveNode],
    central_release: &str,
) -> Result<(), Error> {
    if placed.stopping.is_some() {
        return Err(Error::refused(format!(
            "rpc {session} is stopping on node {}: start it again once its node reports it stopped",
            placed.node_name
        )));
    }
    if let Some(status) = placed.status.as_ref().filter(|s| s.running) {
        return Err(Error::refused(format!(
            "rpc {session} is still running on node {} (pid {})",
            placed.node_name,
            status.pid.unwrap_or_default()
        )));
    }
    if let Some(node) = live.iter().find(|n| n.id == placed.node) {
        refuse_unless_node_startable(session, node, central_release)?;
    }
    Ok(())
}

/// Node compatibility, independent of whether the current child has stopped yet.
pub(crate) fn refuse_unless_node_startable(
    session: &str,
    node: &LiveNode,
    central_release: &str,
) -> Result<(), Error> {
    if !node.on_central_release {
        return Err(Error::refused(format!(
            "node {} runs {} and the central {central_release}: it takes no session until it moved to the central's \
             release ({})",
            node.name,
            node.version().unwrap_or("another release"),
            upgrade_progress(node.upgrade())
        )));
    }
    if node
        .hello
        .as_ref()
        .is_some_and(|h| h.caps.session_layer < 1)
    {
        return Err(Error::refused(format!(
            "node {} predates the session layer: it would not bind OVERLORD_URL for {session}, whose merge guard \
             and overlord MCP entry would then send its token to the node's own loopback; upgrade the node's \
             overlord to this central's release",
            node.name
        )));
    }
    Ok(())
}

/// Where a node stands in its move to the central's release, as a refused start says it.
fn upgrade_progress(upgrade: Option<&NodeUpgrade>) -> String {
    upgrade.map_or_else(
        || "it moves on its next connection".to_owned(),
        |u| match u.state {
            NodeUpgradeState::Failed => format!(
                "its move to {} failed: {}",
                u.version,
                u.detail.as_deref().unwrap_or("no detail")
            ),
            NodeUpgradeState::Installing => format!("installing {}", u.version),
            NodeUpgradeState::Restarting => format!("restarting into {}", u.version),
        },
    )
}

/// A replica is a relative path inside the node's home: no `..`, not absolute, not empty.
pub(crate) fn check_replica(replica: &str) -> Result<(), Error> {
    let path = std::path::Path::new(replica);
    let inside = !replica.is_empty()
        && path.is_relative()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if inside {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "replica {replica:?}: a path relative to the node's home, e.g. folders/notes, with no `..`"
        )))
    }
}

impl RemoteBackend {
    async fn stop_child(&self, session: &str, after: AfterStop) -> Result<(), Error> {
        let (claim, placed) = self
            .links
            .placed
            .claimed(session)
            .ok_or_else(|| not_placed(session))?;
        self.stop_on(session, claim, placed, after).await
    }

    /// Send a stop for the exact remote claim, without routing to a local home.
    pub(crate) async fn stop_claimed(
        &self,
        session: &str,
        claim: PlacementId,
        after: AfterStop,
    ) -> Result<(), Error> {
        let placed = self.claim_view(session, claim)?;
        self.stop_on(session, claim, placed, after).await
    }

    /// `node stop` addresses only this placement. Admission retires its node membership, not its worker files.
    pub(crate) async fn stop_node_member(
        &self,
        session: &str,
        claim: PlacementId,
        workspace: &str,
        now: f64,
    ) -> Result<(), Error> {
        let placed = Self::require_awake(session, self.claim_view(session, claim)?)?;
        let pending = self
            .links
            .placed
            .begin_node_stop(session, claim, workspace)?;
        self.send_stop(session, claim, &placed.node, pending, now)
            .await
    }

    async fn send_stop(
        &self,
        session: &str,
        claim: PlacementId,
        node: &NodeId,
        pending: NodeStop<'_>,
        now: f64,
    ) -> Result<(), Error> {
        self.links
            .call_placed(
                node,
                session,
                claim,
                PlacementCall::Stop(pending.attempt()),
                Self::quiet_stop(session),
            )
            .await?;
        pending.admitted(now)
    }

    fn quiet_stop(session: &str) -> Body {
        Body::Stop(StopBody {
            session: session.to_owned(),
            mode: StopMode::Quiet,
            deadline_secs: STOP_DEADLINE_SECS,
        })
    }

    fn require_local_retirement(&self, session: &str) -> Result<(), Error> {
        if !self.links.placed.has_claim(session, None) {
            return Err(Error::refused(format!(
                "{session}: node home closure cannot be confirmed for retirement"
            )));
        }
        Ok(())
    }

    async fn stop_on(
        &self,
        session: &str,
        claim: PlacementId,
        placed: PlacedView,
        after: AfterStop,
    ) -> Result<(), Error> {
        let placed = Self::require_awake(session, placed)?;
        let pending = self.links.placed.begin_legacy_stop(session, claim, after)?;
        self.send_stop(session, claim, &placed.node, pending, self.links.now())
            .await
    }
}

impl Backend for RemoteBackend {
    fn reassign_target<'a>(&'a self, _session: &'a str) -> BoxFuture<'a, ReassignTarget> {
        Box::pin(async { Ok(ReassignTarget::Remote) })
    }

    fn remote_reassign_pid<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<u32>> {
        Box::pin(async move {
            let placed = self.links.placed.get(session).ok_or_else(|| {
                Error::refused(format!(
                    "rpc {session}: the holder's remote placement disappeared"
                ))
            })?;
            Ok(placed.status.filter(|s| s.running).and_then(|s| s.pid))
        })
    }

    fn owner_review<'a>(
        &'a self,
        owner: &'a str,
        request: &'a OwnerReviewRequest,
    ) -> BoxFuture<'a, String> {
        Box::pin(async move {
            let (claim, placed) = self.links.placed.claimed_owner_review(owner)?;
            let placed = Self::require_awake(owner, placed)?;
            self.links
                .owner_review(&placed.node, owner, claim, request)
                .await
        })
    }

    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.links.placed.home(session, cwd, label) {
                Ok(())
            } else {
                Err(not_placed(session))
            }
        })
    }

    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        Box::pin(async move {
            Ok(self
                .links
                .placed
                .all()
                .into_iter()
                .map(|p| (p.session, p.label))
                .collect())
        })
    }

    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.links.placed.rename(session, label) {
                Ok(())
            } else {
                Err(not_placed(session))
            }
        })
    }

    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let (claim, placed) = self
                .links
                .placed
                .claimed(&spec.session)
                .ok_or_else(|| not_placed(&spec.session))?;
            let placed = Self::require_awake(&spec.session, placed)?;
            self.start_on(spec, claim, &placed).await
        })
    }

    /// The placement goes once the node reports the child not running.
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            self.stop_child(session, AfterStop::Forget).await?;
            Ok(None)
        })
    }

    /// Stop the child and keep the placement, for the next start on the same node and replica. `overlord-node/1`'s
    /// `stop` has no relaunch mode: the node ends the child as for a stop.
    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            self.stop_child(session, AfterStop::Keep).await?;
            Ok(None)
        })
    }

    fn local_home_known<'a>(&'a self, _: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }

    fn close_local_home<'a>(&'a self, session: &'a str) -> BoxFuture<'a, &'static str> {
        Box::pin(async move {
            self.require_local_retirement(session)?;
            Ok("already gone")
        })
    }

    /// A session stopping for good is no longer known here, as a local session once stopped.
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        Box::pin(async move {
            Ok(
                match self
                    .links
                    .placed
                    .get(session)
                    .filter(|p| p.stopping != Some(AfterStop::Forget))
                {
                    Some(placed) => StatusReply {
                        known: true,
                        status: self.status_here(placed),
                    },
                    None => StatusReply {
                        known: false,
                        status: None,
                    },
                },
            )
        })
    }

    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        Box::pin(async move {
            Ok(self
                .links
                .placed
                .all()
                .into_iter()
                .filter(|p| p.status.as_ref().is_some_and(|s| s.running))
                .map(|p| (p.session, None))
                .collect())
        })
    }

    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.send(
            session,
            SendMessage::Prompt {
                text: text.to_owned(),
                behavior,
                images: images.to_vec(),
            },
        ))
    }

    fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.send(
            session,
            SendMessage::Notice {
                text: text.to_owned(),
            },
        ))
    }

    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        Box::pin(async move {
            Ok(self
                .links
                .placed
                .get(session)
                .and_then(|p| p.status)
                .filter(|s| s.running)
                .and_then(|s| s.pid.map(|pid| Foreground { pid, argv: s.argv })))
        })
    }

    fn set_model<'a>(
        &'a self,
        session: &'a str,
        _model: &'a str,
        _thinking: Option<&'a str>,
        _role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        Box::pin(async move { Err(no_frame(session, "switch its model")) })
    }

    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move { Err(no_frame(session, "start a fresh session")) })
    }

    fn command<'a>(&'a self, session: &'a str, _command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        Box::pin(async move { Err(no_frame(session, "run an agent command")) })
    }

    fn secret<'a>(&'a self, session: &'a str, _command: &'a SecretCommand) -> BoxFuture<'a, Value> {
        Box::pin(async move {
            Err(Error::refused(format!(
                "{session} runs on a node, and overlord-node/1 carries no frame to hand its agent a secret: \
                 get_credential reaches only sessions the central hosts; use with_credentials"
            )))
        })
    }

    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.prompt(session, text, Some(StreamingBehavior::Steer), images)
    }

    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.send(session, SendMessage::Abort))
    }

    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.send(
            session,
            SendMessage::AskReply {
                pid,
                request: request.to_owned(),
                reply: reply.clone(),
            },
        ))
    }

    fn watch<'a>(
        &'a self,
        session: &'a str,
        _after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        Box::pin(async move {
            let node = self.placed(session)?.node;
            self.links
                .placed
                .watch(session, |file| self.links.mirrors.held(&node, file))
        })
    }

    fn node_of(&self, session: &str) -> Option<String> {
        self.links.placed.get(session).map(|p| p.node_name)
    }

    fn nodes(&self) -> Vec<LiveNode> {
        self.links.live()
    }

    fn links(&self) -> Option<Arc<Links>> {
        Some(Arc::clone(&self.links))
    }

    fn place<'a>(&'a self, session: &'a str, node: &'a str, replica: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.place_now(session, node, replica) })
    }

    fn unplace<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.links.placed.unplace(session) })
    }

    /// Refused for a command or a why the card cannot show ([`command_problem`], [`why_problem`]: the node refuses
    /// them too, but the session hears it now), for a parked session, and for a node whose `hello` does not name
    /// `caps.ask_approval` (an overlordd older than it, which would refuse the frame's `t`).
    fn ask_approval(&self, ask: AskApprovalBody) -> BoxFuture<'_, String> {
        Box::pin(async move {
            if let Some(problem) = command_problem(&ask.command).or_else(|| why_problem(&ask.why)) {
                return Err(Error::refused(problem));
            }
            let placed = self.awake(&ask.session)?;
            let level = self
                .links
                .live()
                .into_iter()
                .find(|n| n.id == placed.node)
                .and_then(|n| n.hello)
                .map_or(0, |hello| hello.caps.ask_approval);
            if level == 0 {
                return Err(Error::refused(format!(
                    "node {} runs an overlordd that takes no approval ask (its hello names no caps.ask_approval): \
                     update overlord on that node, then ask again",
                    placed.node_name
                )));
            }
            self.links
                .call(&placed.node, Body::AskApproval(ask))
                .await?;
            Ok(placed.node_name)
        })
    }

    fn unlink(&self, node: &NodeId) {
        self.links.unlink(node);
    }

    fn parked(&self, session: &str) -> Option<Parked> {
        self.links.placed.get(session).and_then(|p| p.parked)
    }

    fn choose_offline<'a>(
        &'a self,
        session: &'a str,
        choice: OfflineChoice,
    ) -> BoxFuture<'a, PlacedView> {
        Box::pin(async move { self.links.placed.choose(session, choice) })
    }
}

/// overlordd's session host: a session placed on a node goes to its node, every other to `local`. A session has one
/// home, and this machine's wins: a placement naming a session the local host knows (it got a home here after it was
/// placed) is dropped at the first call that meets it, and the call goes local.
#[derive(Debug, Clone)]
pub struct Routed {
    local: Arc<dyn Backend>,
    remote: RemoteBackend,
}

impl Routed {
    /// `local` beside `links`' nodes; the vault takes a closed window's secrets back through `local`, the only host
    /// that registers one ([`crate::vault::CentralVault::revoke_through`]).
    pub fn new(local: Arc<dyn Backend>, links: Arc<Links>) -> Routed {
        links.vault.revoke_through(Arc::downgrade(&local));
        Routed {
            local,
            remote: RemoteBackend::new(links),
        }
    }

    /// Where `session`'s calls go. A local host that cannot say whether it knows a placed session fails the call.
    async fn of(&self, session: &str) -> Result<&dyn Backend, Error> {
        Ok(if self.remote_route(session).await?.is_some() {
            &self.remote
        } else {
            self.local.as_ref()
        })
    }

    /// Capture the placement before consulting the local host; it may be replaced during that call.
    async fn remote_route(
        &self,
        session: &str,
    ) -> Result<Option<(PlacementId, PlacedView)>, Error> {
        let Some((claim, placed)) = self.remote.links.placed.claimed(session) else {
            return Ok(None);
        };
        if self.local.status(session).await?.known {
            self.drop_collision(session, claim, &placed.node_name);
            return Ok(None);
        }
        Ok(Some((claim, placed)))
    }

    fn drop_collision(&self, session: &str, claim: PlacementId, node: &str) {
        tracing::warn!(
            "session {session} is placed on node {node} and runs on this machine: dropping that placement, the session stays here"
        );
        self.remote.links.placed.forget_if(session, Some(claim));
    }

    async fn stop_routed(&self, session: &str, after: AfterStop) -> Result<Option<String>, Error> {
        if let Some((claim, placed)) = self.remote_route(session).await? {
            self.remote.stop_on(session, claim, placed, after).await?;
            return Ok(None);
        }
        match after {
            AfterStop::Forget => self.local.stop(session).await,
            AfterStop::Keep => self.local.stop_for_relaunch(session).await,
        }
    }
}

impl Backend for Routed {
    fn reassign_target<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ReassignTarget> {
        Box::pin(async move { self.of(session).await?.reassign_target(session).await })
    }

    fn remote_reassign_pid<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<u32>> {
        Box::pin(async move {
            if self.local.status(session).await?.known {
                return Err(Error::refused(format!(
                    "rpc {session}: the holder is no longer remote"
                )));
            }
            self.remote.remote_reassign_pid(session).await
        })
    }

    fn term_for_reassign<'a>(
        &'a self,
        session: &'a str,
        target: ReassignChild,
        timeout: Duration,
    ) -> BoxFuture<'a, u32> {
        // Only the local supervisor can issue this token or act on it. Do not select a new route or child.
        self.local.term_for_reassign(session, target, timeout)
    }

    fn owner_review<'a>(
        &'a self,
        owner: &'a str,
        request: &'a OwnerReviewRequest,
    ) -> BoxFuture<'a, String> {
        Box::pin(async move { self.of(owner).await?.owner_review(owner, request).await })
    }

    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.of(session).await?.home(session, cwd, label).await })
    }

    /// The nodes' sessions, then this machine's over them: a name both report is this machine's.
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        Box::pin(async move {
            let local = self.local.homes().await?;
            let mut homes = self.remote.homes().await?;
            for session in local.keys().filter(|s| homes.contains_key(*s)) {
                if let Some((claim, placed)) = self.remote.links.placed.claimed(session) {
                    self.drop_collision(session, claim, &placed.node_name);
                }
            }
            homes.extend(local);
            Ok(homes)
        })
    }

    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.of(session).await?.rename(session, label).await })
    }

    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.of(&spec.session).await?.start(spec).await })
    }

    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(self.stop_routed(session, AfterStop::Forget))
    }

    fn close_local_home<'a>(&'a self, session: &'a str) -> BoxFuture<'a, &'static str> {
        Box::pin(async move {
            self.remote.require_local_retirement(session)?;
            let detail = self.local.close_local_home(session).await?;
            self.remote.require_local_retirement(session)?;
            Ok(detail)
        })
    }

    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(self.stop_routed(session, AfterStop::Keep))
    }

    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        Box::pin(async move { self.of(session).await?.status(session).await })
    }

    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        Box::pin(async move {
            let mut live = self.remote.live_agents().await?;
            live.extend(self.local.live_agents().await?);
            Ok(live)
        })
    }

    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.of(session)
                .await?
                .prompt(session, text, behavior, images)
                .await
        })
    }

    fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.of(session).await?.notify(session, text).await })
    }

    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        Box::pin(async move { self.of(session).await?.foreground(session).await })
    }

    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
        role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        Box::pin(async move {
            self.of(session)
                .await?
                .set_model(session, model, thinking, role)
                .await
        })
    }

    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move { self.of(session).await?.fresh_session(session).await })
    }

    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move { self.of(session).await?.move_session(session, dir).await })
    }

    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        self.local.quiesce(bound)
    }

    fn restart(&self) -> BoxFuture<'_, ()> {
        self.local.restart()
    }

    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        Box::pin(async move { self.of(session).await?.command(session, command).await })
    }

    fn secret<'a>(&'a self, session: &'a str, command: &'a SecretCommand) -> BoxFuture<'a, Value> {
        Box::pin(async move { self.of(session).await?.secret(session, command).await })
    }

    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.of(session).await?.steer(session, text, images).await })
    }

    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.of(session).await?.abort(session).await })
    }

    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.of(session)
                .await?
                .answer(session, pid, request, reply)
                .await
        })
    }

    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        Box::pin(async move { self.of(session).await?.watch(session, after).await })
    }

    /// The placement's node; one that collides with a local session is dropped by the next call that meets it
    /// (`status` comes before a pane reads its badge).
    fn node_of(&self, session: &str) -> Option<String> {
        self.remote.node_of(session)
    }

    fn nodes(&self) -> Vec<LiveNode> {
        self.remote.nodes()
    }

    fn links(&self) -> Option<Arc<Links>> {
        self.remote.links()
    }

    fn local_home_known<'a>(&'a self, session: &'a str) -> BoxFuture<'a, bool> {
        self.local.local_home_known(session)
    }

    /// Refused for a session this machine hosts already, and when the local host cannot say whether it does.
    fn place<'a>(&'a self, session: &'a str, node: &'a str, replica: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.local_home_known(session).await? {
                return Err(Error::refused(format!(
                    "rpc {session} has a home on this machine already: it cannot be placed on node {node}"
                )));
            }
            self.remote.place_now(session, node, replica)
        })
    }

    fn unplace<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        self.remote.unplace(session)
    }

    /// Refused for a session this machine hosts (no node to ask) and for one no node holds: a machine change is asked
    /// where the machine is.
    fn ask_approval(&self, ask: AskApprovalBody) -> BoxFuture<'_, String> {
        Box::pin(async move {
            if self.remote.node_of(&ask.session).is_none() {
                return Err(Error::refused(format!(
                    "rpc {}: this session runs on the central, not on a node, so it has no machine change to ask for",
                    ask.session
                )));
            }
            self.of(&ask.session).await?.ask_approval(ask).await
        })
    }

    fn unlink(&self, node: &NodeId) {
        self.remote.unlink(node);
    }

    fn parked(&self, session: &str) -> Option<Parked> {
        self.remote.parked(session)
    }

    fn choose_offline<'a>(
        &'a self,
        session: &'a str,
        choice: OfflineChoice,
    ) -> BoxFuture<'a, PlacedView> {
        self.remote.choose_offline(session, choice)
    }
}

pub mod reply;

#[cfg(test)]
pub(crate) mod fake_node;

#[cfg(test)]
mod tests;
