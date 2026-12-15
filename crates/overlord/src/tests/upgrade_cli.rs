//! The TS upgrade advise and panel cases against a state dir holding the last release check,
//! and the `version` and `upgrade` verbs run in this process against a `gh` scripted on a `FakeExec`. `store`, `queue`,
//! `apply`, `release` and `statusOf` are the modules' own unit tests. `packaging/macos/upgrade-job.sh` runs against fake
//! Rust trees (`bin/overlord`), and refuses a rollback to a pre-cutover TS one (no `bin/overlord`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::log_support::capture;
use crate::cli::{Inputs, Invocation, registry};
use crate::pins::{PinInput, Store};
use crate::rpc::fake::FakeHost;
use crate::store::stored::{forget_value, store_value};
use crate::upgrade::advise::{AdviseDeps, NO_RESULT_SECONDS, PIN_SOURCE, advise_pass};
use crate::upgrade::channel::Channel;
use crate::upgrade::panel::{PanelDeps, UpgradeState, cancel_now, read_status, upgrade_now};
use crate::upgrade::queue::{Handoff, LastResult, UpgradeJob};
use crate::upgrade::release::{Latest, Release, cached, latest_file};
use crate::upgrade::run::{HandOffFn, UpgradeDeps, User, health_commit, rollback_run};
use crate::upgrade::source::UpgradeSource;
use crate::upgrade::store::{arm, cancel, fail, latest, mark_requested, open_upgrade};
use overlord_core::exec::{Exec, FakeExec, Ran};
use overlord_core::http::HttpRoute;
use overlord_core::levels::Level;
use overlord_core::version::Pin;
use overlord_core::{Clock, Env, Error, FixedClock};
use overlord_db::{Db, testdb};
use overlord_testkit::{World, fake_origin, json_reply};
use serde_json::{Value, json};

const T0: f64 = 1_800_000_000.0;
const KEY: &str = "/test/r";
const INSTALLED: &str = "0.3.0";
const NEWEST: &str = "0.4.0";

fn release(version: &str) -> Release {
    Release {
        version: version.to_owned(),
        tag: format!("v{version}"),
        notes_url: format!("https://github.com/Les-Sherpas/overlord/releases/tag/v{version}"),
    }
}

/// What a release check at `ts` that found `version` leaves in `state`.
fn keep_latest(state: &Path, version: Option<&str>, ts: f64) {
    let latest = Latest {
        checked_ts: ts,
        channel: Channel::Repository,
        release: version.map(release),
        error: None,
    };
    let file = latest_file(state);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, serde_json::to_string(&latest).unwrap()).unwrap();
}

fn pin_of(version: Option<&str>) -> Pin {
    Pin {
        version: version.map(str::to_owned),
        tag: version.map(|v| format!("v{v}")),
        commit: Some("c".repeat(40)),
        file: PathBuf::from("test"),
        why: None,
    }
}

