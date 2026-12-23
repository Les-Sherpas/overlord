//! The state dir: where it is (the test guard refuses the live one to a test), the files it holds, and the lock files
//! beside them. Every function takes the `Env` it resolves `$HOME` and the overrides against.
//!
//! The time helpers live in [`crate::time`] and the log sink in [`crate::log_sink`]; both are re-exported here, where
//! their callers import them.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

pub use crate::log_sink::{LogSink, log_sink, set_log_sink};
pub use crate::time::{TZ, hhmm, iso, iso_millis, parse_ts, timestamp};

use crate::json::quote;
use crate::physical_path::resolve;
use crate::{Env, Error};

/// Set by the `bun test` preload (and a Rust test's `Env`), and inherited by what a test spawns: this process is a
/// test run.
pub const TEST_MARK: &str = "OVERLORD_UNDER_TEST";

/// Where the state volume lives under `$HOME`.
pub const STATE_TAIL: &str = ".local/state/overlord";

/// The port overlordd's API listens on unless [`API_PORT_ENV`] says otherwise.
pub(crate) const API_PORT: u16 = 7380;
/// The variable naming the port overlordd's API listens on.
pub(crate) const API_PORT_ENV: &str = "OVERLORD_API_PORT";

/// `path`, unless a test process (`$OVERLORD_UNDER_TEST` set) is about to open the live state dir
/// (`$HOME/.local/state/overlord`) or anything under it: overlordd's db, binds and briefs live there, and a test that
/// writes them corrupts the running workspace. Both sides are compared lexically after `path.resolve`. Refused
/// outright in a process [`StateDir::forbid`] made overlordd's client: the db and every state file are the server's.
pub fn refuse_live(path: &Path, env: &Env) -> Result<PathBuf, Error> {
    if FORBIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(Error::internal(format!(
            "the client never opens overlordd's state ({}): this verb runs on overlordd",
            path.display()
        )));
    }
    if env.get(TEST_MARK).is_none() {
        return Ok(path.to_path_buf());
    }
    if resolve(path).starts_with(resolve(&live_state_dir(env))) {
        return Err(Error::refused(format!(
            "a test must not open the live state dir ({}): set OVERLORD_STATE_DIR to a temp dir",
            path.display()
        )));
    }
    Ok(path.to_path_buf())
}

/// A path variable, refused unless absolute: a relative one lands wherever the process runs, and
/// `process.env.X = undefined` stores the string "undefined", which is how a test left a db named `undefined` in the
/// repo. Unset and empty are both `None`.
pub(crate) fn env_path(name: &str, env: &Env) -> Result<Option<PathBuf>, Error> {
    match env.get(name) {
        Some(value) if !Path::new(value).is_absolute() => Err(Error::refused(format!(
            "${name} is {}, not an absolute path: set it to one, or unset it",
            quote(value)
        ))),
        value => Ok(value.map(PathBuf::from)),
    }
}

/// The live state dir: `$HOME/.local/state/overlord`.
pub fn live_state_dir(env: &Env) -> PathBuf {
    env.home().join(STATE_TAIL)
}

