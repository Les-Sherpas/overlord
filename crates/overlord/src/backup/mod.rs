//! `overlord backup` and the run the `backup.run` job does, overlord's state and its agent dir, encrypted, to the user's
//! NAS every hour.
//!
//! Retention: the newest hourlies and the newest of each daily UTC day `backup.keep` covers. The target's copy
//! must match the local SHA-256 before it is kept, and a run is a row in `backups`: a failed job stays pending and the
//! queue retries it. All of it is sync I/O; the job handler runs it on the blocking pool.

pub mod handlers;
pub mod naming;
pub mod schedule;
pub mod seal;
pub mod snapshot;
pub mod transport;

use std::fs;
use std::path::{Path, PathBuf};

use overlord_core::errors::ERROR_TEXT_MAX;
use overlord_core::json::{slice_utf16, stringify};
use overlord_core::state::{StateDir, iso};
use overlord_core::version::agent_dir;
use overlord_core::{Clock, Env, Error, Exec};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Map, Value, json};

use crate::config::daemon::{backup_target, configured_backup_target};
use crate::secrets::age::identities;
use snapshot::{SnapshotSources, integrity};
use transport::{TRANSFER_TIMEOUT, rsync, split_target};

/// Failed runs in a row before the main session is told: one failure is a blip the next retry may clear.
pub const FAILING_RUNS: i64 = 3;

/// Why a backup step failed; [`Failure::name`] is the JS class `runRecorded` writes into the row and the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Refused as stated (TS `BackupError`): bad archive, checksum mismatch, unreadable source.
    Backup(String),
    /// SQLite's own error (Bun's `SQLiteError`).
    Sqlite(String),
    /// Anything else (a plain `Error`): the file system, a setting.
    Other(String),
}

impl Failure {
    pub fn name(&self) -> &'static str {
        match self {
            Failure::Backup(_) => "BackupError",
            Failure::Sqlite(_) => "SQLiteError",
            Failure::Other(_) => "Error",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Failure::Backup(m) | Failure::Sqlite(m) | Failure::Other(m) => m,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Failure {}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Failure {
        Failure::Other(e.to_string())
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(e: rusqlite::Error) -> Failure {
        Failure::Sqlite(e.to_string())
    }
}

impl From<Error> for Failure {
    fn from(e: Error) -> Failure {
        Failure::Other(e.message().to_owned())
    }
}

/// An I/O failure naming the path it happened at (Rust's error text does not).
pub(crate) fn io_at(path: &Path, e: &std::io::Error) -> Failure {
    Failure::Other(format!("{}: {e}", path.display()))
}

/// What one run left on the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub file: String,
    pub bytes: u64,
    pub parts: Vec<String>,
    pub pruned: Vec<String>,
}

impl RunResult {
    /// `{file, bytes, parts, pruned}`, the verb's output and the job's result.
    pub fn json(&self) -> Value {
        json!({ "file": self.file, "bytes": self.bytes, "parts": self.parts, "pruned": self.pruned })
    }
}

/// How many archives the target keeps (`backup.keep`, `overlordd.json`, a whole number of seconds).
pub(crate) fn retention(env: &Env) -> naming::Retention {
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::BACKUP_KEEP,
        crate::config::daemon::BACKUP_KEEP_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::BACKUP_KEEP_DEFAULT);
    naming::Retention::of(seconds)
}

/// Snapshot, encrypt, upload, verify, prune; the archive stamped with `now`.
pub fn run_backup(
    env: &Env,
    exec: &dyn Exec,
    target: &str,
    now: f64,
    sources: &SnapshotSources,
) -> Result<RunResult, Failure> {
    let tmp = tempfile::Builder::new()
        .prefix("overlord-backup-")
        .tempdir()?;
    let snap = snapshot::snapshot(env, tmp.path(), now, sources)?;
    let size = fs::metadata(&snap.path)
        .map_err(|e| io_at(&snap.path, &e))?
        .len();
    transport::upload(exec, &snap.path, target)?;
    let pruned = naming::to_prune(&transport::list(exec, target)?, retention(env));
    transport::remove(exec, target, &pruned)?;
    let name = snap
        .path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(RunResult {
        file: format!("{}/{name}", target.trim_end_matches('/')),
        bytes: size,
        parts: snap.parts,
        pruned,
    })
}

