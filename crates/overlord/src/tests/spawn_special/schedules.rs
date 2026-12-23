//! A user schedule's run (`cron::dispatch`): `schedule run` queues the `schedule.dispatch` job through the scheduler's
//! own firing, and the job dispatches the ticket through the normal dispatch path, onto a fresh session of the
//! schedule's role and model, recording the run; a dispatch that fails is recorded too and never retried.

use super::*;
use crate::cron::dispatch::dispatch_schedule;
use crate::cron::row::{SCHEDULE_INCARNATION, SCHEDULE_INCARNATION_PATH, find_row};
use crate::cron::scheduler::FireDeps;
use crate::cron::user::{
    self, Author, RepoLookup, SCHEDULE_ACTION, ScheduleDraft, ScheduleRunStatus,
};
use crate::jobs::queue::{ClaimFilter, WorkOpts, requeue, work_once};
use crate::jobs::{JobDeps, JobPayload, JobTables, handler};
use crate::swarm::worktree::{WORKTREE_COMMAND, WORKTREES_ROOT};
use crate::tests::schedules::{OnExec, clone_at};
use overlord_core::exec::FakeExec;
use overlord_core::{FakeClock, RealExec};

const SCHEDULE_MODEL: &str = "openai-codex/gpt-6.2-sol:persistent";

fn schedule_fx() -> Fx {
    let mut fx = Fx::new();
    with_schedule_catalog(&mut fx);
    fx
}

fn with_schedule_catalog(fx: &mut Fx) {
    let catalog = fx.world.root().join("schedule-models.json");
    std::fs::write(
        &catalog,
        r#"{"models":[
            {"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]},
            {"provider":"openai-codex","id":"gpt-6.2-sol:auto"},
            {"provider":"openrouter","id":"deepseek/deepseek-v4.1-flash-1017"}
        ],"efforts":{
            "openai-codex/gpt-6.2-sol":["persistent","auto"],
            "openai-codex/gpt-6.2-sol:auto":[],
            "openrouter/deepseek/deepseek-v4.1-flash-1017":[]
        }}"#,
    )
    .unwrap();
    fx.swarm.env = fx
        .swarm
        .env
        .clone()
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
}

fn add(fx: &Fx, name: &str, profile: &str) {
    add_in(fx, name, profile, None);
}

/// Add the user's schedule `name` of role `profile` working in `repo`, resolved through real `git` over the swarm's
/// environment.
fn add_in(fx: &Fx, name: &str, profile: &str, repo: Option<&str>) {
    add_on(&fx.swarm, name, profile, repo);
}

fn add_on(s: &Swarm, name: &str, profile: &str, repo: Option<&str>) {
    let exec = RealExec::new(s.env.clone());
    // The catalog override is a local file; no provider process needs to be awaited in this fixture.
    futures_util::FutureExt::now_or_never(user::add(
        &s.db,
        RepoLookup {
            exec: &exec,
            env: &s.env,
        },
        KEY,
        &ScheduleDraft {
            title: "Summarise yesterday's merged PRs".to_owned(),
            name: Some(name.to_owned()),
            schedule: "0 9 * * 1-5".to_owned(),
            profile: profile.to_owned(),
            model: Some(SCHEDULE_MODEL.to_owned()),
            prompt: "Read yesterday's merged pull requests and write a one-page summary."
                .to_owned(),
            repo: repo.map(str::to_owned),
            enabled: true,
        },
        &Author::User,
        T,
    ))
    .unwrap()
    .unwrap();
}

/// The fixture with clones `app` and `site` under its code root and its worktrees under its own root: the clone of
/// `app`.
fn with_clones(fx: &mut Fx) -> std::path::PathBuf {
    let root = fx.world.root().canonicalize().unwrap();
    let code = root.join("code");
    let app = clone_at(&code, "app", None);
    clone_at(&code, "site", None);
    fx.swarm.env = fx
        .swarm
        .env
        .clone()
        .with("OVERLORD_CODE_ROOTS", code.to_string_lossy())
        .with(WORKTREES_ROOT, root.join("worktrees").to_string_lossy())
        .with(
            "OVERLORD_DAEMON_CONFIG",
            root.join("overlordd.json").to_string_lossy(),
        )
        .without(WORKTREE_COMMAND);
    app
}

