//! `overlord node exec` (`node_exec`): one command the central runs on a node directly, with no session: the central
//! sends an `exec` frame on the node's uplink and waits for its `exec_result` (exit code, the first
//! [`EXEC_OUTPUT_MAX_BYTES`] of stdout and of stderr, how long it ran). No model, no omp: the node's overlordd runs it.
//!
//! - Central side: [`Execs`], the runs waiting for their `exec_result` by request id ([`super::link::Links::exec`]
//!   sends the `exec` and waits on it).
//! - Node side: [`NodeExecs`] decides each `exec`, then runs it ([`run`]) beside the node's other frames
//!   ([`super::session::NodeSessions`]), at most [`EXECS_MAX`] at a time, and answers its `exec_result`.
//!
//! The node decides, never the central (security finding NODE-1), before anything spawns ([`NodeExecs::answer`]):
//!
//! 1. `nodes.exec` in the node's own `overlordd.json` ([`crate::config::daemon::NODE_EXEC`], [`ExecMode`]): `off`
//!    refuses every `exec`; `unattended` runs every `exec` with no confirm; `approve`, the default, goes on. A value it
//!    cannot read refuses.
//! 2. The read-only allowlist ([`READ_ONLY`]) runs unattended: the argv form only, a bare program name it lists, only
//!    the flags it lists for it, no stdin; the program is taken from [`SYSTEM_BIN`] only.
//! 3. Anything else runs only once the user approved it on the node itself ([`super::local_approval`]): a dialog
//!    showing the full argv, its directory, its stdin and that the central asked for it, then Touch ID or the Mac
//!    password. A node with no such confirm (no Mac helper socket) runs the allowlist alone.
//!
//! The central changes `nodes.exec` only by asking the node (`exec_mode`, [`NodeExecs::set_mode`]): a change up
//! [`ExecMode`]'s order (more runs unattended) is written only once the user approved it in the same confirm; a change
//! down is written at once. Either way the node's audit log records it.
//!
//! Each `exec` leaves its lines in the node's own audit log ([`EXEC_AUDIT`] in its state directory, `0600`), out of
//! the central's reach: a `refused` line, or a `started` line before the command spawns and an `ended` line after. A
//! `started` line that cannot be written runs nothing.
//!
//! What it runs as: the node daemon's user, never root (a node daemon running as root runs nothing), in a process group
//! of its own, its stdin the request's text or empty, with the node daemon's environment less what [`withheld`] names
//! (`SUDO_ASKPASS`, the password managers' session tokens). No
//! terminal is given to it and no password prompt is set up, so a `sudo` asking for a password cannot be answered;
//! nothing here raises a privilege. A machine change that needs one goes through an approval (`node_ask_approval`,
//! [`super::approval`]).
//!
//! Its timeout stops the whole group: SIGTERM, then SIGKILL past [`KILL_GRACE`]. A process the command left running in
//! the background survives its normal exit; what it writes afterwards is not read ([`DRAIN_GRACE`]), so it should
//! redirect its output. The CLI's own wait is `client.verb-timeout-seconds` (600 s by default): a command near the
//! 600 s maximum, or one whose confirm took long, can outlast it.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use overlord_core::Env;
use overlord_node_proto::{
    EXEC_ARGV_MAX_BYTES, EXEC_OUTPUT_MAX_BYTES, EXEC_STDIN_MAX_BYTES, EXEC_TIMEOUT_MAX_S, ExecBody,
    ExecMode, ExecModeBody, ExecModeResultBody, ExecResultBody, NodeId,
};
use rustix::process::{Pid, Signal};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::oneshot;

use super::local_approval::{Confirmed, NodeLocal, visible};

/// How long the node's confirm of one `exec` waits for the user.
pub const EXEC_CONFIRM_WITHIN: Duration = Duration::from_secs(120);
/// What the central allows past the run's own `timeout_s` and the confirm for the run's stop ([`KILL_GRACE`]), its
/// drain ([`DRAIN_GRACE`]) and the `exec_result` frame's way back, with room to spare.
pub const EXEC_RETURN_MARGIN: Duration = Duration::from_secs(30);
/// How long the central waits for an `exec_result` past the run's own `timeout_s`: the node's confirm
/// ([`EXEC_CONFIRM_WITHIN`]) and [`EXEC_RETURN_MARGIN`].
pub const EXEC_ANSWER_GRACE: Duration =
    Duration::from_secs(EXEC_RETURN_MARGIN.as_secs() + EXEC_CONFIRM_WITHIN.as_secs());
