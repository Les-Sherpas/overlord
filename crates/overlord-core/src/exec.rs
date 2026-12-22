//! The one way overlord runs a command and collects its output: captured, bounded by a timeout,
//! never an error. [`Exec`] is the injected runner; [`RealExec`] spawns, `FakeExec` (feature `fakes`) answers from a
//! script for tests.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(test, feature = "fakes"))]
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};

#[cfg(feature = "rt")]
use std::pin::Pin;

use crate::Env;

/// `RUN_TIMEOUT_MS`: the timeout of a call that names none.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(120);

/// The shell's "command not found" exit code: what a run answers when its program could not start.
pub const COMMAND_NOT_FOUND: i32 = 127;

/// How [`spawn_error`] starts the text for a bare program name not on `PATH`; [`Ran::program_missing`] reads it back.
const NOT_ON_PATH: &str = "Executable not found";
/// How [`spawn_error`] starts the text for a program path that does not exist; [`Ran::program_missing`] reads it back.
const NO_SUCH_FILE: &str = "ENOENT:";

/// A cancel signal: fired once by whoever no longer wants the answer, read by the run it was handed to.
#[derive(Clone, Debug, Default)]
pub struct Abort(Arc<AbortInner>);

#[derive(Debug, Default)]
struct AbortInner {
    fired: AtomicBool,
    #[cfg(feature = "rt")]
    notify: tokio::sync::Notify,
}

impl Abort {
    pub fn new() -> Abort {
        Abort::default()
    }

    /// Stops every run holding this signal (`AbortController#abort`).
    pub fn abort(&self) {
        self.0.fired.store(true, Ordering::SeqCst);
        #[cfg(feature = "rt")]
        self.0.notify.notify_waiters();
    }

    pub fn is_aborted(&self) -> bool {
        self.0.fired.load(Ordering::SeqCst)
    }

    /// Resolves once [`Abort::abort`] has been called, including before this was.
    #[cfg(feature = "rt")]
    pub async fn fired(&self) {
        let notified = self.0.notify.notified();
        // Registered before the check: an abort between the two still wakes it.
        if self.is_aborted() {
            return;
        }
        notified.await;
    }
}

/// Reads a child's stdout so far: `true` once the answer it waits for is there.
pub type Answered = dyn Fn(&[u8]) -> bool + Send + Sync;

/// When a child that reads requests from its stdin has answered (see [`Call::stdin_until`]).
#[derive(Clone)]
pub struct StdinUntil(pub Arc<Answered>);

impl std::fmt::Debug for StdinUntil {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StdinUntil")
    }
}

/// The child's environment: the runner's base plus these (`environ(opts.env)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallEnv {
    Add(BTreeMap<String, String>),
}

/// One command to run, with its options.
#[derive(Clone, Debug)]
pub struct Call {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// Bytes for the child's stdin; without them stdin is closed.
    pub stdin: Option<Vec<u8>>,
    /// Holds stdin open, once its bytes are written, until stdout says the child answered (`run_async` only; `run`
    /// closes it once written): a child that reads requests until its stdin ends would otherwise drop a request
    /// still being answered.
    pub stdin_until: Option<StdinUntil>,
    pub env: CallEnv,
    /// Variables removed from the child's environment, whatever the base or `env` put there.
    pub unset: Vec<String>,
    /// Keep stdout as bytes in [`Ran::raw`] instead of lossy text in [`Ran::out`].
    pub raw_out: bool,
    /// Retain at most this many bytes per output stream, while draining both pipes to completion.
    pub output_limit: Option<usize>,
    pub timeout: Duration,
    /// Stops the child when it fires: a run whose answer nobody wants any more.
    pub abort: Option<Abort>,
}