/// Run `name` now: the payload of the job it queued.
async fn run_now(fx: &Fx, name: &str) -> JobPayload {
    let deps = FireDeps {
        clock: Arc::new(FakeClock::new(T)),
    };
    let (_, job) = user::run_now(&fx.swarm.db, KEY, name, &Author::User, &deps)
        .await
        .unwrap();
    queued_schedule_payload(&fx.db(), &job)
}

fn queued_schedule_payload(db: &Db, job: &str) -> JobPayload {
    let (kind, payload): (String, String) = db
        .conn()
        .query_row(
            "SELECT type, payload FROM jobs WHERE id = ?",
            [job.parse::<i64>().unwrap()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, SCHEDULE_ACTION);
    let mut payload: JobPayload = serde_json::from_str(&payload).unwrap();
    payload.insert("job".to_owned(), Value::from(job));
    payload
}

#[tokio::test]
async fn a_run_dispatches_its_ticket_on_the_schedule_s_role_and_model_and_records_it() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let payload = run_now(&fx, "digest").await;
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let session = out["session"].as_str().unwrap().to_owned();
    assert_eq!(out["ticket"], json!("digest-20270115-0900"));

    let ticket = crate::store::tickets::record_of(&fx.db(), KEY, "digest-20270115-0900").unwrap();
    assert_eq!(ticket.title, "Summarise yesterday's merged PRs");
    assert_eq!(ticket.session.as_deref(), Some(session.as_str()));
    let row = crate::store::sessions::read_session(&fx.db(), KEY, &session)
        .unwrap()
        .unwrap();
    assert_eq!(row.profile, Some(Profile::Documentalist));
    assert_eq!(row.model.as_deref(), Some("openai-codex/gpt-6.2-sol"));
    assert_eq!(row.model_effort.as_deref(), Some("persistent"));
    assert_eq!(fx.specs()[0]["model"], "openai-codex/gpt-6.2-sol");
    assert_eq!(fx.specs()[0]["thinking"], "persistent");

    let runs = user::runs(&fx.db(), KEY, "digest", 20).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (
            runs[0].status,
            runs[0].ticket.as_deref(),
            runs[0].session.as_deref(),
            runs[0].error.as_deref()
        ),
        (
            ScheduleRunStatus::Dispatched,
            Some("digest-20270115-0900"),
            Some(session.as_str()),
            None
        )
    );

    let again = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    assert_eq!(
        again["ticket"],
        json!("digest-20270115-0900-2"),
        "a taken slug gets a suffix"
    );
}

#[tokio::test]
async fn a_saved_schedule_run_keeps_its_pair_when_literal_catalog_ids_change() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    add(&fx, "legacy", "documentalist");
    {
        let db = fx.db();
        db.conn()
            .execute(
                "UPDATE crons SET args=json_remove(args, '$.model_choice') WHERE workspace=? AND name='legacy'",
                [KEY],
            )
            .unwrap();
    }
    let exec = FakeExec::new();
    let literal = "openai-codex/gpt-6.2-sol:auto";
    user::add(
        &fx.swarm.db,
        RepoLookup {
            exec: &exec,
            env: &fx.swarm.env,
        },
        KEY,
        &ScheduleDraft {
            title: "Literal model".to_owned(),
            name: Some("literal".to_owned()),
            schedule: "0 9 * * 1-5".to_owned(),
            profile: "documentalist".to_owned(),
            model: Some(literal.to_owned()),
            prompt: "Read yesterday's merged pull requests.".to_owned(),
            repo: None,
            enabled: true,
        },
        &Author::User,
        T,
    )
    .await
    .unwrap();

    let digest = run_now(&fx, "digest").await;
    let legacy = run_now(&fx, "legacy").await;
    let removed = run_now(&fx, "literal").await;
    std::fs::write(
        fx.world.root().join("schedule-models.json"),
        r#"{"models":[
            {"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent","auto"]},
            {"provider":"openai-codex","id":"gpt-6.2-sol:persistent"}
        ],"efforts":{
            "openai-codex/gpt-6.2-sol":["persistent","auto"],
            "openai-codex/gpt-6.2-sol:persistent":[]
        }}"#,
    )
    .unwrap();

    let refused = dispatch_schedule(&fx.swarm, &exec, &removed).await.unwrap();
    let error = refused["error"].as_str().unwrap();
    assert!(
        error.contains("unknown model") && error.contains(literal),
        "{refused}"
    );
    assert!(fx.specs().is_empty());
    assert_eq!(
        user::runs(&fx.db(), KEY, "literal", 1).unwrap()[0].status,
        ScheduleRunStatus::Failed,
    );

    for (payload, model, thinking) in [
        (&digest, "openai-codex/gpt-6.2-sol", Some("persistent")),
        (&legacy, SCHEDULE_MODEL, None),
    ] {
        let out = dispatch_schedule(&fx.swarm, &exec, payload).await.unwrap();
        let session = out["session"].as_str().unwrap();
        let row = crate::store::sessions::read_session(&fx.db(), KEY, session)
            .unwrap()
            .unwrap();
        assert_eq!(row.model.as_deref(), Some(model));
        assert_eq!(row.model_effort.as_deref(), thinking);
    }
}

