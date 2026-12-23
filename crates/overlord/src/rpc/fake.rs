//! An in-memory [`Backend`]: homes and children in a map, every call recorded, no process. It starts, switches, stops
//! and kills children the way overlordd's [`Supervisor`](super::Supervisor) does; [`FakeHost::down`] answers every op
//! `Unavailable`, as a session host that does not answer. Compiled for this crate's tests only: `overlord-testkit`
//! cannot hold it, since it never depends on this crate.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::Error;
use serde_json::{Value, json};

use super::agent_commands::AgentCommand;
use super::backend::{
    Backend, BoxFuture, ReassignChild, ReassignTarget, SecretCommand, WatchStream,
};
use super::protocol::{Foreground, StatusReply};
use super::supervisor::Quiet;
use super::watch::{Queue, WatchCursor, WatchFrame};
use crate::locks::lock;
use crate::session_files::session::SessionModel;
use overlord_node_proto::session::{
    AskReply, ImageContent, SessionStatus, SpawnSpec, StreamingBehavior,
};

/// The argv every fake child runs before its flags: omp in `rpc-ui` mode, as `overlord-testkit`'s fake reported it (the
/// CLI suites' `foreground` assertions read it).
const AGENT_ARGV: [&str; 4] = ["omp", "--mode", "rpc-ui", "--no-ui"];

/// One session's child as the fake knows it; `running` false is a home with no process (between starts).
#[allow(
    clippy::struct_excessive_bools,
    reason = "each switch scripts one independent fact of the child"
)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FakeChild {
    pub running: bool,
    pub pid: u32,
    pub argv: Vec<String>,
    pub session: Option<String>,
    pub settled: Option<bool>,
    pub asking: bool,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub label: String,
    pub cwd: Option<String>,
    /// The subagents its agent runs now, as omp's agent mesh would say; `get_subagents` lists them as `<n>-Task`.
    pub subagents: usize,
    /// `get_state.hasPendingAsyncWork`: a background job of its agent is pending.
    pub background: bool,
    /// Its `ready` frame said `supportsComposerPredictions`.
    pub composer_predictions: bool,
    /// The offer `get_composer_prediction` answers: the choices, `None` for no offer.
    pub prediction: Option<Vec<String>>,
    /// Why the host stopped restarting it, as the supervisor says once its restarts hit their cap.
    pub failed: Option<String>,
}

/// The default session of a started child whose spec restores none: `/s/<session>.jsonl`.
fn default_session(session: &str) -> String {
    format!("/s/{session}.jsonl")
}

fn agent_argv() -> Vec<String> {
    AGENT_ARGV.map(str::to_owned).to_vec()
}

fn not_running(session: &str) -> Error {
    Error::refused(format!("rpc {session} is not running"))
}

type StatusChange = fn(&mut FakeRpc, &str);

