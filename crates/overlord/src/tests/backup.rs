//! `overlord backup`, from the TS backup tests with their fixture as [`BackupWorld`]: the run end
//! to end on local targets, the age round trip and retention. No network, no ssh, no live state: a `FakeExec` with
//! nothing scripted stands where rsync and ssh would run, and fails any call. Plus a Rust-only case: the archive TS
//! made in the `backup-list-after-run` golden's seed restores through Rust's `restore`.
//!
//! Left out: "schedule" (2 cases) is Task 5's, with `backup::schedule`. "never holds overlordd's event loop" is here
//! as the library call on `spawn_blocking` while a current-thread runtime ticks (the job handler's own case is Task
//! 5's); the ticks are measured between `yield_now`s, not on a real timer. The live-session sizes are scaled down
//! (1 000 lines to start, not 16 000; 10×50 session files, not 40×100): the test suite has a wall budget and the
//! dependencies build unoptimized.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::backup::naming::{Retention, stamp, to_prune};
use crate::backup::schedule::BackupScheduleCause;
use crate::backup::snapshot::SnapshotSources;
use crate::backup::{Failure, RunResult, restore, run_recorded, status};
use crate::config::daemon::DaemonFile;
use crate::rpc::fake::FakeHost;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::exec::{CallEnv, Ran};
use overlord_core::{Env, FakeExec, FixedClock};
use overlord_db::Db;
use overlord_testkit::World;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

/// A test-only age identity: it seals nothing but this fixture's archive.
const AGE_IDENTITY: &str =
    "AGE-SECRET-KEY-1V0QYFNFNUWW3KDY0ZPRH3WRZ4VVCX8MKHZAGK5TK6R5R7AXSQAXS53VHFJ";

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

/// The world `test_backup.py` built: temporary everywhere, a live WAL db left open, no NAS.
struct BackupWorld {
    world: World,
    state_dir: PathBuf,
    agent: PathBuf,
    target_dir: PathBuf,
    key_file: PathBuf,
    env: Env,
    db: Db,
}

fn identity_line(identity: &age::x25519::Identity) -> String {
    age::secrecy::ExposeSecret::expose_secret(&identity.to_string()).to_owned()
}

impl BackupWorld {
    fn new() -> BackupWorld {
        let world = World::new();
        let root = world.root().to_path_buf();
        let state_dir = root.join("state");
        let agent = root.join("agent");
        let target_dir = root.join("nas");
        fs::create_dir_all(state_dir.join("bind")).unwrap();
        fs::create_dir_all(agent.join("sessions/-code-perso-overlord")).unwrap();
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(
            state_dir.join("bind/p1.json"),
            json!({ "project": KEY }).to_string(),
        )
        .unwrap();
        fs::write(
            agent.join("sessions/-code-perso-overlord/s1.jsonl"),
            "{\"turn\": 1}\n",
        )
        .unwrap();
        fs::write(
            agent.join("mcp-auth.json"),
            json!({ "gmail": "secret-refresh-token" }).to_string(),
        )
        .unwrap();

        #[expect(
            deprecated,
            reason = "the code under test opens X25519 identities only, so test keys are X25519"
        )]
        let identity = age::x25519::Identity::generate();
        let key_file = root.join("keys.txt");
        fs::write(
            &key_file,
            format!("# test key\n{}\n", identity_line(&identity)),
        )
        .unwrap();
        let env = world
            .env
            .clone()
            .with(
                "OVERLORD_BACKUP_RECIPIENT",
                identity.to_public().to_string(),
            )
            .with("OVERLORD_BACKUP_TARGET", target_dir.to_string_lossy())
            .with("OVERLORD_AGENT_DIR", agent.to_string_lossy())
            .with("OVERLORD_STATE_DIR", state_dir.to_string_lossy());
        // Left open: the snapshot reads a live WAL database, as overlordd sees it.
        let db = Db::open(&overlord_db::path_in(&state_dir), &env).unwrap();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("p0"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        BackupWorld {
            world,
            state_dir,
            agent,
            target_dir,
            key_file,
            env,
            db,
        }
    }

    fn root(&self) -> &Path {
        self.world.root()
    }

    fn sources(&self) -> SnapshotSources {
        SnapshotSources {
            db_file: Some(self.db.path().to_path_buf()),
            state_dir: Some(self.state_dir.clone()),
            agent_dir: Some(self.agent.clone()),
        }
    }

    fn run_to(&self, target: &Path, now: f64) -> Result<RunResult, Failure> {
        run_recorded(
            &self.db,
            &self.env,
            &FakeExec::new(),
            &FixedClock::new(now),
            Some(&target.to_string_lossy()),
            &self.sources(),
        )
    }

    fn run(&self, now: f64) -> RunResult {
        self.run_to(&self.target_dir, now).unwrap()
    }

    fn restore(&self, file: &str, to: &Path, identity: &Path) -> Result<Value, Failure> {
        restore(&self.env, &FakeExec::new(), file, to, Some(identity))
    }
}

fn read_only(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

/// The token the round trip looks for, read from a restored `mcp-auth.json`.
fn token_of(path: &Path) -> String {
    let auth: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    auth["gmail"].as_str().unwrap().to_owned()
}

/// The main session a restored db holds.
fn main_of(path: &Path) -> String {
    read_only(path)
        .query_row("SELECT name FROM sessions WHERE main=1", [], |r| r.get(0))
        .unwrap()
}

fn sorted_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ── run ─────────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn lands_an_encrypted_archive_and_records_it() {
    let w = BackupWorld::new();
    let out = w.run(T0);
    let archive = fs::read(&out.file).unwrap();
    assert!(out.file.ends_with(".tar.gz.age"), "{}", out.file);
    assert_eq!(&archive[..21], b"age-encryption.org/v1");
    assert!(
        !archive
            .windows(b"secret-refresh-token".len())
            .any(|w| w == b"secret-refresh-token")
    );
    let st = status(&w.db, &w.env).unwrap();
    assert_eq!(st["last"]["error"], Value::Null);
    assert_eq!(st["last"]["file"], json!(out.file));
    assert_eq!(st["last_error"], Value::Null);
}

#[test]
fn returns_what_the_queues_handler_returns() {
    let w = BackupWorld::new();
    let out = w.run(T0).json();
    let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["file", "bytes", "parts", "pruned"]);
    assert_eq!(
        out["parts"],
        json!(["state/overlord.db", "state/bind", "agent"])
    );
}