#[tokio::test]
async fn a_schedule_without_a_model_uses_the_roles_provider_and_effort_at_run_time() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let exec = FakeExec::new();
    user::edit(
        &fx.swarm.db,
        RepoLookup {
            exec: &exec,
            env: &fx.swarm.env,
        },
        KEY,
        "digest",
        &user::ScheduleChange {
            model: Some(None),
            ..user::ScheduleChange::default()
        },
        &Author::User,
        T,
    )
    .await
    .unwrap();
    let payload = run_now(&fx, "digest").await;
    assert!(payload.get("model").is_none_or(Value::is_null));

    crate::role_models::write_role_model(
        &fx.db(),
        KEY,
        Profile::Documentalist,
        &crate::role_models::RoleModel {
            model: Some("openai-codex/gpt-6.2-sol".to_owned()),
            effort: Some("auto".to_owned()),
        },
        T,
    )
    .unwrap();
    let result = dispatch_schedule(&fx.swarm, &exec, &payload).await.unwrap();
    assert!(result["session"].is_string(), "{result}");
    assert_eq!(fx.specs()[0]["model"], "openai-codex/gpt-6.2-sol");
    assert_eq!(fx.specs()[0]["thinking"], "auto");
}

#[tokio::test]
async fn the_queued_schedule_refuses_a_model_whose_effort_went_away_without_starting_a_ticket() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let payload = run_now(&fx, "digest").await;
    std::fs::write(
        fx.world.root().join("schedule-models.json"),
        r#"{"efforts":{"openai-codex/gpt-6.2-sol":["high"]}}"#,
    )
    .unwrap();

    let result = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let error = result["error"].as_str().unwrap();
    assert!(
        error.contains("openai-codex/gpt-6.2-sol") && error.contains("persistent"),
        "{error}"
    );
    assert!(fx.specs().is_empty());
    assert_eq!(
        fx.count("SELECT count(*) FROM subjects WHERE workspace=?", [KEY]),
        0
    );
    let runs = user::runs(&fx.db(), KEY, "digest", 20).unwrap();
    assert_eq!(runs[0].status, ScheduleRunStatus::Failed);
    assert_eq!(runs[0].error.as_deref(), Some(error));
}

#[tokio::test]
async fn two_runs_of_one_minute_running_at_once_get_two_tickets_not_a_failure() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let payload = run_now(&fx, "digest").await;
    let exec = FakeExec::new();
    let (a, b) = tokio::join!(
        dispatch_schedule(&fx.swarm, &exec, &payload),
        dispatch_schedule(&fx.swarm, &exec, &payload)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!(
        a.get("error").is_none() && b.get("error").is_none(),
        "{a} {b}"
    );
    let mut tickets = [a["ticket"].as_str().unwrap(), b["ticket"].as_str().unwrap()];
    tickets.sort_unstable();
    assert_eq!(tickets, ["digest-20270115-0900", "digest-20270115-0900-2"]);
}

