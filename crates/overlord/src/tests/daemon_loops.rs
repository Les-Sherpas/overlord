//! The daemon's loops on a `FakeClock` (plan layer 11, Task 6): TS's `restoreLoop` (`BootLoop`), `seedNewWorkspaces`
//! and `runStartupSchedules` (the TS seed test's `seedNewWorkspaces` case), the job queue's `agentLoop` (`Consumer`),
//! the cron scheduler's `start`/`listen` (`CronTick`, `CronListener`), and the composition root's job tables. Nothing sleeps on the real clock: a loop's wait is the fake clock's, advanced by the
//! test once the loop sleeps on it.
//!
//! TS had no test of `restoreLoop` or the loops' waits beyond its seed test; these are new. Not covered here: the log
//! lines (stderr; `tests/it/daemon.rs` reads the daemon's), `Parts.loops` (no layer adds one yet).

use crate::tests::notice_support::{Told, head};

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::stored::POOL_SIZE;
use crate::cron::index::{CronRowInput, add};
use crate::cron::scheduler::{CronScheduler, FireDeps};
use crate::cron::seed::CronSeed;
use crate::daemon::boot::{
    BootLoop, BootPasses, JobsPass, NewWorkspaceSeeds, OpenSwarm, PASS_ORDER, Pass, PassName,
    RESTORE_RETRY, Restore, RestoreOutcome, SNAPSHOT_SECONDS, ScheduleSlot, Startup,
};
use crate::daemon::compose::{Runtime, early, parts};
use crate::daemon::events::DaemonEvents;
use crate::daemon::events::{DaemonEvent, EVENTS_POLL_SECONDS, drain, in_round, publish};
use crate::daemon::loops::{Consumer, CronListener, CronTick, EventsLoop, consumer_name};
use crate::daemon::{Daemon, Loop};
use crate::jobs::queue::ClaimFilter;
use crate::jobs::{JobDeps, JobTables, handler};
use crate::reviewer::pool::ReviewersPass;
use crate::reviewer::requests::{
    Ask as ReviewAsk, MergeAsk, RequestState, open_requests, request_merge,
};
use crate::rpc::BoxFuture;
use crate::rpc::fake::FakeHost;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::hooks::NoHooks;
use crate::tests::slot_support::{ReadySlot, ready_slot};
use overlord_core::{Clock, Env, Error, FakeClock};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Map, json};
use tokio::sync::oneshot;

const T0: f64 = 1_800_000_000.0;
const KEY: &str = "/test/loops";

/// Let the spawned tasks run until `ready` holds (a current-thread runtime: yielding is what moves them).
async fn until(ready: impl Fn() -> bool) {
    for _ in 0..20_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never ready");
}

/// Let every ready task run to its next wait.
async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

