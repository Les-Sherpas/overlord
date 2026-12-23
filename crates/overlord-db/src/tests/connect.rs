//! The TS db tests' `connect`, "only the installed realm migrates the live db", "concurrent first opens" and `tx`
//! cases, the TS install-dir test's `mayMigrate` and the TS isolation test's case 2 ("connect on the live db refuses
//! before creating anything").
//!
//! Left out:
//! - `connect` "a fresh db has the schema Python's migrations build": `tests/schema.rs`.
//! - "migrations from older dbs" (every case): one schema replaces the 103 migrations; there is no older db to
//!   migrate from.
//! - `tx` "refuses an async body": a Rust closure cannot hand `tx` a future where it returns a `Result`, so the
//!   compiler refuses it.
//!
//! The TS db is behind by `MIGRATIONS.length - 2`; with `schema.sql` as step 1, "behind" here is `user_version` 0 with
//! the tables present. The TS `{ migrate: false }` option is gone: those cases open the live db (`HOME` set so that
//! `live_db_path` is the test's file) from code outside the install, the test binary.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::fs::{File, OpenOptions};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::{
    BUSY_TIMEOUT, Db, SCHEMA_VERSION, WAITERS_SUFFIX, YIELD_LIMIT, live_db_path, may_migrate,
    migrate, testdb,
};
use overlord_core::{Env, Error};
use rusqlite::Connection;
use tempfile::TempDir;

const KEY: &str = "/test/realm";
const T0: f64 = 1_800_000_000.0;

/// A test process's env: `HOME` in the temp dir, so the live db is never the machine's.
fn env_in(dir: &Path) -> Env {
    Env::empty()
        .with("HOME", dir.to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1")
}

struct World {
    dir: TempDir,
    path: PathBuf,
    env: Env,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("realm.db");
    let env = env_in(dir.path());
    World { dir, path, env }
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn add_workspace(db: &Db, key: &str) {
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?2)",
            rusqlite::params![key, T0],
        )
        .unwrap();
}

// ── connect ──────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn connect_wal_foreign_keys_on_at_the_schema_version() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    let journal: String = db
        .conn()
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    assert_eq!(count(&db, "PRAGMA foreign_keys"), 1);
    assert_eq!(db.user_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(db.path(), w.path);
}

#[test]
fn connect_a_test_process_skips_the_fsync_and_any_other_keeps_it() {
    let w = world();
    let test_db = Db::open(&w.path, &w.env).unwrap();
    assert_eq!(count(&test_db, "PRAGMA synchronous"), 0);
    let other = Env::empty().with("HOME", w.dir.path().to_str().unwrap());
    let db = Db::open(&w.path, &other).unwrap();
    assert_eq!(count(&db, "PRAGMA synchronous"), 2);
}

#[test]
fn a_write_without_busy_wait_returns_contention_and_can_be_retried() {
    let w = world();
    let mut db = Db::open(&w.path, &w.env).unwrap();
    let writer = Db::open(&w.path, &w.env).unwrap();
    writer.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    let insert = |db: &Db| {
        db.tx(|conn| {
            conn.execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?2)",
                rusqlite::params![KEY, T0],
            )
        })
    };
    let err = db.without_busy_wait(insert).unwrap_err();
    assert_eq!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy)
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM workspaces"), 0);

    writer.conn().execute_batch("ROLLBACK").unwrap();
    assert_eq!(db.without_busy_wait(insert).unwrap(), 1);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM workspaces"), 1);
}

#[test]
fn connect_reopening_runs_no_migration_again() {
    let w = world();
    let first = Db::open(&w.path, &w.env).unwrap();
    add_workspace(&first, KEY);
    let again = Db::open(&w.path, &w.env).unwrap();
    assert_eq!(count(&again, "SELECT COUNT(*) FROM workspaces"), 1);
}

