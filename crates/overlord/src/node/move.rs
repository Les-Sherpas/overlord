//! Moving a session between holders (docs/design/distributed-overlord README section 7, decisions D8 and D9):
//! from this machine to a node, from a node to this machine, or from one node to another.
//!
//! A move happens **between turns only**: it waits for the session's quiet point (no turn running, no form asked),
//! never aborting one, then stops the session, copies its transcript to the new holder, proves the copy by digest at
//! both ends and starts the session there on that copy.
//!
//! Both holders must be able to transfer the transcript and start the session before the source is stopped. The
//! transcript is copied and verified before the placement and lease move. A definite failure restores the source's
//! placement and lease if the move still owns them, then resumes its original transcript. When a stop or spawn may
//! have happened, the move leaves ownership in place instead of risking a second child.
//!
//! What travels is the session file omp writes and everything under the directory beside it, where omp keeps its
//! subagent transcripts ([`super::transcript`]), over `session` frames for a node ([`super::transfer`] is the node's
//! end). `omp session pack|unpack` is not used: `unpack` answers the file it wrote as text on stdout, which this
//! repository's typed-communication rule forbids parsing. The new holder's omp resumes the transcript through
//! `--resume` (`SpawnSpec.restore`) and re-roots its recorded cwd itself: no omp change is needed (D8).
//!
//! The replica's files are not moved here: the session starts on the replica the destination holds, made empty when
//! it has none. Moving a replica's files is not this module's.
//!
//! Processes do not move (D9). Each service the session runs on this machine's processing queue declares `on_move`
//! ([`crate::processes::files::Request::on_move`]): `stop` ends it, `none` leaves it running, and `restart` (the
//! default) ends it here and tells the moved session to start it again on its new holder, where its own
//! `run_process` runs it. omp's daemon units (`UnitPolicy`) have no move policy and no move event, so the policy lives on
//! Overlord's record of the service. A node's own services are its business: a move off a node ends none of them.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use overlord_node_proto::{
    Body, NodeId, SendBody, SendMessage, SessionBody, SessionFile, SessionOp,
};
use tokio::sync::mpsc::UnboundedReceiver;

use super::lease::{self, Holder};
use super::link::{LOAD_STALE, Links};
use super::placed::{AfterStop, PlacedView, PlacementId};
use super::transcript::{self, Receiver, Tree};
use crate::future::BoxFuture;
use crate::processes::files::{self, Request};
use crate::profile::Profile;
use crate::rpc::backend::Backend;
use crate::rpc::remote::{
    RemoteBackend, STOP_DEADLINE_SECS, check_replica, refuse_unless_node_startable,
};

/// What becomes of a session's service when the session moves (decision D9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnMove {
    /// Ended here, and started again on the new holder by the session: what a service that declares nothing gets.
    #[default]
    Restart,
    /// Ended, never started again.
    Stop,
    /// Left running where it is.
    None,
}

impl OnMove {
    pub fn as_str(self) -> &'static str {
        match self {
            OnMove::Restart => "restart",
            OnMove::Stop => "stop",
            OnMove::None => "none",
        }
    }

    /// The policy a service's record declares: [`OnMove::Restart`] when it declares none.
    pub fn of(declared: Option<&str>) -> Result<OnMove, Error> {
        match declared {
            None | Some("restart") => Ok(OnMove::Restart),
            Some("stop") => Ok(OnMove::Stop),
            Some("none") => Ok(OnMove::None),
            Some(other) => Err(Error::refused(format!(
                "on_move {other:?}: restart, stop or none"
            ))),
        }
    }
}

/// Where a move sends a session, as the verb names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// This machine.
    Central,
    /// The node of that name (`overlord node list`).
    Node(String),
}

impl Target {
    /// `central` is this machine; any other word a node's name.
    pub fn parse(text: &str) -> Result<Target, Error> {
        match text {
            "" => Err(Error::refused(
                "a move names where the session goes: a node's name, or `central` for this machine",
            )),
            "central" => Ok(Target::Central),
            node => Ok(Target::Node(node.to_owned())),
        }
    }
}

/// A holder of a session: this machine or a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Central,
    Node { id: NodeId, name: String },
}

impl Place {
    pub fn name(&self) -> &str {
        match self {
            Place::Central => "central",
            Place::Node { name, .. } => name,
        }
    }

    fn holder(&self) -> Holder {
        match self {
            Place::Central => Holder::Central,
            Place::Node { id, .. } => Holder::Node(id.clone()),
        }
    }
}

/// The same launch on either holder, before its per-start token, environment and transcript path.
#[derive(Debug)]
pub struct PreparedLaunch {
    pub profile: Profile,
    pub spec: SpawnSpec,
}

/// Prepare the launch at the quiet point and record its transcript policy only once its holder is retained.
pub trait Launches: Send + Sync {
    fn prepare<'a>(&'a self, session: &'a str) -> BoxFuture<'a, PreparedLaunch>;
    fn launch(&self, prepared: &PreparedLaunch, on: &Place) -> Result<SpawnSpec, Error>;
    fn retain(&self, session: &str, on: &Place, file: &str) -> Result<(), Error>;
}

/// Ends a service's process group: `processes::host::kill_group` in overlordd, scripted in a test.
pub type Kill = Arc<dyn Fn(u32) + Send + Sync>;

