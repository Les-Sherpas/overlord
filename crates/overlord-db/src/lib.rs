//! overlord's SQLite db, built by `MIGRATIONS`: one schema (`schema.sql`, step 1), and the forward migrations after
//! it.
//!
//! Every handle runs with WAL, foreign keys and a 10 s busy timeout. A db this code may migrate (`may_migrate`) is
//! brought to `SCHEMA_VERSION`, and one already past it (an install rolled back over a migration) opens as it is: no
//! check refuses it. A standalone open from outside the install on the live db, or a standalone read-only open,
//! requires the exact version (`require_schema`). A read-only sibling uses the schema already accepted by its handle.

mod citation;
pub mod history;
pub mod ids;
pub mod migrations;
pub mod state;

pub use migrations::MIGRATIONS;

use std::fs::{File, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use overlord_core::state::{live_state_dir, refuse_live};
use overlord_core::version::install_dir;
use overlord_core::{Env, Error};
use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

/// The db's file name in the state dir.
pub const DB_FILE: &str = "state.db";
/// The whole schema at the cutover: step 1 of `MIGRATIONS`.
pub const SCHEMA: &str = include_str!("../schema.sql");
/// `user_version` of a db every step of `MIGRATIONS` has run on.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_wrap,
    reason = "a list's length in a const, where `i64::try_from` cannot run; a list of 2^63 steps does not build"
)]
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

const BUSY_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a writer waiting on another's lock tries again, and how often one yielding to waiting writers looks
/// whether they got in.
const BUSY_POLL: Duration = Duration::from_millis(1);

/// The longest `Db::tx` yields to marked waiters before it begins anyway. A waiter gets in within a few `BUSY_POLL`s;
/// a mark held longer belongs to a waiter that cannot take its turn (a CLI stopped by Ctrl-Z or a debugger inside its
/// sleep), and must not slow every other writer to one transaction per `BUSY_TIMEOUT`.
const YIELD_LIMIT: Duration = Duration::from_millis(100);

/// The file beside a db (`state.db-waiters`) that writers waiting on its write lock hold a shared `flock` on while
/// they sleep between tries: `Db::tx` sees it held and lets them in before it begins (`yield_to_waiting_writers`).
/// SQLite's lock is no queue: a writer that commits and begins again within µs takes it back before any waiter tries,
/// however often they try, so without this a writer committing back to back holds the db for its whole burst and a
/// waiter starves past `BUSY_TIMEOUT` ("database is locked"). A `flock` is per open file, so it marks a waiter to
/// connections of the same process as to other processes; it is gone when its process dies.
const WAITERS_SUFFIX: &str = "-waiters";

fn open_waiters(db: &Path) -> Result<File, Error> {
    let mut name = db.as_os_str().to_owned();
    name.push(WAITERS_SUFFIX);
    let path = PathBuf::from(name);
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| Error::io(&path, &e))
}

/// Wait on another connection's lock for up to `BUSY_TIMEOUT` of wall-clock time, trying again every `BUSY_POLL`,
/// holding the shared mark on `waiters` while asleep (released before each try, so it never outlives the wait).
/// SQLite's own `busy_timeout` handler backs off to one try per 100 ms and counts the time it meant to sleep, not the
/// time that passed.
fn wait_while_busy(conn: &mut Connection, waiters: Option<Arc<File>>) -> rusqlite::Result<()> {
    let mut deadline = Instant::now();
    conn.busy_handler(Some(move |tries: i32| {
        // `tries` restarts at 0 for each lock the connection waits on.
        if tries == 0 {
            deadline = Instant::now() + BUSY_TIMEOUT;
        }
        if Instant::now() >= deadline {
            return false;
        }
        // Best effort: a writer that misses the mark only waits as it would without it.
        let marked = waiters.as_ref().filter(|w| w.try_lock_shared().is_ok());
        std::thread::sleep(BUSY_POLL);
        if let Some(w) = marked {
            let _ = w.unlock();
        }
        true
    }))
}

/// Before a write transaction: while another writer waits on the db (holds the shared mark on `waiters`), sleep and
/// let it take the lock, for up to `YIELD_LIMIT`.
fn yield_to_waiting_writers(waiters: &File) {
    let deadline = Instant::now() + YIELD_LIMIT;
    while waiters.try_lock().is_err() && Instant::now() < deadline {
        std::thread::sleep(BUSY_POLL);
    }
    let _ = waiters.unlock();
}