/// What the fake holds.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each switch scripts one independent behaviour of the host"
)]
#[derive(Debug)]
pub struct FakeRpc {
    pub sessions: BTreeMap<String, FakeChild>,
    /// Every call, in order: `home A`, `start A`, `stop A`, `prompt A <text>`, `setModel A <model> <thinking|null>`,
    /// `freshSession A`, `move A <dir>`, `command A <kind>`, `abort A`, `kill A`, `quiesce`.
    pub calls: Vec<String>,
    /// Every `start`'s spec, as the store keeps it (`serde_json::to_value`).
    pub specs: Vec<Value>,
    /// How many `status` reads the host answered (they are not in `calls`).
    pub status_reads: usize,
    /// The session a started child reports when its spec restores none.
    pub session_of: fn(&str) -> String,
    /// Every `move_session` is refused, as a `/move` that did not take.
    pub refuse_move: bool,
    /// The next `move_session` takes, then errs as a lost answer would (a timeout).
    pub lose_move: bool,
    /// Every `start` is refused, as a supervisor whose child exits at once.
    pub refuse_start: bool,
    /// Every `start` is recorded and never answers, as a session host stuck launching a child.
    pub hang_start: bool,
    /// Every `prompt` is refused with this text before the agent takes it.
    pub prompt_error: Option<String>,
    /// A prompt reaches the agent but its answer is lost. Unlike a refusal, record the prompt before failing.
    pub lose_prompt_answer: bool,
    /// Each watch of a session's child, by session: what a test sends on one, the watch yields.
    pub watchers: BTreeMap<String, Vec<tokio::sync::mpsc::UnboundedSender<WatchFrame>>>,
    /// The sessions `node_of` reports on a node, as sessions placed there are.
    pub placed: BTreeSet<String>,
    /// Failure of exact TERM or of confirming exit.
    pub reassign_term_error: Option<Error>,
    /// One change to the host before the next status snapshot of the named session.
    pub on_status: Option<(&'static str, StatusChange)>,
    pids: u32,
}

impl Default for FakeRpc {
    fn default() -> FakeRpc {
        FakeRpc::new()
    }
}

impl FakeRpc {
    /// No session; pids from 501.
    pub fn new() -> FakeRpc {
        FakeRpc {
            sessions: BTreeMap::new(),
            calls: Vec::new(),
            specs: Vec::new(),
            status_reads: 0,
            session_of: default_session,
            refuse_move: false,
            lose_move: false,
            refuse_start: false,
            hang_start: false,
            prompt_error: None,
            lose_prompt_answer: false,
            watchers: BTreeMap::new(),
            placed: BTreeSet::new(),
            reassign_term_error: None,
            on_status: None,
            pids: 500,
        }
    }

    fn next_pid(&mut self) -> u32 {
        self.pids += 1;
        self.pids
    }

    /// A running child for `session` (`omp --mode rpc-ui --no-ui`, settled, on its default session), which
    /// the test then shapes through the returned reference.
    pub fn child(&mut self, session: &str) -> &mut FakeChild {
        let pid = self.next_pid();
        let file = (self.session_of)(session);
        let child = FakeChild {
            running: true,
            pid,
            argv: agent_argv(),
            session: Some(file),
            settled: Some(true),
            ..FakeChild::default()
        };
        match self.sessions.entry(session.to_owned()) {
            Entry::Occupied(mut slot) => {
                slot.insert(child);
                slot.into_mut()
            }
            Entry::Vacant(slot) => slot.insert(child),
        }
    }

    /// `kill -TERM` from another process: the supervisor drops an entry its SIGTERM ended and never restarts it.
    pub fn kill(&mut self, pid: u32) -> Result<(), String> {
        let session = self
            .sessions
            .iter()
            .find(|(_, c)| c.running && c.pid == pid)
            .map(|(session, _)| session.clone())
            .ok_or_else(|| format!("no child with pid {pid}"))?;
        self.calls.push(format!("kill {session}"));
        self.sessions.remove(&session);
        Ok(())
    }

    fn running(&mut self, session: &str) -> Result<&mut FakeChild, Error> {
        self.sessions
            .get_mut(session)
            .filter(|c| c.running)
            .ok_or_else(|| not_running(session))
    }

    fn home(&mut self, session: &str, cwd: &str, label: &str) {
        self.calls.push(format!("home {session}"));
        let child = self.sessions.entry(session.to_owned()).or_default();
        child.cwd = Some(cwd.to_owned());
        label.clone_into(&mut child.label);
    }

    fn rename(&mut self, session: &str, label: &str) -> Result<(), Error> {
        let child = self
            .sessions
            .get_mut(session)
            .ok_or_else(|| Error::refused(format!("rpc {session}: no such home")))?;
        label.clone_into(&mut child.label);
        Ok(())
    }

