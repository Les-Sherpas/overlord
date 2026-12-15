//! The state dir, the test guard, the log sink, lock files and time helpers.
//!
//! TS reads `$HOME` once at import; here every function takes the `Env` it resolves against. Log lines are `tracing`
//! events: the `overlord` binary's subscriber (`overlord::telemetry::subscriber`) stamps and writes them.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use regex::Regex;

use crate::json::quote;
use crate::physical_path::resolve;
use crate::{Env, Error};

/// Set by the `bun test` preload (and a Rust test's `Env`), and inherited by what a test spawns: this process is a
/// test run.
pub const TEST_MARK: &str = "OVERLORD_UNDER_TEST";

/// Where the state volume lives under `$HOME`.
pub const STATE_TAIL: &str = ".local/state/overlord";

/// The workspace's one timezone: schedules fire, and the panel draws wall clocks, in it whatever the host's `TZ` says.
pub const TZ: &str = "Europe/Paris";

/// The port overlordd's API listens on unless `OVERLORD_API_PORT` says otherwise.
pub(crate) const API_PORT: u16 = 7380;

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
            "a test must not open the live state dir ({}): set OVERLORD_STATE_DIR and OVERLORD_DB to a temp dir, as test/state-dir.ts does",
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
/// overlordd's kept sessions' children, in the state dir (the name the previous release's session host gave it).
pub(crate) const SESSION_HOST_STORE: &str = "session-host.json";
/// overlordd's API bearer token, in the state dir.
pub(crate) const API_TOKEN_FILE: &str = "api-token";
/// Where a client of overlordd finds it, under the home directory: `{url, token}`, the token the user's
/// (`overlord client enroll`, and overlordd's own host's at its start).
pub const CLIENT_FILE_TAIL: &str = ".config/overlord/client.json";
/// The one-time passkey enrollment token, in the state dir.
pub(crate) const WEB_ENROLL_TOKEN_FILE: &str = "web-enroll-token";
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
/// A node's identity, its Ed25519 private key with it, in the state dir, 0600.
pub(crate) const NODE_IDENTITY_FILE: &str = "node-identity.json";
/// The central's long-term Ed25519 key, which its nodes pin and its uplink handshakes sign with, in the state dir, 0600.
pub(crate) const CENTRAL_KEY_FILE: &str = "central-key";

/// The state dir's secrets: what reaches overlordd or another session as someone else (the previous release's
/// session-host socket, the API token, the enroll token, Mimic's key, Vigie's token and webhook key, the GitHub Apps'
/// keys), the central as this machine (a node's identity), or a node as its central (the central's key). The guard bars
/// a session from them; the file API never serves them. The browser key signs each session's proof to the server browser.
pub const SECRET_FILES: [&str; 13] = [
    SESSION_HOST_SOCKET,
    API_TOKEN_FILE,
    WEB_ENROLL_TOKEN_FILE,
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
        let dir = env_path("OVERLORD_STATE_DIR", env)?.unwrap_or_else(|| live_state_dir(env));
        refuse_live(&dir, env).map(StateDir)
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

    /// The HMAC key of Vigie's webhooks and events: 32 random bytes in hex, 0600.
    pub fn vigie_webhook_key_file(&self) -> PathBuf {
        self.0.join(VIGIE_WEBHOOK_KEY_FILE)
    }

    /// The key sessions' browser proofs are signed with, 0600.
    pub fn browser_key_file(&self) -> PathBuf {
        self.0.join(BROWSER_KEY_FILE)
    }

    /// The one-time token that enrolls the first passkey, 0600; consumed by the enrollment.
    pub fn web_enroll_token_file(&self) -> PathBuf {
        self.0.join(WEB_ENROLL_TOKEN_FILE)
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

    /// A node's private directories (0700) of its approved runs, one each while it runs: its password prompt's askpass.
    pub fn node_approval_runs_dir(&self) -> PathBuf {
        self.0.join("node-approval-runs")
    }

    /// One file per panel pane: the commit it started from, and a notice the `prefix+a` action leaves for it.
    pub fn panel_dir(&self) -> PathBuf {
        self.0.join("panel")
    }
}

/// `Europe/Paris` from the tz database; UTC on a host without one (jiff bundles no tzdb on macOS or Linux).
fn workspace_tz() -> TimeZone {
    TimeZone::get(TZ).unwrap_or(TimeZone::UTC)
}

/// The timestamp `seconds` after the epoch, `None` outside jiff's range (or NaN).
pub fn timestamp(seconds: f64) -> Option<Timestamp> {
    SignedDuration::try_from_secs_f64(seconds)
        .and_then(Timestamp::from_duration)
        .ok()
}

/// `HH:MM` of an epoch second on the workspace's wall clock (`TZ`): how every line to the main session names a time. JS
/// truncates the millisecond toward zero; a timestamp no `Date` holds (NaN) is `Invalid Date`, where `Intl` throws.
pub fn hhmm(ts: f64) -> String {
    timestamp((ts * 1000.0).trunc() / 1000.0).map_or_else(
        || "Invalid Date".to_owned(),
        |stamp| {
            stamp
                .to_zoned_datetime(workspace_tz())
                .strftime("%H:%M")
                .to_string()
        },
    )
}

/// Where the log lines of one thread go instead of stderr: the lines of a verb overlordd runs for a client, which are
/// that client's to print (its stderr), unstamped. The subscriber (`overlord::telemetry::subscriber`) writes there.
pub type LogSink = std::sync::Arc<std::sync::Mutex<String>>;

thread_local! {
    static LOG_SINK: std::cell::RefCell<Option<LogSink>> = const { std::cell::RefCell::new(None) };
}

/// Sends this thread's log lines to `sink` (`None`: back to stderr).
pub fn set_log_sink(sink: Option<LogSink>) {
    LOG_SINK.with(|current| *current.borrow_mut() = sink);
}

/// This thread's [`LogSink`], if it has one.
pub fn log_sink() -> Option<LogSink> {
    LOG_SINK.with(|current| current.borrow().clone())
}

/// Epoch seconds → `YYYY-MM-DDTHH:MM:SSZ`, fraction dropped (floored); `None` stays `None`, and so does a timestamp
/// no `Date` holds (where `toISOString` throws).
pub fn iso(ts: Option<f64>) -> Option<String> {
    let stamp = timestamp(ts?.floor())?;
    Some(stamp.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// `new Date(ts * 1000).toISOString()`: `YYYY-MM-DDTHH:MM:SS.mmmZ`, the millisecond truncated (`Date`'s `TimeClip`); a
/// timestamp no `Date` holds is `Invalid time value`, where `toISOString` throws. The whole milliseconds become an
/// integer through a duration of that many seconds (exact, with no float cast): dividing them back by 1000 as a float
/// would land a hair under the millisecond and print the one before.
pub fn iso_millis(ts: f64) -> Result<String, Error> {
    SignedDuration::try_from_secs_f64((ts * 1000.0).trunc())
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis.as_secs()).ok())
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .ok_or_else(|| Error::internal(format!("Invalid time value: {ts}")))
}

static ISO_TS: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "a constant pattern: the parse_ts tests compile it, so a bad edit fails them, never a user"
    )]
    Regex::new(
        r"^(?<y>[0-9]{4})-(?<mo>[0-9]{2})-(?<d>[0-9]{2})[T ](?<h>[0-9]{2}):(?<mi>[0-9]{2})(?::(?<s>[0-9]{2})(?:\.(?<frac>[0-9]+))?)?(?<zone>Z|[+-][0-9]{2}:?[0-9]{2})?$",
    )
    .expect("ISO_TS compiles")
});

