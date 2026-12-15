//! `overlord upgrade --ref`, `--cancel`, the hand-off to the upgrade job, overlordd's quiesce and the release fetch of
//! `--apply`: every refusal names its cause and leaves the install, the queue and the upgrade rows as they were.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::exec::{Call, Exec, FakeExec, Ran};
use overlord_core::http::HttpRoute;
use overlord_core::state::StateDir;
use overlord_core::version::SemVer;
use overlord_core::{Clock, Env, Error, FixedClock};
use overlord_db::{Db, testdb};
use overlord_testkit::{World, fake_origin, json_reply};
use serde_json::{Map, Value, json};

use super::log_support::capture;
use super::upgrade_cli::{
    at_origin, at_refused_port, fake_github, fake_tap, gh_answering, gh_release, install_pin,
    release_tarball, world_env,
};
use crate::config::stored::UPGRADE_CHANNEL;
use crate::store::stored::store_value;
use crate::upgrade::channel::Channel;
use crate::upgrade::queue::{Handoff, LastResult, ROLLBACK, UpgradeJob};
use crate::upgrade::release;
use crate::upgrade::run::{
    Identify, UpgradeDeps, User, apply_deps, cancel_on, cancel_run, hand_off_run, quiesce_daemon,
    real_fetch, real_hand_off, real_last_result, record_apply, resolve, rollback_run, upgrade,
};
use crate::upgrade::signature::{ReleaseKey, SIGNATURE, key_of, sign, test_signer};
use crate::upgrade::source::UpgradeSource;
use crate::upgrade::store::{arm, latest, open_upgrade, request_now};

const T0: f64 = 1_800_000_000.0;
const OLD: &str = "0.3.0";
const NEW: &str = "0.4.0";

fn no_last() -> crate::upgrade::advise::LastFn {
    Arc::new(|| None)
}

fn db_of(env: &Env) -> Db {
    Db::open(
        &overlord_db::path_in(StateDir::resolve(env).unwrap().path()),
        env,
    )
    .unwrap()
}

// ── cancel ──

#[test]
fn cancel_lands_a_row_whose_target_is_already_installed() {
    let db = testdb();
    request_now(&db, NEW, "user", T0, Some(OLD)).unwrap();
    let out = cancel_on(&db, &Env::empty(), "user", Some(NEW), &no_last(), T0 + 10.0).unwrap();
    assert_eq!(out, json!({ "landed": NEW }));
    assert_eq!(open_upgrade(&db).unwrap(), None);
    assert_eq!(
        latest(&db).unwrap().unwrap().outcome.as_deref(),
        Some("landed")
    );
}

#[test]
fn cancel_settles_a_row_the_job_failed_and_names_the_outcome() {
    let db = testdb();
    request_now(&db, NEW, "user", T0, Some(OLD)).unwrap();
    let failed: crate::upgrade::advise::LastFn = Arc::new(|| {
        Some(LastResult {
            ts: 1_800_000_005,
            target: NEW.to_owned(),
            code: 1,
        })
    });
    let out = cancel_on(&db, &Env::empty(), "user", Some(OLD), &failed, T0 + 10.0).unwrap();
    assert_eq!(out, json!({ "settled": NEW, "outcome": "failed: exit 1" }));
    assert_eq!(open_upgrade(&db).unwrap(), None);
}

#[test]
fn cancel_stops_an_armed_countdown_and_refuses_one_the_job_holds_or_none() {
    let db = testdb();
    let err = cancel_on(&db, &Env::empty(), "user", Some(OLD), &no_last(), T0).unwrap_err();
    assert!(err.message().contains("nothing to cancel"), "{err}");

    arm(&db, &Env::empty(), NEW, T0, Some(OLD)).unwrap();
    let out = cancel_on(&db, &Env::empty(), "user", Some(OLD), &no_last(), T0 + 1.0).unwrap();
    assert_eq!(out, json!({ "cancelled": NEW }));
    assert_eq!(open_upgrade(&db).unwrap(), None);

    request_now(&db, NEW, "user", T0 + 2.0, Some(OLD)).unwrap();
    let err = cancel_on(&db, &Env::empty(), "user", Some(OLD), &no_last(), T0 + 3.0).unwrap_err();
    assert!(err.message().contains("overlord cannot stop it"), "{err}");
    assert_eq!(open_upgrade(&db).unwrap().unwrap().target, NEW);
}

#[derive(Debug)]
struct Unproven;

impl Identify for Unproven {
    fn by<'a>(&'a self, _db: &'a Mutex<Db>) -> crate::upgrade::Fut<'a, Result<String, Error>> {
        Box::pin(async { Err(Error::refused("Ann is not proven here")) })
    }
}