/// One migration step, run inside its own `BEGIN IMMEDIATE`.
pub type Step<'a> = &'a dyn Fn(&Connection) -> rusqlite::Result<()>;

/// `dir/state.db`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(DB_FILE)
}

/// The live db: what overlordd and the installed `overlord` open, `state.db` in the live state dir.
pub fn live_db_path(env: &Env) -> PathBuf {
    path_in(&live_state_dir(env))
}

fn read_user_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Run every step past the db's `user_version`, each in its own `BEGIN IMMEDIATE`. The version is read again under
/// each step's write lock: a connection that waited for the lock while another migrated finds the step applied and
/// runs only what is still missing, so a step never runs twice. A db already current takes no lock. A failing step
/// rolls back whole and leaves the version.
///
/// Before each step, a file db's writers marked waiting go first (`yield_to_waiting_writers`): a fresh db runs every
/// step back to back, and a second first open waiting on the lock would otherwise starve through the whole build and
/// fail past `BUSY_TIMEOUT` ("database is locked"). It waits for one step instead, then runs the next itself.
///
/// Steps run with foreign keys off, so one may rebuild a table others reference: `PRAGMA foreign_keys` cannot change
/// inside a transaction, so a step cannot turn them off itself. When the connection enforced them, each step ends
/// with `PRAGMA foreign_key_check` and a step that leaves a dangling reference is refused (rolled back, version
/// kept). The setting is restored on every return (`ran.and(restored)`: a step's error wins over the restore's).
///
/// A file db with data is copied to `<path>.v23.bak` before step 24 runs on it, and to `<path>.v46.bak` before step 47
/// drops the to-do tables (`BACKED_UP_VERSIONS`).
pub fn migrate(conn: &Connection, steps: &[Step<'_>]) -> rusqlite::Result<()> {
    let count = i64::try_from(steps.len()).unwrap_or(i64::MAX);
    if read_user_version(conn)? >= count {
        return Ok(());
    }
    let enforced: bool = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    if enforced {
        conn.pragma_update(None, "foreign_keys", false)?;
    }
    // Best effort: without the marks file a waiting writer only waits as it would without it.
    let waiters = conn
        .path()
        .filter(|p| !p.is_empty())
        .and_then(|p| open_waiters(Path::new(p)).ok());
    let ran = run_steps(conn, steps, enforced, waiters.as_ref());
    let restored = if enforced {
        conn.pragma_update(None, "foreign_keys", true)
    } else {
        Ok(())
    };
    ran.and(restored)
}

/// The `user_version`s steps 24 and 47 run on: the last schema a release before each reads. A db with data is copied
/// beside itself before such a step (`back_up`), since the upgrade's automatic rollback runs the old release, which
/// cannot open what step 24 leaves, and step 47 drops tables only a copy still holds.
const BACKED_UP_VERSIONS: [i64; 2] = [23, 46];

fn run_steps(
    conn: &Connection,
    steps: &[Step<'_>],
    check: bool,
    waiters: Option<&File>,
) -> rusqlite::Result<()> {
    // Whether the first version this run read was 0: a fresh db holds nothing to back up.
    let mut started_fresh = None;
    loop {
        if let Some(waiters) = waiters {
            yield_to_waiting_writers(waiters);
        }
        // Dropped on any error before `commit`: rolled back.
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let version = read_user_version(&tx)?;
        let Some(step) = usize::try_from(version).ok().and_then(|v| steps.get(v)) else {
            return tx.commit();
        };
        let fresh = *started_fresh.get_or_insert(version == 0);
        if BACKED_UP_VERSIONS.contains(&version) && !fresh {
            back_up(&tx, version)?;
        }
        step(&tx)?;
        if check {
            foreign_key_check(&tx, version + 1)?;
        }
        tx.pragma_update(None, "user_version", version + 1)?;
        tx.commit()?;
    }
}

/// Copy the db, at `version`, to `<path>.v<version>.bak`, under the write lock of the step about to run, so the copy
/// is the db no step past `version` touched. The copy reads through a connection of its own (the backup API refuses a
/// source connection inside a write transaction); the lock still admits readers. An in-memory db has no file to keep.
fn back_up(conn: &Connection, version: i64) -> rusqlite::Result<()> {
    let Some(path) = conn.path().filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    let mut source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    wait_while_busy(&mut source, None)?;
    let mut copy = Connection::open(format!("{path}.v{version}.bak"))?;
    Backup::new(&source, &mut copy)?.run_to_completion(i32::MAX, Duration::ZERO, None)
}

/// The first dangling reference `PRAGMA foreign_key_check` finds after step `step`, as a constraint error naming it.
fn foreign_key_check(conn: &Connection, step: i64) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let mut rows = stmt.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(());
    };
    let table: String = row.get(0)?;
    let rowid: Option<i64> = row.get(1)?;
    let parent: String = row.get(2)?;
    let at = rowid.map_or_else(|| "a row".to_owned(), |id| format!("row {id}"));
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY),
        Some(format!(
            "migration {step} left a dangling reference: {table} {at} has no {parent} row"
        )),
    ))
}

