//! `overlord upgrade --ref` and the hand-off to the upgrade job: every refusal names its cause and leaves the queue
//! and the upgrade rows as they were.

use std::sync::{Arc, Mutex};

use overlord_core::exec::{Exec, FakeExec};
use overlord_core::state::StateDir;
use overlord_core::{Env, Error, FixedClock};
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::{Map, Value, json};

use super::log_support::capture;
use super::upgrade_cli::{fake_github, gh_answering, gh_release, install_pin, world_env};
use crate::upgrade::queue::{Handoff, UpgradeJob};
use crate::upgrade::release;
use crate::upgrade::run::{
    Identify, UpgradeDeps, User, hand_off_run, real_hand_off, real_last_result, resolve, upgrade,
};
use crate::upgrade::source::UpgradeSource;
use crate::upgrade::store::{latest, open_upgrade, request_now};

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
        source: UpgradeSource::Apt,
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
            "log": "/var/lib/overlord-upgrade/upgrade.log",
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
        Answer::Fail("the queue is gone"),
    );
    let db = Mutex::new(db_of(&env));
    let err = hand_off_run(&db, "user", NEW, &deps, Some(OLD), report())
        .await
        .unwrap_err();
    assert_eq!(err.message(), "the queue is gone");
    assert_eq!(*asked.lock().unwrap(), [NEW]);
    let db = db.lock().unwrap();
    assert_eq!(open_upgrade(&db).unwrap(), None);
    assert_eq!(
        latest(&db).unwrap().unwrap().outcome.as_deref(),
        Some("failed: the queue is gone")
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
        UpgradeJob::of(UpgradeSource::Apt).unwrap().check_command()
    );
    assert_eq!(
        detail["install"],
        "as root: systemctl enable --now overlord-upgrade.path"
    );
    let db = db.lock().unwrap();
    assert_eq!(open_upgrade(&db).unwrap(), None);
    assert_eq!(
        latest(&db).unwrap().unwrap().outcome.as_deref(),
        Some("failed: not loaded")
    );
}

#[tokio::test]
async fn a_second_request_while_one_runs_is_refused_before_the_job_hears_of_it() {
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
    let err = resolve("main", &deps).unwrap_err();
    assert_eq!(
        err.message(),
        "main is not a release version (X.Y.Z or vX.Y.Z)"
    );
    let release = resolve("v0.3.0", &deps).unwrap();
    assert_eq!(
        (release.version.as_str(), release.tag.as_str()),
        (OLD, "v0.3.0")
    );

    let (blind, _) = user_deps(&env, Arc::new(FakeExec::new()), Answer::Taken);
    let err = resolve("latest", &blind).unwrap_err();
    assert!(
        err.message()
            .starts_with("cannot read the newest release: no way to read GitHub"),
        "{err}"
    );

    let (empty, _) = user_deps(&env, Arc::new(gh_answering(&json!([]))), Answer::Taken);
    let err = resolve("latest", &empty).unwrap_err();
    assert_eq!(
        err.message(),
        "Les-Sherpas/overlord has no release carrying a .deb yet"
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
        release::cached(&world.state_dir())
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
        let says = source.host_says();
        let err = upgrade(false, "latest", &deps).await.unwrap_err();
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
async fn an_apt_server_hands_a_release_to_its_upgrade_unit() {
    let world = World::new();
    let env = world_env(&world);
    install_pin(&world, OLD);
    let (deps, asked) = user_deps(&env, github(), Answer::Taken);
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

// ── the queue ──

#[tokio::test]
async fn the_real_hand_off_refuses_a_host_no_upgrade_job_serves() {
    let hand = real_hand_off(Arc::new(FixedClock::new(T0)), UpgradeSource::Container);
    let err = hand(NEW.to_owned()).await.unwrap_err();
    assert!(
        err.message()
            .ends_with("Upgrade now is not available here."),
        "{err}"
    );
    let hand = real_hand_off(Arc::new(FixedClock::new(T0)), UpgradeSource::Apt);
    let err = hand("main".to_owned()).await.unwrap_err();
    assert_eq!(err.message(), "not a release version (X.Y.Z): main");
}

#[test]
fn a_host_with_no_upgrade_job_has_no_last_result() {
    assert_eq!(real_last_result(UpgradeSource::Container)(), None);
}