impl Call {
    /// `argv` in the runner's environment, no stdin, [`RUN_TIMEOUT`].
    pub fn new<I, S>(argv: I) -> Call
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Call {
            argv: argv.into_iter().map(Into::into).collect(),
            cwd: None,
            stdin: None,
            stdin_until: None,
            env: CallEnv::Add(BTreeMap::new()),
            unset: Vec::new(),
            raw_out: false,
            output_limit: None,
            timeout: RUN_TIMEOUT,
            abort: None,
        }
    }

    #[must_use]
    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Call {
        self.cwd = Some(dir.into());
        self
    }

    #[must_use]
    pub fn stdin(mut self, bytes: impl Into<Vec<u8>>) -> Call {
        self.stdin = Some(bytes.into());
        self
    }

    /// Stdin stays open after its bytes until `answered(stdout so far)` holds (see [`Call::stdin_until`]).
    #[must_use]
    pub fn stdin_until(mut self, answered: impl Fn(&[u8]) -> bool + Send + Sync + 'static) -> Call {
        self.stdin_until = Some(StdinUntil(Arc::new(answered)));
        self
    }

    /// One more variable on top of the environment.
    #[must_use]
    pub fn env_add(mut self, name: &str, value: impl Into<String>) -> Call {
        let CallEnv::Add(vars) = &mut self.env;
        vars.insert(name.to_owned(), value.into());
        self
    }

    /// The child does not see `name`, though the runner's environment or [`Call::env_add`] has it.
    #[must_use]
    pub fn env_remove(mut self, name: impl Into<String>) -> Call {
        self.unset.push(name.into());
        self
    }

    /// Stdout comes back as bytes in [`Ran::raw`] (a protocol whose sizes count bytes), not as text in [`Ran::out`].
    #[must_use]
    pub fn raw_out(mut self) -> Call {
        self.raw_out = true;
        self
    }

    /// Limits retained bytes separately for stdout and stderr. Check [`Ran::output_exceeded`] before using the output.
    #[must_use]
    pub fn output_limit(mut self, bytes: usize) -> Call {
        self.output_limit = Some(bytes);
        self
    }

    #[must_use]
    pub fn timeout(mut self, d: Duration) -> Call {
        self.timeout = d;
        self
    }

    #[must_use]
    pub fn abort(mut self, a: Abort) -> Call {
        self.abort = Some(a);
        self
    }
}

/// What a run left: its exit code and its output, lossy UTF-8.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
    /// Stdout as it came, when the call asked [`Call::raw_out`] (then `out` is empty); empty otherwise.
    pub raw: Vec<u8>,
    /// More than the requested byte limit was read from at least one output stream.
    pub output_exceeded: bool,
    /// True when the timeout stopped the run (the child, or a descendant still holding its output): its `code` is then
    /// whatever the stop left, not the command's answer.
    pub timed_out: bool,
    /// True when the caller's [`Abort`] stopped the child: no answer from the command either.
    pub aborted: bool,
}

impl Ran {
    /// Exit 0 with this stdout.
    pub fn ok(out: impl Into<String>) -> Ran {
        Ran {
            out: out.into(),
            ..Ran::default()
        }
    }

    /// This exit code, no output.
    pub fn code(code: i32) -> Ran {
        Ran {
            code,
            ..Ran::default()
        }
    }

    #[must_use]
    pub fn with_err(mut self, err: impl Into<String>) -> Ran {
        self.err = err.into();
        self
    }

    /// This stdout, bytes as they came (what [`Call::raw_out`] asks).
    #[must_use]
    pub fn with_raw(mut self, raw: impl Into<Vec<u8>>) -> Ran {
        self.raw = raw.into();
        self
    }

    /// True when the command never started because its program does not exist, as opposed to a program that ran and
    /// exited 127.
    pub fn program_missing(&self) -> bool {
        self.code == COMMAND_NOT_FOUND
            && (self.err.starts_with(NOT_ON_PATH) || self.err.starts_with(NO_SUCH_FILE))
    }
}

/// Runs a command, injected so a test never spawns.
pub trait Exec: Send + Sync + std::fmt::Debug {
    fn run(&self, call: &Call) -> Ran;
    #[cfg(feature = "rt")]
    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>>;
}

/// Spawns for real. The child's environment is `base` plus the call's `Add`, less its `unset`.
#[derive(Debug, Clone)]
pub struct RealExec {
    base: Env,
}

impl RealExec {
    pub fn new(base: Env) -> RealExec {
        RealExec { base }
    }