#[test]
fn a_run_with_no_target_is_recorded_as_a_failure_naming_backup_target() {
    let w = BackupWorld::new();
    let env = w.env.clone().without("OVERLORD_BACKUP_TARGET");
    let e = run_recorded(
        &w.db,
        &env,
        &FakeExec::new(),
        &FixedClock::new(T0),
        None,
        &w.sources(),
    )
    .unwrap_err();
    assert!(e.message().contains("backup.target"), "{e:?}");
    let st = status(&w.db, &env).unwrap();
    assert_eq!(st["target"], Value::Null);
    let error = st["last_error"]["error"].as_str().unwrap();
    assert!(error.contains("backup.target"), "{error}");
}

#[test]
fn records_a_failure_and_re_raises_it_twice_over() {
    let w = BackupWorld::new();
    let missing = w.root().join("missing");
    let e = w.run_to(&missing, T0).unwrap_err();
    assert!(e.message().contains("missing"), "{e:?}");
    let st = status(&w.db, &w.env).unwrap();
    assert_eq!(st["last_ok"], Value::Null);
    let error = st["last_error"]["error"].as_str().unwrap();
    assert!(error.contains("missing"), "{error}");
    assert!(error.starts_with("Error: "), "{error}");
    let e = w.run_to(&missing, T0).unwrap_err();
    assert!(e.message().contains("missing"), "{e:?}");
    let failed: i64 =
        w.db.conn()
            .query_row("SELECT COUNT(*) FROM backups WHERE ok=0", [], |r| r.get(0))
            .unwrap();
    assert_eq!(failed, 2);
}

// ── live sessions ───────────────────────────────────────────────────────────────────────────────────────────────────

/// Appends `line` to `path`, one line per millisecond (TS's `setInterval(…, 0)`), until stopped or until `max_bytes`
/// have been added, whichever comes first. A thread of this process, never a child: a child survives a test runner
/// killed by a timeout or a signal, and one such orphan once grew a session file to 184G; the cap bounds it before
/// that.
struct Appender {
    stop: Arc<AtomicBool>,
    added: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl Appender {
    fn start(path: &Path, line: &str, max_bytes: usize) -> Appender {
        let stop = Arc::new(AtomicBool::new(false));
        let added = Arc::new(AtomicUsize::new(0));
        let (path, line) = (path.to_path_buf(), line.to_owned());
        let thread = {
            let (stop, added) = (Arc::clone(&stop), Arc::clone(&added));
            std::thread::spawn(move || {
                let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
                while !stop.load(Ordering::SeqCst) {
                    if added.load(Ordering::SeqCst) + line.len() > max_bytes {
                        return;
                    }
                    file.write_all(line.as_bytes()).unwrap();
                    added.fetch_add(line.len(), Ordering::SeqCst);
                    // Gives the run a turn between lines (TS `setInterval(…, 0)`); the byte cap bounds it.
                    std::thread::yield_now();
                }
            })
        };
        Appender {
            stop,
            added,
            thread: Some(thread),
        }
    }

    fn added(&self) -> usize {
        self.added.load(Ordering::SeqCst)
    }

    /// Halts the appender and waits for its thread to end.
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }

    /// Waits for the appender to end on its own (its cap).
    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Appender {
    fn drop(&mut self) {
        self.stop();
    }
}

#[test]
fn archives_a_session_file_that_grows_while_the_run_reads_it() {
    // Agents append to their session files as sessions work. tar stats each file and then refuses one that grew under it, so
    // the run must archive a tree nothing writes to.
    let w = BackupWorld::new();
    let session = w.agent.join("sessions/-code-perso-overlord/live.jsonl");
    let line = format!("{{\"turn\":\"{}\"}}\n", "x".repeat(1000));
    fs::write(&session, line.repeat(1000)).unwrap();
    let mut writer = Appender::start(&session, &line, 64 * 1024 * 1024);
    for run in 0..3_u32 {
        let out = w.run(T0 + f64::from(run) * 3600.0);
        let restored = w.root().join(format!("restored-{run}"));
        w.restore(&out.file, &restored, &w.key_file).unwrap();
        let copy =
            fs::read_to_string(restored.join("agent/sessions/-code-perso-overlord/live.jsonl"))
                .unwrap();
        assert!(copy.len() >= line.len() * 1000);
        assert!(fs::read_to_string(&session).unwrap().starts_with(&copy));
    }
    writer.stop();
}

#[test]
fn the_appender_stops_at_its_byte_cap_on_its_own_and_stop_halts_it() {
    let w = BackupWorld::new();
    let file = w.root().join("capped.jsonl");
    fs::write(&file, "").unwrap();
    let mut capped = Appender::start(&file, "0123456789\n", 110);
    capped.join();
    assert_eq!(fs::metadata(&file).unwrap().len(), 110);
    assert_eq!(capped.added(), 110);
    let mut stopped = Appender::start(&file, "x\n", 1_000_000);
    stopped.stop();
    let size = fs::metadata(&file).unwrap().len();
    assert_eq!(
        size,
        110 + u64::try_from(stopped.added()).unwrap(),
        "nothing appended after stop() returned"
    );
    assert!(stopped.added() < 1_000_000);
}

#[test]
fn never_holds_the_runtime_while_it_copies_and_removes_the_sessions() {
    // overlordd runs the backup in its own process: a copy of the agent dir's sessions on the runtime's thread would freeze its
    // API for as long as the copy takes.
    let w = BackupWorld::new();
    let sessions = w.agent.join("sessions");
    for d in 0..10 {
        fs::create_dir(sessions.join(format!("-s{d}"))).unwrap();
        for f in 0..50 {
            fs::write(sessions.join(format!("-s{d}/{f}.jsonl")), "x".repeat(2000)).unwrap();
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (_worst, ticks) = runtime.block_on(async {
        let done = Arc::new(AtomicBool::new(false));
        let ticker = {
            let done = Arc::clone(&done);
            tokio::spawn(async move {
                let mut last = Instant::now();
                let mut worst = Duration::ZERO;
                let mut ticks = 0_u64;
                while !done.load(Ordering::SeqCst) {
                    tokio::task::yield_now().await;
                    let now = Instant::now();
                    worst = worst.max(now - last);
                    last = now;
                    ticks += 1;
                }
                (worst, ticks)
            })
        };
        // The world moves to the blocking pool and back: its db handle is `Send`, not `Sync`.
        let w = tokio::task::spawn_blocking(move || {
            w.run(T0);
            w
        })
        .await
        .unwrap();
        drop(w);
        done.store(true, Ordering::SeqCst);
        ticker.await.unwrap()
    });
    // Ticks while the copy runs prove the runtime thread was free; a wall-clock bound on the gap would only measure
    // how loaded the machine is.
    assert!(ticks > 1, "the runtime ticked {ticks} times");
}

// ── round trip ──────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn brings_every_part_back_after_decryption() {
    let w = BackupWorld::new();
    // In the WAL, not yet checkpointed.
    w.db.conn()
        .execute("UPDATE sessions SET name='Later' WHERE main=1", [])
        .unwrap();
    let out = w.run(T0);
    let restored = w.root().join("restored");
    let result = w.restore(&out.file, &restored, &w.key_file).unwrap();
    assert_eq!(
        overlord_core::json::stringify(&result["integrity"]),
        r#"{"state/overlord.db":"ok"}"#
    );
    assert_eq!(result["to"], json!(restored.to_string_lossy()));
    assert_eq!(
        result["into"],
        json!({
            "state/": format!("the state volume ({})", w.state_dir.display()),
            "agent/": format!("the agent dir ({})", w.agent.display()),
        })
    );
    assert_eq!(main_of(&restored.join("state/overlord.db")), "Later");
    assert_eq!(
        token_of(&restored.join("agent/mcp-auth.json")),
        "secret-refresh-token"
    );
    assert_eq!(sorted_names(&restored), ["agent", "state"]);
    assert_eq!(
        fs::read_to_string(restored.join("agent/sessions/-code-perso-overlord/s1.jsonl")).unwrap(),
        "{\"turn\": 1}\n"
    );
    let binding: Value =
        serde_json::from_str(&fs::read_to_string(restored.join("state/bind/p1.json")).unwrap())
            .unwrap();
    assert_eq!(binding["project"], KEY);
}

/// The scratch dir lives under the temp dir; /dev/shm is its own tmpfs on Linux (CI included), so a restore there
/// crosses a file system the way a mounted volume does. Skipped where no such file system exists (macOS).
#[test]
fn restores_onto_another_filesystem_than_the_scratch_dir() {
    use std::os::unix::fs::MetadataExt as _;
    let elsewhere = Path::new("/dev/shm");
    let crosses = fs::metadata(elsewhere)
        .is_ok_and(|shm| shm.dev() != fs::metadata(std::env::temp_dir()).unwrap().dev());
    if !crosses {
        return;
    }
    let w = BackupWorld::new();
    let out = w.run(T0);
    let dir = tempfile::Builder::new()
        .prefix("overlord-restore-test-")
        .tempdir_in(elsewhere)
        .unwrap();
    let restored = dir.path().join("restored");
    w.restore(&out.file, &restored, &w.key_file).unwrap();
    assert_eq!(main_of(&restored.join("state/overlord.db")), "Lead");
    assert_eq!(
        token_of(&restored.join("agent/mcp-auth.json")),
        "secret-refresh-token"
    );
    assert_eq!(
        fs::read_to_string(restored.join("agent/sessions/-code-perso-overlord/s1.jsonl")).unwrap(),
        "{\"turn\": 1}\n"
    );
}

#[test]
fn refuses_another_key_and_unpacks_nothing() {
    let w = BackupWorld::new();
    let out = w.run(T0);
    let other = w.root().join("other.txt");
    #[expect(
        deprecated,
        reason = "the code under test opens X25519 identities only, so test keys are X25519"
    )]
    let stranger = age::x25519::Identity::generate();
    fs::write(&other, format!("{}\n", identity_line(&stranger))).unwrap();
    let restored = w.root().join("restored");
    let e = w.restore(&out.file, &restored, &other).unwrap_err();
    assert!(e.message().starts_with("cannot decrypt "), "{e:?}");
    assert_eq!(e.name(), "BackupError");
    assert!(!restored.exists());
}

#[test]
fn refuses_a_non_empty_directory() {
    let w = BackupWorld::new();
    let out = w.run(T0);
    let restored = w.root().join("restored");
    fs::create_dir(&restored).unwrap();
    fs::write(restored.join("overlord.db"), "live").unwrap();
    let e = w.restore(&out.file, &restored, &w.key_file).unwrap_err();
    assert!(e.message().contains("not empty"), "{e:?}");
    assert_eq!(
        fs::read_to_string(restored.join("overlord.db")).unwrap(),
        "live"
    );
}

/// Rust-only (review): `readdirSync` throws on a `--to` that is a file, before any transfer.
#[test]
fn refuses_a_destination_that_is_not_a_directory() {
    let w = BackupWorld::new();
    let out = w.run(T0);
    let file = w.root().join("a-file");
    fs::write(&file, "x").unwrap();
    let e = w.restore(&out.file, &file, &w.key_file).unwrap_err();
    assert!(
        e.message().starts_with(&file.display().to_string()),
        "{e:?}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "x");
}

/// Rust-only (review): a read-only file in a copied tree copies, as Node's `cp` copies it.
#[test]
fn copies_a_read_only_bind_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = BackupWorld::new();
    let ro = w.state_dir.join("bind").join("ro.json");
    fs::write(&ro, "{}").unwrap();
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o444)).unwrap();
    let out = w.run(T0);
    assert!(out.parts.contains(&"state/bind".to_owned()), "{out:?}");
}