/// `realpath`, else the path made absolute and normalized as Node's `path.resolve` does.
pub fn canonical(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether the code at `code` may migrate the db at `path`. Code inside the install (`install_dir`, through its
/// `current` link or the `versions/<sha>` target it points at) always may. Any other tree may migrate any db but the
/// live one: a test or a scratch db still builds itself, while a migration that is uncommitted, or pulled ahead of the
/// install, never reaches the live db. A missing install dir holds no code.
pub fn may_migrate(path: &Path, code: &Path, live: &Path, env: &Env) -> bool {
    if canonical(path) != canonical(live) {
        return true;
    }
    let code = canonical(code);
    let install = canonical(&install_dir(env));
    code != install && code.starts_with(&install)
}

/// A db this code may not migrate opens only at exactly the schema this code was written for.
pub(crate) fn require_schema(
    conn: &Connection,
    path: &Path,
    expected: i64,
    env: &Env,
) -> Result<(), Error> {
    let version = read_user_version(conn)?;
    if version < expected {
        return Err(Error::refused(format!(
            "{} is at schema {version} and this code expects {expected}: only the installed overlord ({}) migrates \
             the live db, so run `overlord upgrade` to ship migrations {}–{expected}",
            path.display(),
            install_dir(env).display(),
            version + 1,
        )));
    }
    if version > expected {
        return Err(Error::refused(format!(
            "{} is at schema {version}, newer than this code's {expected}: this tree is behind the installed \
             overlord; pull it before using it on the live db",
            path.display(),
        )));
    }
    Ok(())
}

/// `PRAGMA journal_mode=WAL`, retried while SQLite answers busy. Switching a fresh file to WAL needs a lock SQLite
/// will not wait for through the busy handler when another first open holds one (deadlock avoidance answers
/// `SQLITE_BUSY` at once), so two processes opening a new db together would see "database is locked": retry for up
/// to the busy timeout instead.
fn wal(conn: &Connection) -> rusqlite::Result<()> {
    let deadline = std::time::Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
        {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            done => return done.map(drop),
        }
    }
}

/// `synchronous=OFF` when `env` is a test process's (`OVERLORD_UNDER_TEST`): its db dies with its temp dir, and on a CI
/// disk the syncs of one test's fixture and writes cost seconds. Compiled only into test builds (`cfg(test)`, or the
/// `unsynced` feature, which only overlord's dev-dependencies enable): a shipped binary keeps SQLite's `FULL` whatever
/// its environment. Only `Db::open`'s connections: the read-only handle and `back_up`'s copy keep `FULL` in a test too.
#[cfg(any(test, feature = "unsynced"))]
fn unsynced_in_tests(conn: &Connection, env: &Env) -> rusqlite::Result<()> {
    if env.get(overlord_core::state::TEST_MARK).is_some() {
        conn.pragma_update(None, "synchronous", "OFF")?;
    }
    Ok(())
}

/// The error opening `path` failed with, naming the path (SQLite's own message does not).
fn open_error(path: &Path, e: &rusqlite::Error) -> Error {
    Error::internal(format!("{}: {e}", path.display()))
}

/// A handle on the db, and the file it opened.
#[derive(Debug)]
pub struct Db {
    conn: Connection,
    path: PathBuf,
    /// The db's `WAITERS_SUFFIX` file: `None` for a handle that never writes (read-only, in memory). Shared with the
    /// connection's busy handler rather than `dup`ed: the mark is per open file either way, and a handle costs one fd.
    waiters: Option<Arc<File>>,
}

impl Db {
    /// Open the db with WAL, foreign keys and a 10 s busy timeout, its parent dir created: migrated to
    /// `SCHEMA_VERSION` when this code may migrate it (`may_migrate`), else refused unless it is already at exactly
    /// that version (`require_schema`). A test process (`OVERLORD_UNDER_TEST`) never opens the live state dir, and in a
    /// test build skips the fsync per commit (`unsynced_in_tests`). The code that may migrate is the running
    /// executable's install.
    pub fn open(path: &Path, env: &Env) -> Result<Db, Error> {
        Db::open_with_code(path, env, std::env::current_exe)
    }

    /// [`Db::open`] as the executable `code` names would open it: `code` is what `may_migrate` weighs, asked only once
    /// the live db is not refused and the parent dir exists.
    pub fn open_with_code(
        path: &Path,
        env: &Env,
        code: impl FnOnce() -> std::io::Result<PathBuf>,
    ) -> Result<Db, Error> {
        refuse_live(path, env)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, &e))?;
        }
        let waiters = Arc::new(open_waiters(path)?);
        let open = || -> Result<Connection, Error> {
            let mut conn = Connection::open(path).map_err(|e| open_error(path, &e))?;
            wait_while_busy(&mut conn, Some(Arc::clone(&waiters)))?;
            wal(&conn).map_err(|e| open_error(path, &e))?;
            conn.pragma_update(None, "foreign_keys", true)?;
            #[cfg(any(test, feature = "unsynced"))]
            unsynced_in_tests(&conn, env)?;
            Ok(conn)
        };
        let code = code()?;
        if may_migrate(path, &code, &live_db_path(env), env) {
            // Migrated on a handle of its own, closed before the handle callers get: their statements never see a
            // schema that changed under them.
            let migrating = open()?;
            migrate(&migrating, MIGRATIONS)?;
            drop(migrating);
            return Ok(Db {
                conn: open()?,
                path: path.to_path_buf(),
                waiters: Some(waiters),
            });
        }
        let conn = open()?;
        require_schema(&conn, path, SCHEMA_VERSION, env)?;
        Ok(Db {
            conn,
            path: path.to_path_buf(),
            waiters: Some(waiters),
        })
    }

    /// Open an existing db read-only: no pragma that writes, no migration, exactly `SCHEMA_VERSION`. A missing file
    /// is an error naming it. Foreign keys are enforced here as on a writable handle (the pragma is a connection
    /// setting, not a write), so a read joined through one of the schema's references sees the same rows either way.
    pub fn open_read_only(path: &Path, env: &Env) -> Result<Db, Error> {
        refuse_live(path, env)?;
        let db = Self::read_only_connection(path)?;
        require_schema(&db.conn, path, SCHEMA_VERSION, env)?;
        Ok(db)
    }

    /// Open an independent query-only connection to this handle's existing database file.
    ///
    /// The original open owns schema admission, including additive schemas accepted during installed rollback.
    /// This does not recheck the version, create a database, or migrate it. Use [`Db::open_read_only`] for an
    /// independent path that has not already been opened as a `Db`.
    ///
    /// # Errors
    ///
    /// Returns an error if this handle has no usable on-disk filename or the sibling cannot be opened or configured.
    pub fn open_read_only_sibling(&self) -> Result<Db, Error> {
        let db = self.sibling_connection()?;
        db.conn.pragma_update(None, "query_only", true)?;
        Ok(db)
    }

    fn sibling_connection(&self) -> Result<Db, Error> {
        match self.conn.path() {
            Some(path) if !path.is_empty() => return Self::read_only_connection(Path::new(path)),
            #[cfg(unix)]
            None => {
                use std::ffi::OsStr;
                use std::os::unix::ffi::OsStrExt;

                // `Connection::path()` cannot express non-UTF-8 filenames. Use the bytes of SQLite's
                // resolved main filename, not the original open argument (which can be a URI).
                let mut stmt = self.conn.prepare("PRAGMA database_list")?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    if row.get_ref(1)?.as_bytes().map_err(Error::internal)? == b"main" {
                        let file = row.get_ref(2)?.as_bytes().map_err(Error::internal)?;
                        if !file.is_empty() {
                            return Self::read_only_connection(Path::new(OsStr::from_bytes(file)));
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
        Err(Error::refused(
            "a read-only sibling requires an on-disk database path",
        ))
    }

    fn read_only_connection(path: &Path) -> Result<Db, Error> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI;
        let mut conn =
            Connection::open_with_flags(path, flags).map_err(|e| open_error(path, &e))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        wait_while_busy(&mut conn, None)?;
        Ok(Db {
            conn,
            path: path.to_path_buf(),
            waiters: None,
        })
    }

    /// The file this handle opened: a backup beside it is the db's own.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Inside `tx`: what `ids::next_id` requires.
    pub fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    /// `BEGIN IMMEDIATE` … `COMMIT` when `f` returns `Ok`, rolled back when it returns `Err`. Writers already waiting
    /// on the db go first (`WAITERS_SUFFIX`).
    pub fn tx<T, E: From<rusqlite::Error>>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, E>,
    ) -> Result<T, E> {
        if let Some(waiters) = &self.waiters {
            yield_to_waiting_writers(waiters);
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        // An `Err` drops `tx` uncommitted: rolled back.
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// `f` in the caller's transaction when one is open, else in a [`Db::tx`] of its own: several writes that must
    /// land together (a fact and its `ticket_history` row) without nesting a `BEGIN`.
    pub fn atomically<T, E: From<rusqlite::Error>>(
        &self,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if self.in_transaction() {
            f()
        } else {
            self.tx(|_| f())
        }
    }

    /// `f` inside `BEGIN IMMEDIATE`, then rolled back whatever it returns: what a write would do, read and undone (a
    /// preview). Refused inside an open transaction, whose writes it could not undo alone.
    pub fn rolled_back<T, E: From<rusqlite::Error>>(
        &self,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if self.in_transaction() {
            return Err(E::from(rusqlite::Error::InvalidQuery));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let out = f();
        tx.rollback()?;
        out
    }

    #[cfg(test)]
    pub fn user_version(&self) -> rusqlite::Result<i64> {
        read_user_version(&self.conn)
    }
}

/// The schema built once per process, in memory, by every step of `MIGRATIONS` with foreign keys enforced as
/// `Db::open` runs them: each `testdb` copies it.
#[allow(
    clippy::expect_used,
    reason = "fixed steps on an in-memory db: a failure is a bug in a migration"
)]
static TEMPLATE: LazyLock<Mutex<Connection>> = LazyLock::new(|| {
    let conn = Connection::open_in_memory().expect("an in-memory db opens");
    conn.pragma_update(None, "foreign_keys", true)
        .expect("foreign keys turn on");
    migrate(&conn, MIGRATIONS).expect("the migrations build");
    Mutex::new(conn)
});

/// A fresh in-memory db at `SCHEMA_VERSION`, foreign keys on: a page copy (the backup API) of a per-process template,
/// so no test replays the schema. Two calls give two independent dbs.
///
/// # Panics
///
/// When SQLite cannot open or copy an in-memory db, or a step of `MIGRATIONS` fails: a bug in the test infrastructure,
/// never an outcome a test checks.
#[allow(
    clippy::expect_used,
    reason = "copying a fixed in-memory db into another: a failure is a test-infrastructure bug, not an outcome"
)]
pub fn testdb() -> Db {
    let mut conn = Connection::open_in_memory().expect("an in-memory db opens");
    {
        // A panic while copying only poisons the lock: the template itself is never written after it is built.
        let template = TEMPLATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Backup::new(&template, &mut conn)
            .expect("a backup of the template starts")
            // Every page in one step (rusqlite 0.43 asserts a positive count, where SQLite's -1 means "all").
            .run_to_completion(i32::MAX, Duration::ZERO, None)
            .expect("the template copies");
    }
    conn.pragma_update(None, "foreign_keys", true)
        .expect("foreign keys turn on");
    Db {
        conn,
        path: PathBuf::from(":memory:"),
        waiters: None,
    }
}

#[cfg(test)]
mod tests;