/// A daemon over `loops` on `clock`, running until the returned sender fires.
fn run(
    clock: &FakeClock,
    loops: Vec<Box<dyn Loop>>,
) -> (
    oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), Error>>,
) {
    let mut daemon = Daemon::new(Arc::new(clock.clone()));
    for each in loops {
        daemon.add_loop(each);
    }
    let (shutdown, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(daemon.run(None, axum::Router::new(), async {
        let _ = stopped.await;
    }));
    (shutdown, running)
}

fn shared(db: Db) -> Arc<Mutex<Db>> {
    Arc::new(Mutex::new(db))
}

fn lock(db: &Arc<Mutex<Db>>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap()
}

fn workspace(db: &Db, key: &str) {
    init_workspace(
        db,
        key,
        "Lead",
        T0,
        &WorkspaceFields {
            home: Some("w"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
}

/// The runtime's session host: nothing listens.
fn rpc() -> Arc<dyn crate::rpc::Backend> {
    Arc::new(FakeHost::down())
}

fn job_deps(db: &Arc<Mutex<Db>>, env: &Env, clock: &FakeClock) -> JobDeps {
    let clock: Arc<dyn Clock> = Arc::new(clock.clone());
    JobDeps {
        db: Arc::clone(db),
        notify: Arc::new(crate::notice::RecordingNotify::default()),
        env: env.clone(),
        clock,
        rpc: Arc::new(FakeHost::down()),
    }
}

// ── (a) the cron loops and a consumer ───────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_cron_row_fires_each_minute_its_job_runs_and_its_result_is_recorded() {
    let world = World::new();
    // One second into a minute: a trigger fires at a time at or after `now`, so a clock on the minute fires at once.
    let clock = FakeClock::new(T0 + 1.0);
    let db = shared(testdb());
    workspace(&lock(&db), KEY);
    add(
        &lock(&db),
        KEY,
        &CronRowInput {
            name: "backup-run",
            schedule: "* * * * *",
            action: "backup.run",
            args: &json!({}),
        },
        T0 + 1.0,
    )
    .unwrap();
    let scheduler = CronScheduler::new(
        Arc::clone(&db),
        FireDeps {
            clock: Arc::new(clock.clone()),
        },
    );
    crate::cron::scheduler::reconcile(&lock(&db), &scheduler, T0 + 1.0).unwrap();
    assert_eq!(scheduler.job_ids(), [format!("{KEY}#backup-run")]);

    let ran = Arc::new(AtomicUsize::new(0));
    let tables = JobTables::unchecked(vec![(
        "backup.run",
        handler({
            let ran = Arc::clone(&ran);
            move |_payload, _deps| {
                let ran = Arc::clone(&ran);
                async move {
                    ran.fetch_add(1, Ordering::SeqCst);
                    Ok(json!({"summary": "synced"}))
                }
            }
        }),
    )]);
    let consumer = Consumer::new(
        "host-0".to_owned(),
        job_deps(&db, &world.env, &clock),
        Arc::new(tables),
        ClaimFilter::default(),
    );
    let (shutdown, running) = run(
        &clock,
        vec![
            Box::new(CronTick::new(scheduler.clone(), Arc::new(clock.clone()))),
            Box::new(CronListener::new(
                Arc::clone(&db),
                scheduler.clone(),
                Arc::new(clock.clone()),
            )),
            Box::new(consumer),
        ],
    );
    let last_result = || -> Option<String> {
        lock(&db)
            .conn()
            .query_row(
                "SELECT last_result FROM crons WHERE workspace=? AND name='backup-run'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap()
    };
    // 58 s later nothing is due; the minute's end fires the row once, the consumer takes the job and records its
    // result.
    for _ in 0..58 {
        settle().await;
        clock.advance(Duration::from_secs(1));
    }
    settle().await;
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    clock.advance(Duration::from_secs(1));
    for _ in 0..8 {
        settle().await;
        clock.advance(Duration::from_millis(250));
    }
    settle().await;
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert_eq!(last_result().as_deref(), Some("synced"));
    let (queued, status): (i64, String) = {
        let db = lock(&db);
        (
            db.conn()
                .query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0))
                .unwrap(),
            db.conn()
                .query_row(
                    "SELECT last_status FROM crons WHERE name='backup-run'",
                    [],
                    |r| r.get(0),
                )
                .unwrap(),
        )
    };
    assert_eq!(queued, 0, "the job is done and gone");
    assert!(status.starts_with("queued "), "{status}");

    // A row added through the verb is the listener's within a second.
    add(
        &lock(&db),
        KEY,
        &CronRowInput {
            name: "late",
            schedule: "0 3 * * *",
            action: "backup.run",
            args: &json!({}),
        },
        clock.now(),
    )
    .unwrap();
    assert_eq!(scheduler.job_ids().len(), 1);
    clock.advance(Duration::from_secs(1));
    until(|| scheduler.job_ids().len() == 2).await;
    shutdown.send(()).unwrap();
    settle().await;
    clock.advance(Duration::from_secs(5));
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn the_listener_reconciles_every_five_minutes_on_the_monotonic_clock() {
    let clock = FakeClock::new(T0);
    let db = shared(testdb());
    workspace(&lock(&db), KEY);
    let scheduler = CronScheduler::new(
        Arc::clone(&db),
        FireDeps {
            clock: Arc::new(clock.clone()),
        },
    );
    // A row written under the feed's nose (no change recorded): only a reconcile finds it.
    lock(&db)
        .conn()
        .execute(
            "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts)
             VALUES (?, 'silent', '0 3 * * *', 'backup.run', '{}', 1, ?, ?)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    let mut listener =
        CronListener::new(Arc::clone(&db), scheduler.clone(), Arc::new(clock.clone()));
    listener.pass().await;
    assert_eq!(scheduler.job_ids(), Vec::<String>::new());
    assert_eq!(listener.interval(), Duration::from_secs(1));
    clock.advance(Duration::from_secs(299));
    listener.pass().await;
    assert_eq!(scheduler.job_ids(), Vec::<String>::new());
    clock.advance(Duration::from_secs(1));
    listener.pass().await;
    assert_eq!(scheduler.job_ids(), [format!("{KEY}#silent")]);
}

// ── (b) the boot loop ───────────────────────────────────────────────────────────────────────────────────────────────

/// Records its name when run; fails the first `fail` times.
struct Record {
    name: PassName,
    seen: Arc<Mutex<Vec<PassName>>>,
    fail: usize,
}

impl Pass for Record {
    fn run<'a>(&'a mut self, _s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.seen.lock().unwrap().push(self.name);
            if self.fail > 0 {
                self.fail -= 1;
                return Err(Error::internal("the pass broke"));
            }
            Ok(())
        })
    }
}

/// Answers the queued outcomes in turn, counting its calls.
struct Script {
    answers: VecDeque<Result<RestoreOutcome, Error>>,
    calls: Arc<AtomicUsize>,
}

impl Restore for Script {
    fn restore<'a>(&'a mut self, _s: &'a Swarm) -> BoxFuture<'a, RestoreOutcome> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.answers
                .pop_front()
                .unwrap_or(Ok(RestoreOutcome::default()))
        })
    }
}

fn busy() -> RestoreOutcome {
    RestoreOutcome {
        busy: Some("the session host is not up".to_owned()),
        ..RestoreOutcome::default()
    }
}

