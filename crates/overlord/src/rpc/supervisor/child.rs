//! The supervisor's process side: spawning a child (`spawnChild`, `wire`), its frames
//! (`frame`, `dialog`), its handshake (`handshake`, `continueCutTurn`) and its exit (`exited`).

use std::collections::VecDeque;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::lines::LineReader;
use overlord_core::Error;
use rustix::process::Signal;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{OnceCell, mpsc, oneshot, watch};

use super::process::{Exit, Launch, Spawned};
use super::{
    BRIEF_PROMPT_TIMEOUT, COMMAND_TIMEOUT, CUT_TURN_PROMPT, ChildRef, Entry, LogFn, Mode, Nap,
    QUIET_EVENTS, READY_TIMEOUT, ReassignTerm, ReplyKind, RestartFailure, ReviewStart, State,
    StdinLine, Supervisor, TermAdmission, exited_mid_turn, str_of,
};
use crate::daemon::events::DaemonEvent;
use crate::locks::lock;
use crate::omp::OmpLaunch;
use crate::rpc::frames::{FRAME_MAX, FrameDecoder, Protocol};
use crate::rpc::protocol::{ReadyProtocol, negotiate_protocol, negotiated_v2};
use crate::session_files::session::SessionModel;
use crate::swarm::models::{Catalog, check_choice_in_picker, fetch_picker};
use overlord_node_proto::session::Ask;
use overlord_node_proto::session::{Fork, SpawnSpec};

/// Lines of a child's stderr kept for its exit's log line.
const STDERR_LINES: usize = 20;
/// What the agent's `resume` answers on a session holding no user-authored message.
const NOTHING_TO_RESUME: &str = "Nothing to resume";
/// What omp prints on stderr for an extension that failed to load: it sends no frame for that.
const LOAD_FAILURE: &str = "Failed to load extension";
/// The Overlord extensions an omp child should run, each by the status command it registers once active, and what the
/// child lacks without it. Missing from `get_available_commands` is a log line, never a refusal.
const OVERLORD_EXTENSIONS: [(&str, &str); 5] = [
    ("overlord-merge-guard", "no merge guard"),
    ("overlord-processes", "no processing queue"),
    ("overlord-ticket-card", "no ticket cards"),
    ("overlord-peers", "no peer names, no busy-switch veto"),
    (
        "overlord-clean",
        "no cleaning of handed-out credential values from tool results",
    ),
];
/// The dialogs a tool's UI context may open besides a form: each answered at once with the default it would get.
const DEFAULTED_DIALOGS: [&str; 5] = ["ask", "confirm", "editor", "input", "select"];
/// The frame fields the RPC protocol types as strings: a frame carrying one of another type is relayed untouched.
const STRING_FIELDS: [&str; 11] = [
    "command",
    "error",
    "event",
    "extensionPath",
    "html",
    "id",
    "level",
    "message",
    "method",
    "status",
    "targetId",
];
/// How long an exited child's stdout gets to deliver what it wrote before the exit is handled.
const STDOUT_DRAIN: Duration = Duration::from_secs(1);
/// The signal names an exit is reported with (Node's `signalCode`).
const SIGNAL_NAMES: [(Signal, &str); 15] = [
    (Signal::HUP, "SIGHUP"),
    (Signal::INT, "SIGINT"),
    (Signal::QUIT, "SIGQUIT"),
    (Signal::ILL, "SIGILL"),
    (Signal::TRAP, "SIGTRAP"),
    (Signal::ABORT, "SIGABRT"),
    (Signal::BUS, "SIGBUS"),
    (Signal::FPE, "SIGFPE"),
    (Signal::KILL, "SIGKILL"),
    (Signal::USR1, "SIGUSR1"),
    (Signal::SEGV, "SIGSEGV"),
    (Signal::USR2, "SIGUSR2"),
    (Signal::PIPE, "SIGPIPE"),
    (Signal::ALARM, "SIGALRM"),
    (Signal::TERM, "SIGTERM"),
];

/// A spawned child whose handshake has not run yet.
#[derive(Debug)]
pub(super) struct Launched {
    session: String,
    entry_id: u64,
    child_id: u64,
    resume: Option<String>,
    ready: oneshot::Receiver<Result<(), Error>>,
}

/// How a child ended: `code ?? signal ?? "unknown"`, and whether it was a SIGTERM (some kill(2) paths report the
/// signal, a child's own handler exits 143).
fn ending(status: &std::io::Result<ExitStatus>) -> (String, bool) {
    use std::os::unix::process::ExitStatusExt as _;
    let Ok(status) = status else {
        return ("unknown".to_owned(), false);
    };
    if let Some(code) = status.code() {
        return (code.to_string(), code == 143);
    }
    match status.signal() {
        Some(raw) => {
            let name = SIGNAL_NAMES
                .iter()
                .find(|(s, _)| s.as_raw() == raw)
                .map_or_else(|| raw.to_string(), |(_, name)| (*name).to_owned());
            (name, raw == Signal::TERM.as_raw())
        }
        None => ("unknown".to_owned(), false),
    }
}

/// True when the frame's fields have the types the RPC protocol gives them; a frame failing it is
/// only relayed.
fn typed(frame: &Map<String, Value>) -> bool {
    STRING_FIELDS
        .iter()
        .all(|key| frame.get(*key).is_none_or(Value::is_string))
        && frame.get("success").is_none_or(Value::is_boolean)
}