/// The node's `exec` audit log, one JSON object per line, in the node's state directory.
pub const EXEC_AUDIT: &str = "node-exec-audit.jsonl";
/// The dialog's title for an `exec`.
const EXEC_CONFIRM_TITLE: &str = "Overlord: run a command on this computer?";
/// The dialog's title for an `exec_mode` that lets more run unattended.
const MODE_CONFIRM_TITLE: &str = "Overlord: let the central run commands here without asking?";

/// The only directories an allowlisted program is taken from: the system's, never a directory of the daemon's `PATH`
/// a process of the node's user could write to.
pub const SYSTEM_BIN: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// One program `node exec` runs with no confirm, and the only arguments it takes: flags, never an operand.
#[derive(Debug, Clone, Copy)]
pub struct ReadOnly {
    pub program: &'static str,
    /// Each argument must be one of these, word for word.
    pub flags: &'static [&'static str],
    /// Whether an argument starting with `+` (`date`'s output format) is taken too.
    pub format: bool,
}

/// What `node exec` runs unattended: programs that report the machine's state, take no file or path operand and run
/// nothing, each with only the flags listed. Everything else asks the node's confirm, and these kinds are left out on
/// purpose:
/// - file readers and listers (`cat`, `head`, `tail`, `less`, `grep`, `find`, `ls`, `stat`): they read or list any path
///   the node's user can, `~/.ssh` and the keychains included;
/// - environment dumpers (`env`, `printenv`): the daemon's environment may hold a password manager's session token;
/// - process listers (`ps`, `pgrep`, `lsof`): another process's argv or open files can carry a token;
/// - secret and preference stores (`security`, `defaults`, `sysctl`): the keychain, app preferences, kernel state;
/// - interpreters and launchers (`sh`, `bash`, `python3`, `osascript`, `open`, `git`, `xargs`): they run anything;
/// - path lookups (`which`, `whereis`): they take operands, and probe the file system by name.
///
/// `date` sets the clock only as root, and `hostname` renames the machine only as root: a node daemon running as root
/// runs nothing, and neither takes an operand here.
pub const READ_ONLY: [ReadOnly; 9] = [
    ReadOnly {
        program: "uname",
        flags: &["-a", "-s", "-n", "-r", "-v", "-m", "-p", "-o", "-i"],
        format: false,
    },
    ReadOnly {
        program: "sw_vers",
        flags: &[
            "-productName",
            "-productVersion",
            "-buildVersion",
            "--productName",
            "--productVersion",
            "--productVersionExtra",
            "--buildVersion",
        ],
        format: false,
    },
    ReadOnly {
        program: "hostname",
        flags: &["-s", "-f"],
        format: false,
    },
    ReadOnly {
        program: "whoami",
        flags: &[],
        format: false,
    },
    ReadOnly {
        program: "id",
        flags: &["-u", "-g", "-G", "-n", "-p", "-un", "-gn", "-Gn"],
        format: false,
    },
    ReadOnly {
        program: "uptime",
        flags: &[],
        format: false,
    },
    ReadOnly {
        program: "date",
        flags: &["-u"],
        format: true,
    },
    ReadOnly {
        program: "df",
        flags: &["-h", "-H", "-k", "-l", "-P", "-i"],
        format: false,
    },
    ReadOnly {
        program: "pwd",
        flags: &["-P", "-L"],
        format: false,
    },
];

/// The system path of `exec`'s program when `exec` is on the read-only allowlist ([`READ_ONLY`]): the argv form (its
/// program a bare name, so never `/bin/sh -c`), a program the list names with only its flags, no stdin, and the
/// program found in [`SYSTEM_BIN`]. None: it needs the node's confirm.
pub fn read_only(exec: &ExecBody) -> Option<PathBuf> {
    if exec.stdin.is_some() {
        return None;
    }
    let (program, args) = exec.argv.split_first()?;
    if program.contains('/') {
        return None;
    }
    let entry = READ_ONLY.iter().find(|entry| entry.program == program)?;
    let taken = |arg: &String| {
        entry.flags.contains(&arg.as_str()) || (entry.format && arg.starts_with('+'))
    };
    if !args.iter().all(taken) {
        return None;
    }
    SYSTEM_BIN
        .iter()
        .map(|dir| Path::new(dir).join(program))
        .find(|path| path.is_file())
}