fn world_db() -> Db {
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES (?1, 'Q', 'lead', 1, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db
}

/// `gh` logged in to one working account, whose release list holds `releases`.
pub(super) fn gh_answering(releases: &Value) -> FakeExec {
    FakeExec::new()
        .on(
            "gh auth status",
            Ran::ok(r#"{"hosts":{"github.com":[{"login":"t","active":true,"state":"success"}]}}"#),
        )
        .on("gh auth token", Ran::ok("tok\n"))
        .on("releases?per_page=30", Ran::ok(releases.to_string()))
        .otherwise(Ran::code(1))
}

/// One GitHub release as its API lists it, carrying its runtime.
pub(super) fn gh_release(version: &str) -> Value {
    json!({
        "tag_name": format!("v{version}"),
        "draft": false,
        "prerelease": false,
        "html_url": format!("https://github.com/Les-Sherpas/overlord/releases/tag/v{version}"),
        "assets": [
            { "name": format!("overlord-{version}-darwin-arm64.tar.gz") },
            { "name": "SHA256SUMS" },
        ],
    })
}

/// The advisor's world: the state dir holding the last release check, a db and the fake job. This process has
/// asked GitHub already, so a pass reads the kept check unless a test says otherwise.
struct Advise {
    _dir: tempfile::TempDir,
    state: PathBuf,
    cursor: PathBuf,
    exec: Arc<FakeExec>,
    checked: Arc<AtomicBool>,
    db: Mutex<Db>,
    rewrite: Arc<Mutex<Vec<String>>>,
    handed: Arc<Mutex<Vec<String>>>,
    source: UpgradeSource,
}

impl Advise {
    fn new() -> Advise {
        Advise::with_exec(FakeExec::new())
    }

    fn with_exec(exec: FakeExec) -> Advise {
        let dir = tempfile::tempdir().unwrap();
        let db = world_db();
        // Auto-upgrade is opt-in: the tests that arm a countdown run with it on.
        store_value(&db, KEY, "upgrade.auto", "on", T0).unwrap();
        Advise {
            state: dir.path().join("state"),
            cursor: dir.path().join("cursor"),
            _dir: dir,
            exec: Arc::new(exec),
            checked: Arc::new(AtomicBool::new(true)),
            db: Mutex::new(db),
            rewrite: Arc::new(Mutex::new(Vec::new())),
            handed: Arc::new(Mutex::new(Vec::new())),
            source: UpgradeSource::Launchd,
        }
    }

    /// The last check found `version`.
    fn released(&self, version: &str) {
        keep_latest(&self.state, Some(version), T0);
    }

    fn deps(&self, installed: Option<&str>, last: Option<LastResult>, now: f64) -> AdviseDeps {
        let handed = Arc::clone(&self.handed);
        let rewrite = Arc::clone(&self.rewrite);
        AdviseDeps {
            now,
            exec: Arc::<FakeExec>::clone(&self.exec),
            rebrief: Arc::new(move |key: String| {
                rewrite.lock().unwrap().push(key);
                Box::pin(std::future::ready(Ok(())))
            }),
            pin: pin_of(installed),
            cursor: self.cursor.clone(),
            state: self.state.clone(),
            checked: Arc::clone(&self.checked),
            hand_off: Arc::new(move |request: String| {
                handed.lock().unwrap().push(request);
                Box::pin(std::future::ready(Ok(Handoff::Taken)))
            }),
            source: self.source,
            last_result: Arc::new(move || last.clone()),
            job: UpgradeJob::of(
                self.source,
                &Env::empty().with("OVERLORD_STATE_DIR", "/state"),
            )
            .unwrap(),
            env: Env::empty(),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        }
    }

    async fn pass(&self, installed: Option<&str>, last: Option<LastResult>) -> Value {
        self.pass_at(installed, last, T0).await
    }

    async fn pass_at(&self, installed: Option<&str>, last: Option<LastResult>, now: f64) -> Value {
        advise_pass(&self.db, KEY, &self.deps(installed, last, now))
            .await
            .unwrap()
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Db> {
        self.db.lock().unwrap()
    }

    fn pins(&self) -> Vec<crate::pins::PinView> {
        Store::new(&self.db(), KEY).list(false).unwrap()
    }

    fn handed(&self) -> Vec<String> {
        self.handed.lock().unwrap().clone()
    }

    fn github_calls(&self) -> usize {
        self.exec
            .calls()
            .iter()
            .filter(|c| c.argv.join(" ").contains("releases?per_page=30"))
            .count()
    }
}

#[tokio::test]
async fn arms_a_countdown_marks_it_told_without_telling_the_main_and_keeps_the_pin_still() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    a.pass(Some(INSTALLED), None).await;
    let text = logs.text();
    assert!(
        text.contains("overlordd: upgrade: 0.4.0 armed, fires at "),
        "{text}"
    );
    assert!(
        text.contains("overlordd: upgrade /test/r: main session not told (quiet): "),
        "{text}"
    );
    let open = open_upgrade(&a.db()).unwrap().unwrap();
    assert_eq!((open.target.as_str(), open.requested_ts), (NEWEST, None));
    assert_eq!(open.fire_ts, Some(T0 + 600.0));
    assert!(
        open.told.as_deref().is_some_and(|t| t.contains("armed")),
        "{:?}",
        open.told
    );
    let pins = a.pins();
    assert_eq!(pins[0].level, Level::Medium);
    assert_eq!(pins[0].cmd.as_deref(), Some("overlord upgrade --cancel"));
    assert!(pins[0].title.contains(NEWEST), "{}", pins[0].title);

    a.pass(Some(INSTALLED), None).await;
    assert_eq!(a.pins().len(), 1);
    assert_eq!(open_upgrade(&a.db()).unwrap().unwrap().told, open.told);
}

impl Advise {
    /// The same world on a host whose upgrades come from `source`.
    fn from(source: UpgradeSource) -> Advise {
        Advise {
            source,
            ..Advise::new()
        }
    }
}

#[tokio::test]
async fn a_host_that_arms_no_countdown_hears_of_the_release_but_is_never_armed_or_handed_off() {
    for (source, cmd) in [
        (UpgradeSource::Apt, Some("overlord upgrade --ref 0.4.0")),
        (UpgradeSource::Container, None),
        (UpgradeSource::Host, None),
    ] {
        // `upgrade.auto` is on in this world, and the countdown's ten minutes pass.
        let a = Advise::from(source);
        a.released(NEWEST);
        let out = a.pass(Some(INSTALLED), None).await;
        assert!(
            out["summary"]
                .as_str()
                .unwrap()
                .starts_with("available 0.4.0"),
            "{out}"
        );
        a.pass_at(Some(INSTALLED), None, T0 + 3600.0).await;
        assert_eq!(open_upgrade(&a.db()).unwrap(), None);
        assert_eq!(latest(&a.db()).unwrap(), None);
        assert_eq!(a.handed(), Vec::<String>::new());
        let pins = a.pins();
        assert_eq!(pins.len(), 1);
        // apt's upgrade unit installs on demand: the pin offers the command that asks it.
        assert_eq!(
            (pins[0].title.as_str(), pins[0].cmd.as_deref()),
            ("Overlord 0.4.0 is released (installed 0.3.0)", cmd)
        );
    }
}

#[tokio::test]
async fn asks_github_at_its_first_pass_then_only_once_the_kept_check_is_old() {
    let a = Advise::with_exec(gh_answering(&json!([
        gh_release("0.3.9"),
        gh_release(NEWEST),
        { "tag_name": "v9.0.0", "draft": true, "assets": [] },
    ])));
    a.checked.store(false, Ordering::SeqCst);
    a.pass(Some(INSTALLED), None).await;
    assert_eq!(a.github_calls(), 1);
    let kept = cached(&a.state, Channel::Repository).unwrap();
    assert_eq!(
        (kept.checked_ts, kept.release, kept.error),
        (T0, Some(release(NEWEST)), None)
    );
    assert_eq!(open_upgrade(&a.db()).unwrap().unwrap().target, NEWEST);
    // Every pass reads the kept check until it is fifteen minutes old.
    a.pass_at(Some(INSTALLED), None, T0 + 300.0).await;
    assert_eq!(a.github_calls(), 1);
    a.pass_at(Some(INSTALLED), None, T0 + 15.0 * 60.0).await;
    assert_eq!(a.github_calls(), 2);
}

#[tokio::test]
async fn a_failed_check_keeps_the_release_the_last_one_found() {
    let (_log, logs) = capture();
    let a = Advise::with_exec(FakeExec::new().otherwise(Ran::code(1)));
    a.released(NEWEST);
    a.checked.store(false, Ordering::SeqCst);
    a.pass(Some(INSTALLED), None).await;
    assert!(
        logs.text()
            .contains("overlordd: upgrade: release check failed: no way to read GitHub"),
        "{}",
        logs.text()
    );
    let kept = cached(&a.state, Channel::Repository).unwrap();
    assert_eq!(kept.release, Some(release(NEWEST)));
    assert!(kept.error.unwrap().contains("no way to read GitHub"));
    assert_eq!(open_upgrade(&a.db()).unwrap().unwrap().target, NEWEST);
}

#[tokio::test]
async fn a_switch_of_channel_asks_the_new_one_at_once_and_never_offers_the_old_ones_release() {
    // The tap ships the installed version; the repository's fresh check found a newer one.
    let a = Advise::with_exec(fake_tap(INSTALLED, &[INSTALLED]));
    a.released(NEWEST);
    store_value(&a.db(), KEY, "upgrade.channel", "homebrew-tap", T0).unwrap();
    let out = a.pass(Some(INSTALLED), None).await;
    let cask_reads = a
        .exec
        .calls()
        .iter()
        .filter(|c| c.argv.join(" ").contains("contents/Casks/overlord.rb"))
        .count();
    assert_eq!(
        cask_reads, 1,
        "a fresh check of the other channel is no check"
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    assert!(
        out["summary"]
            .as_str()
            .unwrap()
            .starts_with("current 0.3.0"),
        "{out}"
    );
    assert_eq!(a.pins(), []);
    assert_eq!(
        cached(&a.state, Channel::HomebrewTap)
            .unwrap()
            .release
            .unwrap()
            .tag,
        "overlord-v0.3.0"
    );
}

#[tokio::test]
async fn fires_at_its_fire_time() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, Some(INSTALLED)).unwrap();
    a.pass(Some(INSTALLED), None).await;
    assert!(
        logs.text()
            .contains("overlordd: upgrade: 0.4.0 handed to the upgrade job"),
        "{}",
        logs.text()
    );
    assert_eq!(a.handed(), [NEWEST]);
    assert_eq!(
        open_upgrade(&a.db()).unwrap().unwrap().requested_ts,
        Some(T0)
    );
    assert_eq!(a.pins()[0].cmd, None);
}

#[tokio::test]
async fn reports_the_jobs_failure_once_and_offers_the_retry() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    let row = arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, None).unwrap();
    mark_requested(&a.db(), row.id, T0 - 900.0, None).unwrap();
    let last = LastResult {
        ts: 1_800_000_000 - 800,
        target: NEWEST.to_owned(),
        code: 1,
    };
    a.pass(Some(INSTALLED), Some(last.clone())).await;
    assert!(
        logs.text()
            .contains("overlordd: upgrade: 0.4.0 failed: exit 1"),
        "{}",
        logs.text()
    );
    assert!(
        logs.text()
            .contains("overlordd: upgrade /test/r: main session not told (quiet): "),
        "{}",
        logs.text()
    );
    assert_eq!(
        latest(&a.db()).unwrap().unwrap().outcome.as_deref(),
        Some("failed: exit 1")
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    let failed = latest(&a.db()).unwrap().unwrap();
    assert!(
        failed.told.as_deref().is_some_and(|t| t.contains("failed")),
        "{:?}",
        failed.told
    );
    let pins = a.pins();
    assert_eq!(pins[0].level, Level::Medium);
    assert_eq!(
        pins[0].cmd,
        Some(format!("overlord upgrade --ref {NEWEST}"))
    );
    assert!(pins[0].title.contains("failed on the Mac"));
    assert!(pins[0].text.starts_with("exit 1"), "{}", pins[0].text);

    a.pass(Some(INSTALLED), Some(last)).await;
    assert_eq!(latest(&a.db()).unwrap().unwrap().told, failed.told);
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
}