    /// A child on the spec's restore, else its default session; refused while one runs.
    fn start(&mut self, spec: &SpawnSpec) -> Result<(), Error> {
        let session = spec.session.clone();
        self.calls.push(format!("start {session}"));
        self.specs
            .push(serde_json::to_value(spec).map_err(Error::internal)?);
        let known = self.sessions.get(&session).cloned().unwrap_or_default();
        if self.refuse_start {
            return Err(Error::refused(format!(
                "rpc {session} exited as it started"
            )));
        }
        if known.running {
            return Err(Error::refused(format!(
                "rpc {session} is still running (pid {})",
                known.pid
            )));
        }
        let pid = self.next_pid();
        let mut argv = agent_argv();
        if let Some(model) = &spec.model {
            argv.extend(["--model".to_owned(), model.clone()]);
        }
        if let Some(thinking) = &spec.thinking {
            argv.extend(["--thinking".to_owned(), thinking.clone()]);
        }
        for overlay in &spec.config {
            argv.extend(["--config".to_owned(), overlay.clone()]);
        }
        for file in &spec.append_system_prompt {
            argv.extend(["--append-system-prompt".to_owned(), file.clone()]);
        }
        if let Some(restore) = &spec.restore {
            argv.extend(["--resume".to_owned(), restore.clone()]);
        }
        let file = spec
            .restore
            .clone()
            .unwrap_or_else(|| (self.session_of)(&session));
        let child = FakeChild {
            running: true,
            pid,
            argv,
            session: Some(file),
            settled: Some(true),
            asking: false,
            model: spec.model.clone(),
            thinking: spec.thinking.clone(),
            label: spec.label.clone().unwrap_or(known.label),
            cwd: spec.cwd.clone().or(known.cwd),
            subagents: 0,
            background: false,
            composer_predictions: false,
            prediction: None,
            failed: None,
        };
        self.sessions.insert(session, child);
        Ok(())
    }

    /// `{known, status}` as the supervisor answers it.
    fn status(&self, session: &str) -> StatusReply {
        let Some(c) = self.sessions.get(session) else {
            return StatusReply {
                known: false,
                status: None,
            };
        };
        StatusReply {
            known: true,
            status: Some(SessionStatus {
                running: c.running,
                ready: c.running,
                session: c.session.clone(),
                settled: if c.running { c.settled } else { None },
                pid: c.running.then_some(c.pid),
                argv: if c.running {
                    c.argv.clone()
                } else {
                    Vec::new()
                },
                asking: c.running && c.asking,
                cwd: c.cwd.clone(),
                context: None,
                compacting: false,
                composer_predictions: c.composer_predictions,
                failed: c.failed.clone(),
            }),
        }
    }

    fn set_model(
        &mut self,
        session: &str,
        model: &str,
        thinking: Option<&str>,
    ) -> Result<SessionModel, Error> {
        let child = self.running(session)?;
        if let Some(level) = thinking {
            child.thinking = (level != "inherit").then(|| level.to_owned());
        }
        let selection = SessionModel {
            model: model.to_owned(),
            thinking: child.thinking.clone(),
        };
        child.model = Some(selection.model.clone());
        self.calls.push(format!(
            "setModel {session} {model} {}",
            thinking.unwrap_or("null")
        ));
        Ok(selection)
    }

    fn fresh_session(&mut self, session: &str) -> Result<String, Error> {
        let child = self.running(session)?;
        if child.asking || child.settled != Some(true) {
            return Err(Error::refused(format!("rpc {session}: mid-turn")));
        }
        let base = child
            .session
            .clone()
            .unwrap_or_else(|| format!("/s/{session}"));
        let fresh = format!("{base}.fresh");
        child.session = Some(fresh.clone());
        self.calls.push(format!("freshSession {session}"));
        Ok(fresh)
    }

    fn move_session(&mut self, session: &str, dir: &str) -> Result<String, Error> {
        let refused = self.refuse_move;
        let child = self.running(session)?;
        if child.asking || child.settled != Some(true) {
            return Err(Error::refused(format!("rpc {session}: mid-turn")));
        }
        // The agent's `/move` refuses a directory that does not exist, which the cwd read back then shows.
        if refused || !Path::new(dir).is_dir() {
            return Err(Error::refused(format!(
                "rpc {session}: /move {dir} did not take: its cwd is {}",
                child.cwd.as_deref().unwrap_or("unknown")
            )));
        }
        child.cwd = Some(dir.to_owned());
        self.calls.push(format!("move {session} {dir}"));
        if std::mem::take(&mut self.lose_move) {
            return Err(Error::Unanswered(format!(
                "rpc {session}: no answer within 60s"
            )));
        }
        Ok(dir.to_owned())
    }