/// Rust-only (review): an empty host (`:/path`) is a local path, as TS's falsy `host`.
#[test]
fn an_empty_host_is_a_local_path() {
    assert_eq!(
        crate::backup::transport::split_target(":/mnt/x"),
        (None, "/mnt/x".to_owned())
    );
    assert_eq!(
        crate::backup::transport::split_target("nas:/mnt/x"),
        (Some("nas".to_owned()), "/mnt/x".to_owned())
    );
}

/// The pruned archives leave a local target; one already gone is no error, and a name that cannot be removed is.
#[test]
fn removes_pruned_archives_from_a_local_target() {
    let w = World::new();
    let target = w.root().join("nas");
    fs::create_dir_all(target.join("stuck.tar.gz.age")).unwrap();
    for name in ["old.tar.gz.age", "kept.tar.gz.age"] {
        fs::write(target.join(name), "x").unwrap();
    }
    let exec = FakeExec::new();
    let names = ["old.tar.gz.age".to_owned(), "gone.tar.gz.age".to_owned()];
    crate::backup::transport::remove(&exec, &target.to_string_lossy(), &names).unwrap();
    assert!(!target.join("old.tar.gz.age").exists());
    assert!(target.join("kept.tar.gz.age").exists());
    assert!(exec.calls().is_empty());

    let stuck = crate::backup::transport::remove(
        &exec,
        &target.to_string_lossy(),
        &["stuck.tar.gz.age".to_owned()],
    )
    .unwrap_err();
    assert!(
        matches!(&stuck, Failure::Other(m) if m.starts_with(&target.join("stuck.tar.gz.age").display().to_string())),
        "{stuck:?}"
    );
}

/// A remote target's archives go in one `rm -f` over ssh; its failure is the run's.
#[test]
fn removes_pruned_archives_from_a_remote_target_in_one_ssh_rm() {
    let names = ["a.tar.gz.age".to_owned(), "b.tar.gz.age".to_owned()];
    let exec = FakeExec::new().otherwise(Ran::ok(""));
    crate::backup::transport::remove(&exec, REMOTE_TARGET, &names).unwrap();
    let argv: Vec<Vec<String>> = exec.calls().into_iter().map(|c| c.argv).collect();
    assert_eq!(
        argv,
        vec![vec![
            "ssh",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "--",
            "backup@nas",
            "rm -f -- '/mnt/backup files/a.tar.gz.age' '/mnt/backup files/b.tar.gz.age'",
        ]]
    );

    let refused = FakeExec::new().otherwise(Ran::code(1).with_err(" permission denied\n"));
    assert_eq!(
        crate::backup::transport::remove(&refused, REMOTE_TARGET, &names),
        Err(Failure::Backup(
            "ssh exited 1: permission denied".to_owned()
        ))
    );
}

#[test]
fn lists_remote_archives_in_a_target_with_spaces() {
    let exec = FakeExec::new().on(
        "ls -1 -- '/mnt/backup files'",
        Ran::ok("overlord-20260101T000000Z.tar.gz.age\nan older notes file\n"),
    );
    let names = crate::backup::transport::list(&exec, REMOTE_TARGET).unwrap();
    assert_eq!(names, [ARCHIVE_NAME, "an older notes file"]);
}

#[test]
fn lists_remote_archives_under_a_named_accounts_home() {
    let exec = FakeExec::new()
        .on("~archive-user", Ran::ok("/archive users/home\n"))
        .on(
            "ls -1 -- '/archive users/home/backups'",
            Ran::ok(format!("{ARCHIVE_NAME}\n")),
        );
    let names = crate::backup::transport::list(&exec, "backup@nas:~archive-user/backups").unwrap();
    assert_eq!(names, [ARCHIVE_NAME]);
}

// ── restore and upload through the transport ───────────────────────────────────────────────────────────────────────

/// A sealed archive of `files` (path in the tar, bytes), as a run would have sealed it with the world's key.
fn sealed(w: &BackupWorld, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = w.root().join("hand-made");
    fs::create_dir_all(&dir).unwrap();
    let plain = dir.join("archive.tar.gz");
    let gz = flate2::write::GzEncoder::new(
        fs::File::create(&plain).unwrap(),
        flate2::Compression::fast(),
    );
    let mut tar = tar::Builder::new(gz);
    for (path, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(u64::try_from(bytes.len()).unwrap());
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, path, *bytes).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap();
    let out = dir.join("overlord-20260101T000000Z.tar.gz.age");
    crate::backup::seal::encrypt_file(&w.env, &plain, &out).unwrap();
    out
}

#[test]
fn refuses_an_archive_without_the_db_and_moves_nothing() {
    let w = BackupWorld::new();
    let archive = sealed(&w, &[("agent/mcp-auth.json", b"{}")]);
    let restored = w.root().join("restored");
    let source = archive.to_string_lossy().into_owned();
    assert_eq!(
        w.restore(&source, &restored, &w.key_file),
        Err(Failure::Backup(format!(
            "integrity_check on {source}: no state/overlord.db"
        )))
    );
    assert!(!restored.exists());
}

#[test]
fn refuses_an_archive_whose_db_is_not_a_database_and_moves_nothing() {
    let w = BackupWorld::new();
    let archive = sealed(&w, &[("state/overlord.db", &[b'x'; 300])]);
    let restored = w.root().join("restored");
    let e = w
        .restore(&archive.to_string_lossy(), &restored, &w.key_file)
        .unwrap_err();
    assert_eq!(e.name(), "SQLiteError", "{e:?}");
    assert!(!restored.exists());
}

