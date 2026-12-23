//! The user's schedules (`cron::user`, `cron::explain`, `overlord schedule`): reading a schedule from words, the
//! authorship rule (an agent's schedule waits, paused, for the user), and the wall between user and system rows. The
//! run a schedule dispatches is `spawn_special/schedules.rs`; the HTTP routes are `api_schedules.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::catalog::CATALOG_ENV;
use crate::config::stored::SCHEDULES_MODEL;
use crate::cron::explain::{CronSource, explain};
use crate::cron::index::{CronRowInput, add as cron_add};
use crate::cron::row::{find_row, format_row};
use crate::cron::scheduler::FireDeps;
use crate::cron::settings::cron_rows;
use crate::cron::user::{self, Author, RepoLookup, SCHEDULE_ACTION, ScheduleChange, ScheduleDraft};
use crate::model::{OneShot, model_failed};
use crate::rpc::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::store::stored::{store_value, store_value_with_choice};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::verb_support;
use overlord_core::exec::{Call, Exec, Ran};
use overlord_core::{Env, Error, FakeClock, RealExec};
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/workspace";
/// 2027-01-15T09:00:00+01:00, a Friday.
const T0: f64 = 1_800_000_000.0;

/// A model that records each `(model, prompt)` and answers `stdout`.
#[derive(Debug, Default)]
struct FakeModel {
    asked: Mutex<Vec<(String, String)>>,
    stdout: String,
}

impl FakeModel {
    fn answering(stdout: &str) -> FakeModel {
        FakeModel {
            asked: Mutex::new(Vec::new()),
            stdout: stdout.to_owned(),
        }
    }

    fn asked(&self) -> Vec<(String, String)> {
        self.asked.lock().unwrap().clone()
    }
}

impl OneShot for FakeModel {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        prompt: &'a str,
        _timeout: Duration,
        _env: &'a Env,
    ) -> BoxFuture<'a, String> {
        self.asked
            .lock()
            .unwrap()
            .push((model.to_owned(), prompt.to_owned()));
        let answer = if self.stdout.is_empty() {
            Err(model_failed("no answer".to_owned()))
        } else {
            Ok(self.stdout.clone())
        };
        Box::pin(async move { answer })
    }
}

/// A clone at `root/<name>` on `main` with one commit and `origin/HEAD` at it, its origin `origin` (none: no
/// remote, so nothing fetches): what a ticket's worktree is cut from. Its real path.
pub(super) fn clone_at(root: &Path, name: &str, origin: Option<&str>) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let exec = RealExec::new(Env::for_tests());
    let git = |args: &[&str]| {
        let mut words = vec![
            "git",
            "-C",
            dir.to_str().unwrap(),
            "-c",
            "user.email=t@w",
            "-c",
            "user.name=t",
        ];
        words.extend_from_slice(args);
        let ran = exec.run(&Call::new(words));
        assert_eq!(ran.code, 0, "git {args:?}: {}", ran.err);
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    if let Some(url) = origin {
        git(&["remote", "add", "origin", url]);
    }
    std::fs::canonicalize(dir).unwrap()
}