#[test]
fn connect_check_constraints_hold() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    add_workspace(&db, KEY);
    let err = db
        .conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, level, created_ts) VALUES (?1, 's', 'bogus', ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap_err();
    assert!(err.to_string().contains("CHECK constraint failed"), "{err}");
}

#[test]
fn connect_foreign_keys_are_enforced() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    let err = db
        .conn()
        .execute(
            "INSERT INTO sessions (workspace, name, created_ts) VALUES ('/nope', 'Ann', ?1)",
            [T0],
        )
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
}

/// The files this process holds open under `dir`, the test's own. libtest runs the other tests on threads of this
/// process, opening and closing files of their own at any moment, so a count of every fd would be theirs as much as
/// ours.
fn open_files_under(dir: &Path) -> usize {
    let dir = dir.canonicalize().unwrap();
    std::fs::read_dir("/dev/fd")
        .unwrap()
        .filter_map(Result::ok)
        .filter(|fd| fd_is_under(&fd.file_name(), &dir))
        .count()
}

/// Linux names the file an fd is open on, a deleted one included (`<path> (deleted)`).
#[cfg(target_os = "linux")]
fn fd_is_under(fd: &std::ffi::OsStr, dir: &Path) -> bool {
    std::fs::read_link(Path::new("/proc/self/fd").join(fd)).is_ok_and(|path| path.starts_with(dir))
}

/// Elsewhere an fd gives no path without `unsafe`: its file is matched by inode against the files `dir` holds now (a
/// `stat`, never an open: closing a second fd on a db file would drop SQLite's POSIX locks), so an fd still open on a
/// file deleted from `dir` goes uncounted there. The inode alone: macOS's `/dev/fd/<n>` reports the open file's inode
/// but devfs's device, never the file's own, and `dir`'s files share one filesystem, where an inode names one file.
#[cfg(not(target_os = "linux"))]
fn fd_is_under(fd: &std::ffi::OsStr, dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(open) = std::fs::metadata(Path::new("/dev/fd").join(fd)) else {
        return false;
    };
    open.is_file()
        && std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|file| file.ok()?.metadata().ok())
            .any(|file| file.is_file() && file.ino() == open.ino())
}

#[test]
fn a_db_handle_holds_at_most_three_files_and_gives_them_all_back() {
    let w = world();
    let before = open_files_under(w.dir.path());
    let first = Db::open(&w.path, &w.env).unwrap();
    let one = open_files_under(w.dir.path());
    assert!(
        one > before,
        "the first handle's own files are not counted: {one}, {before} before it"
    );
    let more: Vec<Db> = (0..10)
        .map(|_| Db::open(&w.path, &w.env).unwrap())
        .collect();
    let added = open_files_under(w.dir.path()) - one;
    // state.db, its -wal and its -waiters; the -shm is one per process.
    assert!(
        added <= 30,
        "10 more handles opened {added} files, over 3 each"
    );
    drop(more);
    drop(first);
    assert_eq!(
        open_files_under(w.dir.path()),
        before,
        "files left open once every handle closed"
    );
}

// ── only the installed overlord migrates the live db ─────────────────────────────────────────────────────────────

const CHECKOUT_CODE: &str = "/Users/dev/code/perso/realm/src/core/db.ts";

#[test]
fn the_install_may_migrate_the_live_db_a_checkout_may_not_a_link_to_it_included_but_may_migrate_any_other()
 {
    let w = world();
    let dir = w.dir.path();
    let live = dir.join("live.db");
    let link = dir.join("link.db");
    std::fs::write(&live, "").unwrap();
    symlink(&live, &link).unwrap();
    let installed = Env::empty().with(
        "OVERLORD_INSTALL_DIR",
        dir.join("install").to_str().unwrap(),
    );
    assert!(may_migrate(
        &live,
        &dir.join("install/src/core/db.ts"),
        &live,
        &installed
    ));
    let checkout = Path::new(CHECKOUT_CODE);
    assert!(!may_migrate(&live, checkout, &live, &w.env));
    assert!(!may_migrate(&link, checkout, &live, &w.env));
    assert!(may_migrate(&w.path, checkout, &live, &w.env));
}

