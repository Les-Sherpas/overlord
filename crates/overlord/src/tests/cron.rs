//! The cron table, scheduler and seeds (`crate::cron`): the TS cron tests (every case not in `cron_trigger.rs`),
//! the TS cron-now tests' `cron run` cases (TS's `scan-now` and `pass-now` are cut: `cron run --name …` fires a row),
//! the TS cron run tests, the TS supervisor seed tests' `seedSupervisor` cases (through
//! `ensure_live_cron` with the supervisor's `JobSpec` row), the TS host-workspace tests' seeding cases (through
//! `ensure_host_cron`; their first case is `host_workspace`, ported in `tests/it/store.rs`) and the TS notify-daemon test
//! `ensureBackupSchedule and ensureSchedule seed missing cron rows`.
//!
//! The TS tests ran on the real clock and one global db; these run on a `FakeClock` over a db file in a throwaway state
//! dir.
//!
//! Left out: the trigger cases of `cron.test.ts` (`schedule union in Paris time`, `fires the second pass of the repeated
//! hour`, `a day that never happens`, the schedule half of `bad rows refused`: `cron_trigger.rs`); the `roles-busy`
//! cases (a firing no longer reads a session's state) and `a reconcile during a fire in flight` (a firing awaits
//! nothing, so there is no window to reconcile in). `seedNewWorkspaces` is the `JobsPass` (`daemon_loops.rs`).

use crate::tests::verb_support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::cron::index::{CronRowInput, SetEnabled, add, listing, rm, run_now, set_enabled};
use crate::cron::row::format_row;
use crate::cron::run::{RunPhase, job_run};
use crate::cron::scheduler::{
    CHANGES_POLL_SECONDS, CronScheduler, FireDeps, MISFIRE_GRACE, RECONCILE_SECONDS, apply_changes,
    fire, reconcile,
};
use crate::cron::seed::{CronSeed, ensure_cron_rows, ensure_host_cron, ensure_live_cron};
use crate::cron::settings::cron_rows;
use crate::cron::trigger::trigger;
use crate::jobs::queue::{ClaimFilter, WorkOpts, work_once};
use crate::jobs::{JobDeps, JobHandler, JobPayload, JobTables, handler};
use crate::rpc::fake::FakeHost;
use crate::store::job_state::mark_end;
use crate::store::workspaces::{WorkspaceFields, host_workspace, init_workspace};
use crate::swarm::CronPause;
use overlord_core::jobs::{JobName, job_spec};
use overlord_core::{Error, FakeClock};
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::{Map, Value, json};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

/// A db file in a throwaway state dir, a scheduler over the db, and a clock fixed at `T0`.
struct Fx {
    sched: CronScheduler,
    db: Arc<Mutex<Db>>,
    clock: FakeClock,
    world: World,
}

impl Fx {
    fn new() -> Fx {
        let world = World::new();
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let clock = FakeClock::new(T0);
        let mut fx = Fx {
            sched: CronScheduler::new(
                Arc::clone(&db),
                FireDeps {
                    clock: Arc::new(clock.clone()),
                },
            ),
            db,
            clock,
            world,
        };
        fx.sched = fx.scheduler();
        fx
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap()
    }

    fn deps(&self) -> FireDeps {
        FireDeps {
            clock: Arc::new(self.clock.clone()),
        }
    }

    fn scheduler(&self) -> CronScheduler {
        CronScheduler::new(Arc::clone(&self.db), self.deps())
    }

    fn ids(&self) -> Vec<String> {
        self.sched.job_ids()
    }