/// The frame's string field `key`.
fn text_of(frame: &Map<String, Value>, key: &str) -> Option<String> {
    frame.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The child's `ready` frame: what it offers, and the handshake waiting on it is answered.
fn ready_frame(entry: &mut Entry, frame: &Map<String, Value>) {
    entry.composer_predictions =
        frame.get("supportsComposerPredictions") == Some(&Value::Bool(true));
    entry.offered = Some(ReadyProtocol::of(frame));
    if let Some(waiter) = entry.ready_waiter.take() {
        let _ = waiter.send(Ok(()));
    }
}

/// The child's answer: `data`, or its error and optional code. OMP uses the same negative prompt frame for handler
/// errors and failures after a turn has begun, so neither proves a prompt unsent.
fn response_frame(entry: &mut Entry, session: &str, current: bool, frame: &Map<String, Value>) {
    let Some(id) = frame.get("id").and_then(Value::as_str) else {
        return;
    };
    let Some((request_id, reply)) = entry.pending.remove_entry(id) else {
        return;
    };
    let command = frame.get("command").and_then(Value::as_str);
    let success = frame.get("success").and_then(Value::as_bool);
    let expected = match reply.kind {
        ReplyKind::Command => None,
        ReplyKind::PromptAck => Some("prompt"),
        ReplyKind::ModelSwitch => Some("set_model"),
        ReplyKind::OwnerReview(command) => Some(command),
    };
    if expected.is_some_and(|expected| !current || command != Some(expected) || success.is_none()) {
        entry.pending.insert(request_id, reply);
        return;
    }
    let answer = if success == Some(true) {
        Ok(frame.get("data").cloned().unwrap_or(Value::Null))
    } else {
        Err(reply.kind.negative_reply_error(format!(
            "rpc {session} {}: {}{}",
            command.unwrap_or("?"),
            frame
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("failed"),
            frame
                .get("code")
                .and_then(Value::as_str)
                .map_or_else(String::new, |code| format!(" [{code}]"))
        )))
    };
    let _ = reply.tx.send(answer);
}

/// One child, as its tasks and frames name it: the entry it was launched for, its own id, its pid.
#[derive(Debug, Clone, Copy)]
struct ChildIds {
    entry_id: u64,
    child_id: u64,
    pid: u32,
}

/// A spawned child's ends, for its tasks: its exit, its pipes, the queue its stdin writer drains, the ring its stderr
/// fills, and the sender its exit flips.
struct ChildIo {
    process: Exit,
    stdin: Box<dyn AsyncWrite + Send + Unpin>,
    queued: mpsc::UnboundedReceiver<StdinLine>,
    stdout: Box<dyn AsyncRead + Send + Unpin>,
    stderr: Box<dyn AsyncRead + Send + Unpin>,
    stderr_ring: Arc<Mutex<VecDeque<String>>>,
    exited: watch::Sender<bool>,
    exit_proved: Arc<AtomicBool>,
    terms: mpsc::Receiver<ReassignTerm>,
}

/// What a dialog frame asks of the ask sink, done once the lock is released.
enum AskCall {
    Withdrawn(String),
    Raised { id: String, html: String },
}

/// Inputs shared by a boot's launches, or fresh for one crash restart or wake.
#[derive(Debug, Default)]
pub(super) struct LaunchPreparation {
    omp: OnceCell<Result<OmpLaunch, Error>>,
    picker: OnceCell<Result<Catalog, Error>>,
}

enum Prepared<'a> {
    Omp(&'a Result<OmpLaunch, Error>),
    SavedChoiceUnavailable(String),
}

enum LaunchAttempt {
    Done(Option<Launched>),
    SpecChanged,
}

impl Supervisor {
    /// Spawn the session's child and run its handshake.
    pub(super) async fn spawn_child(&self, session: &str, mode: Mode<'_>) -> Result<(), Error> {
        match self
            .prepare_launch(session, mode, &LaunchPreparation::default())
            .await?
        {
            Some(launched) => self.handshake(launched).await,
            None => Ok(()),
        }
    }

    /// Prepare OMP and any exact-choice validation without the state lock. If the same entry's spec
    /// changes before launch, check its new spec rather than using a result for the old one.
    pub(super) async fn prepare_launch(
        &self,
        session: &str,
        mode: Mode<'_>,
        preparation: &LaunchPreparation,
    ) -> Result<Option<Launched>, Error> {
        let mut expected = None;
        loop {
            let (id, spec) = {
                let state = self.lock();
                let Some(entry) = Self::launchable(&state, session, mode)? else {
                    return Ok(None);
                };
                if expected.is_some_and(|id| id != entry.id) {
                    return Ok(None);
                }
                (entry.id, Arc::clone(&entry.spec))
            };
            expected = Some(id);
            let unrecorded = match mode {
                Mode::Start(_) => None,
                Mode::Resume => Some("not resumed"),
                Mode::Wake(_) => Some("not woken"),
                Mode::Tick(_) => Some("not restarted"),
            };
            if let Some(what) = unrecorded
                && self.drop_unrecorded(session, what, id, &spec)
            {
                return Ok(None);
            }
            let selected = match mode {
                Mode::Start(requested) => requested,
                Mode::Resume | Mode::Wake(_) | Mode::Tick(_) => &spec,
            };
            let prepared = match self.saved_choice_error(selected, preparation).await {
                Some(why) => Prepared::SavedChoiceUnavailable(why),
                None => Prepared::Omp(self.prepare_omp(preparation).await),
            };
            match self.launch(session, mode, (id, spec), prepared)? {
                LaunchAttempt::Done(result) => return Ok(result),
                LaunchAttempt::SpecChanged => {}
            }
        }
    }

    async fn saved_choice_error(
        &self,
        spec: &SpawnSpec,
        preparation: &LaunchPreparation,
    ) -> Option<String> {
        if !spec.model_exact {
            return None;
        }
        let Some(model) = &spec.model else {
            return Some("the saved selection has no model ID".to_owned());
        };
        let picker = preparation
            .picker
            .get_or_init(|| fetch_picker(&self.0.opts.env))
            .await;
        match picker {
            Ok(picker) => check_choice_in_picker(
                picker,
                &SessionModel {
                    model: model.clone(),
                    thinking: spec.thinking.clone(),
                },
            )
            .err()
            .map(|error| error.message().to_owned()),
            Err(error) => Some(format!(
                "could not verify {}: {error}",
                overlord_core::json::repr(model)
            )),
        }
    }

    async fn prepare_omp<'p>(
        &self,
        preparation: &'p LaunchPreparation,
    ) -> &'p Result<OmpLaunch, Error> {
        preparation
            .omp
            .get_or_init(|| async {
                let sup = self.clone();
                tokio::task::spawn_blocking(move || {
                    crate::omp::ensure(&sup.0.opts.env, sup.overlord_exe(), true)
                })
                .await
                .map_err(Error::internal)?
            })
            .await
    }

    /// The Overlord executable omp gets as `OVERLORD_EXE`, resolved once by [`Supervisor::new`].
    pub(super) fn overlord_exe(&self) -> &str {
        &self.0.overlord_exe
    }

    /// Commit the launch only for the entry and spec prepared outside the lock. Once admitted, the
    /// child and its registration are atomic with respect to other launches.
    fn launch(
        &self,
        session: &str,
        mode: Mode<'_>,
        (id, spec): (u64, Arc<SpawnSpec>),
        prepared: Prepared<'_>,
    ) -> Result<LaunchAttempt, Error> {
        let mut state = self.lock();
        let Some(entry) = Self::launchable(&state, session, mode)? else {
            return Ok(LaunchAttempt::Done(None));
        };
        if entry.id != id {
            return if matches!(mode, Mode::Start(_)) {
                Err(Error::refused(format!(
                    "rpc {session}: its entry changed before the start"
                )))
            } else {
                Ok(LaunchAttempt::Done(None))
            };
        }
        if !Arc::ptr_eq(&spec, &entry.spec) {
            return Ok(LaunchAttempt::SpecChanged);
        }
        drop(spec);
        let Some(entry) = state.entries.get_mut(session) else {
            return Ok(LaunchAttempt::Done(None));
        };
        let omp = match prepared {
            Prepared::Omp(omp) => omp,
            Prepared::SavedChoiceUnavailable(why) => {
                let reason = format!("saved model choice unavailable: {why}");
                let error = Error::refused(format!("rpc {session}: {reason}"));
                if !matches!(mode, Mode::Start(_)) {
                    entry.block_saved_choice(reason);
                    drop(state);
                    self.changed();
                }
                return Err(error);
            }
        };
        if let Mode::Start(spec) = mode {
            entry.spec = Arc::new(spec.clone());
            if let Some(label) = &spec.label {
                entry.label.clone_from(label);
            }
            entry.gave_up = None;
            entry.attempts = 0;
            self.persist(&state);
        }
        // The home `move_session` leaves alone: a session moved into a worktree since removed starts there instead.
        let home = state.known.get(session).map(|(cwd, _)| cwd.clone());
        let Some(entry) = state.entries.get_mut(session) else {
            return Ok(LaunchAttempt::Done(None));
        };
        // A start of any kind ends a hibernation, or the end of one still trimming (which then marks nothing); a wake
        // marks its own end once the start returns.
        if matches!(entry.nap, Nap::Asleep | Nap::Stopping) {
            entry.nap = Nap::Awake;
        }
        let respecced = self.refresh_access(entry, session, mode)?;
        let resume = self.resumable(entry, session);
        let cwd = self.launch_cwd(entry, session, home)?;
        // No child, so no exit to back off from: back off here, or `tick` retries at once.
        let omp = match omp {
            Ok(launch) => launch,
            Err(e) => {
                self.fail(entry, session, &format!("omp's setup: {e}"));
                return Err(Error::refused(format!("rpc {session}: omp's setup: {e}")));
            }
        };
        let argv = child_argv(&omp.argv, &entry.spec, resume.as_deref());
        let launch = self.compose_launch(entry, session, omp, &argv, &cwd)?;
        let spawned = self.spawn_launch(entry, session, &launch)?;
        let child_id = self.next_id();
        let ids = ChildIds {
            entry_id: entry.id,
            child_id,
            pid: spawned.pid,
        };
        let (io, ready) = self.register_child(entry, session, ids, argv, spawned);
        if respecced {
            self.persist(&state);
        }
        drop(state);
        self.changed();
        self.wire(session, ids, io);
        Ok(LaunchAttempt::Done(Some(Launched {
            session: session.to_owned(),
            entry_id: ids.entry_id,
            child_id,
            resume,
            ready,
        })))
    }

    /// Refuse a manual start when another child is running or the supervisor is closing. Automatic
    /// launches skip entries that no longer belong to that attempt.
    fn launchable<'s>(
        state: &'s State,
        session: &str,
        mode: Mode<'_>,
    ) -> Result<Option<&'s Entry>, Error> {
        let automatic = !matches!(mode, Mode::Start(_));
        if state.closing {
            return if automatic {
                Ok(None)
            } else {
                Err(Error::refused(format!(
                    "rpc {session}: overlordd is stopping its sessions to restart"
                )))
            };
        }
        let Some(entry) = state.entries.get(session) else {
            return if automatic {
                Ok(None)
            } else {
                Err(Error::refused(format!("rpc {session} is not running")))
            };
        };
        if let Some(child) = &entry.child {
            return if automatic {
                Ok(None)
            } else {
                Err(Error::refused(format!(
                    "rpc {session} is still {} (pid {})",
                    if entry.ready { "running" } else { "starting" },
                    child.pid
                )))
            };
        }
        if automatic
            && (entry.ephemeral() || matches!(entry.gave_up, Some(RestartFailure::SavedChoice(_))))
        {
            return Ok(None);
        }
        let due = match mode {
            Mode::Start(_) => true,
            Mode::Resume => {
                entry.nap == Nap::Awake
                    && entry.resumable()
                    && entry.gave_up.is_none()
                    && entry.next_start_at.is_infinite()
            }
            Mode::Wake(id) => entry.id == id && entry.nap == Nap::Waking,
            Mode::Tick(now) => entry.restart_due(now),
        };
        Ok(due.then_some(entry))
    }

    /// A start on the stored spec (a resume, a restart after an exit) gets the access the settings give now; a
    /// `start` brought its own, built for it a moment ago. True when the spec's access changed, so the store is
    /// rewritten.
    fn refresh_access(
        &self,
        entry: &mut Entry,
        session: &str,
        mode: Mode<'_>,
    ) -> Result<bool, Error> {
        if matches!(mode, Mode::Start(_)) {
            return Ok(false);
        }
        let Some(access) = &self.0.opts.access else {
            return Ok(false);
        };
        match access(&entry.spec.env) {
            Ok(Some(config)) if config != entry.spec.config => {
                Arc::make_mut(&mut entry.spec).config = config;
                Ok(true)
            }
            Ok(_) => Ok(false),
            Err(e) => {
                self.fail(entry, session, &format!("its access overlay: {e}"));
                Err(Error::refused(format!(
                    "rpc {session}: its access overlay: {e}"
                )))
            }
        }
    }

    /// The session the child resumes, if any. A recorded session is the live identity after the first handshake; the
    /// spec is the fallback before one. The agent writes a session file only with its first answer, and `--resume` of
    /// a path with no file behind it exits 1 on every restart: a session that never answered starts a fresh session
    /// instead.
    fn resumable(&self, entry: &mut Entry, session: &str) -> Option<String> {
        let recorded = entry
            .session_file
            .clone()
            .or_else(|| entry.spec.restore.clone());
        let resume = recorded
            .clone()
            .filter(|r| !r.starts_with('/') || Path::new(r).exists());
        if let (None, Some(recorded)) = (&resume, &recorded) {
            self.log(&format!(
                "rpc: {session}: {recorded} was never written; starting a fresh session"
            ));
            entry.session_file = None;
        }
        resume
    }

    /// The directory the child starts in: the spec's, or its `home` when the spec's is gone (the spec then follows).
    fn launch_cwd(
        &self,
        entry: &mut Entry,
        session: &str,
        home: Option<String>,
    ) -> Result<String, Error> {
        let Some(cwd) = entry.spec.cwd.clone() else {
            return Err(Error::refused(format!(
                "rpc {session}: no home: openHome first"
            )));
        };
        if !Path::new(&cwd).is_dir()
            && let Some(home) = home.filter(|h| Path::new(h).is_dir())
        {
            self.log(&format!(
                "rpc: {session}: {cwd} is gone; starting in its home {home}"
            ));
            Arc::make_mut(&mut entry.spec).cwd = Some(home.clone());
            return Ok(home);
        }
        Ok(cwd)
    }

    /// The child's launch: omp's and the spec's environment, then its private temp directory. A failure backs the
    /// entry off.
    fn compose_launch<'a>(
        &self,
        entry: &mut Entry,
        session: &str,
        omp: &OmpLaunch,
        argv: &'a [String],
        cwd: &'a str,
    ) -> Result<Launch<'a>, Error> {
        let mut launch = Launch::compose(argv, &self.0.opts.env, &entry.spec.env, omp, cwd);
        if entry.ephemeral() {
            for name in SPINOFF_WITHOUT {
                launch.env.remove(name);
            }
        }
        if let Some(root) = &self.0.opts.tmp_root {
            match super::tmpdir::session_tmpdir(root, session) {
                Ok(dir) => {
                    let dir = dir.to_string_lossy();
                    for name in super::tmpdir::TMP_VARS {
                        launch.env.insert(name.to_owned(), dir.clone().into_owned());
                    }
                }
                Err(e) => {
                    let why = format!("its temp directory under {}: {e}", root.display());
                    self.fail(entry, session, &why);
                    return Err(Error::refused(format!("rpc {session}: {why}")));
                }
            }
        }
        Ok(launch)
    }

    /// Spawn `launch`; a failure backs the entry off.
    fn spawn_launch(
        &self,
        entry: &mut Entry,
        session: &str,
        launch: &Launch<'_>,
    ) -> Result<Spawned, Error> {
        self.0.opts.processes.spawn(launch).map_err(|e| {
            let why = format!(
                "omp could not start ({}): {e}",
                launch.argv.first().map_or("", String::as_str)
            );
            self.fail(entry, session, &why);
            Error::refused(format!("rpc {session}: {why}"))
        })
    }

    /// Point the entry at its new child (run with `argv`): not ready, on v1 and offering nothing until its own `ready`
    /// frame says otherwise, the calls and watchers of the child it replaces dropped. Returns the child's ends for
    /// [`Supervisor::wire`] and the receiver its `ready` frame answers.
    fn register_child(
        &self,
        entry: &mut Entry,
        session: &str,
        ids: ChildIds,
        argv: Vec<String>,
        spawned: Spawned,
    ) -> (ChildIo, oneshot::Receiver<Result<(), Error>>) {
        let Spawned {
            pid,
            stdin,
            stdout,
            stderr,
            exit: process,
        } = spawned;
        let (lines, queued) = mpsc::unbounded_channel();
        let (exited_tx, exited) = watch::channel(false);
        let exit_proved = Arc::new(AtomicBool::new(false));
        let (term, terms) = mpsc::channel(1);
        let (ready_tx, ready) = oneshot::channel();
        let stderr_ring = Arc::new(Mutex::new(VecDeque::new()));
        entry.child = Some(ChildRef {
            child_id: ids.child_id,
            pid,
            reaped: false,
            protocol_interrupted: false,
            stdin: lines,
            exited,
            exit_proved: Arc::clone(&exit_proved),
            term,
            owner_review: None,
        });
        entry.pid = Some(pid);
        entry.argv = argv;
        entry.ready = false;
        entry.start_error = None;
        entry.calls.clear();
        entry.offered = None;
        entry.protocol = Protocol::V1;
        entry.ready_waiter = Some(ready_tx);
        entry.last_stderr = Arc::clone(&stderr_ring);
        // A relaunch over a running child: its watchers watched the child this one replaces.
        self.reset_watchers(entry, session, "the session's agent was relaunched");
        let io = ChildIo {
            process,
            stdin,
            queued,
            stdout,
            stderr,
            stderr_ring,
            exited: exited_tx,
            exit_proved,
            terms,
        };
        (io, ready)
    }

    /// The child's four tasks: its stdin writer, its stdout frames, its stderr ring, and its exit.
    fn wire(&self, session: &str, ids: ChildIds, io: ChildIo) {
        let ChildIo {
            process,
            stdin,
            queued,
            stdout,
            stderr,
            stderr_ring,
            exited,
            exit_proved,
            terms,
        } = io;
        let log = Arc::clone(&self.0.opts.log);
        tokio::spawn(pump_stdin(
            self.clone(),
            session.to_owned(),
            ids,
            stdin,
            queued,
        ));
        let reader = tokio::spawn(self.clone().read_frames(session.to_owned(), ids, stdout));
        tokio::spawn(collect_stderr(session.to_owned(), stderr, stderr_ring, log));
        tokio::spawn(self.clone().await_exit(
            session.to_owned(),
            ids,
            process,
            reader,
            (exited, exit_proved),
            terms,
        ));
    }

    /// The child's stdout, line by line, decoded into frames until it ends or breaks the protocol.
    async fn read_frames(
        self,
        name: String,
        ids: ChildIds,
        stdout: Box<dyn AsyncRead + Send + Unpin>,
    ) {
        let mut lines = LineReader::new(stdout, FRAME_MAX);
        // One decoder per child: protocol v2's chunked logical frames are reassembled here, and a violation ends
        // this stream (see [`Supervisor::stop_broken_stream`]).
        let mut decoder = FrameDecoder::default();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) if line.is_empty() => {}
                Ok(Some(line)) => {
                    let protocol = self.protocol_of(&name, ids.entry_id);
                    match decoder.push(&line, protocol) {
                        Ok(Some(frame)) => self.on_frame(&name, ids, frame),
                        Ok(None) => {}
                        Err(e) => {
                            self.stop_broken_stream(&name, ids, &e);
                            break;
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    self.log(&format!("rpc: {name} stdout: {e}"));
                    break;
                }
            }
        }
    }

    /// Wait for the child to end, let `reader` drain what it wrote before, then settle the entry.
    async fn await_exit(
        self,
        name: String,
        ids: ChildIds,
        mut process: Exit,
        reader: tokio::task::JoinHandle<()>,
        (exited, exit_proved): (watch::Sender<bool>, Arc<AtomicBool>),
        mut terms: mpsc::Receiver<ReassignTerm>,
    ) {
        let ChildIds {
            entry_id,
            child_id,
            pid,
        } = ids;
        // Only this task can spend a reassign TERM request. Once the owned wait completes (or
        // this task is dropped), no request is polled again, even before `reaped` is published.
        let status = loop {
            let request = tokio::select! {
                biased;
                status = &mut process => break status,
                request = terms.recv() => request,
            };
            let Some(request) = request else {
                break process.await;
            };
            self.accept_reassign_term(&name, ids, request);
        };
        drop(terms);
        // Its pid is free for another process from now on: never signalled again.
        self.reaped(&name, entry_id, child_id);
        // What the child wrote before it ended (the answer to a request, its last events) is handled first.
        let _ = tokio::time::timeout(STDOUT_DRAIN, reader).await;
        self.exited(&name, entry_id, child_id, pid, &status);
        // After the state update: `stop()` returning means the entry is gone.
        exit_proved.store(status.is_ok(), Ordering::Release);
        let _ = exited.send(true);
        if let Some(on_exit) = &self.0.opts.on_exit {
            on_exit(&name);
        }
    }

    fn accept_reassign_term(&self, session: &str, ids: ChildIds, request: ReassignTerm) {
        let state = self.lock();
        let mut admission = lock(&request.admission);
        let sent = *admission == TermAdmission::Pending
            && self.0.opts.clock.monotonic() < request.deadline
            && state.entries.get(session).is_some_and(|entry| {
                entry.id == ids.entry_id
                    && !entry.main()
                    && entry
                        .child
                        .as_ref()
                        .is_some_and(|child| child.child_id == ids.child_id && !child.reaped)
            })
            && self.0.opts.processes.signal(ids.pid, Signal::TERM);
        *admission = if sent {
            TermAdmission::Sent
        } else {
            TermAdmission::Canceled
        };
        drop(admission);
        drop(state);
        let _ = request.answer.send(());
    }

    /// The child `child_id` was waited on: its pid may name another process from now on.
    fn reaped(&self, session: &str, entry_id: u64, child_id: u64) {
        let mut state = lock(&self.0.state);
        if let Some(child) = state
            .entries
            .get_mut(session)
            .filter(|e| e.id == entry_id)
            .and_then(|e| e.child.as_mut())
            .filter(|c| c.child_id == child_id)
        {
            child.reaped = true;
        }
    }

    /// Signal the session's child `child_id`, under the lock, unless it was reaped (its pid may be another process's).
    pub(super) fn signal_child(&self, session: &str, child_id: u64, sig: Signal) {
        let state = lock(&self.0.state);
        if let Some(child) = state
            .entries
            .get(session)
            .and_then(|e| e.child.as_ref())
            .filter(|c| c.child_id == child_id && !c.reaped)
        {
            self.0.opts.processes.signal(child.pid, sig);
        }
    }

    /// The ready frame, its state, and a resumed session's continue; a failure here kills this child only.
    pub(super) async fn handshake(&self, launched: Launched) -> Result<(), Error> {
        let Launched {
            session,
            entry_id,
            child_id,
            resume,
            ready,
        } = launched;
        let Err(e) = self
            .handshake_steps(&session, entry_id, child_id, ready, resume.as_deref())
            .await
        else {
            return Ok(());
        };
        let why = e.message().to_owned();
        {
            let mut state = lock(&self.0.state);
            if let Some(entry) = state.entries.get_mut(&session).filter(|e| e.id == entry_id)
                && let Some(child) = entry.child.as_ref().filter(|c| c.child_id == child_id)
            {
                let signal = if matches!(entry.gave_up, Some(RestartFailure::SavedChoice(_))) {
                    Signal::KILL
                } else {
                    entry.start_error = Some(why.clone());
                    Signal::TERM
                };
                if !child.reaped {
                    self.0.opts.processes.signal(child.pid, signal);
                }
            }
        }
        Err(Error::refused(format!("rpc {session}: {why}")))
    }

    async fn handshake_steps(
        &self,
        session: &str,
        entry_id: u64,
        child_id: u64,
        ready: oneshot::Receiver<Result<(), Error>>,
        resume: Option<&str>,
    ) -> Result<(), Error> {
        let sleep = self.0.opts.clock.sleep(READY_TIMEOUT);
        tokio::select! {
            got = ready => match got {
                Ok(result) => result?,
                Err(_) => return Err(Error::refused(format!("rpc {session} is not running"))),
            },
            () = sleep => {
                if let Some(entry) = lock(&self.0.state).entries.get_mut(session).filter(|e| e.id == entry_id) {
                    entry.ready_waiter = None;
                }
                return Err(Error::refused(format!(
                    "no ready frame in {}s",
                    READY_TIMEOUT.as_secs()
                )));
            }
        }
        self.negotiate(session, entry_id).await;
        let filter = json!({ "type": "set_event_filter", "events": QUIET_EVENTS });
        if let Err(e) = self
            .request_starting_child(session, entry_id, child_id, filter, COMMAND_TIMEOUT)
            .await
        {
            self.log(&format!("rpc: {session} set_event_filter: {e}"));
        }
        let state = self
            .request_starting_child(
                session,
                entry_id,
                child_id,
                json!({ "type": "get_state" }),
                COMMAND_TIMEOUT,
            )
            .await?;
        let session_file = str_of(&state, "sessionFile");
        let settled = state.get("isSettled").and_then(Value::as_bool);
        {
            let mut supervisor = self.lock();
            let Some(entry) = supervisor.entries.get_mut(session).filter(|entry| {
                entry.id == entry_id
                    && entry
                        .child
                        .as_ref()
                        .is_some_and(|child| child.child_id == child_id)
            }) else {
                return Err(Error::refused("its child changed while starting"));
            };
            if let Some(reason) = exact_state_error(&entry.spec, &state) {
                let error = Error::refused(reason.clone());
                entry.block_saved_choice(reason);
                return Err(error);
            }
            entry.session_file.clone_from(&session_file);
            entry.settled = settled;
        }
        // A resumed session reopens its transcript; the turn it was in does not continue by itself. The agent closes
        // that turn on load with its exited-mid-turn message, so the session reads settled: that message, or an
        // unsettled session, is what `resume` continues. Only then: on any other settled session that command starts
        // a turn of its own.
        let interrupted = settled == Some(false)
            || session_file
                .as_deref()
                .is_some_and(|s| exited_mid_turn(Path::new(s)));
        if resume.is_some() && interrupted {
            self.continue_cut_turn(session, entry_id, child_id).await;
        }
        {
            let mut state = lock(&self.0.state);
            let Some(entry) = state.entries.get_mut(session).filter(|entry| {
                entry.id == entry_id
                    && entry
                        .child
                        .as_ref()
                        .is_some_and(|child| child.child_id == child_id)
            }) else {
                return Err(Error::refused("its child changed while starting"));
            };
            entry.ready = true;
            entry.ready_at = Some(self.0.opts.clock.now());
            entry.idle_since = self.0.opts.clock.now();
            self.persist(&state);
        }
        self.changed();
        self.log(&format!("rpc: {session} ready"));
        // A diagnostic: a slow child must not hold the start's reply up to the command timeout.
        let sup = self.clone();
        let session = session.to_owned();
        super::spawn(async move { sup.log_extensions(&session, entry_id).await });
        Ok(())
    }

    /// Ask the child for protocol v2 when its `ready` frame offers it on this host's own terms, and record what was
    /// agreed; never fails a start. A child that offers nothing beyond v1, refuses the version, or answers something
    /// else keeps v1 behaviour exactly: its frames are read one line at a time, as before.
    async fn negotiate(&self, session: &str, entry_id: u64) {
        let offered = lock(&self.0.state)
            .entries
            .get(session)
            .filter(|e| e.id == entry_id)
            .and_then(|e| e.offered.clone());
        if !offered.is_some_and(|offered| offered.offers_v2()) {
            return;
        }
        // Recorded before the command is written, as omp's client does: the child flips its encoder right after it
        // writes the success line, so a chunk of the next answer may already be on the wire when this task wakes on
        // that answer.
        self.set_protocol(session, entry_id, Protocol::V2);
        let answer = self
            .request(
                session,
                Some(entry_id),
                negotiate_protocol(),
                COMMAND_TIMEOUT,
            )
            .await;
        if answer.as_ref().is_ok_and(negotiated_v2) {
            self.log(&format!("rpc: {session} protocol v2"));
            return;
        }
        let why = match &answer {
            Ok(data) => format!("it answered {data}"),
            Err(e) => e.message().to_owned(),
        };
        self.set_protocol(session, entry_id, Protocol::V1);
        self.log(&format!(
            "rpc: {session} offered protocol v2 but the negotiation failed ({why}); staying on v1"
        ));
    }

    /// The protocol agreed with the child of `entry_id`, for a later frame to be read on.
    fn set_protocol(&self, session: &str, entry_id: u64, protocol: Protocol) {
        let mut state = lock(&self.0.state);
        if let Some(entry) = state
            .entries
            .get_mut(session)
            .filter(|e| e.id == entry_id && e.child.is_some())
        {
            entry.protocol = protocol;
        }
    }

    /// The protocol agreed with the child of `entry_id`: v1 when there is no such child (a line of a child a relaunch
    /// replaced).
    fn protocol_of(&self, session: &str, entry_id: u64) -> Protocol {
        lock(&self.0.state)
            .entries
            .get(session)
            .filter(|e| e.id == entry_id)
            .map_or(Protocol::V1, |e| e.protocol)
    }

    /// A frame of the child `child_id` could not be read: log why and stop that child. A chunked stream that broke
    /// (a sequence interrupted, a mismatch, a frame past the reassembly ceiling) cannot be resynchronized, so reading
    /// on would hand the next command a frame from the middle of the last one; the entry is left to its restart path.
    fn stop_broken_stream(&self, session: &str, ids: ChildIds, e: &Error) {
        self.log(&format!(
            "rpc: {session} protocol violation ({e}); stopping the child"
        ));
        let mut state = lock(&self.0.state);
        if let Some(child) = state
            .entries
            .get_mut(session)
            .filter(|entry| entry.id == ids.entry_id)
            .and_then(|entry| entry.child.as_mut())
            .filter(|child| child.child_id == ids.child_id && !child.reaped)
        {
            // Publish the reason before an exit can observe it, but only keep it if TERM was sent.
            child.protocol_interrupted = true;
            if !self.0.opts.processes.signal(child.pid, Signal::TERM) {
                child.protocol_interrupted = false;
            }
        }
    }

    /// Log which Overlord extensions an omp child runs, from the status commands they register; never fails.
    async fn log_extensions(&self, session: &str, entry_id: u64) {
        let data = match self
            .request(
                session,
                Some(entry_id),
                json!({ "type": "get_available_commands" }),
                COMMAND_TIMEOUT,
            )
            .await
        {
            Ok(data) => data,
            Err(e) => {
                self.log(&format!("rpc: {session} extensions unknown: {e}"));
                return;
            }
        };
        let names: Vec<&str> =
            data.get("commands")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |commands| {
                    commands
                        .iter()
                        .filter(|c| c.get("source").and_then(Value::as_str) == Some("extension"))
                        .filter_map(|c| c.get("name").and_then(Value::as_str))
                        .collect()
                });
        let loaded: Vec<&str> = OVERLORD_EXTENSIONS
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| names.contains(name))
            .collect();
        if !loaded.is_empty() {
            self.log(&format!(
                "rpc: {session} extensions loaded: {}",
                loaded.join(", ")
            ));
        }
        for (name, cost) in OVERLORD_EXTENSIONS {
            if !names.contains(&name) {
                self.log(&format!("rpc: {session} extension MISSING {name} ({cost})"));
            }
        }
    }

    /// Enqueue on the child this handshake owns, not a replacement still checking its own model.
    async fn request_starting_child(
        &self,
        session: &str,
        entry_id: u64,
        child_id: u64,
        command: Value,
        timeout: Duration,
    ) -> Result<Value, Error> {
        let pending = {
            let mut state = self.lock();
            let entry = state
                .entries
                .get_mut(session)
                .filter(|entry| {
                    entry.id == entry_id
                        && entry
                            .child
                            .as_ref()
                            .is_some_and(|child| child.child_id == child_id)
                })
                .ok_or_else(|| Error::refused("its child changed while starting"))?;
            self.begin(entry, session, command, ReplyKind::Command)?
        };
        self.finish(session, pending, timeout).await
    }

    /// `resume` the turn a restart cut; when the agent has nothing to resume, prompt it on instead. Never fails.
    async fn continue_cut_turn(&self, session: &str, entry_id: u64, child_id: u64) {
        match self
            .request_starting_child(
                session,
                entry_id,
                child_id,
                json!({ "type": "resume" }),
                COMMAND_TIMEOUT,
            )
            .await
        {
            Ok(_) => {
                self.log(&format!("rpc: {session} resumed its interrupted turn"));
                return;
            }
            Err(e) if !e.message().contains(NOTHING_TO_RESUME) => {
                self.log(&format!("rpc: {session} resume: {e}"));
                return;
            }
            Err(_) => {}
        }
        let prompt = json!({ "type": "prompt", "message": CUT_TURN_PROMPT });
        match self
            .request_starting_child(session, entry_id, child_id, prompt, BRIEF_PROMPT_TIMEOUT)
            .await
        {
            Ok(_) => self.log(&format!(
                "rpc: {session} had nothing to resume; prompted its interrupted turn on"
            )),
            Err(e) => self.log(&format!("rpc: {session} continue prompt: {e}")),
        }
    }

    /// One logical frame of the child `ids.child_id` (pid `ids.pid`), which a relaunch may already have replaced: one
    /// line under v1, the frame [`FrameDecoder`] reassembled from its chunks under v2.
    fn on_frame(&self, session: &str, ids: ChildIds, frame: Map<String, Value>) {
        let ChildIds {
            entry_id,
            child_id,
            pid,
        } = ids;
        let Some(kind) = frame.get("type").and_then(Value::as_str) else {
            return;
        };
        // Reserved transport hint, never a watch event or evidence by itself.
        if kind == "owner_review_receipt" {
            self.review_wake(session, entry_id, child_id, &frame);
            return;
        }
        // What this frame makes due for the daemon's passes, published once the state lock is released.
        let mut published = None;
        let call = 'locked: {
            let mut state = lock(&self.0.state);
            let Some(entry) = state.entries.get_mut(session).filter(|e| e.id == entry_id) else {
                return;
            };
            let current = entry.child.as_ref().is_some_and(|c| c.child_id == child_id);
            if current {
                published = self.track_call(entry, kind, &frame);
            }
            if !typed(&frame) {
                // A session event whose fields the schema types otherwise (`message` is an object on message frames).
                self.relay(entry, session, pid, frame);
                break 'locked None;
            }
            match kind {
                "ready" => {
                    if current && entry.ready_waiter.is_some() {
                        ready_frame(entry, &frame);
                    }
                    None
                }
                "response" => {
                    response_frame(entry, session, current, &frame);
                    None
                }
                "prompt_result" => {
                    self.log_prompt_result(session, &frame);
                    self.relay(entry, session, pid, frame);
                    None
                }
                "notice" => {
                    self.log_notice(session, &frame);
                    self.relay(entry, session, pid, frame);
                    None
                }
                "extension_error" => {
                    self.log_extension_error(session, &frame);
                    None
                }
                "extension_ui_request" => self.dialog(entry, session, pid, &frame),
                _ => {
                    // A session event, `session_settled`, and the rest.
                    if kind == "session_settled" {
                        // The turn ended: its agent is idle, so the passes weighing an idle or a nudge clock run
                        // now instead of at the round's own wait; and its own idle time starts.
                        published = Some(DaemonEvent::TurnEnded);
                        entry.idle_since = self.0.opts.clock.now();
                    } else if kind == "agent_start" && current {
                        // A turn started: the gate ends the `undeclared-stop` card of a session working again.
                        published = Some(DaemonEvent::TurnStarted);
                    }
                    self.relay(entry, session, pid, frame);
                    None
                }
            }
        };
        if let Some(event) = published {
            self.published(event);
        }
        if let Some(call) = call {
            self.ask_sink(session, entry_id, pid, call);
        }
    }

    /// A tool call of the current child starting or ending, under the lock: the entry's calls in flight follow it.
    /// An ended call makes [`DaemonEvent::ToolResult`] due: the call is no longer in flight, so a stall clock weighing
    /// it stops now instead of at the round's own wait.
    fn track_call(
        &self,
        entry: &mut Entry,
        kind: &str,
        frame: &Map<String, Value>,
    ) -> Option<DaemonEvent> {
        let call = frame.get("toolCallId").and_then(Value::as_str)?;
        let tracked = match kind {
            "tool_execution_start" => entry.calls.insert(call.to_owned()),
            "tool_execution_end" => entry.calls.remove(call),
            _ => false,
        };
        if !tracked {
            return None;
        }
        self.changed();
        entry.idle_since = self.0.opts.clock.now();
        (kind == "tool_execution_end").then_some(DaemonEvent::ToolResult)
    }

    /// A `prompt_result` that did not complete is logged.
    fn log_prompt_result(&self, session: &str, frame: &Map<String, Value>) {
        let status = text_of(frame, "status");
        if status.as_deref() != Some("completed") {
            self.log(&format!(
                "rpc: {session} prompt {}: {}",
                status.unwrap_or_else(|| "?".to_owned()),
                text_of(frame, "error").unwrap_or_default()
            ));
        }
    }

    /// An error-level `notice` is logged.
    fn log_notice(&self, session: &str, frame: &Map<String, Value>) {
        if text_of(frame, "level").as_deref() == Some("error") {
            self.log(&format!(
                "rpc: {session} notice: {}",
                text_of(frame, "message").unwrap_or_default()
            ));
        }
    }

    fn log_extension_error(&self, session: &str, frame: &Map<String, Value>) {
        self.log(&format!(
            "rpc: {session} extension_error: {} on {}: {}",
            text_of(frame, "extensionPath").unwrap_or_else(|| "?".to_owned()),
            text_of(frame, "event").unwrap_or_else(|| "?".to_owned()),
            text_of(frame, "error").unwrap_or_default()
        ));
    }

    /// A child's dialog, under the lock: a form waits for the host through the ask sink (called once the lock is
    /// released), any other dialog gets its default at once. A dialog from a child a relaunch replaced is dropped:
    /// that child is going, and a reply would reach its successor.
    fn dialog(
        &self,
        entry: &mut Entry,
        session: &str,
        pid: u32,
        frame: &Map<String, Value>,
    ) -> Option<AskCall> {
        let text = |key: &str| frame.get(key).and_then(Value::as_str).map(str::to_owned);
        let id = text("id")?;
        if entry.pid != Some(pid) {
            return None;
        }
        let method = text("method");
        if method.as_deref() == Some("cancel") {
            let target = text("targetId")?;
            entry.forms.remove(&target);
            self.changed();
            return Some(AskCall::Withdrawn(target));
        }
        if method.as_deref() == Some("form")
            && let Some(html) = text("html")
            && self.0.opts.asks.is_some()
        {
            // Kept before the sink is called: an answer that comes before it returns finds the form and removes it.
            entry.forms.insert(id.clone());
            self.changed();
            return Some(AskCall::Raised { id, html });
        }
        let answered = method
            .as_deref()
            .is_some_and(|m| m == "form" || DEFAULTED_DIALOGS.contains(&m));
        if answered {
            // A presentation update (status, widget, title) is not: nothing to answer.
            self.cancel_dialog(entry, session, &id);
        }
        None
    }

    /// Cancel dialog `id`; a failure is logged.
    fn cancel_dialog(&self, entry: &Entry, session: &str, id: &str) {
        let line = json!({ "cancelled": true, "id": id, "type": "extension_ui_response" });
        if let Err(e) = Self::send(entry, session, &line) {
            self.log(&format!("rpc: {session} dialog {id}: {e}"));
        }
    }

    /// The ask sink's part of a dialog, outside the lock.
    fn ask_sink(&self, session: &str, entry_id: u64, pid: u32, call: AskCall) {
        let Some(asks) = self.0.opts.asks.clone() else {
            return;
        };
        let (id, html) = match call {
            AskCall::Withdrawn(target) => {
                asks.withdrawn(session, pid, &target);
                return;
            }
            AskCall::Raised { id, html } => (id, html),
        };
        let raised = asks.raised(&Ask {
            session: session.to_owned(),
            pid,
            request: id.clone(),
            html,
        });
        let mut state = lock(&self.0.state);
        let entry = state
            .entries
            .get_mut(session)
            .filter(|e| e.id == entry_id && e.pid == Some(pid));
        match raised {
            Ok(None) => {}
            Ok(Some(text)) => {
                self.log(&format!(
                    "rpc: {session} form {id} refused: cancelled, the child told to mail it"
                ));
                let line = json!({ "cancelled": true, "id": id, "type": "extension_ui_response" });
                let sent = match entry {
                    Some(entry) => {
                        entry.forms.remove(&id);
                        Self::send(entry, session, &line)
                    }
                    None => Err(Error::refused(format!("rpc {session} is not running"))),
                };
                drop(state);
                self.changed();
                match sent {
                    // Steered after the cancel, so the child's `ask` has returned when the text reaches it.
                    Ok(()) => {
                        let sup = self.clone();
                        let session = session.to_owned();
                        super::spawn(async move {
                            if let Err(e) = sup.steer(&session, &text, &[]).await {
                                sup.log(&format!("rpc: {session} refused form {id}: {e}"));
                            }
                        });
                    }
                    Err(e) => self.log(&format!("rpc: {session} refused form {id}: {e}")),
                }
            }
            Err(e) => {
                self.log(&format!("rpc: {session} form not kept, cancelled: {e}"));
                match entry {
                    Some(entry) => {
                        entry.forms.remove(&id);
                        self.cancel_dialog(entry, session, &id);
                        self.changed();
                    }
                    None => self.log(&format!(
                        "rpc: {session} dialog {id}: rpc {session} is not running"
                    )),
                }
            }
        }
    }

    /// The child `child_id` exited: its requests fail, its watchers are reset, its forms are gone, and the entry is
    /// dropped (a stop, an external SIGTERM, nothing to start on), kept for hibernation, or backed off for `tick` to
    /// restart.
    fn exited(
        &self,
        session: &str,
        entry_id: u64,
        child_id: u64,
        pid: u32,
        status: &std::io::Result<ExitStatus>,
    ) {
        if let Some(asks) = &self.0.opts.asks {
            asks.gone(Some((session, pid)));
        }
        let (how, sigterm) = ending(status);
        let mut state = lock(&self.0.state);
        let Some(entry) = state.entries.get_mut(session).filter(|e| {
            e.id == entry_id && e.child.as_ref().is_some_and(|c| c.child_id == child_id)
        }) else {
            // Someone else replaced this child (a relaunch); its exit is not the entry's.
            return;
        };
        let message = format!("rpc {session}: exited {how}");
        for (_, reply) in entry.pending.drain() {
            let _ = reply
                .tx
                .send(Err(reply.kind.after_enqueue_error(message.clone())));
        }
        if let Some(waiter) = entry.ready_waiter.take() {
            let _ = waiter.send(Err(Error::refused(message)));
        }
        let protocol_interrupted = entry
            .child
            .take()
            .is_some_and(|child| child.protocol_interrupted);
        entry.ready = false;
        entry.pid = None;
        entry.calls.clear();
        // A child that died while the sweep asked it is no hibernation: it backs off as any other.
        if entry.nap == Nap::Checking {
            entry.nap = Nap::Awake;
        }
        entry.offered = None;
        entry.protocol = Protocol::V1;
        self.reset_watchers(entry, session, &format!("the session's agent exited {how}"));
        entry.forms.clear();
        let stderr: Vec<String> = lock(&entry.last_stderr).iter().cloned().collect();
        if !stderr.is_empty() {
            self.log(&format!("rpc: {session} stderr: {}", stderr.join(" | ")));
        }
        let ephemeral = entry.ephemeral();
        let dropped = if entry.stopping {
            Some(format!("rpc: {session} stopped"))
        } else if ephemeral {
            Some(format!(
                "rpc: {session} spin-off exited {how}: not restarted"
            ))
        } else if entry.nap == Nap::Stopping {
            // Hibernating: kept, never restarted by a tick; the hibernation trims it and marks it, then logs.
            entry.next_start_at = f64::INFINITY;
            entry.settled = Some(true);
            None
        } else if matches!(entry.gave_up, Some(RestartFailure::SavedChoice(_))) {
            // The handshake found a different selection and stopped the child. Keep the requested
            // spec and the refusal; another automatic launch would do the same thing.
            None
        } else if let Some(start_error) = entry.start_error.clone() {
            self.fail(entry, session, &format!("start failed: {start_error}"));
            None
        } else if sigterm && !protocol_interrupted {
            // `set-model` SIGTERMs the pid itself and calls start again: restarting here would race that relaunch.
            Some(format!("rpc: {session} exited on SIGTERM: not restarted"))
        } else if entry.session_file.is_none()
            && entry.spec.restore.is_none()
            && entry.spec.append_system_prompt.is_empty()
        {
            Some(format!(
                "rpc: {session} not restarted: nothing to start it on"
            ))
        } else {
            self.fail(entry, session, &format!("exited {how}"));
            None
        };
        if let Some(line) = dropped {
            state.entries.remove(session);
            self.persist(&state);
            self.log(&line);
        }
        drop(state);
        self.changed();
        if ephemeral {
            self.purge_tmpdir(session);
        }
    }
}