fn open_swarm(world: &World, clock: &FakeClock) -> OpenSwarm {
    let (env, clock): (Env, Arc<dyn Clock>) = (world.env.clone(), Arc::new(clock.clone()));
    Arc::new(move || {
        Swarm::of(
            testdb(),
            &env,
            Arc::clone(&clock),
            Arc::new(FakeHost::down()),
        )
    })
}

fn recording(seen: &Arc<Mutex<Vec<PassName>>>, failing: &[(PassName, usize)]) -> BootPasses {
    let mut passes = BootPasses::new();
    for name in PASS_ORDER {
        let fail = failing
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(0, |(_, n)| *n);
        passes.set(
            name,
            Box::new(Record {
                name,
                seen: Arc::clone(seen),
                fail,
            }),
        );
    }
    passes
}

#[tokio::test]
async fn passes_run_only_once_restored_in_order_and_a_failing_pass_waits_the_retry() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let mut passes = recording(&seen, &[(PassName::Hung, 1)]);
    passes.set_restore(Box::new(Script {
        answers: VecDeque::from([Ok(busy())]),
        calls: Arc::clone(&calls),
    }));
    let boot = BootLoop::new(passes, open_swarm(&world, &clock), Arc::new(clock.clone()));
    assert_eq!(boot.name(), "restore");
    let (shutdown, running) = run(&clock, vec![Box::new(boot)]);
    let sleeping = || clock.sleepers() == 1;
    let count = |n: usize| seen.lock().unwrap().len() == n;

    // Busy: no pass, retried after RESTORE_RETRY.
    until(|| calls.load(Ordering::SeqCst) == 1 && sleeping()).await;
    assert!(count(0));
    clock.advance(Duration::from_secs(
        RESTORE_RETRY.as_secs().saturating_sub(1),
    ));
    settle().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    clock.advance(Duration::from_secs(1));
    // Restored on the second call: still no pass this round, the next is a SNAPSHOT_SECONDS away.
    until(|| calls.load(Ordering::SeqCst) == 2 && sleeping()).await;
    assert!(count(0));
    clock.advance(Duration::from_secs(
        SNAPSHOT_SECONDS.as_secs().saturating_sub(1),
    ));
    settle().await;
    assert!(count(0));
    clock.advance(Duration::from_secs(1));
    // The round stops at the pass that fails (`hung`), and waits RESTORE_RETRY.
    let through_hung = PASS_ORDER
        .iter()
        .position(|n| *n == PassName::Hung)
        .unwrap()
        + 1;
    until(|| count(through_hung) && sleeping()).await;
    assert_eq!(*seen.lock().unwrap(), PASS_ORDER[..through_hung]);
    clock.advance(Duration::from_secs(
        RESTORE_RETRY.as_secs().saturating_sub(1),
    ));
    settle().await;
    assert!(count(through_hung));
    clock.advance(Duration::from_secs(1));
    until(|| count(through_hung + PASS_ORDER.len()) && sleeping()).await;
    let seen_now = seen.lock().unwrap().clone();
    assert_eq!(seen_now[through_hung..], PASS_ORDER);
    assert_eq!(calls.load(Ordering::SeqCst), 2, "restored stays restored");
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_workspace_that_failed_to_restore_keeps_the_loop_restoring() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let mut passes = recording(&seen, &[]);
    passes.set_restore(Box::new(Script {
        answers: VecDeque::from([
            Ok(RestoreOutcome {
                seed: Some(json!({"agents": 1})),
                workspaces: vec![json!({"key": KEY, "failed": "the session host is down"})],
                ..RestoreOutcome::default()
            }),
            Err(Error::internal("the restore broke")),
            Ok(RestoreOutcome {
                workspaces: vec![json!({"key": KEY, "restored": ["Ann"]})],
                ..RestoreOutcome::default()
            }),
        ]),
        calls: Arc::clone(&calls),
    }));
    let mut boot = BootLoop::new(passes, open_swarm(&world, &clock), Arc::new(clock.clone()));
    // A failed workspace: restored stays false, so the next round restores again, after the snapshot wait.
    boot.pass().await;
    assert_eq!(boot.interval(), SNAPSHOT_SECONDS);
    // A restore that throws: retried after RESTORE_RETRY.
    boot.pass().await;
    assert_eq!(boot.interval(), RESTORE_RETRY);
    boot.pass().await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(boot.interval(), SNAPSHOT_SECONDS);
    assert_eq!(*seen.lock().unwrap(), Vec::<PassName>::new());
    boot.pass().await;
    assert_eq!(*seen.lock().unwrap(), PASS_ORDER);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_swarm_that_does_not_open_ends_the_round_and_waits_the_retry() {
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let open: OpenSwarm = Arc::new(|| Err(Error::internal("the db is locked")));
    let mut boot = BootLoop::new(recording(&seen, &[]), open, Arc::new(clock.clone()));
    boot.pass().await;
    assert_eq!(boot.interval(), RESTORE_RETRY);
    assert_eq!(*seen.lock().unwrap(), Vec::<PassName>::new());
    assert_eq!(clock.sleepers(), 0);
}