#[tokio::test]
async fn lands_the_open_row_from_the_jobs_exit_0_after_the_request() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    let row = arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, None).unwrap();
    mark_requested(&a.db(), row.id, T0 - 900.0, None).unwrap();
    store_value(&a.db(), KEY, "upgrade.auto", "off", T0).unwrap();
    // An exit 0 from before the request is another run's: it settles nothing.
    let early = LastResult {
        ts: 1_800_000_000 - 2000,
        target: NEWEST.to_owned(),
        code: 0,
    };
    a.pass(Some(INSTALLED), Some(early)).await;
    assert_eq!(open_upgrade(&a.db()).unwrap().unwrap().id, row.id);
    let ours = LastResult {
        ts: 1_800_000_000 - 800,
        target: NEWEST.to_owned(),
        code: 0,
    };
    a.pass(Some(INSTALLED), Some(ours)).await;
    assert!(
        logs.text()
            .contains("overlordd: upgrade: 0.4.0 installed by the upgrade job, row landed"),
        "{}",
        logs.text()
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    assert_eq!(
        latest(&a.db()).unwrap().unwrap().outcome.as_deref(),
        Some("landed")
    );
}

#[tokio::test]
async fn lands_rewrites_every_workspaces_briefs_once_and_closes_the_pin() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    let row = arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, None).unwrap();
    mark_requested(&a.db(), row.id, T0 - 900.0, None).unwrap();
    let running = PinInput {
        title: "running".into(),
        text: String::new(),
        links: Vec::new(),
        cmd: None,
        level: Level::Low,
        until: None,
        expires_in: None,
        doc: None,
    };
    Store::new(&a.db(), KEY)
        .keep_source_pin(PIN_SOURCE, T0 - 900.0, Some(&running))
        .unwrap();

    a.pass(Some(NEWEST), None).await;
    let text = logs.text();
    assert!(
        text.contains("overlordd: upgrade: 0.4.0 installed, the open row landed"),
        "{text}"
    );
    assert!(
        text.contains("overlordd: upgrade: 0.4.0 installed, briefs rewritten"),
        "{text}"
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    assert_eq!(*a.rewrite.lock().unwrap(), [KEY]);
    assert_eq!(
        std::fs::read_to_string(&a.cursor).unwrap(),
        format!("{NEWEST}\n")
    );
    assert_eq!(a.pins(), []);

    a.pass(Some(NEWEST), None).await;
    assert_eq!(*a.rewrite.lock().unwrap(), [KEY]);
}

#[tokio::test]
async fn with_upgrade_auto_off_or_unset_only_the_advice_pin() {
    for unset in [false, true] {
        let a = Advise::new();
        a.released(NEWEST);
        if unset {
            forget_value(&a.db(), KEY, "upgrade.auto").unwrap();
        } else {
            store_value(&a.db(), KEY, "upgrade.auto", "off", T0).unwrap();
        }
        a.pass(Some(INSTALLED), None).await;
        assert_eq!(open_upgrade(&a.db()).unwrap(), None);
        let pins = a.pins();
        assert_eq!(pins[0].level, Level::Low);
        assert_eq!(
            pins[0].cmd,
            Some(format!("overlord upgrade --ref {NEWEST}"))
        );
        assert!(pins[0].title.contains(&format!("installed {INSTALLED}")));
    }
}

#[tokio::test]
async fn never_rearms_a_cancelled_release_and_a_newer_one_does() {
    let a = Advise::new();
    a.released(NEWEST);
    arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, None).unwrap();
    cancel(&a.db(), "Q", T0 - 1100.0).unwrap();
    a.pass(Some(INSTALLED), None).await;
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);

    a.released("0.4.1");
    a.pass(Some(INSTALLED), None).await;
    assert_eq!(open_upgrade(&a.db()).unwrap().unwrap().target, "0.4.1");
}

#[tokio::test]
async fn turning_upgrade_auto_off_cancels_an_armed_countdown_and_leaves_the_advice() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    a.pass(Some(INSTALLED), None).await;
    let armed = open_upgrade(&a.db()).unwrap().unwrap();
    store_value(&a.db(), KEY, "upgrade.auto", "off", T0).unwrap();
    a.pass_at(Some(INSTALLED), None, T0 + 60.0).await;
    assert!(
        logs.text()
            .contains("overlordd: upgrade: 0.4.0 cancelled, upgrade.auto is off"),
        "{}",
        logs.text()
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    let row = latest(&a.db()).unwrap().unwrap();
    assert_eq!(row.id, armed.id);
    let outcome = row.outcome.unwrap();
    assert!(
        outcome.starts_with("cancelled") && outcome.contains("upgrade.auto off"),
        "{outcome}"
    );
    let pins = a.pins();
    assert_eq!(pins[0].level, Level::Low);
    assert_eq!(
        pins[0].cmd,
        Some(format!("overlord upgrade --ref {NEWEST}"))
    );
    assert_eq!(a.handed(), Vec::<String>::new());
}

#[tokio::test]
async fn a_newer_release_retargets_the_armed_countdown_in_place() {
    let a = Advise::new();
    a.released(NEWEST);
    a.pass(Some(INSTALLED), None).await;
    let armed = open_upgrade(&a.db()).unwrap().unwrap();
    a.released("0.4.1");
    a.pass_at(Some(INSTALLED), None, T0 + 60.0).await;
    let open = open_upgrade(&a.db()).unwrap().unwrap();
    assert_eq!((open.id, open.target.as_str()), (armed.id, "0.4.1"));
    assert_eq!(open.requested_ts, None);
    assert_eq!(a.handed(), Vec::<String>::new());
}

#[tokio::test]
async fn a_fired_upgrade_the_job_never_answers_fails_once_its_silence_runs_out() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    let row = arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, None).unwrap();
    mark_requested(&a.db(), row.id, T0 - 900.0, None).unwrap();
    a.pass_at(Some(INSTALLED), None, T0 - 900.0 + NO_RESULT_SECONDS)
        .await;
    assert_eq!(open_upgrade(&a.db()).unwrap().unwrap().id, row.id);
    a.pass_at(Some(INSTALLED), None, T0 - 900.0 + NO_RESULT_SECONDS + 1.0)
        .await;
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    let outcome = latest(&a.db()).unwrap().unwrap().outcome.unwrap();
    assert_eq!(
        outcome,
        format!("failed: no result after {} min", NO_RESULT_SECONDS / 60.0)
    );
    assert!(
        logs.text()
            .contains("overlordd: upgrade: 0.4.0 failed: no result from the upgrade job"),
        "{}",
        logs.text()
    );
}

