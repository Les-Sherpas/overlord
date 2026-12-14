//! `overlord node exec` (`node_exec`): one command the central runs on a node directly, with no session: the central
//! sends an `exec` frame on the node's uplink and waits for its `exec_result` (exit code, the first
//! [`EXEC_OUTPUT_MAX_BYTES`] of stdout and of stderr, how long it ran). No model, no omp: the node's overlordd runs it.
//!
//! - Central side: [`Execs`], the runs waiting for their `exec_result` by request id ([`super::link::Links::exec`]
//!   sends the `exec` and waits on it).
//! - Node side: [`NodeExecs`] runs each `exec` ([`run`]) beside the node's other frames
//!   ([`super::session::NodeSessions`]), at most [`EXECS_MAX`] at a time, and answers its `exec_result`.
//!
//! What it runs as: the node daemon's user, never root (a node daemon running as root runs nothing), in a process group
//! of its own, its stdin the request's text or empty, with the node daemon's environment less `SUDO_ASKPASS`. No
//! terminal is given to it and no password prompt is set up, so a `sudo` asking for a password cannot be answered;
//! nothing here raises a privilege. A machine change that needs one goes through an approval (`node_ask_approval`,
//! [`super::approval`]).
//!
//! Its timeout stops the whole group: SIGTERM, then SIGKILL past [`KILL_GRACE`]. A process the command left running in
//! the background survives its normal exit; what it writes afterwards is not read ([`DRAIN_GRACE`]), so it should
//! redirect its output. The CLI's own wait is `client.verb-timeout-seconds` (600 s by default): a command near the
//! 600 s maximum can outlast it.

use std::collections::BTreeMap;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use overlord_core::Env;
use overlord_node_proto::{
    EXEC_ARGV_MAX_BYTES, EXEC_OUTPUT_MAX_BYTES, EXEC_STDIN_MAX_BYTES, EXEC_TIMEOUT_MAX_S, ExecBody,
    ExecResultBody, NodeId,
};
use rustix::process::{Pid, Signal};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::oneshot;

/// How long the central waits for an `exec_result` past the run's own `timeout_s`: the node's stop, its drain and the
/// frame's way back.
pub const EXEC_ANSWER_GRACE: Duration = Duration::from_secs(30);
/// How many `exec`s a node runs at once; past it one is answered as not run.
pub const EXECS_MAX: usize = 8;
/// How long a group stopped at its timeout gets after SIGTERM before SIGKILL.
pub const KILL_GRACE: Duration = Duration::from_secs(2);
/// How long the output pipes get once the command exited: a background process still holding one is not waited for.
pub const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Why `exec` cannot run as it is, checked by the central before it sends one and by the node before it runs one; `None`
/// when it can.
pub fn exec_problem(exec: &ExecBody) -> Option<String> {
    let Some(program) = exec.argv.first() else {
        return Some("an empty command: give a shell command (`cmd`) or a program and its arguments (`argv`)".to_owned());
    };
    if program.is_empty() {
        return Some("the program (argv's first word) is empty".to_owned());
    }
    let bytes: usize = exec.argv.iter().map(String::len).sum();
    if bytes > EXEC_ARGV_MAX_BYTES {
        return Some(format!(
            "the command is {bytes} bytes; at most {EXEC_ARGV_MAX_BYTES}: put a long script in a file on the node, or pass it as stdin"
        ));
    }
    if exec.argv.iter().any(|word| word.contains('\0')) {
        return Some("the command holds a NUL byte, which no argv can carry".to_owned());
    }
    if !(1..=EXEC_TIMEOUT_MAX_S).contains(&exec.timeout_s) {
        return Some(format!(
            "timeout {} s; it is 1 to {EXEC_TIMEOUT_MAX_S} s",
            exec.timeout_s
        ));
    }
    if let Some(stdin) = &exec.stdin
        && stdin.len() > EXEC_STDIN_MAX_BYTES
    {
        return Some(format!(
            "stdin is {} bytes; at most {EXEC_STDIN_MAX_BYTES}",
            stdin.len()
        ));
    }
    if let Some(cwd) = &exec.cwd
        && !Path::new(cwd).is_absolute()
    {
        return Some(format!(
            "cwd {cwd:?} is not an absolute path on the node, e.g. /Users/loup/code"
        ));
    }
    None
}

/// The central's `exec`s waiting for their `exec_result`, by request id, each with the node it was sent to.
#[derive(Debug, Default)]
pub struct Execs {
    waiting: Mutex<BTreeMap<String, (NodeId, oneshot::Sender<ExecResultBody>)>>,
}

