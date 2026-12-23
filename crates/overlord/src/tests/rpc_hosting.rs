//! overlordd hosting the sessions' children (`rpc::hosting`) over `fake-agent` as omp (`OVERLORD_OMP`, set by
//! `support::Fake::new`): the store kept and resumed, a turn cut by a kill or a SIGTERM continued at the next boot, the
//! upgrade's quiet point and its lapse, the adoption of the previous release's session-host store with its orphan, one
//! overlordd per state dir, and nothing relaunched before `resume` (which overlordd calls once its API listens).

use crate::tests::rpc_support as support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::daemon::events::DaemonEvents;
use crate::rpc::hosting::{Hosting, HostingOptions, QUIESCE_GRACE};
use crate::rpc::supervisor::process::{Launch, Processes as _};
use crate::rpc::supervisor::store::{StoredEntry, read_store};
use crate::rpc::supervisor::{LogFn, QUIET_BOUND};
use crate::rpc::{AskSink, Backend, WatchCursor, WatchFrame, WatchStream};
use crate::store::asks::pending_ask_json;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::fake_agent::script::{Assistant, Block, BlockKind, On, Script, Tool, Turn};
use overlord_core::FakeClock;
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use serde_json::{Map, json};
use support::{AskAnswer, Asks, FAKE_OMP, Fake, T0, argvs, from_mode, recorded};
use tokio::sync::mpsc;

const SESSION: &str = "HostedAgent";

fn store(fake: &Fake) -> PathBuf {
    fake.root().join("session-host.json")
}

fn spec(fake: &Fake) -> SpawnSpec {
    let mut spec = SpawnSpec::blank(SESSION);
    spec.cwd = Some(fake.root().to_string_lossy().into_owned());
    spec.env = BTreeMap::from([
        ("OVERLORD_SESSION".to_owned(), SESSION.to_owned()),
        ("OVERLORD_KEY".to_owned(), "/test".to_owned()),
        ("OVERLORD_PROFILE".to_owned(), "worker".to_owned()),
    ]);
    spec.label = Some("hosted agent".to_owned());
    spec
}

/// The hosting's log lines as they come.
#[derive(Debug)]
struct Lines {
    rx: mpsc::UnboundedReceiver<String>,
    seen: Vec<String>,
}

impl Lines {
    fn new() -> (LogFn, Lines) {
        let (tx, rx) = mpsc::unbounded_channel();
        let log: LogFn = Arc::new(move |line: &str| {
            let _ = tx.send(line.to_owned());
        });
        (
            log,
            Lines {
                rx,
                seen: Vec::new(),
            },
        )
    }

    /// The next line containing `what`.
    async fn until(&mut self, what: &str) -> String {
        loop {
            let Some(line) = self.rx.recv().await else {
                panic!("the log ended before {what:?}: {:?}", self.seen);
            };
            self.seen.push(line.clone());
            if line.contains(what) {
                return line;
            }
        }
    }
}

fn options(
    fake: &Fake,
    clock: &FakeClock,
    asks: Option<Arc<dyn AskSink>>,
    log: LogFn,
) -> HostingOptions {
    HostingOptions {
        store: store(fake),
        env: fake.env.clone(),
        clock: Arc::new(clock.clone()),
        asks,
        log,
        processes: fake.processes.clone(),
        access: None,
        records: None,
        events: None,
        review_sink: None,
    }
}

/// overlordd's boot over the fake's store: loaded, then resumed.
async fn boot_with(
    fake: &Fake,
    clock: &FakeClock,
    asks: Option<Arc<dyn AskSink>>,
) -> (Hosting, Lines) {
    let (log, lines) = Lines::new();
    let hosting = Hosting::load(options(fake, clock, asks, log))
        .await
        .unwrap();
    hosting.resume().await;
    (hosting, lines)
}

async fn boot(fake: &Fake, clock: &FakeClock) -> (Hosting, Lines) {
    boot_with(fake, clock, None).await
}