/// The workspace (main session Lead, no repository) on a db file in a throwaway state dir, with the system row
/// `backup`, and two clones under its code root: `app` (origin `acme/app`) and `site`.
struct Fx {
    db: Arc<Mutex<Db>>,
    world: World,
    exec: RealExec,
    app: PathBuf,
    site: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let mut world = World::new();
        let code = world.root().join("code");
        let app = clone_at(&code, "app", Some("git@github.com:acme/app.git"));
        let site = clone_at(&code, "site", None);
        world.env = world
            .env
            .clone()
            .with("OVERLORD_CODE_ROOTS", code.to_string_lossy());
        let exec = RealExec::new(world.env.clone());
        std::fs::create_dir_all(world.state_dir()).unwrap();
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        cron_add(
            &db,
            KEY,
            &CronRowInput {
                name: "backup",
                schedule: "0 3 * * *",
                action: "backup.run",
                args: &json!({}),
            },
            T0,
        )
        .unwrap();
        Fx {
            db: Arc::new(Mutex::new(db)),
            world,
            exec,
            app,
            site,
        }
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap()
    }

    fn repos(&self) -> RepoLookup<'_> {
        RepoLookup {
            exec: &self.exec,
            env: &self.world.env,
        }
    }

    fn add(&self, name: &str, who: &Author) -> user::UserSchedule {
        // This fixture does not set a model, so admission is synchronous.
        futures_util::FutureExt::now_or_never(user::add(
            &self.db,
            self.repos(),
            KEY,
            &draft(name),
            who,
            T0,
        ))
        .unwrap()
        .unwrap()
    }

    fn deps() -> FireDeps {
        FireDeps {
            clock: Arc::new(FakeClock::new(T0)),
        }
    }

    /// `overlord <args>` run as `session` (none: the user), its stdout as JSON or its refusal.
    fn cli(&self, session: Option<&str>, args: &[&str], stdin: &str) -> Result<Value, String> {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args).stdin(stdin).approved();
        match session {
            Some(session) => cli.env("OVERLORD_SESSION", session),
            None => cli.env_remove("OVERLORD_SESSION"),
        };
        let out = cli.run();
        if out.code == 0 {
            Ok(serde_json::from_str(out.stdout.trim()).unwrap())
        } else {
            Err(format!("{}{}", out.stdout, out.stderr))
        }
    }
}

fn draft(name: &str) -> ScheduleDraft {
    ScheduleDraft {
        title: "Summarise yesterday's merged PRs".to_owned(),
        name: Some(name.to_owned()),
        schedule: "0 9 * * 1-5".to_owned(),
        profile: "documentalist".to_owned(),
        model: None,
        prompt: "Read yesterday's merged pull requests and write a one-page summary.".to_owned(),
        repo: None,
        enabled: true,
    }
}

fn worker(name: &str, repo: Option<&str>) -> ScheduleDraft {
    ScheduleDraft {
        profile: "worker".to_owned(),
        repo: repo.map(str::to_owned),
        ..draft(name)
    }
}

/// Interleave another operation exactly when the caller reaches its first command.
pub(super) struct OnExec<E, F> {
    inner: E,
    once: Mutex<Option<F>>,
}

impl<E, F> OnExec<E, F> {
    pub(super) fn new(inner: E, once: F) -> Self {
        Self {
            inner,
            once: Mutex::new(Some(once)),
        }
    }
}

impl<E, F> std::fmt::Debug for OnExec<E, F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnExec").finish_non_exhaustive()
    }
}

impl<E: Exec, F: FnOnce() + Send> Exec for OnExec<E, F> {
    fn run(&self, call: &Call) -> Ran {
        if let Some(once) = self.once.lock().unwrap().take() {
            once();
        }
        self.inner.run(call)
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        if let Some(once) = self.once.lock().unwrap().take() {
            once();
        }
        self.inner.run_async(call)
    }
}

fn agent() -> Author {
    Author::Agent("Lead".to_owned())
}

const WEEKDAYS_AT_NINE: [&str; 5] = [
    "2027-01-15T09:00:00+01:00",
    "2027-01-18T09:00:00+01:00",
    "2027-01-19T09:00:00+01:00",
    "2027-01-20T09:00:00+01:00",
    "2027-01-21T09:00:00+01:00",
];

// explain

#[tokio::test]
async fn a_cron_expression_is_kept_as_is_and_no_model_is_asked() {
    let fx = Fx::new();
    let model = FakeModel::default();
    let out = explain(&fx.db, KEY, " 0 9 * * 1-5 ", &model, &fx.world.env, T0)
        .await
        .unwrap();
    assert_eq!(
        (out.schedule.as_str(), out.source, out.words.as_str()),
        ("0 9 * * 1-5", CronSource::Cron, "every weekday at 09:00")
    );
    assert_eq!(out.next, WEEKDAYS_AT_NINE);
    assert_eq!(model.asked(), Vec::<(String, String)>::new());
}

