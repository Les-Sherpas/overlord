//! Commands on a Mac itself (`node host-exec`): the central asks a vault node whose `load` advertises
//! [`CAPABILITY_HOST_EXEC`] to run one command on macOS, as the Mac's user and outside every container, through the
//! Mac's helper and its vault token (docker/server/mac-node/overlord-mac-host-exec). The node answers each `host_exec`
//! with one `host_exec_result` naming its `request`.
//!
//! The central's main session alone asks (the verb's access row), with the mode the central's `nodes.host-exec`
//! setting names; the Mac applies the stricter of it and its own floor (`OVERLORD_MAC_HOST_EXEC` in the Mac node's
//! config) and reports the mode it applied.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The capability a vault node advertises in its `load` when its Mac's helper runs `host-exec` and the Mac's floor is
/// not `off`. The central sends `host_exec` to no other node.
pub const CAPABILITY_HOST_EXEC: &str = "host-exec";
/// The longest a command may run, in seconds: the Mac stops its process group past its `timeout_s`.
pub const HOST_EXEC_TIMEOUT_MAX_S: u32 = 600;
/// A command's `timeout_s` when its caller names none.
pub const HOST_EXEC_TIMEOUT_DEFAULT_S: u32 = 60;
/// How long the Mac's confirm waits for the user before the call is refused `timed_out`.
pub const HOST_EXEC_CONFIRM_S: u32 = 120;
/// How long one Touch ID under [`HostExecMode::Grant30m`] lets commands run without asking.
pub const HOST_EXEC_GRANT_S: u32 = 30 * 60;
/// How much of each output stream comes back: the first this many bytes; the result says when there was more.
pub const HOST_EXEC_OUTPUT_MAX_BYTES: usize = 128 * 1024;
/// The most arguments a command carries.
pub const HOST_EXEC_ARGS_MAX: usize = 256;
/// The largest command a `host_exec` carries: its argv's bytes, one NUL after each, together.
pub const HOST_EXEC_ARGV_MAX_BYTES: usize = 64 * 1024;

/// How the Mac confirms a command, ordered from the strictest: `off` runs none, `ask` asks Touch ID for each,
/// `grant-30m` asks once for a 30-minute window, `never-ask` asks for none.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum HostExecMode {
    Off,
    Ask,
    #[serde(rename = "grant-30m")]
    Grant30m,
    NeverAsk,
}

impl HostExecMode {
    pub const ALL: [HostExecMode; 4] = [
        HostExecMode::Off,
        HostExecMode::Ask,
        HostExecMode::Grant30m,
        HostExecMode::NeverAsk,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            HostExecMode::Off => "off",
            HostExecMode::Ask => "ask",
            HostExecMode::Grant30m => "grant-30m",
            HostExecMode::NeverAsk => "never-ask",
        }
    }

    pub fn parse(text: &str) -> Option<HostExecMode> {
        HostExecMode::ALL.into_iter().find(|m| m.as_str() == text)
    }
}

/// `host_exec`: the central asks the vault node something of its Mac's commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostExecBody {
    /// The central's id for this call; the `host_exec_result` names it.
    pub request: String,
    pub call: HostExecCall,
}

/// What a `host_exec` asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostExecCall {
    /// Run `argv` on the Mac, as its user, through its login shell's environment (no shell parses `argv`).
    Run {
        /// The program and its arguments, as they are.
        #[schemars(length(min = 1, max = HOST_EXEC_ARGS_MAX))]
        argv: Vec<String>,
        /// An absolute directory on the Mac; none: the user's home.
        cwd: Option<String>,
        #[schemars(range(min = 1, max = HOST_EXEC_TIMEOUT_MAX_S))]
        timeout_s: u32,
        /// The central's `nodes.host-exec`: never `off` (the central refuses those itself).
        mode: HostExecMode,
        /// Who asks, as the central authenticated it (`session:<name>`, `user`): shown in the Mac's prompt.
        who: String,
    },
    /// Close the `grant-30m` window now. Answered `locked` whether or not one was open.
    Lock { who: String },
}