    /// The child's environment.
    fn environ(&self, call: &Call) -> BTreeMap<String, String> {
        let CallEnv::Add(extra) = &call.env;
        let mut all: BTreeMap<String, String> = self
            .base
            .vars()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        all.extend(
            extra
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        for name in &call.unset {
            all.remove(name);
        }
        all
    }

    /// The `std::process` command for `call`, every stream piped but stdin; `None` for an empty argv. `group`: the child
    /// leads a process group of its own (see [`own_group`]).
    fn command(&self, call: &Call, group: bool) -> Option<Command> {
        let (program, args) = call.argv.split_first()?;
        let environ = self.environ(call);
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(environ)
            .stdin(if call.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if group {
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
        }
        if let Some(dir) = &call.cwd {
            command.current_dir(dir);
        }
        Some(command)
    }
}

/// Whether the child leads a process group of its own, so a stop reaches its descendants too (a build's workers, a
/// backgrounded job), which would otherwise hold its pipes open and the run with them. Not while this process is its
/// terminal's foreground job: the child then stays in this group, so Ctrl-C still reaches it and a prompt on `/dev/tty`
/// (ssh's passphrase, a pinentry) can still read the terminal, which a background group cannot. A stop then reaches
/// the child alone, and the run gives up on a pipe a descendant keeps open (see [`DRAIN_GRACE`]).
fn own_group() -> bool {
    let Ok(tty) = std::fs::File::open("/dev/tty") else {
        return true;
    };
    rustix::termios::tcgetpgrp(&tty).ok() != Some(rustix::process::getpgrp())
}

/// A missing binary is a fact about this host, not a crash: [`COMMAND_NOT_FOUND`] is what callers read.
fn cannot_start(err: impl std::fmt::Display) -> Ran {
    Ran::code(COMMAND_NOT_FOUND).with_err(err.to_string())
}

/// The `code` of a run whose child started but could not be waited on: no exit status exists, and `127` would tell
/// callers the program is missing. Negative, so no real exit code or `128 + signal` can equal it.
pub const WAIT_FAILED: i32 = -1;

fn wait_failed(e: &std::io::Error) -> Ran {
    Ran::code(WAIT_FAILED).with_err(format!("waiting on the started child failed: {e}"))
}

const EMPTY_ARGV: &str = "an empty command line: nothing to run";

/// The program a call names (its first word; empty for an empty argv, which never reaches a spawn).
fn program(call: &Call) -> &str {
    call.argv.first().map_or("", String::as_str)
}

/// Why `program` could not be spawned, in the words `Bun.spawn` used, which overlord's messages keep: a bare name not on
/// `PATH`, a path that does not exist, a file that may not be executed; any other error in the OS's words.
pub(crate) fn spawn_error(program: &str, e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::NotFound if !program.contains('/') => {
            format!("{NOT_ON_PATH} in $PATH: \"{program}\"")
        }
        ErrorKind::NotFound => {
            format!("{NO_SUCH_FILE} no such file or directory, posix_spawn '{program}'")
        }
        ErrorKind::PermissionDenied => {
            format!("EACCES: permission denied, posix_spawn '{program}'")
        }
        _ => e.to_string(),
    }
}

/// The exit code, or `128 + signal` for a child a signal killed.
fn exit_code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1)
}

/// Never let a pipe block the run. Failure to configure it ends that stream, like an I/O error.
fn nonblocking<T: AsFd>(pipe: Option<T>) -> Option<T> {
    pipe.filter(|fd| rustix::io::ioctl_fionbio(fd, true).is_ok())
}

struct Capture {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl Capture {
    fn new(limit: Option<usize>) -> Self {
        Self {
            bytes: Vec::new(),
            limit: limit.unwrap_or(usize::MAX),
            exceeded: false,
        }
    }

    fn extend(&mut self, chunk: &[u8]) {
        let kept = chunk.len().min(self.limit - self.bytes.len());
        self.exceeded |= kept < chunk.len();
        if let Some(prefix) = chunk.get(..kept) {
            self.bytes.extend_from_slice(prefix);
        }
    }
}

/// Read a bounded batch so a busy pipe cannot starve the other streams or the stop sequence.
fn read_pipe(pipe: &mut Option<impl Read>, chunk: &mut [u8], capture: &mut Capture) -> bool {
    let Some(reader) = pipe.as_mut() else {
        return false;
    };
    let mut progress = false;
    for _ in 0..16 {
        match reader.read(chunk) {
            Ok(n @ 1..) => {
                capture.extend(chunk.get(..n).unwrap_or_default());
                progress = true;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            // On EOF or an error, keep what was read and close the pipe.
            Ok(_) | Err(_) => {
                *pipe = None;
                break;
            }
        }
    }
    progress
}

/// Write once, closing stdin when the input ends or the child stops accepting it.
fn write_pipe(pipe: &mut Option<(impl Write, &[u8])>) -> bool {
    let Some((writer, remaining)) = pipe.as_mut() else {
        return false;
    };
    match writer.write(remaining) {
        Ok(n @ 1..) => {
            *remaining = remaining.get(n..).unwrap_or_default();
            if remaining.is_empty() {
                *pipe = None;
            }
            true
        }
        Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => false,
        Ok(_) | Err(_) => {
            *pipe = None;
            false
        }
    }
}

/// Why the run stopped the child, if it did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Exited,
    TimedOut,
    Aborted,
}

/// How long a child stopped with SIGTERM (as Bun stops one at its timeout or abort) gets to clean up before SIGKILL.
const KILL_GRACE: Duration = Duration::from_secs(2);

/// How long the pipes get after the SIGKILL. A descendant the kill cannot reach (one that left the child's group, or
/// any while the child shares this process's: see [`own_group`]) can hold one open for ever; the run then answers with
/// what they carried so far.
const DRAIN_GRACE: Duration = Duration::from_millis(200);

/// One run's stop sequence: SIGTERM at the deadline or on abort, SIGKILL past [`KILL_GRACE`], then [`DRAIN_GRACE`]
/// more for the pipes. A run lasts until the child has exited and its pipes have closed, so a descendant still holding
/// one keeps it going, and is stopped with the child's group at the deadline even when the child itself exited.
struct Stopping {
    pid: Option<Pid>,
    /// The child leads its own process group: signals go to the whole group.
    group: bool,
    deadline: Option<Instant>,
    /// Why and when the SIGTERM went out.
    stopped: Option<(Stop, Instant)>,
    /// When the SIGKILL went out.
    killed: Option<Instant>,
    /// The run ended: nothing is left to kill when this is dropped.
    settled: bool,
}

impl Stopping {
    fn new(id: Option<u32>, group: bool, deadline: Option<Instant>) -> Stopping {
        Stopping {
            pid: id
                .and_then(|id| i32::try_from(id).ok())
                .and_then(Pid::from_raw),
            group,
            deadline,
            stopped: None,
            killed: None,
            settled: false,
        }
    }

