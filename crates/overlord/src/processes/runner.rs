//! `run_process`, as the agent's tool and `overlord guard run-process` run it: queue the command on the processing queue ([`super::queue`]: overlordd's, through
//! its API), wait for admission, run in a process group, and remove the request. An opted-in runner whose queue
//! goes off claims dispatch before running; an ambiguous response does not authorize dispatch.

use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use overlord_core::Env;
use overlord_core::exec::Abort;
use rustix::process::{Signal, kill_process_group};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::time::{Instant, interval_at, timeout_at};

use super::files::{Dispatch, MAX_COMMAND, Request, command_too_long, ms_to_s};
use super::queue::{Availability, Queue, QueueState};
use crate::locks::lock;

/// Lines of each stream kept: the tail a session reads.
pub const TAIL_LINES: usize = 200;
/// The three `run_process` timeouts as `overlordd.json` holds them (`processes.queue-wait-seconds`,
/// `processes.run-seconds`, `processes.run-max-seconds`): how long a request waits for its admit, how long a run may
/// take, and the ceiling on either. The guard's runner holds no workspace to read a stored setting from.
#[derive(Debug, Clone, Copy)]
pub struct RunClocks {
    /// How long a request waits for its admit before it runs at once.
    pub queued_s: f64,
    /// How long a run may take when the request names no `timeout_s`.
    pub run_s: f64,
    /// The ceiling on either.
    pub max_s: f64,
}

impl RunClocks {
    /// The three, read from the host's file.
    pub fn read(env: &Env) -> RunClocks {
        RunClocks {
            queued_s: seconds(
                env,
                crate::config::daemon::QUEUE_WAIT,
                crate::config::daemon::QUEUE_WAIT_DEFAULT,
            ),
            run_s: seconds(
                env,
                crate::config::daemon::RUN,
                crate::config::daemon::RUN_DEFAULT,
            ),
            max_s: seconds(
                env,
                crate::config::daemon::RUN_MAX,
                crate::config::daemon::RUN_MAX_DEFAULT,
            ),
        }
    }

    /// The code defaults, for a caller with no environment.
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "whole numbers of seconds"
    )]
    pub fn defaults() -> RunClocks {
        RunClocks {
            queued_s: crate::config::daemon::QUEUE_WAIT_DEFAULT as f64,
            run_s: crate::config::daemon::RUN_DEFAULT as f64,
            max_s: crate::config::daemon::RUN_MAX_DEFAULT as f64,
        }
    }
}

/// One whole number of seconds setting from the host's file, as `f64`.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
fn seconds(env: &Env, id: &str, default: i64) -> f64 {
    crate::config::daemon::daemon_number(env, id, default).unwrap_or(default) as f64
}
/// The exit code of a run its deadline killed, as `timeout(1)` has it.
pub const DEADLINE_CODE: i32 = 124;
/// How long the pipes may stay open once the command exited: a descendant it left in the background (a dev server)
/// holds them no longer, and is killed with its group.
pub const DRAIN_GRACE: Duration = Duration::from_secs(1);

/// What to run: the command, where, the bound on the wait and the run (seconds), and whether it is a long-lived
/// service (the declared port and the ticket it serves, when the caller resolved them).
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    pub command: String,
    pub cwd: String,
    pub timeout_s: Option<f64>,
    /// A long-lived process (a dev server, a watcher): runs at once, detached, exempt from the pool; the runner
    /// records it and returns, the pass reaps it.
    pub service: bool,
    /// The service's port, when the caller declares one.
    pub port: Option<u16>,
    /// The ticket the service serves, when the caller resolved its session's head ticket.
    pub ticket: Option<String>,
    /// What becomes of the service when its session moves to another machine: `restart`, `stop` or `none`.
    pub on_move: Option<String>,
}

/// What a call answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ran { code: i32, output: String },
    Refused(String),
}

/// A running process's tail, reported while it runs.
pub type Update<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// What identifies one request and how it polls.
#[derive(Clone)]
pub struct RunnerDeps {
    pub queue: Arc<dyn Queue>,
    /// `processes.queue-wait-seconds`, `processes.run-seconds` and `processes.run-max-seconds` as this host set them.
    pub clocks: RunClocks,
    pub session: String,
    pub workspace: String,
    /// This request's id: `<session uuid>.r<n>`.
    pub id: String,
    /// Epoch ms.
    pub now: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// How often it looks for its admit or its cancel.
    pub tick: Duration,
    /// How often a running process reports its tail.
    pub report: Duration,
    /// At most one output report to the queue per this long, and only when the output grew since the last one.
    pub output_every: Duration,
}

impl std::fmt::Debug for RunnerDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnerDeps")
            .field("queue", &self.queue)
            .field("agent", &self.session)
            .field("workspace", &self.workspace)
            .field("id", &self.id)
            .field("tick", &self.tick)
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

/// The system clock in epoch ms (`Date.now`).
pub fn system_now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

impl RunnerDeps {
    /// A request of `agent` in `workspace` on `queue`, by the default clock and polls (1 s, 2 s), with the code
    /// defaults' timeouts: a caller that holds an environment reads the three with [`RunClocks::read`].
    pub fn new(queue: Arc<dyn Queue>, session: &str, workspace: &str, id: &str) -> RunnerDeps {
        RunnerDeps {
            queue,
            clocks: RunClocks::defaults(),
            session: session.to_owned(),
            workspace: workspace.to_owned(),
            id: id.to_owned(),
            now: Arc::new(system_now_ms),
            tick: Duration::from_millis(1000),
            report: Duration::from_millis(2000),
            output_every: OUTPUT_EVERY,
        }
    }
}