/// Until `session` reads ready (its handshake done): its status.
async fn until_ready(rpc: &dyn Backend, session: &str) -> SessionStatus {
    let mut last = None;
    for _ in 0..600 {
        let status = rpc.status(session).await.unwrap().status;
        if let Some(ready) = status.as_ref().filter(|s| s.ready) {
            return ready.clone();
        }
        last = status;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{session} never got ready: {last:?}");
}

fn stored(fake: &Fake) -> BTreeMap<String, StoredEntry> {
    let (log, _) = Lines::new();
    read_store(&store(fake), &log)
}

/// The argument after `flag` in `argv`.
fn after<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let at = argv.iter().position(|a| a == flag)?;
    argv.get(at + 1).map(String::as_str)
}

fn kind(frame: &WatchFrame) -> String {
    match frame {
        WatchFrame::Hello { .. } => "hello".to_owned(),
        WatchFrame::Event { event, .. } => event["type"].as_str().unwrap_or("?").to_owned(),
        WatchFrame::Reset { .. } => "reset".to_owned(),
    }
}

/// The stream's frames up to and including the first of type `what`.
async fn until_kind(stream: &mut WatchStream, what: &str) -> Vec<WatchFrame> {
    let mut frames = Vec::new();
    loop {
        let frame = stream.next().await.expect("the stream ended first");
        let done = kind(&frame) == what;
        frames.push(frame);
        if done {
            return frames;
        }
    }
}

/// A turn holding its one tool call until `release` exists, played on each prompt, streamed without pauses.
fn held_turn(release: &Path) -> Script {
    let text = |text: &str| Block {
        kind: BlockKind::Text,
        text: text.to_owned(),
    };
    let mut args = Map::new();
    args.insert("command".to_owned(), json!("make"));
    let mut script = Script::new(vec![Turn {
        user: "build it".to_owned(),
        messages: vec![
            Assistant {
                blocks: vec![text("building")],
                tools: vec![Tool {
                    name: "bash".to_owned(),
                    args,
                    result: "built".to_owned(),
                    release: Some(release.to_path_buf()),
                    untyped_end: false,
                }],
            },
            Assistant {
                blocks: vec![text("done")],
                tools: Vec::new(),
            },
        ],
    }]);
    script.on = On::Prompt;
    script.every_ms = 0;
    script.chunk = 64;
    script
}

/// `SESSION` homed, started, watched, prompted with the held turn, up to its call's `tool_execution_start` (the watch
/// dropped then): the call's id and that frame's cursor.
async fn mid_call(fake: &Fake, rpc: &dyn Backend) -> (String, WatchCursor) {
    rpc.home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    rpc.start(&spec(fake)).await.unwrap();
    let mut w = rpc.watch(SESSION, None).await.unwrap();
    rpc.prompt(SESSION, "build it", None, &[]).await.unwrap();
    let frames = until_kind(&mut w, "tool_execution_start").await;
    let Some(WatchFrame::Event { pid, seq, event }) = frames.last() else {
        panic!("{frames:?}");
    };
    let call = event["toolCallId"].as_str().unwrap().to_owned();
    (
        call,
        WatchCursor {
            pid: *pid,
            seq: *seq,
        },
    )
}

/// overlordd killed outright: its hosting booted on a runtime of its own, `SESSION` taken mid-call, then that runtime
/// dropped and the hosting with it, as a SIGKILL leaves them: the store's lock released, the child left running with
/// its stdin closed. The child's pid.
fn killed_mid_call(fake: &Fake, clock: &FakeClock) -> u32 {
    std::thread::scope(|s| {
        s.spawn(|| {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            let (hosting, pid) = rt.block_on(async {
                let (hosting, _) = boot(fake, clock).await;
                let (_, cursor) = mid_call(fake, hosting.rpc.as_ref()).await;
                (hosting, cursor.pid)
            });
            rt.shutdown_background();
            drop(hosting);
            pid
        })
        .join()
        .unwrap()
    })
}

// ── resumed after a a SIGTERM, an upgrade ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_session_resumes_on_its_file_after_overlordd_is_killed_mid_turn_and_the_turn_continues() {
    let fake = Fake::new().with("FAKE_AGENT_INTERRUPTED", "1");
    let release = fake.release("never");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let killed = killed_mid_call(&fake, &clock);
    assert_eq!(stored(&fake)[SESSION].pid, Some(killed));
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(killed));
    assert_eq!(
        resumed.session.as_deref(),
        Some(fake.session_text().as_str())
    );
    assert_eq!(
        after(&resumed.argv, "--resume"),
        Some(fake.session_text().as_str())
    );
    lines
        .until(&format!("rpc: {SESSION} resumed its interrupted turn"))
        .await;
    hosting.close().await;
}