/// A live db (`HOME` is the temp dir, no test mark: the db is the live one on purpose), built and left at `version`.
fn live_at(version: i64) -> (TempDir, PathBuf, Env) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".local/state/overlord/state.db");
    // Built from the test's own `HOME`, where it is not the live db: the test binary may migrate it.
    let elsewhere = tempfile::tempdir().unwrap();
    drop(Db::open(&path, &env_in(elsewhere.path())).unwrap());
    let raw = Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", version).unwrap();
    drop(raw);
    let env = Env::empty().with("HOME", dir.path().to_str().unwrap());
    assert_eq!(live_db_path(&env), path);
    (dir, path, env)
}

fn version_on_disk(path: &Path) -> i64 {
    let raw =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    raw.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn refusal(result: Result<Db, Error>) -> String {
    match result {
        Err(Error::Refused { message, .. }) => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_db_behind_this_code_is_refused_naming_the_gap_and_nothing_is_migrated() {
    let behind = SCHEMA_VERSION - 1;
    let (_dir, path, env) = live_at(behind);
    let message = refusal(Db::open(&path, &env));
    assert!(
        message.contains(&format!(
            "at schema {behind} and this code expects {SCHEMA_VERSION}"
        )),
        "{message}"
    );
    assert!(message.contains("overlord upgrade"), "{message}");
    assert!(
        message.contains(&format!("migrations {}–{SCHEMA_VERSION}", behind + 1)),
        "{message}"
    );
    assert!(!message.contains("just realm-upgrade"), "{message}");
    assert_eq!(version_on_disk(&path), behind);
}

#[test]
fn a_db_ahead_of_this_code_is_refused_too_saying_this_tree_is_behind_the_install() {
    let ahead = SCHEMA_VERSION + 1;
    let (_dir, path, env) = live_at(ahead);
    let message = refusal(Db::open(&path, &env));
    assert!(
        message.contains(&format!(
            "at schema {ahead}, newer than this code's {SCHEMA_VERSION}"
        )),
        "{message}"
    );
    assert_eq!(version_on_disk(&path), ahead);
}

#[test]
fn a_db_at_exactly_this_codes_schema_opens() {
    let (_dir, path, env) = live_at(SCHEMA_VERSION);
    let db = Db::open(&path, &env).unwrap();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM workspaces"), 0);
}

// ── install-dir.test.ts: mayMigrate ──────────────────────────────────────────────────────────────────────────────

struct Install {
    dir: TempDir,
    live: PathBuf,
    other: PathBuf,
    target: PathBuf,
    current: PathBuf,
    env: Env,
}

/// `<dir>/versions/abc/src/core/db.ts` and `<dir>/current` → `versions/abc`; the live db and another db beside.
fn install() -> Install {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("versions/abc");
    std::fs::create_dir_all(target.join("src/core")).unwrap();
    std::fs::write(target.join("src/core/db.ts"), "").unwrap();
    let current = dir.path().join("current");
    symlink(&target, &current).unwrap();
    let live = dir.path().join("live.db");
    let other = dir.path().join("other.db");
    std::fs::write(&live, "").unwrap();
    let env = Env::empty().with("OVERLORD_INSTALL_DIR", current.to_str().unwrap());
    Install {
        dir,
        live,
        other,
        target,
        current,
        env,
    }
}

#[test]
fn code_under_the_current_link_or_under_its_versions_target_may_migrate_the_live_db() {
    let i = install();
    assert!(may_migrate(
        &i.live,
        &i.current.join("src/core/db.ts"),
        &i.live,
        &i.env
    ));
    assert!(may_migrate(
        &i.live,
        &i.target.join("src/core/db.ts"),
        &i.live,
        &i.env
    ));
}

#[test]
fn code_outside_the_install_may_not_migrate_the_live_db_but_may_migrate_any_other() {
    let i = install();
    let checkout = Path::new("/Users/dev/src/overlord/src/core/db.ts");
    assert!(!may_migrate(&i.live, checkout, &i.live, &i.env));
    assert!(may_migrate(&i.other, checkout, &i.live, &i.env));
}

#[test]
fn a_missing_install_dir_refuses_the_live_db_without_failing() {
    let i = install();
    let env = i.env.clone().with(
        "OVERLORD_INSTALL_DIR",
        i.dir.path().join("missing/current").to_str().unwrap(),
    );
    let code = i.dir.path().join("versions/abc/src/core/db.ts");
    assert!(!may_migrate(&i.live, &code, &i.live, &env));
    assert!(may_migrate(&i.other, &code, &i.live, &env));
}

// ── concurrent first opens ───────────────────────────────────────────────────────────────────────────────────────

/// How many threads have started migrating, and the signal the barrier step waits on.
#[derive(Default)]
struct Started {
    n: Mutex<usize>,
    cv: Condvar,
}

/// Two connections migrate one db behind the code's schema at once. Step 2 holds the write lock until both have
/// started migrating: the one that waits for the lock has then already read the old version, which is what made the
/// old code run that step a second time. Threads stand in for the TS test's processes: each has its own connection,
/// and the race is between two SQLite connections on one WAL file.
#[test]
fn concurrent_first_opens_both_end_at_the_last_version_and_each_step_runs_exactly_once() {
    let w = world();
    // Seeded in WAL, as `Db::open` leaves every db: a connection switching the journal mode would need the lock the
    // other holds, and wait for it before it ever reached the barrier.
    let seed = Connection::open(&w.path).unwrap();
    seed.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))
        .unwrap();
    migrate(
        &seed,
        &[&|c: &Connection| c.execute_batch("CREATE TABLE ran (step TEXT NOT NULL)")],
    )
    .unwrap();
    drop(seed);
    let started = Arc::new(Started::default());
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let path = w.path.clone();
            let started = Arc::clone(&started);
            thread::spawn(move || -> rusqlite::Result<()> {
                let raw = Connection::open(&path)?;
                raw.busy_timeout(Duration::from_secs(10))?;
                *started.n.lock().unwrap() += 1;
                started.cv.notify_all();
                let barrier = |c: &Connection| {
                    let n = started.n.lock().unwrap();
                    drop(
                        started
                            .cv
                            .wait_timeout_while(n, Duration::from_secs(3), |n| *n < 2)
                            .unwrap(),
                    );
                    thread::sleep(Duration::from_millis(100));
                    c.execute_batch("INSERT INTO ran VALUES ('two')")
                };
                migrate(
                    &raw,
                    &[
                        &|c: &Connection| c.execute_batch("CREATE TABLE ran (step TEXT NOT NULL)"),
                        &barrier,
                        &|c: &Connection| c.execute_batch("INSERT INTO ran VALUES ('three')"),
                    ],
                )
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap().unwrap();
    }
    let after =
        Connection::open_with_flags(&w.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let steps: Vec<String> = after
        .prepare("SELECT step FROM ran ORDER BY step")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(steps, ["three", "two"]);
    assert_eq!(version_on_disk(&w.path), 3);
}

/// Two `Db::open`s of one fresh file: both succeed at the schema version, and the schema is built once (a second
/// build would fail on its first `CREATE TABLE`).
#[test]
fn concurrent_first_opens_of_a_fresh_file_both_succeed_building_the_schema_once() {
    let w = world();
    let barrier = Arc::new(Barrier::new(2));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let (path, env, barrier) = (w.path.clone(), w.env.clone(), Arc::clone(&barrier));
            thread::spawn(move || {
                barrier.wait();
                Db::open(&path, &env).map(|db| db.user_version().unwrap())
            })
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap().unwrap(), SCHEMA_VERSION);
    }
    let db = Db::open(&w.path, &w.env).unwrap();
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM sqlite_master"),
        count(&testdb(), "SELECT COUNT(*) FROM sqlite_master")
    );
}