#[tokio::test]
async fn a_worker_run_dispatches_into_the_schedule_s_clone_not_the_workspace_s() {
    let mut fx = schedule_fx();
    let app = with_clones(&mut fx);
    add_in(&fx, "fixes", "worker", Some("app"));
    let payload = run_now(&fx, "fixes").await;
    let exec = RealExec::new(fx.swarm.env.clone());
    let out = dispatch_schedule(&fx.swarm, &exec, &payload).await.unwrap();
    assert_eq!(out["ticket"], json!("fixes-20270115-0900"), "{out}");
    let ticket = crate::store::tickets::record_of(&fx.db(), KEY, "fixes-20270115-0900").unwrap();
    let worktree = fx
        .world
        .root()
        .canonicalize()
        .unwrap()
        .join("worktrees/app/fixes-20270115-0900");
    assert_eq!(
        (
            ticket.repo.as_deref(),
            ticket.worktree.as_deref(),
            ticket.branch.as_deref()
        ),
        (
            app.to_str(),
            worktree.to_str(),
            Some("feat/fixes-20270115-0900")
        )
    );
    assert!(worktree.join(".git").exists(), "the worktree is cut");
}

#[tokio::test]
async fn a_dispatch_that_fails_is_recorded_and_answered_without_an_error_for_the_queue() {
    let mut fx = schedule_fx();
    let app = with_clones(&mut fx);
    add_in(&fx, "fixes", "worker", Some(&app.to_string_lossy()));
    std::fs::remove_dir_all(&app).unwrap();
    let payload = run_now(&fx, "fixes").await;
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let error = out["error"].as_str().unwrap();
    assert!(
        error.contains("no such directory"),
        "the clone is gone since the schedule was written: {out}"
    );
    let runs = user::runs(&fx.db(), KEY, "fixes", 20).unwrap();
    assert_eq!(
        (
            runs[0].status,
            runs[0].ticket.as_deref(),
            runs[0].error.as_deref()
        ),
        (ScheduleRunStatus::Failed, None, Some(error))
    );
}

#[tokio::test]
async fn a_generic_schedule_runs_with_no_repository_and_an_unknown_role_is_refused() {
    let fx = schedule_fx();
    let refused = user::add(
        &fx.swarm.db,
        RepoLookup {
            exec: &FakeExec::new(),
            env: &fx.swarm.env,
        },
        KEY,
        &ScheduleDraft {
            title: "Free disk space".to_owned(),
            name: Some("free-disk".to_owned()),
            schedule: "0 3 * * *".to_owned(),
            profile: "generic".to_owned(),
            model: None,
            prompt: "Free disk space.".to_owned(),
            repo: None,
            enabled: true,
        },
        &Author::User,
        T,
    )
    .await
    .unwrap_err();
    assert!(
        refused.message().contains("no ticket role") && refused.message().contains("generic"),
        "{refused}"
    );
    make_generic(&fx);
    add(&fx, "free-disk", "generic");
    let roles = user::roles(&fx.swarm.env, &fx.swarm.db, KEY).await.unwrap();
    let generic = roles.iter().find(|r| r.id == "generic").unwrap();
    assert_eq!(generic.about, "runs a task: no repository, no pull request");
    let payload = run_now(&fx, "free-disk").await;
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let session = out["session"].as_str().unwrap();
    assert_eq!(
        crate::roles::session_role_name(&fx.db(), KEY, session)
            .unwrap()
            .as_deref(),
        Some("generic"),
        "{out}"
    );
    let row = crate::store::sessions::read_session(&fx.db(), KEY, session)
        .unwrap()
        .unwrap();
    assert_eq!(row.model.as_deref(), Some("openai-codex/gpt-6.2-sol"));
    assert_eq!(row.model_effort.as_deref(), Some("persistent"));
    let removed = crate::roles::remove(&fx.db(), KEY, "generic").unwrap_err();
    assert!(removed.message().contains(session), "{removed}");
}