fn record(
    db: &Db,
    started: f64,
    ended: f64,
    out: Option<&RunResult>,
    error: Option<&str>,
) -> Result<(), Failure> {
    let detail = out.map_or_else(
        || Value::Object(Map::new()),
        |o| json!({ "parts": o.parts, "pruned": o.pruned }),
    );
    let bytes = out.map(|o| i64::try_from(o.bytes).unwrap_or(i64::MAX));
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO backups (started_ts, ended_ts, ok, file, bytes, error, detail) VALUES (?,?,?,?,?,?,?)",
            rusqlite::params![
                started,
                ended,
                i64::from(error.is_none()),
                out.map(|o| o.file.as_str()),
                bytes,
                error,
                stringify(&detail),
            ],
        )
    })?;
    Ok(())
}

/// [`run_backup`] plus its `backups` row and one log line, to `target` or else [`backup_target`]. A failure, no
/// target included, is recorded (`<Class>: <message>`, cut to `ERROR_TEXT_MAX`), logged, then returned.
pub fn run_recorded(
    db: &Db,
    env: &Env,
    exec: &dyn Exec,
    clock: &dyn Clock,
    target: Option<&str>,
    sources: &SnapshotSources,
) -> Result<RunResult, Failure> {
    let started = clock.now();
    // No target is a failed run too: it is recorded, naming `backup.target`.
    let to = match target.filter(|t| !t.is_empty()) {
        Some(t) => Ok(t.to_owned()),
        None => backup_target(env),
    };
    let (to, run) = match to {
        Ok(to) => {
            let run = run_backup(env, exec, &to, started, sources);
            (to, run)
        }
        Err(e) => ("no target".to_owned(), Err(Failure::from(e))),
    };
    match run {
        Ok(out) => {
            record(db, started, clock.now(), Some(&out), None)?;
            tracing::info!(
                "backup: ok {} {} B, pruned {}",
                out.file,
                out.bytes,
                out.pruned.len()
            );
            Ok(out)
        }
        Err(e) => {
            let full = format!("{}: {}", e.name(), e.message());
            let err = slice_utf16(&full, ERROR_TEXT_MAX);
            record(db, started, clock.now(), None, Some(err))?;
            tracing::info!("backup: FAILED to {to}: {err}");
            Err(e)
        }
    }
}

struct BackupRow {
    started_ts: f64,
    ended_ts: f64,
    file: Option<String>,
    bytes: Option<i64>,
    error: Option<String>,
}

fn row_json(r: Option<BackupRow>) -> Value {
    r.map_or(Value::Null, |r| {
        json!({
            "at": iso(Some(r.started_ts)),
            "file": r.file,
            "bytes": r.bytes,
            "error": r.error,
            "seconds": ((r.ended_ts - r.started_ts) * 10.0 + 0.5).floor() / 10.0,
        })
    })
}

/// `{target, last, last_ok, last_error}`: each the newest such row, `{at, file, bytes, error, seconds}`, or null.
pub fn status(db: &Db, env: &Env) -> Result<Value, Error> {
    let one = |filter: &str| -> Result<Option<BackupRow>, Error> {
        Ok(db
            .conn()
            .query_row(
                &format!(
                    "SELECT started_ts, ended_ts, file, bytes, error FROM backups {filter} ORDER BY id DESC LIMIT 1"
                ),
                [],
                |row| {
                    Ok(BackupRow {
                        started_ts: row.get(0)?,
                        ended_ts: row.get(1)?,
                        file: row.get(2)?,
                        bytes: row.get(3)?,
                        error: row.get(4)?,
                    })
                },
            )
            .optional()?)
    };
    Ok(json!({
        "target": configured_backup_target(env)?,
        "last": row_json(one("")?),
        "last_ok": row_json(one("WHERE ok=1")?),
        "last_error": row_json(one("WHERE ok=0")?),
    }))
}

