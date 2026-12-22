//! The job queue (`crate::jobs`) and `store::job_state`: the TS job tests' `Queue` (all 11 cases) and `registry`
//! blocks, on a throwaway db file.
//!
//! TS registered test types (`t.ok`, `t.gate`) in its global `HANDLERS`; `enqueue` here takes declared actions only
//! (plan Decision 4), so the tests run declared actions (`backup.run` for `t.ok`, `upgrade.advise` for `t.gate`) on stub
//! handlers through `JobTables::unchecked`. `queueRetain`'s case runs on a `Hooks` stub where TS read the key.
//!
//! Left out: `registry`'s `runs the real backup handler, not a rejecting stub` (the backup table is layer 18's). Added: `JobTables::compose`'s checks, the stored error's type word (Decision 2),
//! `record_result` through a run, `store::job_state` and `cron_fire`.

use crate::tests::verb_support;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::cli::registry;
use crate::daemon::compose::job_tables as tables;
use crate::hindsight::handlers::queue_retain;
use crate::jobs::actions::JOB_ACTIONS;
use crate::jobs::poll::POLL_INTERVAL;
use crate::jobs::queue::{
    CLAIM_IDLE, ClaimFilter, DEAD_MAXLEN, MAX_DELIVERIES, Outcome, WorkOpts, dead, enqueue,
    release_claims, requeue, stats, work_once,
};
use crate::jobs::{JobDeps, JobHandler, JobPayload, JobTables, handler, payload_key};
use crate::rpc::fake::FakeHost;
use crate::store::job_state::{Fire, add_command, cron_fire, last_end, mark_end, require_job_fire};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::hooks::{Hooks, NoHooks};
use overlord_core::cli::Command;
use overlord_core::cli::argv::OptKind;
use overlord_core::compare::compare_strings;
use overlord_core::jobs::JobName;
use overlord_core::{Error, FakeClock};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, oneshot};

const T0: f64 = 1_800_000_000.0;
/// TS's `t.ok`.
const OK: &str = "backup.run";
/// TS's `t.gate`.
const GATE: &str = "upgrade.advise";

/// Hooks on for every key.
#[derive(Debug)]
struct OnHooks;

impl Hooks for OnHooks {
    fn hooks_enabled(&self, _key: &str) -> bool {
        true
    }
}

fn open(world: &World) -> Db {
    Db::open(&world.state_dir().join("overlord.db"), &world.env).unwrap()
}

fn id(text: &str) -> i64 {
    text.parse().unwrap()
}