/// Whether the daemon's variable `name` stays out of an `exec`'s environment: `SUDO_ASKPASS` (nothing run here asks for
/// a password) and the password managers' sessions and keys (`OP_SESSION_*`, `OP_SERVICE_ACCOUNT_TOKEN`,
/// `OP_CONNECT_TOKEN` of 1Password's CLI; `BW_SESSION`, `BW_CLIENTSECRET`, `BW_PASSWORD` of Bitwarden's), which would
/// open the user's vault to the command.
pub fn withheld(name: &str) -> bool {
    matches!(
        name,
        "SUDO_ASKPASS"
            | "OP_SERVICE_ACCOUNT_TOKEN"
            | "OP_CONNECT_TOKEN"
            | "BW_SESSION"
            | "BW_CLIENTSECRET"
            | "BW_PASSWORD"
    ) || name.starts_with("OP_SESSION_")
}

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

/// A node's answer to one of the central's calls (`exec`, `exec_mode`), taken by the call's `request`.
pub trait Answer: Send + 'static {
    /// The answer frame's `t`.
    const FRAME: &'static str;
    fn request(&self) -> &str;
}

impl Answer for ExecResultBody {
    const FRAME: &'static str = "exec_result";
    fn request(&self) -> &str {
        &self.request
    }
}

impl Answer for ExecModeResultBody {
    const FRAME: &'static str = "exec_mode_result";
    fn request(&self) -> &str {
        &self.request
    }
}

impl Answer for overlord_node_proto::host_exec::HostExecResultBody {
    const FRAME: &'static str = "host_exec_result";
    fn request(&self) -> &str {
        &self.request
    }
}

/// The central's calls waiting for their answer `T`, by request id, each with the node it was sent to.
#[derive(Debug)]
pub struct Answers<T> {
    waiting: Mutex<BTreeMap<String, (NodeId, oneshot::Sender<T>)>>,
}

impl<T> Default for Answers<T> {
    fn default() -> Answers<T> {
        Answers {
            waiting: Mutex::new(BTreeMap::new()),
        }
    }
}

