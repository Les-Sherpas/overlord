//! Sessions run as their own Unix users (`docs/specs/2026-12-15-session-isolation.md`): overlordd keeps its secrets
//! (the state dir, `~/.config/gh`, `~/.ssh`, the age key, omp's credential key) under its own user, and a session's
//! `omp` runs as a pool user leased for the session's life (`overlord-s01`…), or as the main user for a main session,
//! through the spawner ([`spawner`]), the one process that may switch users.
//!
//! On when `OVERLORD_SESSION_USERS` names the pool (the host's `overlord.service.d/50-session-isolation.conf`), on
//! Linux. Off, nothing here runs and sessions start as overlordd's user, as before.

#[cfg(target_os = "linux")]
pub mod caps;
#[cfg(target_os = "linux")]
pub mod client;
#[cfg(target_os = "linux")]
pub mod code_git;
#[cfg(target_os = "linux")]
pub mod session;
#[cfg(target_os = "linux")]
pub mod spawner;
pub mod users;
#[cfg(target_os = "linux")]
pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use overlord_core::{Env, Error};

/// `session` as a directory name: `[A-Za-z0-9_-]` kept, every other byte `%XX`; never `.`-led, never a `/`. Built on
/// every platform: the session temp directories (`rpc::supervisor::tmpdir`) use it on macOS too.
pub fn encoded(session: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(session.len());
    for byte in session.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// What the session host asks of isolation: who a session runs as, and its end.
pub trait SessionUsers: Send + Sync + std::fmt::Debug {
    /// The user `session` runs as, its area ready and `env` (the child's whole environment) and `argv` adjusted to it.
    /// `live`: every session the host holds now, whose lease a shortage of users never takes.
    fn prepare(
        &self,
        session: &str,
        main: bool,
        live: &BTreeSet<String>,
        env: &mut BTreeMap<String, String>,
        argv: &mut [String],
        cwd: &str,
    ) -> Result<String, Error>;
    /// `session` ended: its user's lease and area go back.
    fn release(&self, session: &str);
    /// Every lease whose session is not in `live` goes back, its user's processes reaped first; returns the areas
    /// released, by directory name.
    fn release_ended(&self, live: &BTreeSet<String>) -> Vec<String>;
    /// The user `session` runs as now, if any.
    fn user_of(&self, session: &str) -> Option<String>;
}

/// overlordd's isolation, once its daemon made it ([`daemon_isolation`]).
#[cfg(target_os = "linux")]
static DAEMON: std::sync::OnceLock<Option<Arc<session::Isolation>>> = std::sync::OnceLock::new();

/// overlordd's isolation: made once, at the daemon's start; `None` when it is off (or off Linux, or not overlordd).
#[cfg(target_os = "linux")]
pub fn daemon_isolation(env: &Env, overlord_exe: &str) -> Option<Arc<session::Isolation>> {
    DAEMON
        .get_or_init(|| session::Isolation::for_daemon(env, overlord_exe))
        .clone()
}

/// The spawner overlordd started, once its isolation exists.
#[cfg(target_os = "linux")]
pub fn daemon_spawner() -> Option<client::SpawnerClient> {
    DAEMON.get()?.as_ref().map(|iso| iso.client().clone())
}

/// Who a `with_credentials` command a session asked runs as: under isolation, that session's own user (refused when it
/// holds none); otherwise, or for the user's own call (no session), overlordd's.
pub fn credential_run_as(
    env: &Env,
    session: Option<&str>,
) -> Result<Option<crate::vault::run::RunAs>, Error> {
    #[cfg(target_os = "linux")]
    if let (Some(session), Some(iso)) = (
        session,
        daemon_isolation(env, &crate::omp::overlord_exe(env)),
    ) {
        return iso.run_as(session).map(Some).ok_or_else(|| {
            Error::refused(format!(
                "session isolation: {session} runs as no session user now: with_credentials runs only as the calling session's user"
            ))
        });
    }
    let _ = (env, session);
    Ok(None)
}

/// What the session host runs children with: the spawner-backed processes and the session users under isolation, the
/// machine's own processes otherwise.
pub fn hosting_parts(
    env: &Env,
    overlord_exe: &str,
) -> (
    Arc<dyn crate::rpc::supervisor::process::Processes>,
    Option<Arc<dyn SessionUsers>>,
) {
    #[cfg(target_os = "linux")]
    if let Some(iso) = daemon_isolation(env, overlord_exe) {
        let processes = crate::rpc::supervisor::process::SpawnerProcesses {
            client: iso.client().clone(),
        };
        let users: Arc<dyn SessionUsers> = iso;
        return (Arc::new(processes), Some(users));
    }
    let _ = (env, overlord_exe);
    (Arc::new(crate::rpc::supervisor::process::OsProcesses), None)
}

/// The pool, comma separated: the users non-main sessions run as, one per live session.
pub const SESSION_USERS_VAR: &str = "OVERLORD_SESSION_USERS";
/// The user main sessions run as.
pub const MAIN_USER_VAR: &str = "OVERLORD_SESSION_MAIN_USER";
/// The user overlordd runs `git` as in the code tree, which sessions write.
pub const CODE_USER_VAR: &str = "OVERLORD_CODE_USER";
/// Where the sessions' areas live.
pub const SESSIONS_ROOT_VAR: &str = "OVERLORD_SESSIONS_ROOT";
/// util-linux `setpriv`, which the spawner runs every session through.
pub const SETPRIV_VAR: &str = "OVERLORD_SETPRIV";

/// The group every session user (the pool, the main user) and the code user are in, overlordd's user too: it owns the
/// code tree and what every session of a workspace shares (its directory, the agent mesh's daemon dir and token).
pub const AGENTS_GROUP: &str = "overlord-agents";

const MAIN_USER_DEFAULT: &str = "overlord-main";
const CODE_USER_DEFAULT: &str = "overlord-code";
const SESSIONS_ROOT_DEFAULT: &str = "/var/lib/overlord-sessions";
const SETPRIV_DEFAULT: &str = "/usr/bin/setpriv";
/// The sessions' Mimic gateway key (models only), under the sessions' root, `0640 overlord:overlord-agents`.
const GATEWAY_KEY_TAIL: &str = ".shared/mimic-gateway-key";

/// Who sessions run as, and where their areas are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationConfig {
    pub pool: Vec<String>,
    pub main_user: String,
    pub code_user: String,
    pub sessions_root: PathBuf,
    pub setpriv: PathBuf,
}