/// Write each queued request line to the child's stdin, in order, until the queue closes or a write fails.
async fn pump_stdin(
    supervisor: Supervisor,
    name: String,
    ids: ChildIds,
    mut stdin: Box<dyn AsyncWrite + Send + Unpin>,
    mut queued: mpsc::UnboundedReceiver<StdinLine>,
) {
    while let Some(line) = queued.recv().await {
        if let Some(ReviewStart {
            request_id,
            run_id,
            expires_at_ms,
            dispatch,
        }) = line.review_start
            && (super::owner_review::remaining_before(
                supervisor.0.opts.clock.as_ref(),
                expires_at_ms,
            )
            .is_none()
                || dispatch.send(()).is_err())
        {
            supervisor.discard_review_start(
                &name,
                ids.entry_id,
                ids.child_id,
                &request_id,
                &run_id,
            );
            continue;
        }
        let written = async {
            stdin.write_all(line.text.as_bytes()).await?;
            stdin.flush().await
        };
        if let Err(e) = written.await {
            supervisor.log(&format!("rpc: {name} stdin: {e}"));
            break;
        }
    }
}

/// Keep the child's last [`STDERR_LINES`] stderr lines in `ring`, logging a load failure as it comes.
async fn collect_stderr(
    name: String,
    stderr: Box<dyn AsyncRead + Send + Unpin>,
    ring: Arc<Mutex<VecDeque<String>>>,
    log: LogFn,
) {
    let mut lines = LineReader::new(stderr, FRAME_MAX);
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains(LOAD_FAILURE) {
            log(&format!("rpc: {name} {trimmed}"));
        }
        let mut held = lock(&ring);
        held.push_back(line);
        if held.len() > STDERR_LINES {
            held.pop_front();
        }
    }
}

