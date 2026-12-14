//! Moving a session between holders (docs/design/distributed-overlord README section 7, decisions D8 and D9, plan T9):
//! from this machine to a node, from a node to this machine, or from one node to another.
//!
//! A move happens **between turns only**: it waits for the session's quiet point (no turn running, no form asked),
//! never aborting one, then stops the session, copies its transcript to the new holder, proves the copy by digest at
//! both ends and starts the session there on that copy.
//!
//! The order is what makes a failure harmless. Everything that can be refused is refused before anything stops: an
//! offline or older target, a parked source, a replica leased to a third node, a unit whose `on_move` is not a policy.
//! The transcript is copied whole and digested on the destination before the replica's lease moves; a copy, a lease
//! or a start that fails puts the lease back and starts the session again where it was, on the transcript it never
//! gave up.
//!
//! What travels is the session file omp writes and everything under the directory beside it, where omp keeps its
//! subagent transcripts ([`super::transcript`]), over `session` frames for a node ([`super::transfer`] is the node's
//! end). `omp session pack|unpack` is not used: `unpack` answers the file it wrote as text on stdout, which this
//! repository's typed-communication rule forbids parsing. The new holder's omp resumes the transcript through
//! `--resume` (`SpawnSpec.restore`) and re-roots its recorded cwd itself: no omp change is needed (D8).
//!
//! The replica's files are not moved here: the session starts on the replica the destination holds, made empty when
//! it has none. Moving a replica's files is the replica move's (plan T8).
//!
//! Processes do not move (D9). Each service the session runs on this machine's processing queue declares `on_move`
//! ([`crate::processes::files::Request::on_move`]): `stop` ends it, `none` leaves it running, and `restart` (the
//! default) ends it here and tells the moved session to start it again on its new holder, where its own
//! `run_process` runs it. omp's daemon units (`UnitPolicy`) have no move policy and no move event, so the policy lives on
//! Overlord's record of the service. A node's own services are its business: a move off a node ends none of them.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;
use overlord_node_proto::session::SpawnSpec;
use overlord_node_proto::{Body, NodeId, SessionBody, SessionFile, SessionOp};
use tokio::sync::mpsc::UnboundedReceiver;

use super::lease::{self, Holder};
use super::link::{LOAD_STALE, Links};
use super::transcript::{self, Receiver, Tree};
use crate::processes::files::{self, Request};
use crate::rpc::backend::Backend;
use crate::rpc::remote::STOP_DEADLINE_SECS;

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

