//! Shared writes for OMP's provider configuration and the legacy Mimic key migration. OMP reads the model catalog.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::version::agent_dir;
use tokio::process::Command;

use crate::locks::lock;

/// How long a `!command` value has to print.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// `<agent dir>/models.yml`.
pub fn models_file(env: &Env) -> PathBuf {
    agent_dir(env).join("models.yml")
}

/// Held by each writer of `models.yml` from its read to its rename, so no write is lost to another in this process.
static WRITE: Mutex<()> = Mutex::new(());

/// This process's one write of `models.yml` in progress: taken ([`writing`]) before the file is read, and the only way
/// to write it ([`Writing::commit`]), so no writer can rename over the file without holding the lock.
pub(crate) struct Writing {
    held: MutexGuard<'static, ()>,
}

pub(crate) fn writing() -> Writing {
    Writing { held: lock(&WRITE) }
}

impl Writing {
    /// `text` becomes the file at `path` ([`crate::atomic_file::write`]), its directory created first; the lock is
    /// released once the file is renamed in place.
    pub(crate) fn commit(self, path: &Path, text: &str) -> std::io::Result<()> {
        let written = std::fs::create_dir_all(path.parent().unwrap_or_else(|| Path::new(".")))
            .and_then(|()| crate::atomic_file::write(path, text.as_bytes(), Some(0o600)));
        drop(self.held);
        written
    }
}

/// `value` as a double-quoted YAML scalar.
pub(crate) fn yaml_quoted(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

/// A config value, resolved: `!command` is that shell command's trimmed stdout (`/bin/sh -c` in `cwd`, the caller's
/// environment, [`COMMAND_TIMEOUT`]), `None` when it fails or prints nothing; else the value of the environment
/// variable it names, when set; else the value itself.
async fn resolve_config_value(value: &str, env: &Env, cwd: &Path) -> Option<String> {
    if let Some(command) = value.strip_prefix('!') {
        return run_command(command.trim(), env, cwd).await;
    }
    Some(env.get(value).unwrap_or(value).to_owned())
}

/// `value` as omp resolves a config value (`!command`, a variable's name, or the literal), run in the agent dir (else the
/// temp dir): the older `mimic` provider's `apiKey`, read once by the upgrade.
pub(crate) async fn resolve_value(value: &str, env: &Env) -> Option<String> {
    let dir = agent_dir(env);
    let cwd = if dir.is_dir() { dir } else { env.tmpdir() };
    resolve_config_value(value, env, &cwd).await
}

async fn run_command(command: &str, env: &Env, cwd: &Path) -> Option<String> {
    let output = Command::new("/bin/sh")
        .args(["-c", command])
        .env_clear()
        .envs(env.vars())
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(COMMAND_TIMEOUT, output)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let out = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!out.is_empty()).then_some(out)
}