// ── (c) the jobs pass ───────────────────────────────────────────────────────────────────────────────────────────────

fn supervisor_seed() -> CronSeed {
    CronSeed {
        name: "supervisor-pass".to_owned(),
        schedule: "* * * * *".to_owned(),
        action: "supervisor.pass".to_owned(),
        args: Map::new(),
    }
}

fn cron_record(db: &Db, key: &str) -> Option<(String, bool, String)> {
    db.conn()
        .query_row(
            "SELECT action, enabled, schedule FROM crons WHERE workspace=? AND name='supervisor-pass'",
            [key],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? == 1, r.get(2)?)),
        )
        .ok()
}

/// A workspace recorded since the start gets its row, once; a stopped one gets nothing.
#[tokio::test]
async fn a_workspace_recorded_since_the_start_gets_its_pass_once() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let swarm = Swarm::of(
        testdb(),
        &world.env,
        Arc::new(clock.clone()),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    let stopped = "/test/stopped";
    for key in [KEY, stopped] {
        workspace(&swarm.db(), key);
    }
    swarm
        .db()
        .conn()
        .execute(
            "UPDATE workspaces SET stopped_ts=? WHERE key=?",
            rusqlite::params![T0, stopped],
        )
        .unwrap();
    let mut pass = JobsPass::new(NewWorkspaceSeeds(vec![supervisor_seed()]));
    pass.run(&swarm).await.unwrap();
    assert_eq!(
        cron_record(&swarm.db(), KEY),
        Some(("supervisor.pass".to_owned(), true, "* * * * *".to_owned()))
    );
    assert_eq!(cron_record(&swarm.db(), stopped), None);
}

#[tokio::test]
async fn a_row_that_is_there_stays_as_edited() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let swarm = Swarm::of(
        testdb(),
        &world.env,
        Arc::new(clock.clone()),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    workspace(&swarm.db(), KEY);
    let mut pass = JobsPass::new(NewWorkspaceSeeds(vec![supervisor_seed()]));
    pass.run(&swarm).await.unwrap();
    assert!(cron_record(&swarm.db(), KEY).is_some());
    swarm
        .db()
        .conn()
        .execute(
            "UPDATE crons SET enabled=0, schedule='5 * * * *' WHERE name='supervisor-pass'",
            [],
        )
        .unwrap();
    pass.run(&swarm).await.unwrap();
    assert_eq!(
        cron_record(&swarm.db(), KEY),
        Some(("supervisor.pass".to_owned(), false, "5 * * * *".to_owned()))
    );
}

#[tokio::test]
async fn with_no_seed_the_jobs_pass_does_nothing() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let swarm = Swarm::of(
        testdb(),
        &world.env,
        Arc::new(clock),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    workspace(&swarm.db(), KEY);
    let mut pass = JobsPass::new(NewWorkspaceSeeds::default());
    pass.run(&swarm).await.unwrap();
    let rows: i64 = swarm
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM crons", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

// ── the start's schedules ───────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn the_start_runs_its_filled_slots_in_order_each_on_its_own_db() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut startup = Startup::new();
    for (slot, label) in [
        (ScheduleSlot::Upgrade, "upgrade"),
        (ScheduleSlot::Supervisor, "supervisor"),
        (ScheduleSlot::Backup, "backup"),
    ] {
        let order = Arc::clone(&order);
        startup.set(
            slot,
            label,
            Box::new(move |db, _env, now| {
                let order = Arc::clone(&order);
                Box::pin(async move {
                    // Its own handle: nothing of a sibling's is on it.
                    let rows: i64 = db
                        .lock()
                        .unwrap()
                        .conn()
                        .query_row("SELECT COUNT(*) FROM crons", [], |r| r.get(0))
                        .unwrap();
                    assert_eq!(rows, 0);
                    assert!((now - T0).abs() < 1e-9);
                    order.lock().unwrap().push(label);
                    if label == "upgrade" {
                        return Err(Error::refused("no workspace"));
                    }
                    Ok(json!({"label": label}))
                })
            }),
        );
    }
    startup.run(&|| Ok(testdb()), &world.env, &clock).await;
    assert_eq!(*order.lock().unwrap(), ["backup", "supervisor", "upgrade"]);
}

#[tokio::test]
async fn the_composed_start_has_no_mcp_analytics_without_the_posthog_token() {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    workspace(
        &Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap(),
        KEY,
    );
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(T0));
    let early = early(&world.env, &clock).await;
    assert!(early.mcp_analytics.is_none());
    assert!(early.on_stop.is_empty(), "nothing to flush at the stop");
}