    /// A secret command, recorded `secret A <kind> <secret>` (never its value): a registered one answers the
    /// placeholder `$$SEC<n>$$`, `n` counting the registrations, a revoked one `{}`.
    fn secret(&mut self, session: &str, command: &SecretCommand) -> Result<Value, Error> {
        self.running(session)?;
        let (kind, secret) = match command {
            SecretCommand::Register { secret, .. } | SecretCommand::Revoke { secret } => {
                (command.kind(), secret)
            }
        };
        self.calls.push(format!("secret {session} {kind} {secret}"));
        Ok(match command {
            SecretCommand::Register { secret, .. } => {
                let n = self
                    .calls
                    .iter()
                    .filter(|c| c.contains(" register_secret "))
                    .count();
                json!({ "secret": secret, "placeholder": format!("$$SEC{n}$$") })
            }
            SecretCommand::Revoke { .. } => json!({}),
        })
    }

    fn command(&mut self, session: &str, command: &AgentCommand) -> Result<Value, Error> {
        let child = self.running(session)?;
        let answer = match command {
            AgentCommand::GetComposerPrediction => json!({ "choices": child.prediction }),
            AgentCommand::GetState => {
                let mut state = match child.model.as_deref().and_then(|m| m.split_once('/')) {
                    Some((provider, id)) => json!({
                        "model": { "provider": provider, "id": id },
                        "thinkingLevel": child.thinking,
                    }),
                    None if child.background => json!({}),
                    None => Value::Null,
                };
                if child.background
                    && let Some(fields) = state.as_object_mut()
                {
                    fields.insert("hasPendingAsyncWork".to_owned(), Value::Bool(true));
                }
                state
            }
            AgentCommand::GetSubagents => json!({
                "subagents": (0..child.subagents)
                    .map(|n| json!({ "id": format!("{n}-Task"), "index": n, "agent": "task", "status": "running" }))
                    .collect::<Vec<_>>(),
            }),
            _ => Value::Null,
        };
        let wire = command.to_json();
        let kind = wire.get("type").and_then(Value::as_str).unwrap_or("?");
        let detail = match command {
            AgentCommand::ComposerPredictionAccepted { rank } => format!(" {rank}"),
            _ => String::new(),
        };
        self.calls.push(format!("command {session} {kind}{detail}"));
        Ok(answer)
    }
}

/// [`FakeRpc`] as a [`Backend`]: clones share it.
#[derive(Debug, Clone, Default)]
pub struct FakeHost {
    rpc: Arc<Mutex<FakeRpc>>,
    down: bool,
}

/// A refusal for the ops the fake does not play.
fn unanswered(op: &str) -> Error {
    Error::refused(format!("the fake session host does not answer {op}"))
}

impl FakeHost {
    /// No session yet.
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    /// Over `rpc`, which the test keeps to shape and read.
    pub fn of(rpc: Arc<Mutex<FakeRpc>>) -> FakeHost {
        FakeHost { rpc, down: false }
    }

    /// A session host that does not answer: every op is `Unavailable`.
    pub fn down() -> FakeHost {
        FakeHost {
            rpc: Arc::default(),
            down: true,
        }
    }

    /// The state, locked.
    pub fn rpc(&self) -> MutexGuard<'_, FakeRpc> {
        lock(&self.rpc)
    }

    /// `op`'s answer from `f` on the state, at once; `Unavailable` when down.
    fn reply<'a, T: Send + 'a>(
        &self,
        op: &str,
        f: impl FnOnce(&mut FakeRpc) -> Result<T, Error>,
    ) -> BoxFuture<'a, T> {
        let answer = if self.down {
            Err(Error::Unavailable(format!(
                "no session host is running: {op}"
            )))
        } else {
            f(&mut self.rpc())
        };
        Box::pin(async move { answer })
    }
}