/// A fresh file another connection holds the write lock on: switching it to WAL answers busy at once (no busy
/// handler), and `Db::open` retries until the lock is released.
#[test]
fn a_first_open_waits_out_a_write_lock_on_the_fresh_file() {
    let w = world();
    let holder = Connection::open(&w.path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let raw = Connection::open(&w.path).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    let busy = raw.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0));
    assert!(
        matches!(&busy, Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::DatabaseBusy),
        "{busy:?}"
    );
    drop(raw);
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        holder.execute_batch("ROLLBACK").unwrap();
    });
    let db = Db::open(&w.path, &w.env).unwrap();
    release.join().unwrap();
    assert_eq!(db.user_version().unwrap(), SCHEMA_VERSION);
}

/// A file that is not a db is refused at once, naming the file: only a busy answer is retried.
#[test]
fn opening_a_file_that_is_not_a_db_fails_at_once_naming_it() {
    let w = world();
    std::fs::write(&w.path, [b'x'; 4096]).unwrap();
    let err = Db::open(&w.path, &w.env).unwrap_err();
    assert!(err.message().contains(w.path.to_str().unwrap()), "{err:?}");
    assert!(err.message().contains("not a database"), "{err:?}");
}

/// The db's waiting-writer marks file, opened on its own: a `flock` on it is the test's, apart from any `Db`'s.
fn waiters_file(db: &Path) -> File {
    let path = format!("{}{WAITERS_SUFFIX}", db.display());
    OpenOptions::new().write(true).open(path).unwrap()
}