/// Verify the child resolved the same selection as the host's preflight before letting it continue a turn.
fn exact_state_error(spec: &SpawnSpec, state: &Value) -> Option<String> {
    if !spec.model_exact {
        return None;
    }
    let model = spec.model.as_deref().unwrap_or_default();
    let reported = state
        .pointer("/model/provider")
        .and_then(Value::as_str)
        .zip(state.pointer("/model/id").and_then(Value::as_str));
    let repr = overlord_core::json::repr;
    if reported.is_none() || reported != model.split_once('/') {
        let actual = reported.map_or_else(
            || "no model".to_owned(),
            |(provider, id)| repr(&format!("{provider}/{id}")),
        );
        return Some(format!(
            "saved model choice unavailable: OMP started on {actual} instead of {}",
            repr(model)
        ));
    }
    let configured = state.get("configuredThinkingLevel");
    if let Some(expected) = &spec.thinking
        && configured.and_then(Value::as_str) != Some(expected.as_str())
    {
        let actual = match configured {
            Some(Value::String(level)) => repr(level),
            Some(Value::Null) => "its default".to_owned(),
            _ => "unreported configured effort".to_owned(),
        };
        return Some(format!(
            "saved model choice unavailable: OMP started on {} with effort {actual} instead of {}",
            repr(model),
            repr(expected)
        ));
    }
    None
}

