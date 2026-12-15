//! The machine's half of a grant: the user's approval, the native password prompt and the stored master password
//! ([`VaultPlatform`]). [`MacHelper`] runs the Mac's helper (docker/server/mac-node/overlord-mac-helper.swift): either
//! `overlord-vault-helper` next to a native node's executable, or, for a node in a container on a Mac, the
//! socket-activated `overlord-mac-helper` `LaunchAgent` at `$OVERLORD_NODE_HELPER_SOCKET` ([`HELPER_SOCKET`]; wire in
//! [`MacHelper::run`]). Elsewhere, and in every test process, [`NoHelper`] grants nothing. The same helper draws the
//! node's local confirm of a command ([`crate::node::local_approval`]).

use std::fmt;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use overlord_core::Env;
use overlord_core::state::TEST_MARK;
use overlord_node_proto::vault::Provider;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::secret::Secret;

/// A platform call in flight.
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The helper's file name, next to the node's own executable.
pub const HELPER: &str = "overlord-vault-helper";
/// The setting naming the Unix socket of the Mac's helper, for a node in a container on that Mac.
pub const HELPER_SOCKET: &str = "OVERLORD_NODE_HELPER_SOCKET";
/// The first line of each request on [`HELPER_SOCKET`].
const SOCKET_MAGIC: &str = "overlord-mac-helper/1";
/// The most a socket answer may hold: a secret, a prompt's text, an error.
const SOCKET_ANSWER_MAX: u64 = 1 << 20;
/// How long past its own `--timeout` the helper gets before the node kills it.
const HELPER_GRACE: Duration = Duration::from_secs(15);

/// The user's answer to an approval.
#[derive(Debug)]
pub enum Approval {
    /// Approved; the stored master password of the provider, when there is one.
    Approved(Option<Secret>),
    Denied,
    Cancelled,
    TimedOut,
    /// No approval can be drawn here (no Touch ID, no password set, no helper).
    Unavailable,
}

/// What a native prompt asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskKind {
    Password,
    /// A two-step login code.
    Code,
}

impl AskKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            AskKind::Password => "password",
            AskKind::Code => "code",
        }
    }
}

/// The user's answer to a native prompt.
#[derive(Debug)]
pub enum Asked {
    Given(Secret),
    Cancelled,
    TimedOut,
}

/// The machine's approval, prompt and password store.
pub trait VaultPlatform: Send + Sync + fmt::Debug {
    /// Whether an approval can be drawn here: what the capability probe asks.
    fn check(&self) -> Pending<'_, bool>;

    /// Draw the approval showing `reason`, at most `timeout`; approved, read `provider`'s stored master password.
    fn approve<'a>(
        &'a self,
        reason: &'a str,
        timeout: Duration,
        provider: Provider,
    ) -> Pending<'a, Approval>;

    /// A native prompt titled `title` for a `kind`, at most `timeout`.
    fn ask<'a>(&'a self, title: &'a str, kind: AskKind, timeout: Duration) -> Pending<'a, Asked>;

    /// Store `secret` as `provider`'s master password, replacing the one before.
    fn store<'a>(
        &'a self,
        provider: Provider,
        secret: &'a Secret,
    ) -> Pending<'a, Result<(), String>>;
}

/// No approval can be drawn: off macOS, a build without the helper, a test process.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHelper;

impl VaultPlatform for NoHelper {
    fn check(&self) -> Pending<'_, bool> {
        Box::pin(std::future::ready(false))
    }

    fn approve<'a>(&'a self, _: &'a str, _: Duration, _: Provider) -> Pending<'a, Approval> {
        Box::pin(std::future::ready(Approval::Unavailable))
    }

    fn ask<'a>(&'a self, _: &'a str, _: AskKind, _: Duration) -> Pending<'a, Asked> {
        Box::pin(std::future::ready(Asked::Cancelled))
    }

    fn store<'a>(&'a self, _: Provider, _: &'a Secret) -> Pending<'a, Result<(), String>> {
        Box::pin(std::future::ready(Err(
            "this node has no vault helper".to_owned()
        )))
    }
}