    /// Why the run was stopped; `Exited` while it was not.
    fn stop(&self) -> Stop {
        self.stopped.map_or(Stop::Exited, |(stop, _)| stop)
    }

    /// When the sequence's next step is due, short of an abort.
    fn next(&self) -> Option<Instant> {
        match (self.stopped, self.killed) {
            (None, _) => self.deadline,
            (Some((_, at)), None) => at.checked_add(KILL_GRACE),
            (_, Some(at)) => at.checked_add(DRAIN_GRACE),
        }
    }

    /// Takes the step due at `now`, or the first on `aborted` (the caller's signal fired); `reaped`: the child's exit
    /// was collected. True once the run gives up on its pipes.
    fn advance(&mut self, now: Instant, aborted: bool, reaped: bool) -> bool {
        let due = self.next().is_some_and(|at| now >= at);
        if self.stopped.is_none() {
            let stop = if aborted {
                Stop::Aborted
            } else if due {
                Stop::TimedOut
            } else {
                return false;
            };
            self.stopped = Some((stop, now));
            self.signal(Signal::TERM, reaped);
            return false;
        }
        if self.killed.is_none() {
            // A reaped child outside a group of its own leaves nothing to kill: on to the pipes' grace.
            if due || (reaped && !self.group) {
                self.signal(Signal::KILL, reaped);
                self.killed = Some(now);
            }
            return false;
        }
        due
    }

    /// `signal` to the child's group, or to the child alone until it is reaped (a reaped child's pid may be another
    /// process's by now). A group or child already gone answers an error, ignored.
    fn signal(&self, signal: Signal, reaped: bool) {
        let Some(pid) = self.pid else {
            return;
        };
        if self.group {
            let _ = rustix::process::kill_process_group(pid, signal);
        } else if !reaped {
            let _ = rustix::process::kill_process(pid, signal);
        }
    }
}

impl Drop for Stopping {
    /// A run dropped before it ended (a future its caller stopped awaiting) kills the child's group: tokio's
    /// `kill_on_drop` reaches the child alone.
    fn drop(&mut self) {
        if !self.settled && self.group {
            self.signal(Signal::KILL, false);
        }
    }
}

/// Whether the caller's signal has fired.
fn aborted(call: &Call) -> bool {
    call.abort.as_ref().is_some_and(Abort::is_aborted)
}

fn lossy_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|invalid| String::from_utf8_lossy(invalid.as_bytes()).into_owned())
}

/// The run's answer, from how it ended. `aborted` is the signal's state at the end. `out` is text, or
/// bytes when the call asked [`Call::raw_out`].
fn ran(status: ExitStatus, stop: Stop, call: &Call, out: Capture, err: Capture) -> Ran {
    let aborted = aborted(call);
    let (text, raw) = if call.raw_out {
        (String::new(), out.bytes)
    } else {
        (lossy_text(out.bytes), Vec::new())
    };
    Ran {
        code: exit_code(status),
        out: text,
        err: lossy_text(err.bytes),
        raw,
        output_exceeded: out.exceeded || err.exceeded,
        timed_out: !aborted && stop == Stop::TimedOut,
        aborted,
    }
}

struct Captured {
    status: Option<ExitStatus>,
    out: Capture,
    err: Capture,
}