enum Answer {
    Taken,
    NotTaken(&'static str),
    Fail(&'static str),
}

/// `UpgradeDeps` over `env`: `gh` is `exec`, the job answers `answer` to each request recorded in the returned list.
fn deps(
    env: &Env,
    exec: Arc<dyn Exec>,
    identify: Arc<dyn Identify>,
    answer: Answer,
) -> (UpgradeDeps, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let answer = Arc::new(answer);
    let deps = UpgradeDeps {
        env: env.clone(),
        exec,
        clock: Arc::new(FixedClock::new(T0)),
        identify,
        hand_off: Arc::new(move |request: String| {
            seen.lock().unwrap().push(request);
            let answer = Arc::clone(&answer);
            Box::pin(async move {
                match answer.as_ref() {
                    Answer::Taken => Ok(Handoff::Taken),
                    Answer::NotTaken(why) => Ok(Handoff::NotTaken((*why).to_owned())),
                    Answer::Fail(why) => Err(Error::Unavailable((*why).to_owned())),
                }
            })
        }),
        source: UpgradeSource::Launchd,
        last_result: no_last(),
    };
    (deps, asked)
}

fn user_deps(
    env: &Env,
    exec: Arc<dyn Exec>,
    answer: Answer,
) -> (UpgradeDeps, Arc<Mutex<Vec<String>>>) {
    deps(env, exec, Arc::new(User), answer)
}

#[tokio::test]
async fn cancel_run_cancels_the_countdown_for_the_caller_and_keeps_it_when_the_caller_is_not_proven()
 {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    arm(&db_of(&env), &Env::empty(), NEW, T0, Some(OLD)).unwrap();

    let (unproven, _) = deps(
        &env,
        Arc::new(FakeExec::new()),
        Arc::new(Unproven),
        Answer::Taken,
    );
    let err = cancel_run(&unproven).await.unwrap_err();
    assert_eq!(err.message(), "Ann is not proven here");
    assert_eq!(open_upgrade(&db_of(&env)).unwrap().unwrap().target, NEW);

    let (user, _) = user_deps(&env, Arc::new(FakeExec::new()), Answer::Taken);
    let out = cancel_run(&user).await.unwrap();
    assert_eq!(out, json!({ "cancelled": NEW }));
    assert_eq!(open_upgrade(&db_of(&env)).unwrap(), None);
}

// ── hand-off ──

fn report() -> Map<String, Value> {
    let mut report = Map::new();
    report.insert("target".into(), NEW.into());
    report
}

#[tokio::test]
async fn a_request_the_job_takes_is_handed_off_with_its_row_and_log() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, asked) = user_deps(&env, Arc::new(FakeExec::new()), Answer::Taken);
    let db = Mutex::new(db_of(&env));
    let (_log, logs) = capture();
    let out = hand_off_run(&db, "user", NEW, &deps, Some(OLD), report())
        .await
        .unwrap();
    assert_eq!(
        out,
        json!({
            "action": "handed-off",
            "log": world.state_dir().join("logs/upgrade.log").to_string_lossy(),
            "row": 1,
            "target": NEW,
        })
    );
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    let row = open_upgrade(&db.lock().unwrap()).unwrap().unwrap();
    assert_eq!(
        (
            row.target.as_str(),
            row.by.as_str(),
            row.installed.as_deref()
        ),
        (NEW, "user", Some(OLD))
    );
    assert!(row.requested_ts.is_some());
    assert!(
        logs.text()
            .contains("overlord upgrade: 0.4.0 handed to the upgrade job by user (row 1)"),
        "{}",
        logs.text()
    );
}

#[tokio::test]
async fn a_hand_off_that_fails_fails_its_row_with_the_reason_so_a_retry_is_accepted() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, asked) = user_deps(
        &env,
        Arc::new(FakeExec::new()),
        Answer::Fail("launchctl is gone"),
    );
    let db = Mutex::new(db_of(&env));
    let err = hand_off_run(&db, "user", NEW, &deps, Some(OLD), report())
        .await
        .unwrap_err();
    assert_eq!(err.message(), "launchctl is gone");
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    let db = db.lock().unwrap();
    assert_eq!(open_upgrade(&db).unwrap(), None);
    assert_eq!(
        latest(&db).unwrap().unwrap().outcome.as_deref(),
        Some("failed: launchctl is gone")
    );
    request_now(&db, NEW, "user", T0 + 1.0, Some(OLD)).unwrap();
}