/// How often, at most, a running command's grown output is reported to the queue: the supervisor reads it once a
/// minute, so a report every half minute keeps "no output for N minutes" within one pass of the truth.
pub const OUTPUT_EVERY: Duration = Duration::from_secs(30);

/// The output reports' throttle: the tail the runner last saw, offered on each of its tail reports, goes out at most
/// once per `every` and only when it differs from the last one sent (a command that prints nothing sends nothing).
#[derive(Debug)]
pub struct OutputReports {
    every: Duration,
    sent: Option<String>,
    sent_at: Option<std::time::Instant>,
}

impl OutputReports {
    pub fn new(every: Duration) -> OutputReports {
        OutputReports {
            every,
            sent: None,
            sent_at: None,
        }
    }

    /// The lines to report now for the newest tail `seen`, if any; recorded as sent.
    pub fn due(&mut self, seen: Option<&str>, now: std::time::Instant) -> Option<Vec<String>> {
        let seen = seen.filter(|s| !s.is_empty())?;
        if self.sent.as_deref() == Some(seen)
            || self
                .sent_at
                .is_some_and(|at| now.duration_since(at) < self.every)
        {
            return None;
        }
        self.sent = Some(seen.to_owned());
        self.sent_at = Some(now);
        let lines: Vec<&str> = seen.lines().collect();
        let from = lines.len().saturating_sub(super::files::OUTPUT_LINES);
        Some(
            lines
                .get(from..)
                .unwrap_or_default()
                .iter()
                .map(|l| (*l).to_owned())
                .collect(),
        )
    }
}

/// How [`run_command`] watches its child.
pub struct CommandOpts<'a> {
    pub abort: Option<&'a Abort>,
    pub on_update: Option<Update<'a>>,
    /// Polled every `tick`: true kills the group.
    pub cancelled: Option<&'a (dyn Fn() -> bool + Send + Sync)>,
    pub tick: Duration,
    pub report: Duration,
    /// The three `run_process` timeouts, read from the host's file by the caller.
    pub clocks: RunClocks,
}

impl std::fmt::Debug for CommandOpts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommandOpts")
            .field("tick", &self.tick)
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

type Tail = Arc<Mutex<VecDeque<String>>>;

/// Every non-empty line of `stream` into `tail`, the last [`TAIL_LINES`] kept.
async fn keep(stream: impl tokio::io::AsyncRead + Unpin, tail: Tail) {
    let mut reader = BufReader::new(stream);
    let mut chunk = Vec::new();
    loop {
        chunk.clear();
        match reader.read_until(b'\n', &mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&chunk);
        let mut lines = lock(&tail);
        for line in text.split('\n').filter(|line| !line.is_empty()) {
            lines.push_back(line.to_owned());
            if lines.len() > TAIL_LINES {
                lines.pop_front();
            }
        }
    }
}

fn lines_of(tail: &Tail) -> Vec<String> {
    lock(tail).iter().cloned().collect()
}

/// The text a finished run answers: stdout's tail, then stderr's after a blank line when it has any.
fn output_of(out: &Tail, err: &Tail) -> String {
    let (mut all, err) = (lines_of(out), lines_of(err));
    if !err.is_empty() {
        all.push(String::new());
        all.extend(err);
    }
    all.join("\n")
}

fn kill_group(pid: Option<u32>) {
    if let Some(group) = pid.and_then(super::host::pid_of) {
        // The group is gone already: nothing to kill.
        let _ = kill_process_group(group, Signal::KILL);
    }
}

/// `sh -c command` in its own process group: the last [`TAIL_LINES`] lines of each stream, a report every
/// `opts.report`, the whole group killed on its deadline (exit [`DEADLINE_CODE`]), when `opts.cancelled` says so
/// (polled every `opts.tick`) or on `opts.abort`.
pub async fn run_command(params: &Params, opts: &CommandOpts<'_>) -> (i32, String) {
    let run_s = params
        .timeout_s
        .unwrap_or(opts.clocks.run_s)
        .clamp(0.0, opts.clocks.max_s);
    let spawned = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(&params.command)
        .current_dir(&params.cwd)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return (127, format!("cannot run in {}: {e}", params.cwd)),
    };
    let pid = child.id();
    let (out, err): (Tail, Tail) = (Tail::default(), Tail::default());
    let mut readers = Vec::new();
    if let Some(stream) = child.stdout.take() {
        readers.push(tokio::spawn(keep(stream, Arc::clone(&out))));
    }
    if let Some(stream) = child.stderr.take() {
        readers.push(tokio::spawn(keep(stream, Arc::clone(&err))));
    }
    let deadline = Instant::now() + Duration::from_secs_f64(run_s);
    let at = |period: Duration| {
        let period = period.max(Duration::from_millis(1));
        interval_at(Instant::now() + period, period)
    };
    let (mut report, mut poll) = (at(opts.report), at(opts.tick));
    let mut aborted = false;
    let status = loop {
        tokio::select! {
            status = child.wait() => break status,
            () = tokio::time::sleep_until(deadline) => {
                kill_group(pid);
                return (DEADLINE_CODE, output_of(&out, &err));
            }
            _ = report.tick(), if opts.on_update.is_some() => {
                if let Some(update) = opts.on_update {
                    let mut all = lines_of(&out);
                    all.extend(lines_of(&err));
                    let from = all.len().saturating_sub(TAIL_LINES);
                    update(&all.get(from..).unwrap_or_default().join("\n"));
                }
            }
            _ = poll.tick(), if opts.cancelled.is_some() => {
                if opts.cancelled.is_some_and(|cancelled| cancelled()) {
                    kill_group(pid);
                }
            }
            () = async {
                if let Some(abort) = opts.abort {
                    abort.fired().await;
                }
            }, if opts.abort.is_some() && !aborted => {
                aborted = true;
                kill_group(pid);
            }
        }
    };
    // The pipes close with the group; a descendant that keeps one open past the grace is killed with it, and the
    // command's own exit code stands unless the run's deadline came first.
    let grace = Instant::now() + DRAIN_GRACE;
    let drained = timeout_at(deadline.min(grace), async {
        for reader in readers {
            let _ = reader.await;
        }
    })
    .await;
    if drained.is_err() {
        kill_group(pid);
        if deadline <= grace {
            return (DEADLINE_CODE, output_of(&out, &err));
        }
    }
    let code = status.ok().map_or(127, |s| s.code().unwrap_or(137));
    (code, output_of(&out, &err))
}