impl<T: Answer> Answers<T> {
    fn waiting(&self) -> MutexGuard<'_, BTreeMap<String, (NodeId, oneshot::Sender<T>)>> {
        crate::locks::lock(&self.waiting)
    }

    /// Wait for `node`'s answer to `request`: taken before the call leaves, so no answer can come before anyone
    /// listens for it.
    pub fn wait(&self, node: &NodeId, request: &str) -> oneshot::Receiver<T> {
        let (tx, rx) = oneshot::channel();
        self.waiting()
            .insert(request.to_owned(), (node.clone(), tx));
        rx
    }

    /// Nobody waits for `request` any more: its call was refused, or its answer is late.
    pub fn forget(&self, request: &str) {
        self.waiting().remove(request);
    }

    /// `node` is gone (revoked): every call waiting on it fails now, rather than at its timeout.
    pub fn forget_node(&self, node: &NodeId) {
        self.waiting().retain(|_, (of, _)| of != node);
    }

    /// `node`'s answer: handed to whoever waits for its request. Refused for a request nobody waits for (answered,
    /// timed out) or one sent to another node, which never answers for it.
    pub fn answered(&self, node: &NodeId, result: T) -> Result<(), String> {
        let mut waiting = self.waiting();
        let request = result.request().to_owned();
        match waiting.get(&request) {
            None => Err(format!(
                "{} {request}: no call waits for it (answered already, or past its timeout)",
                T::FRAME
            )),
            Some((of, _)) if of != node => Err(format!(
                "{} {request}: that call was sent to node {}, not to this one",
                T::FRAME,
                of.0
            )),
            Some(_) => {
                if let Some((_, tx)) = waiting.remove(&request) {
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
        let mut captured = crate::locks::lock(&into);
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
    let captured = std::mem::take(&mut *crate::locks::lock(captured));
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

/// How the node decided one `exec`, as its audit line names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecDecision {
    /// On the read-only allowlist: it ran with no confirm.
    Allowlisted,
    /// The user approved it in the node's confirm.
    Approved,
    /// `nodes.exec` is `unattended`: it ran with no confirm.
    Unattended,
    Denied,
    Cancelled,
    /// The node's confirm had no answer within [`EXEC_CONFIRM_WITHIN`].
    TimedOut,
    /// The node has no confirm to draw, and the command is not on the allowlist.
    Unavailable,
    /// `nodes.exec` is `off`, or cannot be read.
    Off,
    /// It cannot run as it is (an empty or oversized command, a missing directory, a daemon running as root).
    Invalid,
    /// [`EXECS_MAX`] commands run already.
    Busy,
}

impl ExecDecision {
    pub const fn as_str(self) -> &'static str {
        match self {
            ExecDecision::Allowlisted => "allowlisted",
            ExecDecision::Approved => "approved",
            ExecDecision::Unattended => "unattended",
            ExecDecision::Denied => "denied",
            ExecDecision::Cancelled => "cancelled",
            ExecDecision::TimedOut => "timed_out",
            ExecDecision::Unavailable => "unavailable",
            ExecDecision::Off => "off",
            ExecDecision::Invalid => "invalid",
            ExecDecision::Busy => "busy",
        }
    }
}

/// The node's end: the `exec`s it runs now, at most [`EXECS_MAX`], with the node daemon's environment, each decided
/// on the node ([`NodeExecs::answer`]) and recorded in its own audit log.
#[derive(Debug)]
pub struct NodeExecs {
    env: Env,
    /// Where a command that names no `cwd` runs: the node daemon's user's home.
    home: PathBuf,
    /// The central's URL, as the confirm names who asked.
    central: String,
    /// The node's confirm and its audit log's path.
    local: NodeLocal,
    /// Held while one audit line is written, so concurrent lines never interleave.
    auditing: Mutex<()>,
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
    /// `central`: the central's URL, which the confirm names; `local`: the node's confirm and audit log.
    pub fn new(env: Env, central: &str, local: NodeLocal) -> NodeExecs {
        let home = env.home();
        NodeExecs {
            env,
            home,
            central: central.to_owned(),
            local,
            auditing: Mutex::new(()),
            running: AtomicUsize::new(0),
        }
    }

    /// Decide `exec` on this node ([`NodeExecs::decide`]), record it, and run it when it may ([`run`]): its
    /// `exec_result`. Past [`EXECS_MAX`] running ones it is not run, and the result says why. A command that may run
    /// runs only once its `started` audit line is written; a refusal's line that cannot be written is only logged.
    pub async fn answer(&self, exec: &ExecBody) -> ExecResultBody {
        let started = Instant::now();
        let admitted = self
            .running
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < EXECS_MAX).then_some(n + 1)
            })
            .is_ok();
        if !admitted {
            let why = format!(
                "{EXECS_MAX} commands already run on this node: wait for one to end, then run it again"
            );
            return self.refused(exec, ExecDecision::Busy, not_run(exec, started, why));
        }
        let _running = Running(&self.running);
        let (decision, program) = match self.decide(exec).await {
            Ok(decided) => decided,
            Err((decision, why)) => {
                return self.refused(exec, decision, not_run(exec, started, why));
            }
        };
        if let Err(e) = self.audit(exec, "started", decision, None) {
            let why = format!(
                "this node's exec audit log {} cannot be written ({e}), and nothing runs on this node unrecorded: make \
                 it writable by the node daemon's user",
                self.local.exec_audit.display()
            );
            tracing::warn!("node exec {}: {why}", exec.request);
            return not_run(exec, started, why);
        }
        let result = run_program(exec, &program, &self.env, &self.home, started).await;
        if let Err(e) = self.audit(exec, "ended", decision, Some(&result)) {
            tracing::warn!(
                "node exec {}: its end is not in {}: {e}",
                exec.request,
                self.local.exec_audit.display()
            );
        }
        result
    }

    /// Whether `exec` may run here, and the program to spawn: refused when it cannot run as it is ([`cannot_run`]),
    /// when `nodes.exec` is `off` or unreadable; taken unattended from [`SYSTEM_BIN`] when on the allowlist
    /// ([`read_only`]); else only when the user approves it in the node's confirm, which shows it whole
    /// ([`confirm_text`]).
    async fn decide(
        &self,
        exec: &ExecBody,
    ) -> Result<(ExecDecision, PathBuf), (ExecDecision, String)> {
        if let Some(problem) = cannot_run(exec, &self.home) {
            return Err((ExecDecision::Invalid, problem));
        }
        match crate::config::daemon::node_exec_mode(&self.env) {
            Ok(ExecMode::Approve) => {}
            Ok(ExecMode::Unattended) => {
                return Ok((ExecDecision::Unattended, typed_program(exec)));
            }
            Ok(ExecMode::Off) => {
                return Err((
                    ExecDecision::Off,
                    format!(
                        "this node's {} is {} in its own overlordd.json ({}): it runs no `node exec`, the read-only \
                         allowlist included; its user sets it to {} there to allow them again",
                        crate::config::daemon::NODE_EXEC,
                        ExecMode::Off.as_str(),
                        crate::config::daemon::DaemonFile::of(&self.env)
                            .path()
                            .display(),
                        ExecMode::Approve.as_str()
                    ),
                ));
            }
            Err(e) => return Err((ExecDecision::Off, e.message().to_owned())),
        }
        if let Some(program) = read_only(exec) {
            return Ok((ExecDecision::Allowlisted, program));
        }
        let text = confirm_text(exec, &self.central, &self.home);
        let answer = self
            .local
            .approver
            .confirm(EXEC_CONFIRM_TITLE, &text, EXEC_CONFIRM_WITHIN)
            .await;
        let (decision, why) = match answer {
            Confirmed::Approved => return Ok((ExecDecision::Approved, typed_program(exec))),
            Confirmed::Denied => (
                ExecDecision::Denied,
                "the user denied this command on the node: it did not run".to_owned(),
            ),
            Confirmed::Cancelled => (
                ExecDecision::Cancelled,
                "the user cancelled the node's confirm of this command: it did not run".to_owned(),
            ),
            Confirmed::TimedOut => (
                ExecDecision::TimedOut,
                format!(
                    "nobody answered the node's confirm of this command within {} s: it did not run",
                    EXEC_CONFIRM_WITHIN.as_secs()
                ),
            ),
            Confirmed::Unavailable => (ExecDecision::Unavailable, unavailable_why()),
        };
        Err((decision, why))
    }

    /// Set this node's `nodes.exec` to what `change` asks, and answer with the mode it holds then. A change up
    /// [`ExecMode`]'s order (more runs unattended) is written only once the user approved it in the node's confirm,
    /// which names the central, the mode now and the mode asked for; a change down, or none, needs no confirm. A mode
    /// that cannot be read counts as `off`, as [`NodeExecs::decide`] takes it. The audit log records each one.
    pub async fn set_mode(&self, change: &ExecModeBody) -> ExecModeResultBody {
        let now = crate::config::daemon::node_exec_mode(&self.env).unwrap_or(ExecMode::Off);
        let (decision, not_set) = match change.mode.cmp(&now) {
            std::cmp::Ordering::Equal => ("unchanged", None),
            std::cmp::Ordering::Less => ("tightened", None),
            std::cmp::Ordering::Greater => self.confirm_loosening(change, now).await,
        };
        let not_set = match not_set {
            None => crate::config::daemon::write_node_exec_mode(&self.env, change.mode)
                .err()
                .map(|e| {
                    format!(
                        "{} could not be written: {}",
                        crate::config::daemon::NODE_EXEC,
                        e.message()
                    )
                }),
            refused => refused,
        };
        let mode = if not_set.is_none() { change.mode } else { now };
        let line = json!({
            "ts": jiff::Timestamp::now().to_string(),
            "request": change.request,
            "event": "mode",
            "decision": decision,
            "from": now.as_str(),
            "to": change.mode.as_str(),
            "not_set": not_set,
        });
        if let Err(e) = self.append_audit(&line) {
            tracing::warn!(
                "node exec_mode {}: it is not in {}: {e}",
                change.request,
                self.local.exec_audit.display()
            );
        }
        ExecModeResultBody {
            request: change.request.clone(),
            mode,
            not_set,
        }
    }

    /// Ask the node's user to approve `change`, which lets more run unattended than `now`: the audit's decision, and why
    /// the mode stays `now` unless they approved it.
    async fn confirm_loosening(
        &self,
        change: &ExecModeBody,
        now: ExecMode,
    ) -> (&'static str, Option<String>) {
        let text = mode_confirm_text(&self.central, change, now);
        let answer = self
            .local
            .approver
            .confirm(MODE_CONFIRM_TITLE, &text, EXEC_CONFIRM_WITHIN)
            .await;
        let kept = |what: &str| {
            Some(format!(
                "{what}: {} stays {}",
                crate::config::daemon::NODE_EXEC,
                now.as_str()
            ))
        };
        match answer {
            Confirmed::Approved => ("approved", None),
            Confirmed::Denied => ("denied", kept("the user denied this change on the node")),
            Confirmed::Cancelled => (
                "cancelled",
                kept("the user cancelled the node's confirm of this change"),
            ),
            Confirmed::TimedOut => (
                "timed_out",
                kept(&format!(
                    "nobody answered the node's confirm of this change within {} s",
                    EXEC_CONFIRM_WITHIN.as_secs()
                )),
            ),
            Confirmed::Unavailable => (
                "unavailable",
                kept(&format!(
                    "this node has no local approver (the Mac's helper, with Touch ID or a Mac \
                     password) to approve it: its user sets it in {} on the node itself",
                    crate::config::daemon::DaemonFile::of(&self.env)
                        .path()
                        .display()
                )),
            ),
        }
    }

    /// Record a refused `exec`, then hand its `result` back; a line that cannot be written is only logged, as
    /// nothing ran.
    fn refused(
        &self,
        exec: &ExecBody,
        decision: ExecDecision,
        result: ExecResultBody,
    ) -> ExecResultBody {
        if let Err(e) = self.audit(exec, "refused", decision, Some(&result)) {
            tracing::warn!(
                "node exec {}: its refusal is not in {}: {e}",
                exec.request,
                self.local.exec_audit.display()
            );
        }
        result
    }

    /// Append one line to the node's audit log ([`EXEC_AUDIT`], created `0600` with its directory): when, which
    /// request, `event` (`refused`, `started`, `ended`), the decision, the argv, the directory and the stdin's size;
    /// with `result`, how it ended or why it did not run. Never the stdin nor the output.
    fn audit(
        &self,
        exec: &ExecBody,
        event: &str,
        decision: ExecDecision,
        result: Option<&ExecResultBody>,
    ) -> std::io::Result<()> {
        let mut line = json!({
            "ts": jiff::Timestamp::now().to_string(),
            "request": exec.request,
            "event": event,
            "decision": decision.as_str(),
            "argv": exec.argv,
            "cwd": exec.cwd.as_deref().map_or_else(|| self.home.display().to_string(), str::to_owned),
            "stdin_bytes": exec.stdin.as_ref().map(String::len),
        });
        if let (Some(result), Value::Object(fields)) = (result, &mut line) {
            fields.insert("exit_code".to_owned(), json!(result.exit_code));
            fields.insert("signal".to_owned(), json!(result.signal));
            fields.insert("timed_out".to_owned(), json!(result.timed_out));
            fields.insert("not_run".to_owned(), json!(result.not_run));
        }
        self.append_audit(&line)
    }

    /// Append `line` to the audit log, `0600`, one line at a time.
    fn append_audit(&self, line: &Value) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec(line)?;
        bytes.push(b'\n');
        let _auditing = crate::locks::lock(&self.auditing);
        let path = &self.local.exec_audit;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)?;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&bytes)?;
        file.sync_data()
    }
}