/// `host_exec_result`: the node's answer to a `host_exec`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HostExecResultBody {
    pub request: String,
    pub answer: HostExecAnswer,
}

/// What a `host_exec_result` says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostExecAnswer {
    /// The command ran (and ended, or was stopped at its timeout).
    Ran {
        /// The mode the Mac applied: the stricter of the call's and the Mac's floor.
        mode: HostExecMode,
        /// When the `grant-30m` window it ran under closes (epoch seconds); none under another mode.
        window_until_ts: Option<f64>,
        /// Its exit code; 124 when it was stopped at its timeout.
        exit_code: i32,
        /// True when the Mac stopped it at its `timeout_s`.
        timed_out: bool,
        /// The first [`HOST_EXEC_OUTPUT_MAX_BYTES`] of its stdout, as lossy UTF-8.
        stdout: String,
        stdout_truncated: bool,
        stderr: String,
        stderr_truncated: bool,
        duration_ms: u64,
    },
    /// The answer to `lock`: no window is open now.
    Locked,
    /// Nothing ran.
    Refused {
        code: HostExecRefusal,
        /// The mode the Mac applied, when it got that far.
        mode: Option<HostExecMode>,
        /// For a person.
        detail: String,
    },
}

/// Why a command did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HostExecRefusal {
    /// The user pressed Deny, or cancelled Touch ID.
    Denied,
    /// Nobody answered the Mac's confirm within [`HOST_EXEC_CONFIRM_S`].
    TimedOut,
    /// The Mac's floor is `off`.
    Off,
    /// The Mac's helper did not answer, or could not draw its confirm.
    Unavailable,
    /// An argv, a cwd or a timeout the Mac does not take.
    Invalid,
}

impl HostExecRefusal {
    pub const fn as_str(self) -> &'static str {
        match self {
            HostExecRefusal::Denied => "denied",
            HostExecRefusal::TimedOut => "timed_out",
            HostExecRefusal::Off => "off",
            HostExecRefusal::Unavailable => "unavailable",
            HostExecRefusal::Invalid => "invalid",
        }
    }
}

/// Why `argv`, `cwd` and `timeout_s` cannot be sent, if they cannot: checked by the central before it sends and by the
/// node before it asks its helper.
pub fn host_exec_problem(argv: &[String], cwd: Option<&str>, timeout_s: u32) -> Option<String> {
    if argv.is_empty() || argv.len() > HOST_EXEC_ARGS_MAX {
        return Some(format!(
            "argv has {} arguments: a command has 1 to {HOST_EXEC_ARGS_MAX}",
            argv.len()
        ));
    }
    if argv.first().is_none_or(String::is_empty) {
        return Some("argv[0] is empty: it names the program".to_owned());
    }
    if let Some(i) = argv.iter().position(|a| a.contains('\0')) {
        return Some(format!(
            "argv[{i}] holds a NUL byte, which no argument of a command can"
        ));
    }
    let bytes: usize = argv.iter().map(|a| a.len() + 1).sum();
    if bytes > HOST_EXEC_ARGV_MAX_BYTES {
        return Some(format!(
            "argv is {bytes} bytes: a command is at most {HOST_EXEC_ARGV_MAX_BYTES}"
        ));
    }
    if let Some(cwd) = cwd
        && (!cwd.starts_with('/') || cwd.contains('\0'))
    {
        return Some(format!(
            "cwd {cwd:?} is not an absolute directory on the Mac"
        ));
    }
    if !(1..=HOST_EXEC_TIMEOUT_MAX_S).contains(&timeout_s) {
        return Some(format!(
            "timeout_s {timeout_s}: it is 1 to {HOST_EXEC_TIMEOUT_MAX_S} seconds"
        ));
    }
    None
}