fn payload(value: Value) -> JobPayload {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

/// The workspace a payload names is `String(p.key ?? "")`, for every domain's handler alike: a null key names none.
#[test]
fn a_payload_names_its_key_as_js_string_and_none_for_null() {
    assert_eq!(payload_key(&payload(json!({"key": "/k"}))), "/k");
    assert_eq!(payload_key(&payload(json!({"key": null}))), "");
    assert_eq!(payload_key(&payload(json!({}))), "");
    assert_eq!(payload_key(&payload(json!({"key": 7}))), "7");
}

/// `Queue`'s `beforeEach`: a db file, a `t.ok` handler that records its payloads and fails while `fail` is positive.
struct Suite {
    world: World,
    db: Arc<Mutex<Db>>,
    clock: FakeClock,
    calls: Arc<Mutex<Vec<JobPayload>>>,
    fail: Arc<AtomicUsize>,
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let db = Arc::new(Mutex::new(open(&world)));
        Suite {
            world,
            db,
            clock: FakeClock::new(T0),
            calls: Arc::default(),
            fail: Arc::default(),
        }
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap()
    }

    fn deps_on(&self, db: Arc<Mutex<Db>>) -> JobDeps {
        JobDeps {
            db,
            notify: Arc::new(crate::notice::RecordingNotify::default()),
            env: self.world.env.clone(),
            clock: Arc::new(self.clock.clone()),
            rpc: Arc::new(FakeHost::down()),
        }
    }

    fn deps(&self) -> JobDeps {
        self.deps_on(Arc::clone(&self.db))
    }

    fn ok(&self) -> JobHandler {
        let calls = Arc::clone(&self.calls);
        let fail = Arc::clone(&self.fail);
        handler(move |p: JobPayload, _deps: JobDeps| {
            calls.lock().unwrap().push(p);
            let failing = fail
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
            async move {
                if failing {
                    return Err(Error::internal("server down"));
                }
                Ok(json!("ok"))
            }
        })
    }

    fn tables(&self) -> JobTables {
        JobTables::unchecked(vec![(OK, self.ok())])
    }

    fn enqueue(&self, kind: &str, p: Value) -> String {
        enqueue(&self.db(), kind, &payload(p), self.clock.now_secs()).unwrap()
    }

    fn calls(&self) -> Vec<JobPayload> {
        self.calls.lock().unwrap().clone()
    }

    fn stats(&self) -> Value {
        stats(&self.db()).unwrap()
    }

    /// `work()`: no wait, claims idle at once.
    async fn work(&self, tables: &JobTables) -> BTreeMap<i64, Outcome> {
        let opts = WorkOpts {
            block: None,
            claim_idle: Duration::ZERO,
            filter: ClaimFilter::default(),
        };
        work_once(&self.deps(), tables, "c1", &opts, &|| false)
            .await
            .unwrap()
    }

    fn count(&self, sql: &str) -> i64 {
        self.db().conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

trait NowSecs {
    fn now_secs(&self) -> f64;
}

impl NowSecs for FakeClock {
    fn now_secs(&self) -> f64 {
        overlord_core::Clock::now(self)
    }
}

fn outcomes(pairs: &[(&str, Outcome)]) -> BTreeMap<i64, Outcome> {
    pairs.iter().map(|(k, o)| (id(k), *o)).collect()
}

#[tokio::test]
async fn a_gate_consumer_takes_one_job_of_its_type_per_claim_the_general_ones_never_take_it() {
    let s = Suite::new();
    let held: Arc<Mutex<Vec<oneshot::Sender<()>>>> = Arc::default();
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let both = Arc::new(Notify::new());
    let gate = {
        let (held, ran, both) = (Arc::clone(&held), Arc::clone(&ran), Arc::clone(&both));
        handler(move |p: JobPayload, _deps: JobDeps| {
            ran.lock().unwrap().push(format!("gate {}", p["n"]));
            let (release, released) = oneshot::channel();
            let mut waiting = held.lock().unwrap();
            waiting.push(release);
            if waiting.len() == 2 {
                both.notify_one();
            }
            async move {
                let _ = released.await;
                Ok(json!("green"))
            }
        })
    };
    let tables = JobTables::unchecked(vec![(OK, s.ok()), (GATE, gate)]);
    s.enqueue(GATE, json!({ "n": 1 }));
    s.enqueue(GATE, json!({ "n": 2 }));
    s.enqueue(OK, json!({ "n": 3 }));
    let gate_opts = WorkOpts {
        block: None,
        claim_idle: Duration::from_secs(60),
        filter: ClaimFilter {
            only: Some(vec![GATE.to_owned()]),
            except: None,
            batch: Some(1),
        },
    };
    let deps = s.deps();
    // The first gate consumer holds job 1; a second one takes job 2 meanwhile, never the same row.
    let first = work_once(&deps, &tables, "g0", &gate_opts, &|| false);
    let second = work_once(&deps, &tables, "g1", &gate_opts, &|| false);
    let general = async {
        both.notified().await;
        assert_eq!(*ran.lock().unwrap(), ["gate 1", "gate 2"]);
        let opts = WorkOpts {
            block: None,
            claim_idle: CLAIM_IDLE,
            filter: ClaimFilter {
                only: None,
                except: Some(vec![GATE.to_owned()]),
                batch: None,
            },
        };
        let out = work_once(&deps, &tables, "c0", &opts, &|| false)
            .await
            .unwrap();
        assert_eq!(out, outcomes(&[("3", Outcome::Done)]));
        assert_eq!(s.calls(), [payload(json!({ "job": "3", "n": 3 }))]);
        for release in held.lock().unwrap().drain(..) {
            release.send(()).unwrap();
        }
    };
    let (first, second, ()) = tokio::join!(first, second, general);
    let mut both_out = first.unwrap();
    both_out.extend(second.unwrap());
    assert_eq!(
        both_out,
        outcomes(&[("1", Outcome::Done), ("2", Outcome::Done)])
    );
}

#[tokio::test]
async fn done_job_is_deleted() {
    let s = Suite::new();
    let jid = s.enqueue(OK, json!({ "key": "/k", "n": 1 }));
    assert_eq!(
        s.work(&s.tables()).await,
        outcomes(&[(&jid, Outcome::Done)])
    );
    assert_eq!(
        s.calls(),
        [payload(json!({ "job": jid, "key": "/k", "n": 1 }))]
    );
    assert_eq!(
        s.stats(),
        json!({ "dead": 0, "errors": {}, "pending": 0, "queued": 0 })
    );
}

#[tokio::test]
async fn failed_job_stays_pending_with_its_error_and_is_retried_until_it_succeeds() {
    let s = Suite::new();
    let tables = s.tables();
    s.fail.store(2, Ordering::SeqCst);
    let jid = s.enqueue(OK, json!({}));
    assert_eq!(s.work(&tables).await, outcomes(&[(&jid, Outcome::Failed)]));
    assert_eq!(
        s.stats(),
        json!({ "dead": 0, "errors": { jid.clone(): "Error: server down" }, "pending": 1, "queued": 1 })
    );
    assert_eq!(s.work(&tables).await, outcomes(&[(&jid, Outcome::Failed)]));
    assert_eq!(s.work(&tables).await, outcomes(&[(&jid, Outcome::Done)]));
    assert_eq!(s.calls().len(), 3);
    assert_eq!(
        s.stats(),
        json!({ "dead": 0, "errors": {}, "pending": 0, "queued": 0 })
    );
}

#[tokio::test]
async fn a_failed_job_is_not_taken_again_before_it_has_been_idle_the_claim_time() {
    let s = Suite::new();
    let tables = s.tables();
    s.fail.store(1, Ordering::SeqCst);
    let jid = s.enqueue(OK, json!({}));
    assert_eq!(s.work(&tables).await, outcomes(&[(&jid, Outcome::Failed)]));
    let opts = WorkOpts {
        block: None,
        claim_idle: Duration::from_secs(60),
        filter: ClaimFilter::default(),
    };
    let out = work_once(&s.deps(), &tables, "c2", &opts, &|| false)
        .await
        .unwrap();
    assert_eq!(out, BTreeMap::new());
    assert_eq!(s.calls().len(), 1);
}

#[tokio::test]
async fn a_job_still_running_past_the_claim_idle_is_never_taken_by_another_consumer() {
    let s = Suite::new();
    let started = Arc::new(AtomicUsize::new(0));
    let release = Arc::new(Notify::new());
    let slow = {
        let (started, release) = (Arc::clone(&started), Arc::clone(&release));
        handler(move |_p: JobPayload, _deps: JobDeps| {
            let first = started.fetch_add(1, Ordering::SeqCst) == 0;
            let release = Arc::clone(&release);
            async move {
                if first {
                    release.notified().await;
                }
                Ok(json!("ok"))
            }
        })
    };
    let tables = Arc::new(JobTables::unchecked(vec![(OK, slow)]));
    let jid = s.enqueue(OK, json!({}));
    let opts = WorkOpts {
        block: None,
        claim_idle: CLAIM_IDLE,
        filter: ClaimFilter::default(),
    };
    let a = tokio::spawn({
        let (deps, tables, opts) = (s.deps(), Arc::clone(&tables), opts.clone());
        async move {
            work_once(&deps, &tables, "a", &opts, &|| false)
                .await
                .unwrap()
        }
    });
    while started.load(Ordering::SeqCst) == 0 {
        tokio::task::yield_now().await;
    }
    s.clock.advance(CLAIM_IDLE + Duration::from_secs(1));
    // Consumer a's beat lands: its claim is renewed, and it sleeps on the next one.
    for _ in 0..1000 {
        if s.clock.sleepers() > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let b = work_once(&s.deps(), &tables, "b", &opts, &|| false)
        .await
        .unwrap();
    assert_eq!(b, BTreeMap::new());
    assert_eq!(started.load(Ordering::SeqCst), 1);
    release.notify_one();
    assert_eq!(a.await.unwrap(), outcomes(&[(&jid, Outcome::Done)]));
}

#[tokio::test]
async fn a_consumer_whose_claim_was_taken_stops_its_handler_and_never_writes_the_row() {
    let s = Suite::new();
    let started = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicUsize::new(0));
    let slow = {
        let (started, finished) = (Arc::clone(&started), Arc::clone(&finished));
        handler(move |_p: JobPayload, _deps: JobDeps| {
            let (started, finished) = (Arc::clone(&started), Arc::clone(&finished));
            async move {
                started.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<()>().await;
                finished.fetch_add(1, Ordering::SeqCst);
                Ok(json!("ok"))
            }
        })
    };
    let tables = Arc::new(JobTables::unchecked(vec![(OK, slow)]));
    s.enqueue(OK, json!({}));
    let opts = WorkOpts {
        block: None,
        claim_idle: CLAIM_IDLE,
        filter: ClaimFilter::default(),
    };
    let a = tokio::spawn({
        let (deps, tables) = (s.deps(), Arc::clone(&tables));
        async move {
            work_once(&deps, &tables, "a", &opts, &|| false)
                .await
                .unwrap()
        }
    });
    while started.load(Ordering::SeqCst) == 0 {
        tokio::task::yield_now().await;
    }
    s.db()
        .conn()
        .execute("UPDATE jobs SET claimed_by='other-0'", [])
        .unwrap();
    s.clock.advance(CLAIM_IDLE);
    let ended = tokio::time::timeout(Duration::from_secs(10), a)
        .await
        .expect("the consumer that lost its claim stops")
        .unwrap();
    assert_eq!(ended, BTreeMap::new());
    assert_eq!(finished.load(Ordering::SeqCst), 0);
    assert_eq!(
        s.count("SELECT COUNT(*) FROM jobs WHERE claimed_by='other-0' AND error IS NULL"),
        1
    );
}

#[tokio::test]
async fn a_late_handler_cannot_complete_a_new_delivery_with_the_same_consumer_name() {
    for succeeds in [true, false] {
        let s = Suite::new();
        let entered = Arc::new(Notify::new());
        let finish = Arc::new(Notify::new());
        let delayed = {
            let (entered, finish) = (Arc::clone(&entered), Arc::clone(&finish));
            handler(move |_, _| {
                let (entered, finish) = (Arc::clone(&entered), Arc::clone(&finish));
                async move {
                    entered.notify_one();
                    finish.notified().await;
                    if succeeds {
                        Ok(json!("done"))
                    } else {
                        Err(Error::internal("old delivery failed"))
                    }
                }
            })
        };
        let tables = JobTables::unchecked(vec![(OK, delayed)]);
        s.enqueue(OK, json!({}));
        let runner = async { s.work(&tables).await };
        let reclaim = async {
            entered.notified().await;
            s.db()
                .conn()
                .execute(
                    "UPDATE jobs SET deliveries=2, error='replacement' WHERE claimed_by='c1'",
                    [],
                )
                .unwrap();
            finish.notify_one();
        };
        let (out, ()) = tokio::join!(runner, reclaim);
        assert!(out.is_empty());
        assert_eq!(
            s.count("SELECT COUNT(*) FROM jobs WHERE deliveries=2 AND error='replacement'"),
            1
        );
    }
}

#[tokio::test]
async fn an_old_batch_cannot_bury_a_delivery_reclaimed_while_it_waited() {
    let s = Suite::new();
    let entered = Arc::new(Notify::new());
    let finish = Arc::new(Notify::new());
    let delayed = {
        let (entered, finish) = (Arc::clone(&entered), Arc::clone(&finish));
        handler(move |_, _| {
            let (entered, finish) = (Arc::clone(&entered), Arc::clone(&finish));
            async move {
                entered.notify_one();
                finish.notified().await;
                Ok(json!("done"))
            }
        })
    };
    let tables = JobTables::unchecked(vec![(OK, delayed)]);
    let first = s.enqueue(OK, json!({}));
    let second = s.enqueue(OK, json!({}));
    s.db()
        .conn()
        .execute(
            "UPDATE jobs SET claimed_ts=0, deliveries=CASE WHEN id=? THEN ? ELSE 1 END",
            rusqlite::params![second, MAX_DELIVERIES],
        )
        .unwrap();
    let runner = async { s.work(&tables).await };
    let reclaim = async {
        entered.notified().await;
        s.db()
            .conn()
            .execute(
                "UPDATE jobs SET claimed_by='other', deliveries=deliveries+1 WHERE id=?",
                [second],
            )
            .unwrap();
        finish.notify_one();
    };
    let (out, ()) = tokio::join!(runner, reclaim);
    assert_eq!(out, outcomes(&[(&first, Outcome::Done)]));
    assert_eq!(
        s.count("SELECT COUNT(*) FROM jobs WHERE claimed_by='other'"),
        1
    );
    assert_eq!(dead(&s.db(), 1).unwrap(), Vec::<Value>::new());
}

#[tokio::test]
async fn out_of_deliveries_goes_dead_and_requeues() {
    let s = Suite::new();
    let tables = s.tables();
    s.fail.store(99, Ordering::SeqCst);
    let jid = s.enqueue(OK, json!({ "n": 7 }));
    let mut out = BTreeMap::new();
    for _ in 0..=MAX_DELIVERIES {
        out = s.work(&tables).await;
    }
    assert_eq!(out, outcomes(&[(&jid, Outcome::Dead)]));
    assert_eq!(s.calls().len(), usize::try_from(MAX_DELIVERIES).unwrap());
    let entries = dead(&s.db(), 10).unwrap();
    let entry = &entries[0];
    let parsed: Value = serde_json::from_str(entry["payload"].as_str().unwrap()).unwrap();
    assert_eq!(
        (entry["type"].clone(), parsed, entry["job_id"].clone()),
        (json!(OK), json!({ "n": 7 }), json!(jid))
    );
    assert!(entry["error"].as_str().unwrap().contains("server down"));
    s.fail.store(0, Ordering::SeqCst);
    let dead_id = entry["id"].as_str().unwrap().to_owned();
    let requeued = requeue(&s.db(), &dead_id, T0).unwrap();
    assert_eq!(requeued["requeued"], json!(dead_id));
    let new_id = requeued["id"].as_str().unwrap().to_owned();
    assert_eq!(s.work(&tables).await, outcomes(&[(&new_id, Outcome::Done)]));
    assert_eq!(dead(&s.db(), 10).unwrap(), Vec::<Value>::new());
    assert_eq!(
        requeue(&s.db(), &dead_id, T0).unwrap_err(),
        Error::refused(format!("no dead job {dead_id}"))
    );
}

#[tokio::test]
async fn requeue_reads_the_dead_id_as_js_number_does() {
    let s = Suite::new();
    let tables = s.tables();
    s.fail.store(99, Ordering::SeqCst);
    s.enqueue(OK, json!({ "n": 7 }));
    for _ in 0..=MAX_DELIVERIES {
        s.work(&tables).await;
    }
    s.fail.store(0, Ordering::SeqCst);
    // JS `Number("0x80000000")` is 2147483648: an integer past `i32`, still an id.
    s.db()
        .conn()
        .execute("UPDATE jobs_dead SET id=2147483648", [])
        .unwrap();
    let requeued = requeue(&s.db(), " 0x80000000 ", T0).unwrap();
    assert_eq!(requeued["requeued"], json!(" 0x80000000 "));
    assert_eq!(dead(&s.db(), 10).unwrap(), Vec::<Value>::new());
}

#[tokio::test]
async fn unknown_type_refused_at_enqueue_and_buried_at_read() {
    let s = Suite::new();
    assert!(
        enqueue(&s.db(), "nope", &Map::new(), T0)
            .unwrap_err()
            .is_refusal()
    );
    s.db()
        .conn()
        .execute(
            "INSERT INTO jobs (type, payload, enqueued) VALUES ('gone', '{}', 0)",
            [],
        )
        .unwrap();
    let jid = s.count("SELECT MAX(id) FROM jobs").to_string();
    assert_eq!(
        s.work(&s.tables()).await,
        outcomes(&[(&jid, Outcome::Dead)])
    );
    let entries = dead(&s.db(), 1).unwrap();
    assert_eq!(entries[0]["error"], json!("no handler for type 'gone'"));
}

#[tokio::test]
async fn two_consumers_never_claim_the_same_job() {
    let s = Suite::new();
    for i in 0..25 {
        s.enqueue(OK, json!({ "i": i }));
    }
    let tables = s.tables();
    let other = s.deps_on(Arc::new(Mutex::new(open(&s.world))));
    let deps = s.deps();
    let opts = WorkOpts {
        block: None,
        ..WorkOpts::default()
    };
    let (a, b, c) = tokio::join!(
        work_once(&deps, &tables, "a", &opts, &|| false),
        work_once(&other, &tables, "b", &opts, &|| false),
        work_once(&deps, &tables, "a", &opts, &|| false),
    );
    let ids: Vec<i64> = [a.unwrap(), b.unwrap(), c.unwrap()]
        .iter()
        .flat_map(|o| o.keys().copied().collect::<Vec<_>>())
        .collect();
    let unique: std::collections::BTreeSet<i64> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len());
    assert_eq!(ids.len(), 25);
}

/// A restart releases this host's prior consumer indices even when the new boot starts fewer consumers.
/// A host whose name extends ours keeps its claims, including names with `-gate` in them.
#[tokio::test]
async fn a_restart_releases_its_previous_runs_claims_and_never_another_consumers() {
    let s = Suite::new();
    for i in 1..=6 {
        s.enqueue(OK, json!({ "n": i }));
    }
    let claim = |id: i64, by: &str, deliveries: i64| {
        s.db()
            .conn()
            .execute(
                "UPDATE jobs SET claimed_by=?, claimed_ts=?, deliveries=? WHERE id=?",
                rusqlite::params![by, T0, deliveries, id],
            )
            .unwrap();
    };
    claim(1, "mac-12", 1);
    claim(2, "mac-build-0", 1);
    claim(3, "other-0", 1);
    claim(4, "mac-1", MAX_DELIVERIES);
    claim(6, "mac-gate-3", 1);
    let released = release_claims(&s.db(), "mac").unwrap();
    assert_eq!(released.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 4]);
    assert!(released.iter().all(|r| r.kind == OK));
    s.clock.advance(Duration::from_secs(1));
    let opts = WorkOpts {
        block: None,
        ..WorkOpts::default()
    };
    let out = work_once(&s.deps(), &s.tables(), "mac-0", &opts, &|| false)
        .await
        .unwrap();
    assert_eq!(
        out,
        outcomes(&[
            ("1", Outcome::Done),
            ("4", Outcome::Dead),
            ("5", Outcome::Done),
        ])
    );
    assert_eq!(
        s.count(
            "SELECT COUNT(*) FROM jobs WHERE claimed_by IN ('mac-build-0', 'other-0', 'mac-gate-3')"
        ),
        3
    );
    // Released once: a second boot finds nothing of its own left.
    assert_eq!(release_claims(&s.db(), "mac").unwrap(), []);
    let released = release_claims(&s.db(), "mac-build").unwrap();
    assert_eq!(released.iter().map(|r| r.id).collect::<Vec<_>>(), [2]);
}

