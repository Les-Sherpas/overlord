//! One contained `omp --mode rpc-ui` child per session, spawned, handshaken, restarted, stopped, in overlordd.
//!
//! The entries live behind one `std::sync::Mutex`, never held across an `.await`: a frame's side effects that call
//! out (the ask sink, a steer) run after it is released, and a request writes its line under the lock (so lines reach
//! the child in the order the state changed) and awaits its answer outside it. `child` is the process side (spawn,
//! frames, handshake, exit), [`store`] the file side (the store, orphans, the exited-mid-turn marker).
//!
//! The watch tail lingers [`WATCH_LINGER`] after its last watcher leaves; a child's
//! event filter always lets [`QUIET_EVENTS`] through, so the running tool calls are known ([`Supervisor::running_calls`],
//! [`Supervisor::wait_quiet`]); every wait reads the injected [`Clock`].
//!
//! Hibernation ([`SupervisorOptions::hibernate_after`]): a child idle that long (no turn, no form, no running tool call,
//! no request in flight, no watcher nor lingering tail) is stopped, its entry and session file kept, its build output
//! trimmed ([`crate::trim`]); the store marks it, so a boot leaves it stopped. Anything addressed to it later resumes it on its
//! session file first, one child for every concurrent use ([`Supervisor::awake`]); the main session never hibernates.

mod child;
mod hibernate;
mod lines;
mod owner_review;
pub mod process;
pub mod store;
pub mod tmpdir;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use overlord_core::{Clock, Env, Error};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot, watch};

use hibernate::{home_paths, own_homes, trim_off_lock};
use process::Processes;
use store::{StoredEntry, exited_mid_turn, orphan_alive, read_store, write_store};

use super::agent_commands::AgentCommand;
use super::backend::{
    AskSink, Backend, BoxFuture, ReassignChild, ReassignTarget, SecretCommand, WatchStream,
};
use super::frames::Protocol;
use super::owner_review::{ReviewSink, new_run_id};
use super::protocol::{Foreground, ReadyProtocol, StatusReply};
use super::watch::{EventTail, Queue, WatchCursor, WatchFrame};
use crate::daemon::events::{DaemonEvent, DaemonEvents};
use crate::locks::lock;
use crate::mesh::Irc;
use crate::session_files::session::SessionModel;
use crate::store::sessions::NoRecord;
use crate::trim::Descend;
use overlord_node_proto::session::{
    AskReply, ContextUsage, ImageContent, SessionStatus, SpawnSpec, StreamingBehavior,
};

/// How long a child gets to send its `ready` frame.
pub const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long one rpc command may take.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an agent gets to exit after SIGTERM before SIGKILL.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an agent gets to exit after SIGKILL.
pub const KILL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an orphan of a killed overlordd, or of the previous release's session host, gets after SIGTERM.
pub const ORPHAN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a prompt (or steer) may take to be accepted.
pub const BRIEF_PROMPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Seconds before the first restart attempt.
pub const RESTART_BASE: f64 = 1.0;
/// Seconds the restart delay doubles up to.
pub const RESTART_MAX: f64 = 60.0;
/// Seconds of uptime that reset the backoff.
pub const STABLE_SECONDS: f64 = 60.0;
/// How often a running child is held to its `sessions` row ([`Supervisor::stop_unrecorded`]): a row removed or retired
/// while its child runs is found within this, and one query per sweep is cheap beside the 250 ms tick.
pub const RECORD_SWEEP: Duration = Duration::from_secs(30);
/// Fast deaths in a row (each with no `STABLE_SECONDS` ready since the one before; a launch that never got ready is
/// one) after which a session is not restarted: after delays of 1, 2, 4, 8, 16, 32 and 60 s, about two minutes. Its
/// status says why (`SessionStatus::failed`) until a start (`session_restart`, `set-model`) clears it.
pub const RESTART_CAP: u32 = 8;
/// How long a child's event tail and full event stream outlive its last watcher (plan decision 1).
pub const WATCH_LINGER: Duration = Duration::from_secs(120);
/// How often the tick looks for children idle past [`SupervisorOptions::hibernate_after`]: a minute's precision is
/// plenty against a grace counted in minutes.
pub const IDLE_SWEEP: Duration = Duration::from_secs(30);
/// The longest a quiet-point restart waits for the running tool calls to end.
pub const QUIET_BOUND: Duration = Duration::from_mins(15);
/// The events every child forwards even unwatched: tool calls, settlement, and native review wake hints. A compaction
/// is not here: an unwatched child's `isCompacting` is read from `get_state`, which the status and the idle sweep both
/// call ([`Supervisor::status`], [`Supervisor::hibernate_idle`]), and its bounds hold the hibernation off it.
pub const QUIET_EVENTS: [&str; 4] = [
    "tool_execution_start",
    "tool_execution_end",
    "session_settled",
    "owner_review_receipt",
];
/// The prompt that continues a cut turn the agent will not resume; user-authored, so the session's next `resume` works.
pub const CUT_TURN_PROMPT: &str = "Your previous turn was cut by an overlord restart before it finished. Continue where you left off: check what the interrupted step did, then finish the work. A run_process that was running keeps running: call run_process again with the same command and cwd to get its result.";

/// Where the supervisor's log lines go (an `info` event each, unless a test collects them).
pub type LogFn = Arc<dyn Fn(&str) + Send + Sync>;

/// The `--config` access overlays a stored spawn environment's session gets now, rebuilt from the settings as they are
/// ([`crate::session_access::overlays_for_spawn`]); `None`: the stored overlays stand.
pub type AccessOverlays =
    Arc<dyn Fn(&BTreeMap<String, String>) -> Result<Option<Vec<String>>, Error> + Send + Sync>;

/// Why the session a spawn environment names (`OVERLORD_KEY`, `OVERLORD_SESSION`) must not run, from its `sessions`
/// row as it is now (`crate::store::sessions::no_record`); `None` while the row is live, and for an environment that
/// names no workspace session.
///
/// A store entry outlives its row: a standing spawn renames the row in place
/// (`crate::store::sessions::record_standing`), a user retires one, and a child resumed on such an entry has no
/// identity any verb answers (`crate::store::tokens::token_owner`). The environment, not the entry's name, is what is
/// asked, so the answer holds for a `start` whose spec names the row directly.
pub type SessionRecords =
    Arc<dyn Fn(&BTreeMap<String, String>) -> Result<Option<NoRecord>, Error> + Send + Sync>;

/// How a [`Supervisor`] runs its children.
pub struct SupervisorOptions {
    /// The environment every child starts from (its spec's `env` added).
    pub env: Env,
    /// What every wait and every `now` reads.
    pub clock: Arc<dyn Clock>,
    /// The file the entries are kept in: every change is written there, and `load_stored` + `resume` start them again
    /// after a restart. `None`: nothing is kept (the supervisor tests).
    pub store: Option<PathBuf>,
    /// Where the forms the children raise go; `None`: each is cancelled at once.
    pub asks: Option<Arc<dyn AskSink>>,
    /// The log line sink.
    pub log: LogFn,
    /// How a child is spawned and signalled.
    pub processes: Arc<dyn Processes>,
    /// How overlordd's notices reach a child's agent over omp's IRC; `None`: by prompt only.
    pub irc: Option<Arc<dyn Irc>>,
    /// Test seam: called at the end of an exit, after the entry's next state is decided.
    pub on_exit: Option<LogFn>,
    /// Rebuilds a child's access overlays at each start the supervisor makes on a stored spec (overlordd's resume, a
    /// restart after an exit): the stored spec names the files of its first launch, and the settings may have changed
    /// since. `None`: the stored overlays stand (the supervisor tests).
    pub access: Option<AccessOverlays>,
    /// The root of the sessions' private temp directories ([`tmpdir`]): each child gets its own as `TMPDIR`, `TMP` and
    /// `TEMP`, removed when its session closes. `None`: children keep the supervisor's (the supervisor tests).
    pub tmp_root: Option<PathBuf>,
    /// Holds every child to its session's `sessions` row ([`SessionRecords`]): one without a live row is never started
    /// (a start is refused, a resume or a restart drops its entry) and one running is stopped within [`RECORD_SWEEP`].
    /// `None`: no row is read (a node, which keeps none; the supervisor tests).
    pub records: Option<SessionRecords>,
    /// `rpc.compact-timeout-seconds` (`overlordd.json`), resolved once here: how long a summarizing command may take.
    /// The supervisor holds no workspace of its own to read a stored setting from.
    pub compact_timeout: Duration,
    /// The daemon's event bus: a child's turn end and tool results are published here as they land, so the passes that
    /// weigh them run before their round's own wait ([`crate::daemon::events`]). `None`: nothing is published (the
    /// supervisor tests, and a node's own supervisor, whose boot loop reads no bus).
    pub events: Option<Arc<DaemonEvents>>,
    /// `rpc.hibernate-after-minutes` (`overlordd.json`), resolved once here: how long a child stays idle before it is
    /// hibernated (see the module's doc). `None`: never (the setting at 0, the supervisor tests).
    pub hibernate_after: Option<Duration>,
}

impl std::fmt::Debug for SupervisorOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SupervisorOptions")
            .field("clock", &self.clock)
            .field("store", &self.store)
            .field("asks", &self.asks)
            .field("irc", &self.irc)
            .field("events", &self.events.is_some())
            .field("hibernate_after", &self.hibernate_after)
            .finish_non_exhaustive()
    }
}

/// What [`Supervisor::wait_quiet`] found: how long it waited, and the tool calls still running at the bound
/// (`(session, toolCallId)`, empty when it reached a quiet point).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quiet {
    /// How long it waited, on the clock.
    pub waited: Duration,
    /// The calls still running at the bound, `(session, toolCallId)`; empty at a quiet point.
    pub cut: Vec<(String, String)>,
}

/// One contained `omp --mode rpc-ui` child per session. Clones share the children.
#[derive(Debug, Clone)]
pub struct Supervisor(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    opts: SupervisorOptions,
    /// The Overlord executable omp gets as [`crate::omp::OVERLORD_EXE_VAR`], resolved once here.
    overlord_exe: String,
    state: Mutex<State>,
    /// Bumped on every change of running calls, forms, entries or children: [`Supervisor::wait_quiet`] listens.
    changes: watch::Sender<u64>,
    /// Set once an upgrade's stop ([`Supervisor::quiesce`]) completed: overlordd's hosting waits on it for the restart.
    quiesced: watch::Sender<bool>,
    /// Set once the user asked overlordd to restart ([`Supervisor::request_restart`]): overlordd's `serve` stops on it.
    restart: watch::Sender<bool>,
    /// The last ordinary request id (`rpc-<n>`).
    requests: AtomicU64,
    review_sink: OnceLock<ReviewSink>,
    /// The last id given to an entry, a child, a tail or a watcher.
    ids: AtomicU64,
}

#[derive(Debug, Default)]
struct State {
    entries: BTreeMap<String, Entry>,
    /// Where each agent runs (cwd, label), kept after its entry is dropped (an external SIGTERM, an explicit
    /// stop): a verb that only knows the name (`overlord session set-model`) still gets the home the host remembers.
    known: BTreeMap<String, (String, String)>,
    /// Set by [`Supervisor::shutdown`]: no child starts any more, and the store keeps what it held for the next start.
    closing: bool,
    /// The clock time of the next [`Supervisor::stop_unrecorded`] sweep (0: the first tick sweeps).
    records_due_at: f64,
    /// The clock time of the next idle sweep ([`Supervisor::hibernate_idle`]; 0: the first tick sweeps).
    idle_due_at: f64,
    /// An idle sweep runs: the next tick starts none.
    sweeping: bool,
}