fn append_model_args(argv: &mut Vec<String>, spec: &SpawnSpec) {
    if let Some(model) = spec.model.as_ref().filter(|m| !m.is_empty()) {
        argv.extend(["--model".to_owned(), model.clone()]);
    }
    if let Some(thinking) = &spec.thinking {
        argv.extend(["--thinking".to_owned(), thinking.clone()]);
    }
}

/// The child's command line: `prefix` (omp with its overlay and extensions) in `rpc-ui` mode (a tool's `ask` reaches
/// the host as a form), its model, its one prompt file, and the session it resumes (`--resume`).
pub(super) fn child_argv(prefix: &[String], spec: &SpawnSpec, resume: Option<&str>) -> Vec<String> {
    if let Some(fork) = &spec.fork {
        return spinoff_argv(prefix, spec, fork);
    }
    let mut argv = prefix.to_vec();
    argv.extend(["--mode", "rpc-ui", "--no-ui"].map(str::to_owned));
    append_model_args(&mut argv, spec);
    for overlay in &spec.config {
        argv.extend(["--config".to_owned(), overlay.clone()]);
    }
    for dir in &spec.plugin_dirs {
        argv.extend(["--plugin-dir".to_owned(), dir.clone()]);
    }
    for file in &spec.append_system_prompt {
        argv.extend(["--append-system-prompt".to_owned(), file.clone()]);
    }
    if let Some(resume) = resume.filter(|r| !r.is_empty()) {
        argv.extend(["--resume".to_owned(), resume.to_owned()]);
    }
    argv
}