impl Backend for FakeHost {
    fn reassign_target<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ReassignTarget> {
        self.reply("reassign target", |r| {
            if r.placed.contains(session) {
                return Ok(ReassignTarget::Remote);
            }
            Ok(r.sessions
                .get(session)
                .filter(|child| child.running)
                .map_or(ReassignTarget::NoChild, |child| {
                    ReassignTarget::Local(ReassignChild {
                        entry_id: 0,
                        child_id: u64::from(child.pid),
                    })
                }))
        })
    }

    fn remote_reassign_pid<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<u32>> {
        self.reply("remote reassign pid", |r| {
            if !r.placed.contains(session) {
                return Err(Error::refused(format!(
                    "rpc {session}: the holder is no longer remote"
                )));
            }
            Ok(r.sessions
                .get(session)
                .filter(|child| child.running)
                .map(|child| child.pid))
        })
    }

    fn term_for_reassign<'a>(
        &'a self,
        session: &'a str,
        target: ReassignChild,
        timeout: Duration,
    ) -> BoxFuture<'a, u32> {
        self.reply("reassign TERM", |r| {
            if timeout.is_zero() {
                return Err(Error::refused(
                    "SIGTERM was not sent: no time for admission",
                ));
            }
            let pid = r
                .sessions
                .get(session)
                .filter(|child| child.running && u64::from(child.pid) == target.child_id)
                .map(|child| child.pid)
                .ok_or_else(|| Error::refused("SIGTERM was not sent to the selected child"))?;
            if let Some(error) = &r.reassign_term_error {
                r.calls.push(format!("term {session}"));
                return Err(error.clone());
            }
            r.kill(pid).map_err(Error::refused)?;
            Ok(pid)
        })
    }
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        self.reply("home", |r| {
            r.home(session, cwd, label);
            Ok(())
        })
    }
    fn node_of(&self, session: &str) -> Option<String> {
        self.rpc()
            .placed
            .contains(session)
            .then(|| "node".to_owned())
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        self.reply("homes", |r| {
            Ok(r.sessions
                .iter()
                .map(|(session, c)| (session.clone(), c.label.clone()))
                .collect())
        })
    }
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        self.reply("rename", |r| r.rename(session, label))
    }
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        {
            let mut rpc = self.rpc();
            if rpc.hang_start && !self.down {
                rpc.calls.push(format!("start {}", spec.session));
                return Box::pin(std::future::pending());
            }
        }
        self.reply("start", |r| r.start(spec))
    }
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        self.reply("stop", |r| {
            r.calls.push(format!("stop {session}"));
            r.sessions.remove(session);
            Ok(None)
        })
    }
    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        self.reply("stop_for_relaunch", |r| {
            r.calls.push(format!("stopForRelaunch {session}"));
            r.sessions.remove(session);
            Ok(None)
        })
    }
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        self.reply("status", |r| {
            r.status_reads += 1;
            if let Some((_, change)) = r.on_status.take_if(|(name, _)| *name == session) {
                change(r, session);
            }
            Ok(r.status(session))
        })
    }
    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        self.reply("live_agents", |r| {
            Ok(r.sessions
                .iter()
                .filter(|(_, c)| c.running)
                .map(|(session, c)| (session.clone(), Some(c.subagents)))
                .collect())
        })
    }
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        _behavior: Option<StreamingBehavior>,
        _images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.reply("prompt", |r| {
            if let Some(text) = &r.prompt_error {
                return Err(Error::refused(text.clone()));
            }
            r.calls.push(format!("prompt {session} {text}"));
            if r.lose_prompt_answer {
                return Err(Error::Unanswered(format!(
                    "rpc {session}: lost prompt answer"
                )));
            }
            Ok(())
        })
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        self.reply("foreground", |r| {
            Ok(r.sessions
                .get(session)
                .filter(|c| c.running)
                .map(|c| Foreground {
                    pid: c.pid,
                    argv: c.argv.clone(),
                }))
        })
    }
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
        _role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        self.reply("set_model", |r| r.set_model(session, model, thinking))
    }
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        self.reply("fresh_session", |r| r.fresh_session(session))
    }
    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        self.reply("move_session", |r| r.move_session(session, dir))
    }
    fn quiesce(&self, _bound: Duration) -> BoxFuture<'_, Quiet> {
        self.reply("quiesce", |r| {
            r.calls.push("quiesce".to_owned());
            Ok(Quiet {
                waited: Duration::ZERO,
                cut: Vec::new(),
            })
        })
    }
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        self.reply("command", |r| r.command(session, command))
    }
    fn secret<'a>(&'a self, session: &'a str, command: &'a SecretCommand) -> BoxFuture<'a, Value> {
        self.reply("secret", |r| r.secret(session, command))
    }
    fn steer<'a>(
        &'a self,
        _session: &'a str,
        _text: &'a str,
        _images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.reply("steer", |_| Err(unanswered("steer")))
    }
    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        self.reply("abort", |r| {
            if !r.sessions.get(session).is_some_and(|c| c.running) {
                return Err(not_running(session));
            }
            r.calls.push(format!("abort {session}"));
            Ok(())
        })
    }
    fn answer<'a>(
        &'a self,
        _session: &'a str,
        _pid: u32,
        _request: &'a str,
        _reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        self.reply("answer", |_| Err(unanswered("answer")))
    }
    /// A `hello`, then whatever the test sends on the child's watchers (`FakeRpc::watchers`); refused when the child
    /// does not run.
    fn watch<'a>(
        &'a self,
        session: &'a str,
        _after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        self.reply("watch", |r| {
            let child = r.running(session)?;
            let hello = WatchFrame::Hello {
                pid: child.pid,
                busy: child.settled != Some(true),
                queue: Queue::default(),
                session: child.session.clone(),
                resumed: false,
            };
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            // The receiver is alive: the send cannot fail.
            let _ = tx.send(hello);
            r.watchers.entry(session.to_owned()).or_default().push(tx);
            Ok(WatchStream::new(rx, Box::new(())))
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn it_starts_reports_and_stops_a_child_as_the_supervisor_does() {
        let host = FakeHost::new();
        host.home("A", "/w", "a").await.unwrap();
        let mut start = SpawnSpec::blank("A");
        start.model = Some("m".to_owned());
        host.start(&start).await.unwrap();
        let again = host.start(&SpawnSpec::blank("A")).await.unwrap_err();
        assert_eq!(again.message(), "rpc A is still running (pid 501)");
        let reply = host.status("A").await.unwrap();
        assert!(reply.known);
        let status = reply.status.unwrap();
        assert_eq!(status.session.as_deref(), Some("/s/A.jsonl"));
        assert_eq!(status.cwd.as_deref(), Some("/w"));
        assert_eq!(
            status.argv,
            ["omp", "--mode", "rpc-ui", "--no-ui", "--model", "m"]
        );
        assert_eq!(host.rpc().specs[0]["model"], "m");
        assert_eq!(host.fresh_session("A").await.unwrap(), "/s/A.jsonl.fresh");
        assert_eq!(host.stop("A").await.unwrap(), None);
        assert_eq!(
            host.status("A").await.unwrap(),
            StatusReply {
                known: false,
                status: None
            }
        );
        assert_eq!(
            host.watch("A", None).await.unwrap_err().message(),
            "rpc A is not running"
        );
        assert_eq!(
            host.rpc().calls,
            ["home A", "start A", "start A", "freshSession A", "stop A"]
        );
    }

    #[tokio::test]
    async fn a_killed_child_is_dropped_and_an_unsettled_one_keeps_its_session() {
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        rpc.lock().unwrap().child("A").settled = Some(false);
        let pid = rpc.lock().unwrap().sessions["A"].pid;
        let host = FakeHost::of(Arc::clone(&rpc));
        assert_eq!(
            host.fresh_session("A").await.unwrap_err().message(),
            "rpc A: mid-turn"
        );
        rpc.lock().unwrap().kill(pid).unwrap();
        assert!(rpc.lock().unwrap().sessions.is_empty());
        assert_eq!(rpc.lock().unwrap().calls, ["kill A"]);
        assert!(rpc.lock().unwrap().kill(pid).is_err());
    }
}