    /// The stored fire times of a cron: none with no row, `[None]` for a schedule that names no fire.
    fn stored(&self, name: &str) -> Vec<Option<f64>> {
        let db = self.db();
        let mut stmt = db
            .conn()
            .prepare("SELECT next_run FROM cron_schedule WHERE workspace=? AND name=?")
            .unwrap();
        stmt.query_map([KEY, name], |r| r.get::<_, Option<f64>>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn queued(&self) -> Vec<(String, String, Value)> {
        let db = self.db();
        let mut stmt = db
            .conn()
            .prepare("SELECT id, type, payload FROM jobs ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?.to_string(),
                r.get::<_, String>(1)?,
                serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap(),
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    }

    fn types(&self) -> Vec<String> {
        self.queued().into_iter().map(|(_, t, _)| t).collect()
    }

    /// What the previous overlordd left: `name`'s fire time at `at`, as its scheduler stored it.
    fn leave(&self, name: &str, schedule: &str, at: f64) {
        self.db()
            .conn()
            .execute(
                "INSERT OR REPLACE INTO cron_schedule (workspace, name, schedule, next_run) VALUES (?, ?, ?, ?)",
                rusqlite::params![KEY, name, schedule, at],
            )
            .unwrap();
    }

    fn add(&self, name: &str, schedule: &str, action: &str, args: &Value) -> Map<String, Value> {
        add(
            &self.db(),
            KEY,
            &CronRowInput {
                name,
                schedule,
                action,
                args,
            },
            T0,
        )
        .unwrap()
    }

    fn apply(&self) -> usize {
        apply_changes(&self.db(), &self.sched, T0).unwrap()
    }
}

fn message(e: &Error) -> String {
    e.message().to_owned()
}

/// `assert!(items.is_empty())` that prints the items on failure.
fn none<T: std::fmt::Debug>(items: &[T]) {
    assert_eq!(items.len(), 0, "{items:?}");
}

// ── the cron store and its verbs ──

#[tokio::test]
async fn add_disable_enable_rm_keep_the_store_in_step_once_their_changes_are_applied() {
    let fx = Fx::new();
    fx.add(
        "scan",
        "0 8-21 * * *; 0 0,3,6 * * *",
        "backup.run",
        &json!({ "to": ["S"] }),
    );
    fx.apply();
    assert_eq!(fx.ids(), [format!("{KEY}#scan")]);
    set_enabled(&fx.db(), KEY, "scan", false, T0).unwrap();
    fx.apply();
    none(&fx.ids());
    assert_eq!(fx.stored("scan"), []);
    set_enabled(&fx.db(), KEY, "scan", true, T0).unwrap();
    fx.apply();
    assert_eq!(fx.ids(), [format!("{KEY}#scan")]);
    rm(&fx.db(), KEY, "scan").unwrap();
    fx.apply();
    none(&fx.ids());
    none(&listing(&fx.db(), KEY).unwrap());
}

/// A fire time and a change name their cron by its own `(workspace, name)`, never by the `format!("{key}#{name}")`
/// the in-memory job id concatenates: the columns are keyed by the cron, so a renamed one cannot leave its fire time
/// behind, and the row a change names is the row a lookup finds.
#[tokio::test]
async fn a_fire_time_and_a_change_name_their_cron_by_its_own_workspace_and_name() {
    let fx = Fx::new();
    fx.add("scan", "0 * * * *", "backup.run", &json!({}));
    // The change a verb published, before the scheduler applied it.
    let published: Vec<(String, String)> = fx
        .db()
        .conn()
        .prepare("SELECT workspace, name FROM cron_changes")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(published, [(KEY.to_owned(), "scan".to_owned())]);
    fx.apply();
    let stored: Vec<(String, String)> = fx
        .db()
        .conn()
        .prepare("SELECT workspace, name FROM cron_schedule")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(stored, [(KEY.to_owned(), "scan".to_owned())]);
    // The cron a fire time names is the one in `crons`: the reference holds.
    assert_eq!(
        fx.db()
            .conn()
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn a_schedule_with_no_fire_time_is_never_faked_an_hour_out() {
    // 31 February never happens: nothing may fire, and no fire time is stored.
    let fx = Fx::new();
    let name = "leap";
    assert!(
        trigger("0 0 31 2 *")
            .unwrap()
            .next_epoch(T0, None)
            .is_none()
    );
    fx.add(name, "0 0 31 2 *", "backup.run", &json!({}));
    fx.apply();
    assert_eq!(fx.stored(name), [None]);
    fx.sched.tick(T0 + 3600.0).await;
    fx.sched.tick(T0 + 2.0 * 86_400.0).await;
    none(&fx.queued());
    assert_eq!(listing(&fx.db(), KEY).unwrap()[0].next_run, None);
}

#[tokio::test]
async fn bad_rows_are_refused_before_writing_with_the_texts_of_the_order_they_are_checked_in() {
    let fx = Fx::new();
    let refuse = |key: &str, name: &str, schedule: &str, action: &str, args: Value| {
        add(
            &fx.db(),
            key,
            &CronRowInput {
                name,
                schedule,
                action,
                args: &args,
            },
            T0,
        )
        .unwrap_err()
    };
    let bad = refuse(KEY, "x", "not a cron", "backup.run", json!({}));
    assert!(bad.is_refusal());
    assert_eq!(
        message(&bad),
        "schedule 'not a cron': Invalid pattern: Pattern must have 5 fields when seconds are disallowed."
    );
    assert_eq!(
        message(&refuse(KEY, "x", "0 * * * *", "nope", json!({}))),
        "unknown action 'nope': one of artifacts.clean, backup.run, hindsight.retain, memory.index, merge.review, schedule.dispatch, supervisor.pass, upgrade.advise"
    );
    assert_eq!(
        message(&refuse(KEY, "x", "0 * * * *", "backup.run", json!([]))),
        "args must be a JSON object"
    );
    assert_eq!(
        message(&refuse(
            "/no/workspace",
            "x",
            "0 * * * *",
            "backup.run",
            json!({})
        )),
        "no workspace '/no/workspace' in the db: run `overlord init` first"
    );
    none(&fx.ids());
    none(&listing(&fx.db(), KEY).unwrap());
    let changes: i64 = fx
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM cron_changes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(changes, 0);
}

#[tokio::test]
async fn a_name_holding_the_id_separator_is_refused_before_writing() {
    let fx = Fx::new();
    let bad = add(
        &fx.db(),
        KEY,
        &CronRowInput {
            name: "a#b",
            schedule: "0 * * * *",
            action: "backup.run",
            args: &json!({}),
        },
        T0,
    )
    .unwrap_err();
    assert!(bad.is_refusal());
    assert_eq!(message(&bad), "cron name 'a#b' must not contain '#'");
    none(&listing(&fx.db(), KEY).unwrap());
}

#[tokio::test]
async fn reconcile_rebuilds_a_wiped_store_and_drops_orphan_entries() {
    let fx = Fx::new();
    fx.add("a", "0 * * * *", "backup.run", &json!({}));
    fx.add("b", "0 * * * *", "backup.run", &json!({}));
    fx.add("orphan", "0 * * * *", "backup.run", &json!({}));
    reconcile(&fx.db(), &fx.sched, T0).unwrap();
    // Changes the scheduler never applied: a disabled row and a removed one are still jobs in memory.
    set_enabled(&fx.db(), KEY, "b", false, T0).unwrap();
    rm(&fx.db(), KEY, "orphan").unwrap();
    fx.db()
        .conn()
        .execute("DELETE FROM cron_schedule", [])
        .unwrap();
    // A fire time of a cron that is not enabled: `reconcile` drops it rather than keeping the job alive.
    fx.leave("b", "0 * * * *", T0);
    assert_eq!(
        reconcile(&fx.db(), &fx.sched, T0).unwrap(),
        [format!("{KEY}#a")]
    );
    let db = fx.db();
    let mut stmt = db
        .conn()
        .prepare("SELECT workspace, name FROM cron_schedule")
        .unwrap();
    let stored: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(stored, [(KEY.to_owned(), "a".to_owned())]);
}

#[tokio::test]
async fn fire_queues_the_job_and_records_the_run() {
    let fx = Fx::new();
    fx.add(
        "scan",
        "0 * * * *",
        "backup.run",
        &json!({ "subject": "[scan]", "to": ["S"] }),
    );
    fx.apply();
    let job = fire(&fx.db, KEY, "scan", &fx.deps())
        .await
        .unwrap()
        .unwrap();
    let queued = fx.queued();
    assert_eq!(queued.len(), 1);
    assert_eq!(
        (queued[0].0.as_str(), queued[0].1.as_str()),
        (job.as_str(), "backup.run")
    );
    assert_eq!(
        queued[0].2,
        json!({ "cron": "scan", "key": KEY, "subject": "[scan]", "to": ["S"] })
    );
    let rows = listing(&fx.db(), KEY).unwrap();
    assert_eq!(rows[0].last_status, Some(format!("queued {job}")));
    assert_ne!(rows[0].next_run, None);
    assert_eq!(rows[0].last_run.as_deref(), Some("2027-01-15T08:00:00Z"));
}

#[tokio::test]
async fn fire_does_not_publish_a_job_if_it_cannot_record_the_run() {
    let fx = Fx::new();
    fx.add("scan", "0 * * * *", "backup.run", &json!({}));
    fx.apply();
    fx.db()
        .conn()
        .execute_batch(
            "CREATE TRIGGER refuse_cron_result BEFORE UPDATE OF last_status ON crons
         BEGIN SELECT RAISE(ABORT, 'cron update refused by test'); END;",
        )
        .unwrap();
    let failure = fire(&fx.db, KEY, "scan", &fx.deps()).await.unwrap_err();
    assert!(failure.message().contains("cron update refused by test"));
    assert_eq!(fx.queued(), []);
}

#[tokio::test]
async fn a_fire_missed_during_downtime_runs_once_within_the_grace_and_is_skipped_past_it() {
    let fx = Fx::new();
    let schedule = "*/5 * * * *";
    let name = "scan";
    fx.add(name, schedule, "backup.run", &json!({ "to": ["S"] }));
    fx.apply();
    let fire_at = trigger(schedule).unwrap().next_epoch(T0, None).unwrap();
    // What the previous overlordd left in the store, then a restart 30 s after the fire.
    fx.leave(name, schedule, fire_at);
    let restarted = fx.scheduler();
    reconcile(&fx.db(), &restarted, fire_at + 30.0).unwrap();
    restarted.tick(fire_at + 30.0).await;
    assert_eq!(fx.queued().len(), 1);
    restarted.tick(fire_at + 31.0).await;
    assert_eq!(fx.queued().len(), 1);

    // 13 h late: past MISFIRE_GRACE, so no run for the missed fire; the next occurrence is stored.
    fx.leave(name, schedule, fire_at);
    let later = fx.scheduler();
    reconcile(&fx.db(), &later, fire_at + 13.0 * 3600.0).unwrap();
    later.tick(fire_at + 13.0 * 3600.0).await;
    assert_eq!(fx.queued().len(), 1);
    let next = fx.stored(name)[0].unwrap();
    // The stale fire is gone; the store now holds the next occurrence at or after the restart, not before it.
    assert!(next >= fire_at + 13.0 * 3600.0);
    const { assert!(13.0 * 3600.0 > MISFIRE_GRACE) };
}

#[tokio::test]
async fn reconcile_leaves_an_imminent_fire_on_a_row_whose_schedule_is_unchanged() {
    let fx = Fx::new();
    let schedule = "0 * * * *";
    fx.add("scan", schedule, "backup.run", &json!({}));
    fx.apply();
    let fire_at = trigger(schedule).unwrap().next_epoch(T0, None).unwrap();
    fx.leave("scan", schedule, fire_at);
    reconcile(&fx.db(), &fx.sched, T0).unwrap();
    assert_eq!(fx.stored("scan"), [Some(fire_at)]);
    let fresh = fx.scheduler();
    reconcile(&fx.db(), &fresh, T0).unwrap();
    fresh.tick(fire_at).await;
    assert_eq!(fx.queued().len(), 1);
}

#[tokio::test]
async fn fire_skips_disabled_and_gone_rows() {
    let fx = Fx::new();
    fx.add("scan", "0 * * * *", "backup.run", &json!({}));
    set_enabled(&fx.db(), KEY, "scan", false, T0).unwrap();
    assert_eq!(fire(&fx.db, KEY, "scan", &fx.deps()).await.unwrap(), None);
    assert_eq!(fire(&fx.db, KEY, "gone", &fx.deps()).await.unwrap(), None);
    none(&fx.queued());
}

#[tokio::test]
async fn every_verb_appends_to_the_change_feed_and_the_listener_applies_it() {
    let fx = Fx::new();
    let out = fx.add("scan", "0 * * * *", "backup.run", &json!({}));
    assert_eq!(out["scheduler"], "published");
    none(&fx.ids());
    assert_eq!(fx.apply(), 1);
    assert_eq!(fx.ids(), [format!("{KEY}#scan")]);
    assert_eq!(fx.apply(), 0);
    rm(&fx.db(), KEY, "scan").unwrap();
    assert_eq!(fx.apply(), 1);
    none(&fx.ids());
    assert_eq!((CHANGES_POLL_SECONDS, RECONCILE_SECONDS), (1, 300));
}

/// Through the registry, in the `overlord` binary (the verbs run in another process than the listener's).
#[test]
fn the_cron_verbs_append_to_the_change_feed_from_their_own_process() {
    let fx = Fx::new();
    let run = |args: &[&str]| {
        let out = verb_support::Cli::new(&fx.world)
            .args(args)
            .approved()
            .run();
        (out.code, out.stdout, out.stderr)
    };
    let waiting = verb_support::Cli::new(&fx.world)
        .args([
            "cron",
            "add",
            "--project",
            KEY,
            "--name",
            "scan",
            "--schedule",
            "0 * * * *",
            "--action",
            "backup.run",
            "--args",
            "{\"to\":[\"S\"]}",
        ])
        .run();
    assert_eq!(waiting.code, 2, "{}", waiting.stdout);
    assert!(
        waiting.stdout.contains("\"approval\""),
        "{}",
        waiting.stdout
    );
    none(&fx.ids());
    let (code, out, _) = run(&[
        "cron",
        "add",
        "--project",
        KEY,
        "--name",
        "scan",
        "--schedule",
        "0 * * * *",
        "--action",
        "backup.run",
        "--args",
        "{\"to\":[\"S\"]}",
    ]);
    assert_eq!(code, 0, "{out}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(shown["scheduler"], "published");
    assert_eq!(shown["args"], json!({ "to": ["S"] }));
    assert_eq!(fx.apply(), 1);
    assert_eq!(fx.ids(), [format!("{KEY}#scan")]);

    let (code, out, _) = run(&["cron", "list", "--project", KEY]);
    assert_eq!(code, 0);
    let listed: Value = serde_json::from_str(&out).unwrap();
    assert_ne!(listed[0]["next_run"], Value::Null);

    let (code, out, _) = run(&[
        "cron",
        "add",
        "--project",
        KEY,
        "--name",
        "x",
        "--schedule",
        "0 * * * *",
        "--action",
        "backup.run",
        "--args",
        "nope",
    ]);
    assert_eq!(code, 1);
    assert!(out.contains("--args is not JSON: "), "{out}");

    let (code, out, err) = run(&["cron", "run", "--project", KEY, "--name", "scan"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(fx.types(), ["backup.run"]);
    let (code, _, _) = run(&["cron", "disable", "--project", KEY, "--name", "scan"]);
    assert_eq!(code, 0);
    assert_eq!(fx.apply(), 1);
    none(&fx.ids());
    let (code, _, _) = run(&["cron", "rm", "--project", KEY, "--name", "scan"]);
    assert_eq!(code, 0);
    assert_eq!(fx.apply(), 1);
}

#[tokio::test]
async fn the_fire_future_is_send_for_the_consumers_loops() {
    fn assert_send<T: Send>(_: &T) {}
    let fx = Fx::new();
    let deps = fx.deps();
    let fut = fire(&fx.db, KEY, "scan", &deps);
    assert_send(&fut);
    drop(fut);
    let tick = fx.sched.tick(T0);
    assert_send(&tick);
    drop(tick);
}

// ── a cron run now ──

#[tokio::test]
async fn cron_run_queues_the_rows_job_once_and_records_the_run() {
    let fx = Fx::new();
    fx.add(
        "scan",
        "0 * * * *",
        "backup.run",
        &json!({ "subject": "[scan]" }),
    );
    let out = run_now(&fx.db, KEY, "scan", &fx.deps()).await.unwrap();
    let entries = fx.queued();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1, "backup.run");
    assert_eq!(
        entries[0].2,
        json!({ "cron": "scan", "key": KEY, "subject": "[scan]" })
    );
    assert_eq!(out["job"], entries[0].0.as_str());
    assert_eq!(out["last_status"], format!("queued {}", entries[0].0));
    assert_ne!(out["last_run"], Value::Null);
}

#[tokio::test]
async fn cron_run_refuses_a_disabled_row_and_a_row_whose_action_has_no_handler() {
    let fx = Fx::new();
    fx.add("scan", "0 * * * *", "backup.run", &json!({}));
    set_enabled(&fx.db(), KEY, "scan", false, T0).unwrap();
    let e = run_now(&fx.db, KEY, "scan", &fx.deps()).await.unwrap_err();
    assert_eq!(
        message(&e),
        "schedule 'scan' is disabled: overlord cron enable --name scan"
    );
    fx.db()
        .conn()
        .execute(
            "INSERT INTO crons (workspace,name,schedule,action,args,enabled,created_ts,updated_ts)
             VALUES (?,?,?,?,?,1,?,?)",
            rusqlite::params![KEY, "ghost", "0 * * * *", "no.such.action", "{}", T0, T0],
        )
        .unwrap();
    let e = run_now(&fx.db, KEY, "ghost", &fx.deps()).await.unwrap_err();
    assert_eq!(
        message(&e),
        "schedule 'ghost': action 'no.such.action' has no handler: one of artifacts.clean, backup.run, hindsight.retain, memory.index, merge.review, schedule.dispatch, supervisor.pass, upgrade.advise"
    );
    let e = run_now(&fx.db, KEY, "missing", &fx.deps())
        .await
        .unwrap_err();
    assert_eq!(
        message(&e),
        "no cron 'missing' in workspace '/test/workspace'"
    );
    none(&fx.queued());
}

// ── a cron run ──

fn insert_cron(db: &Db, name: &str, action: &str) {
    db.conn()
        .execute(
            "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts)
             VALUES (?, ?, '*/10 * * * *', ?, '{}', 1, ?, ?)",
            rusqlite::params![KEY, name, action, T0, T0],
        )
        .unwrap();
}

fn digest_draft(name: &str) -> crate::cron::user::ScheduleDraft {
    crate::cron::user::ScheduleDraft {
        title: "Digest".to_owned(),
        name: Some(name.to_owned()),
        schedule: "* * * * *".to_owned(),
        profile: "documentalist".to_owned(),
        model: None,
        prompt: "Summarise the work.".to_owned(),
        repo: None,
        enabled: true,
    }
}

#[tokio::test]
async fn stale_timer_cannot_fire_or_advance_an_edited_or_recreated_user_schedule() {
    use crate::cron::user::{self, Author, RepoLookup, ScheduleChange};
    use overlord_core::exec::FakeExec;

    let fx = Fx::new();
    let exec = FakeExec::new();
    let repos = RepoLookup {
        exec: &exec,
        env: &fx.world.env,
    };
    let edited = digest_draft("edited");
    let recreated = digest_draft("recreated");
    for draft in [&edited, &recreated] {
        user::add(&fx.db, repos, KEY, draft, &Author::User, T0)
            .await
            .unwrap();
    }
    assert_eq!(fx.apply(), 2);
    let old_due = fx.stored("recreated")[0].unwrap();
    let schedule = "1 * * * *";
    let edited_due = trigger(schedule)
        .unwrap()
        .next_epoch(old_due, None)
        .unwrap();
    assert!(edited_due > old_due);
    user::edit(
        &fx.db,
        repos,
        KEY,
        "edited",
        &ScheduleChange {
            schedule: Some(schedule.to_owned()),
            ..ScheduleChange::default()
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap();
    user::remove(&fx.db(), KEY, "recreated").unwrap();
    user::add(&fx.db, repos, KEY, &recreated, &Author::User, T0)
        .await
        .unwrap();

    // A reconciler can already have stored the new timers even though this scheduler has not read its feed.
    reconcile(&fx.db(), &fx.scheduler(), T0).unwrap();
    assert_eq!(fx.stored("edited"), [Some(edited_due)]);
    assert_eq!(fx.stored("recreated"), [Some(old_due)]);
    fx.sched.tick(old_due).await;
    none(&fx.queued());
    assert_eq!(fx.stored("edited"), [Some(edited_due)]);
    assert_eq!(fx.stored("recreated"), [Some(old_due)]);
    for name in ["edited", "recreated"] {
        let row = crate::cron::row::get_row(&fx.db(), KEY, name).unwrap();
        assert_eq!((row.last_run_ts, row.last_status), (None, None));
    }

    assert_eq!(apply_changes(&fx.db(), &fx.sched, old_due).unwrap(), 3);
    fx.sched.tick(old_due).await;
    let queued = fx.queued();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].2["cron"], "recreated");

    fx.sched.tick(edited_due).await;
    let queued = fx.queued();
    assert_eq!(queued.len(), 2);
    assert_eq!(queued[1].2["cron"], "edited");

    let (_, manual_job) = user::run_now(&fx.db, KEY, "edited", &Author::User, &fx.deps())
        .await
        .unwrap();
    let queued = fx.queued();
    assert_eq!(queued.len(), 3);
    assert_eq!(queued[2].0, manual_job);
    assert_eq!(queued[2].2["cron"], "edited");
}

#[tokio::test]
async fn a_due_slot_rechecks_its_expression_in_the_enqueue_transaction() {
    let fx = Fx::new();
    let schedule = "* * * * *";
    let name = "edited";
    fx.add(name, schedule, "backup.run", &json!({}));
    fx.apply();
    let old_due = fx.stored(name)[0].unwrap();

    // Commit a retiming as the cursor advances, after the first row check but before the enqueue transaction.
    fx.db()
        .conn()
        .execute_batch(
            "CREATE TRIGGER retime_due_schedule AFTER UPDATE ON cron_schedule
             WHEN OLD.name = 'edited' AND NEW.schedule = '* * * * *'
             BEGIN
                 UPDATE crons SET schedule = '1 * * * *'
                 WHERE workspace = NEW.workspace AND name = NEW.name;
                 INSERT INTO cron_changes (workspace, name) VALUES (NEW.workspace, NEW.name);
             END;",
        )
        .unwrap();
    fx.sched.tick(old_due).await;
    none(&fx.queued());

    assert_eq!(apply_changes(&fx.db(), &fx.sched, old_due).unwrap(), 1);
    let new_due = fx.stored(name)[0].unwrap();
    assert!(new_due > old_due);
    fx.sched.tick(new_due).await;
    assert_eq!(fx.types(), ["backup.run"]);
}

#[tokio::test]
async fn a_legacy_user_schedule_fires_its_persisted_slot_with_a_durable_incarnation() {
    use crate::cron::row::get_row;
    use crate::cron::user::SCHEDULE_ACTION;

    let fx = Fx::new();
    let name = "legacy";
    let schedule = "* * * * *";
    fx.add(
        name,
        schedule,
        SCHEDULE_ACTION,
        &json!({
            "title": "Digest",
            "profile": "documentalist",
            "prompt": "Summarise the work."
        }),
    );
    let due = trigger(schedule).unwrap().next_epoch(T0, None).unwrap();
    fx.leave(name, schedule, due);
    assert_eq!(
        get_row(&fx.db(), KEY, name).unwrap().schedule_incarnation,
        None
    );
    reconcile(&fx.db(), &fx.sched, due + 1.0).unwrap();
    let incarnation = get_row(&fx.db(), KEY, name)
        .unwrap()
        .schedule_incarnation
        .unwrap();

    fx.sched.tick(due + 1.0).await;
    let queued = fx.queued();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].1, SCHEDULE_ACTION);
    assert_eq!(queued[0].2["_schedule_incarnation"], incarnation);
}

#[tokio::test]
async fn an_event_can_fire_a_recreated_user_schedule_before_the_feed_applies() {
    use crate::cron::user::{self, Author, RepoLookup};
    use overlord_core::exec::FakeExec;

    let fx = Fx::new();
    let draft = digest_draft("digest");
    let exec = FakeExec::new();
    let repos = RepoLookup {
        exec: &exec,
        env: &fx.world.env,
    };
    user::add(&fx.db, repos, KEY, &draft, &Author::User, T0)
        .await
        .unwrap();
    fx.apply();
    let old = fire(&fx.db, KEY, "digest", &fx.deps())
        .await
        .unwrap()
        .unwrap();
    user::remove(&fx.db(), KEY, "digest").unwrap();
    user::add(&fx.db, repos, KEY, &draft, &Author::User, T0)
        .await
        .unwrap();
    assert_eq!(fx.sched.fire_now("digest").await, 1);
    let queued = fx.queued();
    assert_eq!(queued.len(), 2);
    assert_eq!(queued[0].0, old);
    assert_eq!(
        fx.sched.fire_now("digest").await,
        0,
        "the current run is already pending"
    );
}

/// `run.test.ts`'s `beforeEach`: a workspace with the supervisor's row.
fn run_fx() -> Fx {
    let fx = Fx::new();
    insert_cron(&fx.db(), "supervisor-pass", "supervisor.pass");
    fx
}

fn stub(result: Result<Value, &'static str>) -> JobHandler {
    handler(move |_p: JobPayload, _d: JobDeps| {
        let result = result.clone();
        async move { result.map_err(Error::internal) }
    })
}

/// TS's `job(action, handler)`: register the handler, work the queue once.
async fn job(fx: &Fx, action: &'static str, result: Result<Value, &'static str>) {
    let deps = JobDeps {
        db: Arc::clone(&fx.db),
        notify: Arc::new(crate::notice::RecordingNotify::default()),
        env: fx.world.env.clone(),
        clock: Arc::new(fx.clock.clone()),
        rpc: Arc::new(FakeHost::down()),
    };
    let tables = JobTables::unchecked(vec![(action, stub(result))]);
    let opts = WorkOpts {
        block: None,
        claim_idle: Duration::ZERO,
        filter: ClaimFilter {
            batch: Some(1),
            ..ClaimFilter::default()
        },
    };
    work_once(&deps, &tables, "c1", &opts, &|| false)
        .await
        .unwrap();
}

fn pass(fx: &Fx, now: f64) -> Value {
    serde_json::to_value(job_run(&fx.db(), KEY, JobName::Supervisor, now).unwrap()).unwrap()
}

fn phase(v: &Value) -> &str {
    v["phase"].as_str().unwrap()
}

#[tokio::test]
async fn job_run_never_ran_then_queued_by_a_click_running_once_its_job_woke_done_once_its_end_is_recorded()
 {
    let fx = run_fx();
    assert_eq!(phase(&pass(&fx, T0)), "never");
    fire(&fx.db, KEY, "supervisor-pass", &fx.deps())
        .await
        .unwrap();
    assert_eq!(phase(&pass(&fx, T0)), "queued");
    job(
        &fx,
        "supervisor.pass",
        Ok(json!({ "summary": "woke: supervisor" })),
    )
    .await;
    let done = pass(&fx, T0 + 1.0);
    assert_eq!(done["detail"], "woke: supervisor");
}

#[tokio::test]
async fn job_run_a_run_with_nothing_to_do_is_done_at_once_with_what_the_job_said() {
    let fx = run_fx();
    fire(&fx.db, "/test/workspace", "supervisor-pass", &fx.deps())
        .await
        .unwrap();
    job(
        &fx,
        "supervisor.pass",
        Ok(json!({ "summary": "nothing to report" })),
    )
    .await;
    let run = pass(&fx, T0 + 1.0);
    assert_eq!(run["detail"], "nothing to report");
    assert_eq!(phase(&run), "done");
}

#[tokio::test]
async fn job_run_a_failed_job_is_an_error_with_the_handlers_words_until_a_later_run_ends() {
    let fx = run_fx();
    fire(&fx.db, KEY, "supervisor-pass", &fx.deps())
        .await
        .unwrap();
    job(&fx, "supervisor.pass", Err("github 502")).await;
    let run = pass(&fx, T0 + 1.0);
    assert_eq!(run["detail"], "github 502");
    assert_eq!(phase(&run), "error");
    mark_end(&fx.db(), KEY, JobName::Supervisor, T0 + 1.0).unwrap();
    assert_eq!(phase(&pass(&fx, T0 + 2.0)), "done");
}

#[tokio::test]
async fn a_second_run_stays_queued_even_if_its_predecessor_failed_at_the_same_time() {
    let fx = run_fx();
    fire(&fx.db, KEY, "supervisor-pass", &fx.deps())
        .await
        .unwrap();
    job(&fx, "supervisor.pass", Err("previous failure")).await;
    assert_eq!(phase(&pass(&fx, T0)), "error");

    fire(&fx.db, KEY, "supervisor-pass", &fx.deps())
        .await
        .unwrap();
    assert_eq!(phase(&pass(&fx, T0)), "queued");

    job(&fx, "supervisor.pass", Ok(json!({ "summary": "done" }))).await;
    let run = pass(&fx, T0);
    assert_eq!(phase(&run), "done");
    assert_eq!(run["detail"], "done");
}

#[tokio::test]
async fn an_older_delivery_cannot_answer_for_the_new_queued_run() {
    let fx = run_fx();
    for _ in 0..2 {
        fire(&fx.db, KEY, "supervisor-pass", &fx.deps())
            .await
            .unwrap();
    }
    job(
        &fx,
        "supervisor.pass",
        Ok(json!({ "summary": "older delivery" })),
    )
    .await;
    assert_eq!(phase(&pass(&fx, T0)), "queued");

    job(
        &fx,
        "supervisor.pass",
        Ok(json!({ "summary": "new delivery" })),
    )
    .await;
    let run = pass(&fx, T0);
    assert_eq!(phase(&run), "done");
    assert_eq!(run["detail"], "new delivery");
}

#[tokio::test]
async fn job_run_a_run_whose_last_end_is_older_than_two_periods_is_stale() {
    let fx = run_fx();
    mark_end(&fx.db(), KEY, JobName::Supervisor, T0 - 3600.0).unwrap();
    assert_eq!(phase(&pass(&fx, T0)), "stale");
    assert_eq!(phase(&pass(&fx, T0 - 3600.0 + 60.0)), "done");
    let phases = [
        RunPhase::Never,
        RunPhase::Queued,
        RunPhase::Running,
        RunPhase::Done,
        RunPhase::Error,
        RunPhase::Stale,
    ];
    assert_eq!(
        phases.map(RunPhase::name),
        ["never", "queued", "running", "done", "error", "stale"]
    );
}

#[tokio::test]
async fn an_enqueue_failure_is_the_runs_error() {
    let fx = run_fx();
    fx.db()
        .conn()
        .execute(
            "UPDATE crons SET action='nope' WHERE name='supervisor-pass'",
            [],
        )
        .unwrap();
    assert_eq!(
        fire(&fx.db, KEY, "supervisor-pass", &fx.deps())
            .await
            .unwrap(),
        None
    );
    let run = pass(&fx, T0);
    assert_eq!(phase(&run), "error");
    assert!(
        run["detail"]
            .as_str()
            .unwrap()
            .starts_with("enqueue failed: unknown job type 'nope'"),
        "{run}"
    );
}

// ── the supervisor seed ──

const LIVE: &str = "/test/supervisor-live";
const STOPPED: &str = "/test/supervisor-stopped";

fn supervisor_seed() -> CronSeed {
    let spec = job_spec(JobName::Supervisor);
    CronSeed {
        name: spec.cron.to_owned(),
        schedule: spec.schedule.to_owned(),
        action: spec.action.to_owned(),
        args: Map::new(),
    }
}

fn seeded_db() -> Db {
    let db = overlord_db::testdb();
    for key in [LIVE, STOPPED] {
        init_workspace(
            &db,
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
    db.conn()
        .execute(
            "UPDATE workspaces SET stopped_ts=? WHERE key=?",
            rusqlite::params![T0, STOPPED],
        )
        .unwrap();
    db
}

fn pass_row(db: &Db, key: &str) -> Option<(String, i64, String)> {
    db.conn()
        .query_row(
            "SELECT action, enabled, schedule FROM crons WHERE workspace=? AND name=?",
            [key, "supervisor-pass"],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
}

fn states(pairs: &[(&str, &'static str)]) -> BTreeMap<String, &'static str> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
}

#[test]
fn seed_gives_a_live_workspace_the_per_minute_pass_and_a_stopped_one_nothing() {
    let db = seeded_db();
    assert_eq!(
        ensure_live_cron(&db, &supervisor_seed(), T0).unwrap(),
        states(&[(LIVE, "added")])
    );
    assert_eq!(
        pass_row(&db, LIVE),
        Some(("supervisor.pass".to_owned(), 1, "* * * * *".to_owned()))
    );
    assert_eq!(pass_row(&db, STOPPED), None);
}

#[test]
fn seed_leaves_a_row_already_there_as_it_is_disabled_included() {
    let db = seeded_db();
    ensure_live_cron(&db, &supervisor_seed(), T0).unwrap();
    db.conn()
        .execute(
            "UPDATE crons SET enabled=0, schedule='*/5 * * * *' WHERE workspace=? AND name=?",
            [LIVE, "supervisor-pass"],
        )
        .unwrap();
    assert_eq!(
        ensure_live_cron(&db, &supervisor_seed(), T0).unwrap(),
        states(&[(LIVE, "present")])
    );
    assert_eq!(
        pass_row(&db, LIVE),
        Some(("supervisor.pass".to_owned(), 0, "*/5 * * * *".to_owned()))
    );
}

#[test]
fn seed_gives_a_stopped_workspace_its_row_once_it_is_recorded_again() {
    let db = seeded_db();
    init_workspace(
        &db,
        STOPPED,
        "Lead",
        T0 + 1.0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    assert_eq!(
        ensure_live_cron(&db, &supervisor_seed(), T0).unwrap(),
        states(&[(LIVE, "added"), (STOPPED, "added")])
    );
}

#[test]
fn ensure_cron_rows_seeds_the_named_workspaces_once() {
    let db = seeded_db();
    let both = [LIVE.to_owned(), STOPPED.to_owned()];
    assert_eq!(
        ensure_cron_rows(&db, &both, &supervisor_seed(), T0).unwrap(),
        states(&[(LIVE, "added"), (STOPPED, "added")])
    );
    assert_eq!(
        ensure_cron_rows(&db, &both, &supervisor_seed(), T0).unwrap(),
        states(&[(LIVE, "present"), (STOPPED, "present")])
    );
}

// ── the host-wide rows ──

fn host_seed(name: &str, schedule: &str, action: &str) -> CronSeed {
    CronSeed {
        name: name.to_owned(),
        schedule: schedule.to_owned(),
        action: action.to_owned(),
        args: Map::new(),
    }
}

fn workspace(db: &Db, key: &str, created: f64) {
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![key, created, created],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES (?1, 'Q', 'lead', 1, ?2)",
            rusqlite::params![key, created],
        )
        .unwrap();
}

#[test]
fn a_laptop_holding_only_one_workspace_seeds_the_advisor_and_the_artifact_cleaner_there_no_backup()
{
    let db = overlord_db::testdb();
    let env = World::new().env;
    workspace(&db, "/laptop/workspace", 100.0);
    let backup = host_seed("backup", "7 * * * *", "backup.run");
    assert!(
        ensure_host_cron(&db, "/perso/overlord", &backup, 1000.0)
            .unwrap()
            .contains("not added: no workspace /perso/overlord")
    );
    let artifacts = host_seed("artifacts-clean", "17 * * * *", "artifacts.clean");
    let upgrade = host_seed("upgrade-advise", "*/5 * * * *", "upgrade.advise");
    let at = |name: &str| host_workspace(&db, &env, name).unwrap();
    assert_eq!(
        ensure_host_cron(&db, &at("OVERLORD_ARTIFACTS_WORKSPACE"), &artifacts, 1000.0).unwrap(),
        "added"
    );
    assert_eq!(
        ensure_host_cron(&db, &at("OVERLORD_UPGRADE_WORKSPACE"), &upgrade, 1000.0).unwrap(),
        "added"
    );
    let mut stmt = db
        .conn()
        .prepare("SELECT name, workspace FROM crons ORDER BY name")
        .unwrap();
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        [
            ("artifacts-clean".to_owned(), "/laptop/workspace".to_owned()),
            ("upgrade-advise".to_owned(), "/laptop/workspace".to_owned())
        ]
    );
}

#[test]
fn host_rows_seed_once_per_host_a_workspace_created_later_gets_no_second_one() {
    let db = overlord_db::testdb();
    let env = World::new().env;
    workspace(&db, "/laptop/workspace", 100.0);
    let artifacts = host_seed("artifacts-clean", "17 * * * *", "artifacts.clean");
    let upgrade = host_seed("upgrade-advise", "*/5 * * * *", "upgrade.advise");
    let at = |db: &Db, name: &str| host_workspace(db, &env, name).unwrap();
    ensure_host_cron(
        &db,
        &at(&db, "OVERLORD_ARTIFACTS_WORKSPACE"),
        &artifacts,
        1000.0,
    )
    .unwrap();
    ensure_host_cron(
        &db,
        &at(&db, "OVERLORD_UPGRADE_WORKSPACE"),
        &upgrade,
        1000.0,
    )
    .unwrap();
    workspace(&db, "/perso/overlord", 200.0);
    assert_eq!(
        ensure_host_cron(
            &db,
            &at(&db, "OVERLORD_ARTIFACTS_WORKSPACE"),
            &artifacts,
            2000.0
        )
        .unwrap(),
        "present"
    );
    assert_eq!(
        ensure_host_cron(
            &db,
            &at(&db, "OVERLORD_UPGRADE_WORKSPACE"),
            &upgrade,
            2000.0
        )
        .unwrap(),
        "present"
    );
    let mut stmt = db
        .conn()
        .prepare("SELECT DISTINCT workspace FROM crons")
        .unwrap();
    let rows: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows, ["/laptop/workspace"]);
}

#[test]
fn ensure_host_cron_seeds_missing_rows_and_names_a_missing_workspace() {
    let db = overlord_db::testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let backup = host_seed("backup", "7 * * * *", "backup.run");
    assert_eq!(
        ensure_host_cron(&db, "/missing/workspace", &backup, T0).unwrap(),
        "not added: no workspace /missing/workspace in the db"
    );
    assert_eq!(ensure_host_cron(&db, KEY, &backup, T0).unwrap(), "added");
    assert_eq!(ensure_host_cron(&db, KEY, &backup, T0).unwrap(), "present");
}

// ── the settings slot and the pause seam ──

#[test]
fn the_schedules_rows_are_two_per_schedule_in_ts_order_and_write_through_the_cron_verbs() {
    let fx = Fx::new();
    fx.add(
        "nightly",
        "0 3 * * *",
        "backup.run",
        &json!({ "to": ["S"] }),
    );
    set_enabled(&fx.db(), KEY, "nightly", false, T0).unwrap();
    let rows = cron_rows(&fx.db(), KEY).unwrap();
    assert_eq!(rows.len(), 2);
    let json = serde_json::to_value(&rows).unwrap();
    assert_eq!(
        json[0],
        json!({
            "applies": "live",
            "control": { "k": "text" },
            "id": "cron.nightly",
            "label": "nightly",
            "note": "queues backup.run",
            "section": "Automation",
            "set": ["cron", "add", "--project", KEY, "--name", "nightly", "--schedule", "{value}",
                    "--action", "backup.run", "--args", "{\"to\":[\"S\"]}"],
            "source": "crons.schedule",
            "value": "0 3 * * *",
        })
    );
    assert_eq!(
        json[1],
        json!({
            "applies": "live",
            "control": { "k": "switch" },
            "id": "cron.nightly.enabled",
            "label": "nightly enabled",
            "note": "off: overlordd skips it; on: it fires at its next slot",
            "section": "Automation",
            "source": "crons.enabled",
            "toggle": {
                "enabled": false,
                "off": ["cron", "disable", "--project", KEY, "--name", "nightly"],
                "on": ["cron", "enable", "--project", KEY, "--name", "nightly"],
            },
            "value": "off",
        })
    );
}

#[test]
fn set_enabled_pauses_a_row_and_answers_the_schedulers_word() {
    let fx = Fx::new();
    fx.add("scan", "0 * * * *", "backup.run", &json!({}));
    let said = SetEnabled.pause(&fx.db(), KEY, "scan", T0).unwrap();
    assert_eq!(said, "published");
    let row = format_row(&crate::cron::row::get_row(&fx.db(), KEY, "scan").unwrap()).unwrap();
    assert_eq!(row["enabled"], false);
    let e = SetEnabled.pause(&fx.db(), KEY, "nope", T0).unwrap_err();
    assert_eq!(message(&e), "no cron 'nope' in workspace '/test/workspace'");
}