#[tokio::test]
async fn sigterm_stops_the_children_at_once_mid_call_keeping_them_and_the_next_boot_continues_the_turn()
 {
    let fake = Fake::new().with("FAKE_AGENT_INTERRUPTED", "1");
    let release = fake.release("never");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let (hosting, _) = boot(&fake, &clock).await;
    let (_, cursor) = mid_call(&fake, hosting.rpc.as_ref()).await;
    // The call never ends and the fake clock never moves: a stop that waited for the quiet point would never return.
    tokio::time::timeout(Duration::from_secs(20), hosting.close())
        .await
        .expect("the stop waited for the quiet point");
    let mode = std::fs::metadata(store(&fake))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        stored(&fake)[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
    drop(hosting);
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(cursor.pid));
    lines
        .until(&format!("rpc: {SESSION} resumed its interrupted turn"))
        .await;
    hosting.close().await;
}

#[tokio::test]
async fn an_upgrade_restart_waits_for_the_running_call_then_stops_the_child_and_the_next_boot_resumes_it()
 {
    let fake = Fake::new();
    let release = fake.release("release");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let (_, cursor) = mid_call(&fake, hosting.rpc.as_ref()).await;
    let quiescing = tokio::spawn({
        let rpc = Arc::clone(&hosting.rpc);
        async move { rpc.quiesce(QUIET_BOUND).await }
    });
    lines
        .until("overlordd: an upgrade's restart: waiting for a quiet point (at most 900 s)")
        .await;
    clock.advance(Duration::from_mins(14));
    let status = hosting.rpc.status(SESSION).await.unwrap().status.unwrap();
    assert_eq!(status.pid, Some(cursor.pid));
    assert!(!quiescing.is_finished());
    std::fs::write(&release, "").unwrap();
    let quiet = quiescing.await.unwrap().unwrap();
    assert!(quiet.cut.is_empty(), "{quiet:?}");
    lines.until("overlordd: quiet after").await;
    assert!(
        !hosting
            .rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    );
    let refused = hosting.rpc.start(&spec(&fake)).await.unwrap_err();
    assert!(
        refused
            .message()
            .contains("overlordd is stopping its sessions to restart"),
        "{refused:?}"
    );
    assert_eq!(
        stored(&fake)[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
    hosting.close().await;
    drop(hosting);
    let (hosting, _) = boot(&fake, &clock).await;
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(cursor.pid));
    assert_eq!(
        after(&resumed.argv, "--resume"),
        Some(fake.session_text().as_str())
    );
    hosting.close().await;
}

#[tokio::test]
async fn an_upgrade_restart_stops_anyway_at_15_min_of_fake_clock_naming_the_cut_call() {
    let fake = Fake::new();
    let release = fake.release("never");
    fake.script(&held_turn(&release));
    let clock = FakeClock::new(T0);
    let (hosting, mut lines) = boot(&fake, &clock).await;
    let (call, _) = mid_call(&fake, hosting.rpc.as_ref()).await;
    let quiescing = tokio::spawn({
        let rpc = Arc::clone(&hosting.rpc);
        async move { rpc.quiesce(QUIET_BOUND).await }
    });
    lines
        .until("overlordd: an upgrade's restart: waiting")
        .await;
    clock.advance(QUIET_BOUND);
    let quiet = quiescing.await.unwrap().unwrap();
    assert_eq!(quiet.cut, [(SESSION.to_owned(), call.clone())]);
    assert_eq!(quiet.waited, QUIET_BOUND);
    lines
        .until(&format!(
            "overlordd: no quiet point after 900.0 s: stopping the sessions anyway, cutting 1 call(s): {SESSION} {call}"
        ))
        .await;
    assert!(stored(&fake).contains_key(SESSION));
    hosting.close().await;
}

#[tokio::test]
async fn an_upgrade_stop_no_restart_followed_lapses_after_its_grace_so_overlordd_exits_and_resumes()
{
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (hosting, _) = boot(&fake, &clock).await;
    let hosting = Arc::new(hosting);
    let lapsed = tokio::spawn({
        let hosting = Arc::clone(&hosting);
        async move { hosting.quiesce_lapsed().await }
    });
    // No quiesce yet: the grace does not run, however far the clock moves.
    clock.advance(QUIESCE_GRACE * 2);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!lapsed.is_finished());
    let before = clock.sleepers();
    hosting.rpc.quiesce(QUIET_BOUND).await.unwrap();
    for _ in 0..3000 {
        if clock.sleepers() > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        clock.sleepers() > before,
        "the grace never started to run after the quiesce"
    );
    clock.advance(QUIESCE_GRACE.saturating_sub(Duration::from_secs(1)));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!lapsed.is_finished());
    clock.advance(Duration::from_secs(1));
    tokio::time::timeout(Duration::from_secs(5), lapsed)
        .await
        .expect("the lapse never came")
        .unwrap();
    hosting.close().await;
}