#[tokio::test]
async fn a_request_the_job_does_not_take_fails_its_row_and_asks_a_person_to_look() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, _) = user_deps(
        &env,
        Arc::new(FakeExec::new()),
        Answer::NotTaken("not loaded"),
    );
    let db = Mutex::new(db_of(&env));
    let err = hand_off_run(&db, "user", NEW, &deps, Some(OLD), report())
        .await
        .unwrap_err();
    let Error::NeedsHuman { message, detail } = err else {
        panic!("{err:?}");
    };
    assert_eq!(message, "not loaded");
    assert_eq!(detail["target"], NEW);
    assert_eq!(detail["reason"], "not loaded");
    assert_eq!(
        detail["command"],
        UpgradeJob::of(UpgradeSource::Launchd, &env)
            .unwrap()
            .unwrap()
            .check_command()
    );
    assert_eq!(
        detail["install"],
        "packaging/macos/install (Overlord.app's installer)"
    );
    let db = db.lock().unwrap();
    assert_eq!(open_upgrade(&db).unwrap(), None);
    assert_eq!(
        latest(&db).unwrap().unwrap().outcome.as_deref(),
        Some("failed: not loaded")
    );
}

#[tokio::test]
async fn a_second_request_while_one_is_on_the_mac_is_refused_before_the_job_hears_of_it() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, asked) = user_deps(&env, Arc::new(FakeExec::new()), Answer::Taken);
    let db = Mutex::new(db_of(&env));
    hand_off_run(&db, "user", NEW, &deps, Some(OLD), report())
        .await
        .unwrap();
    let err = hand_off_run(&db, "user", "0.5.0", &deps, Some(OLD), report())
        .await
        .unwrap_err();
    assert!(
        err.message()
            .starts_with("the upgrade to 0.4.0 is already running since"),
        "{err}"
    );
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    assert_eq!(
        open_upgrade(&db.lock().unwrap()).unwrap().unwrap().target,
        NEW
    );
}

// ── --ref and --check ──

fn github() -> Arc<FakeExec> {
    fake_github(&[gh_release(OLD), gh_release(NEW)])
}

#[test]
fn a_reference_that_is_no_release_is_refused_and_so_is_gh_unable_to_read_github() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, _) = user_deps(&env, github(), Answer::Taken);
    let err = resolve("main", Channel::Repository, &deps).unwrap_err();
    assert_eq!(
        err.message(),
        "main is not a release version (X.Y.Z or vX.Y.Z)"
    );
    let release = resolve("v0.3.0", Channel::Repository, &deps).unwrap();
    assert_eq!(
        (release.version.as_str(), release.tag.as_str()),
        (OLD, "v0.3.0")
    );

    let (blind, _) = user_deps(&env, Arc::new(FakeExec::new()), Answer::Taken);
    let err = resolve("latest", Channel::Repository, &blind).unwrap_err();
    assert!(
        err.message()
            .starts_with("cannot read the newest release: no way to read GitHub"),
        "{err}"
    );

    let (empty, _) = user_deps(&env, Arc::new(gh_answering(&json!([]))), Answer::Taken);
    let err = resolve("latest", Channel::Repository, &empty).unwrap_err();
    assert_eq!(
        err.message(),
        "Les-Sherpas/overlord has no release carrying a runtime yet"
    );
}

#[tokio::test]
async fn upgrade_ref_hands_the_newest_release_to_the_job_and_records_the_request() {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    let (deps, asked) = user_deps(&env, github(), Answer::Taken);
    let out = upgrade(false, "latest", &deps).await.unwrap();
    assert_eq!(out["action"], "handed-off");
    assert_eq!(
        (&out["installed"], &out["target"], &out["row"]),
        (&json!(OLD), &json!(NEW), &json!(1))
    );
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    let row = open_upgrade(&db_of(&env)).unwrap().unwrap();
    assert_eq!(
        (row.target.as_str(), row.installed.as_deref()),
        (NEW, Some(OLD))
    );
    assert_eq!(
        release::cached(&world.state_dir(), Channel::Repository)
            .unwrap()
            .release
            .unwrap()
            .version,
        NEW
    );
}