/// Where an entry stands in its hibernation (see the module's doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Nap {
    /// Not hibernating: its child runs or starts, or it backs off as any child does.
    #[default]
    Awake,
    /// The idle sweep chose it and asks its agent whether a turn runs: anything addressed to it cancels this.
    Checking,
    /// Its child is being stopped and its build output trimmed: a use waits for the end of it.
    Stopping,
    /// Hibernated: no child, its session file kept, marked in the store; the first use resumes it.
    Asleep,
    /// A use resumes it: every other use waits for that one child.
    Waking,
}

/// The child an entry runs.
#[derive(Debug)]
struct ChildRef {
    child_id: u64,
    pid: u32,
    /// True once its exit task waited on it: its pid may be another process's, so it is never signalled again.
    reaped: bool,
    /// The supervisor requested SIGTERM because this child's frame stream could not be decoded.
    protocol_interrupted: bool,
    /// Lines to its stdin, newline included.
    stdin: mpsc::UnboundedSender<StdinLine>,
    /// True after exit handling (legacy stop policy, even when waiting failed).
    exited: watch::Receiver<bool>,
    /// Separate positive proof for reassign, published before notifying `exited`.
    exit_proved: Arc<AtomicBool>,
    term: mpsc::Sender<ReassignTerm>,
    owner_review: Option<owner_review::Admission>,
}

#[derive(Debug)]
struct StdinLine {
    text: String,
    /// Only a review start expires while queued on the stdin writer.
    review_start: Option<ReviewStart>,
}

#[derive(Debug)]
struct ReviewStart {
    request_id: String,
    run_id: String,
    expires_at_ms: u64,
    /// Claims the right to write; a caller whose wait ends can still cancel a queued start.
    dispatch: oneshot::Sender<()>,
}

/// A request whose ownership, cancellation and OS signal result belong to one child's task.
#[derive(Debug)]
struct ReassignTerm {
    admission: Arc<Mutex<TermAdmission>>,
    answer: oneshot::Sender<()>,
    deadline: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TermAdmission {
    Pending,
    Sent,
    Canceled,
}

/// Timeout and dropping the requesting future both revoke an unaccepted signal request.
struct CancelTerm(Arc<Mutex<TermAdmission>>);

impl CancelTerm {
    fn cancel(&self) -> bool {
        let mut admission = lock(&self.0);
        if *admission == TermAdmission::Pending {
            *admission = TermAdmission::Canceled;
        }
        *admission == TermAdmission::Sent
    }
}

impl Drop for CancelTerm {
    fn drop(&mut self) {
        self.cancel();
    }
}

async fn confirmed_child_exit(
    exited: &mut watch::Receiver<bool>,
    exit_proved: &AtomicBool,
) -> bool {
    exited.wait_for(|handled| *handled).await.is_ok() && exit_proved.load(Ordering::Acquire)
}

#[cfg(test)]
#[tokio::test]
async fn reassign_closed_exit_watch_is_not_exit_proof() {
    let (sender, mut exit) = watch::channel(false);
    drop(sender);
    assert!(!confirmed_child_exit(&mut exit, &AtomicBool::new(false)).await);
}

/// One watcher of a child's events: it gets frames once its hello and replay are out (`live`).
#[derive(Debug)]
struct Watcher {
    id: u64,
    tx: mpsc::UnboundedSender<WatchFrame>,
    live: bool,
}

/// Which callers need to distinguish a provably unsent request from a lost acknowledgment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyKind {
    Command,
    PromptAck,
    ModelSwitch,
    OwnerReview(&'static str),
}

impl ReplyKind {
    fn after_enqueue_error(self, message: String) -> Error {
        match self {
            Self::Command => Error::refused(message),
            Self::PromptAck | Self::ModelSwitch | Self::OwnerReview(_) => {
                Error::Unanswered(message)
            }
        }
    }

    fn negative_reply_error(self, message: String) -> Error {
        match self {
            Self::Command | Self::ModelSwitch | Self::OwnerReview(_) => Error::refused(message),
            Self::PromptAck => Error::Unanswered(message),
        }
    }
}

#[derive(Debug)]
struct Reply {
    kind: ReplyKind,
    tx: oneshot::Sender<Result<Value, Error>>,
}

fn thinking_field(state: &Value) -> Option<&Value> {
    state
        .get("configuredThinkingLevel")
        .or_else(|| state.get("thinkingLevel"))
}

/// The child's configured selector, or its effective level when an older OMP omits the configured field.
pub(crate) fn configured_thinking(state: &Value) -> Option<&str> {
    thinking_field(state)
        .and_then(Value::as_str)
        .filter(|level| *level != "inherit")
}

pub(crate) fn state_selection(session: &str, state: &Value) -> Result<SessionModel, Error> {
    let invalid = |field| Error::internal(format!("rpc {session}: invalid {field} in get_state"));
    let provider = state
        .pointer("/model/provider")
        .and_then(Value::as_str)
        .filter(|part| !part.trim().is_empty() && !part.contains('/'))
        .ok_or_else(|| invalid("model provider"))?;
    let id = state
        .pointer("/model/id")
        .and_then(Value::as_str)
        .filter(|part| !part.trim().is_empty())
        .ok_or_else(|| invalid("model id"))?;
    let thinking = match thinking_field(state) {
        None | Some(Value::Null) => None,
        Some(Value::String(level)) if !level.trim().is_empty() => {
            (level != "inherit").then(|| level.to_owned())
        }
        Some(_) => return Err(invalid("thinking level")),
    };
    Ok(SessionModel {
        model: format!("{provider}/{id}"),
        thinking,
    })
}

#[cfg(test)]
mod selection_tests {
    use super::{Error, json, state_selection};

    #[test]
    fn current_null_does_not_inherit_the_legacy_effective_level() -> Result<(), Error> {
        let model = json!({ "provider": "p", "id": "routing/model:high" });
        let state = |effort| {
            json!({
                "model": model,
                "configuredThinkingLevel": effort,
                "thinkingLevel": "medium",
            })
        };
        let legacy = json!({ "model": model, "thinkingLevel": "medium" });
        let selection = state_selection("A", &state(json!(null)))?;
        assert_eq!(selection.model, "p/routing/model:high");
        assert_eq!(selection.thinking, None);
        assert_eq!(
            state_selection("A", &state(json!("opaque-effort")))?
                .thinking
                .as_deref(),
            Some("opaque-effort"),
        );
        assert_eq!(
            state_selection("A", &legacy)?.thinking.as_deref(),
            Some("medium"),
        );
        Ok(())
    }

    #[test]
    fn malformed_post_switch_state_does_not_confirm_a_selection() {
        for state in [
            json!({ "thinkingLevel": "high" }),
            json!({ "model": { "provider": "p", "id": "" } }),
            json!({
                "model": { "provider": "p", "id": "model" },
                "configuredThinkingLevel": false,
                "thinkingLevel": "high",
            }),
        ] {
            assert!(matches!(
                state_selection("A", &state),
                Err(Error::Internal(_))
            ));
        }
    }
}

/// One agent: what to start it on, and the child that runs it.
#[allow(
    clippy::struct_excessive_bools,
    reason = "an entry is a bag of independent facts"
)]
#[derive(Debug)]
struct Entry {
    /// This entry's identity: a new entry for the same session gets a new id, so a task holding an old entry's id (an
    /// exit, a watch) never acts on its successor.
    id: u64,
    /// An automatic launch retains this exact spec while it checks the picker without the state lock.
    spec: Arc<SpawnSpec>,
    label: String,
    child: Option<ChildRef>,
    pid: Option<u32>,
    argv: Vec<String>,
    ready: bool,
    ready_at: Option<f64>,
    /// The session file the current or last child wrote to (its `sessionFile`); a start resumes from it.
    session_file: Option<String>,
    settled: Option<bool>,
    context: Option<ContextUsage>,
    compacting: bool,
    /// The current child's `ready` frame carried `supportsComposerPredictions: true`.
    composer_predictions: bool,
    /// The protocol fields of the current child's `ready` frame: what it offers, before anything is negotiated on it.
    offered: Option<ReadyProtocol>,
    /// The RPC protocol agreed with the current child: v1 until its `ready` frame's offer is negotiated.
    protocol: Protocol,
    /// An explicit stop is under way: its child's exit drops the entry. Not hibernation ([`Nap::Stopping`]).
    stopping: bool,
    /// Why a start failed after its child was spawned; the child's exit backs it off as `start failed: <why>`.
    start_error: Option<String>,
    attempts: u32,
    /// Why the supervisor stopped restarting it; an explicit start clears it.
    gave_up: Option<RestartFailure>,
    /// Epoch seconds `tick` may start it again at.
    next_start_at: f64,
    /// A tick is already preparing or starting this entry's restart.
    restart_claimed: bool,
    pending: HashMap<String, Reply>,
    last_stderr: Arc<Mutex<VecDeque<String>>>,
    ready_waiter: Option<oneshot::Sender<Result<(), Error>>>,
    /// Request ids of the forms the current child raised and nobody answered or withdrew yet.
    forms: BTreeSet<String>,
    watchers: Vec<Watcher>,
    /// The current child's running turn while someone watches (or lingers); `None` otherwise.
    tail: Option<EventTail>,
    /// The id of the tail: a watch that opened on one tail never continues on the next.
    tail_id: u64,
    /// The generation of the pending linger: bumped to cancel it.
    linger: u64,
    /// The tool calls the current child runs (`toolCallId`).
    calls: BTreeSet<String>,
    /// Where it stands in its hibernation.
    nap: Nap,
    /// The clock time its child last became idle: ready, a turn or a tool call ended, a use, a watch ended.
    idle_since: f64,
}

impl Entry {
    /// The workspace's main session (`OVERLORD_MAIN=1`): never hibernated, its home never trimmed.
    fn main(&self) -> bool {
        self.spec.env.get("OVERLORD_MAIN").is_some_and(|m| m == "1")
    }

    /// A spin-off (a fork of another session's transcript): kept out of the store, never hibernated, never started
    /// again once it ended; its owner closes it.
    fn ephemeral(&self) -> bool {
        self.spec.fork.is_some()
    }

    /// Something to start it on again: a session file, a restore, or a brief.
    fn resumable(&self) -> bool {
        self.session_file.is_some()
            || self.spec.restore.is_some()
            || !self.spec.append_system_prompt.is_empty()
    }

    fn restart_due(&self, now: f64) -> bool {
        self.child.is_none() && self.nap == Nap::Awake && self.next_start_at <= now
    }

    fn block_saved_choice(&mut self, reason: String) {
        self.gave_up = Some(RestartFailure::SavedChoice(reason));
        self.next_start_at = f64::INFINITY;
        self.settled = None;
    }

    /// Its child runs ready with no form, tool call, compaction, request in flight or pending owner review;
    /// nobody watching nor a lingering tail; not the main session, and resumable. Whether a turn runs is the
    /// agent's to say. A compacting child is not idle: stopping it would cut the pass (and, for `remote`, leave the
    /// provider's own compaction half-applied).
    fn idle(&self) -> bool {
        self.child
            .as_ref()
            .is_some_and(|child| child.owner_review.is_none())
            && self.ready
            && !self.stopping
            && self.start_error.is_none()
            && !self.compacting
            && self.forms.is_empty()
            && self.calls.is_empty()
            && self.pending.is_empty()
            && self.watchers.is_empty()
            && self.tail.is_none()
            && !self.main()
            && !self.ephemeral()
            && self.resumable()
    }

    /// Hibernated or on its way in or out of it, with no child: its status reads as an idle running session
    /// unless its saved selection cannot run.
    fn dormant(&self) -> bool {
        self.child.is_none()
            && matches!(self.nap, Nap::Stopping | Nap::Asleep | Nap::Waking)
            && !matches!(self.gave_up, Some(RestartFailure::SavedChoice(_)))
    }
}