// ── boot ───────────────────────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn adopts_the_previous_releases_store_reaping_its_orphan_and_dropping_its_forms() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    // The orphan: an rpc agent still holding the session, its stdin kept open, as a SIGKILLed session host leaves one.
    let orphan_argv = [FAKE_OMP, "--mode", "rpc-ui", "--no-ui"].map(String::from);
    let orphan = fake
        .processes
        .spawn(&Launch {
            argv: &orphan_argv,
            env: fake
                .env
                .vars()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            cwd: &fake.root().to_string_lossy(),
        })
        .unwrap();
    let orphan_pid = orphan.pid;
    let _stdin = orphan.stdin;
    let ended = tokio::spawn(async move { orphan.exit.await.unwrap() });
    // The previous release's `session-host.json`, as its session host wrote it (store v2, protocol 6).
    let entry = json!({
        "label": "hosted agent",
        "pid": orphan_pid,
        "session": fake.session_text(),
        "spec": serde_json::to_value(spec(&fake)).unwrap(),
    });
    std::fs::write(
        store(&fake),
        json!({ "sessions": { SESSION: entry }, "version": 2 }).to_string(),
    )
    .unwrap();
    let (asks, _raised) = Asks::new(AskAnswer::Keep);
    let sink: Arc<dyn AskSink> = asks.clone();
    let (hosting, _) = boot_with(&fake, &clock, Some(sink)).await;
    let end = ended.await.unwrap();
    assert!(
        end.signal() == Some(15) || end.code() == Some(143),
        "{end:?}"
    );
    assert_eq!(*asks.gone.lock().unwrap(), [None]);
    let resumed = until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_ne!(resumed.pid, Some(orphan_pid));
    assert_eq!(
        resumed.session.as_deref(),
        Some(fake.session_text().as_str())
    );
    assert_eq!(from_mode(&resumed.argv)[..2], ["--mode", "rpc-ui"]);
    hosting.close().await;
}

#[tokio::test]
async fn a_resume_whose_omp_cannot_start_is_logged_naming_the_program_and_the_session_stays_stored()
{
    let mut fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (first, _) = boot(&fake, &clock).await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    first.rpc.start(&spec(&fake)).await.unwrap();
    first.close().await;
    drop(first);
    let missing = fake.root().join("missing-omp");
    fake.env = fake
        .env
        .clone()
        .with("OVERLORD_OMP", missing.to_string_lossy());
    let (second, mut lines) = boot(&fake, &clock).await;
    let said = lines
        .until(&format!("rpc: {SESSION} resume failed: "))
        .await;
    assert!(
        said.contains(&format!("omp could not start ({})", missing.display())),
        "{said}"
    );
    assert_eq!(argvs(&fake).len(), 1);
    second.close().await;
    drop(second);
    assert_eq!(
        stored(&fake)[SESSION].session.as_deref(),
        Some(fake.session_text().as_str())
    );
}

#[tokio::test]
async fn loading_relaunches_nothing_until_resume() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (first, _) = boot(&fake, &clock).await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    first.rpc.start(&spec(&fake)).await.unwrap();
    first.close().await;
    drop(first);
    assert_eq!(argvs(&fake).len(), 1);
    let (log, _lines) = Lines::new();
    let hosting = Hosting::load(options(&fake, &clock, None, log))
        .await
        .unwrap();
    assert_eq!(argvs(&fake).len(), 1);
    assert!(
        !hosting
            .rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .is_some_and(|s| s.running)
    );
    hosting.resume().await;
    until_ready(hosting.rpc.as_ref(), SESSION).await;
    assert_eq!(argvs(&fake).len(), 2);
    hosting.close().await;
}