/// The node's platform: [`MacHelper::for_node`], else [`NoHelper`].
pub fn for_node(env: &Env) -> std::sync::Arc<dyn VaultPlatform> {
    match MacHelper::for_node(env) {
        Some(helper) => std::sync::Arc::new(helper),
        None => std::sync::Arc::new(NoHelper),
    }
}

/// The Mac's helper, one subcommand per run (spec section 3): secrets only on its stdin and stdout.
#[derive(Debug, Clone)]
pub struct MacHelper {
    via: Via,
}

/// How the node reaches the helper.
#[derive(Debug, Clone)]
enum Via {
    /// `overlord-vault-helper` next to a native node's executable, run with these of the node's variables (`HOME`,
    /// `PATH`, `USER`, `LOGNAME`, `TMPDIR`): the helper needs nothing else.
    Exec {
        path: PathBuf,
        vars: Vec<(String, String)>,
    },
    /// The Mac's `overlord-mac-helper` `LaunchAgent`, one connection per run.
    Socket { path: PathBuf },
}

/// One finished helper run.
pub(crate) struct HelperRun {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl MacHelper {
    /// The node's helper: the socket [`HELPER_SOCKET`] names, else, on macOS, the helper next to the executable when
    /// it is there. Never in a test process (`$OVERLORD_UNDER_TEST`, or a unit test): a test never draws a prompt nor
    /// reads the user's Keychain.
    pub(crate) fn for_node(env: &Env) -> Option<MacHelper> {
        if cfg!(test) || env.get(TEST_MARK).is_some() {
            return None;
        }
        if let Some(socket) = env.get(HELPER_SOCKET).filter(|s| !s.is_empty()) {
            return Some(MacHelper::at_socket(PathBuf::from(socket)));
        }
        if !cfg!(target_os = "macos") {
            return None;
        }
        let path = std::env::current_exe().ok()?.parent()?.join(HELPER);
        path.is_file().then(|| MacHelper {
            via: Via::Exec {
                path,
                vars: ["HOME", "PATH", "USER", "LOGNAME", "TMPDIR"]
                    .iter()
                    .filter_map(|name| env.get(name).map(|v| ((*name).to_owned(), v.to_owned())))
                    .collect(),
            },
        })
    }

    /// The helper behind the Unix socket `path`.
    pub(crate) fn at_socket(path: PathBuf) -> MacHelper {
        MacHelper {
            via: Via::Socket { path },
        }
    }