#[tokio::test]
async fn the_composed_start_adds_the_upgrade_and_artifacts_rows() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let path = overlord_db::path_in(&world.state_dir());
    std::fs::create_dir_all(world.state_dir()).unwrap();
    let open = || Db::open(&path, &world.env);
    workspace(&open().unwrap(), KEY);
    let clock_arc: Arc<dyn Clock> = Arc::new(clock.clone());
    early(&world.env, &clock_arc)
        .await
        .startup
        .run(&open, &world.env, &clock)
        .await;
    let db = open().unwrap();
    let upgrade: (String, String) = db
        .conn()
        .query_row(
            "SELECT workspace, action FROM crons WHERE name='upgrade-advise'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(upgrade, (KEY.to_owned(), "upgrade.advise".to_owned()));
    let artifacts: (String, String, String) = db
        .conn()
        .query_row(
            "SELECT workspace, action, schedule FROM crons WHERE name='artifacts-clean'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        artifacts,
        (
            KEY.to_owned(),
            "artifacts.clean".to_owned(),
            "17 4 * * *".to_owned()
        )
    );
}

// ── (d) a consumer and the daemon's stop ────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_consumer_ends_its_pass_when_the_daemon_stops_not_after_its_whole_block() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let db = shared(testdb());
    let consumer = Consumer::new(
        "host-0".to_owned(),
        job_deps(&db, &world.env, &clock),
        Arc::new(JobTables::unchecked(Vec::new())),
        ClaimFilter::default(),
    );
    assert_eq!(consumer.name(), "host-0");
    let (shutdown, running) = run(&clock, vec![Box::new(consumer)]);
    // The pass is blocked in its claim poll, on the clock.
    until(|| clock.sleepers() == 1).await;
    shutdown.send(()).unwrap();
    settle().await;
    assert!(!running.is_finished(), "the poll is still on its sleep");
    // One poll interval later it sees the stop and returns, 4.75 s before its block would have ended.
    clock.advance(Duration::from_millis(250));
    until(|| running.is_finished()).await;
    running.await.unwrap().unwrap();
    assert_eq!(clock.monotonic(), Duration::from_millis(250));
}

#[tokio::test]
async fn a_consumer_names_itself_for_its_host_and_waits_the_block_after_an_error() {
    assert_eq!(consumer_name("mac", 3), "mac-3");
    let world = World::new();
    let clock = FakeClock::new(T0);
    // A db whose jobs table is gone: every claim fails.
    let db = shared(testdb());
    lock(&db).conn().execute("DROP TABLE jobs", []).unwrap();
    let mut consumer = Consumer::new(
        "host-0".to_owned(),
        job_deps(&db, &world.env, &clock),
        Arc::new(JobTables::unchecked(Vec::new())),
        ClaimFilter::default(),
    );
    consumer.pass().await;
    assert_eq!(consumer.interval(), crate::jobs::queue::BLOCK);
}

// ── (g) the composition root ────────────────────────────────────────────────────────────────────────────────────────

fn runtime(world: &World, clock: &FakeClock) -> Runtime {
    let clock_arc: Arc<dyn Clock> = Arc::new(clock.clone());
    Runtime {
        env: world.env.clone(),
        nodes: crate::node::link::Links::on_testdb(Arc::clone(&clock_arc)),
        clock: clock_arc,
        events: DaemonEvents::new(),
        rpc: rpc(),
        open_db: Arc::new(|| Ok(testdb())),
        open_swarm: open_swarm(world, clock),
        hooks: Arc::new(NoHooks),
    }
}

#[test]
fn layer_11_s_job_tables_pass_the_startup_check() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let composed = parts(&runtime(&world, &clock));
    let tables = JobTables::compose(composed.tables).unwrap();
    for kind in [
        "backup.run",
        "supervisor.pass",
        "upgrade.advise",
        "hindsight.retain",
        "memory.index",
        "artifacts.clean",
        "sweeper.pass",
    ] {
        assert!(tables.get(kind).is_some(), "{kind}");
    }
    // The processing queue's admission loop, the self-close loop, the watchers' loop and the Vigie outbox's sender.
    assert_eq!(composed.loops.len(), 4);
    assert!(composed.footprint_running.is_some());
    // The supervisor's and the sweeper's rows, which the `jobs` pass gives a workspace created since the start.
    assert_eq!(composed.seeds.0.len(), 2);
    assert_eq!(composed.seeds.0[0].name, "supervisor-pass");
    assert_eq!(composed.seeds.0[1].name, "sweeper-pass");
}

// ── the reviewers pass ──