/// A session forgotten between the load and the resume (a legacy home the boot retires, its stop failed or not) is
/// never relaunched and leaves the store, so no later boot resumes it either.
#[tokio::test]
async fn a_session_forgotten_before_resume_is_not_relaunched_and_leaves_the_store() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (first, _) = boot(&fake, &clock).await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    first.rpc.start(&spec(&fake)).await.unwrap();
    first.close().await;
    drop(first);
    assert!(stored(&fake).contains_key(SESSION));
    let (log, _lines) = Lines::new();
    let hosting = Hosting::load(options(&fake, &clock, None, log))
        .await
        .unwrap();
    assert!(hosting.forget(SESSION));
    hosting.resume().await;
    assert!(hosting.rpc.homes().await.unwrap().is_empty());
    assert!(!stored(&fake).contains_key(SESSION));
    assert_eq!(argvs(&fake).len(), 1);
    assert!(!hosting.forget(SESSION));
    hosting.close().await;
}

#[tokio::test]
async fn a_second_overlordd_on_the_same_state_dir_is_refused_before_it_reaps_anything() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (first, _) = boot(&fake, &clock).await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    first.rpc.start(&spec(&fake)).await.unwrap();
    let pid = until_ready(first.rpc.as_ref(), SESSION).await.pid.unwrap();
    let (log, _lines) = Lines::new();
    let refused = Hosting::load(options(&fake, &clock, None, log))
        .await
        .unwrap_err();
    assert!(
        refused.message().starts_with(&format!(
            "another overlordd hosts the sessions of {}",
            store(&fake).display()
        )),
        "{refused:?}"
    );
    assert!(fake.processes.alive(pid));
    assert_eq!(
        until_ready(first.rpc.as_ref(), SESSION).await.pid,
        Some(pid)
    );
    first.close().await;
}

#[test]
fn the_central_store_outlives_abandoned_runtime_work_but_not_idle_clients() {
    struct DuringShutdown(std::sync::mpsc::Sender<()>);

    impl Drop for DuringShutdown {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    for unwind in [false, true] {
        let fake = Fake::new();
        let root = fake.root().to_string_lossy().into_owned();
        let fake = fake.with("OVERLORD_STATE_DIR", root);
        let path = store(&fake).with_extension("json.lock");
        let written = fake.root().join("record");
        let record = written.clone();
        let (stopping, shutdown) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (retain, retained) = std::sync::mpsc::channel();

        let central = std::thread::spawn(move || {
            let mut builder = tokio::runtime::Builder::new_multi_thread();
            builder.worker_threads(2).enable_all();
            crate::daemon::on_central_runtime(fake.env.clone(), builder, async move |_, lease| {
                let (log, _) = Lines::new();
                let host =
                    Hosting::load_claimed(options(&fake, &FakeClock::new(T0), None, log), lease)
                        .await?;
                let rpc = Arc::clone(&host.rpc);
                rpc.home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
                    .await?;
                rpc.start(&spec(&fake)).await?;
                until_ready(rpc.as_ref(), SESSION).await;
                let watch = rpc.watch(SESSION, None).await?;
                host.close().await;
                drop(host);
                retain.send((fake, rpc, watch)).unwrap();

                let (armed, armed_rx) = tokio::sync::oneshot::channel();
                tokio::spawn(async move {
                    let _until_shutdown = DuringShutdown(stopping);
                    armed.send(()).unwrap();
                    std::future::pending::<()>().await;
                });
                armed_rx.await.unwrap();
                let (started, started_rx) = tokio::sync::oneshot::channel();
                drop(tokio::task::spawn_blocking(move || {
                    started.send(()).unwrap();
                    if released.recv().is_ok() {
                        std::fs::write(record, "finished").unwrap();
                    }
                }));
                started_rx.await.unwrap();
                assert!(!unwind, "synthetic central panic");
                Ok(())
            })
        });

        let (fake, _rpc, _watch) = retained.recv_timeout(Duration::from_secs(10)).unwrap();
        // Runtime shutdown has dropped the sentinel, but cannot yet finish: the detached writer is still running.
        shutdown.recv_timeout(Duration::from_secs(10)).unwrap();
        let contender = overlord_core::state::open_lock_file(&path).unwrap();
        let during = contender.try_lock();
        release.send(()).unwrap();
        let ended = central.join();
        assert!(matches!(during, Err(std::fs::TryLockError::WouldBlock)));
        if unwind {
            assert_eq!(
                ended.unwrap_err().downcast_ref::<&str>(),
                Some(&"synthetic central panic")
            );
        } else {
            ended.unwrap().unwrap();
        }
        assert_eq!(std::fs::read_to_string(written).unwrap(), "finished");
        // Even clients which outlive the daemon (including its watch receiver) don't need to be dropped.
        contender.try_lock().unwrap();
        drop(contender);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (log, _) = Lines::new();
            let next = Hosting::load(options(&fake, &FakeClock::new(T0), None, log))
                .await
                .unwrap();
            next.close().await;
        });
    }
}

