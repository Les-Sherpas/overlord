//! Where overlord's sessions run, as the swarm sees it: the `SessionHost` seam and its types, `RpcHost` (that seam over
//! the session host's backend: one session, one contained `omp --mode rpc-ui` process, addressed by name) and the
//! agent a host runs for a pane.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;
use utoipa::ToSchema;

use crate::idleness::local_jobs::LocalJobs;
use crate::locks::lock;
use crate::node::link::LiveNode;
use crate::node::offline::{ParkReason, Parked};
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::{Backend, BoxFuture, ReassignChild, ReassignTarget};
use crate::session_files::session::SessionModel;
use crate::store::sessions::is_main_pane;
use overlord_node_proto::session::{SessionStatus, SpawnSpec};

/// The program label a session's pane records (persisted): a session-host-owned rpc child, which runs omp.
pub const PROGRAM: &str = "overlord";

/// The session a host reports for a pane: `{kind: "path", value: "…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaneSession {
    pub kind: Option<String>,
    pub value: Option<String>,
}

/// One session's home as the host reports it, addressed by the session's name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionPane {
    pub pane_id: String,
    /// [`PROGRAM`] while its child runs; `None` between starts: read it as "the child runs".
    pub session: Option<String>,
    /// The session file its child runs, or none.
    pub env_session: Option<PaneSession>,
    /// [`PaneStatus::as_str`]: `working`, `idle` or `blocked` (an unanswered ask); `None` before the child's first state.
    pub status: Option<String>,
    pub home_id: Option<String>,
    /// Where its agent runs, as the host last recorded it (its home, or where a `move_session` took it).
    pub cwd: Option<String>,
    /// The node it runs on, by name (its node badge: `laptop-work-fpwffdbk`); `None` on the central.
    pub node: Option<String>,
    /// Why the session host stopped restarting its agent (`SessionStatus::failed`); `None` otherwise.
    pub failed: Option<String>,
}

/// The node a session runs on, as the central last heard from it: its badge, whether it answers, why its session is
/// parked, and its last `load`. A session this machine runs has none.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SessionNode {
    /// The node's name (`laptop-work-fpwffdbk`): the session's node badge.
    pub name: String,
    /// Connected, with a `load` within 45 s (`node::link::LOAD_STALE`).
    pub online: bool,
    /// Why the session is parked: its node went silent (it resumes once the node is back) or was revoked (it never
    /// resumes); null while it is not parked.
    #[schema(required = true)]
    pub parked: Option<ParkReason>,
    /// When the session was parked (ISO 8601); null while it is not.
    #[schema(required = true)]
    pub parked_since: Option<String>,
    /// When the node's last `load` came (ISO 8601); null before its first since the central started.
    #[schema(required = true)]
    pub load_at: Option<String>,
    /// The one-minute load average that `load` reported.
    #[schema(required = true)]
    pub load_average: Option<f64>,
}

/// The node named `name` as `nodes` (the central's live links) report it, with `parked`, the session's parking.
/// A node the central has not heard from since it started reads offline, with no `load`.
pub fn session_node(name: &str, parked: Option<Parked>, nodes: &[LiveNode]) -> SessionNode {
    let live = nodes.iter().find(|node| node.name == name);
    SessionNode {
        name: name.to_owned(),
        online: live.is_some_and(|node| node.online),
        parked: parked.map(|p| p.reason),
        parked_since: parked.and_then(|p| iso(Some(p.since))),
        load_at: iso(live.and_then(|node| node.load_ts)),
        load_average: live
            .and_then(|node| node.load.as_ref())
            .map(|load| load.load_average),
    }
}

/// A process a host shows in a pane's foreground.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ForegroundProcess {
    pub name: String,
    pub pid: u32,
    pub argv: Option<Vec<String>>,
    /// Its working directory, when the host reports one.
    pub cwd: Option<String>,
}

/// A new top-level home for one agent: the handle to start it on, and the home that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub pane: String,
    pub home: String,
}