    /// Run the helper with `args`, `stdin` on its stdin (a secret, or a text too long or too private for argv);
    /// given up `within` plus [`HELPER_GRACE`]. None: it could not run, or it was given up.
    pub(crate) async fn run(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        within: Duration,
    ) -> Option<HelperRun> {
        match &self.via {
            Via::Exec { path, vars } => run_exec(path, vars, args, stdin, within).await,
            Via::Socket { path } => {
                let ran =
                    tokio::time::timeout(within + HELPER_GRACE, run_socket(path, args, stdin))
                        .await
                        .ok()?;
                ran.map_err(|e| tracing::warn!("node vault: the helper at {}: {e}", path.display()))
                    .ok()
            }
        }
    }
}

/// One run of the helper `path`, killed `within` plus [`HELPER_GRACE`].
async fn run_exec(
    path: &std::path::Path,
    vars: &[(String, String)],
    args: &[&str],
    stdin: Option<&[u8]>,
    within: Duration,
) -> Option<HelperRun> {
    let mut child = tokio::process::Command::new(path)
        .args(args)
        .env_clear()
        .envs(vars.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| tracing::warn!("node vault: {} did not start: {e}", path.display()))
        .ok()?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(bytes).await;
    }
    let output = tokio::time::timeout(within + HELPER_GRACE, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    Some(HelperRun {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// One run over the helper's socket: the request (the magic line, the argument count, each argument in base64, then
/// `stdin` and the end of the write side), and the answer (the exit code, stdout in base64, stderr in base64).
async fn run_socket(
    path: &std::path::Path,
    args: &[&str],
    stdin: Option<&[u8]>,
) -> Result<HelperRun, String> {
    let mut stream = tokio::net::UnixStream::connect(path)
        .await
        .map_err(|e| format!("no connection: {e}"))?;
    let mut request = format!("{SOCKET_MAGIC}\n{}\n", args.len());
    for arg in args {
        request.push_str(&BASE64.encode(arg));
        request.push('\n');
    }
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| format!("the request was not sent: {e}"))?;
    if let Some(bytes) = stdin {
        stream
            .write_all(bytes)
            .await
            .map_err(|e| format!("the request was not sent: {e}"))?;
    }
    stream
        .shutdown()
        .await
        .map_err(|e| format!("the request was not closed: {e}"))?;
    let mut answer = Vec::new();
    stream
        .take(SOCKET_ANSWER_MAX)
        .read_to_end(&mut answer)
        .await
        .map_err(|e| format!("no answer: {e}"))?;
    parse_answer(&answer)
}

/// The helper's answer: `<exit code>\n<stdout base64>\n<stderr base64>\n`.
fn parse_answer(answer: &[u8]) -> Result<HelperRun, String> {
    let text = std::str::from_utf8(answer).map_err(|_| "the answer is not text".to_owned())?;
    let mut lines = text.split('\n');
    let mut next = |what: &str| {
        lines
            .next()
            .ok_or_else(|| format!("the answer has no {what} line ({} bytes)", answer.len()))
    };
    let code = next("exit code")?;
    let code: i32 = code
        .trim()
        .parse()
        .map_err(|_| format!("the answer's exit code is {code:?}"))?;
    let decode = |what: &str, line: &str| {
        BASE64
            .decode(line.trim())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .map_err(|e| format!("the answer's {what} is not base64: {e}"))
    };
    let stdout = decode("stdout", next("stdout")?)?;
    let stderr = decode("stderr", next("stderr")?)?;
    Ok(HelperRun {
        code: Some(code),
        stdout,
        stderr,
    })
}

impl VaultPlatform for MacHelper {
    fn check(&self) -> Pending<'_, bool> {
        Box::pin(async move {
            self.run(&["check"], None, Duration::from_secs(10))
                .await
                .is_some_and(|run| run.code == Some(0))
        })
    }

    fn approve<'a>(
        &'a self,
        reason: &'a str,
        timeout: Duration,
        provider: Provider,
    ) -> Pending<'a, Approval> {
        Box::pin(async move {
            let seconds = timeout.as_secs().to_string();
            let args = [
                "approve",
                "--reason",
                reason,
                "--timeout",
                &seconds,
                "--item",
                provider.as_str(),
            ];
            let Some(run) = self.run(&args, None, timeout).await else {
                return Approval::TimedOut;
            };
            match run.code {
                Some(0) if !run.stdout.is_empty() => {
                    Approval::Approved(Some(Secret::new(run.stdout)))
                }
                Some(0 | 3) => Approval::Approved(None),
                Some(1) if run.stderr.contains("cancelled") => Approval::Cancelled,
                Some(2) => Approval::TimedOut,
                Some(4) => Approval::Unavailable,
                _ => Approval::Denied,
            }
        })
    }

    fn ask<'a>(&'a self, title: &'a str, kind: AskKind, timeout: Duration) -> Pending<'a, Asked> {
        Box::pin(async move {
            let seconds = timeout.as_secs().to_string();
            let args = [
                "ask",
                "--title",
                title,
                "--kind",
                kind.as_str(),
                "--timeout",
                &seconds,
            ];
            let Some(run) = self.run(&args, None, timeout).await else {
                return Asked::TimedOut;
            };
            match run.code {
                Some(0) if !run.stdout.is_empty() => Asked::Given(Secret::new(run.stdout)),
                Some(2) => Asked::TimedOut,
                _ => Asked::Cancelled,
            }
        })
    }

    fn store<'a>(
        &'a self,
        provider: Provider,
        secret: &'a Secret,
    ) -> Pending<'a, Result<(), String>> {
        Box::pin(async move {
            let args = ["store", "--item", provider.as_str()];
            match self
                .run(
                    &args,
                    Some(secret.expose().as_bytes()),
                    Duration::from_secs(30),
                )
                .await
            {
                Some(run) if run.code == Some(0) => Ok(()),
                Some(run) => Err(format!(
                    "the vault helper did not store the password: {}",
                    super::cli::cut(&run.stderr)
                )),
                None => Err("the vault helper did not run".to_owned()),
            }
        })
    }
}

#[cfg(test)]
mod tests;