#[tokio::test]
async fn resumes_a_session_on_the_model_it_was_switched_to_not_the_one_it_started_on() {
    let fake = Fake::new().with_picker(&serde_json::json!({ "openai/gpt-6:high": ["auto"] }));
    let clock = FakeClock::new(T0);
    let (host, _) = boot(&fake, &clock).await;
    host.rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    let mut first = spec(&fake);
    first.model = Some("anthropic/claude-opus-5-5".to_owned());
    host.rpc.start(&first).await.unwrap();
    host.rpc
        .set_model(SESSION, "anthropic/claude-opus-5-5", Some("auto"), None)
        .await
        .unwrap();
    host.rpc
        .set_model(SESSION, "openai/gpt-6:high", None, None)
        .await
        .unwrap();
    host.close().await;
    drop(host);
    let saved = stored(&fake);
    assert_eq!(
        saved[SESSION].spec.model.as_deref(),
        Some("openai/gpt-6:high")
    );
    assert_eq!(saved[SESSION].spec.thinking.as_deref(), Some("auto"));
    let (host, _) = boot(&fake, &clock).await;
    until_ready(host.rpc.as_ref(), SESSION).await;
    let resumed = host.rpc.status(SESSION).await.unwrap().status.unwrap();
    assert!(resumed.ready);
    assert_eq!(after(&resumed.argv, "--model"), Some("openai/gpt-6:high"));
    assert_eq!(after(&resumed.argv, "--thinking"), Some("auto"));
    host.close().await;
}

/// Epic 14, "moves a settled session to a fresh session".
#[tokio::test]
async fn fresh_session_moves_a_settled_session_to_a_fresh_one() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (host, _) = boot(&fake, &clock).await;
    host.rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    host.rpc.start(&spec(&fake)).await.unwrap();
    assert!(
        host.rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .ready
    );
    let fresh = format!("{}.fresh", fake.session_text());
    assert_eq!(host.rpc.fresh_session(SESSION).await.unwrap(), fresh);
    assert_eq!(
        host.rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .session,
        Some(fresh)
    );
    host.close().await;
}

#[tokio::test]
async fn forgets_a_session_stopped_explicitly_the_next_boot_does_not_resume_it() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (host, _) = boot(&fake, &clock).await;
    host.rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    host.rpc.start(&spec(&fake)).await.unwrap();
    assert_eq!(host.rpc.stop(SESSION).await.unwrap(), None);
    host.close().await;
    drop(host);
    assert!(stored(&fake).is_empty());
}

#[tokio::test]
async fn keeps_a_home_never_started_as_a_home_the_next_boot_starts_no_agent_for_it() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (host, _) = boot(&fake, &clock).await;
    host.rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    host.close().await;
    drop(host);
    let (host, _) = boot(&fake, &clock).await;
    assert_eq!(
        host.rpc.homes().await.unwrap(),
        BTreeMap::from([(SESSION.to_owned(), "hosted agent".to_owned())])
    );
    assert!(
        !host
            .rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .running
    );
    assert_eq!(argvs(&fake).len(), 0);
    // The home's directory is kept: a start by name alone still finds where to run.
    let mut by_name = spec(&fake);
    by_name.cwd = None;
    host.rpc.start(&by_name).await.unwrap();
    assert!(
        host.rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .running
    );
    host.close().await;
}