/// What to start a session on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Launch {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub model_exact: bool,
    /// Session file to resume, the same conversation continued.
    pub restore: Option<String>,
    /// Extra environment for the session process.
    pub env: BTreeMap<String, String>,
    /// The file appended to the system prompt (`--append-system-prompt`), passed on every start, a restore included:
    /// The agent rebuilds its system prompt from its flags at each start, so the common prompt and the profile both
    /// survive compaction and relaunch. One file: the agent keeps only the last value of the flag.
    pub append_system_prompt: Vec<String>,
    /// Extra omp config overlays (`--config`), loaded after Overlord's own: the A/B treatment's skill filter.
    pub config: Vec<String>,
    /// Plugin folders omp loads (`--plugin-dir`): the dev folders of `plugins.dev_dirs`.
    pub plugin_dirs: Vec<String>,
    /// The directory the session runs in; `None` keeps the one its home was opened in.
    pub cwd: Option<String>,
}

/// The session file a host reports for a pane, or `None`.
pub fn pane_session(p: Option<&SessionPane>) -> Option<String> {
    let s = p?.env_session.as_ref()?;
    if s.kind.as_deref() == Some("path") {
        s.value.clone()
    } else {
        None
    }
}

/// Each method is one host request: `status` and the label reads read; `start`, `prompt`, `stop`, renames act.
pub trait SessionHost: Send + Sync + std::fmt::Debug {
    /// A new top-level home for one session, labelled `label`, its process to run in `cwd`; `agent` is its name.
    fn open_home<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        session: &'a str,
    ) -> BoxFuture<'a, Home>;
    /// Start the session of `pane` as its own supervised process.
    fn start<'a>(&'a self, pane: &'a str, launch: &'a Launch) -> BoxFuture<'a, ()>;
    /// Stop the session of `pane` and close its home, as the session ends; the host's error message, or `None`.
    fn stop<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>>;
    /// Close the home and confirm it is gone. Unlike `stop`, success cannot mean only delivery.
    fn close_home<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, &'static str> {
        Box::pin(close_synchronous_home(self, pane))
    }
    /// Stop the session of `pane` to start it again on the same session file: what the host keeps for the session
    /// (its temp directory) stays; the host's error message, or `None`.
    fn stop_for_relaunch<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>>;
    fn reassign_target<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, ReassignTarget> {
        Box::pin(async move {
            Err(Error::refused(format!(
                "{pane}: no proved reassignment stop target"
            )))
        })
    }

    fn remote_reassign_pid<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<u32>> {
        Box::pin(async move {
            Err(Error::refused(format!(
                "{pane}: no proved remote stop target"
            )))
        })
    }

    fn term_for_reassign<'a>(
        &'a self,
        pane: &'a str,
        _target: ReassignChild,
        _timeout: Duration,
    ) -> BoxFuture<'a, u32> {
        Box::pin(async move {
            Err(Error::refused(format!(
                "{pane}: no exact local stop operation"
            )))
        })
    }

    /// Submit `text` to the session of `pane`.
    fn prompt<'a>(&'a self, pane: &'a str, text: &'a str) -> BoxFuture<'a, ()>;
    /// The pane, or `None` when the host knows no such home.
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>>;
    /// The session file the pane's session runs on, or `None`.
    fn session_path(&self, pane: Option<&SessionPane>) -> Option<String>;
    fn foreground<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>>;
    /// True when the pane is a workspace's main session's.
    fn is_main<'a>(&'a self, pane: &'a SessionPane) -> BoxFuture<'a, bool>;
    /// home id → label.
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>>;
    /// Switch the agent running in `pane` to `want` in place, without restarting it.
    fn switch_model<'a>(
        &'a self,
        pane: &'a str,
        want: &'a SessionModel,
    ) -> BoxFuture<'a, SessionModel>;
    /// The exact model and effort the agent of `pane` runs now, or `None` when the host cannot tell.
    fn live_model<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionModel>> {
        let _ = pane;
        Box::pin(async move { Ok(None) })
    }
    /// What the agent of `pane` runs of its own now, as omp says: its sub-agents and whether a background job is
    /// pending (`wait-local-jobs-done`). Refused by a host that cannot ask the agent.
    fn local_jobs<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, LocalJobs> {
        Box::pin(async move {
            Err(Error::refused(format!(
                "{pane}: this host cannot read a session's sub-agents and jobs"
            )))
        })
    }
    /// Compact the agent of `pane`'s session (the agent's `compact`, with `instructions` as its custom instructions),
    /// once the compaction ended. Refused by a host that cannot.
    fn compact<'a>(&'a self, pane: &'a str, instructions: Option<String>) -> BoxFuture<'a, ()> {
        let _ = instructions;
        Box::pin(async move {
            Err(Error::refused(format!(
                "{pane}: this host cannot compact a session"
            )))
        })
    }
    /// Move the settled agent of `pane` to a new session in place; the new session file. Refused mid-turn.
    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String>;
    /// Move the settled agent of `pane` into `dir` in place (the agent's `/move`, confirmed); the cwd read back.
    /// Refused mid-turn, and by a host that cannot move one.
    fn move_session<'a>(&'a self, pane: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        let _ = dir;
        Box::pin(async move {
            Err(Error::refused(format!(
                "{pane}: this host cannot move a session"
            )))
        })
    }
    /// The nodes linked to this central since overlordd started, with their last `hello` and `load`; none from a host
    /// that knows no node.
    fn nodes(&self) -> Vec<LiveNode> {
        Vec::new()
    }
    /// Run `session` on the online node named `node`, in `replica` (a path relative to the node's home), from its
    /// first start: before its [`SessionHost::open_home`]. Refused by a host that runs sessions on this machine only.
    fn place<'a>(&'a self, session: &'a str, node: &'a str, replica: &'a str) -> BoxFuture<'a, ()> {
        let _ = (node, replica);
        Box::pin(async move {
            Err(Error::refused(format!(
                "{session}: this host runs sessions on this machine only"
            )))
        })
    }
    /// The node `pane`'s session runs on, as the central last heard from it; `None` for a session this machine runs,
    /// and from a host that knows no node.
    fn node(&self, pane: &str) -> Option<SessionNode> {
        let _ = pane;
        None
    }
    /// Take back `session`'s placement on a node before any child started there: its home or its row could not be
    /// made. Refused while a child may run there; nothing to do for a host that knows no node.
    fn unplace<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        let _ = session;
        Box::pin(async { Ok(()) })
    }
}