/// What a move runs against.
#[derive(Clone)]
pub struct MoveDeps {
    /// overlordd's session host: this machine's sessions and, over their uplinks, the nodes'.
    pub rpc: Arc<dyn Backend>,
    pub links: Arc<Links>,
    /// The db holding the replicas' leases and the node registry.
    pub db: Arc<Mutex<Db>>,
    /// This machine's omp sessions root (`<agent dir>/sessions`).
    pub sessions_root: PathBuf,
    /// Every root this machine's sessions run in, with the replica prefix it stands for, read in order: `D5`'s home
    /// (`~/.overlord/home`, whose replicas are `folders/x` and `repos/x` as they sit) and the worktrees root
    /// (`~/.herdr/worktrees` until D5's migration, each session there being a node's `worktrees/<slug>`). A central
    /// session's replica id is its cwd relative to the root it sits under, so it means the same on either machine.
    pub roots: Vec<(PathBuf, PathBuf)>,
    /// This machine's processing queue directory.
    pub processes: PathBuf,
    pub launches: Arc<dyn Launches>,
    pub kill: Kill,
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for MoveDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MoveDeps")
            .field("sessions_root", &self.sessions_root)
            .field("roots", &self.roots)
            .field("processes", &self.processes)
            .finish_non_exhaustive()
    }
}

/// A move done.
#[derive(Debug, Clone, PartialEq)]
pub struct Moved {
    pub session: String,
    pub from: String,
    pub to: String,
    pub replica: String,
    /// The transcript's digest, the same on both holders.
    pub digest: String,
    /// How many files the transcript holds: the session file and its subagent transcripts and spills.
    pub files: usize,
    /// The session file on the new holder.
    pub file: String,
    /// How long the move waited for the quiet point, in seconds.
    pub waited_s: f64,
    /// The session's services, by command: ended for good, left running, and ended to be started again.
    pub stopped: Vec<String>,
    pub kept: Vec<String>,
    pub restart: Vec<String>,
}

/// How long a move waits for a turn to end: a long tool call is let finish.
pub const QUIET_WITHIN: Duration = Duration::from_mins(15);
/// How often a waiting move reads the session's status again.
pub const POLL: Duration = Duration::from_secs(1);
/// The `session` frame's level this central needs of a node: `read` names the session file, so a stopping session is
/// never asked where its transcript is.
pub const MOVES: u32 = 2;
/// How long a node has to answer one step of a transfer.
pub const TRANSFER_WITHIN: Duration = Duration::from_secs(120);

/// Move `session` to `target`, resuming the source on definite failure if it still owns the session.
pub async fn move_session(deps: &MoveDeps, session: &str, target: &Target) -> Result<Moved, Error> {
    // Hold the move claim until the last start or recovery completes.
    let _moving = deps.links.begin_move(session)?;
    let (from, source) = holder_of(deps, session).await?;
    let to = resolve(deps, target)?;
    if from == to {
        return Err(Error::refused(format!(
            "{session} runs on {} already",
            to.name()
        )));
    }
    check_endpoints(deps, session, &from, &to)?;
    let replica = replica_of(deps, session, source).await?;
    check_replica(&replica)?;
    check_lease(deps, &replica, &from)?;
    let services = services_of(deps, session, &from)?;

    let (waited_s, source_file, prepared) = prepare_at_quiet(deps, session, source).await?;
    // The quiet point may take minutes; reject a node that changed release or disconnected while we waited.
    check_endpoints(deps, session, &from, &to)?;
    let copy =
        stop_and_copy_transcript(deps, &prepared, &from, &replica, &source_file, source).await?;
    let sent = copy.tree.digest();
    let recover = |e| back(deps, &prepared, &from, &replica, &source_file, source, e);

    let file = match land(deps, session, &to, &copy).await {
        Ok((file, digest)) if digest == sent => file,
        Ok((_, digest)) => {
            let e = Error::refused(format!(
                "{session}: the transcript on {} digests {digest}, not the {sent} it left {} with",
                to.name(),
                from.name()
            ));
            return Err(recover(e).await);
        }
        Err(e) => return Err(recover(e).await),
    };
    let node = match &to {
        Place::Central => None,
        Place::Node { id, name } => Some((id, name.as_str(), replica.as_str())),
    };
    match deps.rpc.local_home_known(session).await {
        Ok(false) => {}
        Ok(true) => return Err(local_home_collision(session)),
        Err(e) => return Err(recover(e).await),
    }
    let placement = match deps.links.placed.relocate(session, source, node) {
        Ok(placement) => placement,
        Err(e) => return Err(recover(e).await),
    };
    let (started, lease) = match hand_over(deps, &replica, &from, &to) {
        Ok(lease) => (
            start(deps, &prepared, &to, &replica, &file, placement.destination).await,
            Some(lease),
        ),
        Err(e) => (Err(e), None),
    };
    let unanswered = match started {
        Ok(()) => None,
        Err(Error::Unanswered(why)) => Some(why),
        Err(e) => {
            match deps.links.placed.undo_relocation(session, placement) {
                Ok(true) => {}
                Ok(false) => return Err(claim_changed(session, &from, &e)),
                Err(rollback) => {
                    return Err(Error::refused(format!(
                        "{session} did not move: {}; its placement could not be restored: {}",
                        e.message(),
                        rollback.message()
                    )));
                }
            }
            if let Some(lease) = lease
                && let Err(rollback) = put_back(
                    &crate::locks::lock(&deps.db),
                    &replica,
                    &to,
                    &lease,
                    deps.clock.now(),
                )
            {
                return Err(Error::refused(format!(
                    "{session} did not move: {}; its lease could not be restored: {}",
                    e.message(),
                    rollback.message()
                )));
            }
            return Err(recover(e).await);
        }
    };
    // A confirmed start and an unanswered start both keep the destination. Neither permits rollback on a row
    // write failure, and a replacement placement must not inherit the moved transcript's policy.
    let retain = || deps.launches.retain(session, &to, &file);
    let placed = &deps.links.placed;
    let claim = placement.destination;
    let changed = || format!("{session}'s placement changed during the move");
    if let Some(why) = unanswered {
        let detail = match placed.with_claim(session, claim, retain) {
            Some(Ok(())) => "Its placement and lease stay there".to_owned(),
            Some(Err(record)) => format!("Its row could not be updated: {}", record.message()),
            None => changed(),
        };
        return Err(Error::Unanswered(format!(
            "{session}: its start on {} could not be confirmed: {why}. {detail}; it was not restarted on {}",
            to.name(),
            from.name()
        )));
    }
    let (recorded, (stopped, kept, restart)) = placed
        .with_claim(session, claim, || {
            (retain(), settle_services(deps, &services))
        })
        .ok_or_else(|| Error::refused(changed()))?;
    if !restart.is_empty()
        && let Place::Node { id, name } = &to
    {
        notify_service_restart(deps, session, id, name, claim, &restart).await;
    }
    recorded.map_err(|e| {
        Error::refused(format!(
            "{session} started on {}, but its row could not be updated: {}",
            to.name(),
            e.message()
        ))
    })?;
    Ok(Moved {
        session: session.to_owned(),
        from: from.name().to_owned(),
        to: to.name().to_owned(),
        replica,
        digest: sent,
        files: copy.tree.files.len(),
        file,
        waited_s,
        stopped,
        kept,
        restart,
    })
}