/// The tools a spin-off keeps: it reads and searches the repository, nothing else (no `web_search`: read plus the web
/// would be a way out for what it read).
pub const SPINOFF_TOOLS: &str = "read,grep,glob";
/// The one extension a spin-off keeps: the guard that refuses a read of the host's secret files. `--no-tools` would
/// drop it with the others.
const GUARD_EXTENSION: &str = "overlord-merge-guard.ts";
/// The variables that name a session to overlordd or open its API: a spin-off never has them, whoever's environment it
/// would inherit them from.
const SPINOFF_WITHOUT: [&str; 4] = [
    "OVERLORD_SESSION",
    "OVERLORD_KEY",
    "OVERLORD_TOKEN",
    "OVERLORD_URL",
];

/// A spin-off's command line: omp, its overlays and the guard extension alone from `prefix`, then the fork of
/// `fork.source` in its own session directory. Never `--resume`, never a plugin directory.
fn spinoff_argv(prefix: &[String], spec: &SpawnSpec, fork: &Fork) -> Vec<String> {
    let mut argv: Vec<String> = prefix.iter().take(1).cloned().collect();
    argv.push("--no-extensions".to_owned());
    let mut rest = prefix.iter().skip(1);
    while let Some(flag) = rest.next() {
        let Some(value) = rest.next() else { break };
        let kept = match flag.as_str() {
            "--config" => true,
            "-e" => value.ends_with(GUARD_EXTENSION),
            _ => false,
        };
        if kept {
            argv.extend([flag.clone(), value.clone()]);
        }
    }
    argv.extend(["--mode", "rpc-ui", "--no-ui"].map(str::to_owned));
    argv.extend(["--tools".to_owned(), SPINOFF_TOOLS.to_owned()]);
    argv.extend(["--fork".to_owned(), fork.source.clone()]);
    argv.extend(["--session-dir".to_owned(), fork.session_dir.clone()]);
    append_model_args(&mut argv, spec);
    for overlay in &spec.config {
        argv.extend(["--config".to_owned(), overlay.clone()]);
    }
    for file in &spec.append_system_prompt {
        argv.extend(["--append-system-prompt".to_owned(), file.clone()]);
    }
    argv
}

