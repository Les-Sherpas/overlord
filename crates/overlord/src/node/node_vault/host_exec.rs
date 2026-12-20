//! A vault node's commands on its Mac (`host_exec`, [`overlord_node_proto::host_exec`]): the central's main session
//! runs one command on macOS itself, as the Mac's user and outside every container, through the Mac's helper and the
//! vault token (its `host-exec` and `host-exec-lock` subcommands, docker/server/mac-node/overlord-mac-host-exec). Only
//! the vault node holds that token: the node container, whose sessions can read the node token, never reaches these
//! subcommands, the helper refusing them to the node token.
//!
//! The helper's wire for `host-exec`: the options in argv, the command's argv on stdin (each argument followed by one
//! NUL byte), and on stdout the lines [`parse_reply`] reads (`overlord-host-exec/1`, then `key value` lines). The
//! command's output travels base64-encoded inside them, the first [`HOST_EXEC_OUTPUT_MAX_BYTES`] of each stream.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use overlord_node_proto::host_exec::{
    HOST_EXEC_CONFIRM_S, HOST_EXEC_OUTPUT_MAX_BYTES, HostExecAnswer, HostExecMode, HostExecRefusal,
};

use super::platform::HelperRun;

/// The first line of the helper's `host-exec` answer.
pub const REPLY_MAGIC: &str = "overlord-host-exec/1";

/// One command the vault node asks its helper to run.
#[derive(Debug, Clone, Copy)]
pub struct HostExecRequest<'a> {
    pub argv: &'a [String],
    pub cwd: Option<&'a str>,
    pub timeout_s: u32,
    pub mode: HostExecMode,
    pub who: &'a str,
}

impl HostExecRequest<'_> {
    /// The helper's arguments: the subcommand and its options; the argv itself goes on stdin ([`Self::stdin`]).
    pub fn args(&self) -> Vec<String> {
        let mut args = vec![
            "host-exec".to_owned(),
            "--mode".to_owned(),
            self.mode.as_str().to_owned(),
            "--who".to_owned(),
            self.who.to_owned(),
            "--timeout".to_owned(),
            self.timeout_s.to_string(),
        ];
        if let Some(cwd) = self.cwd {
            args.extend(["--cwd".to_owned(), cwd.to_owned()]);
        }
        args
    }

    /// The command's argv as the helper reads it on stdin: each argument followed by one NUL byte.
    pub fn stdin(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.argv.iter().map(|a| a.len() + 1).sum());
        for arg in self.argv {
            bytes.extend_from_slice(arg.as_bytes());
            bytes.push(0);
        }
        bytes
    }

    /// How long the helper may take: its confirm, then the command, then its stop.
    pub fn within(&self) -> Duration {
        Duration::from_secs(u64::from(HOST_EXEC_CONFIRM_S) + u64::from(self.timeout_s) + 5)
    }
}

fn refused(
    code: HostExecRefusal,
    mode: Option<HostExecMode>,
    detail: impl Into<String>,
) -> HostExecAnswer {
    HostExecAnswer::Refused {
        code,
        mode,
        detail: detail.into(),
    }
}

/// The helper's answer to `host-exec` as the central's answer. `None` (no answer in time, no connection) and an exit
/// other than 0 are `unavailable` (64, the helper refusing the request itself, is `invalid`); an answer that does not
/// read as [`REPLY_MAGIC`]'s lines is `unavailable`, naming what is wrong.
pub(crate) fn parse_reply(run: Option<HelperRun>) -> HostExecAnswer {
    let Some(run) = run else {
        return refused(
            HostExecRefusal::Unavailable,
            None,
            "the Mac's helper did not answer in time, or could not be reached",
        );
    };
    match run.code {
        Some(0) => {}
        Some(64) => {
            return refused(
                HostExecRefusal::Invalid,
                None,
                format!(
                    "the Mac's helper refused the request: {}",
                    run.stderr.trim()
                ),
            );
        }
        code => {
            return refused(
                HostExecRefusal::Unavailable,
                None,
                format!(
                    "the Mac's helper exited {code:?} (an older helper without host-exec, or its build failed): {}",
                    run.stderr.trim()
                ),
            );
        }
    }
    parse_lines(&run.stdout).unwrap_or_else(|why| {
        refused(
            HostExecRefusal::Unavailable,
            None,
            format!(
                "the Mac's helper answered host-exec in a shape this node does not read: {why}"
            ),
        )
    })
}

