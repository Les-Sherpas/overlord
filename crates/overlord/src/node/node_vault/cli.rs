//! Running `op` and `bw`: direct children of the node daemon, no shell, each with an explicit environment and nothing of
//! the daemon's own. A 1Password session token works for any process on the machine that signed in (probe, spec "The op
//! session trap"), so it reaches a child only in that one call's environment, never a file, argv or a frame. A password
//! reaches them on stdin or in the one variable `--passwordenv` names, never in argv.
//! Their stdout is parsed in memory and never logged; their stderr reaches an error text only through [`cut`].

use std::fmt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::{Clock, Env};
use tokio::io::AsyncWriteExt as _;

use super::secret::Secret;
use crate::doctor::host::which_on_path;

/// How long one `op` or `bw` call may run before it is killed (a `bw sync` of a large vault is the slow one).
pub const CLI_TIMEOUT: Duration = Duration::from_secs(120);
/// The most of a CLI's stderr an error text quotes, in characters.
pub const STDERR_MAX_CHARS: usize = 300;

/// Which CLI, and for `bw` which data dir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Op,
    /// `bw` in the node's own data dir (`BITWARDENCLI_APPDATA_DIR=<vault dir>/bw`).
    Bw,
    /// `bw` in the user's own default data dir: only `bw status`, to learn the account.
    BwOfUser,
}

impl Tool {
    pub const fn program(self) -> &'static str {
        match self {
            Tool::Op => "op",
            Tool::Bw | Tool::BwOfUser => "bw",
        }
    }
}

/// One finished call: its stdout (which may hold a token or a value: never logged, never in an error) and stderr.
/// Its stdout stays bytes: a file attachment `op read` prints may be binary.
pub struct Ran {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl fmt::Debug for Ran {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ran")
            .field("code", &self.code)
            .field("stdout", &"[not shown]")
            .field("stderr", &cut(&self.stderr))
            .finish()
    }
}

impl Ran {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Its stdout as text, each invalid UTF-8 sequence replaced: for JSON, a token, a message.
    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.stdout)
    }

    /// Why it failed, for an error text: its exit code and its stderr cut to [`STDERR_MAX_CHARS`].
    pub fn why(&self) -> String {
        let code = self
            .code
            .map_or_else(|| "killed".to_owned(), |c| format!("exit {c}"));
        let stderr = cut(&self.stderr);
        if stderr.is_empty() {
            code
        } else {
            format!("{code}: {stderr}")
        }
    }
}

/// `text` trimmed and cut to [`STDERR_MAX_CHARS`] characters, an ellipsis marking a cut.
pub fn cut(text: &str) -> String {
    let text = text.trim();
    let mut shown: String = text.chars().take(STDERR_MAX_CHARS).collect();
    if shown.len() < text.len() {
        shown.push('…');
    }
    shown
}

/// How the node runs `op` and `bw`: the node's environment it takes `PATH`, `HOME` and `TMPDIR` from, the vault dir
/// (`<node state>/vault`), and the clock their timeout runs on.
#[derive(Clone)]
pub struct Clis {
    env: Env,
    dir: PathBuf,
    /// Set on every child besides the fixed variables: empty on a node; a test names its fake CLIs' log there.
    extra_env: Vec<(String, String)>,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for Clis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Clis")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Clis {
    pub fn new(
        env: Env,
        dir: PathBuf,
        extra_env: Vec<(String, String)>,
        clock: Arc<dyn Clock>,
    ) -> Clis {
        Clis {
            env,
            dir,
            extra_env,
            clock,
        }
    }

    /// The node's environment, for its settings (`OVERLORD_VAULT_OP_ACCOUNT`, `OVERLORD_VAULT_BW_TWO_STEP`).
    pub fn env(&self) -> &Env {
        &self.env
    }

    /// `bw`'s own data dir: `<vault dir>/bw`, never the user's.
    pub fn bw_data_dir(&self) -> PathBuf {
        self.dir.join("bw")
    }

    /// Where `tool` is on the node daemon's `PATH`, if it is.
    pub fn find(&self, tool: Tool) -> Option<PathBuf> {
        which_on_path(&self.env, tool.program()).map(PathBuf::from)
    }

    /// The fixed environment of every call of `tool`: `PATH`, `HOME`, `TMPDIR`, `OP_BIOMETRIC_UNLOCK_ENABLED=false`,
    /// and `bw`'s data dir for [`Tool::Bw`].
    fn base_env(&self, tool: Tool) -> Vec<(String, String)> {
        let mut vars = vec![
            (
                "PATH".to_owned(),
                self.env
                    .get("PATH")
                    .unwrap_or("/usr/bin:/bin:/usr/sbin:/sbin")
                    .to_owned(),
            ),
            (
                "HOME".to_owned(),
                self.env.home().to_string_lossy().into_owned(),
            ),
            (
                "TMPDIR".to_owned(),
                self.env.tmpdir().to_string_lossy().into_owned(),
            ),
            ("OP_BIOMETRIC_UNLOCK_ENABLED".to_owned(), "false".to_owned()),
        ];
        if tool == Tool::Bw {
            vars.push((
                "BITWARDENCLI_APPDATA_DIR".to_owned(),
                self.bw_data_dir().to_string_lossy().into_owned(),
            ));
        }
        vars.extend(self.extra_env.iter().cloned());
        vars
    }

    /// Make `bw`'s data dir, 0700.
    pub fn make_bw_data_dir(&self) -> Result<(), String> {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        let dir = self.bw_data_dir();
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .and_then(|()| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)))
            .map_err(|e| format!("{}: {e}", dir.display()))
    }

    /// Run `tool` with `args`, the variables `secrets` (a session token, `--passwordenv`'s password) set besides the
    /// fixed ones, and `stdin` written to its stdin when given; killed past [`CLI_TIMEOUT`]. Err: it could not start,
    /// or it timed out.
    pub async fn run(
        &self,
        tool: Tool,
        args: &[&str],
        secrets: &[(&str, &Secret)],
        stdin: Option<&Secret>,
    ) -> Result<Ran, String> {
        let program = tool.program();
        let path = self
            .find(tool)
            .ok_or_else(|| format!("`{program}` is not on the node's PATH"))?;
        let mut command = tokio::process::Command::new(&path);
        command
            .args(args)
            .env_clear()
            .envs(self.base_env(tool))
            .envs(
                secrets
                    .iter()
                    .map(|(name, secret)| (*name, secret.expose())),
            )
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .map_err(|e| format!("`{program}` did not start: {e}"))?;
        if let (Some(secret), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // A child that exits before reading closes the pipe: its exit status says why.
            let _ = pipe.write_all(secret.expose().as_bytes()).await;
            let _ = pipe.write_all(b"\n").await;
        }
        let what = args.first().copied().unwrap_or_default();
        tokio::select! {
            output = child.wait_with_output() => {
                let output = output.map_err(|e| format!("`{program} {what}`: {e}"))?;
                Ok(Ran {
                    code: output.status.code(),
                    stdout: output.stdout,
                    stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
                })
            }
            () = self.clock.sleep(CLI_TIMEOUT) => Err(format!(
                "`{program} {what}` did not end within {} s",
                CLI_TIMEOUT.as_secs()
            )),
        }
    }
}
