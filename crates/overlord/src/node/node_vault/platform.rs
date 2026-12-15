//! The machine's half of a grant: the user's approval, the native password prompt and the stored master password
//! ([`VaultPlatform`]). On a Mac, [`MacHelper`] runs `overlord-vault-helper` (packaging/macos/vault-helper/main.swift)
//! next to the node's executable; elsewhere, and in every test process, [`NoHelper`] grants nothing. The same helper
//! draws the node's local confirm of a command ([`crate::node::local_approval`]).

use std::fmt;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use overlord_core::Env;
use overlord_core::state::TEST_MARK;
use overlord_node_proto::vault::Provider;
use tokio::io::AsyncWriteExt as _;

use super::secret::Secret;

/// A platform call in flight.
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The helper's file name, next to the node's own executable.
pub const HELPER: &str = "overlord-vault-helper";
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

/// The node's platform: [`MacHelper`] on macOS when the helper sits next to the executable, else [`NoHelper`]. Never
/// the helper in a test process (`$OVERLORD_UNDER_TEST`, or a unit test): a test never draws a prompt nor reads the
/// user's Keychain.
pub fn for_node(env: &Env) -> std::sync::Arc<dyn VaultPlatform> {
    if cfg!(test) || env.get(TEST_MARK).is_some() || !cfg!(target_os = "macos") {
        return std::sync::Arc::new(NoHelper);
    }
    match MacHelper::next_to_executable(env) {
        Some(helper) => std::sync::Arc::new(helper),
        None => std::sync::Arc::new(NoHelper),
    }
}

/// `overlord-vault-helper`, one subcommand per run (spec section 3): secrets only on its stdin and stdout pipes.
#[derive(Debug, Clone)]
pub struct MacHelper {
    path: PathBuf,
    /// `HOME`, `PATH`, `USER`, `LOGNAME`, `TMPDIR` of the node: the helper needs nothing else.
    vars: Vec<(String, String)>,
}

/// One finished helper run.
pub(crate) struct HelperRun {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl MacHelper {
    /// The helper next to the current executable, when it is there.
    pub(crate) fn next_to_executable(env: &Env) -> Option<MacHelper> {
        let path = std::env::current_exe().ok()?.parent()?.join(HELPER);
        path.is_file().then(|| MacHelper {
            path,
            vars: ["HOME", "PATH", "USER", "LOGNAME", "TMPDIR"]
                .iter()
                .filter_map(|name| env.get(name).map(|v| ((*name).to_owned(), v.to_owned())))
                .collect(),
        })
    }

    /// Run the helper with `args`, `stdin` on its stdin (a secret, or a text too long or too private for argv);
    /// killed `within` plus [`HELPER_GRACE`]. None: it could not run, or it was killed.
    pub(crate) async fn run(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        within: Duration,
    ) -> Option<HelperRun> {
        let mut child = tokio::process::Command::new(&self.path)
            .args(args)
            .env_clear()
            .envs(self.vars.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| tracing::warn!("node vault: {} did not start: {e}", self.path.display()))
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