impl IsolationConfig {
    /// `None` when `OVERLORD_SESSION_USERS` names no user, or off Linux.
    pub fn from_env(env: &Env) -> Option<IsolationConfig> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let pool: Vec<String> = env
            .get(SESSION_USERS_VAR)
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_owned)
            .collect();
        if pool.is_empty() {
            return None;
        }
        let var = |name: &str, default: &str| {
            env.get(name)
                .filter(|v| !v.is_empty())
                .unwrap_or(default)
                .to_owned()
        };
        Some(IsolationConfig {
            pool,
            main_user: var(MAIN_USER_VAR, MAIN_USER_DEFAULT),
            code_user: var(CODE_USER_VAR, CODE_USER_DEFAULT),
            sessions_root: PathBuf::from(var(SESSIONS_ROOT_VAR, SESSIONS_ROOT_DEFAULT)),
            setpriv: PathBuf::from(var(SETPRIV_VAR, SETPRIV_DEFAULT)),
        })
    }

    /// Every user the spawner may run as: the pool, the main user, the code user.
    pub fn spawnable(&self) -> Vec<String> {
        let mut all = self.pool.clone();
        all.push(self.main_user.clone());
        all.push(self.code_user.clone());
        all
    }

    pub fn gateway_key_file(&self) -> PathBuf {
        self.sessions_root.join(GATEWAY_KEY_TAIL)
    }
}

/// The key file `models.yml` reads with `!cat`: the sessions' gateway key under isolation, `None` otherwise (overlordd's
/// own `<state>/mimic-key`).
pub fn models_key_file(env: &Env) -> Option<PathBuf> {
    IsolationConfig::from_env(env).map(|c| c.gateway_key_file())
}

/// The verbs `main` hands to this module before anything else runs: `__spawner` and `__code-git`, which never reach the
/// CLI. Every other invocation drops whatever capability the process holds, `overlord daemon` after starting the
/// spawner when isolation is on. `Some(code)`: exit with it.
pub fn boot(args: &[String]) -> Option<i32> {
    #[cfg(target_os = "linux")]
    {
        session::boot(args)
    }
    #[cfg(not(target_os = "linux"))]
    {
        match args.first().map(String::as_str) {
            Some("__spawner" | "__code-git") => {
                eprintln!("overlord: session isolation runs on Linux only");
                Some(1)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_session_name_never_escapes_the_root() {
        assert_eq!(encoded("../x/.y"), "%2E%2E%2Fx%2F%2Ey");
    }

    #[test]
    fn isolation_is_off_without_a_pool_and_its_defaults_fill_the_rest() {
        assert_eq!(IsolationConfig::from_env(&Env::empty()), None);
        assert_eq!(
            IsolationConfig::from_env(&Env::empty().with(SESSION_USERS_VAR, " , ")),
            None
        );
        if !cfg!(target_os = "linux") {
            return;
        }
        let config = IsolationConfig::from_env(
            &Env::empty().with(SESSION_USERS_VAR, "overlord-s01, overlord-s02"),
        )
        .unwrap();
        assert_eq!(config.pool, ["overlord-s01", "overlord-s02"]);
        assert_eq!(config.main_user, "overlord-main");
        assert_eq!(config.code_user, "overlord-code");
        assert_eq!(
            config.gateway_key_file(),
            PathBuf::from("/var/lib/overlord-sessions/.shared/mimic-gateway-key")
        );
        assert_eq!(
            config.spawnable(),
            [
                "overlord-s01",
                "overlord-s02",
                "overlord-main",
                "overlord-code"
            ]
        );
    }
}