#[tokio::test]
async fn a_queued_run_cannot_dispatch_after_a_same_clock_recreation() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let payload = run_now(&fx, "digest").await;
    user::remove(&fx.db(), KEY, "digest").unwrap();
    add(&fx, "digest", "documentalist");

    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    assert!(out.get("error").is_some(), "{out}");
    assert_eq!(
        fx.count("SELECT count(*) FROM subjects WHERE workspace=?", [KEY]),
        0
    );
    assert!(user::show(&fx.db(), KEY, "digest").unwrap().runs.is_empty());
}

#[tokio::test]
async fn an_admitted_run_finishing_after_recreation_does_not_update_the_successor() {
    let mut fx = schedule_fx();
    let app = with_clones(&mut fx);
    add_in(&fx, "digest", "documentalist", app.to_str());
    run_now(&fx, "digest").await;

    let swarm = fx.swarm.clone();
    let tables = JobTables::unchecked(vec![(
        SCHEDULE_ACTION,
        handler(move |payload, _| {
            let swarm = swarm.clone();
            async move {
                let exec = OnExec::new(RealExec::new(swarm.env.clone()), || {
                    user::remove(&swarm.db(), KEY, "digest").unwrap();
                    add_on(&swarm, "digest", "documentalist", None);
                });
                dispatch_schedule(&swarm, &exec, &payload).await
            }
        }),
    )]);
    let deps = JobDeps {
        db: Arc::clone(&fx.swarm.db),
        notify: Arc::<crate::notice::RecordingNotify>::clone(&fx.notices),
        env: fx.swarm.env.clone(),
        clock: Arc::new(FakeClock::new(T)),
        rpc: Arc::new(FakeHost::down()),
    };
    let opts = WorkOpts {
        block: None,
        claim_idle: Duration::ZERO,
        filter: ClaimFilter {
            only: Some(vec![SCHEDULE_ACTION.to_owned()]),
            ..ClaimFilter::default()
        },
    };
    work_once(&deps, &tables, "test", &opts, &|| false)
        .await
        .unwrap();
    let db = fx.db();
    let ticket = crate::store::tickets::record_of(&db, KEY, "digest-20270115-0900").unwrap();
    assert_eq!(ticket.title, "Summarise yesterday's merged PRs");
    let successor = user::show(&db, KEY, "digest").unwrap();
    assert!(successor.runs.is_empty(), "{:?}", successor.runs);
    assert_eq!(successor.last_run, None);
    let result: (Option<String>, Option<f64>) = db
        .conn()
        .query_row(
            "SELECT last_result, last_result_ts FROM crons WHERE workspace=? AND name='digest'",
            [KEY],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(result, (None, None));
}

#[tokio::test]
async fn an_existing_queued_run_keeps_its_snapshot_after_pause_and_edit() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let payload = run_now(&fx, "digest").await;
    user::pause(&fx.db(), KEY, "digest", T).unwrap();
    let edited = user::edit(
        &fx.swarm.db,
        RepoLookup {
            exec: &FakeExec::new(),
            env: &fx.swarm.env,
        },
        KEY,
        "digest",
        &user::ScheduleChange {
            title: Some("New title for later runs".to_owned()),
            ..user::ScheduleChange::default()
        },
        &Author::User,
        T,
    )
    .await
    .unwrap();
    assert!(!edited.enabled);
    let refused = user::run_now(
        &fx.swarm.db,
        KEY,
        "digest",
        &Author::User,
        &FireDeps {
            clock: Arc::new(FakeClock::new(T)),
        },
    )
    .await
    .unwrap_err();
    assert!(refused.message().contains("paused"));

    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let db = fx.db();
    let ticket =
        crate::store::tickets::record_of(&db, KEY, out["ticket"].as_str().unwrap()).unwrap();
    assert_eq!(ticket.title, "Summarise yesterday's merged PRs");
    let schedule = user::show(&db, KEY, "digest").unwrap();
    assert_eq!(schedule.title, "New title for later runs");
    assert_eq!(schedule.runs[0].ticket.as_deref(), out["ticket"].as_str());
}