#[derive(Debug)]
enum RestartFailure {
    CrashLoop(String),
    SavedChoice(String),
}

impl RestartFailure {
    fn reason(&self) -> &str {
        match self {
            Self::CrashLoop(reason) | Self::SavedChoice(reason) => reason,
        }
    }
}

/// Keeps a restart single-flight even when the next tick arrives during preparation.
struct RestartClaim<'a> {
    sup: &'a Supervisor,
    session: &'a str,
    id: u64,
}

impl Drop for RestartClaim<'_> {
    fn drop(&mut self) {
        if let Some(entry) = self
            .sup
            .lock()
            .entries
            .get_mut(self.session)
            .filter(|entry| entry.id == self.id)
        {
            entry.restart_claimed = false;
        }
    }
}

/// What [`Supervisor::awake`] does with one look at an entry.
enum Wake {
    /// Nothing to resume.
    Ready,
    /// Another use or the hibernation itself is under way.
    Wait,
    /// This use resumes the entry it found.
    Start(u64),
    /// The saved choice cannot run; concurrent or background callers must not try it again.
    Refuse(String),
}

/// A request written to a child, its answer not yet in.
struct Pending {
    id: String,
    what: String,
    kind: ReplyKind,
    rx: oneshot::Receiver<Result<Value, Error>>,
}

/// How a launch treats an entry that already runs a child, or is not due.
#[derive(Debug, Clone, Copy)]
enum Mode<'a> {
    /// `start` on this spec: a running child is a refusal. The spec replaces the entry's, and the stored launch, only
    /// when overlordd is not closing and no child runs; a start refused for either leaves them as they were. A start
    /// that fails later (no home, omp's setup, the spawn) keeps the spec it recorded: a tick retries on it.
    Start(&'a SpawnSpec),
    /// Boot: relaunch an entry that still wants to resume.
    Resume,
    /// First use of an asleep session: resume the entry marked as waking by this use.
    Wake(u64),
    /// `tick` at that epoch second: a running child, or one not due yet, is left alone.
    Tick(f64),
}

/// Unwatches when its stream is dropped.
struct Unwatch {
    sup: Supervisor,
    session: String,
    entry: u64,
    watcher: u64,
}

impl Drop for Unwatch {
    fn drop(&mut self) {
        self.sup.unwatch(&self.session, self.entry, self.watcher);
    }
}

/// Run `future` on the current runtime; nothing when there is none (a drop after the runtime ended).
fn spawn(future: impl Future<Output = ()> + Send + 'static) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(future);
    }
}

/// The session's entry once its child finished its handshake; refused otherwise.
fn ready_entry<'a>(state: &'a State, session: &str) -> Result<&'a Entry, Error> {
    state
        .entries
        .get(session)
        .filter(|e| e.ready && e.child.is_some())
        .ok_or_else(|| Error::refused(format!("rpc {session} is not running")))
}