async fn close_synchronous_home(
    host: &(impl SessionHost + ?Sized),
    pane: &str,
) -> Result<&'static str, Error> {
    if !host.homes().await?.contains_key(pane) {
        return Ok("already gone");
    }
    if let Some(error) = host.stop(pane).await? {
        return Err(Error::refused(format!("{pane}: stop refused: {error}")));
    }
    if host.homes().await?.contains_key(pane) {
        return Err(Error::refused(format!(
            "{pane}: home still open after stop"
        )));
    }
    Ok("ok")
}

/// What a session's agent is doing, as its pane reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneStatus {
    Idle,
    Working,
    /// It holds a form nobody answered.
    Blocked,
}

impl PaneStatus {
    /// The word the pane, the wire and the logs carry.
    pub const fn as_str(self) -> &'static str {
        match self {
            PaneStatus::Idle => "idle",
            PaneStatus::Working => "working",
            PaneStatus::Blocked => "blocked",
        }
    }
}

/// The session's status: `Blocked` while it holds a form, then `Idle` or `Working` from the agent's own settled
/// state; nothing before its first `get_state` answered.
pub fn status_word(status: Option<&SessionStatus>) -> Option<PaneStatus> {
    let status = status?;
    if status.asking {
        return Some(PaneStatus::Blocked);
    }
    status.settled.map(|settled| {
        if settled {
            PaneStatus::Idle
        } else {
            PaneStatus::Working
        }
    })
}

/// `SessionHost` over the session host's backend: the session's name is its handle.
pub struct RpcHost {
    backend: Arc<dyn Backend>,
    db: Arc<Mutex<Db>>,
    /// cwd and label per session this process opened; empty in a verb that only knows the name.
    opened: Mutex<BTreeMap<String, (String, String)>>,
}

impl std::fmt::Debug for RpcHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcHost")
            .field("backend", &self.backend)
            .finish_non_exhaustive()
    }
}

impl RpcHost {
    /// The host over `backend`; `db` answers `is_main`.
    pub fn new(backend: Arc<dyn Backend>, db: Arc<Mutex<Db>>) -> RpcHost {
        RpcHost {
            backend,
            db,
            opened: Mutex::new(BTreeMap::new()),
        }
    }

    fn opened(&self, pane: &str) -> Option<(String, String)> {
        lock(&self.opened).get(pane).cloned()
    }
}