/// What a session starts with where it goes: its label, model and session layer (with a token issued for that
/// start), the record of its session saying it runs there now. The move adds the cwd and the transcript to resume.
pub trait Launches: Send + Sync {
    fn launch(&self, session: &str, on: &Place) -> Result<SpawnSpec, Error>;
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

/// Move `session` to `target`. Refused before anything stops when it cannot be done; a failure once it stopped starts
/// the session again where it was.
pub async fn move_session(deps: &MoveDeps, session: &str, target: &Target) -> Result<Moved, Error> {
    // Before anything is read or stopped: a second move of a session would stop a child the first is carrying and
    // then start another somewhere else. Dropped with the guard, so a failed move gives it back.
    let _moving = deps.links.begin_move(session)?;
    let from = holder_of(deps, session).await?;
    let to = resolve(deps, target)?;
    if from == to {
        return Err(Error::refused(format!(
            "{session} runs on {} already",
            to.name()
        )));
    }
    let replica = replica_of(deps, session, &from).await?;
    check_lease(deps, &replica, &from)?;
    let services = services_of(deps, session, &from)?;

    let waited_s = wait_quiet(deps, session).await?;
    let source_file = session_file(deps, session, &from).await?;
    let copy = take(deps, session, &from, &replica, &source_file).await?;
    let sent = copy.tree.digest();

    let landed = match land(deps, session, &to, &copy).await {
        Ok((file, digest)) if digest == sent => Ok(file),
        Ok((_, digest)) => Err(Error::refused(format!(
            "{session}: the transcript on {} digests {digest}, not the {sent} it left {} with",
            to.name(),
            from.name()
        ))),
        Err(e) => Err(e),
    };
    let file = match landed {
        Ok(file) => file,
        Err(e) => return Err(back(deps, session, &from, &replica, &source_file, e, None).await),
    };
    let previous = match hand_over(deps, &replica, &from, &to) {
        Ok(previous) => previous,
        Err(e) => return Err(back(deps, session, &from, &replica, &source_file, e, None).await),
    };
    if let Err(e) = start(deps, session, &to, &replica, &file).await {
        return Err(back(
            deps,
            session,
            &from,
            &replica,
            &source_file,
            e,
            Some((&to, previous)),
        )
        .await);
    }
    let (stopped, kept, restart) = settle_services(deps, session, &to, &services).await;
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
async fn holder_of(deps: &MoveDeps, session: &str) -> Result<Place, Error> {
    if let Some(placed) = deps.links.placed.get(session) {
        if placed.parked.is_some() {
            return Err(Error::Unavailable(format!(
                "node_unavailable: {session} is parked: node {} is offline, and a move reads the transcript off its holder; `overlord node choose {session} --choice …`",
                placed.node_name
            )));
        }
        let online = deps
            .links
            .live()
            .into_iter()
            .any(|n| n.id == placed.node && n.online);
        if !online {
            return Err(Error::Unavailable(format!(
                "node_unavailable: node {} is not online, so {session}'s transcript cannot be read off it",
                placed.node_name
            )));
        }
        return Ok(Place::Node {
            id: placed.node,
            name: placed.node_name,
        });
    }
    if deps.rpc.status(session).await?.known {
        return Ok(Place::Central);
    }
    Err(Error::refused(format!(
        "{session} runs neither on this machine nor on a node: `overlord session list`, `overlord node sessions`"
    )))
}

/// The holder `target` names: a node must be online and speak the move.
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
    if node
        .hello
        .as_ref()
        .is_none_or(|h| h.caps.session_move < MOVES)
    {
        return Err(Error::refused(format!(
            "node {name} speaks session move level {} ({MOVES} needed): upgrade its overlord to this central's release",
            node.hello.as_ref().map_or(0, |h| h.caps.session_move)
        )));
    }
    Ok(Place::Node {
        id: node.id,
        name: node.name,
    })
}

/// The replica `session` runs in: its placement's, or its cwd read against this machine's roots.
async fn replica_of(deps: &MoveDeps, session: &str, from: &Place) -> Result<String, Error> {
    if let Place::Node { .. } = from {
        return deps
            .links
            .placed
            .get(session)
            .map(|p| p.replica)
            .ok_or_else(|| Error::refused(format!("{session} is no longer placed on a node")));
    }
    let cwd = deps
        .rpc
        .status(session)
        .await?
        .status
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
    let db = deps.db.lock().unwrap_or_else(PoisonError::into_inner);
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

/// Wait until `session` runs no turn and asks nothing: the seconds waited. A move never cuts a turn.
async fn wait_quiet(deps: &MoveDeps, session: &str) -> Result<f64, Error> {
    let started = deps.clock.monotonic();
    loop {
        let status = deps.rpc.status(session).await?.status;
        if status.is_none_or(|s| !s.running || (s.settled == Some(true) && !s.asking)) {
            return Ok(deps.clock.monotonic().saturating_sub(started).as_secs_f64());
        }
        if deps.clock.monotonic().saturating_sub(started) >= QUIET_WITHIN {
            return Err(Error::refused(format!(
                "{session} is still in a turn after {} s: a session moves between turns only; `overlord session abort {session}` ends the turn",
                QUIET_WITHIN.as_secs()
            )));
        }
        deps.clock.sleep(POLL).await;
    }
}

/// The session file `session` runs on, as its holder reports it: a node's own path, never the central's copy of it
/// (`node::mirror`), as the node reads and resumes it.
async fn session_file(deps: &MoveDeps, session: &str, from: &Place) -> Result<String, Error> {
    let status = match from {
        Place::Central => deps.rpc.status(session).await?.status,
        Place::Node { .. } => deps.links.placed.get(session).and_then(|p| p.status),
    };
    status
        .and_then(|s| s.session)
        .filter(|f| !f.is_empty())
        .ok_or_else(|| {
            Error::refused(format!(
                "{session} reports no session file: a session that never started has no transcript to move"
            ))
        })
}

/// A transcript in memory: its tree and each file's bytes, in the tree's order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Copy {
    tree: Tree,
    bytes: Vec<Vec<u8>>,
}

/// Stop `session` and take its transcript off `from`. Off this machine it is read once the child exited; off a node
/// it is read at the quiet point, then the child is stopped, as the node finds the file through its running child. A
/// read that fails leaves the session running, or starts it again.
async fn take(
    deps: &MoveDeps,
    session: &str,
    from: &Place,
    replica: &str,
    file: &str,
) -> Result<Copy, Error> {
    match from {
        Place::Central => {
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
                Err(e) => Err(back(deps, session, from, replica, file, e, None).await),
            }
        }
        Place::Node { id, name } => {
            // The transfer is registered before anything stops: a move refused a transfer (another one carries the
            // session) has stopped nothing and must not restart anything, and the registration is held for the read.
            let mut inbox = match deps.links.transfer_inbox(session, id) {
                Ok(inbox) => inbox,
                // Refused a transfer (another move carries this session): stopped nothing, restarts nothing.
                Err(e) => return Err(e),
            };
            // Stopped first, as on this machine: a child that still runs can write its session file while the copy
            // reads it, and the copy is what the new holder resumes. Past the stop there is nothing left to give back
            // but a restart on the same holder, so the stop, the wait for it and the read all go through `back`: a
            // wait that times out leaves the session stopped there, and it is started again rather than left down.
            let read = match deps.rpc.stop_for_relaunch(session).await {
                Ok(_) => match wait_stopped(deps, session, name).await {
                    Ok(()) => gather(deps, session, id, name, file, &mut inbox).await,
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            };
            // This move's own registration, released however the read ended.
            deps.links.transfer_done(session);
            match read {
                Ok(copy) => Ok(copy),
                Err(e) => Err(back(deps, session, from, replica, file, e, None).await),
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
async fn wait_stopped(deps: &MoveDeps, session: &str, name: &str) -> Result<(), Error> {
    let started = deps.clock.monotonic();
    let within = Duration::from_secs(u64::from(STOP_DEADLINE_SECS)) + TRANSFER_WITHIN;
    loop {
        let stopped =
            deps.links.placed.get(session).is_none_or(|p| {
                p.stopping.is_none() && p.status.as_ref().is_some_and(|s| !s.running)
            });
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

/// Move the replica's lease from `from` to `to`: what it was before, to put back.
fn hand_over(
    deps: &MoveDeps,
    replica: &str,
    from: &Place,
    to: &Place,
) -> Result<Option<lease::Lease>, Error> {
    let db = deps.db.lock().unwrap_or_else(PoisonError::into_inner);
    let now = deps.clock.now();
    let previous = lease::current(&db, replica)?;
    if let (Place::Node { id, .. }, Some(held)) = (from, &previous)
        && held.holder == Holder::Node(id.clone())
    {
        lease::release(&db, replica, id, held.epoch, now)?;
    }
    if let Place::Node { id, .. } = to
        && let Err(e) = lease::acquire(&db, replica, id, now)
    {
        put_back(&db, replica, to, previous.as_ref(), now);
        return Err(e.into());
    }
    Ok(previous)
}

/// The lease as it was before a hand-over that failed: released by `to`, taken again by the node that held it.
fn put_back(db: &Db, replica: &str, to: &Place, previous: Option<&lease::Lease>, now: f64) {
    if let Place::Node { id, .. } = to
        && let Ok(Some(held)) = lease::current(db, replica)
        && held.holder == Holder::Node(id.clone())
        && let Err(e) = lease::release(db, replica, id, held.epoch, now)
    {
        tracing::warn!(
            "move: replica {replica}'s lease not released by node {}: {e:?}",
            id.0
        );
    }
    if let Some(lease::Lease {
        holder: Holder::Node(node),
        ..
    }) = previous
        && let Err(e) = lease::acquire(db, replica, node, now)
    {
        tracing::warn!(
            "move: replica {replica}'s lease not given back to node {}: {e:?}",
            node.0
        );
    }
}

/// Start `session` on `on`, in `replica`, resuming `file` (a path on that holder).
async fn start(
    deps: &MoveDeps,
    session: &str,
    on: &Place,
    replica: &str,
    file: &str,
) -> Result<(), Error> {
    let mut spec = deps.launches.launch(session, on)?;
    spec.restore = Some(file.to_owned());
    let label = spec.label.clone().unwrap_or_else(|| session.to_owned());
    match on {
        Place::Central => {
            deps.links.placed.forget(session);
            let cwd = replica_path(deps, replica);
            std::fs::create_dir_all(&cwd).map_err(|e| Error::io(&cwd, &e))?;
            let cwd = cwd.to_string_lossy().into_owned();
            deps.rpc.home(session, &cwd, &label).await?;
            spec.cwd = Some(cwd);
            deps.rpc.start(&spec).await
        }
        Place::Node { name, .. } => {
            deps.rpc.place(session, name, replica).await?;
            deps.rpc.home(session, replica, &label).await?;
            spec.cwd = None;
            deps.rpc.start(&spec).await
        }
    }
}

/// The move failed with `e` after `session` stopped on `from`: give back the lease `to` took (with what it was before)
/// and start the session again on `from`, on `file`, its untouched transcript there. The error says both.
async fn back(
    deps: &MoveDeps,
    session: &str,
    from: &Place,
    replica: &str,
    file: &str,
    e: Error,
    taken: Option<(&Place, Option<lease::Lease>)>,
) -> Error {
    if let Some((to, previous)) = taken {
        if *to == Place::Central
            && let Err(stop) = deps.rpc.stop_for_relaunch(session).await
        {
            tracing::warn!(
                "move: {session} not stopped on this machine: {}",
                stop.message()
            );
        }
        let db = deps.db.lock().unwrap_or_else(PoisonError::into_inner);
        put_back(&db, replica, to, previous.as_ref(), deps.clock.now());
    }
    // The placement is what says where the session belongs now: another actor may have changed it while this move
    // ran (`node choose`, a stop), and starting the child here would then put the session somewhere it was moved off.
    if !still_belongs(deps, session, from) {
        return Error::refused(format!(
            "{session} did not move: {}; and it is not started again on {}, which no longer holds it",
            e.message(),
            from.name()
        ));
    }
    match start(deps, session, from, replica, file).await {
        Ok(()) => Error::refused(format!(
            "{session} did not move: {}. It runs on {} again, on its own transcript",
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

/// Whether `session` may be started again on `from`: it is not, when its placement now names another holder — a `node
/// choose` or a stop took it while this move ran, and starting here would put it where it was moved off.
///
/// No placement at all is not that: a move to this machine forgets the placement before it starts the session, so a
/// start that fails there leaves none behind, and the session still has to be started again on the node it left.
fn still_belongs(deps: &MoveDeps, session: &str, from: &Place) -> bool {
    match (from, deps.links.placed.get(session)) {
        (_, None) => true,
        (Place::Node { id, .. }, Some(placed)) => placed.node == *id,
        (Place::Central, Some(_)) => false,
    }
}

/// Carry out each service's policy now the session runs on `to`; `restart`'s are ended here and the session is told
/// to start them again there. The commands stopped, kept and to restart.
async fn settle_services(
    deps: &MoveDeps,
    session: &str,
    to: &Place,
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
    if !restart.is_empty() {
        let text = format!(
            "This session moved to {}. Its services were ended on the machine it left; start each again here with `run_process` (service: true): {}",
            to.name(),
            restart
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        if let Err(e) = deps.rpc.notify(session, &text).await {
            tracing::warn!(
                "move: {session} not told its services to restart: {}",
                e.message()
            );
        }
    }
    (stopped, kept, restart)
}

#[cfg(test)]
mod tests;