#[tokio::test]
async fn a_blocking_read_returns_once_a_job_lands_from_another_connection() {
    let s = Suite::new();
    let tables = s.tables();
    let other = open(&s.world);
    let deps = s.deps();
    let opts = WorkOpts {
        block: Some(Duration::from_secs(3)),
        ..WorkOpts::default()
    };
    let reading = work_once(&deps, &tables, "c1", &opts, &|| false);
    let landing = async {
        // The first claim runs before the read sleeps: this job lands during the wait, not before it.
        while s.clock.sleepers() == 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(s.stats()["queued"], json!(0));
        enqueue(&other, OK, &payload(json!({ "late": true })), T0).unwrap();
        s.clock.advance(POLL_INTERVAL);
    };
    let (out, ()) = tokio::join!(reading, landing);
    assert_eq!(
        out.unwrap().into_values().collect::<Vec<_>>(),
        [Outcome::Done]
    );
    assert_eq!(
        s.calls()
            .iter()
            .map(|c| c["late"].clone())
            .collect::<Vec<_>>(),
        [json!(true)]
    );
}

#[tokio::test]
async fn the_dead_letters_keep_only_the_newest_dead_maxlen() {
    let s = Suite::new();
    s.db()
        .conn()
        .execute(
            &format!(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < {DEAD_MAXLEN})
                 INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error)
                 SELECT i, '{OK}', '{{}}', 0, 0, 'x' FROM n"
            ),
            [],
        )
        .unwrap();
    s.db()
        .conn()
        .execute(
            "INSERT INTO jobs (type, payload, enqueued) VALUES ('gone', '{}', 0)",
            [],
        )
        .unwrap();
    s.work(&s.tables()).await;
    assert_eq!(s.count("SELECT COUNT(*) FROM jobs_dead"), DEAD_MAXLEN);
    // The oldest dead letter made room for the newest one.
    assert_eq!(s.count("SELECT COUNT(*) FROM jobs_dead WHERE id=1"), 0);
    assert_eq!(dead(&s.db(), 1).unwrap()[0]["type"], json!("gone"));
}