fn parse_lines(stdout: &str) -> Result<HostExecAnswer, String> {
    let mut lines = stdout.lines();
    let magic = lines.next().unwrap_or_default();
    if magic != REPLY_MAGIC {
        return Err(format!("its first line is {magic:?}, not {REPLY_MAGIC:?}"));
    }
    let fields: BTreeMap<&str, &str> = lines
        .filter(|line| !line.is_empty())
        .map(|line| line.split_once(' ').unwrap_or((line, "")))
        .collect();
    let field = |key: &str| {
        fields
            .get(key)
            .copied()
            .ok_or_else(|| format!("no `{key}` line"))
    };
    let decoded = |key: &str| -> Result<String, String> {
        let mut bytes = BASE64
            .decode(field(key)?.trim())
            .map_err(|e| format!("`{key}` is not base64: {e}"))?;
        bytes.truncate(HOST_EXEC_OUTPUT_MAX_BYTES);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    let flag = |key: &str| -> Result<bool, String> {
        match field(key)? {
            "0" => Ok(false),
            "1" => Ok(true),
            other => Err(format!("`{key}` is {other:?}, not 0 or 1")),
        }
    };
    let number = |key: &str| -> Result<u64, String> {
        field(key)?
            .parse::<u64>()
            .map_err(|_| format!("`{key}` is not a whole number"))
    };
    let mode = HostExecMode::parse(field("mode")?)
        .ok_or_else(|| format!("`mode` {:?} is no mode", field("mode").unwrap_or_default()))?;
    let detail = decoded("detail")?;
    let code = match field("outcome")? {
        "ran" => {
            let until = number("until")?;
            let exit_code = field("exit")?
                .parse::<i32>()
                .map_err(|_| "`exit` is not an exit code".to_owned())?;
            #[allow(
                clippy::cast_precision_loss,
                clippy::as_conversions,
                reason = "an epoch second fits an f64's 52-bit mantissa"
            )]
            let window_until_ts = (until > 0).then_some(until as f64);
            return Ok(HostExecAnswer::Ran {
                mode,
                window_until_ts,
                exit_code,
                timed_out: flag("killed")?,
                stdout: decoded("stdout")?,
                stdout_truncated: flag("stdout-truncated")?,
                stderr: decoded("stderr")?,
                stderr_truncated: flag("stderr-truncated")?,
                duration_ms: number("duration-ms")?,
            });
        }
        "denied" => HostExecRefusal::Denied,
        "timed-out" => HostExecRefusal::TimedOut,
        "off" => HostExecRefusal::Off,
        "unavailable" => HostExecRefusal::Unavailable,
        "invalid" => HostExecRefusal::Invalid,
        other => return Err(format!("`outcome` {other:?} is no outcome")),
    };
    Ok(refused(code, Some(mode), detail))
}

/// The helper's answer to `host-exec-lock`.
pub(crate) fn parse_lock(run: Option<HelperRun>) -> HostExecAnswer {
    match run {
        Some(run) if run.code == Some(0) => HostExecAnswer::Locked,
        Some(run) => refused(
            HostExecRefusal::Unavailable,
            None,
            format!(
                "the Mac's helper did not close the window (exit {:?}): {}",
                run.code,
                run.stderr.trim()
            ),
        ),
        None => refused(
            HostExecRefusal::Unavailable,
            None,
            "the Mac's helper did not answer in time, or could not be reached",
        ),
    }
}

#[cfg(test)]
mod tests;