/// `KEY` with one reviewer, Rex, in the pool's one slot, and Ann's PR 1 waiting for a review.
fn waiting_review(db: &Db) {
    workspace(db, KEY);
    add_worker(
        db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    store_value(db, KEY, POOL_SIZE, "1", T0).unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts) VALUES ('reviewer', ?, '1', 'Rex', 'pr1', ?, ?)",
            rusqlite::params![KEY, T0, T0 - 60.0],
        )
        .unwrap();
    tickets::add(
        db,
        KEY,
        &NewTicket {
            slug: "s1",
            title: "s1",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    ready_slot(
        db,
        KEY,
        &ReadySlot {
            repo: "o/r",
            base: "main",
            pr: 1,
            slug: "s1",
            session: "Ann",
            head: "h1",
        },
        T0,
    );
    request_merge(
        db,
        KEY,
        MergeAsk {
            slug: "s1",
            repo: "o/r",
            pr: 1,
            sha: "h1",
            author: Some("Ann"),
            pinned: None,
            delta_from: None,
        },
        &ReviewAsk {
            subject: "[s1] review".to_owned(),
            body: "review 1".to_owned(),
        },
        T0,
    )
    .unwrap();
}

#[tokio::test]
async fn the_reviewers_pass_carries_on_past_a_pool_it_cannot_keep_and_hands_the_waiting_review_out()
{
    let world = World::new();
    let clock = FakeClock::new(T0 + 10.0);
    let mut swarm = Swarm::of(
        testdb(),
        &world.env,
        Arc::new(clock.clone()),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    let told = Arc::new(Told::default());
    swarm.notify = told.clone();
    {
        let db = swarm.db();
        // Recorded first, and its pool no longer reads: a reviewer row whose slot is bytes.
        let broken = "/test/broken";
        workspace(&db, broken);
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts) VALUES ('reviewer', ?, X'01', 'Bad', 'p', ?, ?)",
                rusqlite::params![broken, T0, T0],
            )
            .unwrap();
        waiting_review(&db);
    }
    ReviewersPass::default().run(&swarm).await.unwrap();
    let open = open_requests(&swarm.db(), KEY).unwrap();
    assert_eq!(
        (open[0].state, open[0].reviewer.as_deref()),
        (RequestState::Assigned, Some("Rex"))
    );
    let sent = told.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "Rex");
    assert_eq!(head(&sent[0]), "[s1] review");
}

// ── (h) the event bus: what a producer published runs the passes that weigh it, before the round's own wait ─────────

/// A boot loop restored on its first round, over `passes`, with `events` wired: what an event-driven round runs.
async fn restored_boot(
    clock: &FakeClock,
    world: &World,
    passes: BootPasses,
    events: &Arc<DaemonEvents>,
) -> BootLoop {
    let mut boot = BootLoop::new(passes, open_swarm(world, clock), Arc::new(clock.clone()))
        .with_events(Arc::clone(events));
    // The first round restores (the default restore is instant); the next is a full one.
    boot.pass().await;
    assert_eq!(boot.interval(), SNAPSHOT_SECONDS);
    boot
}

/// Run `boot` and wait for its first full round to finish, then clear what it ran: the events under test are the
/// only thing the passes then see.
async fn started_clear(
    clock: &FakeClock,
    boot: BootLoop,
    seen: &Arc<Mutex<Vec<PassName>>>,
) -> (
    oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), Error>>,
) {
    let (shutdown, running) = run(clock, vec![Box::new(boot)]);
    until(|| *seen.lock().unwrap() == PASS_ORDER).await;
    seen.lock().unwrap().clear();
    (shutdown, running)
}

/// The event an event-driven round runs its passes without the clock moving: a published event wakes the loop, and
/// the round it runs touches only the passes that event named.
#[tokio::test]
async fn a_published_event_runs_the_passes_it_made_due_without_the_clock_moving() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = DaemonEvents::new();
    let boot = restored_boot(&clock, &world, recording(&seen, &[]), &events).await;
    let (shutdown, running) = started_clear(&clock, boot, &seen).await;
    let ran = |names: &[PassName]| *seen.lock().unwrap() == names;

    events.publish(DaemonEvent::SlotMoved);
    let slot_passes = [
        PassName::Prs,
        PassName::Reviewers,
        PassName::Orchestrator,
        PassName::Sweeper,
        PassName::Tickets,
    ];
    until(|| ran(&slot_passes)).await;
    // Nothing advanced the clock: the loop woke on the bus, not on its interval.
    assert_eq!(clock.monotonic(), Duration::ZERO);
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

/// The timer stays the backstop: a full round runs every pass whatever the events said, and the passes a partial
/// round ran are not run a second time by it.
#[tokio::test]
async fn the_full_round_still_runs_every_pass_after_a_partial_one() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = DaemonEvents::new();
    let boot = restored_boot(&clock, &world, recording(&seen, &[]), &events).await;
    let (shutdown, running) = started_clear(&clock, boot, &seen).await;

    events.publish(DaemonEvent::ToolResult);
    until(|| *seen.lock().unwrap() == [PassName::Hung]).await;
    // The partial round leaves the full one where it was: SNAPSHOT_SECONDS after the restore, not after the event.
    assert_eq!(clock.monotonic(), Duration::ZERO);

    seen.lock().unwrap().clear();
    clock.advance(SNAPSHOT_SECONDS);
    until(|| *seen.lock().unwrap() == PASS_ORDER).await;
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