/// The program an approved or unattended `exec` spawns: its argv's first word as the central sent it.
fn typed_program(exec: &ExecBody) -> PathBuf {
    exec.argv.first().map_or_else(PathBuf::new, PathBuf::from)
}

/// What the node's confirm shows of an `exec_mode` that lets more run unattended: who asks, the mode now, the mode
/// asked for, what that one lets the central do, and what it leaves asking.
fn mode_confirm_text(central: &str, change: &ExecModeBody, now: ExecMode) -> String {
    let what = match change.mode {
        ExecMode::Unattended => {
            "unattended: every command the central sends runs on this computer as you, with no dialog here, and so does \
             every machine change approved in the central's panel"
        }
        ExecMode::Approve => {
            "approve: read-only commands (uname, whoami, …) run with no dialog here; every other command asks you here \
             first"
        }
        ExecMode::Off => "off: no command the central sends runs here",
    };
    format!(
        "Overlord's central ({central}) asks to change how this computer takes its commands (nodes.exec, request {}):\n\n\
         from {} to {}\n\n{what}.\n\nPassword manager grants (1Password, Bitwarden) still ask you here each time. \
         Approve only a change you asked for; setting it back to approve in the central's settings needs no dialog.",
        change.request,
        now.as_str(),
        change.mode.as_str()
    )
}