fn write_stub(bin: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let script = bin.join(name);
    fs::write(&script, body).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A simulated SSH login and classic rsync remote shell, using only the fixture's filesystem.
fn remote_stubs(w: &World, home: &Path) -> (overlord_core::RealExec, PathBuf, PathBuf) {
    let bin = w.root().join("stub-bin");
    fs::create_dir(&bin).unwrap();
    let log = w.root().join("rsync.log");
    write_stub(
        &bin,
        "ssh",
        r#"#!/bin/sh
cd "$TEST_REMOTE_CWD" || exit 1
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do shift; done
[ "$#" -eq 3 ] && [ "$2" = "backup@nas-alias" ] || exit 1
exec /bin/sh -c "$3"
"#,
    );
    write_stub(
        &bin,
        "rsync",
        r#"#!/bin/sh
cd "$TEST_REMOTE_CWD" || exit 1
printf '%s\n' "$*" >> "$TEST_RSYNC_LOG"
[ "$RSYNC_OLD_ARGS" = 1 ] && [ "$RSYNC_PROTECT_ARGS" = 0 ] || exit 1
dest=
for arg; do src=$dest; dest=$arg; done
case "$src" in
    backup@nas-alias:*) exec /bin/sh -c "cp ${src#*:} \"\$1\"" rsync "$dest" ;;
esac
case "$dest" in
    backup@nas-alias:*) exec /bin/sh -c "cp \"\$1\" ${dest#*:}" rsync "$src" ;;
esac
exit 1
"#,
    );
    write_stub(
        &bin,
        "sha256sum",
        "#!/bin/sh\nshift\nexec openssl dgst -sha256 -r \"$@\"\n",
    );
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_owned());
    let env = Env::empty()
        .with("PATH", format!("{}:{path}", bin.display()))
        .with("HOME", home.to_string_lossy())
        .with("TEST_REMOTE_CWD", w.root().to_string_lossy())
        .with("TEST_RSYNC_LOG", log.to_string_lossy());
    (overlord_core::RealExec::new(env), log, bin)
}

#[test]
fn restores_from_a_remote_source_through_rsync() {
    let w = BackupWorld::new();
    let out = w.run(T0);
    let (exec, log, _) = remote_stubs(&w.world, w.root());
    let source = format!("backup@nas-alias:{}", out.file);
    let restored = w.root().join("restored");
    let result = restore(&w.env, &exec, &source, &restored, Some(&w.key_file)).unwrap();
    assert_eq!(result["integrity"], json!({ "state/overlord.db": "ok" }));
    assert_eq!(main_of(&restored.join("state/overlord.db")), "Lead");
    let logged = fs::read_to_string(log).unwrap();
    assert!(logged.contains(&source), "{logged}");
    assert!(logged.contains("-e ssh -o BatchMode=yes"), "{logged}");
}

#[test]
fn remote_home_archive_can_be_uploaded_listed_pruned_and_restored() {
    use crate::backup::transport;

    let w = BackupWorld::new();
    let home = w.root().join("remote home");
    let dir = home.join("back up's");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(ARCHIVE_NAME), "older backup").unwrap();
    DaemonFile::of(&w.env).write("backup.keep", "3600").unwrap();
    let (exec, _, _) = remote_stubs(&w.world, &home);
    let target = "backup@nas-alias:~/back up's";

    let out = crate::backup::run_backup(&w.env, &exec, target, T0, &w.sources()).unwrap();
    let new_name = format!("overlord-{}.tar.gz.age", stamp(T0));
    assert_eq!(out.file, format!("{target}/{new_name}"));
    assert_eq!(out.pruned, [ARCHIVE_NAME]);
    assert_eq!(transport::list(&exec, target).unwrap(), [new_name.as_str()]);
    assert_eq!(sorted_names(&dir), [new_name]);

    let restored = w.root().join("restored");
    restore(&w.env, &exec, &out.file, &restored, Some(&w.key_file)).unwrap();
    assert_eq!(main_of(&restored.join("state/overlord.db")), "Lead");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn remote_upload_without_hardlinks_publishes_only_to_a_free_archive_path() {
    use crate::backup::transport;

    let w = World::new();
    let local = w.root().join(ARCHIVE_NAME);
    fs::write(&local, "verified archive").unwrap();
    let (exec, _, bin) = remote_stubs(&w, w.root());
    write_stub(&bin, "link", "#!/bin/sh\nexit 1\n");
    let target = "backup@nas-alias:remote";
    let dir = w.root().join("remote");
    let archived = dir.join(ARCHIVE_NAME);

    transport::upload(&exec, &local, target).unwrap();
    assert_eq!(fs::read_to_string(&archived).unwrap(), "verified archive");

    fs::remove_file(&archived).unwrap();
    write_stub(
        &bin,
        "link",
        "#!/bin/sh\nprintf '%s' 'competing archive' > \"$2\"\nexit 1\n",
    );
    let e = transport::upload(&exec, &local, target).unwrap_err();
    assert!(e.message().contains("atomic no-replace rename:"), "{e:?}");
    assert_eq!(fs::read_to_string(&archived).unwrap(), "competing archive");

    fs::remove_file(&archived).unwrap();
    write_stub(&bin, "link", "#!/bin/sh\nexit 1\n");
    fs::create_dir(&archived).unwrap();
    transport::upload(&exec, &local, target).unwrap_err();
    assert_eq!(sorted_names(&archived), Vec::<String>::new());
    assert_eq!(sorted_names(&dir), [ARCHIVE_NAME]);
}

#[cfg(unix)]
#[test]
fn archives_and_restores_a_symlink_in_the_agent_dir_as_a_symlink() {
    let w = BackupWorld::new();
    fs::create_dir_all(w.agent.join("shared")).unwrap();
    fs::write(w.agent.join("shared/skill.md"), "skill").unwrap();
    fs::create_dir_all(w.agent.join("skills")).unwrap();
    std::os::unix::fs::symlink("../shared", w.agent.join("skills/linked")).unwrap();
    std::os::unix::fs::symlink("/nowhere/at/all", w.agent.join("skills/dangling")).unwrap();
    let out = w.run(T0);
    let restored = w.root().join("restored");
    w.restore(&out.file, &restored, &w.key_file).unwrap();
    let skills = restored.join("agent/skills");
    for (name, target) in [("linked", "../shared"), ("dangling", "/nowhere/at/all")] {
        let link = skills.join(name);
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "{name}"
        );
        assert_eq!(fs::read_link(&link).unwrap(), Path::new(target), "{name}");
    }
    assert_eq!(
        fs::read_to_string(restored.join("agent/shared/skill.md")).unwrap(),
        "skill"
    );
}