/// A burst inside `PARTIAL_GAP` is one round, not one per event: what the gap is for.
#[tokio::test]
async fn a_burst_inside_the_gap_is_one_partial_round() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = DaemonEvents::new();
    let boot = restored_boot(&clock, &world, recording(&seen, &[]), &events).await;
    let (shutdown, running) = started_clear(&clock, boot, &seen).await;

    events.publish(DaemonEvent::ToolResult);
    until(|| *seen.lock().unwrap() == [PassName::Hung]).await;
    // A second event a moment later (no clock movement, so inside PARTIAL_GAP): kept due, not run yet.
    events.publish(DaemonEvent::ToolResult);
    settle().await;
    assert_eq!(*seen.lock().unwrap(), [PassName::Hung]);
    // Past the gap, the kept event runs its pass once.
    clock.advance(crate::daemon::boot::PARTIAL_GAP);
    until(|| seen.lock().unwrap().len() == 2).await;
    assert_eq!(*seen.lock().unwrap(), [PassName::Hung, PassName::Hung]);
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

/// A round's own writes publish nothing: without that, a pass that writes a fact it weighs re-schedules itself
/// forever, and the loop spins at `PARTIAL_GAP`.
#[tokio::test]
async fn a_publish_inside_a_round_is_dropped() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let db = testdb();
    // Outside a round, the row lands; inside one, nothing is written at all.
    publish(&db, DaemonEvent::TurnEnded);
    let drained = drain(&db).unwrap();
    assert_eq!(drained, vec![DaemonEvent::TurnEnded]);
    assert!(drain(&db).unwrap().is_empty(), "a drained row is gone");
    in_round(async {
        publish(&db, DaemonEvent::TurnEnded);
    })
    .await;
    assert_eq!(
        drain(&db).unwrap(),
        Vec::<DaemonEvent>::new(),
        "a round's own write must not reach the next round"
    );
    // The guard is scoped to the round: the next publish outside one lands again.
    publish(&db, DaemonEvent::Progress);
    assert_eq!(drain(&db).unwrap(), vec![DaemonEvent::Progress]);
    drop(clock);
    drop(world);
}

/// The cross-process half: a row a producer in another process appended is drained by the events loop and wakes the
/// passes exactly as an in-process publish does.
#[tokio::test]
async fn the_events_loop_drains_a_row_another_process_wrote_and_wakes_the_passes() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = DaemonEvents::new();
    let db = shared(testdb());
    let boot = restored_boot(&clock, &world, recording(&seen, &[]), &events).await;
    let scheduler = CronScheduler::new(
        Arc::clone(&db),
        FireDeps {
            clock: Arc::new(clock.clone()),
        },
    );
    let (shutdown, running) = run(
        &clock,
        vec![
            Box::new(boot),
            Box::new(EventsLoop::new(
                Arc::clone(&db),
                scheduler,
                Arc::clone(&events),
                Arc::new(clock.clone()),
            )),
        ],
    );
    until(|| *seen.lock().unwrap() == PASS_ORDER).await;
    seen.lock().unwrap().clear();

    // As a verb in a session's own process writes it, with no bus of its own. A db row wakes nothing in this process
    // (no `Notify` carries it): the loop's own poll is what finds it, so the clock moves one interval.
    publish(&lock(&db), DaemonEvent::ToolResult);
    clock.advance(Duration::from_secs(EVENTS_POLL_SECONDS));
    until(|| *seen.lock().unwrap() == [PassName::Hung]).await;
    // The passes ran on the poll alone: the boot loop never woke on the bus, and the event round touched one pass.
    assert_eq!(*seen.lock().unwrap(), [PassName::Hung]);
    // Drained once: the row is gone, so the next poll wakes nothing.
    assert_eq!(drain(&lock(&db)).unwrap(), Vec::<DaemonEvent>::new());
    assert_eq!(EVENTS_POLL_SECONDS, 1);
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

/// The full round is never starved by events: a bus that always has something due (a tool result every few seconds)
/// still lets every pass no event names run at `SNAPSHOT_SECONDS`.
#[tokio::test]
async fn a_bus_that_always_has_work_still_runs_the_full_round_on_time() {
    let world = World::new();
    let clock = FakeClock::new(T0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = DaemonEvents::new();
    let boot = restored_boot(&clock, &world, recording(&seen, &[]), &events).await;
    let (shutdown, running) = started_clear(&clock, boot, &seen).await;

    // `Snapshot` weighs no event: only the full round runs it.
    let gap = crate::daemon::boot::PARTIAL_GAP;
    let steps = SNAPSHOT_SECONDS.as_secs() / gap.as_secs() + 2;
    for _ in 0..steps {
        events.publish(DaemonEvent::ToolResult);
        settle().await;
        clock.advance(gap);
        settle().await;
    }
    until(|| seen.lock().unwrap().contains(&PassName::Snapshot)).await;
    assert!(
        seen.lock().unwrap().contains(&PassName::Hung),
        "the events still ran their pass between full rounds"
    );
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

/// A `* * * * *` supervisor row of `KEY`, loaded into a scheduler at `now`.
fn supervisor_row(clock: &FakeClock, now: f64) -> (Arc<Mutex<Db>>, CronScheduler) {
    let db = shared(testdb());
    workspace(&lock(&db), KEY);
    add(
        &lock(&db),
        KEY,
        &CronRowInput {
            name: "supervisor-pass",
            schedule: "* * * * *",
            action: "supervisor.pass",
            args: &json!({}),
        },
        now,
    )
    .unwrap();
    let scheduler = CronScheduler::new(
        Arc::clone(&db),
        FireDeps {
            clock: Arc::new(clock.clone()),
        },
    );
    crate::cron::scheduler::reconcile(&lock(&db), &scheduler, now).unwrap();
    (db, scheduler)
}

/// The jobs in the queue, queued or claimed.
fn queued_jobs(db: &Arc<Mutex<Db>>) -> i64 {
    lock(db)
        .conn()
        .query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0))
        .unwrap()
}