/// Start a service: spawn `sh -c command` detached in its own process group (output to null; the server talks over
/// its socket), record the child's pid as the request's own, and return at once. A service never waits for admission
/// and is never charged to the pool: the pass shows it in the Services group, and reaps it when it exits, is stopped
/// (`.cancel`), its session is retired, or its ticket closes.
fn run_service(deps: &RunnerDeps, params: &Params) -> Outcome {
    let spawned = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(&params.command)
        .current_dir(&params.cwd)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let child = match spawned {
        Ok(child) => child,
        Err(e) => return Outcome::Refused(format!("cannot run in {}: {e}", params.cwd)),
    };
    let Some(pid) = child.id() else {
        return Outcome::Refused("could not read the service's pid".to_owned());
    };
    let recorded = deps.queue.request(
        &deps.id,
        &Request {
            session: Some(deps.session.clone()),
            at: (deps.now)(),
            command: params.command.clone(),
            cwd: params.cwd.clone(),
            pid,
            port: params.port,
            service: true,
            ticket: params.ticket.clone(),
            workspace: deps.workspace.clone(),
            on_move: params.on_move.clone(),
            claim_dispatch: false,
        },
    );
    if !recorded {
        // A service overlordd never heard of is one nothing reaps: stop it rather than leave it running.
        kill_group(Some(pid));
        return Outcome::Refused(
            "overlordd did not record the service, so nothing would stop it: not started"
                .to_owned(),
        );
    }
    Outcome::Ran {
        code: 0,
        output: format!("service started (pid {pid})"),
    }
}

/// Run at once if no queue is enabled at the outset; otherwise enroll, wait for the admit (`timeout_s`, default
/// [`QUEUED_S`], at most [`MAX_S`]), run, mark done. Attempt to remove the request on every enrolled path.
pub async fn run_process(
    deps: &RunnerDeps,
    params: &Params,
    abort: Option<&Abort>,
    on_update: Option<Update<'_>>,
) -> Outcome {
    if command_too_long(&params.command) {
        return Outcome::Refused(format!("command is longer than {MAX_COMMAND} characters"));
    }
    if params.service {
        return run_service(deps, params);
    }
    let availability = deps.queue.availability();
    if availability == Availability::Off {
        return run_now(deps, params, abort, on_update).await;
    }
    let queued_s = params
        .timeout_s
        .unwrap_or(deps.clocks.queued_s)
        .min(deps.clocks.max_s);
    let outcome = match wait_admission(deps, params, abort, on_update, queued_s, availability).await
    {
        Admission::Cancelled => Outcome::Refused(CANCELLED_ADMISSION.to_owned()),
        Admission::Unconfirmed => Outcome::Refused(UNCONFIRMED_ADMISSION.to_owned()),
        Admission::ClaimRefused(why) => {
            remove_after_claim(deps).await;
            return Outcome::Refused(why.to_owned());
        }
        Admission::Unrecorded => run_now(deps, params, abort, on_update).await,
        Admission::Admitted => run_admitted(deps, params, abort, on_update).await,
    };
    deps.queue.remove(&deps.id);
    outcome
}

/// Run the command unwatched by any queue: no overlordd admits, or no request exists to admit.
async fn run_now(
    deps: &RunnerDeps,
    params: &Params,
    abort: Option<&Abort>,
    on_update: Option<Update<'_>>,
) -> Outcome {
    let opts = CommandOpts {
        abort,
        on_update,
        cancelled: None,
        tick: deps.tick,
        report: deps.report,
        clocks: deps.clocks,
    };
    let (code, output) = run_command(params, &opts).await;
    Outcome::Ran { code, output }
}

/// How a queued call's wait for its admit ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Admission {
    /// Admitted or otherwise authorized to dispatch: run now, watched by the queue.
    Admitted,
    /// No request was recorded, so none can be admitted: waiting would wait for nobody, so run now, as with no queue.
    Unrecorded,
    /// Aborted, past `queued_s`, or cancelled before the admit: never run.
    Cancelled,
    /// An opted-in runner could not confirm enrollment or find its request: never start.
    Unconfirmed,
    /// The queue-off claim may have left a permit, but did not authorize a run in time.
    ClaimRefused(&'static str),
}