/// Whether some writer holds the shared mark: an exclusive lock cannot be taken.
fn marked(waiters: &File) -> bool {
    if waiters.try_lock().is_ok() {
        waiters.unlock().unwrap();
        return false;
    }
    true
}

#[test]
fn a_writer_waiting_on_the_write_lock_is_marked_waiting_until_it_gets_in() {
    let w = world();
    let holder = Db::open(&w.path, &w.env).unwrap();
    let waiter = Db::open(&w.path, &w.env).unwrap();
    let waiters = waiters_file(&w.path);
    assert!(!marked(&waiters));
    let writer = holder
        .tx(|_| -> rusqlite::Result<_> {
            let writer = thread::spawn(move || waiter.tx(|c| add_workspace_in(c, KEY)));
            let deadline = Instant::now() + Duration::from_secs(5);
            while !marked(&waiters) {
                assert!(
                    Instant::now() < deadline,
                    "the waiting writer never marked itself"
                );
                thread::sleep(Duration::from_millis(1));
            }
            Ok(writer)
        })
        .unwrap();
    writer.join().unwrap().unwrap();
    assert!(!marked(&waiters), "the mark outlived the wait");
}

#[test]
fn a_waiters_mark_never_released_delays_tx_by_the_yield_limit_only() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    let stuck = waiters_file(&w.path);
    stuck.lock_shared().unwrap();
    let start = Instant::now();
    db.tx(|c| add_workspace_in(c, KEY)).unwrap();
    let took = start.elapsed();
    assert!(
        took >= YIELD_LIMIT,
        "tx began ahead of a writer marked waiting: {took:?}"
    );
    assert!(
        took < BUSY_TIMEOUT / 2,
        "a stuck mark held tx for {took:?}, past the yield limit {YIELD_LIMIT:?}"
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM workspaces"), 1);
}