/// Own all three pipe ends here so every return, including the end of the drain grace, closes them.
fn collect(
    call: &Call,
    stopping: &mut Stopping,
    stdin: Option<impl AsFd + Write>,
    stdout: Option<impl AsFd + Read>,
    stderr: Option<impl AsFd + Read>,
    mut try_wait: impl FnMut() -> io::Result<Option<ExitStatus>>,
) -> io::Result<Captured> {
    let mut stdin = nonblocking(stdin).zip(call.stdin.as_deref().filter(|bytes| !bytes.is_empty()));
    let mut stdout = nonblocking(stdout);
    let mut stderr = nonblocking(stderr);
    let mut captured = Captured {
        status: None,
        out: Capture::new(call.output_limit),
        err: Capture::new(call.output_limit),
    };
    let mut chunk = [0_u8; 8192];
    let mut pause = Duration::from_millis(1);
    loop {
        if captured.status.is_none() {
            captured.status = try_wait()?;
        }
        let wrote = write_pipe(&mut stdin);
        let read_out = read_pipe(&mut stdout, &mut chunk, &mut captured.out);
        let read_err = read_pipe(&mut stderr, &mut chunk, &mut captured.err);
        let reaped = captured.status.is_some();
        if (reaped && stdout.is_none() && stderr.is_none())
            || stopping.advance(Instant::now(), aborted(call), reaped)
        {
            return Ok(captured);
        }
        if wrote || read_out || read_err {
            pause = Duration::from_millis(1);
        } else {
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(10));
        }
    }
}

impl Exec for RealExec {
    fn run(&self, call: &Call) -> Ran {
        let group = own_group();
        let Some(mut command) = self.command(call, group) else {
            return cannot_start(EMPTY_ARGV);
        };
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => return cannot_start(spawn_error(program(call), &e)),
        };
        let deadline = Instant::now().checked_add(call.timeout);
        let mut stopping = Stopping::new(Some(child.id()), group, deadline);
        let Captured { status, out, err } = match collect(
            call,
            &mut stopping,
            child.stdin.take(),
            child.stdout.take(),
            child.stderr.take(),
            || child.try_wait(),
        ) {
            Ok(captured) => captured,
            Err(e) => return wait_failed(&e),
        };
        // Unreaped only past the SIGKILL: the wait is short.
        let status = match status.map_or_else(|| child.wait(), Ok) {
            Ok(status) => status,
            Err(e) => return wait_failed(&e),
        };
        stopping.settled = true;
        ran(status, stopping.stop(), call, out, err)
    }

    #[cfg(feature = "rt")]
    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(async move {
            let group = own_group();
            let Some(command) = self.command(call, group) else {
                return cannot_start(EMPTY_ARGV);
            };
            let mut command = tokio::process::Command::from(command);
            command.kill_on_drop(true);
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(e) => return cannot_start(spawn_error(program(call), &e)),
            };
            let deadline = Instant::now().checked_add(call.timeout);
            let mut stopping = Stopping::new(child.id(), group, deadline);
            let stdin = child.stdin.take();
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let mut out = Capture::new(call.output_limit);
            let mut err = Capture::new(call.output_limit);
            let mut status = None;
            let answered = tokio::sync::Notify::new();
            {
                let write = async {
                    use tokio::io::AsyncWriteExt;
                    if let (Some(mut stdin), Some(bytes)) = (stdin, call.stdin.as_deref()) {
                        // A child that exits without reading its stdin closes the pipe: not the run's failure.
                        let _ = stdin.write_all(bytes).await;
                        if call.stdin_until.is_some() {
                            let _ = stdin.flush().await;
                            answered.notified().await;
                        }
                    }
                };
                let reading_out = read_into(stdout, &mut out, call.stdin_until.as_ref(), &answered);
                let reading_err = read_into(stderr, &mut err, None, &answered);
                tokio::pin!(write, reading_out, reading_err);
                let (mut writing, mut out_open, mut err_open) = (true, true, true);
                loop {
                    if status.is_some() && !out_open && !err_open {
                        break;
                    }
                    let next = stopping.next();
                    tokio::select! {
                        waited = child.wait(), if status.is_none() => match waited {
                            Ok(waited) => status = Some(waited),
                            Err(e) => return wait_failed(&e),
                        },
                        () = &mut reading_out, if out_open => out_open = false,
                        () = &mut reading_err, if err_open => err_open = false,
                        () = &mut write, if writing => writing = false,
                        () = fired(call.abort.as_ref()), if stopping.stop() == Stop::Exited => {}
                        () = sleep_until(next) => {}
                    }
                    if stopping.advance(Instant::now(), aborted(call), status.is_some()) {
                        break;
                    }
                }
            }
            // Unreaped only past the SIGKILL: the wait is short.
            let status = match status {
                Some(status) => Ok(status),
                None => child.wait().await,
            };
            stopping.settled = true;
            match status {
                Ok(status) => ran(status, stopping.stop(), call, out, err),
                Err(e) => wait_failed(&e),
            }
        })
    }
}