#[tokio::test]
async fn a_host_that_installs_releases_itself_is_never_handed_a_request_nor_given_a_row() {
    for source in [UpgradeSource::Container, UpgradeSource::Host] {
        let world = World::new();
        let env = world_env(&world);
        install_pin(&world, OLD);
        let (mut deps, asked) = user_deps(&env, github(), Answer::Taken);
        deps.source = source;
        let says = source.host_says().unwrap();
        let err = upgrade(false, "latest", &deps).await.unwrap_err();
        assert!(err.message().starts_with(says), "{}", err.message());
        let err = rollback_run(&deps).await.unwrap_err();
        assert!(err.message().starts_with(says), "{}", err.message());
        let db = Mutex::new(db_of(&env));
        let err = hand_off_run(&db, "user", NEW, &deps, Some(OLD), report())
            .await
            .unwrap_err();
        assert!(err.message().starts_with(says), "{}", err.message());
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(latest(&db_of(&env)).unwrap(), None);
        // Looking is still fine: the check reads GitHub and hands nothing off.
        let checked = upgrade(true, "latest", &deps).await.unwrap();
        assert_eq!(checked["target"], NEW);
        assert!(asked.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_apt_server_hands_a_release_to_its_upgrade_unit_but_never_a_rollback() {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    let (mut deps, asked) = user_deps(&env, github(), Answer::Taken);
    deps.source = UpgradeSource::Apt;
    let out = upgrade(false, "latest", &deps).await.unwrap();
    assert_eq!(
        (&out["action"], &out["log"], &out["target"]),
        (
            &json!("handed-off"),
            &json!("/var/lib/overlord-upgrade/upgrade.log"),
            &json!(NEW)
        )
    );
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    assert_eq!(
        open_upgrade(&db_of(&env)).unwrap().unwrap().target,
        NEW.to_owned()
    );
    let err = rollback_run(&deps).await.unwrap_err();
    assert_eq!(
        err.message(),
        format!(
            "{} A rollback is not available here.",
            UpgradeSource::Apt.host_says().unwrap()
        )
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn upgrade_ref_refuses_when_the_caller_is_not_proven_and_hands_nothing_off() {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    let (deps, asked) = deps(&env, github(), Arc::new(Unproven), Answer::Taken);
    let err = upgrade(false, NEW, &deps).await.unwrap_err();
    assert_eq!(err.message(), "Ann is not proven here");
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(latest(&db_of(&env)).unwrap(), None);
}

#[tokio::test]
async fn upgrade_ref_at_or_past_the_target_does_nothing_and_lands_a_row_the_install_already_holds()
{
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    let (deps, asked) = user_deps(&env, github(), Answer::Taken);

    // No workspace db yet: nothing to settle, and none is created.
    let out = upgrade(false, OLD, &deps).await.unwrap();
    assert_eq!(out["action"], "none");
    assert_eq!(out["landed"], OLD);
    assert!(!overlord_db::path_in(&world.state_dir()).exists());

    let db = db_of(&env);
    request_now(&db, OLD, "user", T0 - 100.0, Some("0.2.0")).unwrap();
    upgrade(false, OLD, &deps).await.unwrap();
    assert_eq!(open_upgrade(&db).unwrap(), None);
    assert_eq!(
        latest(&db).unwrap().unwrap().outcome.as_deref(),
        Some("landed")
    );

    // A dev build ahead of the newest release is up to date for `latest`, not for the version it is ahead of.
    install_pin(&world, "0.5.0");
    let out = upgrade(false, "latest", &deps).await.unwrap();
    assert_eq!(
        (&out["action"], &out["landed"]),
        (&json!("none"), &json!(NEW))
    );
    let out = upgrade(true, NEW, &deps).await.unwrap();
    assert_eq!(out["up_to_date"], false);
    assert!(asked.lock().unwrap().is_empty());
}

// ── record_apply ──

fn outcome_of(env: &Env) -> Option<String> {
    latest(&db_of(env)).unwrap().and_then(|r| r.outcome)
}

#[test]
fn an_apply_records_nothing_for_a_rollback_a_missing_db_or_a_row_of_another_target() {
    let world = World::new();
    let env = world_env(&world);
    record_apply(&env, NEW, &Ok(json!({})), T0);
    assert!(!overlord_db::path_in(&world.state_dir()).exists());

    let db = db_of(&env);
    request_now(&db, NEW, "user", T0, Some(OLD)).unwrap();
    record_apply(&env, ROLLBACK, &Err(Error::refused("no")), T0 + 1.0);
    record_apply(&env, "0.9.0", &Err(Error::refused("no")), T0 + 1.0);
    assert_eq!(open_upgrade(&db).unwrap().unwrap().target, NEW);
    assert_eq!(outcome_of(&env), None);
}

#[test]
fn an_apply_that_cannot_read_the_db_says_so_in_the_log() {
    let world = World::new();
    let env = world_env(&world);
    std::fs::write(overlord_db::path_in(&world.state_dir()), "not a database").unwrap();
    let (_log, logs) = capture();
    record_apply(&env, NEW, &Ok(json!({})), T0);
    assert!(
        logs.text()
            .contains("overlord upgrade --apply: row for 0.4.0 not settled:"),
        "{}",
        logs.text()
    );
}

// ── overlordd's quiesce and health ──

/// A `POST /api/upgrade/quiesce` answering `status` and `body`, recording each request's `authorization`; the env
/// points overlordd's address at it and holds the api token ` tok-1 \n`.
fn quiesce_server(
    world: &World,
    status: u16,
    body: &'static str,
) -> (Env, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let origin = fake_origin();
    let recorded = Arc::clone(&seen);
    world.env.http_routes().serve(
        &origin,
        HttpRoute::from_fn(move |request| {
            if request.method() != "POST" || request.uri().path() != "/api/upgrade/quiesce" {
                return json_reply(404, &[], Vec::new());
            }
            let auth = request
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            recorded.lock().unwrap().push(auth);
            json_reply(
                status,
                &[("content-type".to_owned(), "text/plain".to_owned())],
                body.as_bytes().to_vec(),
            )
        }),
    );
    let env = at_origin(world_env(world), &origin);
    std::fs::write(
        StateDir::resolve(&env).unwrap().api_token_file(),
        " tok-1 \n",
    )
    .unwrap();
    (env, seen)
}

#[tokio::test]
async fn quiesce_asks_overlordd_with_its_bearer_token_and_returns_what_it_answers() {
    let world = World::new();
    let (env, seen) = quiesce_server(&world, 200, r#"{"waited_s":1.5,"cut":["Ann"]}"#);
    let out = quiesce_daemon(&env).await.unwrap();
    assert_eq!(out, json!({ "waited_s": 1.5, "cut": ["Ann"] }));
    assert_eq!(*seen.lock().unwrap(), ["Bearer tok-1"]);
}

#[tokio::test]
async fn quiesce_refuses_with_overlordds_status_and_body_and_on_a_body_that_is_no_json() {
    let world = World::new();
    let (env, _) = quiesce_server(&world, 401, " nope \n");
    let err = quiesce_daemon(&env).await.unwrap_err();
    assert!(err.is_refusal());
    assert!(
        err.message().ends_with("/api/upgrade/quiesce: 401 nope"),
        "{err}"
    );
    let (env, _) = quiesce_server(&world, 200, "<html>");
    let err = quiesce_daemon(&env).await.unwrap_err();
    assert!(matches!(err, Error::Internal(_)), "{err:?}");
}

#[tokio::test]
async fn quiesce_without_a_token_or_a_listening_overlordd_fails_without_asking_anyone() {
    let world = World::new();
    let env = world_env(&world);
    assert!(quiesce_daemon(&env).await.is_err(), "no api token file");

    std::fs::write(StateDir::resolve(&env).unwrap().api_token_file(), "tok").unwrap();
    let env = at_refused_port(&env);
    let err = quiesce_daemon(&env).await.unwrap_err();
    assert!(matches!(err, Error::Unavailable(_)), "{err:?}");
}

#[tokio::test]
async fn the_defaults_of_apply_ask_this_installs_overlordd() {
    let world = World::new();
    let env = world_env(&world).with("OVERLORD_ROOT", world.root().join("root").to_string_lossy());
    let deps = apply_deps(&env);
    assert_eq!(deps.root, world.root().join("root"));
    assert_eq!(deps.env.get("OVERLORD_ROOT"), env.get("OVERLORD_ROOT"));
    match deps.job_script.as_deref() {
        Some(script) => assert!(
            script.ends_with("packaging/macos/upgrade-job.sh"),
            "{script:?}"
        ),
        None => assert!(
            crate::upgrade::runtime::running_tree().is_none(),
            "the running tree explains a job script, but apply_deps dropped it"
        ),
    }
    // Nothing listens on the port: no commit, no stop, and the failure says it could not ask.
    let dead = apply_deps(&at_refused_port(&env));
    assert_eq!((dead.health)().await, None);
    assert!((dead.quiesce)().await.is_err());
}

// ── the queue ──

/// A clock whose first sleep is the upgrade job taking the request out of the queue.
#[derive(Debug)]
struct JobTakes {
    queued: PathBuf,
}

impl Clock for JobTakes {
    fn now(&self) -> f64 {
        T0
    }
    fn monotonic(&self) -> Duration {
        Duration::ZERO
    }
    fn sleep(&self, _d: Duration) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        std::fs::remove_file(&self.queued).unwrap();
        Box::pin(std::future::ready(()))
    }
}

#[tokio::test]
async fn the_real_hand_off_queues_the_request_where_the_job_takes_it() {
    let world = World::new();
    let env = world_env(&world);
    let queued = world.state_dir().join("upgrade/queue/request");
    let hand = real_hand_off(
        &env,
        Arc::new(JobTakes {
            queued: queued.clone(),
        }),
        UpgradeSource::Launchd,
    );
    assert_eq!(hand(NEW.to_owned()).await.unwrap(), Handoff::Taken);
    assert!(!queued.exists());

    let err = hand("main".to_owned()).await.unwrap_err();
    assert_eq!(
        err.message(),
        "not a release version (X.Y.Z) nor rollback: main"
    );
    assert!(!queued.exists(), "a refused request is never queued");

    let relative = world.env.clone().with("OVERLORD_STATE_DIR", "state");
    let hand = real_hand_off(
        &relative,
        Arc::new(FixedClock::new(T0)),
        UpgradeSource::Launchd,
    );
    let err = hand(NEW.to_owned()).await.unwrap_err();
    assert!(err.message().contains("OVERLORD_STATE_DIR"), "{err}");

    let hand = real_hand_off(
        &env,
        Arc::new(FixedClock::new(T0)),
        UpgradeSource::Container,
    );
    let err = hand(NEW.to_owned()).await.unwrap_err();
    assert!(
        err.message()
            .ends_with("Upgrade now is not available here."),
        "{err}"
    );
}

#[test]
fn the_last_result_is_read_from_the_state_dir_the_env_names() {
    let world = World::new();
    let env = world_env(&world);
    let last = real_last_result(&env, UpgradeSource::Launchd);
    assert_eq!(last(), None);
    std::fs::create_dir_all(world.state_dir().join("upgrade")).unwrap();
    std::fs::write(
        world.state_dir().join("upgrade/last"),
        "1800000000 0.4.0 0\n",
    )
    .unwrap();
    assert_eq!(
        last(),
        Some(LastResult {
            ts: 1_800_000_000,
            target: NEW.to_owned(),
            code: 0,
        })
    );
    let relative = world.env.clone().with("OVERLORD_STATE_DIR", "state");
    assert_eq!(real_last_result(&relative, UpgradeSource::Launchd)(), None);
    assert_eq!(real_last_result(&env, UpgradeSource::Container)(), None);
}

// ── the release fetch of --apply ──

/// `gh` logged in to one account; `release download` places `files` (from `from`) into its `--dir`, as gh does.
#[derive(Debug)]
struct Gh {
    from: PathBuf,
    files: Vec<String>,
    calls: Mutex<Vec<String>>,
}

impl Gh {
    fn serving(from: &Path, files: &[&str]) -> Arc<Gh> {
        Arc::new(Gh {
            from: from.to_path_buf(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            calls: Mutex::new(Vec::new()),
        })
    }
}

impl Exec for Gh {
    fn run(&self, call: &Call) -> Ran {
        let line = call.argv.join(" ");
        self.calls.lock().unwrap().push(line.clone());
        if line.starts_with("gh auth status") {
            return Ran::ok(
                r#"{"hosts":{"github.com":[{"login":"t","active":true,"state":"success"}]}}"#,
            );
        }
        if line.starts_with("gh auth token") {
            return Ran::ok("tok\n");
        }
        if line.starts_with("gh release download") {
            let dir = call
                .argv
                .iter()
                .position(|a| a == "--dir")
                .and_then(|i| call.argv.get(i + 1))
                .unwrap();
            for file in &self.files {
                std::fs::copy(self.from.join(file), Path::new(dir).join(file)).unwrap();
            }
        }
        Ran::ok("")
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

/// The tests' release key, whose signer [`signed`] signs with.
fn test_key() -> ReleaseKey {
    key_of(&test_signer())
}

/// `dir`'s `SHA256SUMS` signed by the tests' release key into its `SHA256SUMS.sig`, as the release workflow does.
fn signed(dir: &Path) {
    let sums = std::fs::read(dir.join("SHA256SUMS")).unwrap();
    std::fs::write(dir.join(SIGNATURE), sign(&test_signer(), &sums)).unwrap();
}

/// The assets a signed release of `version` serves.
fn signed_assets(version: &str) -> Vec<String> {
    vec![
        release::tarball_name(SemVer::parse(version).unwrap()),
        "SHA256SUMS".to_owned(),
        SIGNATURE.to_owned(),
    ]
}

fn runtime_root(world: &World) -> PathBuf {
    let root = world.root().join("runtime");
    std::fs::create_dir_all(root.join("bun-1.4.4")).unwrap();
    std::fs::write(root.join("bun-1.4.4/bun"), "").unwrap();
    root
}

fn version(text: &str) -> SemVer {
    SemVer::parse(text).unwrap()
}

#[tokio::test]
async fn the_fetch_downloads_verifies_and_installs_a_release_without_activating_it() {
    let world = World::new();
    let served = world.root().join("served");
    std::fs::create_dir_all(&served).unwrap();
    release_tarball(&served, NEW);
    signed(&served);
    let root = runtime_root(&world);
    let assets = signed_assets(NEW);
    let gh = Gh::serving(
        &served,
        &assets.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let fetch = real_fetch(&root, gh.clone(), world.env.clone(), None, test_key());
    fetch(version(NEW)).await.unwrap();
    assert_eq!(
        read_version(&root.join("versions").join(NEW)),
        json!({ "version": NEW, "tag": "v0.4.0", "commit": "c".repeat(40) })
    );
    assert!(
        !root.join("current").exists(),
        "a fetch never flips current"
    );
    let calls = gh.calls.lock().unwrap().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("gh release download v0.4.0 --repo Les-Sherpas/overlord")),
        "{calls:?}"
    );

    // A version already in place is kept: gh is not asked again.
    let before = calls.len();
    fetch(version(NEW)).await.unwrap();
    assert_eq!(gh.calls.lock().unwrap().len(), before);
}

fn read_version(tree: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(tree.join("version.json")).unwrap()).unwrap()
}

#[tokio::test]
async fn a_download_that_does_not_match_its_checksum_installs_nothing() {
    let world = World::new();
    let served = world.root().join("served");
    std::fs::create_dir_all(&served).unwrap();
    release_tarball(&served, NEW);
    let name = release::tarball_name(version(NEW));
    std::fs::write(
        served.join("SHA256SUMS"),
        format!("{}  {name}\n", "0".repeat(64)),
    )
    .unwrap();
    signed(&served);
    let root = runtime_root(&world);
    let gh = Gh::serving(&served, &[&name, "SHA256SUMS", SIGNATURE]);
    let err = real_fetch(&root, gh, world.env.clone(), None, test_key())(version(NEW))
        .await
        .unwrap_err();
    assert!(err.is_refusal());
    assert!(
        err.message().starts_with(&format!("sha256: {name} is ")),
        "{err}"
    );
    assert!(
        err.message().contains(&format!("says {}", "0".repeat(64))),
        "{err}"
    );
    assert!(!root.join("versions").exists());
}

#[tokio::test]
async fn a_release_gh_leaves_without_its_sums_or_that_names_another_version_installs_nothing() {
    let world = World::new();
    let served = world.root().join("served");
    std::fs::create_dir_all(&served).unwrap();
    release_tarball(&served, NEW);
    let root = runtime_root(&world);
    let name = release::tarball_name(version(NEW));

    let gh = Gh::serving(&served, &[&name]);
    let err = real_fetch(&root, gh, world.env.clone(), None, test_key())(version(NEW))
        .await
        .unwrap_err();
    assert_eq!(
        err.message(),
        format!("Les-Sherpas/overlord's v0.4.0 downloaded without {name} and SHA256SUMS")
    );
    assert!(!root.join("versions").exists());

    // The tarball of 0.4.0 served as 0.4.1: its version.json says 0.4.0, so it never installs under 0.4.1.
    let renamed = release::tarball_name(version("0.4.1"));
    std::fs::copy(served.join(&name), served.join(&renamed)).unwrap();
    let digest = crate::digest::sha256_hex(&std::fs::read(served.join(&renamed)).unwrap());
    std::fs::write(served.join("SHA256SUMS"), format!("{digest}  {renamed}\n")).unwrap();
    signed(&served);
    let gh = Gh::serving(&served, &[&renamed, "SHA256SUMS", SIGNATURE]);
    let err = real_fetch(&root, gh, world.env.clone(), None, test_key())(version("0.4.1"))
        .await
        .unwrap_err();
    assert!(
        err.message()
            .ends_with("holds no overlord-0.4.1/version.json"),
        "{err}"
    );
    assert!(!root.join("versions/0.4.1").exists());
    assert!(!root.join("versions/0.4.1.tmp").exists());
}

#[tokio::test]
async fn an_unsigned_release_installs_nothing() {
    let world = World::new();
    let served = world.root().join("served");
    std::fs::create_dir_all(&served).unwrap();
    release_tarball(&served, NEW);
    let root = runtime_root(&world);
    let name = release::tarball_name(version(NEW));
    let gh = Gh::serving(&served, &[&name, "SHA256SUMS"]);
    let err = real_fetch(&root, gh, world.env.clone(), None, test_key())(version(NEW))
        .await
        .unwrap_err();
    assert!(err.is_refusal(), "{err}");
    assert_eq!(
        err.message(),
        "the release carries no SHA256SUMS.sig: an unsigned release is not installed"
    );
    assert!(!root.join("versions").exists());
}

#[tokio::test]
async fn a_release_signed_by_another_key_or_whose_sums_changed_after_signing_installs_nothing() {
    let world = World::new();
    let served = world.root().join("served");
    std::fs::create_dir_all(&served).unwrap();
    release_tarball(&served, NEW);
    signed(&served);
    let root = runtime_root(&world);
    let assets = signed_assets(NEW);
    let assets: Vec<&str> = assets.iter().map(String::as_str).collect();

    // The pinned release key never signed the tests' release.
    let gh = Gh::serving(&served, &assets);
    let err = real_fetch(&root, gh, world.env.clone(), None, ReleaseKey::pinned())(version(NEW))
        .await
        .unwrap_err();
    assert!(err.is_refusal(), "{err}");
    assert!(
        err.message()
            .starts_with("SHA256SUMS.sig does not verify SHA256SUMS against the release key "),
        "{err}"
    );
    assert!(!root.join("versions").exists());

    // A SHA256SUMS rewritten for another tarball after signing: its signature no longer covers it.
    let digest = crate::digest::sha256_hex(b"another tarball");
    let name = release::tarball_name(version(NEW));
    std::fs::write(served.join("SHA256SUMS"), format!("{digest}  {name}\n")).unwrap();
    let gh = Gh::serving(&served, &assets);
    let err = real_fetch(&root, gh, world.env.clone(), None, test_key())(version(NEW))
        .await
        .unwrap_err();
    assert!(
        err.message()
            .starts_with("SHA256SUMS.sig does not verify SHA256SUMS against the release key "),
        "{err}"
    );
    assert!(!root.join("versions").exists());
}

// ── the update channel ──

/// The host workspace (none registered: `/perso/overlord`) upgrades from the Les-Sherpas tap.
fn on_the_tap(env: &Env) {
    let db = db_of(env);
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO workspaces (key, created_ts, updated_ts) VALUES ('/perso/overlord', ?1, ?1)",
            [T0],
        )
        .unwrap();
    store_value(
        &db,
        "/perso/overlord",
        UPGRADE_CHANNEL,
        Channel::HomebrewTap.value(),
        T0,
    )
    .unwrap();
}

#[tokio::test]
async fn on_the_tap_upgrade_hands_off_the_version_its_cask_ships() {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    on_the_tap(&env);
    let (deps, asked) = user_deps(&env, Arc::new(fake_tap(NEW, &[OLD, NEW])), Answer::Taken);
    let out = upgrade(false, "latest", &deps).await.unwrap();
    assert_eq!(
        (&out["channel"], &out["repo"], &out["tag"], &out["action"]),
        (
            &json!("homebrew-tap"),
            &json!("Les-Sherpas/homebrew-tap"),
            &json!("overlord-v0.4.0"),
            &json!("handed-off")
        )
    );
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    let named = resolve("v0.3.0", Channel::HomebrewTap, &deps).unwrap();
    assert_eq!(named.tag, "overlord-v0.3.0");
    let kept = release::cached(&world.state_dir(), Channel::HomebrewTap).unwrap();
    assert_eq!(kept.release.unwrap().version, NEW);
    assert_eq!(
        release::cached(&world.state_dir(), Channel::Repository),
        None
    );
}

#[tokio::test]
async fn a_channel_behind_the_install_offers_nothing_and_never_downgrades() {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, NEW);
    on_the_tap(&env);
    let (deps, asked) = user_deps(&env, Arc::new(fake_tap(OLD, &[OLD])), Answer::Taken);
    let check = upgrade(true, "latest", &deps).await.unwrap();
    assert_eq!(
        (&check["target"], &check["up_to_date"]),
        (&json!(OLD), &json!(true))
    );
    let out = upgrade(false, "latest", &deps).await.unwrap();
    assert_eq!(out["action"], "none");
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(open_upgrade(&db_of(&env)).unwrap(), None);
}

#[tokio::test]
async fn on_the_tap_the_fetch_downloads_the_taps_own_copy() {
    let world = World::new();
    on_the_tap(&world_env(&world));
    let served = world.root().join("served");
    std::fs::create_dir_all(&served).unwrap();
    release_tarball(&served, NEW);
    signed(&served);
    let root = runtime_root(&world);
    let assets = signed_assets(NEW);
    let gh = Gh::serving(
        &served,
        &assets.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    real_fetch(&root, gh.clone(), world.env.clone(), None, test_key())(version(NEW))
        .await
        .unwrap();
    assert!(root.join("versions").join(NEW).exists());
    let calls = gh.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| c
            .starts_with("gh release download overlord-v0.4.0 --repo Les-Sherpas/homebrew-tap")),
        "{calls:?}"
    );
}