impl SessionHost for RpcHost {
    fn open_home<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        session: &'a str,
    ) -> BoxFuture<'a, Home> {
        Box::pin(async move {
            self.backend.home(session, cwd, label).await?;
            lock(&self.opened).insert(session.to_owned(), (cwd.to_owned(), label.to_owned()));
            Ok(Home {
                pane: session.to_owned(),
                home: session.to_owned(),
            })
        })
    }

    /// `None` cwd and label when neither the launch nor this process names them: the supervisor's own copy wins.
    fn start<'a>(&'a self, pane: &'a str, launch: &'a Launch) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let home = self.opened(pane);
            let model = launch.model.clone();
            let spec = SpawnSpec {
                session: pane.to_owned(),
                append_system_prompt: launch.append_system_prompt.clone(),
                config: launch.config.clone(),
                plugin_dirs: launch.plugin_dirs.clone(),
                cwd: launch
                    .cwd
                    .clone()
                    .or_else(|| home.as_ref().map(|(cwd, _)| cwd.clone())),
                env: launch.env.clone(),
                label: home.map(|(_, label)| label),
                model,
                thinking: launch.thinking.clone(),
                model_exact: launch.model_exact,
                restore: launch.restore.clone(),
                fork: None,
            };
            self.backend.start(&spec).await
        })
    }

    fn stop<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        self.backend.stop(pane)
    }

    fn close_home<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, &'static str> {
        Box::pin(async move {
            if is_main_pane(&lock(&self.db), pane)? {
                return Err(Error::refused("refused: main session home"));
            }
            self.backend.close_local_home(pane).await
        })
    }

    fn stop_for_relaunch<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        self.backend.stop_for_relaunch(pane)
    }

    fn reassign_target<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, ReassignTarget> {
        self.backend.reassign_target(pane)
    }

    fn remote_reassign_pid<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<u32>> {
        self.backend.remote_reassign_pid(pane)
    }

    fn term_for_reassign<'a>(
        &'a self,
        pane: &'a str,
        target: ReassignChild,
        timeout: Duration,
    ) -> BoxFuture<'a, u32> {
        self.backend.term_for_reassign(pane, target, timeout)
    }

    fn prompt<'a>(&'a self, pane: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        self.backend.prompt(pane, text, None, &[])
    }

    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        Box::pin(async move {
            let reply = self.backend.status(pane).await?;
            if !reply.known {
                return Ok(None);
            }
            let status = reply.status.as_ref();
            Ok(Some(SessionPane {
                pane_id: pane.to_owned(),
                session: status.filter(|s| s.running).map(|_| PROGRAM.to_owned()),
                env_session: status
                    .and_then(|s| s.session.clone())
                    .filter(|session| !session.is_empty())
                    .map(|session| PaneSession {
                        kind: Some("path".to_owned()),
                        value: Some(session),
                    }),
                status: status_word(status).map(|word| word.as_str().to_owned()),
                home_id: Some(pane.to_owned()),
                cwd: status.and_then(|s| s.cwd.clone()),
                node: self.backend.node_of(pane),
                failed: status.and_then(|s| s.failed.clone()),
            }))
        })
    }

    fn session_path(&self, pane: Option<&SessionPane>) -> Option<String> {
        pane_session(pane)
    }

    fn foreground<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
        Box::pin(async move {
            Ok(self
                .backend
                .foreground(pane)
                .await?
                .map(|proc| ForegroundProcess {
                    name: PROGRAM.to_owned(),
                    pid: proc.pid,
                    argv: Some(proc.argv),
                    cwd: None,
                })
                .into_iter()
                .collect())
        })
    }

    /// The db decides: a pane some workspace's main session runs in.
    fn is_main<'a>(&'a self, pane: &'a SessionPane) -> BoxFuture<'a, bool> {
        Box::pin(async move { is_main_pane(&lock(&self.db), &pane.pane_id) })
    }

    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        self.backend.homes()
    }

    /// The agent's `get_subagents` and `get_state.hasPendingAsyncWork`.
    fn local_jobs<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, LocalJobs> {
        Box::pin(
            async move { crate::idleness::local_jobs::read(self.backend.as_ref(), pane).await },
        )
    }

    fn live_model<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionModel>> {
        Box::pin(async move {
            let state = self.backend.command(pane, &AgentCommand::GetState).await?;
            let model = state.get("model");
            let part = |k: &str| {
                model
                    .and_then(|m| m.get(k))
                    .and_then(|v| v.as_str())
                    .filter(|text| !text.is_empty())
            };
            Ok(part("provider")
                .zip(part("id"))
                .map(|(provider, id)| SessionModel {
                    model: format!("{provider}/{id}"),
                    thinking: crate::rpc::supervisor::configured_thinking(&state)
                        .map(str::to_owned),
                }))
        })
    }

    /// The agent's `set_model` on the running child: same process, same turn, the session records the new model.
    fn switch_model<'a>(
        &'a self,
        pane: &'a str,
        want: &'a SessionModel,
    ) -> BoxFuture<'a, SessionModel> {
        Box::pin(async move {
            self.backend
                .set_model(
                    pane,
                    &want.model,
                    Some(want.thinking.as_deref().unwrap_or("inherit")),
                    None,
                )
                .await
        })
    }

    /// The agent's `compact` on the running child.
    fn compact<'a>(&'a self, pane: &'a str, instructions: Option<String>) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.backend
                .command(
                    pane,
                    &AgentCommand::Compact {
                        custom_instructions: instructions,
                    },
                )
                .await?;
            Ok(())
        })
    }

    /// The agent's `new_session` on the settled child: its next turn starts with nothing but its system prompt.
    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String> {
        self.backend.fresh_session(pane)
    }

    fn move_session<'a>(&'a self, pane: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        self.backend.move_session(pane, dir)
    }

    fn nodes(&self) -> Vec<LiveNode> {
        self.backend.nodes()
    }

    fn place<'a>(&'a self, session: &'a str, node: &'a str, replica: &'a str) -> BoxFuture<'a, ()> {
        self.backend.place(session, node, replica)
    }

    fn node(&self, pane: &str) -> Option<SessionNode> {
        let name = self.backend.node_of(pane)?;
        Some(session_node(
            &name,
            self.backend.parked(pane),
            &self.backend.nodes(),
        ))
    }
    fn unplace<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        self.backend.unplace(session)
    }
}