/// A migration runs its steps back to back; a writer that starts waiting on the lock during one step gets in before
/// the migration's last step, not after the whole run (which can outlast `BUSY_TIMEOUT` on a slow disk).
#[test]
fn a_writer_waiting_during_a_migration_gets_in_before_its_last_step() {
    let w = world();
    let migrating = Connection::open(&w.path).unwrap();
    migrating
        .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))
        .unwrap();
    migrating.busy_timeout(BUSY_TIMEOUT).unwrap();
    let mut waiter = Connection::open(&w.path).unwrap();
    crate::wait_while_busy(
        &mut waiter,
        Some(Arc::new(crate::open_waiters(&w.path).unwrap())),
    )
    .unwrap();
    let marks = waiters_file(&w.path);
    let waiter = Mutex::new(Some(waiter));
    let writer = Mutex::new(None);
    let start_waiter = |c: &Connection| {
        let waiter = waiter.lock().unwrap().take().unwrap();
        *writer.lock().unwrap() = Some(thread::spawn(move || {
            waiter.execute_batch("BEGIN IMMEDIATE; INSERT INTO ran VALUES ('waiter'); COMMIT")
        }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !marked(&marks) {
            assert!(Instant::now() < deadline, "the waiter never marked itself");
            thread::sleep(Duration::from_millis(1));
        }
        c.execute_batch("INSERT INTO ran VALUES ('step')")
    };
    let step: crate::Step<'_> =
        &|c: &Connection| c.execute_batch("INSERT INTO ran VALUES ('step')");
    let mut steps: Vec<crate::Step<'_>> = vec![
        &|c: &Connection| c.execute_batch("CREATE TABLE ran (who TEXT NOT NULL)"),
        &start_waiter,
    ];
    steps.extend(std::iter::repeat_n(step, 10));
    migrate(&migrating, &steps).unwrap();
    writer
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    let order: Vec<String> = migrating
        .prepare("SELECT who FROM ran ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(order.len(), 12, "{order:?}");
    assert_ne!(
        order.last().map(String::as_str),
        Some("waiter"),
        "the waiter starved through the whole migration: {order:?}"
    );
}

fn add_workspace_in(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?2)",
        rusqlite::params![key, T0],
    )
    .map(drop)
}

// ── tx ───────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn tx_commits_on_return_rolls_back_on_error() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    assert!(!db.in_transaction());
    db.tx(|c| {
        c.execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/a', 1, 1)",
            [],
        )
    })
    .unwrap();
    let err = db
        .tx(|c| -> Result<(), Error> {
            assert!(db.in_transaction());
            c.execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/b', 1, 1)",
                [],
            )?;
            Err(Error::internal("boom"))
        })
        .unwrap_err();
    assert_eq!(err.message(), "boom");
    assert!(!db.in_transaction());
    let keys: Vec<String> = db
        .conn()
        .prepare("SELECT key FROM workspaces")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(keys, ["/a"]);
}

/// A preview's transaction: its writes are read inside it and gone after, whatever it returns; inside another
/// transaction it is refused, since it could not undo that one's writes alone.
#[test]
fn rolled_back_reads_its_writes_then_undoes_them() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    let count = |db: &Db| -> i64 {
        db.conn()
            .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
            .unwrap()
    };
    let seen = db
        .rolled_back(|| -> rusqlite::Result<i64> {
            add_workspace_in(db.conn(), "/a")?;
            Ok(count(&db))
        })
        .unwrap();
    assert_eq!((seen, count(&db)), (1, 0));
    assert!(!db.in_transaction());
    let nested = db
        .tx(|_| db.rolled_back(|| -> rusqlite::Result<()> { Ok(()) }))
        .unwrap_err();
    assert!(
        matches!(nested, rusqlite::Error::InvalidQuery),
        "{nested:?}"
    );
}

#[test]
fn tx_a_row_of_the_wrong_shape_fails_at_the_read() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    add_workspace(&db, "/a");
    let read = db
        .conn()
        .query_row("SELECT key FROM workspaces", [], |r| r.get::<_, i64>(0));
    assert!(read.is_err(), "{read:?}");
}