#[tokio::test]
async fn english_words_are_read_by_the_workspace_s_schedules_model_and_previewed_in_paris_time() {
    let fx = Fx::new();
    let selector = "openai-codex/gpt-6.2-sol:persistent";
    store_value(&fx.db(), KEY, SCHEDULES_MODEL, selector, T0).unwrap();
    let env = fx.world.env.clone().with(
        CATALOG_ENV,
        fx.world.root().join("no-catalog.json").to_string_lossy(),
    );
    let model = FakeModel::answering("```json\n{\"cron\": \"0 9 * * 1-5\"}\n```");
    let out = explain(&fx.db, KEY, "every weekday at 9am", &model, &env, T0)
        .await
        .unwrap();
    assert_eq!(
        (out.schedule.as_str(), out.source),
        ("0 9 * * 1-5", CronSource::Model)
    );
    assert_eq!(out.next, WEEKDAYS_AT_NINE);
    let asked = model.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, selector);
    assert!(
        asked[0].1.contains("every weekday at 9am"),
        "{}",
        asked[0].1
    );
    assert!(asked[0].1.contains("Europe/Paris"), "{}", asked[0].1);
}

#[tokio::test]
async fn a_saved_schedules_choice_is_not_sent_after_the_picker_changes_its_meaning() {
    const MODEL: &str = "openai-codex/test-model";
    const SELECTOR: &str = "openai-codex/test-model:high";
    const TEXT: &str = "every weekday at 9am";

    let world = World::new();
    let catalog = world.root().join("schedules-picker.json");
    let list = |efforts| {
        std::fs::write(&catalog, json!({ "efforts": efforts }).to_string()).unwrap();
    };
    let env = world
        .env
        .clone()
        .with(CATALOG_ENV, catalog.to_string_lossy());
    let db = overlord_db::testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    store_value_with_choice(
        &db,
        KEY,
        SCHEDULES_MODEL,
        SELECTOR,
        T0,
        Some(&SessionModel {
            model: MODEL.to_owned(),
            thinking: Some("high".to_owned()),
        }),
    )
    .unwrap();
    let db = Mutex::new(db);
    list(json!({ (MODEL): ["high"] }));
    let model = FakeModel::answering("{\"cron\": \"0 9 * * 1-5\"}");
    let out = explain(&db, KEY, TEXT, &model, &env, T0).await.unwrap();
    assert_eq!(out.schedule, "0 9 * * 1-5");
    assert_eq!(model.asked()[0].0, SELECTOR);

    let model = FakeModel::answering("{\"cron\": \"0 9 * * 1-5\"}");
    for efforts in [
        json!({ (MODEL): ["high"], (SELECTOR): [] }),
        json!({ (MODEL): ["low"] }),
    ] {
        list(efforts);
        let err = explain(&db, KEY, TEXT, &model, &env, T0).await.unwrap_err();
        assert!(matches!(err, Error::Refused { .. }), "{err}");
        assert_eq!(model.asked(), Vec::<(String, String)>::new());
    }
}