/// The run of failed backups since the last good one: how many, when the first started, the newest error, and when
/// the newest error's cause started failing in a row ([`failure_cause`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BackupFailing {
    pub runs: i64,
    pub since: f64,
    pub error: String,
    /// The first failure of the trailing streak whose cause is the newest one's: `since` until the cause changes.
    pub cause_since: f64,
}

/// What a failed run failed on, to tell one breakage from the next: the reason that ends the error's first line (what
/// follows its last `": "`: `Connection timed out`, `No space left on device (os error #)`, `set backup.target`), every
/// digit run read as `#`. What comes before it (the run's random scratch dir, rsync's temp file, an archive name) and
/// the numbers in it (a byte count, a duration) change on every run and must not make each hourly run a new cause. The
/// 2026-12-11 incident: "no backup target" was told, fixed, and the "ssh … Connection timed out" that followed failed
/// for nine days under the same episode, told to nobody.
pub fn failure_cause(error: &str) -> String {
    let first = error.lines().next().unwrap_or("");
    let line = first
        .rsplit_once(": ")
        .map_or(first, |(_, reason)| reason)
        .trim();
    let mut cause = String::with_capacity(line.len());
    let mut in_digits = false;
    for c in line.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                cause.push('#');
            }
            in_digits = true;
        } else {
            cause.push(c);
            in_digits = false;
        }
    }
    cause
}