/// Where `session` runs now: the node it is placed on, which must be online and not parked, else this machine, which
/// must know it.
async fn holder_of(deps: &MoveDeps, session: &str) -> Result<(Place, Option<PlacementId>), Error> {
    if let Some((claim, placed)) = deps.links.placed.claimed(session) {
        if placed.parked.is_some() {
            return Err(Error::Unavailable(format!(
                "node_unavailable: {session} is parked: node {} is offline, and a move reads the transcript off its holder; `overlord node choose {session} --choice …`",
                placed.node_name
            )));
        }
        return Ok((
            Place::Node {
                id: placed.node,
                name: placed.node_name,
            },
            Some(claim),
        ));
    }
    if deps.rpc.status(session).await?.known {
        return Ok((Place::Central, None));
    }
    Err(Error::refused(format!(
        "{session} runs neither on this machine nor on a node: `overlord session list`, `overlord node sessions`"
    )))
}

/// The holder `target` names: a node must be online.
fn resolve(deps: &MoveDeps, target: &Target) -> Result<Place, Error> {
    let Target::Node(name) = target else {
        return Ok(Place::Central);
    };
    let node = deps
        .links
        .node_named(name)
        .filter(|n| n.online)
        .ok_or_else(|| {
            Error::Unavailable(format!(
                "node_unavailable: node {name} is not online: it never linked to this central since its start, or its last load is older than {} s (`overlord node list`)",
                LOAD_STALE.as_secs()
            ))
        })?;
    Ok(Place::Node {
        id: node.id,
        name: node.name,
    })
}

fn check_endpoints(deps: &MoveDeps, session: &str, from: &Place, to: &Place) -> Result<(), Error> {
    let live = deps.links.live();
    for place in [from, to] {
        let Place::Node { id, name } = place else {
            continue;
        };
        let node = live
            .iter()
            .find(|n| &n.id == id && n.online)
            .ok_or_else(|| {
                Error::Unavailable(format!(
                    "node_unavailable: node {name} is not online, so {session} cannot move"
                ))
            })?;
        let moves = node.hello.as_ref().map_or(0, |h| h.caps.session_move);
        if moves < MOVES {
            return Err(Error::refused(format!(
                "node {name} speaks session move level {moves} ({MOVES} needed): upgrade its overlord to this central's release"
            )));
        }
        refuse_unless_node_startable(session, node, deps.links.release())?;
    }
    Ok(())
}