const CANCELLED_ADMISSION: &str = "cancelled before admission";
const UNCONFIRMED_ADMISSION: &str = "the queue could not confirm admission: command not started";

/// Record the call's request and wait for its admit, reporting `queued, <n>s` through `on_update` on each tick.
async fn wait_admission(
    deps: &RunnerDeps,
    params: &Params,
    abort: Option<&Abort>,
    on_update: Option<Update<'_>>,
    queued_s: f64,
    availability: Availability,
) -> Admission {
    let claim_dispatch = availability == Availability::ClaimDispatch;
    let recorded = deps.queue.request(
        &deps.id,
        &Request {
            session: Some(deps.session.clone()),
            at: (deps.now)(),
            command: params.command.clone(),
            cwd: params.cwd.clone(),
            pid: std::process::id(),
            port: None,
            service: false,
            ticket: None,
            workspace: deps.workspace.clone(),
            on_move: None,
            claim_dispatch,
        },
    );
    if !recorded {
        return if claim_dispatch {
            Admission::Unconfirmed
        } else {
            Admission::Unrecorded
        };
    }
    let since = (deps.now)();
    let elapsed_s = || ms_to_s((deps.now)() - since);
    let expired = || abort.is_some_and(Abort::is_aborted) || elapsed_s().round() >= queued_s;
    loop {
        if expired() {
            return Admission::Cancelled;
        }
        let Some(state) = settled_or_tick(deps, abort).await else {
            return Admission::Cancelled;
        };
        if state.cancelled || expired() {
            return Admission::Cancelled;
        }
        if state.admitted {
            return Admission::Admitted;
        }
        if !state.queueing {
            if !claim_dispatch {
                // Older daemons cannot remove queued-only; preserve their direct fallback.
                return Admission::Admitted;
            }
            if let Some(admission) = claim_admission(deps, abort, elapsed_s, queued_s).await {
                return admission;
            }
        }
        if let Some(update) = on_update {
            update(&format!("queued, {}s", elapsed_s().round()));
        }
    }
}

/// Race a queue-off claim against the same rounded deadline as the ordinary queue wait. `None` means the queue
/// recovered and its next pass can admit the request normally.
async fn claim_admission(
    deps: &RunnerDeps,
    abort: Option<&Abort>,
    elapsed_s: impl Fn() -> f64,
    queued_s: f64,
) -> Option<Admission> {
    let time_left = || {
        let elapsed = elapsed_s();
        if elapsed.round() >= queued_s {
            return Duration::ZERO;
        }
        // The first rounded second at or beyond `queued_s` begins half a second before it.
        Duration::try_from_secs_f64(queued_s.ceil() - 0.5 - elapsed).unwrap_or(Duration::MAX)
    };
    let remaining = time_left();
    if abort.is_some_and(Abort::is_aborted) || remaining.is_zero() {
        return Some(Admission::Cancelled);
    }

    let (queue, id) = (Arc::clone(&deps.queue), deps.id.clone());
    let started = std::time::Instant::now();
    let reply = queue_call(move || {
        queue.claim_dispatch_within(&id, remaining.saturating_sub(started.elapsed()))
    });
    let expired = async {
        loop {
            let remaining = time_left();
            if remaining.is_zero() {
                break;
            }
            // The injected clock owns expiry. Recheck it rather than treating a Tokio timer as the deadline.
            tokio::time::sleep(remaining.min(deps.tick)).await;
        }
    };
    let dispatch = tokio::select! {
        biased;
        () = wait_for_abort(abort) => return Some(Admission::ClaimRefused(CANCELLED_ADMISSION)),
        () = expired => return Some(Admission::ClaimRefused(CANCELLED_ADMISSION)),
        reply = reply => reply.ok().flatten(),
    };
    if abort.is_some_and(Abort::is_aborted) || time_left().is_zero() {
        return Some(match dispatch {
            Some(Dispatch::Waiting | Dispatch::Cancelled | Dispatch::Gone) => Admission::Cancelled,
            Some(Dispatch::Admitted) | None => Admission::ClaimRefused(CANCELLED_ADMISSION),
        });
    }
    match dispatch {
        Some(Dispatch::Admitted) => Some(Admission::Admitted),
        Some(Dispatch::Cancelled) => Some(Admission::Cancelled),
        Some(Dispatch::Waiting) => None,
        Some(Dispatch::Gone) => Some(Admission::Unconfirmed),
        None => Some(Admission::ClaimRefused(UNCONFIRMED_ADMISSION)),
    }
}

/// Allow one short cleanup round trip, even when the queue wait has already expired.
const CLAIM_CLEANUP_GRACE: Duration = Duration::from_secs(1);

async fn remove_after_claim(deps: &RunnerDeps) {
    // Cleanup need not wait for the claim's reply. Both handlers take the same admission lock: removal
    // deletes any permit already written, and a later claim cannot write one without an existing request.
    let (queue, id) = (Arc::clone(&deps.queue), deps.id.clone());
    let started = std::time::Instant::now();
    let removed = queue_call(move || {
        queue.remove_after_claim(&id, CLAIM_CLEANUP_GRACE.saturating_sub(started.elapsed()))
    });
    if !matches!(
        tokio::time::timeout(CLAIM_CLEANUP_GRACE, removed).await,
        Ok(Ok(true))
    ) {
        tracing::warn!(id = %deps.id, "could not confirm queue removal after a refused dispatch claim");
    }
}