/// Why a command off the allowlist does not run on a node with no confirm.
fn unavailable_why() -> String {
    let programs: Vec<&str> = READ_ONLY.iter().map(|entry| entry.program).collect();
    format!(
        "this node has no local approver (the Mac's helper, with Touch ID or a Mac password), and a \
         `node exec` runs on a node only once its user approves it there: only the read-only allowlist runs \
         unattended ({}, as argv with their listed flags and no stdin)",
        programs.join(", ")
    )
}

/// What the node's confirm shows of `exec`, whole: who asks (the central at `central`), the argv shell-quoted as one
/// line, its directory (else `home`), its time limit, and its stdin in full when it has one. Every character that
/// could hide what runs is written as `<U+XXXX>` ([`visible`]).
pub fn confirm_text(exec: &ExecBody, central: &str, home: &Path) -> String {
    let argv = shlex::Quoter::new()
        .allow_nul(true)
        .join(exec.argv.iter().map(String::as_str))
        .unwrap_or_default();
    let cwd = exec
        .cwd
        .as_deref()
        .map_or_else(|| home.display().to_string(), str::to_owned);
    let stdin = match &exec.stdin {
        None => "none".to_owned(),
        Some(text) => format!(
            "{} bytes, in full:\n<<< stdin >>>\n{}\n<<< end of stdin >>>",
            text.len(),
            visible(text)
        ),
    };
    format!(
        "Overlord's central ({central}) asks this computer to run this command as you, with no session behind it \
         (node exec, request {}):\n\n{}\n\nDirectory: {}\nTime limit: {} s\nStdin: {stdin}\n\nApprove only a command \
         you asked for. Approve, then Touch ID or your Mac password, runs it once.",
        exec.request,
        visible(&argv),
        visible(&cwd),
        exec.timeout_s
    )
}