#[tokio::test]
async fn a_firing_the_job_does_not_take_fails_its_row_with_the_reason() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    let row = arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, Some(INSTALLED)).unwrap();
    let mut deps = a.deps(Some(INSTALLED), None, T0);
    deps.hand_off = Arc::new(|_request: String| {
        Box::pin(std::future::ready(Ok(Handoff::NotTaken(
            "not loaded".to_owned(),
        ))))
    });
    advise_pass(&a.db, KEY, &deps).await.unwrap();
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
    let settled = latest(&a.db()).unwrap().unwrap();
    assert_eq!(settled.id, row.id);
    assert_eq!(settled.outcome.as_deref(), Some("failed: not loaded"));
    assert!(
        logs.text()
            .contains("overlordd: upgrade: 0.4.0 not handed off: not loaded"),
        "{}",
        logs.text()
    );
}

#[tokio::test]
async fn a_hand_off_that_errors_fails_the_row_with_the_error_and_the_next_firing_retries() {
    let a = Advise::new();
    a.released(NEWEST);
    let row = arm(&a.db(), &Env::empty(), NEWEST, T0 - 1200.0, Some(INSTALLED)).unwrap();
    let mut deps = a.deps(Some(INSTALLED), None, T0);
    deps.hand_off = Arc::new(|_request: String| {
        Box::pin(std::future::ready(Err(Error::refused(
            "not a release version",
        ))))
    });
    advise_pass(&a.db, KEY, &deps).await.unwrap();
    let settled = latest(&a.db()).unwrap().unwrap();
    assert_eq!(settled.id, row.id);
    assert_eq!(
        settled.outcome.as_deref(),
        Some("failed: not a release version")
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
}

#[tokio::test]
async fn a_brief_that_cannot_be_rewritten_is_logged_and_retried_by_the_next_pass() {
    let (_log, logs) = capture();
    let a = Advise::new();
    a.released(NEWEST);
    let mut deps = a.deps(Some(NEWEST), None, T0);
    deps.rebrief = Arc::new(|key: String| {
        Box::pin(std::future::ready(Err(Error::refused(format!(
            "{key} has no main session"
        )))))
    });
    advise_pass(&a.db, KEY, &deps).await.unwrap();
    assert!(
        logs.text()
            .contains("overlordd: upgrade: briefs not rewritten: /test/r has no main session"),
        "{}",
        logs.text()
    );
    assert!(!a.cursor.exists(), "the cursor stays where it was");
    a.pass(Some(NEWEST), None).await;
    assert_eq!(*a.rewrite.lock().unwrap(), [KEY]);
    assert_eq!(
        std::fs::read_to_string(&a.cursor).unwrap(),
        format!("{NEWEST}\n")
    );
}

#[tokio::test]
async fn with_no_release_known_the_summary_is_unknown_and_unversioned() {
    let mut pin = pin_of(None);
    pin.commit = None;
    let a = Advise::new();
    let mut deps = a.deps(None, None, T0);
    deps.pin = pin;
    let out = advise_pass(&a.db, KEY, &deps).await.unwrap();
    assert!(
        out["summary"]
            .as_str()
            .unwrap()
            .starts_with("unknown unversioned pin"),
        "{out}"
    );
    assert_eq!(open_upgrade(&a.db()).unwrap(), None);
}

#[tokio::test]
async fn at_or_past_the_newest_release_nothing_is_armed_or_pinned() {
    let a = Advise::new();
    a.released(NEWEST);
    for installed in [NEWEST, "0.5.0"] {
        let out = a.pass(Some(installed), None).await;
        assert!(
            out["summary"].as_str().unwrap().starts_with("current"),
            "{out}"
        );
        assert_eq!(open_upgrade(&a.db()).unwrap(), None);
        assert_eq!(a.pins(), []);
    }
    assert_eq!(a.handed(), Vec::<String>::new());
}

// ── the panel ──

struct Panel {
    _dir: tempfile::TempDir,
    state: PathBuf,
    db: Mutex<Db>,
    handed: Arc<Mutex<Vec<String>>>,
    source: UpgradeSource,
    job: Option<UpgradeJob>,
}

impl Panel {
    /// The last release check found `newest`.
    fn new(newest: &str) -> Panel {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        keep_latest(&state, Some(newest), T0 - 60.0);
        Panel {
            _dir: dir,
            state,
            db: Mutex::new(world_db()),
            handed: Arc::new(Mutex::new(Vec::new())),
            source: UpgradeSource::Launchd,
            job: None,
        }
    }

    fn deps_with(&self, installed: &str, answer: Handoff, last: Option<LastResult>) -> PanelDeps {
        let handed = Arc::clone(&self.handed);
        let pin = pin_of(Some(installed));
        PanelDeps {
            env: Env::empty().with("OVERLORD_UPGRADE_WORKSPACE", KEY),
            state: self.state.clone(),
            pin: Arc::new(move || pin.clone()),
            // Reads never ask GitHub: any call fails the test's expectations loudly.
            exec: Arc::new(FakeExec::new()),
            clock: Arc::new(FixedClock::new(T0)),
            hand_off: Arc::new(move |request: String| {
                handed.lock().unwrap().push(request);
                Box::pin(std::future::ready(Ok::<_, Error>(answer.clone())))
            }),
            source: self.source,
            last_result: Arc::new(move || last.clone()),
            job: self.job.clone(),
        }
    }

    fn deps(&self, installed: &str) -> PanelDeps {
        self.deps_with(installed, Handoff::Taken, None)
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Db> {
        self.db.lock().unwrap()
    }

    fn handed(&self) -> Vec<String> {
        self.handed.lock().unwrap().clone()
    }

    /// Upgrade now as the route runs it: the status read first, then the press.
    async fn upgrade_now(&self, target: &str, deps: &PanelDeps) -> Result<Value, Error> {
        let status = read_status(&self.db(), deps)?;
        let requested = upgrade_now(&self.db, status, target, "web:user", deps).await?;
        Ok(serde_json::to_value(requested)?)
    }
}

#[tokio::test]
async fn a_host_that_installs_releases_itself_says_so_reads_auto_as_off_and_refuses_upgrade_now() {
    let mut p = Panel::new(NEWEST);
    store_value(&p.db(), KEY, "upgrade.auto", "on", T0).unwrap();
    let launchd = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(
        (launchd.auto, launchd.host_managed, launchd.installs_now),
        (true, None, true)
    );
    for source in [UpgradeSource::Container, UpgradeSource::Host] {
        p.source = source;
        let says = source.host_says().unwrap();
        let status = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
        assert_eq!(
            (
                status.auto,
                status.host_managed.as_deref(),
                status.installs_now,
                status.state
            ),
            (false, Some(says), false, UpgradeState::Available)
        );
        assert_eq!(status.target.as_deref(), Some(NEWEST));
        let err = p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap_err();
        assert!(err.message().starts_with(says), "{}", err.message());
        assert_eq!(p.handed(), Vec::<String>::new());
        assert_eq!(open_upgrade(&p.db()).unwrap(), None);
    }
}

#[tokio::test]
async fn an_apt_server_upgrades_now_shows_the_units_log_and_its_failure_and_arms_nothing() {
    let mut p = Panel::new(NEWEST);
    store_value(&p.db(), KEY, "upgrade.auto", "on", T0).unwrap();
    let apt = tempfile::tempdir().unwrap();
    let dir = apt.path().to_owned();
    p.source = UpgradeSource::Apt;
    p.job = Some(UpgradeJob::Apt { dir: dir.clone() });
    std::fs::write(dir.join("upgrade.log"), "a log of an older run\n").unwrap();
    let status = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(
        (
            status.auto,
            status.host_managed.as_deref(),
            status.installs_now,
            status.state,
            status.log_tail
        ),
        (
            false,
            UpgradeSource::Apt.host_says(),
            true,
            UpgradeState::Available,
            None
        )
    );

    let answer = p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap();
    assert_eq!(answer["action"], "handed-off");
    assert_eq!(p.handed(), [NEWEST]);
    std::fs::write(
        dir.join("upgrade.log"),
        "overlord-upgrade: apt-get install overlord=0.4.0\nUnpacking overlord (0.4.0) over (0.3.0) ...\n",
    )
    .unwrap();
    let running = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(running.state, UpgradeState::Running);
    assert_eq!(
        running.log_tail.as_deref(),
        Some(
            "overlord-upgrade: apt-get install overlord=0.4.0\nUnpacking overlord (0.4.0) over (0.3.0) ..."
        )
    );
    let err = p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap_err();
    assert_eq!(
        err.message(),
        "the upgrade to 0.4.0 is already running on the server"
    );

    // The unit's run ended non-zero: the old version still runs, the failure and apt's words show, and a retry is taken.
    std::fs::write(
        dir.join("upgrade.log"),
        "E: Version '0.4.0' for 'overlord' was not found\n",
    )
    .unwrap();
    let ended = Some(LastResult {
        ts: 1_800_000_000,
        target: NEWEST.to_owned(),
        code: 100,
    });
    let failed = read_status(&p.db(), &p.deps_with(INSTALLED, Handoff::Taken, ended)).unwrap();
    assert_eq!(
        (
            failed.state,
            failed.outcome.as_deref(),
            failed.log_tail.as_deref(),
            failed.installed.as_deref()
        ),
        (
            UpgradeState::Failed,
            Some("failed: exit 100"),
            Some("E: Version '0.4.0' for 'overlord' was not found"),
            Some(INSTALLED)
        )
    );
    p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap();
    assert_eq!(p.handed(), [NEWEST, NEWEST]);

    // The new version answers after the restart: the row lands and the log is no longer shown.
    let landed = read_status(&p.db(), &p.deps(NEWEST)).unwrap();
    assert_eq!(
        (landed.state, landed.log_tail, landed.installed.as_deref()),
        (UpgradeState::Current, None, Some(NEWEST))
    );
}

#[test]
fn shows_the_newest_release_and_reads_upgrade_auto_on_the_host_workspace() {
    let p = Panel::new(NEWEST);
    let off = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert!(!off.auto);
    assert_eq!(off.workspace, KEY);
    assert_eq!(off.state, UpgradeState::Available);
    assert_eq!(off.target.as_deref(), Some(NEWEST));
    assert_eq!(off.installed.as_deref(), Some(INSTALLED));
    assert_eq!(off.latest.as_deref(), Some(NEWEST));
    assert_eq!(off.notes_url, Some(release(NEWEST).notes_url));
    assert_eq!(off.checked_ts, Some(T0 - 60.0));
    store_value(&p.db(), KEY, "upgrade.auto", "on", T0).unwrap();
    assert!(read_status(&p.db(), &p.deps(INSTALLED)).unwrap().auto);
    // Another channel's check is no check: nothing is offered until the new channel answers.
    store_value(&p.db(), KEY, "upgrade.channel", "homebrew-tap", T0).unwrap();
    let tap = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!((tap.latest, tap.state), (None, UpgradeState::Unknown));
}

#[test]
fn is_current_at_the_newest_release_and_follows_the_open_row() {
    let p = Panel::new(INSTALLED);
    assert_eq!(
        read_status(&p.db(), &p.deps(INSTALLED)).unwrap().state,
        UpgradeState::Current
    );
    keep_latest(&p.state, Some(NEWEST), T0);
    let armed = arm(&p.db(), &Env::empty(), NEWEST, T0, Some(INSTALLED)).unwrap();
    let s = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(
        (s.state, s.target.as_deref()),
        (UpgradeState::Armed, Some(NEWEST))
    );
    mark_requested(&p.db(), armed.id, T0 + 600.0, Some(INSTALLED)).unwrap();
    let s = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(
        (s.state, s.requested_ts),
        (UpgradeState::Running, Some(T0 + 600.0))
    );
    fail(&p.db(), armed.id, "exit 1", T0 + 700.0, "t").unwrap();
    let s = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(
        (s.state, s.outcome.as_deref()),
        (UpgradeState::Failed, Some("failed: exit 1"))
    );
}

#[test]
fn settles_a_running_upgrade_as_soon_as_its_end_is_known() {
    let p = Panel::new(NEWEST);
    let id = arm(&p.db(), &Env::empty(), NEWEST, T0, Some(INSTALLED))
        .unwrap()
        .id;
    mark_requested(&p.db(), id, T0 + 600.0, Some(INSTALLED)).unwrap();
    // The new overlordd answers from the target before the job writes its result: the pin is the install.
    let s = read_status(&p.db(), &p.deps(NEWEST)).unwrap();
    assert_eq!(
        (s.state, s.installed.as_deref()),
        (UpgradeState::Current, Some(NEWEST))
    );
    assert_eq!(
        latest(&p.db()).unwrap().unwrap().outcome.as_deref(),
        Some("landed")
    );

    keep_latest(&p.state, Some("0.5.0"), T0 + 650.0);
    let id = arm(&p.db(), &Env::empty(), "0.5.0", T0 + 700.0, Some(NEWEST))
        .unwrap()
        .id;
    mark_requested(&p.db(), id, T0 + 800.0, Some(NEWEST)).unwrap();
    let last = LastResult {
        ts: 1_800_000_900,
        target: "0.5.0".to_owned(),
        code: 1,
    };
    let s = read_status(&p.db(), &p.deps_with(NEWEST, Handoff::Taken, Some(last))).unwrap();
    assert_eq!(
        (s.state, s.outcome.as_deref()),
        (UpgradeState::Failed, Some("failed: exit 1"))
    );
}

#[test]
fn a_cancelled_countdown_reads_available_and_no_check_yet_unknown() {
    let p = Panel::new(NEWEST);
    arm(&p.db(), &Env::empty(), NEWEST, T0, Some(INSTALLED)).unwrap();
    cancel(&p.db(), "user", T0 + 1.0).unwrap();
    let s = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(s.state, UpgradeState::Available);
    assert!(s.outcome.unwrap().starts_with("cancelled"));
    std::fs::remove_file(latest_file(&p.state)).unwrap();
    let s = read_status(&p.db(), &p.deps(INSTALLED)).unwrap();
    assert_eq!(
        (s.state, s.target, s.checked_ts),
        (UpgradeState::Unknown, None, None)
    );
}

#[tokio::test]
async fn upgrade_now_hands_the_newest_release_and_refuses_a_current_or_running_one() {
    let p = Panel::new(NEWEST);
    let err = p.upgrade_now(NEWEST, &p.deps(NEWEST)).await.unwrap_err();
    assert!(err.message().contains("nothing to upgrade to"), "{err}");
    // An armed countdown fires now, with its own row.
    let armed = arm(&p.db(), &Env::empty(), NEWEST, T0, Some(INSTALLED)).unwrap();
    let out = p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap();
    assert_eq!(
        (out["action"].as_str(), out["target"].as_str()),
        (Some("handed-off"), Some(NEWEST))
    );
    assert_eq!(p.handed(), [NEWEST]);
    let open = open_upgrade(&p.db()).unwrap().unwrap();
    assert_eq!((open.id, open.by.as_str()), (armed.id, "web:user"));
    assert!(open.requested_ts.is_some());
    let err = p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap_err();
    assert!(err.message().contains("already running"), "{err}");
}

#[tokio::test]
async fn upgrade_now_refuses_a_target_a_newer_release_replaced() {
    let p = Panel::new("0.5.0");
    let err = p.upgrade_now(NEWEST, &p.deps(INSTALLED)).await.unwrap_err();
    assert!(err.is_refusal());
    assert_eq!(p.handed(), Vec::<String>::new());
}

#[tokio::test]
async fn a_job_that_does_not_take_the_request_fails_the_row_and_asks_a_person() {
    let p = Panel::new(NEWEST);
    let refused = p.deps_with(INSTALLED, Handoff::NotTaken("not loaded".into()), None);
    let err = p.upgrade_now(NEWEST, &refused).await.unwrap_err();
    assert!(matches!(err, Error::NeedsHuman { .. }), "{err:?}");
    assert!(
        latest(&p.db())
            .unwrap()
            .unwrap()
            .outcome
            .unwrap()
            .starts_with("failed")
    );
}

#[test]
fn cancel_now_cancels_an_armed_countdown_and_refuses_with_none() {
    let p = Panel::new(NEWEST);
    arm(&p.db(), &Env::empty(), NEWEST, T0, Some(INSTALLED)).unwrap();
    assert_eq!(
        cancel_now(&p.db(), "web:user", &p.deps(INSTALLED)).unwrap(),
        crate::upgrade::run::UpgradeCancelled::Cancelled {
            cancelled: NEWEST.to_owned()
        }
    );
    assert_eq!(open_upgrade(&p.db()).unwrap(), None);
    let err = cancel_now(&p.db(), "web:user", &p.deps(INSTALLED)).unwrap_err();
    assert!(err.message().contains("nothing to cancel"));
}

// ── the verbs ──

/// `gh` logged in to one account whose release list is `releases`, each also answering by its tag; any other tag is
/// GitHub's 404.
pub(super) fn fake_github(releases: &[Value]) -> Arc<FakeExec> {
    let mut exec = gh_answering(&Value::from(releases.to_vec()));
    for release in releases {
        let tag = release["tag_name"].as_str().unwrap();
        exec = exec.on(
            &format!("releases/tags/{tag}"),
            Ran::ok(release.to_string()),
        );
    }
    Arc::new(exec.on(
        "releases/tags/",
        Ran::code(1).with_err("HTTP 404: Not Found"),
    ))
}

/// A gh that reads only the tap: its cask ships `ships`, and each of `versions` has its own `overlord-v<v>` release
/// carrying the app and the runtime. the repository answers nothing.
pub(super) fn fake_tap(ships: &str, versions: &[&str]) -> FakeExec {
    let mut exec = FakeExec::new()
        .on(
            "gh auth status",
            Ran::ok(r#"{"hosts":{"github.com":[{"login":"t","active":true,"state":"success"}]}}"#),
        )
        .on("gh auth token", Ran::ok("tok\n"))
        .on(
            "repos/Les-Sherpas/homebrew-tap/contents/Casks/overlord.rb",
            Ran::ok(format!(
                "cask \"overlord\" do\n  version \"{ships}\"\nend\n"
            )),
        );
    for v in versions {
        let release = json!({
            "tag_name": format!("overlord-v{v}"),
            "html_url": format!("https://github.com/Les-Sherpas/homebrew-tap/releases/tag/overlord-v{v}"),
            "assets": [
                { "name": format!("Overlord-{v}.zip") },
                { "name": format!("overlord-{v}-darwin-arm64.tar.gz") },
                { "name": "SHA256SUMS" },
            ],
        });
        exec = exec.on(
            &format!("repos/Les-Sherpas/homebrew-tap/releases/tags/overlord-v{v}"),
            Ran::ok(release.to_string()),
        );
    }
    exec.otherwise(Ran::code(1).with_err("HTTP 404: Not Found"))
}

pub(super) fn install_pin(world: &World, version: &str) {
    std::fs::create_dir_all(world.root().join("install")).unwrap();
    std::fs::write(
        world.root().join("install/version.json"),
        json!({ "version": version, "tag": format!("v{version}"), "commit": "c".repeat(40) })
            .to_string(),
    )
    .unwrap();
}

/// `overlord <args>` over `world` with `extra` on top of its environment, its programs run through `exec`; `Inputs`
/// are the process's own unless `cwd` names the client's working directory.
fn overlord_through(
    exec: Arc<dyn Exec>,
    world: &World,
    args: &[&str],
    extra: &[(&str, &str)],
    cwd: Option<&Path>,
) -> (i32, Value, String) {
    let env = extra
        .iter()
        .fold(world.env.clone(), |env, (k, v)| env.with(k, *v));
    let words: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let invocation = Invocation {
        inputs: Inputs {
            remote: cwd.is_some(),
            cwd: cwd.map(|dir| dir.to_string_lossy().into_owned()),
            ..Inputs::default()
        },
        ..Invocation::default()
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = registry(&env)
        .unwrap()
        .run_as(&words, &env, exec, invocation, &mut out, &mut err);
    let stdout = String::from_utf8(out).unwrap();
    let stderr = String::from_utf8(err).unwrap();
    let json = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    (code, json, format!("{stdout}{stderr}"))
}

fn overlord(world: &World, args: &[&str], extra: &[(&str, &str)]) -> (i32, Value, String) {
    let exec = Arc::new(FakeExec::new());
    overlord_through(exec, world, args, extra, None)
}

#[test]
fn version_without_a_pin_or_a_check_names_neither() {
    let world = World::new();
    let (code, out, err) = overlord(&world, &["version", "--no-fetch"], &[]);
    assert_eq!(code, 0, "{err}");
    let file = world.root().join("install/version.json");
    assert_eq!(
        (
            &out["installed"],
            &out["commit"],
            &out["latest"],
            &out["up_to_date"],
            &out["checked_ts"]
        ),
        (
            &Value::Null,
            &Value::Null,
            &Value::Null,
            &Value::Null,
            &Value::Null
        )
    );
    assert_eq!(out["source"], file.to_string_lossy().as_ref());
    assert!(
        out["why"]
            .as_str()
            .unwrap()
            .contains(&file.to_string_lossy().into_owned()),
        "{out}"
    );
}

#[test]
fn version_asks_github_for_the_newest_release_and_keeps_it() {
    let world = World::new();
    install_pin(&world, INSTALLED);
    let github = fake_github(&[gh_release("0.3.9"), gh_release(NEWEST)]);
    let (code, out, err) = overlord_through(github, &world, &["version"], &[], None);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out["installed"], INSTALLED);
    assert_eq!(out["commit"], "c".repeat(40));
    assert_eq!(out["latest"], NEWEST);
    assert_eq!(out["notes_url"], release(NEWEST).notes_url);
    assert_eq!(out["up_to_date"], false);
    assert_eq!(out["check_error"], Value::Null);
    // --no-fetch reads what that check kept, asking gh nothing.
    let (_, out, _) = overlord(&world, &["version", "--no-fetch"], &[]);
    assert_eq!(out["latest"], NEWEST);
    assert!(out["checked_ts"].is_f64(), "{out}");
}

#[test]
fn version_reads_the_channel_the_host_workspace_stores() {
    let world = World::new();
    install_pin(&world, INSTALLED);
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/perso/overlord', ?1, ?1)",
            [T0],
        )
        .unwrap();
    store_value(
        &db,
        "/perso/overlord",
        "upgrade.channel",
        "homebrew-tap",
        T0,
    )
    .unwrap();
    drop(db);
    let tap = Arc::new(fake_tap(NEWEST, &[NEWEST]));
    let (code, out, err) = overlord_through(tap, &world, &["version"], &[], None);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        (
            &out["channel"],
            &out["repo"],
            &out["latest"],
            &out["latest_tag"]
        ),
        (
            &json!("homebrew-tap"),
            &json!("Les-Sherpas/homebrew-tap"),
            &json!(NEWEST),
            &json!("overlord-v0.4.0")
        )
    );
    assert_eq!(out["up_to_date"], false);
}

#[test]
fn upgrade_check_resolves_a_release_and_hands_nothing_off() {
    let world = World::new();
    install_pin(&world, INSTALLED);
    let github = fake_github(&[gh_release(INSTALLED), gh_release(NEWEST)]);
    let check = |args: &[&str]| overlord_through(github.clone(), &world, args, &[], None);
    let (code, out, err) = check(&["upgrade", "--check"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        json!({
            "installed": INSTALLED,
            "installed_commit": "c".repeat(40),
            "installed_why": null,
            "channel": "repository",
            "repo": "Les-Sherpas/overlord",
            "notes_url": release(NEWEST).notes_url,
            "tag": format!("v{NEWEST}"),
            "target": NEWEST,
            "up_to_date": false,
        })
    );
    // A named release, with or without its `v`; the installed one is up to date.
    for named in [INSTALLED, "v0.3.0"] {
        let (code, out, err) = check(&["upgrade", "--check", "--ref", named]);
        assert_eq!(
            (code, &out["target"], &out["up_to_date"]),
            (0, &json!(INSTALLED), &json!(true)),
            "{err}"
        );
    }
    let (code, _, err) = check(&["upgrade", "--check", "--ref", "0.9.0"]);
    assert_ne!(code, 0);
    assert!(err.contains("404"), "{err}");
    let (code, _, err) = check(&["upgrade", "--check", "--ref", "main"]);
    assert_ne!(code, 0);
    assert!(err.contains("not a release version"), "{err}");
}

#[test]
fn upgrade_apply_is_refused_to_a_session_and_cancel_with_nothing_armed() {
    let world = World::new();
    let (code, _, err) = overlord(
        &world,
        &["upgrade", "--apply", NEWEST],
        &[("OVERLORD_SESSION", "Ann")],
    );
    assert_ne!(code, 0);
    assert!(err.contains("--apply is the upgrade job's"), "{err}");
    let (code, _, err) = overlord(&world, &["upgrade", "--cancel"], &[]);
    assert_ne!(code, 0);
    assert!(err.contains("nothing to cancel"), "{err}");
}

/// A release tarball of `version` (its tree `overlord-<version>` with a `version.json`, a `pins.lock` and a
/// `bin/overlord` that answers its smoke) and its `SHA256SUMS`, under `dir`.
pub(super) fn release_tarball(dir: &Path, version: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("packaging")).unwrap();
    std::fs::create_dir_all(src.join("bin")).unwrap();
    std::fs::write(
        src.join("version.json"),
        json!({ "version": version, "tag": format!("v{version}"), "commit": "c".repeat(40) })
            .to_string(),
    )
    .unwrap();
    std::fs::write(
        src.join("packaging/pins.lock"),
        format!(
            "binary bun 1.4.4 {} https://x/bun-darwin-aarch64.zip\n",
            "a".repeat(64)
        ),
    )
    .unwrap();
    std::fs::write(src.join("bin/overlord"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(
        src.join("bin/overlord"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let name = format!("overlord-{version}-darwin-arm64.tar.gz");
    let tarball = dir.join(&name);
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        std::fs::File::create(&tarball).unwrap(),
        flate2::Compression::fast(),
    ));
    tar.append_dir_all(format!("overlord-{version}"), &src)
        .unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    let digest = crate::digest::sha256_hex(&std::fs::read(&tarball).unwrap());
    std::fs::write(dir.join("SHA256SUMS"), format!("{digest}  {name}\n")).unwrap();
    tarball
}

#[test]
fn upgrade_install_is_refused_to_a_session_and_installs_a_relative_tarball_with_the_sums_beside_it()
{
    let world = World::new();
    let dir = world.root().join("download");
    std::fs::create_dir_all(&dir).unwrap();
    release_tarball(&dir, NEWEST);
    let root = world.root().join("runtime");
    std::fs::create_dir_all(root.join("bun-1.4.4")).unwrap();
    std::fs::write(root.join("bun-1.4.4/bun"), "").unwrap();
    let root_text = root.to_string_lossy().into_owned();
    let relative = format!("overlord-{NEWEST}-darwin-arm64.tar.gz");
    let install = [
        "upgrade",
        "--install",
        relative.as_str(),
        "--root",
        root_text.as_str(),
        "--activate",
    ];

    let installer = || Arc::new(FakeExec::new().otherwise(Ran::ok("")));
    let (code, _, said) = overlord_through(
        installer(),
        &world,
        &install,
        &[("OVERLORD_SESSION", "Ann")],
        Some(&dir),
    );
    assert_ne!(code, 0);
    assert!(said.contains("--install is the installer's"), "{said}");
    assert!(!root.join("versions").exists());

    let (code, done, said) = overlord_through(installer(), &world, &install, &[], Some(&dir));
    assert_eq!(code, 0, "{said}");
    assert_eq!(
        (
            &done["activated"],
            &done["unpacked"],
            &done["version"],
            &done["commit"]
        ),
        (
            &json!(true),
            &json!(true),
            &json!(NEWEST),
            &json!("c".repeat(40))
        )
    );
    assert_eq!(
        done["path"],
        json!(root.join("versions").join(NEWEST).to_string_lossy())
    );
    assert_eq!(
        std::fs::read_link(root.join("current")).unwrap(),
        PathBuf::from(format!("versions/{NEWEST}"))
    );
}

#[test]
fn upgrade_cancel_is_refused_to_a_session_the_rpc_child_does_not_prove() {
    let world = World::new();
    let (code, _, err) = overlord(
        &world,
        &["upgrade", "--cancel"],
        &[("OVERLORD_SESSION", "Ann")],
    );
    assert_ne!(code, 0);
    assert!(
        err.contains("Ann is not proven here") && err.contains("sessions never upgrade overlord"),
        "{err}"
    );
}

/// `World`'s env with its state dir made, as overlordd runs with it.
pub(super) fn world_env(world: &World) -> Env {
    std::fs::create_dir_all(world.state_dir()).unwrap();
    world.env.clone()
}

#[test]
fn the_daemons_advise_deps_refuse_a_relative_state_dir() {
    let world = World::new();
    let env = world.env.clone().with("OVERLORD_STATE_DIR", "state");
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(T0));
    let err = AdviseDeps::of(
        Path::new("/db"),
        &env,
        &clock,
        Arc::new(FakeHost::down()),
        UpgradeSource::Launchd,
    )
    .unwrap_err();
    assert!(err.message().contains("OVERLORD_STATE_DIR"), "{err}");
}

#[test]
fn the_daemons_advise_deps_read_the_pin_the_last_run_and_the_log_under_the_state_dir() {
    let world = World::new();
    let env = world_env(&world);
    let state = world.state_dir();
    let commit = "a".repeat(40);
    let install = world.root().join("install");
    std::fs::create_dir_all(&install).unwrap();
    std::fs::write(
        install.join("version.json"),
        json!({ "version": INSTALLED, "tag": format!("v{INSTALLED}"), "commit": commit })
            .to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(state.join("upgrade")).unwrap();
    std::fs::write(state.join("upgrade/last"), "1800000000 rollback 0\n").unwrap();
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(T0));

    let deps = AdviseDeps::of(
        Path::new("/db"),
        &env,
        &clock,
        Arc::new(FakeHost::down()),
        UpgradeSource::Launchd,
    )
    .unwrap();

    assert_eq!(deps.now, T0);
    assert_eq!(
        (deps.pin.version.as_deref(), deps.pin.commit.as_deref()),
        (Some(INSTALLED), Some(commit.as_str()))
    );
    assert_eq!(deps.pin.file, install.join("version.json"));
    assert_eq!(deps.state, state);
    assert_eq!(deps.cursor, state.join("upgrade-installed"));
    assert_eq!(
        deps.job.as_ref().map(UpgradeJob::log),
        Some(state.join("logs/upgrade.log"))
    );
    assert_eq!(
        (deps.last_result)(),
        Some(LastResult {
            ts: 1_800_000_000,
            target: "rollback".into(),
            code: 0,
        })
    );
    let apt = AdviseDeps::of(
        Path::new("/db"),
        &env,
        &clock,
        Arc::new(FakeHost::down()),
        UpgradeSource::Apt,
    )
    .unwrap();
    assert_eq!(
        apt.job,
        Some(UpgradeJob::Apt {
            dir: PathBuf::from("/var/lib/overlord-upgrade")
        })
    );
    assert_eq!(apt.source, UpgradeSource::Apt);
}

/// `rollback_run`'s deps: User asks, `hand_off` answers `answer` and records each request.
fn rollback_deps(env: &Env, answer: Handoff) -> (UpgradeDeps, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let hand_off: HandOffFn = Arc::new(move |request: String| {
        seen.lock().unwrap().push(request);
        let answer = answer.clone();
        Box::pin(async move { Ok(answer) })
    });
    let deps = UpgradeDeps {
        env: env.clone(),
        exec: Arc::new(FakeExec::new()),
        clock: Arc::new(FixedClock::new(T0)),
        identify: Arc::new(User),
        hand_off,
        source: UpgradeSource::Launchd,
        last_result: Arc::new(|| None),
    };
    (deps, asked)
}

#[tokio::test]
async fn a_rollback_the_job_takes_answers_handed_off_with_its_log() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, asked) = rollback_deps(&env, Handoff::Taken);
    let out = rollback_run(&deps).await.unwrap();
    assert_eq!(
        out,
        json!({
            "action": "handed-off",
            "log": world.state_dir().join("logs/upgrade.log").to_string_lossy(),
            "target": "rollback",
        })
    );
    assert_eq!(*asked.lock().unwrap(), ["rollback"]);
}