#[cfg(test)]
mod tests {
    use super::{ChildIds, ReviewStart, StdinLine, child_argv, pump_stdin};
    use crate::tests::rpc_support::{Fake, SESSION, T0, supervisor};
    use overlord_core::FakeClock;
    use overlord_node_proto::session::{Fork, SpawnSpec};
    use tokio::io::AsyncReadExt as _;

    #[tokio::test]
    async fn an_expired_or_cancelled_owner_review_is_not_written() -> std::io::Result<()> {
        let clock = FakeClock::new(T0);
        let fake = Fake::new();
        let (supervisor, _, _) = supervisor(&fake, &clock, |_| {});
        let (writer, mut reader) = tokio::io::duplex(128);
        let (tx, queue) = tokio::sync::mpsc::unbounded_channel();
        let (dispatch, dispatched) = tokio::sync::oneshot::channel();
        let line = StdinLine {
            text: "{\"type\":\"owner_review\"}\n".to_owned(),
            review_start: Some(ReviewStart {
                request_id: "request".to_owned(),
                run_id: "run".to_owned(),
                expires_at_ms: 1_800_000_001_000,
                dispatch,
            }),
        };
        assert!(tx.send(line).is_ok());
        let (dispatch, cancelled) = tokio::sync::oneshot::channel();
        drop(cancelled);
        assert!(
            tx.send(StdinLine {
                text: "{\"type\":\"owner_review\"}\n".to_owned(),
                review_start: Some(ReviewStart {
                    request_id: "cancelled-request".to_owned(),
                    run_id: "cancelled-run".to_owned(),
                    expires_at_ms: 1_800_000_002_000,
                    dispatch,
                }),
            })
            .is_ok()
        );
        assert!(
            tx.send(StdinLine {
                text: "{\"type\":\"get_state\"}\n".to_owned(),
                review_start: None,
            })
            .is_ok()
        );
        drop(tx);
        clock.advance(std::time::Duration::from_secs(1));
        let ids = ChildIds {
            entry_id: 1,
            child_id: 1,
            pid: 1,
        };
        pump_stdin(supervisor, SESSION.to_owned(), ids, Box::new(writer), queue).await;
        let mut written = String::new();
        reader.read_to_string(&mut written).await?;
        assert_eq!(written, "{\"type\":\"get_state\"}\n");
        assert!(dispatched.await.is_err());
        Ok(())
    }