#[test]
fn queue_retain_answers_none_with_hooks_off_and_enqueues_when_on() {
    let db = testdb();
    let items = vec![json!({ "content": "fact" })];
    assert_eq!(
        queue_retain(&db, &NoHooks, "/test/x", items.clone(), "retain x", T0),
        None
    );
    let jid = queue_retain(&db, &OnHooks, "/perso/workspace", items, "retain x", T0).unwrap();
    let (kind, stored): (String, String) = db
        .conn()
        .query_row(
            "SELECT type, payload FROM jobs WHERE id=?",
            [id(&jid)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (kind.as_str(), stored.as_str()),
        (
            "hindsight.retain",
            r#"{"items":[{"content":"fact"}],"key":"/perso/workspace"}"#
        )
    );
}

#[tokio::test]
async fn a_failed_job_stores_its_error_type_word() {
    let s = Suite::new();
    let refusing =
        handler(|_p: JobPayload, _d: JobDeps| async { Err(Error::refused("no such thing")) });
    let tables = JobTables::unchecked(vec![(OK, refusing)]);
    let jid = s.enqueue(OK, json!({}));
    s.work(&tables).await;
    assert_eq!(s.stats()["errors"][&jid], json!("Refused: no such thing"));
}

#[tokio::test]
async fn a_cron_queued_job_records_its_result_on_its_row() {
    let s = Suite::new();
    init_workspace(
        &s.db(),
        "/k",
        "Q",
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let jid = s.enqueue(OK, json!({ "cron": "backup-run", "key": "/k" }));
    s.db()
        .conn()
        .execute(
            "INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts, last_run_ts, last_status)
             VALUES ('/k', 'backup-run', '* * * * *', 'backup.run', 0, 0, 0, ?)",
            [format!("queued {jid}")],
        )
        .unwrap();
    s.work(&s.tables()).await;
    let (result, at): (String, f64) = s
        .db()
        .conn()
        .query_row(
            "SELECT last_result, last_result_ts FROM crons WHERE name='backup-run'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((result.as_str(), at), ("done", T0));
}

// ── registry ──

fn enqueue_choices() -> Vec<String> {
    let registry = registry(&World::new().env).unwrap();
    let Some(Command::Group(job)) = registry.root().find("job").map(|e| &e.command) else {
        panic!("no job group");
    };
    let Some(Command::Leaf(leaf)) = job.find("enqueue").map(|e| &e.command) else {
        panic!("no job enqueue leaf");
    };
    let opt = leaf.opts.iter().find(|o| o.key == "type").unwrap();
    match &opt.kind {
        OptKind::String {
            choices: Some(choices),
            ..
        } => choices.clone(),
        other => panic!("--type has no choices: {other:?}"),
    }
}

#[test]
fn offers_exactly_the_job_types_the_registry_can_run() {
    let mut declared: Vec<&str> = JOB_ACTIONS.to_vec();
    declared.sort_by(|a, b| compare_strings(a, b));
    assert_eq!(enqueue_choices(), declared);
    assert!(!declared.contains(&"janitor.sweep"));
}

#[test]
fn refuses_to_enqueue_a_type_the_registry_does_not_have() {
    let db = testdb();
    assert_eq!(
        enqueue(&db, "nope.run", &Map::new(), T0).unwrap_err(),
        Error::refused(
            "unknown job type 'nope.run': one of artifacts.clean, backup.run, hindsight.retain, memory.index, merge.review, schedule.dispatch, supervisor.pass, upgrade.advise"
        )
    );
}

#[test]
fn compose_holds_for_the_layers_tables_and_refuses_a_table_out_of_step() {
    // The runtime's table (the supervisor's) is the daemon's (`daemon::compose::parts`), so it is part of the registry
    // here.
    let mut parts = tables();
    parts.push(crate::supervisor::handlers::supervisor_handlers(
        Arc::new(FakeHost::down()),
        Arc::new(crate::supervisor::stalls::FakeRelaunch::default()),
    ));
    parts.push(crate::cron::dispatch::schedule_handlers(Arc::new(|| {
        Err(Error::internal("no swarm in this test"))
    })));
    parts.push(crate::merge::head_review::job::head_review_handlers(
        Arc::new(|| Err(Error::internal("no swarm in this test"))),
        Arc::new(crate::merge::head_review::omp_reviewer::OmpReviewer::new(
            Arc::new(overlord_core::exec::FakeExec::new()),
        )),
    ));
    let tables = JobTables::compose(parts).unwrap();
    assert!(tables.get("backup.run").is_some());
    assert!(tables.get("hindsight.retain").is_some());
    assert!(tables.get("upgrade.advise").is_some());
    assert!(tables.get("supervisor.pass").is_some());
    assert!(tables.get("artifacts.clean").is_some());
    assert!(tables.get("schedule.dispatch").is_some());
    assert!(tables.get("merge.review").is_some());
    assert_eq!(
        JobTables::compose(vec![
            crate::backup::handlers::backup_handlers(),
            crate::backup::handlers::backup_handlers()
        ])
        .unwrap_err(),
        Error::internal("job action in two domain tables: backup.run")
    );
    let nope = handler(|_p: JobPayload, _d: JobDeps| async { Ok(Value::Null) });
    assert_eq!(
        JobTables::compose(vec![
            crate::backup::handlers::backup_handlers(),
            crate::hindsight::handlers::hindsight_handlers(),
            vec![("nope", nope)]
        ])
        .unwrap_err(),
        Error::internal(
            "job actions out of step with the registry:\n  \
             registered: backup.run,hindsight.retain,nope\n  \
             declared:   artifacts.clean,backup.run,hindsight.retain,memory.index,merge.review,schedule.dispatch,supervisor.pass,upgrade.advise"
        )
    );
}

// ── store::job_state, cron_fire ──

#[test]
fn job_state_records_ends_and_reads_the_cron_rows_fire() {
    let db = testdb();
    init_workspace(
        &db,
        "/k",
        "Q",
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    assert_eq!(last_end(&db, "/k", JobName::Supervisor).unwrap(), None);
    mark_end(&db, "/k", JobName::Supervisor, T0).unwrap();
    mark_end(&db, "/k", JobName::Supervisor, T0 + 5.0).unwrap();
    assert_eq!(
        last_end(&db, "/k", JobName::Supervisor).unwrap(),
        Some(T0 + 5.0)
    );
    assert_eq!(
        add_command("/k", JobName::Supervisor),
        "overlord cron add --project /k --name supervisor-pass --schedule '* * * * *' --action supervisor.pass"
    );
    assert_eq!(
        require_job_fire(&db, "/k", JobName::Supervisor).unwrap_err(),
        Error::refused(
            "workspace /k runs no supervisor job (no supervisor-pass row): overlord cron add --project /k \
             --name supervisor-pass --schedule '* * * * *' --action supervisor.pass"
        )
    );
    assert_eq!(cron_fire(&db, "/k", "supervisor-pass").unwrap(), None);
    db.conn()
        .execute(
            "INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts, last_run_ts, last_status)
             VALUES ('/k', 'supervisor-pass', '* * * * *', 'supervisor.pass', 0, 0, 1764000000.5, 'queued 3'),
                    ('/k', 'backup-run', '*/5 * * * *', 'backup.run', 0, 0, NULL, NULL)",
            [],
        )
        .unwrap();
    let fire = require_job_fire(&db, "/k", JobName::Supervisor).unwrap();
    assert_eq!(
        fire,
        Fire {
            at: Some("2025-11-24T16:00:00Z".to_owned()),
            status: Some("queued 3".to_owned())
        }
    );
    assert_eq!(
        dumps(&fire.json()),
        "{\n  \"at\": \"2025-11-24T16:00:00Z\",\n  \"status\": \"queued 3\"\n}"
    );
    assert_eq!(
        cron_fire(&db, "/k", "backup-run").unwrap(),
        Some(Fire {
            at: None,
            status: None
        })
    );
    assert_eq!(cron_fire(&db, "/k", "upgrade-advise").unwrap(), None);
}

fn dumps(value: &Value) -> String {
    overlord_core::json::dumps(value)
}

// ── the `job` verbs through the binary ──────────────────────────────────────────────────────────────────────────────

/// `overlord job <args>` from the user's shell over `world`, with `stdin`: exit code and the JSON it printed (a usage or
/// parse failure prints none: its stderr stands as `{"error": …}`).
fn job_verb(world: &World, stdin: &str, args: &[&str]) -> (i32, Value) {
    let out = verb_support::Cli::new(world)
        .args(["job"])
        .args(args)
        .env_remove("OVERLORD_SESSION")
        .stdin(stdin)
        .run_local();
    let json = if out.stdout.is_empty() {
        json!({ "error": out.stderr.trim() })
    } else {
        serde_json::from_str(&out.stdout).unwrap()
    };
    (out.code, json)
}

fn stored_payloads(world: &World) -> Vec<Value> {
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    let mut stmt = db
        .conn()
        .prepare("SELECT payload FROM jobs ORDER BY rowid")
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|text| serde_json::from_str(&text.unwrap()).unwrap())
        .collect()
}

#[test]
fn job_enqueue_reads_stdins_object_and_always_scopes_it_to_the_workspace() {
    let world = World::new();
    let enqueue =
        |stdin: &str| job_verb(&world, stdin, &["enqueue", "--project", "/k", "--type", OK]);
    for stdin in ["", "  \n"] {
        let (code, out) = enqueue(stdin);
        assert_eq!(code, 0, "{out}");
        assert!(out["id"].is_string(), "{out}");
    }
    let (code, out) = enqueue(r#"{"n": 1, "key": "/other"}"#);
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        stored_payloads(&world),
        [
            json!({"key": "/k"}),
            json!({"key": "/k"}),
            json!({"key": "/k", "n": 1})
        ]
    );
    let (code, out) = enqueue("[]");
    assert_eq!(
        (code, out["error"].as_str()),
        (1, Some("stdin payload must be a JSON object"))
    );
    let (code, out) = enqueue("{");
    assert_eq!(code, 1, "{out}");
    assert!(out["error"].is_string(), "{out}");
    assert_eq!(stored_payloads(&world).len(), 3);
}

#[test]
fn job_untrack_writes_its_marker_for_a_valid_process_id_and_refuses_a_path() {
    let world = World::new();
    let processes = world.state_dir().join("processes");
    let (code, out) = job_verb(&world, "", &["untrack", "--id", "../x"]);
    assert_eq!(
        (code, out["error"].as_str()),
        (1, Some("job untrack --id names a valid process id"))
    );
    assert!(!world.state_dir().join("x.untrack").exists());
    assert!(!processes.exists() || std::fs::read_dir(&processes).unwrap().next().is_none());
    let (code, out) = job_verb(&world, "", &["untrack", "--id", "run-1.a_b"]);
    assert_eq!((code, out), (0, json!({"untracked": "run-1.a_b"})));
    assert!(processes.join("run-1.a_b.untrack").is_file());
}

#[test]
fn job_dead_lists_a_dead_job_and_requeue_puts_it_back_once() {
    let world = World::new();
    let (code, out) = job_verb(&world, "", &["dead"]);
    assert_eq!((code, out), (0, json!([])));
    {
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        db.conn()
            .execute(
                "INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error) VALUES (7, ?, '{\"key\":\"/k\"}', 1, 2, 'boom')",
                [OK],
            )
            .unwrap();
    }
    let (code, out) = job_verb(&world, "", &["dead", "--limit", "5"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.as_array().unwrap().len(), 1, "{out}");
    // The id reads as the number its job had, as the string the verb prints (a dead letter outlives its job, so
    // nothing joins the two).
    assert_eq!(out[0]["job_id"], json!("7"));
    let dead_id = out[0]["id"]
        .as_str()
        .map_or_else(|| out[0]["id"].to_string(), str::to_owned);
    let (code, out) = job_verb(&world, "", &["requeue", "--id", &dead_id]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["requeued"], json!(dead_id));
    assert_eq!(stored_payloads(&world), [json!({"key": "/k"})]);
    let (code, out) = job_verb(&world, "", &["requeue", "--id", &dead_id]);
    assert_eq!(
        (code, out["error"].as_str()),
        (1, Some(format!("no dead job {dead_id}").as_str()))
    );
}