#[tokio::test]
async fn only_a_provable_legacy_job_survives_a_schedule_edit() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let mut unproven = run_now(&fx, "digest").await;
    let mut proven = run_now(&fx, "digest").await;
    {
        let db = fx.db();
        db.conn()
            .execute(
                "UPDATE crons SET args=json_remove(args, ?1) WHERE workspace=?2 AND name='digest'",
                rusqlite::params![SCHEDULE_INCARNATION_PATH, KEY],
            )
            .unwrap();
        db.conn()
            .execute(
                "UPDATE jobs SET payload=json_remove(payload, ?) WHERE type='schedule.dispatch'",
                [SCHEDULE_INCARNATION_PATH],
            )
            .unwrap();
    }
    for payload in [&mut unproven, &mut proven] {
        payload.remove(SCHEDULE_INCARNATION);
    }

    let exec = FakeExec::new();
    let skipped = dispatch_schedule(&fx.swarm, &exec, &unproven)
        .await
        .unwrap();
    assert!(skipped.get("error").is_some(), "{skipped}");
    user::edit(
        &fx.swarm.db,
        RepoLookup {
            exec: &exec,
            env: &fx.swarm.env,
        },
        KEY,
        "digest",
        &user::ScheduleChange {
            title: Some("New title for later runs".to_owned()),
            ..user::ScheduleChange::default()
        },
        &Author::User,
        T,
    )
    .await
    .unwrap();
    let finished = dispatch_schedule(&fx.swarm, &exec, &proven).await.unwrap();
    assert_eq!(
        finished["ticket"],
        json!("digest-20270115-0900"),
        "{finished}"
    );
    assert_eq!(user::show(&fx.db(), KEY, "digest").unwrap().runs.len(), 1);
}

fn manual_schedule_payload() -> Value {
    json!({
        "key": KEY,
        "cron": "digest",
        "title": "Manually requested summary",
        "profile": "documentalist",
        "prompt": "Write a one-page summary."
    })
}

#[tokio::test]
async fn direct_schedule_job_enqueue_binds_only_the_requested_existing_schedule() {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    let mut fx = Fx::over(Arc::new(Mutex::new(db)), |local| local);
    with_schedule_catalog(&mut fx);
    add(&fx, "digest", "documentalist");
    let enqueue = |payload: &Value| {
        verb_support::Cli::new(&world)
            .args([
                "job",
                "enqueue",
                "--project",
                KEY,
                "--type",
                SCHEDULE_ACTION,
            ])
            .stdin(payload.to_string())
            .run_local()
    };
    let mut payload = manual_schedule_payload();
    payload["key"] = json!("/a-different-workspace");
    let exec = FakeExec::new();

    let accepted = enqueue(&payload);
    assert_eq!(accepted.code, 0, "{}{}", accepted.stdout, accepted.stderr);
    let accepted: Value = serde_json::from_str(&accepted.stdout).unwrap();
    let queued = queued_schedule_payload(&fx.db(), accepted["id"].as_str().unwrap());
    let finished = dispatch_schedule(&fx.swarm, &exec, &queued).await.unwrap();
    let ticket = finished["ticket"].as_str().unwrap();
    let ticket = crate::store::tickets::record_of(&fx.db(), KEY, ticket).unwrap();
    assert_eq!(ticket.title, "Manually requested summary");

    user::remove(&fx.db(), KEY, "digest").unwrap();
    add(&fx, "digest", "documentalist");
    let skipped = dispatch_schedule(&fx.swarm, &exec, &queued).await.unwrap();
    assert!(skipped.get("error").is_some(), "{skipped}");

    let before = fx.count("SELECT count(*) FROM jobs", []);
    let replacement = find_row(&fx.db(), KEY, "digest").unwrap().unwrap();
    payload[SCHEDULE_INCARNATION] = json!(replacement.schedule_incarnation.unwrap());
    let forged = enqueue(&payload);
    assert_ne!(forged.code, 0, "{}{}", forged.stdout, forged.stderr);
    assert!(
        format!("{}{}", forged.stdout, forged.stderr).contains("reserved for the schedule queue")
    );
    payload = manual_schedule_payload();
    payload["cron"] = json!("absent");
    let missing = enqueue(&payload);
    assert_ne!(missing.code, 0, "{}{}", missing.stdout, missing.stderr);
    assert_eq!(fx.count("SELECT count(*) FROM jobs", []), before);
    assert!(user::runs(&fx.db(), KEY, "digest", 20).unwrap().is_empty());
}