/// Drains a pipe to EOF, retaining the captured prefix. With `until`, release stdin when it holds the answer or
/// the capture fills and can no longer collect the answer.
#[cfg(feature = "rt")]
async fn read_into(
    pipe: Option<impl tokio::io::AsyncRead + Unpin>,
    capture: &mut Capture,
    until: Option<&StdinUntil>,
    answered: &tokio::sync::Notify,
) {
    use tokio::io::AsyncReadExt;
    let Some(mut pipe) = pipe else {
        return;
    };
    let mut chunk = [0_u8; 8192];
    let mut told = false;
    while let Ok(n @ 1..) = pipe.read(&mut chunk).await {
        capture.extend(chunk.get(..n).unwrap_or_default());
        if !told && until.is_some_and(|until| capture.exceeded || (until.0)(&capture.bytes)) {
            told = true;
            answered.notify_one();
        }
    }
}

/// Resolves when `abort` fires; never without one.
#[cfg(feature = "rt")]
async fn fired(abort: Option<&Abort>) {
    match abort {
        Some(abort) => abort.fired().await,
        None => std::future::pending().await,
    }
}

/// Resolves at `at`; never without one.
#[cfg(feature = "rt")]
async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await,
        None => std::future::pending().await,
    }
}

/// Answers from a script: the first rule whose text is a substring of `argv.join(" ")`, else `otherwise`, else
/// [`COMMAND_NOT_FOUND`]. Records every call, so a test can prove what ran and what did not.
#[cfg(any(test, feature = "fakes"))]
#[derive(Debug, Default)]
pub struct FakeExec {
    script: Vec<(String, Ran)>,
    otherwise: Option<Ran>,
    calls: Mutex<Vec<Call>>,
}

#[cfg(any(test, feature = "fakes"))]
impl FakeExec {
    pub fn new() -> FakeExec {
        FakeExec::default()
    }

    /// Answers `ran` to a call whose command line contains `contains`; rules are tried in the order added.
    #[must_use]
    pub fn on(mut self, contains: &str, ran: Ran) -> FakeExec {
        self.script.push((contains.to_owned(), ran));
        self
    }

    /// Answers `ran` to a call no rule matches.
    #[must_use]
    pub fn otherwise(mut self, ran: Ran) -> FakeExec {
        self.otherwise = Some(ran);
        self
    }

    /// Every call, in order.
    pub fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(any(test, feature = "fakes"))]