#[cfg(unix)]
#[test]
fn archives_a_symlinked_agent_root_as_a_directory_without_following_child_links() {
    let w = BackupWorld::new();
    let moved = w.root().join("relocated agent");
    fs::rename(&w.agent, &moved).unwrap();
    std::os::unix::fs::symlink("relocated agent", &w.agent).unwrap();
    std::os::unix::fs::symlink("mcp-auth.json", moved.join("relative-link")).unwrap();

    let archive = w.run(T0);
    let restored = w.root().join("restored");
    w.restore(&archive.file, &restored, &w.key_file).unwrap();
    let agent = restored.join("agent");
    assert!(fs::symlink_metadata(&agent).unwrap().is_dir());
    assert_eq!(
        fs::read_to_string(agent.join("sessions/-code-perso-overlord/s1.jsonl")).unwrap(),
        "{\"turn\": 1}\n"
    );
    assert_eq!(
        fs::read_link(agent.join("relative-link")).unwrap(),
        Path::new("mcp-auth.json")
    );
}

#[test]
fn a_local_upload_preserves_a_competing_archive_in_a_target_with_spaces() {
    let w = BackupWorld::new();
    let target = w.root().join("local backup files");
    fs::create_dir(&target).unwrap();
    let first = w.run_to(&target, T0).unwrap();
    let original = fs::read(&first.file).unwrap();

    let failure = w.run_to(&target, T0).unwrap_err();
    assert!(
        failure.message().starts_with(first.file.as_str()),
        "{failure:?}"
    );
    assert_eq!(fs::read(&first.file).unwrap(), original);
    assert_eq!(
        sorted_names(&target),
        [format!("overlord-{}.tar.gz.age", stamp(T0))]
    );
}

const ARCHIVE_NAME: &str = "overlord-20260101T000000Z.tar.gz.age";
const REMOTE_TARGET: &str = "backup@nas:/mnt/backup files";
const REMOTE_STAGE: &str = "/mnt/backup files/.overlord-upload.Ab12Cd34";

/// A synthetic archive and the replies to its remote stage, transfer, checksum, publish and cleanup.
fn upload_world(w: &World, remote_sha: Option<&str>, transfer: Ran) -> (PathBuf, FakeExec) {
    let dir = w.root().join("source files");
    fs::create_dir(&dir).unwrap();
    let local = dir.join(ARCHIVE_NAME);
    fs::write(&local, "payload").unwrap();
    let sha = crate::backup::transport::sha256(&local).unwrap();
    let said = remote_sha.unwrap_or(&sha);
    let exec = FakeExec::new()
        .on("mkdir -p --", Ran::ok(""))
        .on("mktemp -d --", Ran::ok(format!("{REMOTE_STAGE}\n")))
        .on("rsync -t", transfer)
        .on(
            "sha256sum --",
            Ran::ok(format!("{said}  {REMOTE_STAGE}/archive\n")),
        )
        .on("overlord-publish", Ran::ok(""))
        .on("rm -rf --", Ran::ok(""));
    (local, exec)
}

#[test]
fn uploads_to_a_remote_target_and_checks_its_sha256() {
    let w = World::new();
    let (local, exec) = upload_world(&w, None, Ran::ok(""));
    crate::backup::transport::upload(&exec, &local, REMOTE_TARGET).unwrap();
    let calls = exec.calls();
    let transfer = &calls[2];
    let CallEnv::Add(env) = &transfer.env;
    assert_eq!(env.get("RSYNC_OLD_ARGS").map(String::as_str), Some("1"));
    assert_eq!(env.get("RSYNC_PROTECT_ARGS").map(String::as_str), Some("0"));
    assert_eq!(
        transfer.argv,
        [
            "rsync",
            "-t",
            "--timeout=60",
            "-e",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
            "--",
            &local.to_string_lossy(),
            &format!("backup@nas:'{REMOTE_STAGE}/archive'"),
        ],
    );
    let remote_commands: Vec<_> = calls
        .iter()
        .filter(|call| call.argv.first().is_some_and(|program| program == "ssh"))
        .map(|call| {
            assert_eq!(call.argv[5..7], ["--", "backup@nas"]);
            call.argv.last().unwrap().as_str()
        })
        .collect();
    assert_eq!(
        remote_commands[..3],
        [
            "mkdir -p -- '/mnt/backup files'",
            "mktemp -d -- '/mnt/backup files/.overlord-upload.XXXXXXXX'",
            &format!("sha256sum -- '{REMOTE_STAGE}/archive'"),
        ]
    );
    let publish = shlex::split(remote_commands[3]).unwrap();
    assert_eq!(
        publish[4..6],
        [
            format!("{REMOTE_STAGE}/archive"),
            format!("/mnt/backup files/{ARCHIVE_NAME}"),
        ]
    );
    assert_eq!(remote_commands[4], format!("rm -rf -- '{REMOTE_STAGE}'"));
}

#[test]
fn refuses_a_remote_copy_whose_sha256_differs() {
    let w = World::new();
    let (local, exec) = upload_world(&w, Some(&"0".repeat(64)), Ran::ok(""));
    assert_eq!(
        crate::backup::transport::upload(&exec, &local, REMOTE_TARGET),
        Err(Failure::Backup(format!(
            "checksum mismatch on {REMOTE_TARGET}/{ARCHIVE_NAME}"
        )))
    );
    let commands: Vec<_> = exec
        .calls()
        .into_iter()
        .filter_map(|call| call.argv.into_iter().last())
        .collect();
    assert_eq!(
        commands[3..],
        [
            format!("sha256sum -- '{REMOTE_STAGE}/archive'"),
            format!("rm -rf -- '{REMOTE_STAGE}'"),
        ],
    );
}