/// A previous version left two dead letters. Only original job 73 is witnessed; the other letter's
/// own id is 73, not its original job id.
fn legacy_dead_schedule(fx: &Fx) {
    add(fx, "digest", "documentalist");
    let db = fx.db();
    db.conn()
        .execute(
            "UPDATE crons SET args=json_remove(args, ?1), last_status='queued 73'
             WHERE workspace=?2 AND name='digest'",
            rusqlite::params![SCHEDULE_INCARNATION_PATH, KEY],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO jobs_dead (id, job_id, type, payload, enqueued, dead, error)
             VALUES (11, 73, ?1, ?2, ?3, ?3, 'failed'), (73, 74, ?1, ?2, ?3, ?3, 'failed')",
            rusqlite::params![SCHEDULE_ACTION, manual_schedule_payload().to_string(), T],
        )
        .unwrap();
}

fn retry_schedule_job(fx: &Fx, dead_id: &str) -> JobPayload {
    let db = fx.db();
    let retried = requeue(&db, dead_id, T).unwrap();
    queued_schedule_payload(&db, retried["id"].as_str().unwrap())
}

#[tokio::test]
async fn requeue_before_enrollment_preserves_the_original_schedule_witness() {
    let fx = schedule_fx();
    legacy_dead_schedule(&fx);
    let retried = retry_schedule_job(&fx, "11");
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &retried)
        .await
        .unwrap();
    assert_eq!(out["ticket"], json!("digest-20270115-0900"), "{out}");
}

#[tokio::test]
async fn enrollment_preserves_only_the_witnessed_dead_letter_after_a_new_firing() {
    let fx = schedule_fx();
    legacy_dead_schedule(&fx);
    run_now(&fx, "digest").await; // Enrolls the schedule and replaces its last queued id.
    let exec = FakeExec::new();
    let unproven = retry_schedule_job(&fx, "73");
    let skipped = dispatch_schedule(&fx.swarm, &exec, &unproven)
        .await
        .unwrap();
    assert!(skipped.get("error").is_some(), "{skipped}");

    let proven = retry_schedule_job(&fx, "11");
    let out = dispatch_schedule(&fx.swarm, &exec, &proven).await.unwrap();
    assert_eq!(out["ticket"], json!("digest-20270115-0900"), "{out}");
}

#[tokio::test]
async fn a_legacy_dead_letter_never_rebinds_to_a_same_clock_replacement() {
    for enroll in [false, true] {
        let fx = schedule_fx();
        legacy_dead_schedule(&fx);
        if enroll {
            run_now(&fx, "digest").await;
        }
        user::remove(&fx.db(), KEY, "digest").unwrap();
        add(&fx, "digest", "documentalist");

        let retried = retry_schedule_job(&fx, "11");
        let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &retried)
            .await
            .unwrap();
        assert!(out.get("error").is_some(), "{out}");
        assert_eq!(
            fx.count("SELECT count(*) FROM subjects WHERE workspace=?", [KEY]),
            0
        );
        assert!(user::runs(&fx.db(), KEY, "digest", 20).unwrap().is_empty());
    }
}

#[test]
fn a_schedule_keeps_its_newest_fifty_runs() {
    let fx = schedule_fx();
    add(&fx, "digest", "documentalist");
    let incarnation = find_row(&fx.db(), KEY, "digest")
        .unwrap()
        .unwrap()
        .schedule_incarnation
        .unwrap();
    for i in 0..55_u32 {
        user::record_run(
            &fx.db(),
            KEY,
            "digest",
            incarnation,
            T + f64::from(i),
            &user::RunOutcome::Failed {
                error: format!("run {i}"),
            },
        )
        .unwrap();
    }
    let kept = user::runs(&fx.db(), KEY, "digest", 100).unwrap();
    assert_eq!(kept.len(), 50);
    assert_eq!(kept[0].error.as_deref(), Some("run 54"));
    assert_eq!(kept[49].error.as_deref(), Some("run 5"));
}