/// Unlike `spawn_blocking`, this thread does not hold up the CLI runtime's shutdown when its result
/// is no longer needed. Callers give the remote transport its own bound and handle late side effects.
fn queue_call<T: Send + 'static>(
    call: impl FnOnce() -> T + Send + 'static,
) -> tokio::sync::oneshot::Receiver<T> {
    let (send, receive) = tokio::sync::oneshot::channel();
    if let Err(e) = std::thread::Builder::new().spawn(move || {
        if send.send(call()).is_err() {
            tracing::trace!("queue call finished after the runner stopped waiting");
        }
    }) {
        tracing::warn!("could not start a queue call: {e}");
    }
    receive
}

async fn wait_for_abort(abort: Option<&Abort>) {
    match abort {
        Some(abort) => abort.fired().await,
        None => std::future::pending().await,
    }
}

/// Run an admitted call, watched by the queue: a cancel through it stops the command, and the output it reports as it
/// grows tells the supervisor a silent run from a talking one. Marks the request done.
async fn run_admitted(
    deps: &RunnerDeps,
    params: &Params,
    abort: Option<&Abort>,
    on_update: Option<Update<'_>>,
) -> Outcome {
    // The queue is asked off the runtime, on a thread of its own: its calls block (an HTTP round trip to overlordd),
    // and the command's output is read on this runtime meanwhile. The same thread reports the output as it grows, so
    // the supervisor can tell a silent run from a talking one. Dropping `stop` wakes it from its tick at once.
    let flag = Arc::new(AtomicBool::new(false));
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let tail: Arc<Mutex<Option<String>>> = Arc::default();
    let watcher = {
        let (queue, id, tick) = (Arc::clone(&deps.queue), deps.id.clone(), deps.tick);
        let (flag, tail) = (Arc::clone(&flag), Arc::clone(&tail));
        let mut reports = OutputReports::new(deps.output_every);
        std::thread::spawn(move || {
            loop {
                if queue.state(&id, Duration::ZERO).cancelled {
                    flag.store(true, Ordering::Relaxed);
                    return;
                }
                let seen = lock(&tail).clone();
                if let Some(lines) = reports.due(seen.as_deref(), std::time::Instant::now()) {
                    queue.output(&id, &lines);
                }
                if stopped.recv_timeout(tick) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        })
    };
    let seen = Arc::clone(&flag);
    let cancelled = move || seen.load(Ordering::Relaxed);
    let report = |text: &str| {
        *lock(&tail) = Some(text.to_owned());
        if let Some(update) = on_update {
            update(text);
        }
    };
    let (code, output) = run_command(
        params,
        &CommandOpts {
            abort,
            on_update: Some(&report),
            cancelled: Some(&cancelled),
            tick: deps.tick,
            report: deps.report,
            clocks: deps.clocks,
        },
    )
    .await;
    // The watcher may be inside a queue call: it is joined, so no output report reaches the queue after `done`.
    drop(stop);
    let joined = tokio::task::spawn_blocking(move || watcher.join()).await;
    if !matches!(joined, Ok(Ok(()))) {
        tracing::warn!(id = %deps.id, "the run's queue watcher panicked");
    }
    deps.queue.done(&deps.id, code);
    Outcome::Ran { code, output }
}

/// The request's state once it settles or a tick passed, off the runtime (a queue's call blocks); `None` once
/// `abort` fires first.
async fn settled_or_tick(deps: &RunnerDeps, abort: Option<&Abort>) -> Option<QueueState> {
    let (queue, id, tick) = (Arc::clone(&deps.queue), deps.id.clone(), deps.tick);
    let asked = tokio::task::spawn_blocking(move || queue.state(&id, tick));
    tokio::select! {
        state = asked => Some(state.unwrap_or_default()),
        () = wait_for_abort(abort) => None,
    }
}

/// What a run its deadline killed tells the session, after its exit code.
const DEADLINE_ADVICE: &str = "A run that timed out (exit 124) or that you killed is diagnosed, never rerun with a longer `timeout_s`: read its last lines and find what it waits on (`cat /proc/<pid>/wchan` on Linux, `sample <pid>` on macOS). Test runs take a short `timeout_s` and a name filter first; the whole suite once, last.";

/// The text a tool result carries: the tail, then the exit code, and on a deadline what to do about it.
pub fn answer_text(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Refused(why) => why.clone(),
        Outcome::Ran {
            code: DEADLINE_CODE,
            output,
        } => format!("{output}\nexit code: {DEADLINE_CODE}\n{DEADLINE_ADVICE}")
            .trim()
            .to_owned(),
        Outcome::Ran { code, output } => format!("{output}\nexit code: {code}").trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    //! The `run_process` cases on the file protocol: a fake
    //! admitter plays overlordd's pass.
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use overlord_core::exec::Abort;

    use super::{Outcome, Params, RunnerDeps, run_process, system_now_ms};
    use crate::processes::files::{Heartbeat, list_requests, write_cancel, write_heartbeat};
    use crate::processes::queue::FileQueue;

    fn queue_on(dir: &Path) {
        write_heartbeat(
            dir,
            &Heartbeat {
                sessions: 1.0,
                at_ms: system_now_ms(),
                enabled: true,
                host: crate::processes::measure::HostLoad::Unsampled,
            },
        )
        .unwrap();
    }

    /// Plays the pass: keeps the heartbeat fresh, and cancels each request it sees.
    struct Admitter {
        stop: Arc<AtomicBool>,
    }

    impl Admitter {
        fn start(dir: &Path) -> Admitter {
            let stop = Arc::new(AtomicBool::new(false));
            let (dir, stop2) = (dir.to_path_buf(), Arc::clone(&stop));
            tokio::spawn(async move {
                let mut seen = Vec::new();
                while !stop2.load(Ordering::SeqCst) {
                    queue_on(&dir);
                    for listed in list_requests(&dir).requests {
                        if seen.contains(&listed.id) {
                            continue;
                        }
                        seen.push(listed.id.clone());
                        write_cancel(&dir, &listed.id).unwrap();
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            Admitter { stop }
        }

        fn stop(&self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    struct Setup {
        _tmp: tempfile::TempDir,
        dir: PathBuf,
        cwd: String,
    }

    fn setup() -> Setup {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("processes");
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = tmp.path().to_string_lossy().into_owned();
        Setup {
            _tmp: tmp,
            dir,
            cwd,
        }
    }

    fn deps(s: &Setup, id: &str) -> RunnerDeps {
        RunnerDeps {
            tick: Duration::from_millis(5),
            report: Duration::from_millis(20),
            ..RunnerDeps::new(
                Arc::new(FileQueue {
                    dir: s.dir.clone(),
                    now_ms: Box::new(system_now_ms),
                }),
                "Ann",
                "/test/x",
                id,
            )
        }
    }

    async fn run(s: &Setup, id: &str, command: &str, timeout_s: Option<f64>) -> Outcome {
        let params = Params {
            command: command.to_owned(),
            cwd: s.cwd.clone(),
            timeout_s,
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        run_process(&deps(s, id), &params, None, None).await
    }

    fn leftover(s: &Setup) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&s.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != "daemon.json" && n != "admission.lock")
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn cancelled_while_queued_or_aborted_never_run_no_file_left() {
        let s = setup();
        queue_on(&s.dir);
        let pass = Admitter::start(&s.dir);
        let ran = s.dir.join("ran");
        let out = run(&s, "e.r1", &format!("touch {}", ran.display()), None).await;
        pass.stop();
        assert_eq!(
            out,
            Outcome::Refused("cancelled before admission".to_owned())
        );
        let abort = Abort::new();
        abort.abort();
        queue_on(&s.dir);
        let params = Params {
            command: "true".to_owned(),
            cwd: s.cwd.clone(),
            timeout_s: None,
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        let out = run_process(&deps(&s, "e.r2"), &params, Some(&abort), None).await;
        assert_eq!(
            out,
            Outcome::Refused("cancelled before admission".to_owned())
        );
        assert!(!ran.exists());
        assert_eq!(leftover(&s), Vec::<String>::new());
    }

    /// The enabled daemon's enrollment/state answers were lost. A positive legacy handshake is deliberately distinct
    /// from a dispatch-capable queue with this same ambiguous transport.
    #[derive(Debug)]
    struct UncertainQueue {
        availability: super::Availability,
        recorded: bool,
        advance_clock_on_claim: Option<Arc<AtomicBool>>,
        recovery: Option<Arc<QueueRecovery>>,
    }

    #[derive(Debug, Default)]
    struct QueueRecovery {
        claimed: AtomicBool,
        expired: AtomicBool,
        removed: AtomicBool,
    }

    impl crate::processes::queue::Queue for UncertainQueue {
        fn availability(&self) -> super::Availability {
            self.availability
        }
        fn request(&self, _: &str, request: &super::Request) -> bool {
            assert_eq!(
                request.claim_dispatch,
                self.availability == super::Availability::ClaimDispatch
            );
            self.recorded
        }
        fn state(&self, _: &str, _: Duration) -> super::QueueState {
            if let Some(recovery) = &self.recovery
                && recovery.claimed.load(Ordering::SeqCst)
            {
                recovery.expired.store(true, Ordering::SeqCst);
                return super::QueueState {
                    admitted: true,
                    cancelled: false,
                    queueing: true,
                };
            }
            super::QueueState::default()
        }
        fn claim_dispatch_within(&self, _: &str, _: Duration) -> Option<super::Dispatch> {
            if let Some(recovery) = &self.recovery {
                recovery.claimed.store(true, Ordering::SeqCst);
                return Some(super::Dispatch::Waiting);
            }
            self.advance_clock_on_claim.as_ref().map(|expired| {
                expired.store(true, Ordering::SeqCst);
                super::Dispatch::Admitted
            })
        }
        fn done(&self, _: &str, _: i32) {}
        fn cancel(&self, _: &str) {}
        fn remove(&self, _: &str) {
            if let Some(recovery) = &self.recovery {
                recovery.removed.store(true, Ordering::SeqCst);
            }
        }
        fn remove_after_claim(&self, id: &str, grace: Duration) -> bool {
            // Model a recovered queue that can remove the request, but needs two seconds.
            if self.recovery.is_some() && grace < Duration::from_secs(2) {
                return false;
            }
            self.remove(id);
            true
        }
        fn output(&self, _: &str, _: &[String]) {}
    }

    #[tokio::test]
    async fn an_opted_in_runner_never_starts_on_ambiguous_enrollment_or_dispatch() {
        let s = setup();
        let base = deps(&s, "e.uncertain");
        let params = Params {
            command: "touch ran".to_owned(),
            cwd: s.cwd.clone(),
            timeout_s: None,
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        let ran = Path::new(&s.cwd).join("ran");

        for recorded in [false, true] {
            let deps = RunnerDeps {
                queue: Arc::new(UncertainQueue {
                    availability: super::Availability::ClaimDispatch,
                    recorded,
                    advance_clock_on_claim: None,
                    recovery: None,
                }),
                ..base.clone()
            };
            let out = run_process(&deps, &params, None, None).await;
            assert_eq!(
                out,
                Outcome::Refused(
                    "the queue could not confirm admission: command not started".to_owned()
                )
            );
            assert!(!ran.exists());
        }
        let legacy = RunnerDeps {
            queue: Arc::new(UncertainQueue {
                availability: super::Availability::Legacy,
                recorded: true,
                advance_clock_on_claim: None,
                recovery: None,
            }),
            ..base
        };
        assert!(matches!(
            run_process(&legacy, &params, None, None).await,
            Outcome::Ran { code: 0, .. }
        ));
        assert!(ran.exists());
    }

    #[tokio::test]
    async fn dispatch_claim_returning_after_the_queue_deadline_does_not_start_the_command() {
        let s = setup();
        let expired = Arc::new(AtomicBool::new(false));
        let clock_expired = Arc::clone(&expired);
        let deps = RunnerDeps {
            now: Arc::new(move || {
                if clock_expired.load(Ordering::SeqCst) {
                    2_000.0
                } else {
                    0.0
                }
            }),
            queue: Arc::new(UncertainQueue {
                availability: super::Availability::ClaimDispatch,
                recorded: true,
                advance_clock_on_claim: Some(expired),
                recovery: None,
            }),
            ..deps(&s, "e.late")
        };
        let params = Params {
            command: "touch ran".to_owned(),
            cwd: s.cwd.clone(),
            timeout_s: Some(1.0),
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        assert_eq!(
            run_process(&deps, &params, None, None).await,
            Outcome::Refused("cancelled before admission".to_owned())
        );
        assert!(!Path::new(&s.cwd).join("ran").exists());
    }

    #[tokio::test]
    async fn recovered_queue_cannot_admit_at_the_rounded_deadline() {
        let s = setup();
        let recovery = Arc::new(QueueRecovery::default());
        let clock = Arc::clone(&recovery);
        let deps = RunnerDeps {
            now: Arc::new(move || {
                if clock.expired.load(Ordering::SeqCst) {
                    500.0
                } else {
                    0.0
                }
            }),
            queue: Arc::new(UncertainQueue {
                availability: super::Availability::ClaimDispatch,
                recorded: true,
                advance_clock_on_claim: None,
                recovery: Some(Arc::clone(&recovery)),
            }),
            ..deps(&s, "e.recovered")
        };
        let params = Params {
            command: "touch ran".to_owned(),
            cwd: s.cwd.clone(),
            timeout_s: Some(1.0),
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        assert_eq!(
            run_process(&deps, &params, None, None).await,
            Outcome::Refused("cancelled before admission".to_owned())
        );
        assert!(recovery.removed.load(Ordering::SeqCst));
        assert!(!Path::new(&s.cwd).join("ran").exists());
    }

    /// The claim has been sent but has not reached the file admission decision yet.
    #[derive(Debug)]
    struct PendingClaimQueue {
        file: FileQueue,
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
        finished: std::sync::mpsc::Sender<super::Dispatch>,
        removals: std::sync::atomic::AtomicUsize,
    }

    impl crate::processes::queue::Queue for PendingClaimQueue {
        fn availability(&self) -> super::Availability {
            super::Availability::ClaimDispatch
        }
        fn request(&self, id: &str, request: &super::Request) -> bool {
            self.file.request(id, request)
        }
        fn state(&self, _: &str, _: Duration) -> super::QueueState {
            super::QueueState::default()
        }
        fn claim_dispatch_within(&self, id: &str, _: Duration) -> Option<super::Dispatch> {
            self.started.send(()).ok()?;
            self.release.lock().unwrap().recv().ok()?;
            let dispatch = self.file.claim_dispatch(id)?;
            self.finished.send(dispatch).ok()?;
            Some(dispatch)
        }
        fn done(&self, _: &str, _: i32) {}
        fn cancel(&self, _: &str) {}
        fn remove(&self, _: &str) {
            panic!("a pending claim must use bounded removal");
        }
        fn remove_after_claim(&self, id: &str, grace: Duration) -> bool {
            assert!(grace <= Duration::from_secs(1));
            self.removals.fetch_add(1, Ordering::SeqCst);
            self.file.remove_after_claim(id, grace)
        }
        fn output(&self, _: &str, _: &[String]) {}
    }

    fn cancel_during_pending_claim(expire: bool) {
        use std::sync::mpsc::channel;

        const WAIT: Duration = Duration::from_secs(2);
        let s = setup();
        let aborted = Abort::new();
        let abort = aborted.clone();
        let expired = Arc::new(AtomicBool::new(false));
        let clock_expired = Arc::clone(&expired);
        let (started_send, started) = channel();
        let (release, release_recv) = channel();
        let (finished_send, finished) = channel();
        let queue = Arc::new(PendingClaimQueue {
            file: FileQueue {
                dir: s.dir.clone(),
                now_ms: Box::new(system_now_ms),
            },
            started: started_send,
            release: std::sync::Mutex::new(release_recv),
            finished: finished_send,
            removals: std::sync::atomic::AtomicUsize::new(0),
        });
        let deps = RunnerDeps {
            // A fractional timeout of 0.75s expires when elapsed time rounds up at 0.5s.
            now: Arc::new(move || {
                if clock_expired.load(Ordering::SeqCst) {
                    500.0
                } else {
                    0.0
                }
            }),
            queue: queue.clone(),
            ..deps(&s, "e.pending")
        };
        let params = Params {
            command: "touch ran".to_owned(),
            cwd: s.cwd.clone(),
            timeout_s: Some(0.75),
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        let (answer_send, answer) = channel();
        let runner = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let outcome = runtime.block_on(run_process(&deps, &params, Some(&abort), None));
            // A detached spawn_blocking task would still hold CLI runtime shutdown open.
            drop(runtime);
            answer_send.send(outcome).unwrap();
        });
        started.recv_timeout(WAIT).unwrap();
        if expire {
            expired.store(true, Ordering::SeqCst);
        } else {
            aborted.abort();
        }
        assert_eq!(
            answer
                .recv_timeout(WAIT)
                .expect("runner waited for the pending claim"),
            Outcome::Refused("cancelled before admission".to_owned())
        );
        assert_eq!(leftover(&s), Vec::<String>::new());
        release.send(()).unwrap();
        assert_eq!(finished.recv_timeout(WAIT).unwrap(), super::Dispatch::Gone);
        assert_eq!(leftover(&s), Vec::<String>::new());
        assert_eq!(queue.removals.load(Ordering::SeqCst), 1);
        assert!(!Path::new(&s.cwd).join("ran").exists());
        runner.join().unwrap();
    }

    #[test]
    fn abort_during_pending_claim_cleans_up_without_waiting_for_it() {
        cancel_during_pending_claim(false);
    }

    #[test]
    fn queue_deadline_during_pending_claim_cleans_up_without_waiting_for_it() {
        cancel_during_pending_claim(true);
    }

    /// Admits at once, but each `state` takes `slow` (a slow round trip to overlordd); records the calls it gets.
    #[derive(Debug)]
    struct SlowQueue {
        slow: Duration,
        calls: std::sync::Mutex<Vec<&'static str>>,
    }

    impl crate::processes::queue::Queue for SlowQueue {
        fn request(&self, _: &str, _: &crate::processes::files::Request) -> bool {
            true
        }
        fn state(&self, _: &str, _: Duration) -> crate::processes::queue::QueueState {
            std::thread::sleep(self.slow);
            crate::processes::queue::QueueState {
                admitted: true,
                cancelled: false,
                queueing: true,
            }
        }
        fn availability(&self) -> super::Availability {
            super::Availability::Legacy
        }
        fn claim_dispatch_within(&self, _: &str, _: Duration) -> Option<super::Dispatch> {
            None
        }
        fn done(&self, _: &str, _: i32) {
            self.calls.lock().unwrap().push("done");
        }
        fn cancel(&self, _: &str) {}
        fn remove(&self, _: &str) {
            self.calls.lock().unwrap().push("remove");
        }
        fn remove_after_claim(&self, id: &str, _: Duration) -> bool {
            self.remove(id);
            true
        }
        fn output(&self, _: &str, _: &[String]) {
            self.calls.lock().unwrap().push("output");
        }
    }

    #[tokio::test]
    async fn no_output_is_reported_after_the_run_is_done() {
        let s = setup();
        let queue = Arc::new(SlowQueue {
            slow: Duration::from_millis(400),
            calls: std::sync::Mutex::default(),
        });
        let watched: Arc<dyn crate::processes::queue::Queue> = queue.clone();
        let deps = RunnerDeps {
            queue: watched,
            output_every: Duration::ZERO,
            ..deps(&s, "e.r3")
        };
        let params = Params {
            command: "echo hi; sleep 0.1".to_owned(),
            cwd: s.cwd.clone(),
            timeout_s: None,
            service: false,
            port: None,
            ticket: None,
            on_move: None,
        };
        // The run ends while the watcher waits on `state`; the output it saw meanwhile must not follow `done`.
        let out = run_process(&deps, &params, None, None).await;
        assert!(matches!(out, Outcome::Ran { code: 0, .. }), "{out:?}");
        // A watcher left running would report once its `state` returns: give it that long.
        tokio::time::sleep(Duration::from_millis(600)).await;
        let calls = queue.calls.lock().unwrap().clone();
        let done = calls.iter().position(|c| *c == "done").unwrap();
        assert!(
            !calls[done..].contains(&"output"),
            "output reported after done: {calls:?}"
        );
    }
}

#[cfg(test)]
mod output_reports {
    #![allow(clippy::unwrap_used)]

    use std::time::{Duration, Instant};

    use super::OutputReports;

    #[test]
    fn output_is_reported_once_per_change_and_at_most_once_per_period() {
        let mut reports = OutputReports::new(Duration::from_secs(30));
        let t0 = Instant::now();
        assert_eq!(reports.due(None, t0), None);
        assert_eq!(reports.due(Some(""), t0), None);
        assert_eq!(
            reports.due(Some("a\nb"), t0),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        // The same tail again: nothing grew, nothing goes.
        assert_eq!(
            reports.due(Some("a\nb"), t0 + Duration::from_secs(60)),
            None
        );
        // Grown, but within the period: held until it passes.
        assert_eq!(
            reports.due(Some("a\nb\nc"), t0 + Duration::from_secs(10)),
            None
        );
        let long = (0..50)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let sent = reports
            .due(Some(&long), t0 + Duration::from_secs(31))
            .unwrap();
        assert_eq!(sent.len(), super::super::files::OUTPUT_LINES);
        assert_eq!(sent.last().map(String::as_str), Some("l49"));
    }
}