/// The agent running in a home, as the host's foreground list shows it: what relaunching a session reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProcess {
    pub pid: u32,
    pub argv: Vec<String>,
    /// The directory it runs in; `None` when the host does not say.
    pub cwd: Option<String>,
}

/// The agent in the pane's foreground, with its argv and cwd; `None` when none runs there.
pub async fn agent_pid(host: &dyn SessionHost, pane: &str) -> Result<Option<AgentProcess>, Error> {
    Ok(host
        .foreground(pane)
        .await?
        .into_iter()
        .find(|p| p.name == PROGRAM)
        .map(|p| AgentProcess {
            pid: p.pid,
            argv: p.argv.unwrap_or_default(),
            cwd: p.cwd,
        }))
}

/// The `--model` an agent argv names, or `None`.
pub fn argv_model(argv: &[String]) -> Option<String> {
    argv_value(argv, "--model").map(str::to_owned)
}

pub(crate) fn argv_value<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let at = argv.iter().position(|a| a == flag)?;
    argv.get(at + 1).map(String::as_str)
}

#[cfg(test)]
mod tests {
    //! The status word, the pane mapping, `is_main`, `agent_pid` and
    //! `argv_model`, over the fake session host.
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::sync::{Arc, Mutex};

    use super::{
        Launch, PaneSession, PaneStatus, RpcHost, SessionHost, SessionNode, SessionPane, agent_pid,
        argv_model, pane_session, session_node, status_word,
    };
    use crate::node::link::LiveNode;
    use crate::node::offline::{OfflineChoice, ParkReason, Parked};
    use crate::rpc::fake::{FakeHost, FakeRpc};
    use overlord_node_proto::session::SessionStatus;
    use overlord_node_proto::{LoadBody, NodeId};

    fn status(asking: bool, settled: Option<bool>) -> SessionStatus {
        SessionStatus {
            running: true,
            ready: true,
            session: None,
            settled,
            pid: Some(1),
            argv: Vec::new(),
            asking,
            cwd: None,
            context: None,
            compacting: false,
            composer_predictions: false,
            failed: None,
        }
    }

    #[test]
    fn the_status_word_is_blocked_then_idle_or_working_then_nothing() {
        let word = |s| status_word(Some(&s)).map(PaneStatus::as_str);
        assert_eq!(word(status(true, Some(true))), Some("blocked"));
        assert_eq!(word(status(false, Some(true))), Some("idle"));
        assert_eq!(word(status(false, Some(false))), Some("working"));
        assert_eq!(status_word(Some(&status(false, None))), None);
        assert_eq!(status_word(None), None);
    }