    #[test]
    fn the_argv_runs_omp_with_exactly_one_prompt_file() {
        let mut spec = SpawnSpec::blank("Ann");
        spec.model = Some("p/m:high".to_owned());
        spec.append_system_prompt = vec!["/b/ann.md".to_owned()];
        assert_eq!(
            child_argv(
                &["/opt/omp", "--config", "/r/omp/config.yml", "-e", "/x/a.ts"].map(String::from),
                &spec,
                Some("/s.jsonl"),
            ),
            [
                "/opt/omp",
                "--config",
                "/r/omp/config.yml",
                "-e",
                "/x/a.ts",
                "--mode",
                "rpc-ui",
                "--no-ui",
                "--model",
                "p/m:high",
                "--append-system-prompt",
                "/b/ann.md",
                "--resume",
                "/s.jsonl",
            ]
        );
    }

    #[test]
    fn a_spinoff_keeps_only_the_guard_extension_and_forks_the_session_read_only() {
        let mut spec = SpawnSpec::blank("spinoff-a");
        spec.model = Some("p/m:high".to_owned());
        spec.thinking = Some("auto".to_owned());
        spec.append_system_prompt = vec!["/s/a/prompt.md".to_owned()];
        spec.config = vec!["/s/a/config.yml".to_owned()];
        spec.restore = Some("/never.jsonl".to_owned());
        spec.plugin_dirs = vec!["/dev/a".to_owned()];
        spec.fork = Some(Fork {
            source: "/main.jsonl".to_owned(),
            session_dir: "/s/a/sessions".to_owned(),
        });
        let prefix = [
            "/opt/omp",
            "--config",
            "/r/omp/config.yml",
            "-e",
            "/x/overlord-peers.ts",
            "-e",
            "/x/overlord-merge-guard.ts",
            "-e",
            "/x/overlord-processes.ts",
        ]
        .map(String::from);
        let argv = child_argv(&prefix, &spec, Some("/main.jsonl"));
        assert_eq!(
            argv,
            [
                "/opt/omp",
                "--no-extensions",
                "--config",
                "/r/omp/config.yml",
                "-e",
                "/x/overlord-merge-guard.ts",
                "--mode",
                "rpc-ui",
                "--no-ui",
                "--tools",
                "read,grep,glob",
                "--fork",
                "/main.jsonl",
                "--session-dir",
                "/s/a/sessions",
                "--model",
                "p/m:high",
                "--thinking",
                "auto",
                "--config",
                "/s/a/config.yml",
                "--append-system-prompt",
                "/s/a/prompt.md",
            ]
        );
        assert_eq!(argv.iter().filter(|a| *a == "-e").count(), 1);
        for banned in ["--no-tools", "--resume", "--plugin-dir", "web_search"] {
            assert!(!argv.iter().any(|a| a.contains(banned)), "{banned}");
        }
    }

    #[test]
    fn each_plugin_dir_is_one_plugin_dir_flag() {
        let mut spec = SpawnSpec::blank("Ann");
        spec.plugin_dirs = vec!["/dev/a".to_owned(), "/dev/b".to_owned()];
        assert_eq!(
            child_argv(&["omp".to_owned()], &spec, None),
            [
                "omp",
                "--mode",
                "rpc-ui",
                "--no-ui",
                "--plugin-dir",
                "/dev/a",
                "--plugin-dir",
                "/dev/b"
            ]
        );
    }
}