impl Execs {
    fn waiting(
        &self,
    ) -> MutexGuard<'_, BTreeMap<String, (NodeId, oneshot::Sender<ExecResultBody>)>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for `node`'s answer to `request`: taken before the `exec` leaves, so no answer can come before anyone
    /// listens for it.
    pub fn wait(&self, node: &NodeId, request: &str) -> oneshot::Receiver<ExecResultBody> {
        let (tx, rx) = oneshot::channel();
        self.waiting()
            .insert(request.to_owned(), (node.clone(), tx));
        rx
    }

    /// Nobody waits for `request` any more: its `exec` was refused, or its answer is late.
    pub fn forget(&self, request: &str) {
        self.waiting().remove(request);
    }

    /// `node` is gone (revoked): every run waiting on it fails now, rather than at its timeout.
    pub fn forget_node(&self, node: &NodeId) {
        self.waiting().retain(|_, (of, _)| of != node);
    }

    /// `node`'s answer: handed to whoever waits for its request. Refused for a request nobody waits for (answered,
    /// timed out) or one sent to another node, which never answers for it.
    pub fn answered(&self, node: &NodeId, result: ExecResultBody) -> Result<(), String> {
        let mut waiting = self.waiting();
        match waiting.get(&result.request) {
            None => Err(format!(
                "exec_result {}: no exec waits for it (answered already, or past its timeout)",
                result.request
            )),
            Some((of, _)) if of != node => Err(format!(
                "exec_result {}: that exec was sent to node {}, not to this one",
                result.request, of.0
            )),
            Some(_) => {
                if let Some((_, tx)) = waiting.remove(&result.request) {
                    let _ = tx.send(result);
                }
                Ok(())
            }
        }
    }
}

/// One output stream as it is read: its first [`EXEC_OUTPUT_MAX_BYTES`], and whether more came.
#[derive(Debug, Default)]
struct Captured {
    bytes: Vec<u8>,
    truncated: bool,
}

/// Read `pipe` to its end into `into`, keeping its first [`EXEC_OUTPUT_MAX_BYTES`] and dropping the rest, so a command
/// that prints without end holds no more than that of the node's memory.
async fn capture(mut pipe: impl AsyncRead + Unpin, into: Arc<Mutex<Captured>>) {
    let mut chunk = vec![0_u8; 64 * 1024];
    loop {
        let n = match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        let mut captured = into.lock().unwrap_or_else(PoisonError::into_inner);
        let room = EXEC_OUTPUT_MAX_BYTES.saturating_sub(captured.bytes.len());
        let kept = n.min(room);
        captured
            .bytes
            .extend_from_slice(chunk.get(..kept).unwrap_or_default());
        if kept < n {
            captured.truncated = true;
        }
    }
}

/// A stream's capture once the command ended: what it read within [`DRAIN_GRACE`], the pipe dropped after that.
async fn drained(
    reader: Option<tokio::task::JoinHandle<()>>,
    captured: &Arc<Mutex<Captured>>,
) -> (String, bool) {
    if let Some(mut reader) = reader
        && tokio::time::timeout(DRAIN_GRACE, &mut reader)
            .await
            .is_err()
    {
        reader.abort();
    }
    let captured = std::mem::take(&mut *captured.lock().unwrap_or_else(PoisonError::into_inner));
    (
        String::from_utf8_lossy(&captured.bytes).into_owned(),
        captured.truncated,
    )
}

/// Signal `pid`'s process group; one already gone is no error.
fn signal_group(pid: Option<Pid>, signal: Signal) {
    if let Some(pid) = pid
        && let Err(e) = rustix::process::kill_process_group(pid, signal)
        && e != rustix::io::Errno::SRCH
    {
        tracing::warn!("node exec: signal the group of {pid:?}: {e}");
    }
}