/// Two passes of one row never run at once: an event firing, a second event, or the row's own slot finds the last
/// job still in the queue and queues nothing. Once it is done, the slot fires again.
#[tokio::test]
async fn a_row_whose_job_is_still_queued_fires_no_second_job() {
    let clock = FakeClock::new(T0 + 1.0);
    let (db, scheduler) = supervisor_row(&clock, T0 + 1.0);

    assert_eq!(scheduler.fire_now("supervisor-pass").await, 1);
    assert_eq!(scheduler.fire_now("supervisor-pass").await, 0);
    scheduler.tick(T0 + 60.0).await;
    assert_eq!(queued_jobs(&db), 1, "the slot fired beside a queued job");

    // A consumer finished it: the row's next slot fires again.
    lock(&db).conn().execute("DELETE FROM jobs", []).unwrap();
    scheduler.tick(T0 + 120.0).await;
    assert_eq!(queued_jobs(&db), 1);
}

/// A burst of events fires a job pass once per `JOB_FIRE_GAP`, and the event inside the gap is held, not dropped.
#[tokio::test]
async fn the_events_loop_fires_a_job_at_most_once_per_gap() {
    let clock = FakeClock::new(T0 + 1.0);
    let (db, scheduler) = supervisor_row(&clock, T0 + 1.0);
    let events = DaemonEvents::new();
    let (shutdown, running) = run(
        &clock,
        vec![Box::new(EventsLoop::new(
            Arc::clone(&db),
            scheduler,
            Arc::clone(&events),
            Arc::new(clock.clone()),
        ))],
    );
    settle().await;
    events.publish(DaemonEvent::TurnEnded);
    until(|| queued_jobs(&db) == 1).await;
    // Done at once, so only the gap can hold the next firing back.
    lock(&db).conn().execute("DELETE FROM jobs", []).unwrap();

    events.publish(DaemonEvent::TurnEnded);
    settle().await;
    clock.advance(Duration::from_secs(EVENTS_POLL_SECONDS));
    settle().await;
    assert_eq!(queued_jobs(&db), 0, "a second firing inside the gap");

    clock.advance(crate::daemon::loops::JOB_FIRE_GAP);
    until(|| queued_jobs(&db) == 1).await;
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

/// An event that makes a job pass due fires its cron row now, without waiting for the row's next slot.
#[tokio::test]
async fn an_event_fires_the_supervisor_job_now_instead_of_at_its_next_minute() {
    let world = World::new();
    // One second into a minute: the row's own slot would fire at the minute's end.
    let clock = FakeClock::new(T0 + 1.0);
    let (db, scheduler) = supervisor_row(&clock, T0 + 1.0);
    let ran = Arc::new(AtomicUsize::new(0));
    let tables = JobTables::unchecked(vec![(
        "supervisor.pass",
        handler({
            let ran = Arc::clone(&ran);
            move |_payload, _deps| {
                let ran = Arc::clone(&ran);
                async move {
                    ran.fetch_add(1, Ordering::SeqCst);
                    Ok(json!({"summary": "supervised"}))
                }
            }
        }),
    )]);
    let events = DaemonEvents::new();
    let (shutdown, running) = run(
        &clock,
        vec![
            Box::new(EventsLoop::new(
                Arc::clone(&db),
                scheduler.clone(),
                Arc::clone(&events),
                Arc::new(clock.clone()),
            )),
            Box::new(Consumer::new(
                "host-0".to_owned(),
                job_deps(&db, &world.env, &clock),
                Arc::new(tables),
                ClaimFilter::default(),
            )),
        ],
    );
    settle().await;
    assert_eq!(
        ran.load(Ordering::SeqCst),
        0,
        "its own slot is a minute away"
    );

    // A turn ended: the supervisor's pass is due, and its row fires on the spot — no minute elapsed. The consumer's
    // own claim poll waits on the clock, so the job it queued is taken over the beats that follow.
    events.publish(DaemonEvent::TurnEnded);
    for _ in 0..8 {
        settle().await;
        clock.advance(Duration::from_millis(250));
    }
    settle().await;
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    // The row's own slot is left where it was: a firing at age zero does not do the age-based work the slot does.
    let next_run: f64 = lock(&db)
        .conn()
        .query_row(
            // Step 102 keys a fire time by its cron's `(workspace, name)`, not the old `job_id` text.
            "SELECT next_run FROM cron_schedule WHERE workspace=? AND name=?",
            [KEY, "supervisor-pass"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(next_run, T0 + 60.0);
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}