/// ISO-8601 timestamp (`2026-11-20T16:24:53.792753Z`, maybe `+00:00`) → epoch seconds. Parsed by hand, as TS does,
/// with `Date`'s field arithmetic: a two-digit year (`0050`) is 19xx and out-of-range fields roll over (month `13` is
/// next January). No zone means local time (the system zone), as Python's naive `timestamp()`.
pub fn parse_ts(s: &str) -> Result<f64, Error> {
    let invalid = || Error::Internal(format!("Invalid isoformat string: '{s}'"));
    let g = ISO_TS.captures(s).ok_or_else(invalid)?;
    let field = |name: &str| -> f64 {
        g.name(name)
            .and_then(|m| m.as_str().parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let micros = g.name("frac").map_or(0.0, |frac| {
        let six: String = frac
            .as_str()
            .chars()
            .chain(std::iter::repeat('0'))
            .take(6)
            .collect();
        six.parse::<f64>().unwrap_or(0.0) / 1e6
    });
    let wall = date_utc(
        field("y"),
        field("mo") - 1.0,
        field("d"),
        field("h"),
        field("mi"),
        field("s"),
    );
    let Some(zone) = g.name("zone").map(|m| m.as_str()) else {
        let civil = timestamp(wall)
            .ok_or_else(invalid)?
            .to_zoned_datetime(TimeZone::UTC)
            .datetime();
        let local = TimeZone::system()
            .to_ambiguous_zoned_datetime(civil)
            .compatible()
            .map_err(|_| invalid())?;
        return Ok(local.timestamp().as_duration().as_secs_f64() + micros);
    };
    let utc = wall + micros;
    if zone == "Z" {
        return Ok(utc);
    }
    let sign = if zone.starts_with('-') { -1.0 } else { 1.0 };
    let digits: String = zone.chars().skip(1).filter(|c| *c != ':').collect();
    let (hours, minutes) = digits.split_at(2.min(digits.len()));
    let number = |text: &str| text.parse::<f64>().unwrap_or(0.0);
    Ok(utc - sign * (number(hours) * 3600.0 + number(minutes) * 60.0))
}

/// `Date.UTC(year, month, day, hour, minute, second) / 1000`: ECMAScript's MakeDay/MakeTime, in f64 like JS, with a
/// year 0..=99 read as 1900 + year and every field allowed to roll over.
fn date_utc(year: f64, month: f64, day: f64, hour: f64, minute: f64, second: f64) -> f64 {
    let year = if (0.0..=99.0).contains(&year) {
        1900.0 + year
    } else {
        year
    };
    let year = year + (month / 12.0).floor();
    let month = month.rem_euclid(12.0) + 1.0;
    let days = days_from_civil(year, month, 1.0) + day - 1.0;
    days * 86_400.0 + hour * 3600.0 + minute * 60.0 + second
}

/// Days since 1970-01-01 of a proleptic Gregorian date (`month` 1..=12), Howard Hinnant's algorithm.
fn days_from_civil(year: f64, month: f64, day: f64) -> f64 {
    let year = if month <= 2.0 { year - 1.0 } else { year };
    let era = (year / 400.0).floor();
    let yoe = year - era * 400.0;
    let mp = (month + 9.0) % 12.0;
    let doy = ((153.0 * mp + 2.0) / 5.0).floor() + day - 1.0;
    let doe = yoe * 365.0 + (yoe / 4.0).floor() - (yoe / 100.0).floor() + doy;
    era * 146_097.0 + doe - 719_468.0
}

/// The port overlordd's API listens on, as `env` says: `OVERLORD_API_PORT`, else `API_PORT`.
pub fn api_port(env: &Env) -> String {
    env.get("OVERLORD_API_PORT")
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

/// The TS state tests' `iso / parseTs` block (2 cases; the `bind files` block ports with `bind.ts`, Task 6's layer)
/// and the TS isolation tests' cases 1, 3, 4 and 5 in-process through `refuse_live` /
/// `StateDir::resolve` with a built `Env` (case 4's `OVERLORD_DB` half is dropped: Rust ignores `$OVERLORD_DB`; case 5
/// resolves a test world's env, built here as `World` builds it; case 2 needs the db and is Task 6's; case 6's fetch
/// half is `http.rs`'s, its `notify` half `crates/overlord/tests/it/notify.rs`'s). Plus the plan's `hhmm` and
/// Date-arithmetic cases (the log line's are `overlord::telemetry::subscriber`'s).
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
        SECRET_FILES, SESSION_HOST_SOCKET, StateDir, TEST_MARK, api_port, env_path, hhmm, iso,
        iso_millis, open_lock_file, parse_ts, refuse_live,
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
            dir.web_enroll_token_file(),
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

    #[test]
    fn iso_drops_the_fraction_and_keeps_null() {
        assert_eq!(
            iso(Some(1_800_000_000.9)).as_deref(),
            Some("2027-01-15T08:00:00Z")
        );
        assert_eq!(iso(None), None);
        assert_eq!(iso(Some(f64::NAN)), None);
    }

    #[test]
    fn iso_millis_truncates_to_the_millisecond_and_refuses_nan() {
        assert_eq!(
            iso_millis(1_800_000_000.123_9).unwrap(),
            "2027-01-15T08:00:00.123Z"
        );
        assert_eq!(
            iso_millis(1_800_000_000.0).unwrap(),
            "2027-01-15T08:00:00.000Z"
        );
        assert_eq!(
            iso_millis(f64::NAN),
            Err(Error::Internal("Invalid time value: NaN".to_owned()))
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn parse_ts_reads_the_z_and_offset_forms_with_6_digit_fractions() {
        assert_eq!(parse_ts("2027-01-15T08:00:00Z").unwrap(), 1_800_000_000.0);
        assert_eq!(
            parse_ts("2027-01-15T08:00:00.500000Z").unwrap(),
            1_800_000_000.5
        );
        assert_eq!(parse_ts("2027-01-15T08:01:00.5Z").unwrap(), 1_800_000_060.5);
        assert_eq!(
            parse_ts("2027-01-15T09:00:00+01:00").unwrap(),
            1_800_000_000.0
        );
        let close = parse_ts("2026-11-20T16:24:53.792753+00:00").unwrap();
        assert!((close - 1_795_191_893.792_753).abs() < 5e-7, "{close}");
        assert_eq!(
            parse_ts("yesterday"),
            Err(Error::Internal(
                "Invalid isoformat string: 'yesterday'".to_owned()
            ))
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn parse_ts_rolls_fields_over_as_date_does() {
        // bun: Date.UTC(50, 0, 1) / 1000, Date.UTC(2027, 12, 32, 25, 61, 61) / 1000.
        assert_eq!(parse_ts("0050-01-01T00:00:00Z").unwrap(), -631_152_000.0);
        assert_eq!(parse_ts("2027-13-32T25:61:61Z").unwrap(), 1_833_069_721.0);
        assert_eq!(parse_ts("2027-01-15 07:00-0100").unwrap(), 1_800_000_000.0);
        assert!(parse_ts("2027-01-15T08:00:00").is_ok());
    }

    #[test]
    fn hhmm_is_the_paris_wall_clock() {
        assert_eq!(hhmm(1_800_000_000.0), "09:00");
        assert_eq!(hhmm(1_800_000_000.0 + 6.0 * 30.0 * 86_400.0), "10:00");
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
        assert_eq!(dir.web_enroll_token_file(), state.join("web-enroll-token"));
        assert_eq!(dir.panel_dir(), state.join("panel"));
        assert_eq!(api_port(&env), "7380");
        assert_eq!(api_port(&env.with("OVERLORD_API_PORT", "9")), "9");
    }
}