#[tokio::test]
async fn starts_with_no_session_from_a_corrupt_store_and_does_not_crash() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    std::fs::write(store(&fake), "{not json").unwrap();
    let (host, _) = boot(&fake, &clock).await;
    assert!(host.rpc.homes().await.unwrap().is_empty());
    host.close().await;
}

/// A db on the fake's state dir, where overlordd keeps its own.
fn state_db(fake: &Fake) -> overlord_db::Db {
    let dir = overlord_core::state::StateDir::resolve(&fake.env).unwrap();
    overlord_db::Db::open(&overlord_db::path_in(dir.path()), &fake.env).unwrap()
}

#[tokio::test]
async fn overlordd_hosting_keeps_a_mains_form_for_the_user_to_answer() {
    let fake = Fake::new().with("FAKE_AGENT_DIALOG", "form:<form></form>");
    let db = state_db(&fake);
    init_workspace(
        &db,
        "/test",
        SESSION,
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let mut options = HostingOptions::for_daemon(
        &fake.env,
        state_db(&fake),
        state_db(&fake),
        state_db(&fake),
        DaemonEvents::new(),
    )
    .unwrap();
    options.processes = fake.processes.clone();
    let overlordd = Hosting::load(options).await.unwrap();
    overlordd.resume().await;
    overlordd
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    overlordd.rpc.start(&spec(&fake)).await.unwrap();
    overlordd
        .rpc
        .prompt(SESSION, "go", None, &[])
        .await
        .unwrap();
    let mut pending = Vec::new();
    for _ in 0..500 {
        pending = pending_ask_json(&db, &[SESSION.to_owned()]).unwrap();
        if !pending.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        pending
            .iter()
            .map(|a| (a.session.as_str(), a.html.as_str()))
            .collect::<Vec<_>>(),
        [(SESSION, "<form></form>")]
    );
    assert!(
        overlordd
            .rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .asking
    );
    overlordd.close().await;
}

/// The access a resumed child runs: the overlay its `--config` names, read.
fn access_overlay(argv: &[String]) -> Option<String> {
    argv.windows(2)
        .filter(|pair| pair[0] == "--config" && pair[1].contains("config-access-"))
        .map(|pair| std::fs::read_to_string(&pair[1]).unwrap())
        .next()
}

#[tokio::test]
async fn a_resumed_session_starts_with_the_access_saved_since_its_first_launch_not_the_stored_overlay()
 {
    let fake = Fake::new();
    let db = state_db(&fake);
    // The row the hosted session runs as: a store entry whose row is gone is dropped at the load, so a fixture that
    // never wrote one has nothing to resume.
    init_workspace(&db, "/test", SESSION, T0, &WorkspaceFields::default()).unwrap();
    let boot_daemon = || async {
        let mut options = HostingOptions::for_daemon(
            &fake.env,
            state_db(&fake),
            state_db(&fake),
            state_db(&fake),
            DaemonEvents::new(),
        )
        .unwrap();
        options.processes = fake.processes.clone();
        let overlordd = Hosting::load(options).await.unwrap();
        overlordd.resume().await;
        overlordd
    };
    let first = boot_daemon().await;
    first
        .rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    let mut launched = spec(&fake);
    launched.config = vec!["/gone/omp/config-mcp-test-worker.yml".to_owned()];
    first.rpc.start(&launched).await.unwrap();
    until_ready(first.rpc.as_ref(), SESSION).await;
    first.close().await;
    drop(first);

    crate::store::stored::store_value(&db, "/test", "sessions.mcp.worker", "exa", T0).unwrap();
    let second = boot_daemon().await;
    let resumed = until_ready(second.rpc.as_ref(), SESSION).await;
    assert!(
        !resumed.argv.iter().any(|a| a.contains("config-mcp-")),
        "{:?}",
        resumed.argv
    );
    assert_eq!(
        access_overlay(&resumed.argv).as_deref(),
        Some(
            "mcp:\n  allowedServers: [\"exa\",\"overlord\"]\nskills:\n  ignoredSkills: [\"research\",\"cite-or-refuse\"]\n"
        )
    );
    second.close().await;
    drop(second);
    let (log, _) = Lines::new();
    let daemon_store = overlord_core::state::StateDir::resolve(&fake.env)
        .unwrap()
        .session_host_store();
    let kept = &read_store(&daemon_store, &log)[SESSION].spec.config;
    assert!(
        kept.len() == 1 && kept[0].contains("config-access-"),
        "the store keeps the rebuilt overlay: {kept:?}"
    );

    crate::store::stored::store_value(&db, "/test", "sessions.mcp.worker", "", T0).unwrap();
    let third = boot_daemon().await;
    let resumed = until_ready(third.rpc.as_ref(), SESSION).await;
    assert_eq!(
        access_overlay(&resumed.argv).as_deref(),
        Some("skills:\n  ignoredSkills: [\"research\",\"cite-or-refuse\"]\n"),
        "every server: the default skill denials alone"
    );
    third.close().await;
}

#[tokio::test]
async fn fresh_session_is_refused_with_no_new_session_sent_when_unsettled_or_with_no_child() {
    let fake = Fake::new().with("FAKE_AGENT_SETTLED", "false");
    let clock = FakeClock::new(T0);
    let (host, _) = boot(&fake, &clock).await;
    host.rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    host.rpc.start(&spec(&fake)).await.unwrap();
    let e = host.rpc.fresh_session(SESSION).await.unwrap_err();
    assert_eq!(e.message(), format!("rpc {SESSION}: mid-turn"));
    let e = host.rpc.fresh_session("NobodyAgent").await.unwrap_err();
    assert_eq!(e.message(), "rpc NobodyAgent is not running");
    // The child answers in order: a status after the refusal is a round trip past anything the refusal sent.
    assert_eq!(
        host.rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .session
            .as_deref(),
        Some(fake.session_text().as_str())
    );
    assert!(
        !recorded(&fake).iter().any(|e| e["type"] == "new_session"),
        "{:?}",
        recorded(&fake)
    );
    host.close().await;
}

#[tokio::test]
async fn a_veto_keeps_the_session() {
    let fake = Fake::new().with("FAKE_AGENT_VETO_NEW", "1");
    let clock = FakeClock::new(T0);
    let (host, _) = boot(&fake, &clock).await;
    host.rpc
        .home(SESSION, &fake.root().to_string_lossy(), "hosted agent")
        .await
        .unwrap();
    host.rpc.start(&spec(&fake)).await.unwrap();
    let e = host.rpc.fresh_session(SESSION).await.unwrap_err();
    assert_eq!(
        e.message(),
        format!("rpc {SESSION}: the session refused the switch, a turn started")
    );
    assert_eq!(
        host.rpc
            .status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .session
            .as_deref(),
        Some(fake.session_text().as_str())
    );
    host.close().await;
}

/// "the kept spec": the store keeps `spec.env` on disk (0600, in overlordd's state dir), so it holds the session's own
/// overlordd token and no other secret: a token added from overlordd's own environment must fail here first.
#[test]
fn the_kept_spec_carries_the_sessions_names_and_its_token_never_another_secret() {
    let env = overlord_core::Env::empty().with("GITHUB_TOKEN", "secret");
    let kept = crate::bind::session_env(
        SESSION,
        Some(crate::profile::Profile::Worker),
        false,
        "/test",
        &env,
        "ovl_a_t",
    );
    assert_eq!(
        kept.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "OVERLORD_KEY",
            "OVERLORD_PROFILE",
            "OVERLORD_SESSION",
            "OVERLORD_TOKEN",
            "OVERLORD_URL"
        ]
    );
}

#[test]
fn a_version_2_store_names_the_main_sessions_profile_lead_and_leaves_the_others() {
    let fake = Fake::new();
    let entry = |profile: &str| {
        let mut spec = spec(&fake);
        spec.env
            .insert("OVERLORD_PROFILE".to_owned(), profile.to_owned());
        json!({ "label": "home", "pid": null, "session": null, "spec": serde_json::to_value(spec).unwrap() })
    };
    std::fs::write(
        store(&fake),
        json!({ "sessions": { "Ada": entry("soul"), "Bo": entry("worker") }, "version": 2 })
            .to_string(),
    )
    .unwrap();
    let kept = stored(&fake);
    assert_eq!(kept["Ada"].spec.env["OVERLORD_PROFILE"], "lead");
    assert_eq!(kept["Bo"].spec.env["OVERLORD_PROFILE"], "worker");
}