impl Exec for FakeExec {
    fn run(&self, call: &Call) -> Ran {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call.clone());
        let line = call.argv.join(" ");
        self.script
            .iter()
            .find(|(contains, _)| line.contains(contains.as_str()))
            .map(|(_, ran)| ran.clone())
            .or_else(|| self.otherwise.clone())
            .unwrap_or_else(|| {
                Ran::code(COMMAND_NOT_FOUND)
                    .with_err(format!("fake exec: nothing scripted for {line}"))
            })
    }

    #[cfg(feature = "rt")]
    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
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
    //! The TS suite's four `run` cases, each through `run` and, under `rt`, `run_async`, plus new cases:
    //! `env_remove` and `raw_out`, `FakeExec`'s matching, and Bun's spawn-error texts.

    use super::{Abort, Call, Exec, KILL_GRACE, Ran, RealExec};
    use crate::Env;
    use std::time::{Duration, Instant};

    fn exec() -> RealExec {
        RealExec::new(Env::for_tests())
    }

    /// Runs `call` through `run`, and under `rt` through `run_async` too; both answers.
    fn both(call: &Call) -> Vec<Ran> {
        let sync = exec().run(call);
        #[cfg(feature = "rt")]
        {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            vec![sync, runtime.block_on(exec().run_async(call))]
        }
        #[cfg(not(feature = "rt"))]
        vec![sync]
    }

    #[test]
    fn sync_capture_returns_partial_output_and_closes_pipes_at_drain_grace() {
        use std::io::{ErrorKind, Read, Write, pipe};
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;

        let (stdout, mut held_stdout) = pipe().unwrap();
        let (stderr, mut held_stderr) = pipe().unwrap();
        held_stdout.write_all(b"partial out").unwrap();
        held_stderr.write_all(b"partial err").unwrap();

        let (mut held_stdin, mut stdin) = pipe().unwrap();
        rustix::io::ioctl_fionbio(&stdin, true).unwrap();
        for chunk in [&[b'x'; 8192][..], b"x"] {
            loop {
                if let Err(e) = stdin.write_all(chunk) {
                    assert_eq!(e.kind(), ErrorKind::WouldBlock);
                    break;
                }
            }
        }

        // No process is needed: simulate one already reaped with descendants holding all three other ends.
        // On a blocking regression, timing out and dropping those ends also releases the test thread.
        let (send, receive) = std::sync::mpsc::channel();
        let run = std::thread::spawn(move || {
            let call = Call::new(["synthetic"]).stdin(b"pending".as_slice());
            let mut stopping = super::Stopping::new(None, false, Some(Instant::now()));
            let captured = super::collect(
                &call,
                &mut stopping,
                Some(stdin),
                Some(stdout),
                Some(stderr),
                || Ok(Some(ExitStatus::from_raw(0))),
            )
            .unwrap();
            send.send(super::ran(
                captured.status.unwrap(),
                stopping.stop(),
                &call,
                captured.out,
                captured.err,
            ))
        });

        let ran = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        run.join().unwrap().unwrap();
        assert_eq!((ran.code, ran.timed_out), (0, true));
        assert_eq!(ran.out, "partial out");
        assert_eq!(ran.err, "partial err");
        for mut writer in [held_stdout, held_stderr] {
            assert_eq!(
                writer.write(b"x").unwrap_err().kind(),
                ErrorKind::BrokenPipe
            );
        }
        rustix::io::ioctl_fionbio(&held_stdin, true).unwrap();
        let mut input = Vec::new();
        held_stdin.read_to_end(&mut input).unwrap();
        assert!(!input.is_empty() && input.iter().all(|&byte| byte == b'x'));
    }

    #[test]
    fn a_capture_at_its_limit_keeps_both_complete_streams() {
        let call = Call::new(["sh", "-c", "printf abcd; printf efgh >&2"])
            .output_limit(4)
            .raw_out();
        for ran in both(&call) {
            assert_eq!(ran.code, 0);
            assert!(!ran.output_exceeded);
            assert_eq!(ran.raw, b"abcd");
            assert_eq!(ran.err, "efgh");
        }
    }

    #[test]
    fn a_capture_overflow_keeps_the_prefix_and_drains_each_pipe() {
        for stream in ["out", "err", "both"] {
            // Each noisy pipe writes more than a pipe buffer; wait makes truncation of the writer visible.
            let script = r#"
                set -e
                printf abcd; printf efgh >&2
                if [ "$1" != err ]; then dd if=/dev/zero bs=16384 count=16 2>/dev/null & out=$!; fi
                if [ "$1" != out ]; then dd if=/dev/zero bs=16384 count=16 >&2 2>/dev/null & err=$!; fi
                if [ "$1" != err ]; then wait "$out"; fi
                if [ "$1" != out ]; then wait "$err"; fi
            "#;
            let call = Call::new(["sh", "-c", script, "capture", stream])
                .output_limit(4)
                .raw_out()
                .timeout(Duration::from_secs(3));
            for ran in both(&call) {
                assert_eq!(ran.code, 0, "{stream}");
                assert!(!ran.timed_out, "{stream}");
                assert!(ran.output_exceeded, "{stream}");
                assert_eq!(ran.raw, b"abcd", "{stream}");
                assert_eq!(ran.err, "efgh", "{stream}");
            }
        }
    }

    #[test]
    fn feeds_input_to_the_childs_stdin() {
        for ran in both(&Call::new(["cat"]).stdin("hello\n")) {
            assert_eq!(ran.code, 0);
            assert_eq!(ran.out, "hello\n");
            assert!(!ran.timed_out);
        }
    }

    /// A child that reads requests until its stdin ends keeps stdin until it answered, then sees it end.
    #[cfg(feature = "rt")]
    #[test]
    fn stdin_until_holds_stdin_open_until_the_childs_answer_then_closes_it() {
        let script = "read l; (sleep 0.3; echo answered) & cat >/dev/null; echo eof; wait";
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let held = Call::new(["sh", "-c", script])
            .stdin("request\n")
            .stdin_until(|out| out.windows(8).any(|w| w == b"answered"))
            .timeout(Duration::from_secs(5));
        let ran = runtime.block_on(exec().run_async(&held));
        assert_eq!(ran.out, "answered\neof\n");
        let closed = Call::new(["sh", "-c", script])
            .stdin("request\n")
            .timeout(Duration::from_secs(5));
        let ran = runtime.block_on(exec().run_async(&closed));
        assert_eq!(ran.out, "eof\nanswered\n", "without it, stdin ends at once");
    }

    #[test]
    fn kills_a_child_at_its_timeout_and_says_so() {
        for ran in both(&Call::new(["sleep", "5"]).timeout(Duration::from_millis(100))) {
            assert!(ran.timed_out);
            assert_ne!(ran.code, 0);
        }
    }

    /// Bun stops a child with SIGTERM: `sleep` answers 143, and a child that traps it cleans up and keeps its code.
    #[test]
    fn a_timeout_sends_sigterm_so_the_child_can_clean_up() {
        for ran in both(&Call::new(["sleep", "5"]).timeout(Duration::from_millis(100))) {
            assert_eq!(ran.code, 143);
        }
        // The backgrounded `sleep` writes nowhere: the output is the trap's alone.
        let trap = "trap 'echo cleaned; exit 7' TERM; sleep 5 >/dev/null 2>&1 & wait";
        for ran in both(&Call::new(["sh", "-c", trap]).timeout(Duration::from_millis(100))) {
            assert_eq!(
                (ran.code, ran.out.as_str(), ran.timed_out),
                (7, "cleaned\n", true)
            );
        }
    }

    /// A descendant that inherited the child's output (a build's workers) does not hold the run past its timeout,
    /// whether the child waits for it or exited already: what came before the stop is the output.
    #[test]
    fn a_timeout_bounds_a_run_whose_descendant_holds_its_output() {
        for (script, out) in [
            ("sleep 5 & wait", ""),
            ("sleep 5 & echo started", "started\n"),
        ] {
            let call = Call::new(["sh", "-c", script]).timeout(Duration::from_millis(100));
            let started = Instant::now();
            for ran in both(&call) {
                assert_eq!((ran.out.as_str(), ran.timed_out), (out, true), "{script}");
            }
            let took = started.elapsed();
            assert!(
                took < KILL_GRACE + Duration::from_secs(1),
                "{script}: {took:?}"
            );
        }
    }

    /// A child that ignores SIGTERM gets SIGKILL once `KILL_GRACE` has passed: the run ends, 137.
    #[test]
    fn a_child_ignoring_sigterm_is_killed_after_the_grace() {
        let call =
            Call::new(["sh", "-c", "trap '' TERM; sleep 5"]).timeout(Duration::from_millis(100));
        let started = Instant::now();
        let runs = both(&call);
        let took = started.elapsed();
        for ran in &runs {
            assert_eq!((ran.code, ran.timed_out), (137, true));
        }
        let bound = (KILL_GRACE + Duration::from_secs(1)) * u32::try_from(runs.len()).unwrap();
        assert!(took < bound, "{took:?}");
    }

    #[test]
    fn a_large_output_is_read_whole() {
        let call = Call::new(["sh", "-c", "head -c 1048576 /dev/zero | tr '\\0' a"]);
        for ran in both(&call) {
            assert_eq!((ran.code, ran.out.len()), (0, 1_048_576));
            assert!(ran.out.bytes().all(|b| b == b'a'));
        }
    }

    #[test]
    fn stops_a_child_when_its_signal_fires_and_says_aborted_not_timed_out() {
        let abort = Abort::new();
        let call = Call::new(["sleep", "30"]).abort(abort.clone());
        let firing = std::thread::spawn(move || abort.abort());
        let ran = exec().run(&call);
        firing.join().unwrap();
        assert!(ran.aborted);
        assert!(!ran.timed_out);
        assert_ne!(ran.code, 0);
    }

    #[cfg(feature = "rt")]
    #[test]
    fn stops_an_async_child_when_its_signal_fires() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let abort = Abort::new();
        let call = Call::new(["sleep", "30"]).abort(abort.clone());
        let exec = exec();
        let ran = runtime.block_on(async {
            let running = exec.run_async(&call);
            let firing = std::thread::spawn(move || abort.abort());
            let ran = running.await;
            firing.join().unwrap();
            ran
        });
        assert!(ran.aborted);
        assert!(!ran.timed_out);
        assert_ne!(ran.code, 0);
    }

    #[test]
    fn answers_127_for_a_binary_it_cannot_start() {
        for ran in both(&Call::new(["overlord-no-such-binary-xyz"])) {
            assert_eq!(ran.code, 127);
            assert_eq!(ran.out, "");
            assert!(!ran.timed_out);
            assert_eq!(
                ran.err,
                "Executable not found in $PATH: \"overlord-no-such-binary-xyz\""
            );
        }
    }

    #[test]
    fn a_wait_error_on_a_started_child_is_not_a_missing_program() {
        let ran = super::wait_failed(&std::io::Error::from_raw_os_error(10));
        assert_eq!(ran.code, super::WAIT_FAILED);
        assert!(!ran.program_missing());
        assert!(
            ran.err.starts_with("waiting on the started child failed: "),
            "{}",
            ran.err
        );
    }

    #[test]
    fn raw_out_keeps_stdout_bytes_a_text_capture_would_lose() {
        let call = Call::new(["printf", r"a\377\000b"]);
        for ran in both(&call) {
            assert_eq!(ran.out, "a\u{fffd}\0b");
            assert_eq!(ran.raw, b"");
        }
        for ran in both(&call.raw_out()) {
            assert_eq!(ran.raw, b"a\xff\0b");
            assert_eq!(ran.out, "");
        }
    }

    #[test]
    fn only_a_program_that_does_not_exist_is_missing() {
        for ran in both(&Call::new(["overlord-no-such-binary-xyz"])) {
            assert!(ran.program_missing());
        }
        for ran in both(&Call::new(["sh", "-c", "echo boom >&2; exit 127"])) {
            assert_eq!(ran.code, 127);
            assert!(!ran.program_missing());
        }
    }
}