#[test]
fn failed_remote_transfer_cleans_staging_without_checking_or_publishing() {
    let w = World::new();
    let (local, exec) = upload_world(&w, None, Ran::code(1).with_err("transfer failed"));
    assert_eq!(
        crate::backup::transport::upload(&exec, &local, REMOTE_TARGET),
        Err(Failure::Backup(
            "rsync exited 1: transfer failed".to_owned()
        ))
    );
    let calls = exec.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(
        calls[3].argv.last(),
        Some(&format!("rm -rf -- '{REMOTE_STAGE}'"))
    );
}

#[test]
fn a_remote_target_that_cannot_be_created_never_starts_an_upload() {
    let w = World::new();
    let (local, _) = upload_world(&w, None, Ran::ok(""));
    let exec = FakeExec::new().on("mkdir -p --", Ran::code(1).with_err("read-only target"));
    assert_eq!(
        crate::backup::transport::upload(&exec, &local, REMOTE_TARGET),
        Err(Failure::Backup("ssh exited 1: read-only target".to_owned()))
    );
    assert_eq!(
        exec.calls()
            .iter()
            .filter_map(|call| call.argv.last().map(String::as_str))
            .collect::<Vec<_>>(),
        ["mkdir -p -- '/mnt/backup files'"]
    );
}

// ── retention ───────────────────────────────────────────────────────────────────────────────────────────────────────

/// `Date.UTC(2026, 10, 20, 23) / 1000`.
fn start() -> f64 {
    let at: jiff::Timestamp = "2026-11-20T23:00:00Z".parse().unwrap();
    f64::from(i32::try_from(at.as_second()).unwrap())
}

#[test]
fn a_stray_name_that_looks_like_an_archive_is_neither_pruned_nor_fatal() {
    let names: Vec<String> = (0..24 * 40)
        .map(|h| {
            format!(
                "overlord-{}.tar.gz.age",
                stamp(start() - f64::from(h) * 3600.0)
            )
        })
        .collect();
    let mut with_strays = names.clone();
    with_strays.push("overlord-latest.tar.gz.age".to_owned());
    with_strays.push("overlord-manual-copy.tar.gz.age".to_owned());
    let pruned = to_prune(
        &with_strays,
        Retention::of(crate::config::daemon::BACKUP_KEEP_DEFAULT),
    );
    assert_eq!(
        pruned,
        to_prune(
            &names,
            Retention::of(crate::config::daemon::BACKUP_KEEP_DEFAULT)
        )
    );
    assert_eq!(pruned.len(), names.len() - (48 + 30 - 2));
}

// ── Rust-only: an archive TS made ───────────────────────────────────────────────────────────────────────────────────

#[test]
fn restores_the_archive_ts_made() {
    let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/backup");
    let archive = fs::read_dir(&seed)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with(".tar.gz.age"))
        .unwrap();
    let w = BackupWorld::new();
    let keys = w.root().join("golden-keys.txt");
    fs::write(&keys, format!("# test key\n{AGE_IDENTITY}\n")).unwrap();
    let restored = w.root().join("restored");
    let result = w
        .restore(&archive.to_string_lossy(), &restored, &keys)
        .unwrap();
    assert_eq!(result["integrity"], json!({ "state/overlord.db": "ok" }));
    let tables: i64 = read_only(&restored.join("state/overlord.db"))
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='backups'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1);
}

// ── schedule (the TS backup tests' "schedule") and the job handler ──────────────────────────────────────────────────

/// A job's deps over a second handle to the world's db.
fn job_deps(w: &BackupWorld) -> crate::jobs::JobDeps {
    let db = Db::open(w.db.path(), &w.env).unwrap();
    let clock: Arc<dyn overlord_core::Clock> = Arc::new(FixedClock::new(T0));
    crate::jobs::JobDeps {
        notify: Arc::new(crate::notice::RecordingNotify::default()),
        db: Arc::new(std::sync::Mutex::new(db)),
        env: w.env.clone(),
        clock,
        rpc: Arc::new(FakeHost::down()),
    }
}

#[test]
fn adds_the_hourly_row_once_and_leaves_it_alone_after() {
    let w = BackupWorld::new();
    let env = w.env.clone();
    DaemonFile::of(&env).write("backup.workspace", KEY).unwrap();
    assert_eq!(
        crate::backup::schedule::ensure_backup_schedule(&w.db, &env, T0).unwrap(),
        "added"
    );
    assert_eq!(
        crate::backup::schedule::ensure_backup_schedule(&w.db, &env, T0 + 60.0).unwrap(),
        "present"
    );
    let row: (String, String, String) =
        w.db.conn()
            .query_row(
                "SELECT workspace, schedule, action FROM crons WHERE name = 'backup'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
    assert_eq!(
        row,
        (
            KEY.to_owned(),
            "7 * * * *".to_owned(),
            "backup.run".to_owned()
        )
    );
}

#[test]
fn adds_no_row_while_no_backup_workspace_is_named() {
    let w = BackupWorld::new();
    assert_eq!(
        crate::backup::schedule::ensure_backup_schedule(&w.db, &w.env, T0).unwrap(),
        "not added: backup.workspace is unset (overlord config set --id backup.workspace --value <workspace key>)"
    );
}

#[test]
fn adds_no_row_without_the_workspace() {
    let w = BackupWorld::new();
    let env = w.env.clone();
    DaemonFile::of(&env)
        .write("backup.workspace", "/nowhere")
        .unwrap();
    assert_eq!(
        crate::backup::schedule::ensure_backup_schedule(&w.db, &env, T0).unwrap(),
        "not added: no workspace /nowhere in the db"
    );
}

/// A configured target with no `backup.workspace`: the migrated host's own state, and the state no failed run reports
/// (no run happens at all).
#[test]
fn a_target_with_no_workspace_named_is_a_problem_naming_the_setting() {
    let w = BackupWorld::new();
    let problem = crate::backup::schedule::backup_schedule_problem(&w.db, &w.env, KEY)
        .unwrap()
        .expect("a target with nothing scheduled");
    assert_eq!(problem.cause, BackupScheduleCause::WorkspaceUnset);
    assert!(
        problem.why.contains("backup.workspace is unset")
            && problem
                .why
                .contains("overlord config set --id backup.workspace"),
        "{}",
        problem.why
    );
}

#[test]
fn a_named_workspace_with_no_row_is_a_problem_whose_fix_is_a_restart() {
    let w = BackupWorld::new();
    let env = w.env.clone();
    DaemonFile::of(&env).write("backup.workspace", KEY).unwrap();
    let problem = crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY)
        .unwrap()
        .expect("a named workspace with no row");
    assert_eq!(problem.cause, BackupScheduleCause::NoRow);
    assert_eq!(
        problem.why,
        format!(
            "backup.workspace names {KEY}, which holds no hourly backup schedule: restart overlordd to seed it \
             (the workspace must exist in the db)"
        )
    );
}