#[tokio::test]
async fn schedule_explanation_never_calls_an_extension_model_through_the_bare_print_route() {
    const MODEL: &str = "mimic/from-extension";
    let world = World::new();
    let catalog = world.root().join("schedules-picker.json");
    std::fs::write(
        &catalog,
        json!({"efforts": {(MODEL): ["auto"]}, "bare_efforts": {}}).to_string(),
    )
    .unwrap();
    let env = world
        .env
        .clone()
        .with(CATALOG_ENV, catalog.to_string_lossy());
    let db = overlord_db::testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    let choice = SessionModel {
        model: MODEL.to_owned(),
        thinking: Some("auto".to_owned()),
    };
    store_value_with_choice(
        &db,
        KEY,
        SCHEDULES_MODEL,
        &choice.label(),
        T0,
        Some(&choice),
    )
    .unwrap();
    let fake = FakeModel::answering(r#"{"cron":"0 9 * * *"}"#);
    let error = explain(&Mutex::new(db), KEY, "every day at 9am", &fake, &env, T0)
        .await
        .unwrap_err();
    assert!(error.message().contains(MODEL), "{error}");
    assert_eq!(fake.asked(), Vec::<(String, String)>::new());
}

#[tokio::test]
async fn french_words_are_read_as_well() {
    let fx = Fx::new();
    let model = FakeModel::answering("{\"cron\": \"0 8 * * 1\"}");
    let out = explain(
        &fx.db,
        KEY,
        "tous les lundis à 8h",
        &model,
        &fx.world.env,
        T0,
    )
    .await
    .unwrap();
    assert_eq!(out.words, "every Monday at 08:00");
    assert_eq!(
        out.next.first().map(String::as_str),
        Some("2027-01-18T08:00:00+01:00")
    );
    assert_eq!(out.next.len(), 5);
    assert!(model.asked()[0].1.contains("tous les lundis à 8h"));
}

#[tokio::test]
async fn a_model_answer_that_is_no_valid_cron_is_refused_and_nothing_is_saved() {
    let fx = Fx::new();
    for stdout in [
        "{\"cron\": \"every day at nine\"}",
        "{\"error\": \"no recurring time in that text\"}",
        "I think it is 0 9 * * *",
    ] {
        let model = FakeModel::answering(stdout);
        let err = explain(
            &fx.db,
            KEY,
            "whenever I feel like it",
            &model,
            &fx.world.env,
            T0,
        )
        .await
        .unwrap_err();
        assert!(!err.message().is_empty(), "{stdout}");
    }
    let err = explain(
        &fx.db,
        KEY,
        "x",
        &FakeModel::answering("{\"cron\": \"61 9 * * *\"}"),
        &fx.world.env,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        err.message().contains("no valid schedule"),
        "{}",
        err.message()
    );
    assert_eq!(user::list(&fx.db(), KEY).unwrap(), []);
}

// authorship

#[tokio::test]
async fn an_agent_s_schedule_waits_paused_for_the_user_who_alone_enables_it() {
    let fx = Fx::new();
    let added = fx.add("digest", &agent());
    assert_eq!(
        (
            added.enabled,
            added.proposed_by.as_deref(),
            added.next_run.as_deref()
        ),
        (false, Some("Lead"), None)
    );
    let refused = user::resume(&fx.db(), KEY, "digest", &agent(), T0).unwrap_err();
    assert!(
        refused
            .message()
            .contains("waits for the user to enable it in Schedules"),
        "{}",
        refused.message()
    );
    let refused = user::run_now(&fx.db, KEY, "digest", &agent(), &Fx::deps())
        .await
        .unwrap_err();
    assert!(
        refused.message().contains("waits for the user"),
        "{}",
        refused.message()
    );

    let enabled = user::resume(&fx.db(), KEY, "digest", &Author::User, T0 + 1.0).unwrap();
    assert_eq!((enabled.enabled, enabled.proposed_by), (true, None));

    let edited = user::edit(
        &fx.db,
        fx.repos(),
        KEY,
        "digest",
        &ScheduleChange {
            schedule: Some("30 8 * * 1-5".to_owned()),
            ..ScheduleChange::default()
        },
        &agent(),
        T0 + 2.0,
    )
    .await
    .unwrap();
    assert_eq!(
        (
            edited.enabled,
            edited.proposed_by.as_deref(),
            edited.schedule.as_str()
        ),
        (false, Some("Lead"), "30 8 * * 1-5")
    );
    assert_eq!(
        edited.title, "Summarise yesterday's merged PRs",
        "the rest stays"
    );

    assert!(
        !user::pause(&fx.db(), KEY, "digest", T0 + 3.0)
            .unwrap()
            .enabled
    );
    assert_eq!(user::remove(&fx.db(), KEY, "digest").unwrap(), "digest");
    assert!(find_row(&fx.db(), KEY, "digest").unwrap().is_none());
}

#[tokio::test]
async fn the_user_s_schedule_is_enabled_as_asked_and_named_from_its_title_when_unnamed() {
    let fx = Fx::new();
    let added = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &ScheduleDraft {
            name: None,
            title: "Résumé des PR fusionnées".to_owned(),
            ..draft("")
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap();
    assert_eq!(
        (added.name.as_str(), added.enabled, added.proposed_by),
        ("resume-des-pr-fusionnees", true, None)
    );
    let clash = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &ScheduleDraft {
            name: None,
            title: "Résumé des PR fusionnées".to_owned(),
            ..draft("")
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        clash
            .message()
            .contains("resume-des-pr-fusionnees already exists"),
        "{}",
        clash.message()
    );
    let bad = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &ScheduleDraft {
            schedule: "every day".to_owned(),
            ..draft("bad")
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert!(bad.message().contains("schedule"), "{}", bad.message());
    let paused = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &ScheduleDraft {
            enabled: false,
            ..draft("later")
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap();
    assert_eq!((paused.enabled, paused.proposed_by), (false, None));
}

// repository

#[tokio::test]
async fn a_schedule_s_repo_is_read_as_dispatch_reads_it_and_stored_as_its_clone_s_path() {
    let fx = Fx::new();
    let app = fx.app.to_string_lossy().into_owned();
    let site = fx.site.to_string_lossy().into_owned();
    for (name, given, clone) in [
        ("by-path", site.as_str(), &site),
        ("by-origin", "acme/app", &app),
        ("by-name", "app", &app),
        ("by-prefix", "si", &site),
    ] {
        let added = user::add(
            &fx.db,
            fx.repos(),
            KEY,
            &worker(name, Some(given)),
            &Author::User,
            T0,
        )
        .await
        .unwrap();
        assert_eq!(added.repo.as_ref(), Some(clone), "{name}: {given}");
        assert_eq!(
            user::show(&fx.db(), KEY, name).unwrap().repo.as_ref(),
            Some(clone),
            "{name}: stored"
        );
    }
    let documentalist = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &ScheduleDraft {
            repo: Some("  ".to_owned()),
            ..draft("reads-nothing")
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap();
    assert_eq!(
        documentalist.repo, None,
        "a blank repo is none, and a documentalist needs none"
    );
}

#[tokio::test]
async fn an_unknown_repo_is_refused_in_dispatch_s_words_and_nothing_is_saved() {
    let fx = Fx::new();
    for (given, says) in [
        ("nothing", "--repo nothing: no clone matches under"),
        ("acme/other", "--repo acme/other: no clone under"),
        ("/no/such/dir", "--repo /no/such/dir: no such directory"),
    ] {
        let refused = user::add(
            &fx.db,
            fx.repos(),
            KEY,
            &worker("fixes", Some(given)),
            &Author::User,
            T0,
        )
        .await
        .unwrap_err();
        assert!(refused.message().contains(says), "{given}: {refused}");
        assert!(
            find_row(&fx.db(), KEY, "fixes").unwrap().is_none(),
            "{given}"
        );
    }
    let refused = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &ScheduleDraft {
            repo: Some("nothing".to_owned()),
            ..draft("digest")
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        refused.message().contains("no clone matches"),
        "a documentalist's repo is checked too: {refused}"
    );
}

#[tokio::test]
async fn a_worker_schedule_with_no_repo_where_the_workspace_names_none_is_refused_at_add_and_edit()
{
    let fx = Fx::new();
    let refused = user::add(
        &fx.db,
        fx.repos(),
        KEY,
        &worker("fixes", None),
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert_eq!(
        refused,
        Error::refused(
            "workspace /test/workspace names no repository: pass --repo <path|owner/name|name> for the clone this ticket works in"
        )
    );
    assert!(find_row(&fx.db(), KEY, "fixes").unwrap().is_none());

    fx.add("digest", &Author::User);
    let to_worker = user::edit(
        &fx.db,
        fx.repos(),
        KEY,
        "digest",
        &ScheduleChange {
            profile: Some("worker".to_owned()),
            ..ScheduleChange::default()
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        to_worker.message().contains("names no repository"),
        "{to_worker}"
    );
    let edited = user::edit(
        &fx.db,
        fx.repos(),
        KEY,
        "digest",
        &ScheduleChange {
            profile: Some("worker".to_owned()),
            repo: Some(Some("acme/app".to_owned())),
            ..ScheduleChange::default()
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap();
    assert_eq!(
        (edited.profile.as_str(), edited.repo.as_deref()),
        ("worker", fx.app.to_str())
    );
    let cleared = user::edit(
        &fx.db,
        fx.repos(),
        KEY,
        "digest",
        &ScheduleChange {
            repo: Some(None),
            ..ScheduleChange::default()
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        cleared.message().contains("names no repository"),
        "a worker's repo is not cleared where the workspace names none: {cleared}"
    );
    assert_eq!(
        user::show(&fx.db(), KEY, "digest").unwrap().repo.as_deref(),
        fx.app.to_str(),
        "a refused edit changes nothing"
    );
}

#[tokio::test]
async fn an_edit_resolving_a_repo_cannot_overwrite_a_recreated_schedule() {
    let fx = Fx::new();
    let original = worker("fixes", Some("app"));
    let added = user::add(&fx.db, fx.repos(), KEY, &original, &Author::User, T0)
        .await
        .unwrap();
    // Use another connection, as a sibling CLI process would; same name, clock, repo, and role.
    let other =
        Mutex::new(Db::open(&overlord_db::path_in(&fx.world.state_dir()), &fx.world.env).unwrap());
    let repos = fx.repos();
    let exec = OnExec::new(RealExec::new(fx.world.env.clone()), || {
        user::remove(&other.lock().unwrap(), KEY, "fixes").unwrap();
        futures_util::FutureExt::now_or_never(user::add(
            &other,
            repos,
            KEY,
            &original,
            &Author::User,
            T0,
        ))
        .unwrap()
        .unwrap();
    });
    let refused = user::edit(
        &fx.db,
        RepoLookup {
            exec: &exec,
            env: &fx.world.env,
        },
        KEY,
        "fixes",
        &ScheduleChange {
            title: Some("Title from the old edit".to_owned()),
            ..ScheduleChange::default()
        },
        &Author::User,
        T0,
    )
    .await
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("changed while its repository was being resolved")
    );
    assert_eq!(user::show(&fx.db(), KEY, "fixes").unwrap(), added);
}

// system rows

#[tokio::test]
async fn the_schedule_verbs_refuse_a_system_row_and_leave_it_as_it_was() {
    let fx = Fx::new();
    let before = format_row(&find_row(&fx.db(), KEY, "backup").unwrap().unwrap()).unwrap();
    fx.add("digest", &Author::User);
    user::pause(&fx.db(), KEY, "digest", T0).unwrap();
    user::resume(&fx.db(), KEY, "digest", &Author::User, T0).unwrap();
    let system = "backup is a system schedule: change it in Settings → Schedules";
    let mut refusals: Vec<Error> = Vec::new();
    refusals.push(user::pause(&fx.db(), KEY, "backup", T0).unwrap_err());
    refusals.push(user::resume(&fx.db(), KEY, "backup", &Author::User, T0).unwrap_err());
    refusals.push(
        user::edit(
            &fx.db,
            fx.repos(),
            KEY,
            "backup",
            &ScheduleChange::default(),
            &Author::User,
            T0,
        )
        .await
        .unwrap_err(),
    );
    refusals.push(user::remove(&fx.db(), KEY, "backup").unwrap_err());
    refusals.push(user::show(&fx.db(), KEY, "backup").unwrap_err());
    refusals.push(
        user::run_now(&fx.db, KEY, "backup", &Author::User, &Fx::deps())
            .await
            .unwrap_err(),
    );
    for refused in refusals {
        assert_eq!(refused, Error::refused(system));
    }
    let clash = user::add(&fx.db, fx.repos(), KEY, &draft("backup"), &Author::User, T0)
        .await
        .unwrap_err();
    assert!(
        clash.message().contains("a system schedule named backup"),
        "{}",
        clash.message()
    );
    let after = format_row(&find_row(&fx.db(), KEY, "backup").unwrap().unwrap()).unwrap();
    assert_eq!(before, after);
    let listed: Vec<String> = user::list(&fx.db(), KEY)
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(listed, ["digest"]);
}

#[test]
fn settings_list_the_system_rows_only() {
    let fx = Fx::new();
    fx.add("digest", &Author::User);
    let ids: Vec<String> = cron_rows(&fx.db(), KEY)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, ["cron.backup", "cron.backup.enabled"]);
}

#[test]
fn the_cron_verbs_refuse_a_user_schedule_and_its_action() {
    let fx = Fx::new();
    fx.add("digest", &Author::User);
    for (verb, instead) in [
        ("enable", "resume"),
        ("disable", "pause"),
        ("rm", "rm"),
        ("run", "run"),
    ] {
        let refused = fx
            .cli(
                None,
                &["cron", verb, "--project", KEY, "--name", "digest"],
                "",
            )
            .unwrap_err();
        assert!(
            refused.contains(&format!(
                "digest is a user schedule: overlord schedule {instead}"
            )),
            "{verb}: {refused}"
        );
    }
    let refused = fx
        .cli(
            None,
            &[
                "cron",
                "add",
                "--project",
                KEY,
                "--name",
                "sneaky",
                "--schedule",
                "0 9 * * *",
                "--action",
                SCHEDULE_ACTION,
            ],
            "",
        )
        .unwrap_err();
    assert!(refused.contains("overlord schedule add"), "{refused}");
    assert!(find_row(&fx.db(), KEY, "sneaky").unwrap().is_none());
    assert!(find_row(&fx.db(), KEY, "digest").unwrap().unwrap().enabled);
}

#[test]
fn the_main_session_s_schedule_add_through_the_cli_waits_for_the_user() {
    let fx = Fx::new();
    let added = fx
        .cli(
            Some("Lead"),
            &[
                "schedule",
                "add",
                "--project",
                KEY,
                "--title",
                "Weekly audit",
                "--schedule",
                "0 8 * * 1",
                "--repo",
                "acme/app",
                "--prompt-file",
                "-",
            ],
            "Audit the guard's refusals.",
        )
        .unwrap();
    assert_eq!(
        (
            &added["name"],
            &added["enabled"],
            &added["proposed_by"],
            &added["profile"],
            &added["repo"],
            &added["prompt"]
        ),
        (
            &json!("weekly-audit"),
            &json!(false),
            &json!("Lead"),
            &json!("worker"),
            &json!(fx.app),
            &json!("Audit the guard's refusals.")
        )
    );
    let no_repo = fx
        .cli(
            Some("Lead"),
            &[
                "schedule",
                "add",
                "--project",
                KEY,
                "--title",
                "Weekly fixes",
                "--schedule",
                "0 8 * * 1",
                "--prompt-file",
                "-",
            ],
            "Fix what the audit found.",
        )
        .unwrap_err();
    assert!(no_repo.contains("names no repository"), "{no_repo}");
    let refused = fx
        .cli(
            Some("Lead"),
            &[
                "schedule",
                "resume",
                "--project",
                KEY,
                "--name",
                "weekly-audit",
            ],
            "",
        )
        .unwrap_err();
    assert!(refused.contains("waits for the user"), "{refused}");
    let resumed = fx
        .cli(
            None,
            &[
                "schedule",
                "resume",
                "--project",
                KEY,
                "--name",
                "weekly-audit",
            ],
            "",
        )
        .unwrap();
    assert_eq!(
        (&resumed["enabled"], &resumed["proposed_by"]),
        (&json!(true), &Value::Null)
    );
}