    #[test]
    fn argv_model_reads_the_flag() {
        let argv: Vec<String> = ["agent", "--model", "p/m", "--no-ui"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(argv_model(&argv).as_deref(), Some("p/m"));
        assert_eq!(argv_model(&argv[..2]), None);
        let pane = SessionPane {
            env_session: Some(PaneSession {
                kind: Some("path".into()),
                value: Some("/s.jsonl".into()),
            }),
            ..SessionPane::default()
        };
        assert_eq!(pane_session(Some(&pane)).as_deref(), Some("/s.jsonl"));
        assert_eq!(pane_session(None), None);
    }

    #[tokio::test]
    async fn rpc_host_maps_the_hosts_answers_and_the_db_names_the_main() {
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1);
                 INSERT INTO sessions (workspace, name, profile, main, pane, created_ts)
                   VALUES ('/w', 'Lead', 'lead', 1, 'w:p0', 1);",
            )
            .unwrap();
        let host = RpcHost::new(
            Arc::new(FakeHost::of(Arc::clone(&rpc))),
            Arc::new(Mutex::new(db)),
        );
        assert_eq!(host.status("A").await.unwrap(), None);
        let home = host.open_home("/w/a", "a home", "A").await.unwrap();
        assert_eq!((home.pane.as_str(), home.home.as_str()), ("A", "A"));
        let pane = host.status("A").await.unwrap().unwrap();
        assert_eq!(pane.session, None);
        assert_eq!(pane.status, None);
        host.start(
            "A",
            &Launch {
                model: Some("p/m".into()),
                ..Launch::default()
            },
        )
        .await
        .unwrap();
        let spec = rpc.lock().unwrap().specs[0].clone();
        assert_eq!(spec["cwd"], "/w/a");
        assert_eq!(spec["label"], "a home");
        let pane = host.status("A").await.unwrap().unwrap();
        assert_eq!(pane.session.as_deref(), Some(super::PROGRAM));
        assert_eq!(pane.status.as_deref(), Some("idle"));
        assert_eq!(
            host.session_path(Some(&pane)).as_deref(),
            Some("/s/A.jsonl")
        );
        let proc = agent_pid(&host, "A").await.unwrap().unwrap();
        assert_eq!(argv_model(&proc.argv).as_deref(), Some("p/m"));
        assert!(!host.is_main(&pane).await.unwrap());
        let main_session = SessionPane {
            pane_id: "w:p0".into(),
            ..SessionPane::default()
        };
        assert!(host.is_main(&main_session).await.unwrap());
        host.compact("A", Some("keep the ticket".into()))
            .await
            .unwrap();
        assert!(
            rpc.lock()
                .unwrap()
                .calls
                .contains(&"command A compact".to_owned())
        );
    }

    fn live_node(name: &str, online: bool, load: Option<(f64, f64)>) -> LiveNode {
        LiveNode {
            id: NodeId(format!("nd_{name}")),
            name: name.to_owned(),
            online,
            hello: None,
            load: load.map(|(_, load_average)| LoadBody {
                upgrade: None,
                sessions: Vec::new(),
                load_average,
                memory_free_bytes: 0,
                disk_free_bytes: 0,
                queue_len: 0,
                capabilities: Vec::new(),
                grants: Vec::new(),
                windows: Vec::new(),
                peers: Vec::new(),
                exec_mode: None,
            }),
            load_ts: load.map(|(ts, _)| ts),
            on_central_release: true,
        }
    }

    #[test]
    fn a_session_node_reads_its_node_by_name_with_its_last_load_and_its_parking() {
        let nodes = [
            live_node("server", true, Some((1_700_000_000.0, 0.5))),
            live_node("laptop", false, Some((1_700_000_100.0, 2.25))),
        ];
        assert_eq!(
            session_node("server", None, &nodes),
            SessionNode {
                name: "server".into(),
                online: true,
                parked: None,
                parked_since: None,
                load_at: Some("2023-11-14T22:13:20Z".into()),
                load_average: Some(0.5),
            }
        );
        let parked = Parked {
            since: 1_700_000_200.0,
            reason: ParkReason::Silent,
            choice: OfflineChoice::Wait,
            events_through: 7,
        };
        let laptop = session_node("laptop", Some(parked), &nodes);
        assert!(!laptop.online);
        assert_eq!(laptop.parked, Some(ParkReason::Silent));
        assert_eq!(laptop.parked_since.as_deref(), Some("2023-11-14T22:16:40Z"));
        assert_eq!(laptop.load_average, Some(2.25));
    }
}