/// A name the db does not know is the same problem, and the fix says the workspace must exist.
#[test]
fn a_named_workspace_the_db_does_not_know_still_reads_a_problem() {
    let w = BackupWorld::new();
    let env = w.env.clone();
    DaemonFile::of(&env)
        .write("backup.workspace", "/nowhere")
        .unwrap();
    let problem = crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY)
        .unwrap()
        .expect("an unknown workspace is still a host with no schedule");
    assert_eq!(problem.cause, BackupScheduleCause::NoRow);
    assert!(problem.why.contains("/nowhere"), "{}", problem.why);
    assert!(
        problem.why.contains("must exist in the db"),
        "{}",
        problem.why
    );
}

#[test]
fn a_disabled_row_is_a_problem_naming_the_cron_enable_command() {
    let w = BackupWorld::new();
    let env = w.env.clone();
    DaemonFile::of(&env).write("backup.workspace", KEY).unwrap();
    assert_eq!(
        crate::backup::schedule::ensure_backup_schedule(&w.db, &env, T0).unwrap(),
        "added"
    );
    assert_eq!(
        crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY).unwrap(),
        None,
        "an enabled row on a configured target is no problem"
    );
    crate::cron::index::set_enabled(&w.db, KEY, "backup", false, T0 + 60.0).unwrap();
    let problem = crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY)
        .unwrap()
        .expect("a switched-off row");
    assert_eq!(problem.cause, BackupScheduleCause::Off);
    assert_eq!(
        problem.why,
        format!(
            "the hourly backup schedule is switched off: overlord cron enable --project {KEY} --name backup"
        )
    );
}

/// The setting the whole alert hangs on: a host that backs nothing up is its own choice, and its alerts say nothing.
#[test]
fn no_configured_target_is_never_a_problem() {
    let w = BackupWorld::new();
    let env = w.env.clone().without("OVERLORD_BACKUP_TARGET");
    assert_eq!(
        crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY).unwrap(),
        None
    );
}

/// One host, one schedule: only the workspace the row fires in carries the alert, so the other's is not told twice.
#[test]
fn only_the_workspace_the_schedule_is_about_reads_a_problem() {
    let w = BackupWorld::new();
    let env = w.env.clone();
    init_workspace(
        &w.db,
        "/other",
        "Other",
        T0 + 1.0,
        &WorkspaceFields::default(),
    )
    .unwrap();
    DaemonFile::of(&env)
        .write("backup.workspace", "/other")
        .unwrap();
    assert_eq!(
        crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY).unwrap(),
        None,
        "backup.workspace names /other: KEY is not the workspace the schedule is about"
    );
    let problem = crate::backup::schedule::backup_schedule_problem(&w.db, &env, "/other")
        .unwrap()
        .expect("/other is named, and no row stands yet");
    assert_eq!(problem.cause, BackupScheduleCause::NoRow);
    assert_eq!(
        crate::backup::schedule::ensure_backup_schedule(&w.db, &env, T0).unwrap(),
        "added"
    );
    crate::cron::index::set_enabled(&w.db, "/other", "backup", false, T0 + 60.0).unwrap();
    assert_eq!(
        crate::backup::schedule::backup_schedule_problem(&w.db, &env, KEY).unwrap(),
        None,
        "the row stands in /other: it alone carries the alert"
    );
    assert_eq!(
        crate::backup::schedule::backup_schedule_problem(&w.db, &env, "/other")
            .unwrap()
            .map(|p| p.cause),
        Some(BackupScheduleCause::Off)
    );
}

#[test]
fn the_handler_runs_the_backup_the_row_fires_and_returns_its_result() {
    let w = BackupWorld::new();
    let deps = job_deps(&w);
    let payload = json!({ "target": w.target_dir.to_string_lossy() })
        .as_object()
        .unwrap()
        .clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let out = runtime
        .block_on(crate::backup::handlers::backup_run(payload, deps))
        .unwrap();
    assert!(
        out["file"].as_str().unwrap().ends_with(".tar.gz.age"),
        "{out}"
    );
    assert_eq!(
        out["parts"],
        json!(["state/overlord.db", "state/bind", "agent"])
    );
    let st = status(&w.db, &w.env).unwrap();
    assert_eq!(st["last"]["file"], out["file"]);
}

#[test]
fn the_handler_skips_when_no_target_is_set_and_records_no_run() {
    let w = BackupWorld::new();
    let mut deps = job_deps(&w);
    deps.env = w.env.clone().without("OVERLORD_BACKUP_TARGET");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let out = runtime
        .block_on(crate::backup::handlers::backup_run(
            serde_json::Map::new(),
            deps.clone(),
        ))
        .unwrap();
    assert_eq!(out, json!({ "skipped": "no backup.target" }));
    let st = status(&w.db, &deps.env).unwrap();
    assert_eq!(st["last_error"], Value::Null, "{st}");
    assert_eq!(st["last"], Value::Null, "{st}");
}