#[tokio::test]
async fn a_rollback_the_job_does_not_take_asks_a_person_why() {
    let world = World::new();
    let env = world_env(&world);
    let (deps, asked) = rollback_deps(&env, Handoff::NotTaken("not loaded".into()));
    let err = rollback_run(&deps).await.unwrap_err();
    let Error::NeedsHuman { message, detail } = err else {
        panic!("{err:?}");
    };
    assert_eq!(message, "not loaded");
    assert_eq!(detail["reason"], "not loaded");
    assert_eq!(detail["target"], "rollback");
    assert_eq!(
        detail["log"],
        world
            .state_dir()
            .join("logs/upgrade.log")
            .to_string_lossy()
            .as_ref()
    );
    assert_eq!(*asked.lock().unwrap(), ["rollback"]);
}

/// A `/healthz` on a route of the world's network answering `status` and `body`; the env points the api port at it.
fn healthz(world: &World, status: u16, body: &'static str) -> Env {
    let origin = fake_origin();
    world.env.http_routes().serve(
        &origin,
        HttpRoute::from_fn(move |request| {
            if request.uri().path() != "/healthz" {
                return json_reply(404, &[], Vec::new());
            }
            json_reply(
                status,
                &[("content-type".to_owned(), "text/plain".to_owned())],
                body.as_bytes().to_vec(),
            )
        }),
    );
    at_origin(world.env.clone(), &origin)
}