/// The replica `session` runs in: its placement's, or its cwd read against this machine's roots.
async fn replica_of(
    deps: &MoveDeps,
    session: &str,
    source: Option<PlacementId>,
) -> Result<String, Error> {
    if let Some(source) = source {
        return source_placement(deps, session, source).map(|p| p.replica);
    }
    let cwd = source_status(deps, session, source)
        .await?
        .and_then(|s| s.cwd)
        .ok_or_else(|| Error::refused(format!("{session} has no cwd on this machine")))?;
    let path = Path::new(&cwd);
    deps.roots
        .iter()
        .find_map(|(root, prefix)| {
            relative_to(root, path)
                .ok()
                .map(|tail| with_prefix(prefix, &tail))
        })
        .ok_or_else(|| {
            Error::refused(format!(
                "{session} runs in {cwd}, which is in no replica of this machine ({}): a session moves between replicas only (decision D5's layout: repos/, worktrees/, folders/)",
                deps.roots
                    .iter()
                    .map(|(root, _)| root.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

/// `path`'s plain components under `root`: refused outside it, for `..`, and for the root itself.
fn relative_to(root: &Path, path: &Path) -> Result<String, Error> {
    let inside = path.strip_prefix(root).map_err(|_| {
        Error::refused(format!(
            "{} is not under {}",
            path.display(),
            root.display()
        ))
    })?;
    inside
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .filter(|parts| !parts.is_empty())
        .map(|parts| parts.join("/"))
        .ok_or_else(|| {
            Error::refused(format!(
                "{} names no plain path under {}",
                path.display(),
                root.display()
            ))
        })
}

/// `tail` under the replica prefix `prefix`: `worktrees` + `t9` is `worktrees/t9`, and no prefix leaves the tail.
fn with_prefix(prefix: &Path, tail: &str) -> String {
    if prefix.as_os_str().is_empty() {
        return tail.to_owned();
    }
    format!("{}/{tail}", prefix.to_string_lossy())
}

/// Where replica `replica` sits on this machine: under the first root whose prefix it carries (`worktrees/t9` under
/// the worktrees root), else under the root with no prefix. No root at all leaves it as it is.
fn replica_path(deps: &MoveDeps, replica: &str) -> PathBuf {
    let carried = deps.roots.iter().find(|(_, prefix)| {
        let prefix = prefix.to_string_lossy();
        !prefix.is_empty()
            && replica
                .strip_prefix(prefix.as_ref())
                .is_some_and(|rest| rest.starts_with('/'))
    });
    carried
        .or_else(|| {
            deps.roots
                .iter()
                .find(|(_, prefix)| prefix.as_os_str().is_empty())
        })
        .map_or_else(
            || PathBuf::from(replica),
            |(root, prefix)| {
                let prefix = prefix.to_string_lossy();
                root.join(
                    replica
                        .strip_prefix(prefix.as_ref())
                        .unwrap_or(replica)
                        .trim_start_matches('/'),
                )
            },
        )
}

/// Refused when the replica is leased to a node other than the session's own holder: two writers.
fn check_lease(deps: &MoveDeps, replica: &str, from: &Place) -> Result<(), Error> {
    let db = crate::locks::lock(&deps.db);
    match lease::current(&db, replica)? {
        Some(lease::Lease {
            holder: Holder::Node(holder),
            epoch,
            ..
        }) if from.holder() != Holder::Node(holder.clone()) => Err(Error::refused(format!(
            "replica {replica} is leased to node {} at epoch {epoch}, not to {}: the session cannot write it there",
            holder.0,
            from.name()
        ))),
        _ => Ok(()),
    }
}

/// `session`'s services on this machine's queue, each with its policy. Refused on a policy that is not one. A node's
/// services are not this machine's to read.
fn services_of(
    deps: &MoveDeps,
    session: &str,
    from: &Place,
) -> Result<Vec<(Request, OnMove)>, Error> {
    if *from != Place::Central {
        return Ok(Vec::new());
    }
    files::list_requests(&deps.processes)
        .requests
        .into_iter()
        .filter(|l| {
            l.request.service
                && !l.done
                && !l.cancelled
                && l.request.session.as_deref() == Some(session)
        })
        .map(|l| {
            let policy = OnMove::of(l.request.on_move.as_deref()).map_err(|e| {
                Error::refused(format!(
                    "{session}'s service {:?}: {}",
                    l.request.command,
                    e.message()
                ))
            })?;
            Ok((l.request, policy))
        })
        .collect()
}

/// Take the launch and the holder's own transcript path while the source runs no turn and asks nothing.
async fn prepare_at_quiet(
    deps: &MoveDeps,
    session: &str,
    source: Option<PlacementId>,
) -> Result<(f64, String, PreparedLaunch), Error> {
    let started = deps.clock.monotonic();
    let waited = || deps.clock.monotonic().saturating_sub(started);
    let quiet = |status: Option<&SessionStatus>| {
        status.is_none_or(|s| !s.running || (s.settled == Some(true) && !s.asking))
    };
    loop {
        if quiet(source_status(deps, session, source).await?.as_ref()) {
            let waited_s = waited().as_secs_f64();
            let prepared = deps.launches.prepare(session).await;
            // Catalog discovery can yield. If another turn began, wait again and take a fresh launch.
            let status = source_status(deps, session, source).await?;
            if quiet(status.as_ref()) {
                let file = status
                    .and_then(|s| s.session)
                    .filter(|f| !f.is_empty())
                    .ok_or_else(|| {
                        Error::refused(format!(
                            "{session} reports no session file: a session that never started has no transcript to move"
                        ))
                    })?;
                return Ok((waited_s, file, prepared?));
            }
        }
        if waited() >= QUIET_WITHIN {
            return Err(Error::refused(format!(
                "{session} is still in a turn after {} s: a session moves between turns only; `overlord session abort {session}` ends the turn",
                QUIET_WITHIN.as_secs()
            )));
        }
        deps.clock.sleep(POLL).await;
    }
}

async fn source_status(
    deps: &MoveDeps,
    session: &str,
    source: Option<PlacementId>,
) -> Result<Option<SessionStatus>, Error> {
    match source {
        None => {
            require_claim(deps, session, None)?;
            Ok(deps.rpc.status(session).await?.status)
        }
        Some(source) => Ok(source_placement(deps, session, source)?.status),
    }
}

fn source_placement(
    deps: &MoveDeps,
    session: &str,
    source: PlacementId,
) -> Result<PlacedView, Error> {
    let (_, placed) = deps
        .links
        .placed
        .claimed(session)
        .filter(|(claim, _)| *claim == source)
        .ok_or_else(|| Error::refused(format!("{session}'s placement changed during the move")))?;
    Ok(placed)
}

/// A transcript in memory: its tree and each file's bytes, in the tree's order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Copy {
    tree: Tree,
    bytes: Vec<Vec<u8>>,
}

/// Stop the source, then read the transcript. A failed read can be rolled back only after a confirmed stop.
async fn stop_and_copy_transcript(
    deps: &MoveDeps,
    prepared: &PreparedLaunch,
    from: &Place,
    replica: &str,
    file: &str,
    claim: Option<PlacementId>,
) -> Result<Copy, Error> {
    let session = prepared.spec.session.as_str();
    match from {
        Place::Central => {
            require_claim(deps, session, claim)?;
            // `stop_for_relaunch`, never `stop`: the conversation resumes, on its temp directory too (the files it
            // wrote there), which a plain stop removes.
            if let Some(outlived) = deps.rpc.stop_for_relaunch(session).await? {
                return Err(Error::refused(format!(
                    "{session} could not be stopped: {outlived}"
                )));
            }
            let read =
                transcript::read_of_file(&deps.sessions_root, Path::new(file)).and_then(|tree| {
                    let bytes = tree
                        .files
                        .iter()
                        .map(|f| transcript::bytes_of(&deps.sessions_root, &tree, &f.path))
                        .collect::<Result<Vec<_>, Error>>()?;
                    Ok(Copy { tree, bytes })
                });
            match read {
                Ok(copy) => Ok(copy),
                Err(e) => Err(back(deps, prepared, from, replica, file, claim, e).await),
            }
        }
        Place::Node { id, name } => {
            let claim =
                claim.ok_or_else(|| Error::internal("a node move has no source placement"))?;
            // A refused registration never stops or restarts anything.
            let mut inbox = deps.links.transfer_inbox(session, id)?;
            let remote = RemoteBackend::new(Arc::clone(&deps.links));
            let stopped = async {
                remote.stop_claimed(session, claim, AfterStop::Keep).await?;
                wait_stopped(deps, session, name, claim).await
            }
            .await;
            let read = match stopped {
                Ok(()) => gather(deps, session, id, name, file, &mut inbox).await,
                Err(e) => {
                    deps.links.transfer_done(session);
                    return Err(e);
                }
            };
            deps.links.transfer_done(session);
            match read {
                Ok(copy) => Ok(copy),
                Err(e) => Err(back(deps, prepared, from, replica, file, Some(claim), e).await),
            }
        }
    }
}

/// Ask node `id` for `session`'s transcript and gather its answer, over the transfer `inbox` already registered.
async fn gather(
    deps: &MoveDeps,
    session: &str,
    id: &NodeId,
    name: &str,
    file: &str,
    inbox: &mut UnboundedReceiver<SessionBody>,
) -> Result<Copy, Error> {
    deps.links
        .call(
            id,
            session_frame(
                session,
                SessionOp::Read {
                    file: file.to_owned(),
                },
            ),
        )
        .await?;
    let (dir, files) = match answer(inbox, session, name).await? {
        SessionOp::Manifest { dir, files } => (dir, files),
        SessionOp::Done { detail, .. } => {
            return Err(Error::refused(format!(
                "node {name} could not read {session}'s transcript: {}",
                detail.unwrap_or_default()
            )));
        }
        other => return Err(out_of_turn(name, &other)),
    };
    let mut gathered = Gathered::new(&dir, files)?;
    loop {
        match answer(inbox, session, name).await? {
            SessionOp::Piece {
                path, offset, data, ..
            } => gathered.piece(&path, offset, &data)?,
            SessionOp::Done { have: true, .. } => return gathered.finish(),
            SessionOp::Done { detail, .. } => {
                return Err(Error::refused(format!(
                    "node {name} could not send {session}'s transcript: {}",
                    detail.unwrap_or_default()
                )));
            }
            other => return Err(out_of_turn(name, &other)),
        }
    }
}

/// A transcript arriving piece by piece from a node, checked against its manifest when it is whole.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Gathered {
    dir: String,
    files: Vec<SessionFile>,
    bytes: Vec<Vec<u8>>,
}

impl Gathered {
    fn new(dir: &str, files: Vec<SessionFile>) -> Result<Gathered, Error> {
        transcript::check_manifest(dir, &files)?;
        let bytes = vec![Vec::new(); files.len()];
        Ok(Gathered {
            dir: dir.to_owned(),
            files,
            bytes,
        })
    }

    /// One piece, refused past what its file's manifest entry declares: the caller's copy is held in memory, so a
    /// node cannot make it grow past the size it announced, whatever the pieces themselves claim.
    fn piece(&mut self, path: &str, offset: u64, data: &str) -> Result<(), Error> {
        let (file, held) = self
            .files
            .iter()
            .zip(self.bytes.iter_mut())
            .find(|(f, _)| f.path == path)
            .ok_or_else(|| {
                Error::refused(format!(
                    "a piece of {path:?}, which the manifest does not name"
                ))
            })?;
        if u64::try_from(held.len()).unwrap_or(u64::MAX) != offset {
            return Err(Error::refused(format!(
                "{path}: a piece at {offset} while {} bytes landed",
                held.len()
            )));
        }
        let bytes = transcript::decode(path, data)?;
        let stand = u64::try_from(held.len() + bytes.len()).unwrap_or(u64::MAX);
        if stand > file.size {
            return Err(Error::refused(format!(
                "{path}: a piece reaching {stand} bytes, past the {} its manifest named",
                file.size
            )));
        }
        held.extend(bytes);
        Ok(())
    }

    fn finish(self) -> Result<Copy, Error> {
        for (file, bytes) in self.files.iter().zip(&self.bytes) {
            let digest = super::replica::sha256(bytes);
            if digest != file.sha256 || u64::try_from(bytes.len()).unwrap_or(u64::MAX) != file.size
            {
                return Err(Error::refused(format!(
                    "{}: {} bytes digesting {}, not the manifest's {} bytes of {}",
                    file.path,
                    bytes.len(),
                    digest.as_str(),
                    file.size,
                    file.sha256.as_str()
                )));
            }
        }
        Ok(Copy {
            tree: Tree {
                dir: self.dir,
                files: self.files,
            },
            bytes: self.bytes,
        })
    }
}

/// Until node `name` reports `session`'s child stopped.
async fn wait_stopped(
    deps: &MoveDeps,
    session: &str,
    name: &str,
    claim: PlacementId,
) -> Result<(), Error> {
    let started = deps.clock.monotonic();
    let within = Duration::from_secs(u64::from(STOP_DEADLINE_SECS)) + TRANSFER_WITHIN;
    loop {
        let placed = source_placement(deps, session, claim)?;
        let stopped = placed.stopping.is_none() && placed.status.is_some_and(|s| !s.running);
        if stopped {
            return Ok(());
        }
        if deps.clock.monotonic().saturating_sub(started) >= within {
            return Err(Error::Unanswered(format!(
                "node {name} did not report {session} stopped within {} s: it was asked to stop and has not answered, so the transcript was not copied (`overlord node sessions`)",
                within.as_secs()
            )));
        }
        deps.clock.sleep(POLL).await;
    }
}

/// Write `copy` on `to`: the session file there and the digest of what it holds.
async fn land(
    deps: &MoveDeps,
    session: &str,
    to: &Place,
    copy: &Copy,
) -> Result<(String, String), Error> {
    match to {
        Place::Central => {
            let mut receiver =
                Receiver::new(&deps.sessions_root, &copy.tree.dir, copy.tree.files.clone())?;
            for (file, bytes) in copy.tree.files.iter().zip(&copy.bytes) {
                receiver.piece(&file.path, &file.sha256, file.size, 0, bytes)?;
            }
            let tree = receiver.finish()?;
            let file = tree
                .session_path(&deps.sessions_root)
                .ok_or_else(|| Error::internal("a written transcript holds no session file"))?;
            Ok((file.to_string_lossy().into_owned(), tree.digest()))
        }
        // `put_node` releases the transfer it registered, and only one it registered: a refused registration left
        // another move's inbox in place, so a release here would close the transfer this move declined to join.
        Place::Node { id, name } => put_node(deps, session, id, name, copy).await,
    }
}

/// Send `copy` to node `id` and read back where it wrote it and its digest.
async fn put_node(
    deps: &MoveDeps,
    session: &str,
    id: &NodeId,
    name: &str,
    copy: &Copy,
) -> Result<(String, String), Error> {
    // Registered here, so released here: a registration refused (another move carries the session) releases nothing,
    // since the inbox it was refused belongs to that move.
    let mut inbox = match deps.links.transfer_inbox(session, id) {
        Ok(inbox) => inbox,
        Err(e) => return Err(e),
    };
    let answered = put_into(deps, session, id, name, copy, &mut inbox).await;
    deps.links.transfer_done(session);
    answered
}

/// `put_node`'s frames, with `inbox` registered: every exit drops it in the caller.
async fn put_into(
    deps: &MoveDeps,
    session: &str,
    id: &NodeId,
    name: &str,
    copy: &Copy,
    inbox: &mut UnboundedReceiver<SessionBody>,
) -> Result<(String, String), Error> {
    let put = SessionOp::Put {
        dir: copy.tree.dir.clone(),
        files: copy.tree.files.clone(),
    };
    deps.links.call(id, session_frame(session, put)).await?;
    for (file, bytes) in copy.tree.files.iter().zip(&copy.bytes) {
        for piece in transcript::pieces(&file.path, bytes) {
            // A frame that never left leaves the node holding a half transcript's bytes: it is told to drop them.
            if let Err(e) = deps.links.call(id, session_frame(session, piece)).await {
                abort(
                    deps,
                    session,
                    id,
                    &format!("{} piece: {}", file.path, e.message()),
                )
                .await;
                return Err(e);
            }
        }
    }
    match answer(inbox, session, name).await {
        Ok(SessionOp::Done {
            have: true,
            file: Some(file),
            digest: Some(digest),
            ..
        }) => Ok((file, digest)),
        Ok(SessionOp::Done { detail, .. }) => {
            let why = detail.unwrap_or_else(|| "it named no file or digest".to_owned());
            Err(Error::refused(format!(
                "node {name} did not take {session}'s transcript: {why}"
            )))
        }
        Ok(other) => Err(out_of_turn(name, &other)),
        Err(e) => {
            abort(deps, session, id, e.message()).await;
            Err(e)
        }
    }
}

/// Tell node `id` to drop what `session`'s transfer held there: unresolved, so an unanswered node costs the move
/// nothing, as it can no longer take the rest of the transcript anyway.
async fn abort(deps: &MoveDeps, session: &str, id: &NodeId, why: &str) {
    let abort = SessionOp::Abort {
        why: why.to_owned(),
    };
    if let Err(e) = deps.links.call(id, session_frame(session, abort)).await {
        tracing::warn!(
            "move: node {} not told to drop {session}'s transfer: {}",
            id.0,
            e.message()
        );
    }
}

fn session_frame(session: &str, op: SessionOp) -> Body {
    Body::Session(SessionBody {
        session: session.to_owned(),
        op,
    })
}

/// The node's next answer in this transfer.
async fn answer(
    inbox: &mut UnboundedReceiver<SessionBody>,
    session: &str,
    name: &str,
) -> Result<SessionOp, Error> {
    match tokio::time::timeout(TRANSFER_WITHIN, inbox.recv()).await {
        Ok(Some(body)) => Ok(body.op),
        Ok(None) => Err(Error::Unavailable(format!(
            "node_unavailable: node {name}'s connection ended during {session}'s transfer"
        ))),
        Err(_) => Err(Error::Unanswered(format!(
            "node {name} did not answer {session}'s transfer within {} s",
            TRANSFER_WITHIN.as_secs()
        ))),
    }
}

fn out_of_turn(name: &str, op: &SessionOp) -> Error {
    let kind = match op {
        SessionOp::Read { .. } => "read",
        SessionOp::Manifest { .. } => "manifest",
        SessionOp::Put { .. } => "put",
        SessionOp::Piece { .. } => "piece",
        SessionOp::Done { .. } => "done",
        SessionOp::Abort { .. } => "abort",
    };
    Error::refused(format!(
        "node {name} answered a transfer with a {kind} out of turn"
    ))
}

/// The lease changed by this move, if any, and its previous node holder.
struct LeaseMove {
    epoch: Option<lease::Epoch>,
    previous: Option<NodeId>,
}

fn hand_over(deps: &MoveDeps, replica: &str, from: &Place, to: &Place) -> Result<LeaseMove, Error> {
    let db = crate::locks::lock(&deps.db);
    let now = deps.clock.now();
    let mut moved = LeaseMove {
        epoch: None,
        previous: None,
    };
    if let Some(lease::Lease {
        holder: Holder::Node(node),
        epoch,
        ..
    }) = lease::current(&db, replica)?
    {
        if !matches!(from, Place::Node { id, .. } if *id == node) {
            return Err(Error::refused(format!(
                "replica {replica}'s lease changed to node {} during the move",
                node.0
            )));
        }
        moved.epoch = Some(lease::release(&db, replica, &node, epoch, now)?);
        moved.previous = Some(node);
    }
    if let Place::Node { id, .. } = to {
        match lease::acquire(&db, replica, id, now) {
            Ok(epoch) => moved.epoch = Some(epoch),
            Err(e) => {
                put_back(&db, replica, &Place::Central, &moved, now)?;
                return Err(e.into());
            }
        }
    }
    Ok(moved)
}

/// Restore only the epoch allocated by this move; a new lease may belong to another session.
fn put_back(db: &Db, replica: &str, to: &Place, moved: &LeaseMove, now: f64) -> Result<(), Error> {
    let Some(epoch) = moved.epoch else {
        return Ok(());
    };
    if lease::current(db, replica)?.is_none_or(|held| held.epoch != epoch) {
        return Err(Error::refused(format!(
            "replica {replica}'s lease changed after epoch {epoch}"
        )));
    }
    if let Place::Node { id, .. } = to {
        lease::release(db, replica, id, epoch, now)?;
    }
    if let Some(node) = &moved.previous {
        lease::acquire(db, replica, node, now)?;
    }
    Ok(())
}

fn require_claim(
    deps: &MoveDeps,
    session: &str,
    expected: Option<PlacementId>,
) -> Result<(), Error> {
    if deps.links.placed.has_claim(session, expected) {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "{session}'s placement changed during the move"
        )))
    }
}

fn local_home_collision(session: &str) -> Error {
    Error::refused(format!(
        "{session} has a home on this machine already; the move left it alone"
    ))
}

/// Start using only the move's current placement. An unanswered spawn must not be undone or retried.
async fn start(
    deps: &MoveDeps,
    prepared: &PreparedLaunch,
    on: &Place,
    replica: &str,
    file: &str,
    claim: Option<PlacementId>,
) -> Result<(), Error> {
    let session = prepared.spec.session.as_str();
    require_claim(deps, session, claim)?;
    // A home can appear after copying, even when recovering after a failed transfer or start.
    if deps.rpc.local_home_known(session).await? {
        return Err(local_home_collision(session));
    }
    require_claim(deps, session, claim)?;
    let mut spec = deps.launches.launch(prepared, on)?;
    spec.restore = Some(file.to_owned());
    let label = spec.label.as_deref().unwrap_or(session);
    match claim {
        None => {
            let cwd = replica_path(deps, replica);
            std::fs::create_dir_all(&cwd).map_err(|e| Error::io(&cwd, &e))?;
            let cwd = cwd.to_string_lossy().into_owned();
            require_claim(deps, session, None)?;
            deps.rpc.home(session, &cwd, label).await?;
            require_claim(deps, session, None)?;
            spec.cwd = Some(cwd);
            match deps.rpc.start(&spec).await {
                Err(e) if !matches!(e, Error::Unanswered(_)) => {
                    // The local supervisor can retry a refused start on the recorded home. Remove it before resuming
                    // elsewhere, and recover only when this stop confirms the destination has no child.
                    require_claim(deps, session, None)?;
                    match deps.rpc.stop_for_relaunch(session).await {
                        Ok(None) => Err(e),
                        Ok(Some(why)) => Err(Error::Unanswered(format!("{}; {why}", e.message()))),
                        Err(stop) => Err(Error::Unanswered(format!(
                            "{}; clearing the failed start: {}",
                            e.message(),
                            stop.message()
                        ))),
                    }
                }
                result => result,
            }
        }
        Some(claim) => {
            if !deps
                .links
                .placed
                .home_if(session, replica, label, Some(claim))
            {
                return Err(Error::refused(format!(
                    "{session}'s placement changed during the move"
                )));
            }
            spec.cwd = None;
            RemoteBackend::new(Arc::clone(&deps.links))
                .start_claimed(&spec, claim)
                .await
        }
    }
}

fn claim_changed(session: &str, from: &Place, e: &Error) -> Error {
    Error::refused(format!(
        "{session} did not move: {}; and it is not started again on {}, which no longer holds it",
        e.message(),
        from.name()
    ))
}

/// Recover a confirmed-stopped source on the transcript it never gave up.
async fn back(
    deps: &MoveDeps,
    prepared: &PreparedLaunch,
    from: &Place,
    replica: &str,
    file: &str,
    claim: Option<PlacementId>,
    e: Error,
) -> Error {
    let session = prepared.spec.session.as_str();
    if !deps.links.placed.has_claim(session, claim) {
        return claim_changed(session, from, &e);
    }
    if let Err(lease) = check_lease(deps, replica, from) {
        return Error::refused(format!(
            "{session} did not move: {}; it was not restarted on {}: {}",
            e.message(),
            from.name(),
            lease.message()
        ));
    }
    match start(deps, prepared, from, replica, file, claim).await {
        Ok(()) => Error::refused(format!(
            "{session} did not move: {}. It runs on {} again, on its own transcript",
            e.message(),
            from.name()
        )),
        Err(Error::Unanswered(why)) => Error::Unanswered(format!(
            "{session} did not move: {}; the restart on {} was not confirmed: {why}",
            e.message(),
            from.name()
        )),
        Err(back) => Error::refused(format!(
            "{session} did not move: {}; and it could not be started again on {}: {}. `overlord session restart {session}` starts it there",
            e.message(),
            from.name(),
            back.message()
        )),
    }
}

/// End the services the move owns and collect the commands stopped, kept and to restart.
fn settle_services(
    deps: &MoveDeps,
    services: &[(Request, OnMove)],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut stopped, mut kept, mut restart) = (Vec::new(), Vec::new(), Vec::new());
    for (request, policy) in services {
        match policy {
            OnMove::None => kept.push(request.command.clone()),
            OnMove::Stop => {
                (deps.kill)(request.pid);
                stopped.push(request.command.clone());
            }
            OnMove::Restart => {
                (deps.kill)(request.pid);
                restart.push(request.command.clone());
            }
        }
    }
    (stopped, kept, restart)
}

async fn notify_service_restart(
    deps: &MoveDeps,
    session: &str,
    node: &NodeId,
    node_name: &str,
    claim: Option<PlacementId>,
    restart: &[String],
) {
    let text = format!(
        "This session moved to {node_name}. Its services were ended on the machine it left; start each again here with `run_process` (service: true): {}",
        restart
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let sent = match require_claim(deps, session, claim) {
        Ok(()) => {
            deps.links
                .call(
                    node,
                    Body::Send(SendBody {
                        session: session.to_owned(),
                        message: SendMessage::Notice { text },
                    }),
                )
                .await
        }
        Err(e) => Err(e),
    };
    if let Err(e) = sent {
        tracing::warn!(
            "move: {session} not told its services to restart: {}",
            e.message()
        );
    }
}

#[cfg(test)]
mod tests;