/// The socket the previous release's session host served, in the state dir: kept in [`SECRET_FILES`], so the guard
/// still bars a session from a stale one.
pub(crate) const SESSION_HOST_SOCKET: &str = "session-host.sock";
/// Private restore state, including each session's launch environment. The atomic writer adds `.tmp`.
pub const SESSION_HOST_STORE: &str = "session-host.json";
/// overlordd's API bearer token, in the state dir.
pub(crate) const API_TOKEN_FILE: &str = "api-token";
/// Where a client of overlordd finds it, under the home directory: `{url, token}`, the token the user's
/// (`overlord client enroll`, and overlordd's own host's at its start).
pub const CLIENT_FILE_TAIL: &str = ".config/overlord/client.json";
/// Mimic's API key, in the state dir, 0600: what omp's `models.yml` reads back with `!cat`.
pub(crate) const MIMIC_KEY_FILE: &str = "mimic-key";
/// The bearer token Vigie's service answers to, in the state dir, 0600.
pub(crate) const VIGIE_TOKEN_FILE: &str = "vigie-token";
/// The HMAC key signing the webhooks and events between overlordd and Vigie, in the state dir, 0600.
pub(crate) const VIGIE_WEBHOOK_KEY_FILE: &str = "vigie-webhook-key";
/// The GitHub App's id and slug (`{"app_id", "slug"}`), in the state dir, 0600.
pub const GITHUB_APP_FILE: &str = "github-app.json";
/// The GitHub App's RSA private key, in the state dir, 0600: what mints every session's GitHub token.
pub const GITHUB_APP_KEY_FILE: &str = "github-app.pem";
/// overlordd's own GitHub App's (`overlord`) id and slug (`{"app_id", "slug"}`), in the state dir, 0600.
pub const GITHUB_DAEMON_APP_FILE: &str = "github-app-overlordd.json";
/// overlordd's own GitHub App's RSA private key, in the state dir, 0600: what mints the token overlordd reads, lands
/// and reruns CI with.
pub const GITHUB_DAEMON_APP_KEY_FILE: &str = "github-app-overlordd.pem";
/// The HMAC key behind each session's proof to the server browser's gateway, in the state dir, 0600.
pub(crate) const BROWSER_KEY_FILE: &str = "browser-key";
/// The bearer token écluse's API answers to (Secret Manager's `gke-apps-ecluse-api-token`), in the state dir, 0600.
pub(crate) const ECLUSE_TOKEN_FILE: &str = "ecluse-token";
/// The dedicated bearer écluse sends to Overlord's read-only review eligibility endpoint, 0600.
const ECLUSE_REVIEW_ELIGIBILITY_TOKEN_FILE: &str = "ecluse-review-eligibility-token";
/// A node's identity, its Ed25519 private key with it, in the state dir, 0600.
pub(crate) const NODE_IDENTITY_FILE: &str = "node-identity.json";
/// The central's long-term Ed25519 key, which its nodes pin and its uplink handshakes sign with, in the state dir, 0600.
pub(crate) const CENTRAL_KEY_FILE: &str = "central-key";

/// The state dir's secrets: what reaches overlordd or another session as someone else (the previous release's
/// session-host socket, the API token, Mimic's key, Vigie's token and webhook key, the GitHub Apps'
/// keys), the central as this machine (a node's identity), or a node as its central (the central's key). The guard bars
/// a session from them; the file API never serves them. The browser key signs each session's proof to the server browser.
pub const SECRET_FILES: [&str; 14] = [
    SESSION_HOST_SOCKET,
    API_TOKEN_FILE,
    MIMIC_KEY_FILE,
    VIGIE_TOKEN_FILE,
    VIGIE_WEBHOOK_KEY_FILE,
    NODE_IDENTITY_FILE,
    GITHUB_APP_FILE,
    GITHUB_APP_KEY_FILE,
    CENTRAL_KEY_FILE,
    GITHUB_DAEMON_APP_FILE,
    GITHUB_DAEMON_APP_KEY_FILE,
    BROWSER_KEY_FILE,
    ECLUSE_TOKEN_FILE,
    ECLUSE_REVIEW_ELIGIBILITY_TOKEN_FILE,
];

/// The `state` volume (db, bind files, filled briefs and Slack pacing files).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateDir(PathBuf);