/// The failed backups since the last good one, once there are [`FAILING_RUNS`] of them; none while the backups
/// succeed, or have failed fewer times. Only the workspace holding the `backup` cron row takes backups, so only it is
/// told.
pub fn backup_failing(db: &Db, key: &str) -> Result<Option<BackupFailing>, Error> {
    let holds: Option<i64> = db
        .conn()
        .query_row(
            "SELECT 1 AS ok FROM crons WHERE workspace=? AND name='backup'",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    if holds.is_none() {
        return Ok(None);
    }
    // Newest first: the streak of the newest cause is read off the front, and only up to where it changes.
    let mut stmt = db.conn().prepare(
        "SELECT started_ts, COALESCE(error, '') FROM backups
          WHERE ok=0 AND id > COALESCE((SELECT MAX(id) FROM backups WHERE ok=1), 0)
          ORDER BY id DESC",
    )?;
    let failed = stmt
        .query_map([], |row| {
            Ok((row.get::<_, f64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let runs = i64::try_from(failed.len()).map_err(Error::internal)?;
    let (Some((_, error)), Some(&(since, _))) = (failed.first(), failed.last()) else {
        return Ok(None);
    };
    if runs < FAILING_RUNS {
        return Ok(None);
    }
    let cause = failure_cause(error);
    let cause_since = failed
        .iter()
        .take_while(|(_, e)| failure_cause(e) == cause)
        .last()
        .map_or(since, |&(at, _)| at);
    Ok(Some(BackupFailing {
        runs,
        since,
        error: error.clone(),
        cause_since,
    }))
}

/// Rename, or copy then delete where `to` is on another file system than the scratch dir (a mounted volume, an
/// external disk): `rename(2)` cannot cross one and says EXDEV.
fn move_into(from: &Path, to: &Path) -> Result<(), Failure> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            snapshot::copy_tree(from, to)?;
            let gone = if from.is_dir() {
                fs::remove_dir_all(from)
            } else {
                fs::remove_file(from)
            };
            gone.map_err(|e| io_at(from, &e))
        }
        Err(e) => Err(io_at(to, &e)),
    }
}

/// The archive (a local path or `host:/path`) copied into `dir`: where it landed.
fn fetch(exec: &dyn Exec, source: &str, dir: &Path) -> Result<PathBuf, Failure> {
    let (host, path) = split_target(source);
    let enc = dir.join(path.rsplit('/').next().unwrap_or("archive"));
    if let Some(host) = host {
        let from = format!("{host}:{path}");
        let enc_text = enc.to_string_lossy();
        transport::run(exec, rsync(&[&from, &enc_text]), TRANSFER_TIMEOUT)?;
    } else {
        fs::copy(&path, &enc).map_err(|e| io_at(Path::new(&path), &e))?;
    }
    Ok(enc)
}

/// The gzipped tar `plain` unpacked into `out`, whose `state/overlord.db` must pass its integrity check: the checks
/// made. A bad archive is refused before anything leaves `out`.
fn unpack_checked(source: &str, plain: &Path, out: &Path) -> Result<Map<String, Value>, Failure> {
    fs::create_dir_all(out).map_err(|e| io_at(out, &e))?;
    let file = fs::File::open(plain).map_err(|e| io_at(plain, &e))?;
    tar::Archive::new(flate2::read::GzDecoder::new(file))
        .unpack(out)
        .map_err(|e| io_at(plain, &e))?;
    let mut checks = Map::new();
    let db = out.join("state/overlord.db");
    if db.exists() {
        checks.insert(
            "state/overlord.db".to_owned(),
            Value::String(integrity(&db)?),
        );
    }
    if checks.get("state/overlord.db").and_then(Value::as_str) == Some("ok") {
        return Ok(checks);
    }
    let shown = if checks.is_empty() {
        "no state/overlord.db".to_owned()
    } else {
        stringify(&Value::Object(checks))
    };
    Err(Failure::Backup(format!(
        "integrity_check on {source}: {shown}"
    )))
}

/// Decrypt and unpack an archive (a local path or `host:/path`) into `to`, which must be absent or empty.
///
/// Nothing live is touched: the result lists where each part goes; moving them is the operator's step, with the stack
/// stopped.
pub fn restore(
    env: &Env,
    exec: &dyn Exec,
    source: &str,
    to: &Path,
    identity: Option<&Path>,
) -> Result<Value, Failure> {
    // TS `existsSync && readdirSync().length > 0`: only an absent directory passes unread; any other read failure
    // (not a directory, unreadable) refuses before a byte moves.
    match fs::read_dir(to) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(Failure::Backup(format!("{} is not empty", to.display())));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_at(to, &e)),
    }
    let keys = identities(env, identity)?;
    let tmp = tempfile::Builder::new()
        .prefix("overlord-restore-")
        .tempdir()?;
    let enc = fetch(exec, source, tmp.path())?;
    let plain = tmp.path().join("archive.tar.gz");
    seal::decrypt_file(source, &enc, &plain, &keys)?;
    let out = tmp.path().join("x");
    let checks = unpack_checked(source, &plain, &out)?;
    fs::create_dir_all(to).map_err(|e| io_at(to, &e))?;
    for entry in fs::read_dir(&out).map_err(|e| io_at(&out, &e))? {
        let entry = entry.map_err(|e| io_at(&out, &e))?;
        move_into(&entry.path(), &to.join(entry.file_name()))?;
    }
    let state = StateDir::resolve(env)?;
    Ok(json!({
        "to": to.to_string_lossy(),
        "integrity": checks,
        "into": {
            "state/": format!("the state volume ({})", state.path().display()),
            "agent/": format!("the agent dir ({})", agent_dir(env).display()),
        },
    }))
}

/// A snapshot, transport or SQLite failure as the verb's refusal, `backup: <message>`.
pub fn as_backup_verb(f: Failure) -> Error {
    let (Failure::Backup(message) | Failure::Sqlite(message) | Failure::Other(message)) = f;
    Error::refused(format!("backup: {message}"))
}