/// A response's `data` field as a string, when it is one.
fn str_of(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// `get_state`'s `queuedMessages` as the hello carries it; anything odd reads as an empty queue.
fn queue_of(value: Option<&Value>) -> Queue {
    let texts = |key: &str| -> Vec<String> {
        value
            .and_then(|q| q.get(key))
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    };
    Queue {
        steering: texts("steering"),
        follow_up: texts("followUp"),
    }
}

/// The prompt command `prompt` and `steer` send: images only when there are some.
fn prompt_command(
    text: &str,
    behavior: Option<StreamingBehavior>,
    images: &[ImageContent],
) -> Value {
    let mut command = Map::new();
    command.insert("type".to_owned(), Value::from("prompt"));
    command.insert("message".to_owned(), Value::from(text));
    if let Some(behavior) = behavior {
        command.insert(
            "streamingBehavior".to_owned(),
            Value::from(behavior.as_str()),
        );
    }
    if !images.is_empty() {
        command.insert(
            "images".to_owned(),
            Value::Array(images.iter().map(ImageContent::to_json).collect()),
        );
    }
    Value::Object(command)
}

/// The event filter a child runs on while nobody watches it.
fn quiet_filter() -> Value {
    json!({ "type": "set_event_filter", "events": QUIET_EVENTS })
}

impl Supervisor {
    /// A supervisor with no entry yet.
    pub fn new(options: SupervisorOptions) -> Supervisor {
        let (changes, _) = watch::channel(0);
        let overlord_exe = crate::omp::overlord_exe(&options.env);
        Supervisor(Arc::new(Shared {
            opts: options,
            overlord_exe,
            state: Mutex::new(State::default()),
            changes,
            quiesced: watch::Sender::new(false),
            restart: watch::Sender::new(false),
            requests: AtomicU64::new(0),
            review_sink: OnceLock::new(),
            ids: AtomicU64::new(0),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    fn log(&self, line: &str) {
        (self.0.opts.log)(line);
    }

    fn next_id(&self) -> u64 {
        self.0.ids.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    /// Wake [`Supervisor::wait_quiet`].
    fn changed(&self) {
        self.0.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Tell the daemon's passes what a child just reported (`daemon::events`); without a bus, nothing is published
    /// and every pass still runs on its round's own schedule.
    fn published(&self, event: DaemonEvent) {
        if let Some(events) = self.0.opts.events.as_ref() {
            events.publish(event);
        }
    }

    fn new_entry(&self, session: &str) -> Entry {
        Entry {
            id: self.next_id(),
            spec: Arc::new(SpawnSpec::blank(session)),
            label: String::new(),
            child: None,
            pid: None,
            argv: Vec::new(),
            ready: false,
            ready_at: None,
            session_file: None,
            settled: None,
            context: None,
            compacting: false,
            composer_predictions: false,
            offered: None,
            protocol: Protocol::V1,
            stopping: false,
            start_error: None,
            attempts: 0,
            gave_up: None,
            next_start_at: f64::INFINITY,
            restart_claimed: false,
            pending: HashMap::new(),
            last_stderr: Arc::new(Mutex::new(VecDeque::new())),
            ready_waiter: None,
            forms: BTreeSet::new(),
            watchers: Vec::new(),
            tail: None,
            tail_id: 0,
            linger: 0,
            calls: BTreeSet::new(),
            nap: Nap::Awake,
            idle_since: self.0.opts.clock.now(),
        }
    }

    /// Load every kept entry, before the socket is served: a child the previous host left running is stopped first
    /// (at most [`ORPHAN_TIMEOUT`] each, all at once), so one session never has two agent processes. Returns the
    /// sessions to [`Supervisor::resume`]: those with something to start on. A home whose session was never started
    /// stays a home, and a hibernated session stays hibernated, one log line each: its first use resumes it.
    ///
    /// An entry is kept only while it still names a live session ([`SupervisorOptions::records`]): one whose row is gone
    /// or retired is dropped, with a log line naming it, its session file and why, and never starts a child. Two entries
    /// naming one row ([`crate::bind::stored_identity`]) start one child between them: the first keeps the row's name,
    /// the second is dropped the same way. Both are the guard that closes the case the index cannot see
    /// ([`SINGLETON_PROFILES`]): a row the db no longer holds, beside a store entry that does.
    pub async fn load_stored(&self) -> Vec<String> {
        let Some(path) = self.0.opts.store.clone() else {
            return Vec::new();
        };
        let kept = read_store(&path, &self.0.opts.log);
        self.reap_tmpdirs(&kept.keys().cloned().collect());
        let mut reaps = tokio::task::JoinSet::new();
        for pid in kept.values().filter_map(|stored| stored.pid) {
            if orphan_alive(pid, self.0.opts.processes.as_ref()) {
                reaps.spawn(reap(
                    pid,
                    Arc::clone(&self.0.opts.processes),
                    Arc::clone(&self.0.opts.clock),
                ));
            }
        }
        while reaps.join_next().await.is_some() {}
        // The rows this load already keeps, so the second of two entries naming one row is dropped rather than resumed
        // beside the first: a `Tick` would start it eventually, refused only on the name. Read outside the state lock:
        // the predicate is a db query, and the lock is never held across a call out.
        let mut claimed: BTreeSet<(String, String)> = BTreeSet::new();
        let mut unrecorded: Vec<Unrecorded> = Vec::new();
        let mut resumed: BTreeMap<String, StoredEntry> = BTreeMap::new();
        for (session, stored) in kept {
            match self.dropped(&session, &stored, &mut claimed) {
                Load::Keep => {
                    resumed.insert(session, stored);
                }
                Load::Drop(why) => self.log(&format!(
                    "rpc: {session} is not resumed: {why} ({})",
                    stored.session.as_deref().unwrap_or("no session file")
                )),
                // Its row is gone or retired: the same drop, said in the one line the ticket asks for, naming the
                // workspace it was of and its session file. Logged after the lock, below.
                Load::Unrecorded(no) => unrecorded.push(Unrecorded {
                    session,
                    env: stored.spec.env,
                    file: stored.session,
                    no,
                }),
            }
        }
        let kept = resumed;
        let mut to_start = Vec::new();
        let mut asleep = Vec::new();
        let mut state = self.lock();
        for (session, stored) in kept {
            let mut entry = self.new_entry(&session);
            if let Some(cwd) = &stored.spec.cwd {
                state
                    .known
                    .insert(session.clone(), (cwd.clone(), stored.label.clone()));
            }
            entry.spec = Arc::new(stored.spec);
            entry.label = stored.label;
            entry.session_file = stored.session;
            if entry.resumable() {
                if stored.hibernated {
                    entry.nap = Nap::Asleep;
                    entry.settled = Some(true);
                    asleep.push(session.clone());
                } else {
                    to_start.push(session.clone());
                }
            }
            state.entries.insert(session, entry);
        }
        if !unrecorded.is_empty() {
            self.persist(&state);
        }
        drop(state);
        for session in asleep {
            self.log(&format!(
                "rpc: {session} stays hibernated: its first use resumes it"
            ));
        }
        for dropped in unrecorded {
            self.log(&unrecorded_line(
                &dropped.session,
                "not resumed",
                &dropped.env,
                dropped.file.as_deref(),
                dropped.no,
            ));
            self.purge_tmpdir(&dropped.session);
        }
        self.changed();
        to_start
    }

    /// Why `session`'s stored entry is not kept this load, or [`Load::Keep`] when it is. A db that cannot be read is a
    /// log line and a keep, never a session silently lost.
    ///
    /// The row `session` names is claimed here whatever the db answers, so one row starts at most one child: a first
    /// entry claims it and a second naming the same row is refused ([`Self::load_stored`]). That holds on the
    /// unreadable-db path too — a keep there is a keep of the row, not of a second child beside the first.
    fn dropped(
        &self,
        session: &str,
        stored: &StoredEntry,
        claimed: &mut BTreeSet<(String, String)>,
    ) -> Load {
        if stored.spec.fork.is_some() {
            return Load::Drop("a spin-off lives for one overlordd run".to_owned());
        }
        let Some(identity) = crate::bind::stored_identity(&stored.spec.env) else {
            // A home the host keeps before its first start names no session: nothing to resume, and not a ghost.
            return Load::Keep;
        };
        let claimed_now = claimed.insert((identity.workspace.clone(), identity.session.clone()));
        let unread = match &self.0.opts.records {
            Some(records) => match records(&stored.spec.env) {
                Ok(None) => None,
                Ok(Some(no)) => return Load::Unrecorded(no),
                Err(e) => Some(e),
            },
            None => None,
        };
        if !claimed_now {
            return Load::Drop(format!("its row is already loaded as {}", identity.session));
        }
        // Kept: only now is "resumed as stored" true of it.
        if let Some(e) = unread {
            self.log(&format!(
                "rpc: {session}: its row not read, resumed as stored: {e}"
            ));
        }
        Load::Keep
    }

    /// Why `session`'s child must not run ([`SupervisorOptions::records`]); `None` while its row is live, with no rows
    /// to read, and when the row cannot be read: that is a log line, and the child runs as it would have.
    fn no_record(&self, session: &str, env: &BTreeMap<String, String>) -> Option<NoRecord> {
        let records = self.0.opts.records.as_ref()?;
        match records(env) {
            Ok(found) => found,
            Err(e) => {
                self.log(&format!("rpc: {session}: its sessions row not read: {e}"));
                None
            }
        }
    }

    /// Drop a stopped entry only if it still has the spec whose session row no longer exists.
    fn drop_unrecorded(&self, session: &str, what: &str, id: u64, spec: &SpawnSpec) -> bool {
        let Some(no) = self.no_record(session, &spec.env) else {
            return false;
        };
        let mut file = None;
        let dropped = self.forget_if(session, |entry| {
            let same =
                entry.child.is_none() && entry.id == id && std::ptr::eq(entry.spec.as_ref(), spec);
            if same {
                file.clone_from(&entry.session_file);
            }
            same
        });
        if dropped {
            self.log(&unrecorded_line(
                session,
                what,
                &spec.env,
                file.as_deref(),
                no,
            ));
        }
        dropped
    }

    /// Every [`RECORD_SWEEP`], stop each running child whose `sessions` row is gone or retired: overlordd's own cleanup
    /// of a child no verb accepts any more, one log line each. The stops run on their own, so this tick's restarts do
    /// not wait for them; a child already stopping is left to its stop.
    fn stop_unrecorded(&self, now: f64) {
        if self.0.opts.records.is_none() {
            return;
        }
        let running: Vec<(String, BTreeMap<String, String>, Option<String>)> = {
            let mut state = self.lock();
            if state.closing || now < state.records_due_at {
                return;
            }
            state.records_due_at = now + RECORD_SWEEP.as_secs_f64();
            state
                .entries
                .iter()
                .filter(|(_, e)| e.child.is_some() && !e.stopping)
                .map(|(session, e)| (session.clone(), e.spec.env.clone(), e.session_file.clone()))
                .collect()
        };
        for (session, env, file) in running {
            let Some(no) = self.no_record(&session, &env) else {
                continue;
            };
            self.log(&unrecorded_line(
                &session,
                "stopped",
                &env,
                file.as_deref(),
                no,
            ));
            let sup = self.clone();
            spawn(async move {
                match sup.stop(&session).await {
                    Ok(None) => {}
                    Ok(Some(failure)) => sup.log(&format!("rpc: {failure}")),
                    Err(e) => sup.log(&format!("rpc: stop {session}: {e}")),
                }
            });
        }
    }

    /// Start the loaded sessions again on their sessions (`--resume`, then `resume` when the turn was unfinished). One
    /// a `start` already relaunched since the load is left alone; each child is spawned before this returns, its
    /// handshake runs on. Exact choices share one current picker snapshot.
    pub async fn resume(&self, sessions: &[String]) {
        let prepared = child::LaunchPreparation::default();
        for session in sessions {
            match self.prepare_launch(session, Mode::Resume, &prepared).await {
                Ok(None) => {}
                Ok(Some(launched)) => {
                    let sup = self.clone();
                    let session = session.clone();
                    spawn(async move {
                        if let Err(e) = sup.handshake(launched).await {
                            sup.log(&format!("rpc: {session} resume failed: {e}"));
                        }
                    });
                }
                Err(e) => self.log(&format!("rpc: {session} resume failed: {e}")),
            }
        }
    }

    /// Write every entry to the store: a failure is logged, the children run on regardless.
    fn persist(&self, state: &State) {
        let Some(path) = &self.0.opts.store else {
            return;
        };
        if state.closing {
            return;
        }
        let sessions: BTreeMap<String, StoredEntry> = state
            .entries
            .iter()
            .filter(|(_, e)| !e.ephemeral())
            .map(|(session, e)| {
                (
                    session.clone(),
                    StoredEntry {
                        label: e.label.clone(),
                        pid: e.pid,
                        session: e.session_file.clone(),
                        spec: e.spec.as_ref().clone(),
                        hibernated: e.nap == Nap::Asleep,
                    },
                )
            })
            .collect();
        if let Err(e) = write_store(path, &sessions) {
            self.log(&format!("rpc: {} not written: {e}", path.display()));
        }
    }

    /// Record where the agent will run; nothing starts until `start`.
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)] // a Backend op: async like the others
    pub async fn home(&self, session: &str, cwd: &str, label: &str) -> Result<(), Error> {
        let mut state = self.lock();
        if !state.entries.contains_key(session) {
            let entry = self.new_entry(session);
            state.entries.insert(session.to_owned(), entry);
        }
        if let Some(entry) = state.entries.get_mut(session) {
            let spec = Arc::make_mut(&mut entry.spec);
            spec.cwd = Some(cwd.to_owned());
            spec.label = Some(label.to_owned());
            label.clone_into(&mut entry.label);
        }
        state
            .known
            .insert(session.to_owned(), (cwd.to_owned(), label.to_owned()));
        self.persist(&state);
        Ok(())
    }

    /// session → label, for every known home, running or not.
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)] // a Backend op: async like the others
    pub async fn homes(&self) -> Result<BTreeMap<String, String>, Error> {
        Ok(self
            .lock()
            .entries
            .iter()
            .map(|(session, e)| (session.clone(), e.label.clone()))
            .collect())
    }

    /// session → running subagents, for every home whose child runs: its pid's count on omp's agent mesh, 0 for a
    /// child the mesh does not list yet (it publishes its state once started), `None` with no mesh or none reachable.
    pub async fn live_agents(&self) -> Result<BTreeMap<String, Option<usize>>, Error> {
        let live: Vec<(String, Option<u32>)> = self
            .lock()
            .entries
            .iter()
            .filter(|(_, e)| e.child.is_some())
            .map(|(session, e)| (session.clone(), e.pid))
            .collect();
        let mesh = match &self.0.opts.irc {
            Some(irc) => irc.subagents().await.ok(),
            None => None,
        };
        Ok(live
            .into_iter()
            .map(|(session, pid)| {
                let running = mesh
                    .as_ref()
                    .map(|m| pid.and_then(|p| m.get(&p).copied()).unwrap_or(0));
                (session, running)
            })
            .collect())
    }

    /// Relabel a home; the label a start by name falls back on too.
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)] // a Backend op: async like the others
    pub async fn rename(&self, session: &str, label: &str) -> Result<(), Error> {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(session) else {
            return Err(Error::refused(format!("rpc {session}: no such home")));
        };
        label.clone_into(&mut entry.label);
        Arc::make_mut(&mut entry.spec).label = Some(label.to_owned());
        if let Some(remembered) = state.known.get_mut(session) {
            label.clone_into(&mut remembered.1);
        }
        self.persist(&state);
        Ok(())
    }

    /// Spawn the session now, or refuse naming the handshake failure. A later `tick` retries a transient one.
    ///
    /// A session whose `sessions` row is gone or retired is refused before anything is recorded
    /// ([`SupervisorOptions::records`]): starting one would be the ghost the ticket closes, a child no verb accepts.
    pub async fn start(&self, spec: &SpawnSpec) -> Result<(), Error> {
        let session = spec.session.as_str();
        if let Some(no) = self.no_record(session, &spec.env) {
            return Err(Error::refused(format!(
                "rpc {session}: not started: {}",
                no.why()
            )));
        }
        let spec = {
            let mut state = self.lock();
            let remembered = state.known.get(session).cloned();
            let entry = state
                .entries
                .entry(session.to_owned())
                .or_insert_with(|| self.new_entry(session));
            let cwd = spec
                .cwd
                .clone()
                .or_else(|| entry.spec.cwd.clone())
                .or_else(|| remembered.as_ref().map(|(cwd, _)| cwd.clone()));
            let label = spec
                .label
                .clone()
                .or_else(|| entry.spec.label.clone())
                .or_else(|| remembered.as_ref().map(|(_, label)| label.clone()));
            SpawnSpec {
                cwd,
                label,
                ..spec.clone()
            }
        };
        self.spawn_child(session, Mode::Start(&spec)).await
    }

    /// SIGTERM the child and wait for its exit (SIGKILL after [`STOP_TIMEOUT`]); the entry is gone once this returns
    /// `None`, and so is its temp directory, and the build output in the homes that are its own alone is trimmed,
    /// but on overlordd's own stop, whose sessions resume: the session ends. `Some` names a child that outlived both. A
    /// stop followed by a start on the same session file is [`Supervisor::stop_for_relaunch`].
    pub async fn stop(&self, session: &str) -> Result<Option<String>, Error> {
        let homes = {
            let state = self.lock();
            state
                .entries
                .get(session)
                .filter(|e| !e.main())
                .map_or_else(Vec::new, |e| home_paths(&state, session, e))
        };
        let outlived = self.stop_child(session).await?;
        if outlived.is_none() {
            let roots: Vec<(PathBuf, Descend)> = {
                let state = self.lock();
                if state.closing || state.entries.contains_key(session) {
                    Vec::new()
                } else {
                    own_homes(&state, session, homes)
                }
            };
            if !roots.is_empty() {
                let trimmed = trim_off_lock(roots).await?;
                if !trimmed.is_empty() {
                    self.log(&format!(
                        "rpc: {session} closed: trimmed {}",
                        trimmed.summary()
                    ));
                }
            }
        }
        if outlived.is_none()
            && let Some(trash) = self.detach_tmpdir(session)
        {
            let purged = tokio::task::spawn_blocking(move || tmpdir::purge(&trash))
                .await
                .map_err(Error::internal)?;
            if let Err(e) = purged {
                self.log(&format!(
                    "rpc: {session}: its temp directory not removed: {e}"
                ));
            }
        }
        Ok(outlived)
    }

    /// [`Supervisor::stop`] for a relaunch on the same session file: the temp directory stays, so the conversation that
    /// resumes still finds the files it wrote there (the next start finds the directory again by its session's name).
    pub async fn stop_for_relaunch(&self, session: &str) -> Result<Option<String>, Error> {
        self.stop_child(session).await
    }

    async fn stop_child(&self, session: &str) -> Result<Option<String>, Error> {
        let (child_id, mut exited) = {
            let mut state = self.lock();
            let Some(entry) = state.entries.get_mut(session) else {
                return Ok(None);
            };
            match &entry.child {
                None => {
                    state.entries.remove(session);
                    self.persist(&state);
                    drop(state);
                    self.changed();
                    return Ok(None);
                }
                Some(child) => {
                    let found = (child.child_id, child.exited.clone());
                    entry.stopping = true;
                    found
                }
            }
        };
        self.signal_child(session, child_id, rustix::process::Signal::TERM);
        if self.wait_exit(&mut exited, STOP_TIMEOUT).await {
            return Ok(None);
        }
        self.signal_child(session, child_id, rustix::process::Signal::KILL);
        if self.wait_exit(&mut exited, KILL_TIMEOUT).await {
            return Ok(None);
        }
        Ok(Some(format!(
            "{session} did not exit within {}s after SIGTERM",
            STOP_TIMEOUT.as_secs()
        )))
    }

    /// Drop the session's entry whatever its child does: a child still running gets `SIGKILL`, and the entry leaves
    /// the store, so neither `resume` nor `tick` starts it again; its temp directory is removed. False when the
    /// supervisor holds no such entry.
    pub fn forget(&self, session: &str) -> bool {
        self.forget_if(session, |_| true)
    }

    fn forget_if(&self, session: &str, matches: impl FnOnce(&Entry) -> bool) -> bool {
        let mut state = self.lock();
        if !state.entries.get(session).is_some_and(matches) {
            return false;
        }
        let Some(entry) = state.entries.remove(session) else {
            return false;
        };
        if let Some(child) = entry.child.as_ref().filter(|c| !c.reaped) {
            self.0
                .opts
                .processes
                .signal(child.pid, rustix::process::Signal::KILL);
        }
        state.known.remove(session);
        self.persist(&state);
        drop(state);
        self.changed();
        self.purge_tmpdir(session);
        true
    }

    /// Remove the session's temp directory, whatever it held.
    fn purge_tmpdir(&self, session: &str) {
        if let Some(trash) = self.detach_tmpdir(session)
            && let Err(e) = tmpdir::purge(&trash)
        {
            self.log(&format!(
                "rpc: {session}: its temp directory not removed: {e}"
            ));
        }
    }

    /// Move the session's temp directory out of its reach, under the state lock so no start of it runs meanwhile; the
    /// caller purges what this returns. `None` while overlordd stops (its sessions resume on theirs), while the
    /// session has an entry again (a start since), or when it had no directory.
    fn detach_tmpdir(&self, session: &str) -> Option<PathBuf> {
        let root = self.0.opts.tmp_root.as_ref()?;
        let state = self.lock();
        if state.closing || state.entries.contains_key(session) {
            return None;
        }
        match tmpdir::detach(root, session) {
            Ok(trash) => trash,
            Err(e) => {
                self.log(&format!(
                    "rpc: {session}: its temp directory not removed: {e}"
                ));
                None
            }
        }
    }

    /// Remove the temp directories no kept session owns, left by a crash; each failure is a log line.
    fn reap_tmpdirs(&self, kept: &BTreeSet<String>) {
        let Some(root) = &self.0.opts.tmp_root else {
            return;
        };
        let now = std::time::UNIX_EPOCH + Duration::from_secs_f64(self.0.opts.clock.now().max(0.0));
        match tmpdir::reap_orphans(root, kept, now) {
            Ok(0) => {}
            Ok(n) => self.log(&format!("rpc: {n} orphaned temp directories removed")),
            Err(e) => self.log(&format!("rpc: orphaned temp directories not removed: {e}")),
        }
    }

    /// True once the child's exit was handled within `wait`, or its task is gone (legacy stop policy).
    async fn wait_exit(&self, exited: &mut watch::Receiver<bool>, wait: Duration) -> bool {
        let sleep = self.0.opts.clock.sleep(wait);
        tokio::select! {
            _ = exited.wait_for(|done| *done) => true,
            () = sleep => false,
        }
    }

    fn reassign_target(&self, session: &str) -> Result<ReassignTarget, Error> {
        let state = self.lock();
        let Some(entry) = state.entries.get(session) else {
            return Ok(ReassignTarget::NoChild);
        };
        let Some(child) = entry.child.as_ref() else {
            return Ok(ReassignTarget::NoChild);
        };
        if child.reaped {
            return Err(Error::refused(format!(
                "rpc {session}: cannot confirm a live local child for reassignment"
            )));
        }
        Ok(ReassignTarget::Local(ReassignChild {
            entry_id: entry.id,
            child_id: child.child_id,
        }))
    }

    async fn term_for_reassign(
        &self,
        session: &str,
        target: ReassignChild,
        timeout: Duration,
    ) -> Result<u32, Error> {
        let refused = || {
            Error::refused(format!(
                "rpc {session}: SIGTERM was not sent to the selected child"
            ))
        };
        let admission = CancelTerm(Arc::new(Mutex::new(TermAdmission::Pending)));
        let (answer, accepted) = oneshot::channel();
        let clock = &self.0.opts.clock;
        let deadline = clock.monotonic().saturating_add(timeout);
        let (pid, mut exited, exit_proved) = {
            let state = self.lock();
            let child = state
                .entries
                .get(session)
                .filter(|entry| entry.id == target.entry_id && !entry.main())
                .and_then(|entry| entry.child.as_ref())
                .filter(|child| child.child_id == target.child_id && !child.reaped)
                .ok_or_else(refused)?;
            child
                .term
                .try_send(ReassignTerm {
                    admission: Arc::clone(&admission.0),
                    answer,
                    deadline,
                })
                .map_err(|_| refused())?;
            (
                child.pid,
                child.exited.clone(),
                Arc::clone(&child.exit_proved),
            )
        };
        let proof = async {
            // Admission, not the one-shot (which can close on cancellation), says whether TERM was sent.
            let _ = accepted.await;
            if !admission.cancel() {
                return Err(refused());
            }
            Ok(confirmed_child_exit(&mut exited, &exit_proved).await)
        };
        let confirmed = tokio::select! {
            answer = proof => answer?,
            () = clock.sleep(deadline.saturating_sub(clock.monotonic())) => {
                if !admission.cancel() {
                    return Err(refused());
                }
                false
            }
        };
        if confirmed && clock.monotonic() < deadline {
            Ok(pid)
        } else {
            Err(Error::Unanswered(format!(
                "rpc {session}: SIGTERM was sent to child pid {pid}, but its exit was not confirmed (deadline {}s); it may still be running",
                timeout.as_secs_f64()
            )))
        }
    }

    #[cfg(test)]
    pub(crate) fn has_pending_reassign_term(&self, session: &str) -> bool {
        self.lock()
            .entries
            .get(session)
            .and_then(|entry| entry.child.as_ref())
            .is_some_and(|child| child.term.capacity() == 0)
    }

    /// The session's child as the host knows it; a ready child is asked its session first (a switch since is recorded
    /// and resets the watchers). A hibernated session is not woken: it reads as a settled running one with no pid, its
    /// session the file it resumes on, or failed if the saved choice could not run when woken.
    pub async fn status(&self, session: &str) -> Result<StatusReply, Error> {
        let asked = {
            let mut state = self.lock();
            let Some(entry) = state.entries.get_mut(session) else {
                return Ok(StatusReply {
                    known: false,
                    status: None,
                });
            };
            if entry.ready && entry.child.is_some() {
                Some((
                    entry.id,
                    self.begin(
                        entry,
                        session,
                        json!({ "type": "get_state" }),
                        ReplyKind::Command,
                    ),
                ))
            } else {
                None
            }
        };
        if let Some((id, pending)) = asked {
            let answer = match pending {
                Ok(pending) => self.finish(session, pending, COMMAND_TIMEOUT).await,
                Err(e) => Err(e),
            };
            match answer {
                Ok(data) => self.record_session(session, id, &data, true),
                Err(e) => self.log(&format!("rpc: {session} get_state: {e}")),
            }
        }
        let state = self.lock();
        let Some(entry) = state.entries.get(session) else {
            return Ok(StatusReply {
                known: false,
                status: None,
            });
        };
        let cwd = entry
            .spec
            .cwd
            .clone()
            .or_else(|| state.known.get(session).map(|(cwd, _)| cwd.clone()));
        let dormant = entry.dormant();
        Ok(StatusReply {
            known: true,
            status: Some(SessionStatus {
                running: entry.child.is_some() || dormant,
                ready: entry.ready || dormant,
                session: entry.session_file.clone(),
                settled: entry.settled,
                context: entry.context,
                compacting: entry.compacting,
                composer_predictions: entry.composer_predictions,
                pid: entry.pid,
                argv: entry.argv.clone(),
                asking: !entry.forms.is_empty(),
                cwd,
                failed: entry
                    .gave_up
                    .as_ref()
                    .map(|failure| failure.reason().to_owned()),
            }),
        })
    }

    /// A `get_state` answer: `settled` (when `with_settled`) and the session, whose change is persisted and resets
    /// every watcher.
    fn record_session(&self, session: &str, entry_id: u64, data: &Value, with_settled: bool) {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(session).filter(|e| e.id == entry_id) else {
            return;
        };
        if with_settled {
            entry.settled = data.get("isSettled").and_then(Value::as_bool);
            entry.context = ContextUsage::from_state(data);
            entry.compacting = data
                .get("isCompacting")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
        let session_file = str_of(data, "sessionFile");
        if session_file == entry.session_file {
            return;
        }
        entry.session_file = session_file;
        self.reset_watchers(entry, session, "the session file changed");
        self.persist(&state);
    }

    /// Submit a prompt (`behavior` optionally queues it in a running turn). Success is the child's matching RPC
    /// acknowledgment, not completion of the turn. After enqueue, missing or negative acknowledgments do not prove
    /// that the prompt did no work.
    pub async fn prompt(
        &self,
        session: &str,
        text: &str,
        behavior: Option<StreamingBehavior>,
        images: &[ImageContent],
    ) -> Result<(), Error> {
        let id = self.ready_awake(session, "a prompt").await.map_err(|e| {
            // A wake handshake can go unanswered, but this prompt was not sent.
            match e {
                Error::Unanswered(why) => Error::refused(why),
                other => other,
            }
        })?;
        let pending = self.begin_request(
            session,
            Some(id),
            prompt_command(text, behavior, images),
            ReplyKind::PromptAck,
        )?;
        self.finish(session, pending, BRIEF_PROMPT_TIMEOUT).await?;
        Ok(())
    }

    /// One of overlordd's notices: over omp's IRC to the child's pid when the supervisor has a mesh, else, and when IRC
    /// cannot carry it (logged), as a follow-up prompt to that same child.
    pub async fn notify(&self, session: &str, text: &str) -> Result<(), Error> {
        self.awake(session, "a notice").await?;
        let (child_id, pid) = {
            let state = self.lock();
            let child = ready_entry(&state, session)?
                .child
                .as_ref()
                .filter(|child| !child.reaped)
                .ok_or_else(|| Error::refused(format!("rpc {session} is not running")))?;
            (child.child_id, child.pid)
        };
        let irc_error = if let Some(irc) = &self.0.opts.irc {
            match irc.tell(pid, text).await {
                Ok(()) => return Ok(()),
                Err(e) => Some(e),
            }
        } else {
            None
        };
        let command = prompt_command(text, Some(StreamingBehavior::FollowUp), &[]);
        let pending = {
            // A crash restart keeps the entry id. Compare the child under the same lock that queues its stdin.
            let mut state = self.lock();
            let entry = state
                .entries
                .get_mut(session)
                .filter(|entry| {
                    entry.ready
                        && matches!(entry.nap, Nap::Awake | Nap::Checking)
                        && entry
                            .child
                            .as_ref()
                            .is_some_and(|child| child.child_id == child_id && !child.reaped)
                })
                .ok_or_else(|| {
                    Error::refused(format!(
                        "rpc {session}: the notice's child is no longer ready for a follow-up"
                    ))
                })?;
            let pending = self.begin(entry, session, command, ReplyKind::Command)?;
            entry.nap = Nap::Awake;
            entry.idle_since = self.0.opts.clock.now();
            pending
        };
        if let Some(e) = irc_error {
            self.log(&format!(
                "notice to {session} by prompt, not IRC: {}",
                e.message()
            ));
        }
        self.finish(session, pending, BRIEF_PROMPT_TIMEOUT).await?;
        Ok(())
    }

    /// Steer the agent: an idle child starts a turn on `text`, a busy one takes it at its next step boundary.
    pub async fn steer(
        &self,
        session: &str,
        text: &str,
        images: &[ImageContent],
    ) -> Result<(), Error> {
        let id = self.ready_awake(session, "a steer").await?;
        self.request(
            session,
            Some(id),
            prompt_command(text, Some(StreamingBehavior::Steer), images),
            BRIEF_PROMPT_TIMEOUT,
        )
        .await?;
        Ok(())
    }

    /// Abort the session's turn; a hibernated session runs none, so there is nothing to wake it for.
    pub async fn abort(&self, session: &str) -> Result<(), Error> {
        if self.lock().entries.get(session).is_some_and(Entry::dormant) {
            return Ok(());
        }
        let id = self.ready(session)?;
        self.request(
            session,
            Some(id),
            json!({ "type": "abort" }),
            COMMAND_TIMEOUT,
        )
        .await?;
        Ok(())
    }

    /// Answer a form the child raised; refused when the child that raised it (`pid`) is gone.
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)] // a Backend op: async like the others
    pub async fn answer(
        &self,
        session: &str,
        pid: u32,
        request: &str,
        reply: &AskReply,
    ) -> Result<(), Error> {
        let mut state = self.lock();
        let entry = state
            .entries
            .get_mut(session)
            .filter(|e| e.child.is_some() && e.pid == Some(pid))
            .ok_or_else(|| {
                Error::refused(format!(
                    "rpc {session}: the child that asked (pid {pid}) is gone"
                ))
            })?;
        let mut line = match reply.to_json() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        line.insert("id".to_owned(), Value::from(request));
        line.insert("type".to_owned(), Value::from("extension_ui_response"));
        Self::send(entry, session, &Value::Object(line))?;
        entry.forms.remove(request);
        drop(state);
        self.changed();
        Ok(())
    }

    /// Watch the agent events: one `hello`, the tail after `after` when it holds all that follows it (`resumed`),
    /// else all the tail holds, then each event as it comes, until a `reset`. A watcher the tail did not resume reads
    /// what it misses from the session file. The first watcher of a tail turns the agent's full event stream on; a
    /// tail lingering after its last watcher is continued as it is. Dropping the stream is the unwatch.
    pub async fn watch(
        &self,
        session: &str,
        after: Option<WatchCursor>,
    ) -> Result<WatchStream, Error> {
        self.awake(session, "a watch").await?;
        let (tx, rx) = mpsc::unbounded_channel();
        let watcher = self.next_id();
        let (entry_id, tail_id, first) = {
            let mut state = self.lock();
            let entry = state
                .entries
                .get_mut(session)
                .filter(|e| e.ready && e.child.is_some())
                .ok_or_else(|| Error::refused(format!("rpc {session} is not running")))?;
            let first = entry.tail.is_none();
            if first {
                // Before the filter request: whatever the agent sends once it lets events through lands in the tail.
                entry.tail = Some(EventTail::new(entry.pid.unwrap_or(0)));
                entry.tail_id = self.next_id();
            } else if entry.watchers.is_empty() {
                // A lingering tail: its linger is cancelled, its filter is still the full one.
                entry.linger = entry.linger.wrapping_add(1);
            }
            entry.watchers.push(Watcher {
                id: watcher,
                tx: tx.clone(),
                live: false,
            });
            (entry.id, entry.tail_id, first)
        };
        // From here on, dropping this future (or the stream it returns) is the unwatch.
        let guard = Unwatch {
            sup: self.clone(),
            session: session.to_owned(),
            entry: entry_id,
            watcher,
        };
        let filtered = if first {
            self.request(
                session,
                Some(entry_id),
                json!({ "type": "set_event_filter", "events": null, "messageUpdates": "delta" }),
                COMMAND_TIMEOUT,
            )
            .await
            .map(drop)
        } else {
            Ok(())
        };
        if let Err(e) = filtered {
            // A tail whose full stream never came on is not kept for whoever joins next: it goes at once, and every
            // watcher that joined it meanwhile with it.
            let mut state = self.lock();
            if let Some(entry) = state
                .entries
                .get_mut(session)
                .filter(|e| e.id == entry_id && e.tail_id == tail_id && e.tail.is_some())
            {
                let reason = format!("the session's event stream could not be turned on: {e}");
                self.reset_watchers(entry, session, &reason);
            }
            drop(state);
            return Err(e);
        }
        let state_data = self
            .request(
                session,
                Some(entry_id),
                json!({ "type": "get_state" }),
                COMMAND_TIMEOUT,
            )
            .await?;
        // The session the join reads is the one the agent runs now: a switch since the last status resets every watcher
        // (this one too), whose tail belongs to the old file.
        self.record_session(session, entry_id, &state_data, false);
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(session).filter(|e| e.id == entry_id) else {
            return Ok(WatchStream::new(rx, Box::new(guard)));
        };
        let live = entry.watchers.iter().any(|w| w.id == watcher);
        let tail = match &entry.tail {
            Some(tail) if entry.tail_id == tail_id && live => tail,
            // The reset already told this watcher why: its child or its session changed while the watch opened.
            _ => return Ok(WatchStream::new(rx, Box::new(guard))),
        };
        let pid = tail.pid();
        let resumed = after
            .filter(|a| a.pid == pid)
            .and_then(|a| tail.after(a.seq));
        let _ = tx.send(WatchFrame::Hello {
            pid,
            busy: state_data.get("isStreaming").and_then(Value::as_bool) == Some(true),
            queue: queue_of(state_data.get("queuedMessages")),
            session: entry.session_file.clone(),
            resumed: resumed.is_some(),
        });
        let replay = resumed.unwrap_or_else(|| tail.all());
        for frame in replay {
            let _ = tx.send(frame);
        }
        if let Some(w) = entry.watchers.iter_mut().find(|w| w.id == watcher) {
            w.live = true;
        }
        drop(state);
        Ok(WatchStream::new(rx, Box::new(guard)))
    }

    /// One watcher leaves.
    fn unwatch(&self, session: &str, entry_id: u64, watcher: u64) {
        let mut state = self.lock();
        if let Some(entry) = state.entries.get_mut(session).filter(|e| e.id == entry_id) {
            self.unwatch_locked(entry, session, watcher);
        }
    }

    /// One watcher leaves; the last one starts the linger.
    fn unwatch_locked(&self, entry: &mut Entry, session: &str, watcher: u64) {
        let before = entry.watchers.len();
        entry.watchers.retain(|w| w.id != watcher);
        if entry.watchers.len() < before && entry.watchers.is_empty() {
            self.linger(entry, session);
        }
    }

    /// The last watcher left: the tail and the full event stream stay [`WATCH_LINGER`] for one joining again, then
    /// the tail is dropped and the stream turned back to the quiet events. With no runtime left, at once and with no
    /// filter request.
    fn linger(&self, entry: &mut Entry, session: &str) {
        entry.linger = entry.linger.wrapping_add(1);
        let generation = entry.linger;
        let entry_id = entry.id;
        if tokio::runtime::Handle::try_current().is_err() {
            entry.tail = None;
            return;
        }
        let sup = self.clone();
        let session = session.to_owned();
        spawn(async move {
            sup.0.opts.clock.sleep(WATCH_LINGER).await;
            let mut state = sup.lock();
            let Some(entry) = state
                .entries
                .get_mut(&session)
                .filter(|e| e.id == entry_id && e.linger == generation && e.watchers.is_empty())
            else {
                return;
            };
            entry.tail = None;
            // Nobody watches any more: the session's idle time starts now.
            entry.idle_since = sup.0.opts.clock.now();
            if entry.child.is_some() && entry.ready {
                sup.quiet_filter(entry, &session);
            }
        });
    }

    /// Every watcher gets a `reset` and is dropped: what they watched (that child, that session) is gone. A child
    /// still running gets its event stream turned back to the quiet events at once.
    fn reset_watchers(&self, entry: &mut Entry, session: &str, reason: &str) {
        if entry.watchers.is_empty() && entry.tail.is_none() {
            return;
        }
        let watchers = std::mem::take(&mut entry.watchers);
        entry.tail = None;
        entry.linger = entry.linger.wrapping_add(1);
        entry.idle_since = self.0.opts.clock.now();
        if entry.child.is_some() && entry.ready {
            self.quiet_filter(entry, session);
        }
        for w in watchers {
            let _ = w.tx.send(WatchFrame::Reset {
                reason: reason.to_owned(),
            });
        }
    }

    /// Turn the child's event stream back to the quiet events: the line now, the answer awaited on its own.
    fn quiet_filter(&self, entry: &mut Entry, session: &str) {
        match self.begin(entry, session, quiet_filter(), ReplyKind::Command) {
            Ok(pending) => {
                let sup = self.clone();
                let session = session.to_owned();
                spawn(async move {
                    if let Err(e) = sup.finish(&session, pending, COMMAND_TIMEOUT).await {
                        sup.log(&format!("rpc: {session} set_event_filter off: {e}"));
                    }
                });
            }
            Err(e) => self.log(&format!("rpc: {session} set_event_filter off: {e}")),
        }
    }

    /// One event of the child `pid`, numbered into the tail and handed to the live watchers; none while unwatched.
    fn relay(&self, entry: &mut Entry, session: &str, pid: u32, event: Map<String, Value>) {
        let Some(tail) = entry.tail.as_mut() else {
            return;
        };
        if entry.pid != Some(pid) || tail.pid() != pid {
            return;
        }
        let frame = tail.push(event);
        let before = entry.watchers.len();
        // A watcher whose stream is gone leaves, as its unwatch would; one still opening, once its future is dropped.
        entry.watchers.retain(|w| {
            if w.live {
                w.tx.send(frame.clone()).is_ok()
            } else {
                !w.tx.is_closed()
            }
        });
        if entry.watchers.len() < before && entry.watchers.is_empty() {
            self.linger(entry, session);
        }
    }

    /// The session's entry id, when its child finished its handshake; refused otherwise.
    fn ready(&self, session: &str) -> Result<u64, Error> {
        ready_entry(&self.lock(), session).map(|e| e.id)
    }

    /// The child's `get_state` answer.
    async fn get_state(&self, session: &str, id: u64) -> Result<Value, Error> {
        self.request(
            session,
            Some(id),
            json!({ "type": "get_state" }),
            COMMAND_TIMEOUT,
        )
        .await
    }

    /// A ready child between turns, for an in-place switch (`what` names it for [`Supervisor::awake`]): its entry id
    /// and session file. Refused while it holds a form or its `get_state` does not read settled.
    async fn settled(&self, session: &str, what: &str) -> Result<(u64, Option<String>), Error> {
        self.awake(session, what).await?;
        let (id, session_file) = {
            let state = self.lock();
            let entry = ready_entry(&state, session)?;
            if !entry.forms.is_empty() {
                return Err(Error::refused(format!(
                    "rpc {session}: it holds a form, so its turn is not over"
                )));
            }
            (entry.id, entry.session_file.clone())
        };
        let before = self.get_state(session, id).await?;
        if before.get("isSettled").and_then(Value::as_bool) != Some(true) {
            return Err(Error::refused(format!("rpc {session}: mid-turn")));
        }
        Ok((id, session_file))
    }

    /// The child's pid and argv, while it runs; a hibernated session is resumed first, so its pid is the one it runs.
    pub async fn foreground(&self, session: &str) -> Result<Option<Foreground>, Error> {
        self.awake(session, "its foreground").await?;
        Ok(self.lock().entries.get(session).and_then(|e| {
            let pid = e.pid.filter(|_| e.child.is_some())?;
            Some(Foreground {
                pid,
                argv: e.argv.clone(),
            })
        }))
    }

    /// OMP records the live switch and its role in the session. Returns the selection retained for restarts.
    pub async fn set_model(
        &self,
        session: &str,
        model: &str,
        thinking: Option<&str>,
        role: Option<&str>,
    ) -> Result<SessionModel, Error> {
        let split = model
            .split_once('/')
            .filter(|(provider, id)| !provider.is_empty() && !id.is_empty());
        let Some((provider, model_id)) = split else {
            return Err(Error::refused(format!(
                "rpc {session}: {} is not a provider/id",
                Value::from(model)
            )));
        };
        let id = self
            .ready_awake(session, "a model switch")
            .await
            .map_err(|e| match e {
                Error::Unanswered(why) => Error::refused(why), // The switch was not sent.
                other => other,
            })?;
        let mut command = serde_json::Map::from_iter([
            ("type".into(), "set_model".into()),
            ("provider".into(), provider.into()),
            ("modelId".into(), model_id.into()),
        ]);
        if let Some(level) = thinking {
            command.insert("thinkingLevel".into(), level.into());
        }
        if let Some(role) = role {
            command.insert("role".into(), role.into());
        }
        let pending = self.begin_request(
            session,
            Some(id),
            Value::Object(command),
            ReplyKind::ModelSwitch,
        )?;
        self.finish(session, pending, COMMAND_TIMEOUT).await?;
        let unconfirmed = |e: Error| {
            Error::Unanswered(format!(
                "rpc {session}: cannot confirm the applied model switch: {}",
                e.message()
            ))
        };
        let state = self.get_state(session, id).await.map_err(unconfirmed)?;
        let selection = state_selection(session, &state).map_err(unconfirmed)?;
        self.persist_selection(
            session,
            id,
            selection.model.clone(),
            selection.thinking.as_deref(),
        );
        Ok(selection)
    }

    fn persist_selection(&self, session: &str, id: u64, model: String, thinking: Option<&str>) {
        let mut state = self.lock();
        if let Some(entry) = state
            .entries
            .get_mut(session)
            .filter(|entry| entry.id == id)
        {
            let spec = Arc::make_mut(&mut entry.spec);
            spec.model = Some(model);
            spec.thinking = thinking.map(str::to_owned);
            spec.model_exact = true;
            self.persist(&state);
        }
    }

    /// One allowlisted agent command to the running child, answered with its `data`; a summarizing one gets
    /// `rpc.compact-timeout-seconds`: the session's model summarizes, which outlasts any other command.
    pub async fn command(&self, session: &str, command: &AgentCommand) -> Result<Value, Error> {
        let timeout = if command.summarizing() {
            self.0.opts.compact_timeout
        } else {
            COMMAND_TIMEOUT
        };
        let id = self.ready_awake(session, command.kind()).await?;
        let answer = self
            .request(session, Some(id), command.to_json(), timeout)
            .await?;
        if matches!(command, AgentCommand::SetThinkingLevel { .. }) {
            // Replace any legacy model selector, without interpreting a potentially literal suffix.
            let state = self.get_state(session, id).await?;
            if let Some(provider) = state.pointer("/model/provider").and_then(Value::as_str)
                && let Some(model) = state.pointer("/model/id").and_then(Value::as_str)
            {
                self.persist_selection(
                    session,
                    id,
                    format!("{provider}/{model}"),
                    configured_thinking(&state),
                );
            }
            return Ok(state);
        }
        Ok(answer)
    }

    /// A vault value to the running child, or one taken back. A `register_secret` wakes a hibernated child (its
    /// session called for the value); a `revoke_secret` goes only to a running one, since a child that stopped took
    /// its secrets with it: answered `null` then.
    pub async fn secret(&self, session: &str, command: &SecretCommand) -> Result<Value, Error> {
        let id = match command {
            SecretCommand::Register { .. } => {
                Some(self.ready_awake(session, command.kind()).await?)
            }
            SecretCommand::Revoke { .. } => {
                let running = self
                    .lock()
                    .entries
                    .get(session)
                    .filter(|e| e.child.is_some())
                    .map(|e| e.id);
                match running {
                    Some(id) => Some(id),
                    None => return Ok(Value::Null),
                }
            }
        };
        self.request(session, id, command.to_json(), COMMAND_TIMEOUT)
            .await
    }

    /// Move a settled child to a new session (`new_session`, the old file its `parentSession`), in place: same
    /// process, same flags, so the brief and the model stay. Refused while it runs a turn or holds a form, since
    /// `new_session` aborts the turn; `overlord-peers` vetoes a switch while a turn runs, which covers one started
    /// between the two requests and which the agent answers `cancelled`. Returns the new session file.
    pub async fn fresh_session(&self, session: &str) -> Result<String, Error> {
        let (id, parent) = self.settled(session, "a fresh session").await?;
        let mut command = json!({ "type": "new_session" });
        if let (Some(parent), Some(map)) = (parent, command.as_object_mut()) {
            map.insert("parentSession".to_owned(), Value::from(parent));
        }
        let answer = self
            .request(session, Some(id), command, COMMAND_TIMEOUT)
            .await?;
        if answer.get("cancelled").and_then(Value::as_bool) == Some(true) {
            return Err(Error::refused(format!(
                "rpc {session}: the session refused the switch, a turn started"
            )));
        }
        let after = self.get_state(session, id).await?;
        let Some(session_file) = str_of(&after, "sessionFile") else {
            return Err(Error::refused(format!(
                "rpc {session}: no session file after new_session"
            )));
        };
        self.record_session(session, id, &after, true);
        Ok(session_file)
    }

    /// Move a settled child's session to `dir` (the agent's `/move`: its cwd and session file), in place. The agent
    /// answers `/move` the same whether it moved or not, so the move is confirmed by the cwd an excluded `bash` reads
    /// back; refused unless that is `dir`. The entry's spec then runs in `dir`, so a crash restart stays there. Refused
    /// while it runs a turn or holds a form. Returns the cwd read back.
    pub async fn move_session(&self, session: &str, dir: &str) -> Result<String, Error> {
        let (id, _) = self.settled(session, "a move").await?;
        self.request(
            session,
            Some(id),
            json!({ "type": "prompt", "message": format!("/move {dir}") }),
            COMMAND_TIMEOUT,
        )
        .await?;
        let read = self
            .request(
                session,
                Some(id),
                json!({ "type": "bash", "command": "true", "excludeFromContext": true }),
                COMMAND_TIMEOUT,
            )
            .await?;
        let cwd = str_of(&read, "workingDir").unwrap_or_default();
        let same = |a: &str| overlord_core::physical_path::physical_path(std::path::Path::new(a));
        if cwd.is_empty() || same(&cwd) != same(dir) {
            return Err(Error::refused(format!(
                "rpc {session}: /move {dir} did not take: its cwd is {}",
                if cwd.is_empty() { "unknown" } else { &cwd }
            )));
        }
        // The move took: the spec follows it at once, so a restart from here on starts where the session now runs. The
        // session file moved with it, and its new path is best effort: a failed read is logged, not a failed move.
        {
            let mut state = self.lock();
            if let Some(entry) = state.entries.get_mut(session).filter(|e| e.id == id) {
                Arc::make_mut(&mut entry.spec).cwd = Some(dir.to_owned());
            }
            self.persist(&state);
        }
        match self.get_state(session, id).await {
            Ok(after) => self.record_session(session, id, &after, true),
            Err(e) => self.log(&format!(
                "rpc: {session}: moved to {dir}, its session file unread: {}",
                e.message()
            )),
        }
        Ok(cwd)
    }

    fn claim_restart<'a>(&'a self, session: &'a str, now: f64) -> Option<RestartClaim<'a>> {
        let mut state = self.lock();
        if state.closing {
            return None;
        }
        let entry = state.entries.get_mut(session)?;
        if entry.restart_claimed || !entry.restart_due(now) {
            return None;
        }
        entry.restart_claimed = true;
        Some(RestartClaim {
            sup: self,
            session,
            id: entry.id,
        })
    }

    /// Start every entry whose restart delay has elapsed, one after the other. Before them, every [`RECORD_SWEEP`],
    /// stop the children whose `sessions` row went while they ran, and every [`IDLE_SWEEP`] hibernate the idle ones.
    pub async fn tick(&self) {
        let now = self.0.opts.clock.now();
        self.stop_unrecorded(now);
        self.sweep_idle(now);
        let sessions: Vec<String> = self
            .lock()
            .entries
            .iter()
            .filter(|(_, entry)| !entry.restart_claimed && entry.restart_due(now))
            .map(|(session, _)| session.clone())
            .collect();
        for session in sessions {
            let Some(_claim) = self.claim_restart(&session, now) else {
                continue;
            };
            if let Err(e) = self.spawn_child(&session, Mode::Tick(now)).await {
                self.log(&format!("rpc: {session} restart failed: {e}"));
            }
        }
    }

    /// Stop every child at once (SIGTERM, then SIGKILL after [`STOP_TIMEOUT`]), keeping each entry in the store for the
    /// next start to resume; each failure is a log line. No child starts once this begins.
    pub async fn shutdown(&self) {
        let sessions: Vec<String> = {
            let mut state = self.lock();
            state.closing = true;
            state.entries.keys().cloned().collect()
        };
        self.changed();
        let mut stops = tokio::task::JoinSet::new();
        for session in sessions {
            let sup = self.clone();
            stops.spawn(async move {
                match sup.stop(&session).await {
                    Ok(None) => {}
                    Ok(Some(failure)) => sup.log(&format!("rpc: {failure}")),
                    Err(e) => sup.log(&format!("rpc: stop {session}: {e}")),
                }
            });
        }
        while stops.join_next().await.is_some() {}
    }

    /// The tool calls that hold the quiet point, `(session, toolCallId)` sorted: those of children holding no form (a
    /// call blocked on an unanswered form does not).
    pub fn running_calls(&self) -> Vec<(String, String)> {
        self.lock()
            .entries
            .iter()
            .filter(|(_, e)| e.forms.is_empty())
            .flat_map(|(session, e)| e.calls.iter().map(|call| (session.clone(), call.clone())))
            .collect()
    }

    /// Wait until no tool call holds the quiet point, at most `bound` on the clock: the calls still running then are
    /// the ones a restart cuts.
    pub async fn wait_quiet(&self, bound: Duration) -> Quiet {
        let clock = &self.0.opts.clock;
        let start = clock.monotonic();
        loop {
            let mut changes = self.0.changes.subscribe();
            let calls = self.running_calls();
            let waited = clock.monotonic().saturating_sub(start);
            if calls.is_empty() {
                return Quiet {
                    waited,
                    cut: Vec::new(),
                };
            }
            let left = bound.saturating_sub(waited);
            if left.is_zero() {
                return Quiet { waited, cut: calls };
            }
            let sleep = clock.sleep(left);
            tokio::select! {
                _ = changes.changed() => {}
                () = sleep => {}
            }
        }
    }

    /// An upgrade's restart: wait for the quiet point, at most `bound` on the clock, then [`Supervisor::shutdown`]. What
    /// it waited, and the calls the stop cut.
    pub async fn quiesce(&self, bound: Duration) -> Quiet {
        self.log(&format!(
            "overlordd: an upgrade's restart: waiting for a quiet point (at most {} s)",
            bound.as_secs()
        ));
        let quiet = self.wait_quiet(bound).await;
        let waited = quiet.waited.as_secs_f64();
        if quiet.cut.is_empty() {
            self.log(&format!(
                "overlordd: quiet after {waited:.1} s: stopping the sessions"
            ));
        } else {
            let calls: Vec<String> = quiet
                .cut
                .iter()
                .map(|(session, id)| format!("{session} {id}"))
                .collect();
            self.log(&format!(
                "overlordd: no quiet point after {waited:.1} s: stopping the sessions anyway, cutting {} call(s): {}",
                quiet.cut.len(),
                calls.join(", ")
            ));
        }
        self.shutdown().await;
        self.0.quiesced.send_replace(true);
        quiet
    }

    /// Resolves once a [`Supervisor::quiesce`] has completed (at once when one already did); a plain `shutdown` never
    /// sets it.
    pub async fn quiesced(&self) {
        let mut done = self.0.quiesced.subscribe();
        // `Err`: the sender is gone with the supervisor; nothing will quiesce it any more.
        if done.wait_for(|q| *q).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Ask overlordd to restart: its `serve` stops as on SIGTERM ([`Supervisor::restart_requested`]), stopping every
    /// child at once and keeping it for the next start, and exits so its supervisor starts it again. Refused once an
    /// upgrade's stop ([`Supervisor::quiesce`]) ran: that upgrade restarts overlordd itself. Asking twice is one restart.
    pub fn request_restart(&self) -> Result<(), Error> {
        if *self.0.quiesced.borrow() {
            return Err(Error::refused(
                "an upgrade already stopped the sessions and restarts overlord itself",
            ));
        }
        self.log("overlordd: restart asked: stopping");
        self.0.restart.send_replace(true);
        Ok(())
    }

    /// Resolves once a restart was asked ([`Supervisor::request_restart`]); never before one.
    pub async fn restart_requested(&self) {
        let mut asked = self.0.restart.subscribe();
        // `Err`: the sender is gone with the supervisor; nothing will ask any more.
        if asked.wait_for(|r| *r).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Write `command` (plus its id) to the session's child and register for its answer: under the lock, so lines
    /// reach the child in the order the state changed.
    fn begin(
        &self,
        entry: &mut Entry,
        session: &str,
        command: Value,
        kind: ReplyKind,
    ) -> Result<Pending, Error> {
        self.begin_queued(entry, session, command, kind, None)
    }

    fn begin_queued(
        &self,
        entry: &mut Entry,
        session: &str,
        command: Value,
        kind: ReplyKind,
        review_start: Option<(&str, u64, oneshot::Sender<()>)>,
    ) -> Result<Pending, Error> {
        let what = command
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_owned();
        let Some(child) = &entry.child else {
            return Err(Error::refused(format!("rpc {session} is not running")));
        };
        let id = if matches!(kind, ReplyKind::OwnerReview(_)) {
            format!(
                "rpc-review-{}",
                crate::digest::hex(&crate::digest::random_bytes(16)?)
            )
        } else {
            let n = self
                .0
                .requests
                .fetch_add(1, Ordering::Relaxed)
                .wrapping_add(1);
            format!("rpc-{n}")
        };
        let mut line = match command {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        line.insert("id".to_owned(), Value::from(id.clone()));
        let (tx, rx) = oneshot::channel();
        let line = StdinLine {
            text: format!("{}\n", Value::Object(line)),
            review_start: review_start.map(|(run_id, expires_at_ms, dispatch)| ReviewStart {
                request_id: id.clone(),
                run_id: run_id.to_owned(),
                expires_at_ms,
                dispatch,
            }),
        };
        if child.stdin.send(line).is_err() {
            return Err(Error::refused(format!(
                "rpc {session} {what}: the child's stdin is closed"
            )));
        }
        entry.pending.insert(id.clone(), Reply { kind, tx });
        Ok(Pending { id, what, kind, rx })
    }

    /// The answer to a written request, or its timeout on the clock.
    async fn finish(
        &self,
        session: &str,
        pending: Pending,
        timeout: Duration,
    ) -> Result<Value, Error> {
        let Pending { id, what, kind, rx } = pending;
        let sleep = self.0.opts.clock.sleep(timeout);
        tokio::select! {
            reply = rx => reply.unwrap_or_else(|_| Err(kind.after_enqueue_error(match kind {
                ReplyKind::Command => format!("rpc {session} is not running"),
                ReplyKind::PromptAck | ReplyKind::ModelSwitch | ReplyKind::OwnerReview(_) => {
                    format!("rpc {session} {what}: the acknowledgment channel closed")
                }
            }))),
            () = sleep => {
                if let Some(entry) = self.lock().entries.get_mut(session) {
                    entry.pending.remove(&id);
                }
                Err(Error::Unanswered(format!(
                    "rpc {session} {what}: no answer within {}s",
                    timeout.as_secs()
                )))
            }
        }
    }

    /// One command to the session's child (the entry `entry_id` when given), answered with its `data`.
    async fn request(
        &self,
        session: &str,
        entry_id: Option<u64>,
        command: Value,
        timeout: Duration,
    ) -> Result<Value, Error> {
        let pending = self.begin_request(session, entry_id, command, ReplyKind::Command)?;
        self.finish(session, pending, timeout).await
    }

    fn begin_request(
        &self,
        session: &str,
        entry_id: Option<u64>,
        command: Value,
        kind: ReplyKind,
    ) -> Result<Pending, Error> {
        let mut state = self.lock();
        let entry = state
            .entries
            .get_mut(session)
            .filter(|e| entry_id.is_none_or(|id| e.id == id))
            .ok_or_else(|| Error::refused(format!("rpc {session} is not running")))?;
        self.begin(entry, session, command, kind)
    }

    /// One line to the child that is not a command: no id of ours, no response to wait for.
    fn send(entry: &Entry, session: &str, line: &Value) -> Result<(), Error> {
        let Some(child) = &entry.child else {
            return Err(Error::refused(format!("rpc {session} is not running")));
        };
        child
            .stdin
            .send(StdinLine {
                text: format!("{line}\n"),
                review_start: None,
            })
            .map_err(|_| {
                Error::refused(format!(
                    "rpc {session} {}: the child's stdin is closed",
                    line.get("type").and_then(Value::as_str).unwrap_or("?")
                ))
            })
    }

    /// Back off a failed child: `RESTART_BASE` doubling to `RESTART_MAX`, reset after `STABLE_SECONDS` up. The
    /// [`RESTART_CAP`]th fast failure in a row stops the restarts: the entry stays, not running, marked failed.
    fn fail(&self, entry: &mut Entry, session: &str, why: &str) {
        let now = self.0.opts.clock.now();
        // Taken, not read: a failure with no child since (its spawn failed) must not count that uptime again.
        let stable = entry
            .ready_at
            .take()
            .is_some_and(|ready_at| now - ready_at >= STABLE_SECONDS);
        entry.attempts = if stable {
            1
        } else {
            entry.attempts.saturating_add(1)
        };
        entry.settled = None;
        entry.context = None;
        entry.compacting = false;
        entry.composer_predictions = false;
        entry.offered = None;
        entry.protocol = Protocol::V1;
        if entry.attempts >= RESTART_CAP {
            let failed = format!(
                "{why}, {} times in a row, never ready for {STABLE_SECONDS} s",
                entry.attempts
            );
            entry.next_start_at = f64::INFINITY;
            self.log(&format!("rpc: {session} failed: {failed}; not restarted"));
            entry.gave_up = Some(RestartFailure::CrashLoop(failed));
            return;
        }
        let power = i32::try_from(entry.attempts.saturating_sub(1)).unwrap_or(i32::MAX);
        let delay = RESTART_MAX.min(RESTART_BASE * 2f64.powi(power));
        entry.next_start_at = now + delay;
        self.log(&format!("rpc: {session} {why}, restarting in {delay}s"));
    }
}

/// One stored entry the load drops for a row that is gone or retired: what its one line says.
struct Unrecorded {
    session: String,
    env: BTreeMap<String, String>,
    file: Option<String>,
    no: NoRecord,
}

/// What [`Supervisor::load_stored`] does with one stored entry.
enum Load {
    /// Kept, and started when it has something to start on.
    Keep,
    /// Not kept: the line's reason.
    Drop(String),
    /// Not kept: its `sessions` row is gone or retired ([`NoRecord`]).
    Unrecorded(NoRecord),
}

/// The one line a session the host must not run is logged with: what it was not (`not resumed`, `not restarted`,
/// `stopped`), in which workspace, why ([`NoRecord::why`]), and which session file it held. The session is named by
/// the caller's `rpc:` prefix.
fn unrecorded_line(
    session: &str,
    what: &str,
    env: &BTreeMap<String, String>,
    file: Option<&str>,
    no: NoRecord,
) -> String {
    let key = env
        .get("OVERLORD_KEY")
        .map(String::as_str)
        .filter(|k| !k.is_empty())
        .unwrap_or("?");
    format!(
        "rpc: {session} {what}: in workspace {key}, {}, so its token proves nothing and every verb it calls answers 401 \
         (it was retired or removed while its child was stopped or running); session file {}",
        no.why(),
        file.unwrap_or("none")
    )
}

/// SIGTERM an orphan, then SIGKILL after [`ORPHAN_TIMEOUT`]: it is not ours to wait on through an exit task.
async fn reap(pid: u32, processes: Arc<dyn Processes>, clock: Arc<dyn Clock>) {
    if !processes.signal(pid, rustix::process::Signal::TERM) {
        return;
    }
    let start = clock.monotonic();
    while clock.monotonic().saturating_sub(start) < ORPHAN_TIMEOUT {
        if !orphan_alive(pid, processes.as_ref()) {
            return;
        }
        // A wait for a process to exit, not a timer the test moves.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    processes.signal(pid, rustix::process::Signal::KILL);
}

impl Backend for Supervisor {
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::home(self, session, cwd, label))
    }

    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        Box::pin(Supervisor::homes(self))
    }

    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::rename(self, session, label))
    }

    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::start(self, spec))
    }

    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(Supervisor::stop(self, session))
    }

    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(Supervisor::stop_for_relaunch(self, session))
    }

    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        Box::pin(Supervisor::status(self, session))
    }

    fn reassign_target<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ReassignTarget> {
        Box::pin(async move { Supervisor::reassign_target(self, session) })
    }

    fn term_for_reassign<'a>(
        &'a self,
        session: &'a str,
        target: ReassignChild,
        timeout: Duration,
    ) -> BoxFuture<'a, u32> {
        Box::pin(Supervisor::term_for_reassign(
            self, session, target, timeout,
        ))
    }

    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        Box::pin(Supervisor::live_agents(self))
    }

    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::prompt(self, session, text, behavior, images))
    }

    fn owner_review<'a>(
        &'a self,
        owner: &'a str,
        request: &'a overlord_node_proto::session::OwnerReviewRequest,
    ) -> BoxFuture<'a, String> {
        Box::pin(async move {
            self.start_owner_review(
                owner,
                request,
                new_run_id()?,
                owner_review::ReviewOrigin::Local,
            )
            .await
        })
    }

    fn node_owner_review<'a>(
        &'a self,
        owner: &'a str,
        request: &'a overlord_node_proto::session::OwnerReviewRequest,
        run_id: &'a str,
        expires_at_ms: u64,
    ) -> BoxFuture<'a, String> {
        Box::pin(self.start_owner_review(
            owner,
            request,
            run_id.to_owned(),
            owner_review::ReviewOrigin::CentrallyAdmitted { expires_at_ms },
        ))
    }

    fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::notify(self, session, text))
    }

    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        Box::pin(Supervisor::foreground(self, session))
    }

    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
        role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        Box::pin(Supervisor::set_model(self, session, model, thinking, role))
    }

    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        Box::pin(Supervisor::fresh_session(self, session))
    }

    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        Box::pin(Supervisor::move_session(self, session, dir))
    }

    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        Box::pin(async move { Ok(Supervisor::quiesce(self, bound).await) })
    }

    fn restart(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move { Supervisor::request_restart(self) })
    }

    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        Box::pin(Supervisor::command(self, session, command))
    }

    fn secret<'a>(&'a self, session: &'a str, command: &'a SecretCommand) -> BoxFuture<'a, Value> {
        Box::pin(Supervisor::secret(self, session, command))
    }

    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::steer(self, session, text, images))
    }

    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::abort(self, session))
    }

    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        Box::pin(Supervisor::answer(self, session, pid, request, reply))
    }

    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        Box::pin(Supervisor::watch(self, session, after))
    }
}