/// Set by [`StateDir::forbid`].
static FORBIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl StateDir {
    /// As `env` says: `$OVERLORD_STATE_DIR` (absolute, else refused), else the live dir; `refuse_live` either way.
    /// Refused in a process that [`StateDir::forbid`] made overlordd's client.
    pub fn resolve(env: &Env) -> Result<StateDir, Error> {
        refuse_live(&Self::configured_path(env)?, env).map(StateDir)
    }

    /// The configured state path, without opening it or granting access to it.
    ///
    /// # Errors
    ///
    /// The configured override is not an absolute path.
    pub fn configured_path(env: &Env) -> Result<PathBuf, Error> {
        Ok(env_path("OVERLORD_STATE_DIR", env)?.unwrap_or_else(|| live_state_dir(env)))
    }

    /// From now on, this process is overlordd's client: [`refuse_live`] refuses every path (`StateDir::resolve`,
    /// `Db::open`), so no path of the client opens the server's db or files by mistake.
    pub fn forbid() {
        FORBIDDEN.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// `path` as the state dir, unchecked: for tests and callers that already resolved it.
    pub fn at(path: impl Into<PathBuf>) -> StateDir {
        StateDir(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// overlordd's kept entries (`{"sessions": …, "version": 2}`), 0600: what it resumes at its start.
    pub fn session_host_store(&self) -> PathBuf {
        self.0.join(SESSION_HOST_STORE)
    }

    /// overlordd's API bearer token, 0600: the TUI on this host reads it from here.
    pub fn api_token_file(&self) -> PathBuf {
        self.0.join(API_TOKEN_FILE)
    }

    /// Mimic's API key, 0600.
    pub fn mimic_key_file(&self) -> PathBuf {
        self.0.join(MIMIC_KEY_FILE)
    }

    /// The bearer token Vigie's service answers to, 0600.
    pub fn vigie_token_file(&self) -> PathBuf {
        self.0.join(VIGIE_TOKEN_FILE)
    }

    /// The bearer token écluse's API answers to, 0600.
    pub fn ecluse_token_file(&self) -> PathBuf {
        self.0.join(ECLUSE_TOKEN_FILE)
    }

    /// Écluse's bearer for the read-only Overlord review eligibility endpoint, 0600.
    pub fn ecluse_review_eligibility_token_file(&self) -> PathBuf {
        self.0.join(ECLUSE_REVIEW_ELIGIBILITY_TOKEN_FILE)
    }

    /// The HMAC key of Vigie's webhooks and events: 32 random bytes in hex, 0600.
    pub fn vigie_webhook_key_file(&self) -> PathBuf {
        self.0.join(VIGIE_WEBHOOK_KEY_FILE)
    }

    /// The key sessions' browser proofs are signed with, 0600.
    pub fn browser_key_file(&self) -> PathBuf {
        self.0.join(BROWSER_KEY_FILE)
    }

    /// This machine's identity as a node of a central (`overlord node join`): its id and its Ed25519 private key,
    /// 0600.
    pub fn node_identity_file(&self) -> PathBuf {
        self.0.join(NODE_IDENTITY_FILE)
    }

    /// The central's long-term Ed25519 key pair (PKCS#8 v2), generated on its first start, 0600: its nodes pin the
    /// public half at `node join`, and every uplink handshake is signed with it.
    pub fn central_key_file(&self) -> PathBuf {
        self.0.join(CENTRAL_KEY_FILE)
    }

    /// A node's latest `git bundle` of each replica it snapshotted, one file per replica, kept for the central to
    /// fetch.
    pub fn node_snapshots_dir(&self) -> PathBuf {
        self.0.join("node-snapshots")
    }

    /// The central's copies of its node sessions' session files, one tree per node (`node::mirror`): what its panel
    /// reads of a session that runs on a node.
    pub fn node_transcripts_dir(&self) -> PathBuf {
        self.0.join("node-transcripts")
    }

    /// One file per panel pane: the commit it started from, and a notice the `prefix+a` action leaves for it.
    pub fn panel_dir(&self) -> PathBuf {
        self.0.join("panel")
    }
}

/// The port overlordd's API listens on, as `env` says, as text: [`API_PORT_ENV`]'s value as set (not checked to be a
/// port), else `API_PORT`.
pub fn api_port(env: &Env) -> String {
    env.get(API_PORT_ENV)
        .map_or_else(|| API_PORT.to_string(), str::to_owned)
}

/// The lock file at `path`, opened for append (created 0600, its directory too), for [`File::lock`] or
/// [`File::try_lock`]: `flock(2)`, one holder at a time, released by the kernel when its process dies (an `O_EXCL` lock
/// file would outlive a killed holder). The lock lives on the open file description: it is released when the `File`
/// drops, or by [`File::unlock`].
pub fn open_lock_file(path: &Path) -> Result<File, Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
    }
    OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| Error::io(path, &e))
}