/// `env` with overlordd's address set to `origin` (`http://host:port`).
pub(super) fn at_origin(env: Env, origin: &str) -> Env {
    let (host, port) = origin
        .trim_start_matches("http://")
        .split_once(':')
        .unwrap();
    env.with("OVERLORD_API_HOST", host)
        .with("OVERLORD_API_PORT", port)
}

/// `env` with overlordd's address set to a port that refuses every connection.
pub(super) fn at_refused_port(env: &Env) -> Env {
    let origin = fake_origin();
    env.http_routes().serve(&origin, HttpRoute::Refused);
    at_origin(env.clone(), &origin)
}

#[tokio::test]
async fn health_reads_the_commit_overlordd_names_and_nothing_else() {
    let world = World::new();
    let named = healthz(&world, 200, r#"{"ok":true,"commit":"abc1234"}"#);
    assert_eq!(health_commit(&named).await.as_deref(), Some("abc1234"));
    for (status, body) in [
        (503, r#"{"commit":"abc1234"}"#),
        (200, "not json"),
        (200, r#"{"ok":true}"#),
        // An overlordd whose omp is unusable: the upgrade onto it rolls back.
        (
            200,
            r#"{"commit":null,"ok":false,"omp":"omp ≥ 19.4.0 is required"}"#,
        ),
    ] {
        let env = healthz(&world, status, body);
        assert_eq!(health_commit(&env).await, None, "{status} {body}");
    }
    let silent = at_refused_port(&world.env);
    assert_eq!(health_commit(&silent).await, None);
}

#[tokio::test]
async fn the_daemons_rebrief_refuses_a_workspace_the_db_does_not_hold_and_the_deps_debug_names_the_pin()
 {
    let world = World::new();
    let env = world_env(&world);
    let db_path = overlord_db::path_in(&world.state_dir());
    drop(Db::open(&db_path, &env).unwrap());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(T0));
    let deps = AdviseDeps::of(
        &db_path,
        &env,
        &clock,
        Arc::new(FakeHost::down()),
        UpgradeSource::Launchd,
    )
    .unwrap();
    let err = (deps.rebrief)("/nowhere".to_owned()).await.unwrap_err();
    assert!(err.message().contains("/nowhere"), "{err}");
    let shown = format!("{deps:?}");
    assert!(shown.starts_with("AdviseDeps { pin: Pin {"), "{shown}");
}