/// Why `exec` cannot run on this node as it is, before anyone is asked: [`exec_problem`], a node daemon running as
/// root, or a directory that is not one here (its `cwd`, else `home`). `None` when it can.
fn cannot_run(exec: &ExecBody, home: &Path) -> Option<String> {
    if let Some(problem) = exec_problem(exec) {
        return Some(problem);
    }
    if rustix::process::geteuid().is_root() {
        return Some(
            "this node's daemon runs as root, and `node exec` never runs a command as root: run the node daemon as \
             its user"
                .to_owned(),
        );
    }
    let cwd = exec.cwd.as_deref().map_or(home, Path::new);
    if !cwd.is_dir() {
        return Some(format!(
            "cwd {} is not a directory on this node",
            cwd.display()
        ));
    }
    None
}

/// Run `exec` on this machine as it is, its argv's first word the program: its `exec_result`. No policy here: a
/// node's [`NodeExecs::answer`] decides first; the central's tests' fake node calls this alone.
pub async fn run(exec: &ExecBody, env: &Env, home: &Path) -> ExecResultBody {
    let started = Instant::now();
    let program = exec.argv.first().map_or_else(PathBuf::new, PathBuf::from);
    run_program(exec, &program, env, home, started).await
}

/// Run `program` with `exec`'s arguments, as this process's user, with `env` less what [`withheld`] names, in its
/// `cwd` or else `home`: its `exec_result`. Never an error: what kept it from running is the result's `not_run`.
async fn run_program(
    exec: &ExecBody,
    program: &Path,
    env: &Env,
    home: &Path,
    started: Instant,
) -> ExecResultBody {
    if let Some(problem) = cannot_run(exec, home) {
        return not_run(exec, started, problem);
    }
    let cwd = exec.cwd.as_deref().map_or(home, Path::new);
    let Some((_, args)) = exec.argv.split_first() else {
        return not_run(exec, started, "an empty command".to_owned());
    };
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env.vars().filter(|(name, _)| !withheld(name)))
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
        Err(e) => {
            return not_run(
                exec,
                started,
                format!("{} did not start: {e}", program.display()),
            );
        }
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