// ── open_read_only, isolation, testdb ────────────────────────────────────────────────────────────────────────────

#[test]
fn open_read_only_never_changes_the_file() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    add_workspace(&db, KEY);
    drop(db);
    let before = std::fs::metadata(&w.path).unwrap();
    let ro = Db::open_read_only(&w.path, &w.env).unwrap();
    let journal: String = ro
        .conn()
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    assert_eq!(count(&ro, "SELECT COUNT(*) FROM workspaces"), 1);
    assert!(ro.conn().execute("DELETE FROM workspaces", []).is_err());
    drop(ro);
    let after = std::fs::metadata(&w.path).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
}

/// A read-only handle enforces the schema's foreign keys as a writable one does. `PRAGMA foreign_keys` is a
/// connection setting, not a write to the file (so `open_read_only_never_changes_the_file` still holds), and a handle
/// that leaves it off is a different connection from the one `Db::open` hands out: the same statement can plan and
/// check differently on it.
#[test]
fn open_read_only_enforces_foreign_keys() {
    let w = world();
    let db = Db::open(&w.path, &w.env).unwrap();
    add_workspace(&db, KEY);
    drop(db);
    let ro = Db::open_read_only(&w.path, &w.env).unwrap();
    let on: bool = ro
        .conn()
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert!(on, "the read-only handle does not enforce foreign keys");
    // Enforced, and the db it reads holds no dangling reference.
    assert_eq!(
        count(&ro, "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
}

#[test]
fn open_read_only_of_a_missing_file_names_it() {
    let w = world();
    let path = w.dir.path().join("missing.db");
    match Db::open_read_only(&path, &w.env) {
        Err(e @ Error::Internal(_)) => assert!(e.message().contains(path.to_str().unwrap()), "{e}"),
        other => panic!("expected an internal error, got {other:?}"),
    }
    assert!(!path.exists());
}

/// isolation.test.ts case 2, without the child process: the env is the test's own.
#[test]
fn opening_the_live_db_refuses_before_creating_anything() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path()).with(
        "OVERLORD_STATE_DIR",
        dir.path().join("elsewhere").to_str().unwrap(),
    );
    let message = refusal(Db::open(
        &dir.path().join(".local/state/overlord/state.db"),
        &env,
    ));
    assert!(
        message.contains("a test must not open the live state dir"),
        "{message}"
    );
    assert!(!dir.path().join(".local/state/overlord").exists());
}

#[test]
fn testdb_twice_gives_two_independent_dbs() {
    let a = testdb();
    let b = testdb();
    add_workspace(&a, KEY);
    assert_eq!(count(&a, "SELECT COUNT(*) FROM workspaces"), 1);
    assert_eq!(count(&b, "SELECT COUNT(*) FROM workspaces"), 0);
    assert_eq!(count(&b, "PRAGMA foreign_keys"), 1);
    assert_eq!(b.user_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(b.path(), Path::new(":memory:"));
}

#[test]
fn open_asks_for_its_code_only_once_the_live_db_is_not_refused_and_the_parent_dir_exists() {
    let w = world();
    let asked = std::cell::Cell::new(false);
    let failing = || {
        asked.set(true);
        Err(std::io::Error::other("no executable"))
    };
    let live = live_db_path(&w.env);
    let message = refusal(Db::open_with_code(&live, &w.env, failing));
    assert!(message.contains("live state dir"), "{message}");
    assert!(!asked.get(), "a refused live db never asks for the code");
    let path = w.dir.path().join("fresh/realm.db");
    let e = Db::open_with_code(&path, &w.env, failing).unwrap_err();
    assert!(asked.get());
    assert!(e.message().contains("no executable"), "{}", e.message());
    assert!(
        path.parent().unwrap().is_dir(),
        "the parent dir is made before the code is asked"
    );
}
