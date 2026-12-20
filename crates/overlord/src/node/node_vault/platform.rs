//! The machine's half of a grant: the user's approval, the native password prompt and the stored master password
//! ([`VaultPlatform`]). [`MacHelper`] reaches the Mac's helper (docker/server/mac-node/overlord-mac-helper.swift), a
//! socket-activated launch agent, over the Unix socket `$OVERLORD_NODE_HELPER_SOCKET` ([`HELPER_SOCKET`]; wire in
//! [`MacHelper::run`]), each request carrying the token of the file `$OVERLORD_NODE_HELPER_TOKEN_FILE` ([`HELPER_TOKEN`]):
//! the socket's relay reaches a loopback port on the Mac that any local process could open, and the token is what
//! keeps an approval's secret for this node alone. Without that socket, and in every test process, [`NoHelper`] grants nothing. The same helper
//! draws the node's local confirm of a command ([`crate::node::local_approval`]).

use std::fmt;
use std::path::PathBuf;
use std::pin::Pin;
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

/// The setting naming the Unix socket of the Mac's helper, for a node in a container on that Mac.
pub const HELPER_SOCKET: &str = "OVERLORD_NODE_HELPER_SOCKET";
/// The setting naming the file that holds the helper's token, which each request carries.
pub const HELPER_TOKEN: &str = "OVERLORD_NODE_HELPER_TOKEN_FILE";
/// The first line of each request on [`HELPER_SOCKET`].
const SOCKET_MAGIC: &str = "overlord-mac-helper/2";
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

/// What the Mac's helper reports it can unlock (`capabilities`, the vault token's): whether Touch ID can decrypt
/// now, and which providers have a sealed password.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HelperCapabilities {
    pub biometric: bool,
    pub sealed: Vec<Provider>,
}

impl HelperCapabilities {
    /// `capabilities`' stdout: `{"biometric":bool,"providers":{"1password":{"sealed":bool},…}}`, other fields
    /// ignored.
    pub fn parse(stdout: &str) -> Result<HelperCapabilities, String> {
        #[derive(serde::Deserialize)]
        struct Sealed {
            #[serde(default)]
            sealed: bool,
        }
        #[derive(serde::Deserialize)]
        struct Reported {
            #[serde(default)]
            biometric: bool,
            #[serde(default)]
            providers: std::collections::BTreeMap<String, Sealed>,
        }
        let reported: Reported = serde_json::from_str(stdout.trim())
            .map_err(|e| format!("the helper's capabilities are not JSON: {e}"))?;
        Ok(HelperCapabilities {
            biometric: reported.biometric,
            sealed: Provider::ALL
                .into_iter()
                .filter(|p| reported.providers.get(p.as_str()).is_some_and(|s| s.sealed))
                .collect(),
        })
    }
}

/// The helper's answer to `unlock`.
#[derive(Debug)]
pub enum UnlockAnswer {
    /// The master password: decrypted with Touch ID, or typed in the sheet.
    Password(Secret),
    Cancelled,
    TimedOut,
    /// Touch ID cannot run (no finger, lid closed, no sealed file), or no helper.
    Unavailable,
    /// The enrolled fingers changed: the sealed file needs a new identity.
    Rekey,
    /// age or its plugin failed otherwise: their words.
    Failed(String),
}

/// The machine's approval, prompt and password store.
pub trait VaultPlatform: Send + Sync + fmt::Debug {
    /// What a vault node can unlock here; none when no helper answers.
    fn capabilities(&self) -> Pending<'_, Option<HelperCapabilities>>;

    /// Unlock `provider`: Touch ID on its sealed password, or with `sheet` the Mac's password sheet, showing `reason`,
    /// at most `timeout`.
    fn unlock<'a>(
        &'a self,
        provider: Provider,
        reason: &'a str,
        timeout: Duration,
        sheet: bool,
    ) -> Pending<'a, UnlockAnswer>;

    /// Seal `secret` (a password that just signed in) as `provider`'s, after a new identity when `keygen`.
    fn reseal<'a>(
        &'a self,
        provider: Provider,
        secret: &'a Secret,
        keygen: bool,
    ) -> Pending<'a, Result<(), String>>;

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

/// No approval can be drawn: no helper socket, a test process.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHelper;

impl VaultPlatform for NoHelper {
    fn capabilities(&self) -> Pending<'_, Option<HelperCapabilities>> {
        Box::pin(std::future::ready(None))
    }

    fn unlock<'a>(
        &'a self,
        _: Provider,
        _: &'a str,
        _: Duration,
        _: bool,
    ) -> Pending<'a, UnlockAnswer> {
        Box::pin(std::future::ready(UnlockAnswer::Unavailable))
    }

    fn reseal<'a>(
        &'a self,
        _: Provider,
        _: &'a Secret,
        _: bool,
    ) -> Pending<'a, Result<(), String>> {
        Box::pin(std::future::ready(Err(
            "this node has no vault helper".to_owned()
        )))
    }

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
    socket: PathBuf,
    token: PathBuf,
}