/// The test guard (`refuse_live`, `StateDir::resolve` with a built `Env`), the state dir's file names and secrets, and
/// the lock files.
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::{
        GITHUB_APP_FILE, GITHUB_APP_KEY_FILE, GITHUB_DAEMON_APP_FILE, GITHUB_DAEMON_APP_KEY_FILE,
        SECRET_FILES, SESSION_HOST_SOCKET, StateDir, TEST_MARK, api_port, env_path, open_lock_file,
        refuse_live,
    };
    use crate::{Env, Error};
    use std::fs::TryLockError;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_lock_file_has_one_holder_at_a_time_per_open_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/x.lock");
        let first = open_lock_file(&path).unwrap();
        first.try_lock().unwrap();
        let second = open_lock_file(&path).unwrap();
        assert!(matches!(second.try_lock(), Err(TryLockError::WouldBlock)));
        drop(first);
        second.lock().unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_lock_file_that_cannot_be_made_names_the_path_that_failed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let err = open_lock_file(&file.join("x/lock")).unwrap_err();
        let shown = format!("{}: ", file.join("x").display());
        assert!(err.message().starts_with(&shown), "{err:?}");
        let err = open_lock_file(dir.path()).unwrap_err();
        let shown = format!("{}: ", dir.path().display());
        assert!(err.message().starts_with(&shown), "{err:?}");
    }

    #[test]
    fn every_token_key_and_socket_of_the_state_dir_is_a_secret() {
        let dir = StateDir::at("/s");
        let paths = [
            dir.path().join(SESSION_HOST_SOCKET),
            dir.api_token_file(),
            dir.mimic_key_file(),
            dir.vigie_token_file(),
            dir.vigie_webhook_key_file(),
            dir.node_identity_file(),
            dir.path().join(GITHUB_APP_FILE),
            dir.path().join(GITHUB_APP_KEY_FILE),
            dir.central_key_file(),
            dir.path().join(GITHUB_DAEMON_APP_FILE),
            dir.path().join(GITHUB_DAEMON_APP_KEY_FILE),
            dir.browser_key_file(),
            dir.ecluse_token_file(),
            dir.ecluse_review_eligibility_token_file(),
        ];
        let names: Vec<&str> = paths
            .iter()
            .map(|path| path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            names, SECRET_FILES,
            "every secret listed here, and nothing else"
        );
    }

    fn test_env(home: &Path) -> Env {
        Env::empty()
            .with("HOME", home.to_string_lossy())
            .with(TEST_MARK, "1")
    }

    #[test]
    fn refuses_the_live_state_dir_and_anything_under_it_and_nothing_beside_it() {
        let env = test_env(Path::new("/h"));
        let live = PathBuf::from("/h/.local/state/overlord");
        assert!(matches!(
            refuse_live(&live, &env),
            Err(Error::Refused { .. })
        ));
        let err = refuse_live(&live.join("overlord.db"), &env).unwrap_err();
        assert!(
            err.message()
                .contains("a test must not open the live state dir"),
            "{err}"
        );
        assert!(refuse_live(&live.join("x/../../overlord"), &env).is_err());
        let beside = PathBuf::from("/h/.local/state/overlord-other/overlord.db");
        assert_eq!(refuse_live(&beside, &env), Ok(beside));
        let tmp = PathBuf::from("/tmp/overlord.db");
        assert_eq!(refuse_live(&tmp, &env), Ok(tmp));
        // Outside a test run nothing is refused.
        assert_eq!(
            refuse_live(&live, &env.clone().without(TEST_MARK)),
            Ok(live)
        );
    }

    #[test]
    fn a_test_env_without_overlord_state_dir_fails_with_the_guards_error() {
        let home = tempfile::tempdir().unwrap();
        let err = StateDir::resolve(&test_env(home.path())).unwrap_err();
        assert!(
            err.message()
                .contains("a test must not open the live state dir"),
            "{err}"
        );
        assert!(!home.path().join(".local").exists());
    }

    #[test]
    fn refuses_a_relative_overlord_state_dir() {
        let env = test_env(Path::new("/h")).with("OVERLORD_STATE_DIR", "undefined");
        let refusal = Err(Error::refused(
            "$OVERLORD_STATE_DIR is \"undefined\", not an absolute path: set it to one, or unset it",
        ));
        assert_eq!(StateDir::resolve(&env), refusal);
        assert_eq!(
            env_path("OVERLORD_STATE_DIR", &env).map(|_| ()),
            refusal.map(|_: StateDir| ())
        );
        assert_eq!(env_path("UNSET", &env), Ok(None));
    }

    #[test]
    fn a_test_worlds_env_resolves_away_from_the_live_workspace() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state");
        let env = test_env(home.path()).with("OVERLORD_STATE_DIR", state.to_string_lossy());
        let dir = StateDir::resolve(&env).unwrap();
        assert_eq!(dir, StateDir::at(&state));
        assert_eq!(dir.api_token_file(), state.join("api-token"));
        assert_eq!(dir.session_host_store(), state.join("session-host.json"));
        assert_eq!(dir.panel_dir(), state.join("panel"));
        assert_eq!(api_port(&env), "7380");
        assert_eq!(api_port(&env.with("OVERLORD_API_PORT", "9")), "9");
    }
}