/// An `exec_result` for a command that did not run, and why.
fn not_run(exec: &ExecBody, started: Instant, why: String) -> ExecResultBody {
    ExecResultBody {
        request: exec.request.clone(),
        exit_code: None,
        signal: None,
        timed_out: false,
        stdout: String::new(),
        stdout_truncated: false,
        stderr: String::new(),
        stderr_truncated: false,
        duration_ms: elapsed_ms(started),
        not_run: Some(why),
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The node's end: the `exec`s it runs now, at most [`EXECS_MAX`], with the node daemon's environment.
#[derive(Debug)]
pub struct NodeExecs {
    env: Env,
    /// Where a command that names no `cwd` runs: the node daemon's user's home.
    home: PathBuf,
    running: AtomicUsize,
}

/// One running `exec`, counted while it lives.
struct Running<'a>(&'a AtomicUsize);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl NodeExecs {
    pub fn new(env: Env) -> NodeExecs {
        let home = env.home();
        NodeExecs {
            env,
            home,
            running: AtomicUsize::new(0),
        }
    }

    /// Run `exec` ([`run`]): its `exec_result`. Past [`EXECS_MAX`] running ones it is not run, and the result says why.
    pub async fn answer(&self, exec: &ExecBody) -> ExecResultBody {
        let admitted = self
            .running
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < EXECS_MAX).then_some(n + 1)
            })
            .is_ok();
        if !admitted {
            return not_run(
                exec,
                Instant::now(),
                format!(
                    "{EXECS_MAX} commands already run on this node: wait for one to end, then run it again"
                ),
            );
        }
        let _running = Running(&self.running);
        run(exec, &self.env, &self.home).await
    }
}

/// Run `exec` on this machine, as this process's user, with `env` less `SUDO_ASKPASS`, in its `cwd` or else `home`:
/// its `exec_result`. Never an error: what kept it from running is the result's `not_run`.
pub async fn run(exec: &ExecBody, env: &Env, home: &Path) -> ExecResultBody {
    let started = Instant::now();
    if let Some(problem) = exec_problem(exec) {
        return not_run(exec, started, problem);
    }
    if rustix::process::geteuid().is_root() {
        return not_run(
            exec,
            started,
            "this node's daemon runs as root, and `node exec` never runs a command as root: run the node daemon as \
             its user"
                .to_owned(),
        );
    }
    let cwd = exec.cwd.as_deref().map_or(home, Path::new);
    if !cwd.is_dir() {
        return not_run(
            exec,
            started,
            format!("cwd {} is not a directory on this node", cwd.display()),
        );
    }
    let Some((program, args)) = exec.argv.split_first() else {
        return not_run(exec, started, "an empty command".to_owned());
    };
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env.vars().filter(|(name, _)| *name != "SUDO_ASKPASS"))
        .stdin(if exec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return not_run(exec, started, format!("{program} did not start: {e}")),
    };
    let group = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw);
    if let (Some(text), Some(mut stdin)) = (&exec.stdin, child.stdin.take()) {
        let bytes = text.clone().into_bytes();
        // Its own task: a command that does not read its stdin must not hold the run.
        tokio::spawn(async move {
            let _ = stdin.write_all(&bytes).await;
        });
    }
    let (out, err) = (
        Arc::new(Mutex::new(Captured::default())),
        Arc::new(Mutex::new(Captured::default())),
    );
    let out_reader = child
        .stdout
        .take()
        .map(|pipe| tokio::spawn(capture(pipe, Arc::clone(&out))));
    let err_reader = child
        .stderr
        .take()
        .map(|pipe| tokio::spawn(capture(pipe, Arc::clone(&err))));
    let timeout = Duration::from_secs(u64::from(exec.timeout_s));
    let (status, timed_out) = if let Ok(status) = tokio::time::timeout(timeout, child.wait()).await
    {
        (status, false)
    } else {
        signal_group(group, Signal::TERM);
        let status = if let Ok(status) = tokio::time::timeout(KILL_GRACE, child.wait()).await {
            status
        } else {
            signal_group(group, Signal::KILL);
            child.wait().await
        };
        // The command is gone; what of its group ignored the SIGTERM is not.
        signal_group(group, Signal::KILL);
        (status, true)
    };
    let (stdout, stdout_truncated) = drained(out_reader, &out).await;
    let (stderr, stderr_truncated) = drained(err_reader, &err).await;
    let (exit_code, signal) = match status {
        Ok(status) => ended(status),
        Err(e) => {
            tracing::warn!("node exec {}: its exit was not read: {e}", exec.request);
            (None, None)
        }
    };
    ExecResultBody {
        request: exec.request.clone(),
        exit_code,
        signal,
        timed_out,
        stdout,
        stdout_truncated,
        stderr,
        stderr_truncated,
        duration_ms: elapsed_ms(started),
        not_run: None,
    }
}

/// Its exit code, or the signal that ended it.
fn ended(status: ExitStatus) -> (Option<i32>, Option<i32>) {
    (status.code(), status.signal())
}

#[cfg(test)]
mod tests;