/// One finished helper run.
pub(crate) struct HelperRun {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl MacHelper {
    /// The node's helper: the socket [`HELPER_SOCKET`] names, with the token of the file [`HELPER_TOKEN`] names. Never in a test process (`$OVERLORD_UNDER_TEST`, or a
    /// unit test): a test never draws a prompt nor reads the Mac's Keychain.
    pub(crate) fn for_node(env: &Env) -> Option<MacHelper> {
        if cfg!(test) || env.get(TEST_MARK).is_some() {
            return None;
        }
        let socket = env.get(HELPER_SOCKET).filter(|s| !s.is_empty())?;
        let Some(token) = env.get(HELPER_TOKEN).filter(|s| !s.is_empty()) else {
            tracing::warn!(
                "node vault: {HELPER_SOCKET} is set but {HELPER_TOKEN} is not: no helper"
            );
            return None;
        };
        Some(MacHelper::at_socket(
            PathBuf::from(socket),
            PathBuf::from(token),
        ))
    }

    /// The helper behind the Unix socket `path`, each request carrying the token in the file `token`.
    pub(crate) fn at_socket(path: PathBuf, token: PathBuf) -> MacHelper {
        MacHelper {
            socket: path,
            token,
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
        let path = &self.socket;
        let ran = tokio::time::timeout(
            within + HELPER_GRACE,
            run_socket(path, &self.token, args, stdin),
        )
        .await
        .ok()?;
        ran.map_err(|e| tracing::warn!("node vault: the helper at {}: {e}", path.display()))
            .ok()
    }
}

/// One run over the helper's socket: the request (the magic line, the token, the argument count, each argument in
/// base64, then `stdin` and the end of the write side), and the answer (the exit code, stdout in base64, stderr in
/// base64). The token is read from `token` at each run, so a new token needs no restart.
async fn run_socket(
    path: &std::path::Path,
    token: &std::path::Path,
    args: &[&str],
    stdin: Option<&[u8]>,
) -> Result<HelperRun, String> {
    let token = tokio::fs::read_to_string(token)
        .await
        .map_err(|e| format!("no token at {}: {e}", token.display()))?;
    let token = token.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err("the token file holds no single-line token".to_owned());
    }
    let mut stream = tokio::net::UnixStream::connect(path)
        .await
        .map_err(|e| format!("no connection: {e}"))?;
    let mut request = format!("{SOCKET_MAGIC}\n{token}\n{}\n", args.len());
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

/// `unlock`'s exit code and output as an answer: 0 the password on stdout, 1 cancelled, 2 timed out, 4 unavailable,
/// 5 rekey, 6 failed (age's words on stderr); anything else failed.
pub(crate) fn unlock_answer(run: HelperRun) -> UnlockAnswer {
    match run.code {
        Some(0) if !run.stdout.is_empty() => UnlockAnswer::Password(Secret::new(run.stdout)),
        Some(1) => UnlockAnswer::Cancelled,
        Some(2) => UnlockAnswer::TimedOut,
        Some(4) => UnlockAnswer::Unavailable,
        Some(5) => UnlockAnswer::Rekey,
        code => UnlockAnswer::Failed(format!(
            "the helper's unlock exited {code:?}: {}",
            super::cli::cut(&run.stderr)
        )),
    }
}

impl VaultPlatform for MacHelper {
    fn capabilities(&self) -> Pending<'_, Option<HelperCapabilities>> {
        Box::pin(async move {
            let run = self
                .run(&["capabilities"], None, Duration::from_secs(10))
                .await?;
            if run.code != Some(0) {
                tracing::info!(
                    "node vault: the helper's capabilities exited {:?}: {}",
                    run.code,
                    super::cli::cut(&run.stderr)
                );
                return None;
            }
            HelperCapabilities::parse(&run.stdout)
                .map_err(|why| tracing::warn!("node vault: {why}"))
                .ok()
        })
    }

    fn unlock<'a>(
        &'a self,
        provider: Provider,
        reason: &'a str,
        timeout: Duration,
        sheet: bool,
    ) -> Pending<'a, UnlockAnswer> {
        Box::pin(async move {
            let seconds = timeout.as_secs().to_string();
            let mut args = vec!["unlock", provider.as_str()];
            if sheet {
                args.push("--password-sheet");
            }
            args.extend(["--reason", reason, "--timeout", &seconds]);
            match self.run(&args, None, timeout).await {
                Some(run) => unlock_answer(run),
                None => UnlockAnswer::TimedOut,
            }
        })
    }

    fn reseal<'a>(
        &'a self,
        provider: Provider,
        secret: &'a Secret,
        keygen: bool,
    ) -> Pending<'a, Result<(), String>> {
        Box::pin(async move {
            let within = Duration::from_secs(60);
            if keygen {
                match self.run(&["keygen", provider.as_str()], None, within).await {
                    Some(run) if run.code == Some(0) => {}
                    Some(run) => {
                        return Err(format!(
                            "the helper's keygen failed: {}",
                            super::cli::cut(&run.stderr)
                        ));
                    }
                    None => return Err("the helper's keygen did not run".to_owned()),
                }
            }
            let args = ["seal", provider.as_str(), "--from-stdin"];
            match self
                .run(&args, Some(secret.expose().as_bytes()), within)
                .await
            {
                Some(run) if run.code == Some(0) => Ok(()),
                Some(run) => Err(format!(
                    "the helper did not seal the password: {}",
                    super::cli::cut(&run.stderr)
                )),
                None => Err("the helper's seal did not run".to_owned()),
            }
        })
    }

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
