//! `overlord upgrade`. Resolve a release (the newest, or `X.Y.Z`) on the host workspace's update channel
//! ([`super::channel`]) and hand its version to the upgrade `LaunchAgent` ([`super::queue`]), which runs `overlord
//! upgrade --apply <X.Y.Z>` outside the core job:
//! [`upgrade_to`] downloads the release, installs it as `versions/<X.Y.Z>` ([`super::runtime`]), flips `current`,
//! restarts the core job and keeps the new version only once overlordd answers on `/healthz` reporting the commit the
//! new tree's `version.json` names, else flips back. No
//! caller installs in-process: one inside an rpc child lives under the core job the upgrade restarts.
//!
//! What the upgrade job runs is kept outside `current`: its script is `<root>/upgrade/upgrade-job.sh`, which each
//! successful `--apply` replaces with the script of the tree whose overlord just ran that apply, and a rollback runs
//! the overlord of `<root>/previous`.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::http::HttpClient;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::{StateDir, api_port};
use overlord_core::version::{SemVer, overlord_root, read_pin, version_file};
use overlord_core::{Clock, Env, Error, Exec, RealExec, SystemClock};
use overlord_db::Db;
use serde::Serialize;
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use super::Fut;
use super::advise::{LastFn, settle_open};
use super::channel::{Channel, host_channel};
use super::core_job::{self, CorePlist};
use super::queue::{
    Handoff, HandoffOptions, ROLLBACK, TAKE_SECONDS, UpgradeJob, hand_off, job_label, last_result,
    launchd_domain,
};
use super::release::{self, Release, holds};
use super::runtime::{
    InstallOptions, install_release, is_version_dir, running_tree, step, step_timeout, swap_link,
};
use super::signature::ReleaseKey;
use super::source::UpgradeSource;
use super::store::{cancel as cancel_upgrade, fail, record_installed, request_now};
use crate::rpc::supervisor::QUIET_BOUND;
use crate::sha::short;

const HEALTH_TRIES: u32 = 30;
const HEALTH_INTERVAL: Duration = Duration::from_secs(2);
const TAIL_LINES: usize = 6;

fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.trim().lines().collect();
    lines
        .get(lines.len().saturating_sub(TAIL_LINES)..)
        .unwrap_or_default()
        .join("\n")
}

/// Who is running `overlord upgrade --ref`, `--rollback` or `--cancel`, against the workspace db: the CLI asks the
/// caller and the main session gate; absent, it is the user's own shell.
pub trait Identify: Send + Sync + fmt::Debug {
    fn by<'a>(&'a self, db: &'a Mutex<Db>) -> Fut<'a, Result<String, Error>>;
}

/// The user's own shell.
#[derive(Debug, Clone, Copy, Default)]
pub struct User;

impl Identify for User {
    fn by<'a>(&'a self, _db: &'a Mutex<Db>) -> Fut<'a, Result<String, Error>> {
        Box::pin(async { Ok(USER_PRINCIPAL.to_owned()) })
    }
}

/// The hand-off to the upgrade job: [`real_hand_off`] in production, a fake in tests.
pub type HandOffFn = Arc<dyn Fn(String) -> Fut<'static, Result<Handoff, Error>> + Send + Sync>;

/// `queue::hand_off` on `clock` to the job of `source` ([`UpgradeJob::of`]), launchctl asked when launchd's did not take it.
pub fn real_hand_off(env: &Env, clock: Arc<dyn Clock>, source: UpgradeSource) -> HandOffFn {
    let env = env.clone();
    Arc::new(move |request: String| {
        let (env, clock) = (env.clone(), Arc::clone(&clock));
        Box::pin(async move {
            let job = job_of(source, &env)?;
            let launchctl = RealExec::new(env.clone());
            hand_off(
                &request,
                HandoffOptions {
                    clock: clock.as_ref(),
                    launchctl: &launchctl,
                    take_seconds: TAKE_SECONDS,
                    job: &job,
                },
            )
            .await
        })
    })
}

/// The job's last result, for the job of `source`; `None` without one.
pub fn real_last_result(env: &Env, source: UpgradeSource) -> LastFn {
    let job = UpgradeJob::of(source, env).ok().flatten();
    Arc::new(move || job.as_ref().and_then(last_result))
}

/// The upgrade job of `source`; refused where no job installs releases.
pub fn job_of(source: UpgradeSource, env: &Env) -> Result<UpgradeJob, Error> {
    source.ensure_installs_now()?;
    UpgradeJob::of(source, env)?
        .ok_or_else(|| Error::refused("no upgrade job installs releases on this host"))
}

/// What `--ref`, `--rollback`, `--cancel` and `--check` run with.
#[derive(Clone)]
pub struct UpgradeDeps {
    pub env: Env,
    /// `gh`, for the release lookups.
    pub exec: Arc<dyn Exec>,
    pub clock: Arc<dyn Clock>,
    pub identify: Arc<dyn Identify>,
    pub hand_off: HandOffFn,
    /// Who installs a release here: the upgrade job only on macOS, so nothing is handed off elsewhere.
    pub source: UpgradeSource,
    /// The upgrade job's last result, which settles a row the job already ended.
    pub last_result: LastFn,
}

impl fmt::Debug for UpgradeDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpgradeDeps")
            .field("identify", &self.identify)
            .finish_non_exhaustive()
    }
}

/// The workspace db (the live one under the state dir).
fn db_path(env: &Env) -> Result<PathBuf, Error> {
    Ok(overlord_db::path_in(StateDir::resolve(env)?.path()))
}

fn open_db(env: &Env) -> Result<Mutex<Db>, Error> {
    Ok(Mutex::new(Db::open(&db_path(env)?, env)?))
}

fn state_path(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.path().to_path_buf())
}

/// Close the open row if its end is already known (the installed version is its install, or the job's last result
/// is its), so a row the job finished never refuses the verb that follows.
fn settle(
    db: &Db,
    env: &Env,
    installed: Option<&str>,
    read_last: &LastFn,
    now: f64,
    by: &str,
) -> Result<(), Error> {
    settle_open(db, env, read_last.as_ref(), installed, now, by)
}

/// A read of the installed version outside a verb that holds the db (`--check`, `--ref` already installed): recorded
/// all the same. Where no workspace db exists, there is no row to settle and none is created.
fn record_pin(deps: &UpgradeDeps, installed: Option<&str>, by: &str) -> Result<(), Error> {
    if !db_path(&deps.env)?.exists() {
        return Ok(());
    }
    let db = open_db(&deps.env)?;
    settle(
        &lock(&db),
        &deps.env,
        installed,
        &deps.last_result,
        deps.clock.now(),
        by,
    )
}

/// How a cancel ended: the row's target landed already, the job had settled it, or the countdown stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(untagged)]
pub enum UpgradeCancelled {
    /// The target is installed: the row closed as landed.
    Landed { landed: String },
    /// The job ended the row already, with this outcome.
    Settled { settled: String, outcome: String },
    /// The countdown stopped.
    Cancelled { cancelled: String },
}

/// The countdown stops. A row whose end is already known is settled instead of refused, so a hand-off the job
/// finished, or that failed, never blocks the cancel.
pub fn cancelled_on(
    db: &Db,
    env: &Env,
    by: &str,
    installed: Option<&str>,
    read_last: &LastFn,
    now: f64,
) -> Result<UpgradeCancelled, Error> {
    let who = format!("overlord upgrade --cancel ({by})");
    let before = super::store::open_upgrade(db)?;
    settle(db, env, installed, read_last, now, &who)?;
    if let Some(was) = before
        && super::store::open_upgrade(db)?.is_none_or(|o| o.id != was.id)
    {
        let row = super::store::latest(db)?
            .filter(|r| r.id == was.id)
            .unwrap_or(was);
        let outcome = row.outcome.clone().unwrap_or_default();
        if outcome == "landed" {
            return Ok(UpgradeCancelled::Landed { landed: row.target });
        }
        return Ok(UpgradeCancelled::Settled {
            settled: row.target,
            outcome,
        });
    }
    let row = cancel_upgrade(db, by, now)?;
    tracing::info!("overlord upgrade: {} cancelled by {by}", row.target);
    Ok(UpgradeCancelled::Cancelled {
        cancelled: row.target,
    })
}

/// [`cancelled_on`] as the CLI prints it.
pub fn cancel_on(
    db: &Db,
    env: &Env,
    by: &str,
    installed: Option<&str>,
    read_last: &LastFn,
    now: f64,
) -> Result<Value, Error> {
    Ok(serde_json::to_value(cancelled_on(
        db, env, by, installed, read_last, now,
    )?)?)
}

/// `--cancel`: [`cancel_on`] for the caller, against the install this process runs in.
pub async fn cancel_run(deps: &UpgradeDeps) -> Result<Value, Error> {
    let db = open_db(&deps.env)?;
    let by = deps.identify.by(&db).await?;
    let pin = read_pin(&version_file(&deps.env));
    cancel_on(
        &lock(&db),
        &deps.env,
        &by,
        pin.version.as_deref(),
        &deps.last_result,
        deps.clock.now(),
    )
}

/// The person's next step once the job did not take a request: what shows the job, what puts it back, and its log.
fn not_handed(job: Option<&UpgradeJob>, why: &str, request: &str) -> Error {
    let mut detail = Map::new();
    detail.insert(
        "command".into(),
        job.map_or_else(String::new, UpgradeJob::check_command)
            .into(),
    );
    detail.insert("install".into(), job.map_or("", UpgradeJob::repair).into());
    detail.insert(
        "log".into(),
        job.map_or_else(String::new, |j| j.log().to_string_lossy().into_owned())
            .into(),
    );
    detail.insert("reason".into(), why.into());
    detail.insert("target".into(), request.into());
    Error::needs_human(why, detail)
}

/// What the upgrade job's taking of a request leaves: its log, and the row the request is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedOff {
    pub log: String,
    pub row: i64,
}

/// Hand `target` (a version) to the upgrade job. The row is `requested` before the hand-off commits, so a workspace
/// that dies mid-handoff never asks twice. An open row whose end is known is settled first: it no longer blocks this
/// one. The new row records the version installed now.
pub async fn request_hand_off(
    db: &Mutex<Db>,
    by: &str,
    target: &str,
    deps: &UpgradeDeps,
    installed: Option<&str>,
) -> Result<HandedOff, Error> {
    deps.source.ensure_installs_now()?;
    let who = format!("overlord upgrade --ref ({by})");
    let row = {
        let db = lock(db);
        settle(
            &db,
            &deps.env,
            installed,
            &deps.last_result,
            deps.clock.now(),
            &who,
        )?;
        request_now(&db, target, by, deps.clock.now(), installed)?
    };
    let handed = match (deps.hand_off)(target.to_owned()).await {
        Ok(handed) => handed,
        Err(e) => {
            // Whatever stopped the hand-off, the job never got the request: the row must not wait out its window.
            fail(&lock(db), row.id, e.message(), deps.clock.now(), &who)?;
            return Err(e);
        }
    };
    match handed {
        Handoff::Taken => {
            tracing::info!(
                "overlord upgrade: {target} handed to the upgrade job by {by} (row {})",
                row.id
            );
            Ok(HandedOff {
                log: job_of(deps.source, &deps.env)?
                    .log()
                    .to_string_lossy()
                    .into_owned(),
                row: row.id,
            })
        }
        Handoff::NotTaken(why) => {
            fail(&lock(db), row.id, &why, deps.clock.now(), &who)?;
            let job = UpgradeJob::of(deps.source, &deps.env).ok().flatten();
            Err(not_handed(job.as_ref(), &why, target))
        }
    }
}

/// [`request_hand_off`], its `action`, `log` and `row` after `report`'s keys as the CLI prints it. `report` carries
/// what the answer repeats.
pub async fn hand_off_run(
    db: &Mutex<Db>,
    by: &str,
    target: &str,
    deps: &UpgradeDeps,
    installed: Option<&str>,
    report: Map<String, Value>,
) -> Result<Value, Error> {
    let handed = request_hand_off(db, by, target, deps, installed).await?;
    let mut out = report;
    out.insert("action".into(), "handed-off".into());
    out.insert("log".into(), handed.log.into());
    out.insert("row".into(), handed.row.into());
    Ok(Value::Object(out))
}

/// The release `reference` names on `channel`: `latest` (asked of GitHub now, and kept for every reader), else
/// `X.Y.Z` / `vX.Y.Z`.
pub fn resolve(reference: &str, channel: Channel, deps: &UpgradeDeps) -> Result<Release, Error> {
    if reference == "latest" {
        let state = state_path(&deps.env)?;
        let latest = release::check(
            deps.exec.as_ref(),
            &deps.env,
            None,
            channel,
            &state,
            deps.clock.now(),
        );
        if let Some(e) = latest.error {
            return Err(Error::refused(format!(
                "cannot read the newest release: {e}"
            )));
        }
        return latest.release.ok_or_else(|| {
            Error::refused(format!(
                "{} has no release carrying a runtime yet",
                channel.repo()
            ))
        });
    }
    release::fetch_release(
        deps.exec.as_ref(),
        &deps.env,
        None,
        channel,
        release::version_arg(reference)?,
    )
}

/// `--ref` and `--check`, on the host's channel. `latest` is up to date once the installed version is at it or past
/// it (a dev build ahead of the newest release, or a channel behind the install: never a downgrade); a named version,
/// only when it is the installed one.
pub async fn upgrade(check: bool, reference: &str, deps: &UpgradeDeps) -> Result<Value, Error> {
    let pin = read_pin(&version_file(&deps.env));
    let channel = host_channel(&deps.env)?;
    let target = resolve(reference, channel, deps)?;
    let installed = pin.version.as_deref();
    let current = installed == Some(target.version.as_str())
        || (reference == "latest" && installed.is_some_and(|i| holds(i, &target.version)));
    let mut report = Map::new();
    report.insert("installed".into(), pin.version.clone().into());
    report.insert("installed_commit".into(), pin.commit.clone().into());
    report.insert("installed_why".into(), pin.why.clone().into());
    report.insert("channel".into(), channel.value().into());
    report.insert("repo".into(), channel.repo().into());
    report.insert("target".into(), target.version.clone().into());
    report.insert("tag".into(), target.tag.clone().into());
    report.insert("notes_url".into(), target.notes_url.clone().into());
    if check {
        record_pin(deps, installed, "overlord upgrade --check")?;
        report.insert("up_to_date".into(), current.into());
        return Ok(Value::Object(report));
    }
    if current {
        record_pin(deps, installed, "overlord upgrade --ref")?;
        report.insert("action".into(), "none".into());
        report.insert("landed".into(), target.version.clone().into());
        return Ok(Value::Object(report));
    }
    // The gate is asked before anything reaches the job, and the job's run is the upgrade.
    let db = open_db(&deps.env)?;
    let by = deps.identify.by(&db).await?;
    hand_off_run(&db, &by, &target.version, deps, installed, report).await
}

/// `--rollback`: the job returns to the previous version. No row: the advisor's rows are releases it installs.
pub async fn rollback_run(deps: &UpgradeDeps) -> Result<Value, Error> {
    deps.source.ensure_launchd("A rollback")?;
    let db = open_db(&deps.env)?;
    let by = deps.identify.by(&db).await?;
    drop(db);
    match (deps.hand_off)(ROLLBACK.to_owned()).await? {
        Handoff::NotTaken(why) => {
            let job = UpgradeJob::of(deps.source, &deps.env).ok().flatten();
            Err(not_handed(job.as_ref(), &why, ROLLBACK))
        }
        Handoff::Taken => {
            tracing::info!("overlord upgrade: rollback handed to the upgrade job by {by}");
            Ok(json!({
                "action": "handed-off",
                "log": job_of(deps.source, &deps.env)?.log().to_string_lossy(),
                "target": ROLLBACK,
            }))
        }
    }
}

/// The upgrade job's run of `request` ended with `outcome`: the open row for it closes now, landed or failed, so a
/// retry is accepted at once rather than once a later pass reads the job's result. No db (a scratch root with no
/// workspace yet), or no row for it (a rollback, a run by hand), records nothing.
pub fn record_apply(env: &Env, request: &str, outcome: &Result<Value, Error>, now: f64) {
    if request == ROLLBACK {
        return;
    }
    let Ok(path) = db_path(env) else {
        return;
    };
    if !path.exists() {
        return;
    }
    let done = (|| -> Result<(), Error> {
        let db = Db::open(&path, env)?;
        let Some(open) = super::store::open_upgrade(&db)?.filter(|o| o.target == request) else {
            return Ok(());
        };
        let by = "overlord upgrade --apply";
        match outcome {
            Ok(_) => {
                record_installed(&db, Some(request), &|_| true, now, by)?;
            }
            Err(e) => {
                fail(&db, open.id, e.message(), now, by)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = done {
        tracing::info!(
            "overlord upgrade --apply: row for {request} not settled: {}",
            e.message()
        );
    }
}

/// Whether the installed version holds `target`: what lands a row.
pub fn contains(installed: Option<&str>) -> impl Fn(&str) -> bool + '_ {
    move |target: &str| installed.is_some_and(|i| holds(i, target))
}

/// The new tree changed a `LaunchAgent` template: only the installer rewrites and reloads the plists. Exit 3.
fn installer_needed(message: String) -> Error {
    Error::refused_with(message, 3)
}

/// `http://<host>:<port>`, an IPv6 host in brackets.
fn origin(host: &str, port: &str) -> String {
    if host.contains(':') {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    }
}

/// The commit overlordd's `/healthz` reports, on the address overlordd listens on; `None` when nothing answers or
/// names none.
pub async fn health_commit(env: &Env) -> Option<String> {
    let host = crate::config::daemon::api_host(env).ok()?;
    let url = format!("{}/healthz", origin(&host, &api_port(env)));
    let reply = HttpClient::new(env)
        .ok()?
        .send("GET", &url, &[], None, Some(Duration::from_secs(5)))
        .await
        .ok()?;
    if !reply.ok() {
        return None;
    }
    let body: Value = serde_json::from_str(&reply.body).ok()?;
    body.get("commit")?.as_str().map(str::to_owned)
}

/// How long `--apply` waits on overlordd's quiet point: its bound, and a minute for the stop after it.
const QUIESCE_TIMEOUT: Duration = Duration::from_secs(QUIET_BOUND.as_secs() + 60);

/// Ask overlordd, on the address it listens on and with its bearer token (`$OVERLORD_STATE_DIR/api-token`), to stop
/// its sessions at their quiet point (`POST /api/upgrade/quiesce`): what it answered, or why it could not be asked.
pub async fn quiesce_daemon(env: &Env) -> Result<Value, Error> {
    let host = crate::config::daemon::api_host(env)?;
    let url = format!("{}/api/upgrade/quiesce", origin(&host, &api_port(env)));
    let token = std::fs::read_to_string(StateDir::resolve(env)?.api_token_file())?;
    let bearer = format!("Bearer {}", token.trim());
    let reply = HttpClient::new(env)?
        .send(
            "POST",
            &url,
            &[("authorization", &bearer)],
            None,
            Some(QUIESCE_TIMEOUT),
        )
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    if !reply.ok() {
        return Err(Error::refused(format!(
            "POST {url}: {} {}",
            reply.status,
            reply.body.trim()
        )));
    }
    serde_json::from_str(&reply.body).map_err(Error::internal)
}

/// The sessions' stop before the restart.
pub type QuiesceFn = Arc<dyn Fn() -> Fut<'static, Result<Value, Error>> + Send + Sync>;

/// A health read.
pub type HealthFn = Arc<dyn Fn() -> Fut<'static, Option<String>> + Send + Sync>;

/// What the Vigie behind `vigie.url` says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VigieSeen {
    /// Vigie is off, unset, or not on this machine: the upgrade has no job to restart.
    Unmanaged,
    /// Vigie is on, on this machine, and `GET /v1/health` did not answer.
    Down,
    /// The `version` of the running `vigied`.
    Version(String),
}

/// A read of the Vigie health.
pub type VigieFn = Arc<dyn Fn() -> Fut<'static, VigieSeen> + Send + Sync>;
/// Put the release of a version in place as `<root>/versions/<X.Y.Z>` (download, verify, install); a version already
/// there is kept.
pub type FetchFn = Arc<dyn Fn(SemVer) -> Fut<'static, Result<(), Error>> + Send + Sync>;

/// [`FetchFn`] against GitHub: the release's tarball, `SHA256SUMS` and its signature downloaded with `gh` from the
/// host's channel into a temp dir, the signature checked against `key` ([`release::download`]), then
/// [`install_release`] into `root`.
pub fn real_fetch(
    root: &Path,
    exec: Arc<dyn Exec>,
    env: Env,
    lock: Option<PathBuf>,
    key: ReleaseKey,
) -> FetchFn {
    let root = root.to_path_buf();
    Arc::new(move |version: SemVer| {
        let (root, exec, env, lock, key) = (
            root.clone(),
            Arc::clone(&exec),
            env.clone(),
            lock.clone(),
            key.clone(),
        );
        Box::pin(async move {
            if root.join("versions").join(version.to_string()).exists() {
                return Ok(());
            }
            let dir = tempfile::Builder::new()
                .prefix("overlord-release-")
                .tempdir()
                .map_err(Error::internal)?;
            let (tarball, sums) = {
                let (exec, into) = (Arc::clone(&exec), dir.path().to_path_buf());
                let inside = env.clone();
                tokio::task::spawn_blocking(move || {
                    let channel = host_channel(&inside)?;
                    release::download(exec.as_ref(), &inside, None, channel, version, &into, &key)
                })
                .await
                .map_err(Error::internal)??
            };
            install_release(InstallOptions {
                env: &env,
                root: &root,
                tarball: &tarball,
                sums: &sums,
                activate: false,
                exec: exec.as_ref(),
                lock: lock.as_deref(),
            })
            .await
            .map(|_| ())
        })
    })
}

/// What `--apply` runs with.
#[derive(Clone)]
pub struct ApplyDeps {
    pub root: PathBuf,
    /// Puts the target release in place under `versions/`.
    pub fetch: FetchFn,
    /// Installs the target's pinned tools (`overlord doctor --host --fix`) before the flip.
    pub runner: Arc<dyn Exec>,
    pub launchctl: Arc<dyn Exec>,
    /// The commit overlordd's `/healthz` reports now; `None` when it does not answer.
    pub health: HealthFn,
    /// The Vigie `vigied` the pinned tools left running, read after overlordd answers.
    pub vigie: VigieFn,
    /// overlordd stops its sessions at their quiet point, before the flip and the restart.
    pub quiesce: QuiesceFn,
    pub clock: Arc<dyn Clock>,
    /// The script a successful apply copies to `<root>/upgrade/upgrade-job.sh`: the running tree's by default.
    pub job_script: Option<PathBuf>,
    /// The label suffix (`OVERLORD_LABEL_SUFFIX`) names the jobs it restarts.
    pub env: Env,
}

impl fmt::Debug for ApplyDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApplyDeps")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// The defaults `overlord upgrade --apply` runs with.
pub fn apply_deps(env: &Env) -> ApplyDeps {
    let exec: Arc<dyn Exec> = Arc::new(RealExec::new(env.clone()));
    let (health_env, quiesce_env, vigie_env) = (env.clone(), env.clone(), env.clone());
    let root = overlord_root(env);
    ApplyDeps {
        fetch: real_fetch(
            &root,
            Arc::clone(&exec),
            env.clone(),
            super::runtime::pins_lock(),
            ReleaseKey::pinned(),
        ),
        root,
        runner: Arc::clone(&exec),
        launchctl: exec,
        health: Arc::new(move || {
            let env = health_env.clone();
            Box::pin(async move { health_commit(&env).await })
        }),
        vigie: Arc::new(move || {
            let env = vigie_env.clone();
            Box::pin(async move { vigie_seen(&env).await })
        }),
        quiesce: Arc::new(move || {
            let env = quiesce_env.clone();
            Box::pin(async move { quiesce_daemon(&env).await })
        }),
        clock: Arc::new(SystemClock),
        job_script: running_tree().map(|t| t.join("packaging/macos/upgrade-job.sh")),
        env: env.clone(),
    }
}

const TEMPLATES: &str = "packaging/macos/launchagents";

/// A tree's `LaunchAgent` templates, name → text, sorted; none for a tree from before `packaging/macos`.
fn templates(tree: &Path) -> Vec<(String, Option<String>)> {
    let Ok(entries) = std::fs::read_dir(tree.join(TEMPLATES)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Option<String>)> = entries
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".plist.in"))
        .map(|name| {
            let text = std::fs::read_to_string(tree.join(TEMPLATES).join(&name)).ok();
            (name, text)
        })
        .collect();
    out.sort();
    out
}

/// The version a root link (`previous`) names: `<root>/<name> -> versions/<v>`. `None` when the link is
/// absent or names no installed version.
fn linked(root: &Path, name: &str) -> Option<String> {
    let real = std::fs::canonicalize(root.join(name)).ok()?;
    let v = real.file_name()?.to_string_lossy().into_owned();
    is_version_dir(&v).then_some(v)
}

/// `from` as `<root>/upgrade/upgrade-job.sh`, the script the upgrade job runs, replaced in one rename.
fn place_job_script(root: &Path, from: Option<&Path>) -> Result<(), Error> {
    let Some(from) = from.filter(|f| f.exists()) else {
        return Ok(());
    };
    let dir = root.join("upgrade");
    std::fs::create_dir_all(&dir).map_err(Error::internal)?;
    let tmp = dir.join("upgrade-job.sh.tmp");
    std::fs::copy(from, &tmp).map_err(Error::internal)?;
    std::fs::rename(&tmp, dir.join("upgrade-job.sh")).map_err(Error::internal)
}

/// Restart one of this install's jobs; the launchctl failure's words, or `None`.
async fn kickstart(launchctl: &dyn Exec, env: &Env, name: &str) -> Option<String> {
    kickstart_label(launchctl, env, &job_label(env, name)).await
}

/// Restart the launchd job `label` of this user's domain; the launchctl failure's words, or `None`.
async fn kickstart_label(launchctl: &dyn Exec, env: &Env, label: &str) -> Option<String> {
    let target = format!("{}/{label}", launchd_domain());
    let ran = step(
        launchctl,
        &["launchctl", "kickstart", "-k", &target],
        None,
        &[],
        step_timeout(env),
    )
    .await;
    if ran.code == 0 {
        return None;
    }
    let said = tail(&ran.out);
    Some(if said.is_empty() {
        format!("launchctl kickstart exited {}", ran.code)
    } else {
        said
    })
}

/// How long a health poll lasts, as shown in a refusal.
fn health_window() -> String {
    format!(
        "{} s",
        HEALTH_TRIES * u32::try_from(HEALTH_INTERVAL.as_secs()).unwrap_or(2)
    )
}

/// The launchd label `vigie init --service` writes: Vigie's own job, not one of this install's.
const VIGIE_JOB_LABEL: &str = "com.spare-cycles.vigied";

/// The Vigie version `tree`'s `packaging/pins.lock` pins; `None` for a tree that pins none.
fn pinned_vigie(tree: &Path) -> Option<String> {
    let text = std::fs::read_to_string(tree.join("packaging/pins.lock")).ok()?;
    crate::tool_pins::read(&text)
        .ok()?
        .into_iter()
        .find(|pin| pin.kind == crate::tool_pins::Kind::Binary && pin.name == "vigie")
        .map(|pin| pin.version)
}

/// The Vigie job's plist under the upgrade job's `HOME`, when `HOME` is set.
fn vigie_plist(env: &Env) -> Option<PathBuf> {
    env.get("HOME").map(|home| {
        Path::new(home)
            .join("Library/LaunchAgents")
            .join(format!("{VIGIE_JOB_LABEL}.plist"))
    })
}

/// Point the Vigie job's `ProgramArguments[0]` at this install's `bin/vigied` when the plist names a program inside
/// `root`: `vigie init --service` resolves the symlink it is run through and writes `tools/vigie-<version>/vigied`,
/// which a pin bump never moves. A program outside `root` is left alone. `Err` says why the plist was not changed.
fn point_vigie_plist(plist: &Path, root: &Path, target: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(plist)
        .map_err(|e| format!("{} cannot be read ({e})", plist.display()))?;
    let mut value = plist::Value::from_reader_xml(text.as_bytes())
        .map_err(|e| format!("{} is not a plist ({e})", plist.display()))?;
    let Some(dict) = value.as_dictionary_mut() else {
        return Err(format!("{} is not a plist dictionary", plist.display()));
    };
    let mut args = dict
        .get("ProgramArguments")
        .and_then(plist::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let Some(current) = args
        .first()
        .and_then(plist::Value::as_string)
        .map(str::to_owned)
    else {
        return Ok(());
    };
    let wanted = target.to_string_lossy().into_owned();
    if current == wanted || !Path::new(&current).starts_with(root) {
        return Ok(());
    }
    if let Some(first) = args.first_mut() {
        *first = plist::Value::String(wanted);
    }
    dict.insert("ProgramArguments".to_owned(), plist::Value::Array(args));
    let mut out = Vec::new();
    value
        .to_writer_xml(&mut out)
        .map_err(|e| format!("{} could not be written ({e})", plist.display()))?;
    let mut tmp = plist.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mode = std::fs::metadata(plist).map(|m| m.permissions()).ok();
    let written = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, &out)?;
        if let Some(mode) = mode {
            std::fs::set_permissions(&tmp, mode)?;
        }
        std::fs::rename(&tmp, plist)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{} cannot be written ({e})", plist.display()));
    }
    Ok(())
}

/// Restart the Vigie job on the pinned tool. When its `LaunchAgent` plist is under `$HOME`, point it at this install's
/// `bin/vigied` (the link `doctor --host --fix` moves to each pin) and reload the job on the plist: launchd reads a
/// plist when it boots the job, so a kickstart alone keeps the old program, and a job disabled or booted out (by a
/// migration, say) never starts. With no plist under `$HOME`, kickstart the label as before. A missing `bin/vigied`
/// is an error before launchd is touched, so a stale plist is never booted out to a missing program.
async fn reload_vigie(
    launchctl: &dyn Exec,
    clock: &dyn Clock,
    env: &Env,
    root: &Path,
) -> Result<(), String> {
    let Some(plist) = vigie_plist(env).filter(|path| path.exists()) else {
        return kickstart_label(launchctl, env, VIGIE_JOB_LABEL)
            .await
            .map_or(Ok(()), Err);
    };
    let target = root.join("bin").join("vigied");
    if !target.exists() {
        return Err(format!("the Vigie program {} is missing", target.display()));
    }
    point_vigie_plist(&plist, root, &target)?;
    core_job::reload_job(launchctl, clock, env, VIGIE_JOB_LABEL, &plist)
        .await
        .map_or(Ok(()), Err)
}

/// The running Vigie's `version` (`GET <vigie.url>/v1/health`, which needs no token) when Vigie is on and `vigie.url`
/// is this machine; else [`VigieSeen::Unmanaged`]: a Vigie elsewhere has no job here to restart.
pub async fn vigie_seen(env: &Env) -> VigieSeen {
    let Ok(true) = crate::vigie::config::enabled(env) else {
        return VigieSeen::Unmanaged;
    };
    let Ok(Some(address)) = crate::vigie::config::url(env) else {
        return VigieSeen::Unmanaged;
    };
    let local = match url::Url::parse(&address)
        .ok()
        .and_then(|u| u.host().map(|h| h.to_owned()))
    {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !local {
        return VigieSeen::Unmanaged;
    }
    vigie_version(env, &address)
        .await
        .map_or(VigieSeen::Down, VigieSeen::Version)
}

async fn vigie_version(env: &Env, address: &str) -> Option<String> {
    let reply = HttpClient::new(env)
        .ok()?
        .send(
            "GET",
            &format!("{address}/v1/health"),
            &[],
            None,
            Some(Duration::from_secs(5)),
        )
        .await
        .ok()?;
    if !reply.ok() {
        return None;
    }
    let body: Value = serde_json::from_str(&reply.body).ok()?;
    body.get("version")?.as_str().map(str::to_owned)
}

/// After overlordd answered on the new tree: a Vigie running another version than the target tree pins (`before`, read
/// before the flip) is restarted once and must answer `GET /v1/health` as the pinned version. The upgrade rolls back
/// (`Err`) only for what it changed: the pin moved between the trees, Vigie answered before, its job restarted, and it
/// does not serve on the new pin. Anything else (Vigie down before, a job launchd does not know, the same pin on both
/// trees) is the `Ok` note the result carries, never a rollback. A Vigie off or elsewhere is left alone (`Ok(None)`).
async fn ensure_vigie(
    f: &Flip,
    deps: &ApplyDeps,
    before: &VigieSeen,
) -> Result<Option<String>, String> {
    let Some(pinned) = pinned_vigie(&f.tree) else {
        return Ok(None);
    };
    let wanted = VigieSeen::Version(pinned.clone());
    if *before == VigieSeen::Unmanaged || *before == wanted {
        return Ok(None);
    }
    let gated = matches!(before, VigieSeen::Version(_))
        && pinned_vigie(&f.versions.join(&f.prev)).as_deref() != Some(pinned.as_str());
    if let Err(kicked) = reload_vigie(
        deps.launchctl.as_ref(),
        deps.clock.as_ref(),
        &deps.env,
        &f.root,
    )
    .await
    {
        return Ok(Some(format!(
            "the Vigie job {VIGIE_JOB_LABEL} did not restart on {pinned} ({kicked})"
        )));
    }
    let mut seen = VigieSeen::Down;
    for _ in 0..HEALTH_TRIES {
        seen = (deps.vigie)().await;
        if seen == wanted {
            return Ok(Some(format!("Vigie restarted on {pinned}")));
        }
        deps.clock.sleep(HEALTH_INTERVAL).await;
    }
    let window = health_window();
    let why = match seen {
        VigieSeen::Version(running) => {
            format!("Vigie answered {running} within {window}, not the pinned {pinned}")
        }
        _ => format!(
            "Vigie did not answer within {window} after restarting on {pinned}; its log is the Vigie state dir's logs/vigied.launchd.log"
        ),
    };
    if gated { Err(why) } else { Ok(Some(why)) }
}

/// A Vigie that did not serve on the target's pin goes back to the version the replaced tree pins: the `vigie` and
/// `vigied` links, then its job. What it did, for the refusal.
async fn restore_vigie(f: &Flip, deps: &ApplyDeps) -> String {
    let Some(before) = pinned_vigie(&f.versions.join(&f.prev)) else {
        return String::new();
    };
    let tools = format!("tools/vigie-{before}");
    if pinned_vigie(&f.tree).as_deref() != Some(&before) && deps.root.join(&tools).exists() {
        for program in ["vigie", "vigied"] {
            let link = deps.root.join("bin").join(program);
            if let Err(e) = swap_link(&link, &format!("../{tools}/{program}")) {
                return format!(
                    ", and {program} could not be linked back to {before} ({})",
                    e.message()
                );
            }
        }
    }
    match reload_vigie(
        deps.launchctl.as_ref(),
        deps.clock.as_ref(),
        &deps.env,
        &f.root,
    )
    .await
    {
        Ok(()) => format!(", Vigie restarted on {before}"),
        Err(b) => format!(", and the Vigie job did not restart on {before} ({b})"),
    }
}

/// Why the new version was not kept, from what the restarts and the health checks saw.
fn rejection(f: &Flip, kicked: Option<&str>, seen: Option<&str>) -> String {
    let window = health_window();
    if let Some(kicked) = kicked {
        return format!("a job did not restart ({kicked})");
    }
    match seen {
        None => format!("overlordd did not answer within {window}"),
        Some(seen) => format!(
            "overlordd did not answer within {window} as {} ({}; it reported {})",
            f.target,
            short(&f.commit),
            short(seen)
        ),
    }
}

/// The version `--apply <request>` goes to: the version given, or for a rollback the one `previous` names.
fn resolve_target(
    request: &str,
    root: &Path,
    prev: &str,
    previous: Option<&str>,
) -> Result<String, Error> {
    if request == ROLLBACK {
        return match previous {
            Some(p) if p != prev => Ok(p.to_owned()),
            _ => Err(Error::refused(format!(
                "no version to roll back to: {} names none other than {prev}",
                root.join("previous").display()
            ))),
        };
    }
    if SemVer::parse(request).is_some() {
        return Ok(request.to_owned());
    }
    Err(Error::refused(format!(
        "--apply takes a release version (X.Y.Z) or {ROLLBACK}, not {request}"
    )))
}

/// What a template holds as launchd reads it once rendered: comments and layout between elements dropped, every key,
/// value and order kept. A template that does not parse as a plist stays its raw text, so any edit to it still counts.
#[derive(Debug, PartialEq)]
enum Loaded {
    Plist(plist::Value),
    Raw(Option<String>),
}

fn loaded(templates: Vec<(String, Option<String>)>) -> Vec<(String, Loaded)> {
    templates
        .into_iter()
        .map(|(name, text)| {
            let value = text
                .as_deref()
                .and_then(|t| plist::Value::from_reader_xml(t.as_bytes()).ok());
            (name, value.map_or(Loaded::Raw(text), Loaded::Plist))
        })
        .collect()
}

/// What the new tree's `LaunchAgent` templates need of the upgrade. The core job's plist alone changing is the
/// upgrade's own to render and reload ([`core_job`]); any other change (the upgrade job's template, one added or
/// removed, or a core template the upgrade job's environment cannot fill) is refused (exit 3): only the installer moves
/// those. `Some` is the core plist to put in place.
fn plan_templates(
    installed_tree: &Path,
    tree: &Path,
    current: &Path,
    env: &Env,
    root: &Path,
) -> Result<Option<CorePlist>, Error> {
    let (old_text, new_text) = (templates(installed_tree), templates(tree));
    let (old, new) = (loaded(old_text), loaded(new_text.clone()));
    if old == new {
        return Ok(None);
    }
    let differs = |a: &[(String, Loaded)], b: &[(String, Loaded)]| {
        a.iter()
            .filter(|(name, value)| {
                b.iter()
                    .find(|(n, _)| n == name)
                    .is_none_or(|(_, v)| v != value)
            })
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    let mut changed = differs(&old, &new);
    changed.extend(differs(&new, &old));
    changed.sort();
    changed.dedup();
    let base = tree
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let refusal = |why: String| {
        installer_needed(format!(
            "plist templates changed: run Overlord.app's installer (packaging/macos/install){why}. {} is built: ln -sfn versions/{base} {}, then {}/packaging/macos/install",
            tree.display(),
            current.display(),
            tree.display()
        ))
    };
    if changed != [core_job::TEMPLATE] {
        return Err(refusal(String::new()));
    }
    let template = new_text
        .into_iter()
        .find(|(name, _)| name == core_job::TEMPLATE)
        .and_then(|(_, text)| text)
        .unwrap_or_default();
    core_job::plan(env, root, &template)
        .map(Some)
        .map_err(|why| refusal(format!(" ({why})")))
}

/// Restart the core job on the tree `current` names: reloaded on the new plist (`forward`) or the old one (a rollback)
/// when the flip changes it, else kicked. The failure's words, or `None`.
async fn restart_core(f: &Flip, deps: &ApplyDeps, forward: bool) -> Option<String> {
    match &f.core_plist {
        Some(plist) => {
            core_job::reload(
                deps.launchctl.as_ref(),
                deps.clock.as_ref(),
                &deps.env,
                plist,
                forward,
            )
            .await
        }
        None => kickstart(deps.launchctl.as_ref(), &deps.env, "core").await,
    }
}

/// One flip of `current` from `prev` to `target`.
#[derive(Debug, Clone)]
struct Flip {
    root: PathBuf,
    current: PathBuf,
    versions: PathBuf,
    prev: String,
    /// The version `previous` named before the flip.
    previous: Option<String>,
    target: String,
    /// The commit the target tree's `version.json` names: what overlordd's `/healthz` must report.
    commit: String,
    tree: PathBuf,
    /// The core plist the flip replaces, when the target's core template differs from the running tree's.
    core_plist: Option<CorePlist>,
}

struct Health {
    seen: Option<String>,
    healthy: bool,
}

/// Poll overlordd's health until it answers as the target, or the tries run out.
async fn await_health(f: &Flip, deps: &ApplyDeps) -> Health {
    let mut seen = None;
    for _ in 0..HEALTH_TRIES {
        seen = (deps.health)().await;
        if seen.as_deref() == Some(f.commit.as_str()) {
            return Health {
                seen,
                healthy: true,
            };
        }
        deps.clock.sleep(HEALTH_INTERVAL).await;
    }
    Health {
        seen,
        healthy: false,
    }
}

/// Keep the flip: `previous` at the version replaced, the job this tree's script, `versions/` pruned.
fn commit_upgrade(f: &Flip, deps: &ApplyDeps, vigie: Option<String>) -> Result<Value, Error> {
    swap_link(&f.root.join("previous"), &format!("versions/{}", f.prev))?;
    place_job_script(&f.root, deps.job_script.as_deref())?;
    let mut pruned: Vec<String> = std::fs::read_dir(&f.versions)
        .map_err(Error::internal)?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| is_version_dir(name) && name != &f.target && name != &f.prev)
        .collect();
    pruned.sort();
    for name in &pruned {
        let _ = std::fs::remove_dir_all(f.versions.join(name));
    }
    tracing::info!(
        "overlord upgrade --apply: {} answers; kept {}",
        f.target,
        f.prev
    );
    let mut out = Map::new();
    out.insert("action".into(), json!("upgraded"));
    out.insert("from".into(), json!(f.prev));
    out.insert("pruned".into(), json!(pruned));
    out.insert("to".into(), json!(f.target));
    if let Some(vigie) = vigie {
        tracing::info!("overlord upgrade --apply: {vigie}");
        out.insert("vigie".into(), Value::String(vigie));
    }
    Ok(Value::Object(out))
}

/// Flip everything back to `prev`, restart on it, remove the rejected tree and refuse with `why`.
async fn roll_back(f: &Flip, deps: &ApplyDeps, why: String) -> Error {
    if let Err(e) = swap_link(&f.current, &format!("versions/{}", f.prev)) {
        return e;
    }
    let back = restart_core(f, deps, false).await;
    // The rejected tree goes, unless a link still names it (a rollback's target is `previous`).
    if f.previous.as_deref() != Some(&f.target) {
        let _ = std::fs::remove_dir_all(&f.tree);
    }
    tracing::info!("overlord upgrade --apply: {why}; rolled back to {}", f.prev);
    let note = back.map_or_else(String::new, |b| {
        format!(", and a job did not restart on it either ({b})")
    });
    Error::refused(format!("{why}; rolled back to {}{note}", f.prev))
}

/// `overlord upgrade --apply <X.Y.Z|rollback>`, the upgrade job's one command: put the release in place as
/// `versions/<X.Y.Z>` (download, `SHA256SUMS`, unpack, its `version.json` checked; a rollback goes to the version
/// `previous` names, already installed), refuse with exit 3 when its `LaunchAgent` templates differ from the running
/// tree's, ask overlordd to stop its sessions at their quiet point, flip `current`, restart the core job, and wait for
/// overlordd's `/healthz` to report the commit the new tree's `version.json` names. No such answer within 60 s flips
/// everything back, restarts again and removes the rejected tree (exit 1). Success points `previous` at the version it replaced, leaves the job this tree's script, and prunes
/// `versions/` to the new and the previous.
pub async fn upgrade_to(request: &str, deps: &ApplyDeps) -> Result<Value, Error> {
    let root = &deps.root;
    let current = root.join("current");
    let versions = root.join("versions");
    if !current.exists() {
        return Err(Error::refused(format!(
            "no runtime at {}: a first install is packaging/macos/install (just install)",
            current.display()
        )));
    }
    let installed_tree = std::fs::canonicalize(&current).map_err(Error::internal)?;
    let prev = installed_tree
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let previous = linked(root, "previous");
    let target = resolve_target(request, root, &prev, previous.as_deref())?;
    if target == prev {
        tracing::info!("overlord upgrade --apply: {target} already runs");
        return Ok(json!({ "action": "none", "current": target }));
    }
    if let Some(version) = SemVer::parse(&target).filter(|_| request != ROLLBACK) {
        (deps.fetch)(version).await?;
    }
    let tree = versions.join(&target);
    let Some(commit) = read_pin(&tree.join("version.json")).commit else {
        return Err(Error::refused(format!(
            "{} names no commit: nothing /healthz could confirm",
            tree.join("version.json").display()
        )));
    };
    let core_plist = plan_templates(&installed_tree, &tree, &current, &deps.env, root)?;
    let flip = Flip {
        root: root.clone(),
        current: current.clone(),
        versions,
        prev,
        previous,
        target,
        commit,
        tree,
        core_plist,
    };

    // The target's pinned tools, before anything is stopped: a hard tool that cannot be put at its pin refuses the
    // upgrade with nothing changed (`doctor --host --fix` installs the pinned version of each tool that is off its pin).
    let root_s = root.to_string_lossy().into_owned();
    let bin = flip
        .tree
        .join("bin/overlord")
        .to_string_lossy()
        .into_owned();
    let tools = step(
        deps.runner.as_ref(),
        &[&bin, "doctor", "--host", "--fix"],
        None,
        &[("OVERLORD_ROOT", &root_s)],
        step_timeout(&deps.env),
    )
    .await;
    if tools.code != 0 {
        return Err(Error::refused(format!(
            "{} needs tools that could not be put at their pinned versions; the upgrade did not start: {}",
            flip.target,
            tail(&tools.out)
        )));
    }

    // The Vigie running before anything moves: what `ensure_vigie` compares the new pin with.
    let vigie_before = (deps.vigie)().await;

    // overlordd stops its sessions once no tool call runs (at most 15 minutes), keeping them for its next start: the
    // restart below then cuts nothing. One that cannot be asked is restarted anyway; a turn its stop cuts continues at
    // its next start.
    match (deps.quiesce)().await {
        Ok(quiet) => {
            tracing::info!("overlord upgrade --apply: overlordd stopped its sessions: {quiet}");
        }
        Err(e) => tracing::info!(
            "overlord upgrade --apply: overlordd did not stop its sessions first ({}); restarting it anyway",
            e.message()
        ),
    }

    tracing::info!("overlord upgrade --apply: {} -> {}", flip.prev, flip.target);
    swap_link(&current, &format!("versions/{}", flip.target))?;
    if let Some(kicked) = restart_core(&flip, deps, true).await {
        let why = rejection(&flip, Some(&kicked), None);
        return Err(roll_back(&flip, deps, why).await);
    }
    let health = await_health(&flip, deps).await;
    if !health.healthy {
        let why = rejection(&flip, None, health.seen.as_deref());
        return Err(roll_back(&flip, deps, why).await);
    }
    match ensure_vigie(&flip, deps, &vigie_before).await {
        Ok(note) => commit_upgrade(&flip, deps, note),
        Err(why) => {
            let restored = restore_vigie(&flip, deps).await;
            Err(roll_back(&flip, deps, format!("{why}{restored}")).await)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    //! `upgrade_to` on a temp runtime root with a fake release fetch, a fake launchctl and a scripted `/healthz`.

    use std::sync::atomic::{AtomicUsize, Ordering};

    use overlord_core::exec::{Call, Ran as ExecRan};

    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const Z: &str = "ffffffffffffffffffffffffffffffffffffffff";
    /// Versions and the commit each one's `version.json` names.
    const VA: &str = "0.1.0";
    const VB: &str = "0.2.0";
    const VC: &str = "0.0.9";
    const VZ: &str = "0.0.1";
    const NAMES: [&str; 2] = ["core", "upgrade"];

    fn commit_of(version: &str) -> &'static str {
        match version {
            VA => A,
            VB => B,
            VZ => Z,
            _ => "cccccccccccccccccccccccccccccccccccccccc",
        }
    }

    fn tree(at: &Path, version: &str, text: &str) {
        for name in NAMES {
            let file = at
                .join(TEMPLATES)
                .join(format!("io.spare-cycles.overlord.{name}.plist.in"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        std::fs::write(
            at.join("version.json"),
            json!({ "version": version, "tag": format!("v{version}"), "commit": commit_of(version) })
                .to_string(),
        )
        .unwrap();
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        job_script: PathBuf,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("root");
            let job_script = dir.path().join("upgrade-job.sh");
            std::fs::write(&job_script, "#!/bin/bash\n# the running tree's job\n").unwrap();
            std::fs::create_dir_all(root.join("versions")).unwrap();
            Fixture {
                _dir: dir,
                root,
                job_script,
            }
        }

        fn version(&self, v: &str, text: &str) {
            tree(&self.root.join("versions").join(v), v, text);
        }

        fn link(&self, name: &str, v: &str) {
            let _ = std::fs::remove_file(self.root.join(name));
            std::os::unix::fs::symlink(format!("versions/{v}"), self.root.join(name)).unwrap();
        }

        fn current(&self, v: &str) {
            self.link("current", v);
        }

        fn readlink(&self, name: &str) -> String {
            std::fs::read_link(self.root.join(name))
                .unwrap()
                .to_string_lossy()
                .into_owned()
        }

        fn versions(&self) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(self.root.join("versions"))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        }
    }

    /// The pinned tools' install: every command is recorded; a call ending in `failing` exits 1.
    #[derive(Debug)]
    struct FakeRunner {
        root: PathBuf,
        calls: Mutex<Vec<String>>,
        failing: Mutex<Option<&'static str>>,
    }

    impl Exec for FakeRunner {
        fn run(&self, call: &Call) -> ExecRan {
            let line = call
                .argv
                .join(" ")
                .replace(&self.root.to_string_lossy().into_owned(), "<root>");
            self.calls.lock().unwrap().push(line);
            match *self.failing.lock().unwrap() {
                Some(recipe) if call.argv.last().is_some_and(|a| a == recipe) => {
                    ExecRan::code(1).with_err("gh: command not found")
                }
                _ => ExecRan::ok(""),
            }
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[derive(Debug, Default)]
    struct Kicks(Mutex<Vec<String>>);

    impl Exec for Kicks {
        fn run(&self, call: &Call) -> ExecRan {
            self.0.lock().unwrap().push(call.argv.join(" "));
            ExecRan::ok("")
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    struct Built {
        deps: ApplyDeps,
        kicks: Arc<Kicks>,
        asked: Arc<AtomicUsize>,
        runner: Arc<FakeRunner>,
        fetched: Arc<Mutex<Vec<String>>>,
        quiesced: Arc<Mutex<Vec<(usize, String)>>>,
    }

    /// A clock whose sleep returns at once.
    #[derive(Debug)]
    struct Instant;
    impl Clock for Instant {
        fn now(&self) -> f64 {
            0.0
        }
        fn monotonic(&self) -> Duration {
            Duration::ZERO
        }
        fn sleep(
            &self,
            _d: Duration,
        ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
            Box::pin(std::future::ready(()))
        }
    }

    /// Deps whose fetch installs a release with `templates`, and whose overlordd answers `answers` in turn.
    fn deps(f: &Fixture, answers: &[Option<&str>], templates: &str, env: Env) -> Built {
        let kicks = Arc::new(Kicks::default());
        let asked = Arc::new(AtomicUsize::new(0));
        let answers: Vec<Option<String>> = answers.iter().map(|a| a.map(str::to_owned)).collect();
        let a = Arc::clone(&asked);
        let runner = Arc::new(FakeRunner {
            root: f.root.clone(),
            calls: Mutex::new(Vec::new()),
            failing: Mutex::new(None),
        });
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let quiesced = Arc::new(Mutex::new(Vec::new()));
        let (root, text, log) = (f.root.clone(), templates.to_owned(), Arc::clone(&fetched));
        Built {
            deps: ApplyDeps {
                root: f.root.clone(),
                fetch: Arc::new(move |v: SemVer| {
                    let v = v.to_string();
                    log.lock().unwrap().push(v.clone());
                    let at = root.join("versions").join(&v);
                    if !at.exists() {
                        tree(&at, &v, &text);
                    }
                    Box::pin(std::future::ready(Ok(())))
                }),
                runner: Arc::<FakeRunner>::clone(&runner),
                launchctl: Arc::<Kicks>::clone(&kicks),
                health: Arc::new(move || {
                    let n = a.fetch_add(1, Ordering::SeqCst);
                    let answer = answers[n.min(answers.len() - 1)].clone();
                    Box::pin(std::future::ready(answer))
                }),
                vigie: Arc::new(|| Box::pin(std::future::ready(VigieSeen::Unmanaged))),
                quiesce: {
                    let (kicks, quiesced, root) =
                        (Arc::clone(&kicks), Arc::clone(&quiesced), f.root.clone());
                    Arc::new(move || {
                        let current = std::fs::read_link(root.join("current"))
                            .map_or_default(|p| p.to_string_lossy().into_owned());
                        quiesced
                            .lock()
                            .unwrap()
                            .push((kicks.0.lock().unwrap().len(), current));
                        Box::pin(std::future::ready(Ok(json!({"waited_s": 0.0, "cut": []}))))
                    })
                },
                clock: Arc::new(Instant),
                job_script: Some(f.job_script.clone()),
                env,
            },
            kicks,
            asked,
            runner,
            fetched,
            quiesced,
        }
    }

    fn quick(f: &Fixture, answers: &[Option<&str>]) -> Built {
        deps(f, answers, "template", Env::empty())
    }

    #[tokio::test]
    async fn the_sessions_stop_at_their_quiet_point_before_the_flip_and_the_restart() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let d = quick(&f, &[Some(B)]);
        upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(*d.quiesced.lock().unwrap(), [(0, format!("versions/{VA}"))]);
        assert_eq!(d.kicks.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_kept_upgrade_is_logged_with_the_version_it_replaced() {
        let (_log, logs) = crate::tests::log_support::capture();
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        upgrade_to(VB, &quick(&f, &[Some(B)]).deps).await.unwrap();
        let text = logs.text();
        assert!(
            text.contains(&format!(
                "overlord upgrade --apply: {VB} answers; kept {VA}"
            )),
            "{text}"
        );
    }

    #[tokio::test]
    async fn an_overlordd_that_cannot_be_asked_to_quiesce_is_restarted_anyway() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.quiesce = Arc::new(|| {
            Box::pin(std::future::ready(Err(Error::Unavailable(
                "connection refused".to_owned(),
            ))))
        });
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(d.kicks.0.lock().unwrap().len(), 1);
    }

    fn is_kick(line: &str, name: &str) -> bool {
        line.starts_with("launchctl kickstart -k gui/")
            && line.ends_with(&format!("/io.spare-cycles.overlord.{name}"))
    }

    #[tokio::test]
    async fn a_to_b_installs_the_release_flips_restarts_and_prunes() {
        let f = Fixture::new();
        f.version(VC, "template");
        f.version(A, "template");
        f.version(VA, "template");
        f.current(VA);
        let d = quick(&f, &[None, Some(A), Some(B)]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(f.readlink("current"), format!("versions/{VB}"));
        assert_eq!(f.versions(), [VA, VB]);
        assert_eq!(
            out,
            json!({"action": "upgraded", "from": VA, "pruned": [VC, A], "to": VB})
        );
        assert_eq!(*d.fetched.lock().unwrap(), [VB]);
        let kicks = d.kicks.0.lock().unwrap().clone();
        assert_eq!(kicks.len(), 1);
        assert!(is_kick(&kicks[0], "core"), "{kicks:?}");
        assert_eq!(d.asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn the_targets_pinned_tools_are_installed_before_the_flip_and_a_hard_failure_refuses_it()
    {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let d = quick(&f, &[None, Some(A), Some(B)]);
        upgrade_to(VB, &d.deps).await.unwrap();
        let calls = d.runner.calls.lock().unwrap().clone();
        let tools = calls
            .iter()
            .position(|c| c == &format!("<root>/versions/{VB}/bin/overlord doctor --host --fix"))
            .unwrap();
        assert_eq!(tools, 0, "{calls:?}");

        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let d = quick(&f, &[Some(A)]);
        *d.runner.failing.lock().unwrap() = Some("--fix");
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert!(
            err.message()
                .contains("pinned versions; the upgrade did not start"),
            "{}",
            err.message()
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert!(d.kicks.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_success_points_previous_at_the_replaced_version_and_leaves_the_job_script() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        upgrade_to(VB, &quick(&f, &[Some(B)]).deps).await.unwrap();
        assert_eq!(f.readlink("previous"), format!("versions/{VA}"));
        assert_eq!(
            std::fs::read_to_string(f.root.join("upgrade/upgrade-job.sh")).unwrap(),
            std::fs::read_to_string(&f.job_script).unwrap()
        );
    }

    #[tokio::test]
    async fn an_install_from_before_releases_upgrades_and_keeps_its_sha_tree_as_previous() {
        let f = Fixture::new();
        f.version(A, "template");
        f.current(A);
        upgrade_to(VB, &quick(&f, &[Some(B)]).deps).await.unwrap();
        assert_eq!(f.readlink("previous"), format!("versions/{A}"));
        assert_eq!(f.versions(), [VB, A]);
    }

    #[tokio::test]
    async fn an_overlordd_still_reporting_a_rolls_back() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let d = quick(&f, &[Some(A)]);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert!(err.is_refusal());
        assert_eq!(err.exit_code(), 1);
        assert!(
            err.message().contains(
                "overlordd did not answer within 60 s as 0.2.0 (bbbbbbb; it reported aaaaaaa)"
            ),
            "{err}"
        );
        assert!(err.message().contains(&format!("rolled back to {VA}")));
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert!(!f.root.join("versions").join(VB).exists());
        assert!(!f.root.join("previous").exists());
        assert!(!f.root.join("upgrade/upgrade-job.sh").exists());
        assert_eq!(d.kicks.0.lock().unwrap().len(), 2);
        assert_eq!(d.asked.load(Ordering::SeqCst), 30);
    }

    #[tokio::test]
    async fn an_overlordd_withholding_its_commit_rolls_back() {
        // What `/healthz` answers while overlordd's omp is unusable: no commit, so the upgrade onto it never lands.
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let err = upgrade_to(VB, &quick(&f, &[None]).deps).await.unwrap_err();
        assert!(
            err.message().contains(&format!("rolled back to {VA}")),
            "{err}"
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
    }

    #[tokio::test]
    async fn after_a_failed_upgrade_rollback_goes_to_the_previous_good_version() {
        let f = Fixture::new();
        f.version(VZ, "template");
        f.version(VA, "template");
        f.link("previous", VZ);
        f.current(VA);
        let _ = upgrade_to(VB, &quick(&f, &[None]).deps).await;
        let out = upgrade_to(ROLLBACK, &quick(&f, &[Some(Z)]).deps)
            .await
            .unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(out["from"], VA);
        assert_eq!(out["to"], VZ);
        assert_eq!(f.readlink("current"), format!("versions/{VZ}"));
        assert_eq!(f.readlink("previous"), format!("versions/{VA}"));
    }

    #[tokio::test]
    async fn a_changed_template_exits_3_before_the_flip() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let d = deps(&f, &[Some(B)], "a new key", Env::empty());
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(err.exit_code(), 3);
        assert!(err.message().contains(
            "plist templates changed: run Overlord.app's installer (packaging/macos/install)"
        ));
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert!(f.root.join("versions").join(VB).exists());
        assert!(d.kicks.0.lock().unwrap().is_empty());
    }

    const CORE_3_1_1: &str = include_str!("testdata/core-3.1.1.plist.in");
    const CORE_4_0_0: &str = include_str!("testdata/core-4.0.0.plist.in");

    /// Upgrade from a tree whose templates are `from` to a release whose templates are `to`.
    async fn upgrade_between(from: &str, to: &str) -> (Fixture, Result<Value, Error>) {
        let f = Fixture::new();
        f.version(VA, from);
        f.current(VA);
        let d = deps(&f, &[Some(B)], to, Env::empty());
        let out = upgrade_to(VB, &d.deps).await;
        (f, out)
    }

    #[tokio::test]
    async fn a_comment_only_template_change_upgrades() {
        let (f, out) = upgrade_between(CORE_3_1_1, CORE_4_0_0).await;
        assert_eq!(out.unwrap()["action"], "upgraded");
        assert_eq!(f.readlink("current"), format!("versions/{VB}"));
    }

    #[tokio::test]
    async fn a_whitespace_only_template_change_upgrades() {
        let reindented = CORE_4_0_0
            .replace("  <key>", "\t<key>")
            .replace("<true/>", "<true />")
            .replace("</dict>\n</plist>", "</dict>\n\n</plist>\n");
        assert_ne!(reindented, CORE_4_0_0);
        let (_f, out) = upgrade_between(CORE_4_0_0, &reindented).await;
        assert_eq!(out.unwrap()["action"], "upgraded");
    }

    #[tokio::test]
    async fn a_changed_template_value_or_key_exits_3() {
        let changes = [
            CORE_4_0_0.replace("<integer>10</integer>", "<integer>20</integer>"),
            CORE_4_0_0.replace(
                "supervise.sh</string>",
                "supervise.sh</string>\n    <string>--x</string>",
            ),
            CORE_4_0_0.replace("<key>TZ</key>", "<key>LANG</key>"),
            CORE_4_0_0.replace("<key>AbandonProcessGroup</key>\n  <true/>", ""),
            CORE_4_0_0.replace("<string>@HOME@</string>", "<string> @HOME@</string>"),
        ];
        for changed in changes {
            assert_ne!(changed, CORE_4_0_0);
            let (f, out) = upgrade_between(CORE_4_0_0, &changed).await;
            let err = out.unwrap_err();
            assert_eq!(err.exit_code(), 3, "{changed}");
            assert!(err.message().starts_with(
                "plist templates changed: run Overlord.app's installer (packaging/macos/install)"
            ));
            assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        }
    }

    #[tokio::test]
    async fn a_template_added_or_removed_exits_3() {
        let f = Fixture::new();
        f.version(VA, CORE_4_0_0);
        f.current(VA);
        let d = deps(&f, &[Some(B)], CORE_4_0_0, Env::empty());
        (d.deps.fetch)(SemVer::parse(VB).unwrap()).await.unwrap();
        std::fs::remove_file(
            f.root
                .join("versions")
                .join(VB)
                .join(TEMPLATES)
                .join("io.spare-cycles.overlord.upgrade.plist.in"),
        )
        .unwrap();
        assert_eq!(upgrade_to(VB, &d.deps).await.unwrap_err().exit_code(), 3);
    }

    const OLD_CORE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Root</key><string>@ROOT@</string><key>Home</key><string>@HOME@</string></dict></plist>\n";
    const NEW_CORE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Root</key><string>@ROOT@</string><key>Home</key><string>@HOME@</string><key>Limit</key><integer>65536</integer></dict></plist>\n";

    /// The environment the upgrade job runs under, and the core plist the installer left in that home.
    fn job_env(f: &Fixture) -> (Env, PathBuf) {
        let home = f.root.parent().unwrap().join("home");
        let agents = home.join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents).unwrap();
        let plist = agents.join("io.spare-cycles.overlord.core.plist");
        std::fs::write(&plist, "installed plist").unwrap();
        let env = Env::empty()
            .with("HOME", home.to_string_lossy())
            .with("OVERLORD_STATE_DIR", "/state")
            .with("OVERLORD_API_PORT", "7380")
            .with("TZ", "UTC")
            .with("PATH", "/usr/bin");
        (env, plist)
    }

    fn template_of(f: &Fixture, version: &str, name: &str) -> PathBuf {
        f.root
            .join("versions")
            .join(version)
            .join(TEMPLATES)
            .join(name)
    }

    /// `VA` running with `OLD_CORE`, `VB` fetched with `NEW_CORE` as its core template only.
    async fn core_only_change(f: &Fixture, answers: &[Option<&str>], env: Env) -> Built {
        f.version(VA, OLD_CORE);
        f.current(VA);
        let d = deps(f, answers, OLD_CORE, env);
        (d.deps.fetch)(SemVer::parse(VB).unwrap()).await.unwrap();
        std::fs::write(template_of(f, VB, core_job::TEMPLATE), NEW_CORE).unwrap();
        d
    }

    #[tokio::test]
    async fn a_changed_core_template_upgrades_by_reloading_the_core_job_on_the_rendered_plist() {
        let f = Fixture::new();
        let (env, plist) = job_env(&f);
        let d = core_only_change(&f, &[Some(B)], env.clone()).await;
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(f.readlink("current"), format!("versions/{VB}"));
        let rendered = std::fs::read_to_string(&plist).unwrap();
        assert_eq!(
            rendered,
            NEW_CORE
                .replace("@ROOT@", &f.root.to_string_lossy())
                .replace("@HOME@", env.get("HOME").unwrap())
        );
        let calls = d.kicks.0.lock().unwrap().join("\n");
        assert!(!calls.contains("kickstart"), "{calls}");
        let bootout = calls.find("launchctl bootout").unwrap();
        let bootstrap = calls.find("launchctl bootstrap").unwrap();
        assert!(bootout < bootstrap, "{calls}");
        assert!(calls.contains(&*plist.to_string_lossy()), "{calls}");
    }

    #[tokio::test]
    async fn a_core_job_that_does_not_answer_on_the_new_plist_goes_back_to_the_old_plist() {
        let f = Fixture::new();
        let (env, plist) = job_env(&f);
        let d = core_only_change(&f, &[None], env).await;
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert!(
            err.message().contains("rolled back to"),
            "{}",
            err.message()
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert_eq!(std::fs::read_to_string(&plist).unwrap(), "installed plist");
        let calls = d.kicks.0.lock().unwrap().join("\n");
        assert_eq!(calls.matches("launchctl bootstrap").count(), 2, "{calls}");
    }

    #[tokio::test]
    async fn a_core_template_the_job_environment_cannot_fill_exits_3_before_the_flip() {
        let f = Fixture::new();
        let (env, plist) = job_env(&f);
        let d = core_only_change(&f, &[Some(B)], env.without("TZ")).await;
        std::fs::write(
            template_of(&f, VB, core_job::TEMPLATE),
            NEW_CORE.replace("@HOME@", "@TZ@"),
        )
        .unwrap();
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(err.exit_code(), 3);
        assert!(err.message().contains("TZ is not set"), "{}", err.message());
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert_eq!(std::fs::read_to_string(&plist).unwrap(), "installed plist");
        assert!(d.kicks.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_changed_upgrade_template_still_exits_3() {
        let f = Fixture::new();
        let (env, _) = job_env(&f);
        let d = core_only_change(&f, &[Some(B)], env).await;
        std::fs::write(
            template_of(&f, VB, "io.spare-cycles.overlord.upgrade.plist.in"),
            NEW_CORE,
        )
        .unwrap();
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(err.exit_code(), 3);
        assert!(d.kicks.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn rollback_returns_to_previous_without_fetching() {
        let f = Fixture::new();
        f.version(VC, "template");
        f.version(VA, "template");
        f.version(VB, "template");
        f.current(VB);
        f.link("previous", VA);
        let d = quick(&f, &[Some(A)]);
        let out = upgrade_to(ROLLBACK, &d.deps).await.unwrap();
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert_eq!(f.readlink("previous"), format!("versions/{VB}"));
        assert_eq!(
            (out["from"].as_str(), out["to"].as_str()),
            (Some(VB), Some(VA))
        );
        assert!(d.fetched.lock().unwrap().is_empty());
        assert_eq!(f.versions(), [VA, VB]);
    }

    #[tokio::test]
    async fn a_failed_rollback_keeps_the_previous_version() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.version(VB, "template");
        f.current(VB);
        f.link("previous", VA);
        let err = upgrade_to(ROLLBACK, &quick(&f, &[Some(B)]).deps)
            .await
            .unwrap_err();
        assert!(err.message().contains(&format!("rolled back to {VB}")));
        assert!(f.root.join("versions").join(VA).exists());
        assert_eq!(f.readlink("previous"), format!("versions/{VA}"));
    }

    #[tokio::test]
    async fn refuses_rollback_when_no_previous_version_is_named_and_a_request_that_is_no_version() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.version(VC, "template");
        f.current(VA);
        let err = upgrade_to(ROLLBACK, &quick(&f, &[Some(A)]).deps)
            .await
            .unwrap_err();
        assert!(err.message().contains("no version to roll back to"));
        let err = upgrade_to(B, &quick(&f, &[Some(A)]).deps)
            .await
            .unwrap_err();
        assert!(err.message().contains("takes a release version"), "{err}");
    }

    #[tokio::test]
    async fn kickstarts_the_scratch_installs_own_core_job() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let env = Env::empty().with("OVERLORD_LABEL_SUFFIX", ".scratch");
        let d = deps(&f, &[Some(B)], "template", env);
        upgrade_to(VB, &d.deps).await.unwrap();
        assert!(d.kicks.0.lock().unwrap()[0].ends_with("/io.spare-cycles.overlord.core.scratch"));
    }

    #[test]
    fn a_failed_apply_fails_its_row_at_once_so_a_retry_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", dir.path().to_string_lossy())
            .with(
                "OVERLORD_STATE_DIR",
                dir.path().join("state").to_string_lossy(),
            );
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        let path = db_path(&env).unwrap();
        let db = Db::open(&path, &env).unwrap();
        let row = request_now(&db, VB, "user", 1.0, Some(VA)).unwrap();
        record_apply(
            &env,
            VB,
            &Err(Error::refused("overlordd did not answer")),
            2.0,
        );
        let settled = super::super::store::latest(&db).unwrap().unwrap();
        assert_eq!(settled.id, row.id);
        assert!(settled.outcome.unwrap().starts_with("failed"));
        // The retry is a new row, not "already on the Mac".
        let again = request_now(&db, VB, "user", 3.0, Some(VA)).unwrap();
        assert_ne!(again.id, row.id);
        record_apply(&env, VB, &Ok(json!({})), 4.0);
        assert_eq!(
            super::super::store::latest(&db)
                .unwrap()
                .unwrap()
                .outcome
                .as_deref(),
            Some("landed")
        );
    }

    /// A launchctl whose first `kickstart` fails, saying so; every later one succeeds.
    #[derive(Debug, Default)]
    struct FirstKickFails(Mutex<Vec<String>>);

    impl Exec for FirstKickFails {
        fn run(&self, call: &Call) -> ExecRan {
            let mut calls = self.0.lock().unwrap();
            calls.push(call.argv.join(" "));
            if calls.len() == 1 {
                ExecRan {
                    code: 1,
                    ..ExecRan::ok("Could not find service")
                }
            } else {
                ExecRan::ok("")
            }
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[tokio::test]
    async fn a_core_job_that_does_not_restart_rolls_back_and_removes_the_new_tree() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        let launchctl = Arc::new(FirstKickFails::default());
        d.deps.launchctl = Arc::<FirstKickFails>::clone(&launchctl);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(
            err.message(),
            format!("a job did not restart (Could not find service); rolled back to {VA}")
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert_eq!(f.versions(), [VA]);
        let kicks = launchctl.0.lock().unwrap().clone();
        assert_eq!(kicks.len(), 2, "{kicks:?}");
        assert!(kicks.iter().all(|k| is_kick(k, "core")), "{kicks:?}");
        assert_eq!(d.asked.load(Ordering::SeqCst), 0);
    }

    fn is_vigie_kick(line: &str) -> bool {
        line.starts_with("launchctl kickstart -k gui/")
            && line.ends_with("/com.spare-cycles.vigied")
    }

    /// A Vigie that answers `answers` in turn, the last one for every later read.
    fn vigie_says(answers: &[VigieSeen]) -> VigieFn {
        let answers = answers.to_vec();
        let read = Arc::new(AtomicUsize::new(0));
        Arc::new(move || {
            let n = read.fetch_add(1, Ordering::SeqCst);
            Box::pin(std::future::ready(
                answers[n.min(answers.len() - 1)].clone(),
            ))
        })
    }

    fn running(version: &str) -> VigieSeen {
        VigieSeen::Version(version.to_owned())
    }

    /// The tree `v` pins Vigie `vigie`.
    fn pin_vigie(f: &Fixture, v: &str, vigie: &str) {
        let dir = f.root.join("versions").join(v);
        tree(&dir, v, "template");
        std::fs::create_dir_all(dir.join("packaging")).unwrap();
        std::fs::write(
            dir.join("packaging/pins.lock"),
            format!(
                "binary vigie {vigie} {} gh:Les-Sherpas/vigie@v{{version}}/vigie.tar.gz bin=vigie,vigied need=vigie\n",
                "0".repeat(64)
            ),
        )
        .unwrap();
    }

    /// `bin/vigie` and `bin/vigied` linked into `tools/vigie-<to>`, with `tools/vigie-0.1.0` there to go back to.
    fn link_vigie_bins(f: &Fixture, to: &str) {
        std::fs::create_dir_all(f.root.join("bin")).unwrap();
        std::fs::create_dir_all(f.root.join("tools/vigie-0.1.0")).unwrap();
        for program in ["vigie", "vigied"] {
            let link = f.root.join("bin").join(program);
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(format!("../tools/vigie-{to}/{program}"), link).unwrap();
        }
    }

    #[tokio::test]
    async fn a_vigie_still_running_the_old_version_is_restarted_and_must_answer_as_the_pinned_one()
    {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[running("0.1.0"), VigieSeen::Down, running("0.2.0")]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(out["vigie"], "Vigie restarted on 0.2.0");
        let kicks = d.kicks.0.lock().unwrap().clone();
        assert_eq!(kicks.len(), 2, "{kicks:?}");
        assert!(is_kick(&kicks[0], "core"), "{kicks:?}");
        assert!(is_vigie_kick(&kicks[1]), "{kicks:?}");
    }

    #[tokio::test]
    async fn a_vigie_already_running_the_pinned_version_or_not_managed_is_not_restarted() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[running("0.2.0")]);
        upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(d.kicks.0.lock().unwrap().len(), 1);

        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[VigieSeen::Unmanaged]);
        upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(d.kicks.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_vigie_that_does_not_serve_the_pinned_version_goes_back_and_so_does_overlord() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        link_vigie_bins(&f, "0.2.0");
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[running("0.1.0"), VigieSeen::Down]);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(
            err.message(),
            format!(
                "Vigie did not answer within 60 s after restarting on 0.2.0; its log is the Vigie state dir's logs/vigied.launchd.log, Vigie restarted on 0.1.0; rolled back to {VA}"
            )
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        for program in ["vigie", "vigied"] {
            let link = std::fs::read_link(f.root.join("bin").join(program)).unwrap();
            assert_eq!(
                link.to_string_lossy(),
                format!("../tools/vigie-0.1.0/{program}")
            );
        }
        let kicks = d.kicks.0.lock().unwrap().clone();
        assert_eq!(kicks.len(), 4, "{kicks:?}");
        assert!(is_kick(&kicks[0], "core"), "{kicks:?}");
        assert!(is_vigie_kick(&kicks[1]), "{kicks:?}");
        assert!(is_vigie_kick(&kicks[2]), "{kicks:?}");
        assert!(is_kick(&kicks[3], "core"), "{kicks:?}");

        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[running("0.1.0")]);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert!(
            err.message()
                .starts_with("Vigie answered 0.1.0 within 60 s, not the pinned 0.2.0"),
            "{}",
            err.message()
        );
    }

    #[tokio::test]
    async fn a_vigie_down_before_the_flip_is_restarted_once_and_the_upgrade_is_kept() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[VigieSeen::Down]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(f.readlink("current"), format!("versions/{VB}"));
        assert!(
            out["vigie"]
                .as_str()
                .unwrap()
                .starts_with("Vigie did not answer within 60 s after restarting on 0.2.0"),
            "{out}"
        );
        let kicks = d.kicks.0.lock().unwrap().clone();
        assert_eq!(kicks.len(), 2, "{kicks:?}");
        assert!(is_vigie_kick(&kicks[1]), "{kicks:?}");
    }

    #[tokio::test]
    async fn a_vigie_off_its_pin_when_both_trees_pin_the_same_version_never_rolls_back() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.2.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.vigie = vigie_says(&[running("0.1.0")]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        assert_eq!(
            out["vigie"],
            "Vigie answered 0.1.0 within 60 s, not the pinned 0.2.0"
        );
        assert_eq!(d.kicks.0.lock().unwrap().len(), 2);
    }

    /// A launchctl that knows every job but Vigie's.
    #[derive(Debug, Default)]
    struct NoVigieJob(Mutex<Vec<String>>);

    impl Exec for NoVigieJob {
        fn run(&self, call: &Call) -> ExecRan {
            let line = call.argv.join(" ");
            self.0.lock().unwrap().push(line.clone());
            if is_vigie_kick(&line) {
                ExecRan::code(113).with_err("Could not find service")
            } else {
                ExecRan::ok("")
            }
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[tokio::test]
    async fn a_vigie_no_launchd_job_runs_is_reported_and_the_upgrade_is_kept() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.launchctl = Arc::new(NoVigieJob::default());
        d.deps.vigie = vigie_says(&[running("0.1.0")]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        let note = out["vigie"].as_str().unwrap();
        assert!(
            note.starts_with("the Vigie job com.spare-cycles.vigied did not restart on 0.2.0"),
            "{note}"
        );
    }

    /// The Vigie `LaunchAgent` plist under `home`, running `program`, with the keys `vigie init --service` writes.
    fn vigie_agent(home: &Path, program: &Path) -> PathBuf {
        let agents = home.join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents).unwrap();
        let plist = agents.join("com.spare-cycles.vigied.plist");
        std::fs::write(
            &plist,
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                 <plist version=\"1.0\">\n<dict>\n\
                 \t<key>Label</key><string>com.spare-cycles.vigied</string>\n\
                 \t<key>ProgramArguments</key><array><string>{}</string></array>\n\
                 \t<key>KeepAlive</key><true/>\n\
                 </dict>\n</plist>\n",
                program.display()
            ),
        )
        .unwrap();
        plist
    }

    fn vigie_plist_program(plist: &Path) -> Vec<String> {
        let bytes = std::fs::read(plist).unwrap();
        let value = plist::Value::from_reader_xml(bytes.as_slice()).unwrap();
        value
            .as_dictionary()
            .unwrap()
            .get("ProgramArguments")
            .and_then(plist::Value::as_array)
            .unwrap()
            .iter()
            .filter_map(plist::Value::as_string)
            .map(str::to_owned)
            .collect()
    }

    /// A launchctl with the Vigie job disabled and booted out: kickstart and print fail as launchd answers, while
    /// enable and bootstrap succeed.
    #[derive(Debug, Default)]
    struct DisabledVigieJob(Mutex<Vec<String>>);

    impl Exec for DisabledVigieJob {
        fn run(&self, call: &Call) -> ExecRan {
            let line = call.argv.join(" ");
            self.0.lock().unwrap().push(line.clone());
            if is_vigie_kick(&line)
                || (line.starts_with("launchctl print gui/")
                    && line.ends_with("/com.spare-cycles.vigied"))
            {
                ExecRan::code(113).with_err("Could not find service")
            } else {
                ExecRan::ok("")
            }
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[tokio::test]
    async fn the_vigie_launchagent_is_pointed_at_bin_vigied_and_reloaded_on_the_plist() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        link_vigie_bins(&f, "0.2.0");
        std::fs::create_dir_all(f.root.join("tools/vigie-0.2.0")).unwrap();
        std::fs::write(f.root.join("tools/vigie-0.2.0/vigied"), b"new").unwrap();
        let home = f.root.parent().unwrap().join("home");
        let plist = vigie_agent(&home, &f.root.join("tools/vigie-0.1.0/vigied"));
        let env = Env::empty().with("HOME", home.to_string_lossy());
        let mut d = deps(&f, &[Some(B)], "template", env);
        d.deps.vigie = vigie_says(&[running("0.1.0"), running("0.2.0")]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["vigie"], "Vigie restarted on 0.2.0");
        let want = f.root.join("bin/vigied").to_string_lossy().into_owned();
        assert_eq!(vigie_plist_program(&plist), [want]);
        let bytes = std::fs::read(&plist).unwrap();
        let value = plist::Value::from_reader_xml(bytes.as_slice()).unwrap();
        let dict = value.as_dictionary().unwrap();
        assert_eq!(
            dict.get("Label").and_then(plist::Value::as_string),
            Some(VIGIE_JOB_LABEL)
        );
        assert_eq!(dict.get("KeepAlive"), Some(&plist::Value::Boolean(true)));
        let plist_s = plist.to_string_lossy().into_owned();
        let calls = d.kicks.0.lock().unwrap().clone();
        let bootout = calls
            .iter()
            .position(|c| {
                c.starts_with("launchctl bootout ") && c.ends_with(&format!("/{VIGIE_JOB_LABEL}"))
            })
            .unwrap();
        let enable = calls
            .iter()
            .position(|c| {
                c.starts_with("launchctl enable ") && c.ends_with(&format!("/{VIGIE_JOB_LABEL}"))
            })
            .unwrap();
        let bootstrap = calls
            .iter()
            .position(|c| c.starts_with("launchctl bootstrap ") && c.ends_with(&plist_s))
            .unwrap();
        assert!(bootout < enable && enable < bootstrap, "{calls:?}");
        assert!(!calls.iter().any(|c| is_vigie_kick(c)), "{calls:?}");
        assert!(calls.iter().any(|c| is_kick(c, "core")), "{calls:?}");
    }

    #[tokio::test]
    async fn a_disabled_vigie_job_is_enabled_and_bootstrapped_on_the_fixed_plist() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        link_vigie_bins(&f, "0.2.0");
        std::fs::create_dir_all(f.root.join("tools/vigie-0.2.0")).unwrap();
        std::fs::write(f.root.join("tools/vigie-0.2.0/vigied"), b"new").unwrap();
        let home = f.root.parent().unwrap().join("home");
        let plist = vigie_agent(&home, &f.root.join("tools/vigie-0.1.0/vigied"));
        let env = Env::empty().with("HOME", home.to_string_lossy());
        let mut d = deps(&f, &[Some(B)], "template", env);
        let launchctl = Arc::new(DisabledVigieJob::default());
        d.deps.launchctl = launchctl.clone();
        d.deps.vigie = vigie_says(&[running("0.1.0"), running("0.2.0")]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["vigie"], "Vigie restarted on 0.2.0");
        let want = f.root.join("bin/vigied").to_string_lossy().into_owned();
        assert_eq!(vigie_plist_program(&plist), [want]);
        let plist_s = plist.to_string_lossy().into_owned();
        let calls = launchctl.0.lock().unwrap().clone();
        assert!(!calls.iter().any(|c| is_vigie_kick(c)), "{calls:?}");
        assert!(
            calls.iter().any(|c| {
                c.starts_with("launchctl enable ") && c.ends_with(&format!("/{VIGIE_JOB_LABEL}"))
            }),
            "{calls:?}"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.starts_with("launchctl bootstrap ") && c.ends_with(&plist_s)),
            "{calls:?}"
        );
    }

    #[tokio::test]
    async fn a_missing_bin_vigied_leaves_the_vigie_job_and_its_plist_alone() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        let home = f.root.parent().unwrap().join("home");
        let old = f.root.join("tools/vigie-0.1.0/vigied");
        let plist = vigie_agent(&home, &old);
        let before = std::fs::read_to_string(&plist).unwrap();
        let env = Env::empty().with("HOME", home.to_string_lossy());
        let mut d = deps(&f, &[Some(B)], "template", env);
        d.deps.vigie = vigie_says(&[running("0.1.0")]);
        let out = upgrade_to(VB, &d.deps).await.unwrap();
        assert_eq!(out["action"], "upgraded");
        let note = out["vigie"].as_str().unwrap();
        let want = f.root.join("bin/vigied");
        assert!(
            note.starts_with(&format!(
                "the Vigie job {VIGIE_JOB_LABEL} did not restart on 0.2.0 (the Vigie program {} is missing",
                want.display()
            )),
            "{note}"
        );
        assert_eq!(std::fs::read_to_string(&plist).unwrap(), before);
        let calls = d.kicks.0.lock().unwrap().clone();
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(is_kick(&calls[0], "core"), "{calls:?}");
    }

    #[tokio::test]
    async fn a_vigie_rollback_reloads_the_old_pin_through_the_plist() {
        let f = Fixture::new();
        pin_vigie(&f, VA, "0.1.0");
        pin_vigie(&f, VB, "0.2.0");
        f.current(VA);
        link_vigie_bins(&f, "0.2.0");
        for version in ["0.1.0", "0.2.0"] {
            std::fs::create_dir_all(f.root.join(format!("tools/vigie-{version}"))).unwrap();
            std::fs::write(f.root.join(format!("tools/vigie-{version}/vigied")), b"bin").unwrap();
        }
        let home = f.root.parent().unwrap().join("home");
        let plist = vigie_agent(&home, &f.root.join("tools/vigie-0.1.0/vigied"));
        let env = Env::empty().with("HOME", home.to_string_lossy());
        let mut d = deps(&f, &[Some(B)], "template", env);
        d.deps.vigie = vigie_says(&[running("0.1.0"), VigieSeen::Down]);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert!(
            err.message().contains("Vigie restarted on 0.1.0"),
            "{}",
            err.message()
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        let link = std::fs::read_link(f.root.join("bin/vigied")).unwrap();
        assert_eq!(link.to_string_lossy(), "../tools/vigie-0.1.0/vigied");
        let want = f.root.join("bin/vigied").to_string_lossy().into_owned();
        assert_eq!(vigie_plist_program(&plist), [want]);
        let calls = d.kicks.0.lock().unwrap().join("\n");
        assert_eq!(calls.matches("launchctl bootout ").count(), 2, "{calls}");
        assert_eq!(calls.matches("launchctl bootstrap ").count(), 2, "{calls}");
    }

    #[test]
    fn a_vigie_plist_running_a_program_outside_the_install_root_is_left_alone() {
        let f = Fixture::new();
        let home = f.root.parent().unwrap().join("home");
        let plist = vigie_agent(&home, Path::new("/opt/vigie/bin/vigied"));
        let before = std::fs::read_to_string(&plist).unwrap();
        point_vigie_plist(&plist, &f.root, &f.root.join("bin/vigied")).unwrap();
        assert_eq!(std::fs::read_to_string(&plist).unwrap(), before);
    }

    #[tokio::test]
    async fn a_vigie_off_or_elsewhere_is_unmanaged_and_one_that_does_not_answer_is_down() {
        let dir = tempfile::tempdir().unwrap();
        let off = Env::empty().with(
            "OVERLORD_DAEMON_CONFIG",
            dir.path().join("overlordd.json").to_str().unwrap(),
        );
        assert_eq!(vigie_seen(&off).await, VigieSeen::Unmanaged);
        let remote = off
            .with("OVERLORD_VIGIE_ENABLED", "on")
            .with("OVERLORD_VIGIE_URL", "https://vigie.example.com");
        assert_eq!(vigie_seen(&remote).await, VigieSeen::Unmanaged);
        let local = remote.with("OVERLORD_VIGIE_URL", "http://127.0.0.1:1");
        assert_eq!(vigie_seen(&local).await, VigieSeen::Down);
    }

    #[tokio::test]
    async fn the_version_already_running_is_left_alone_and_nothing_is_fetched() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let d = quick(&f, &[Some(A)]);
        let out = upgrade_to(VA, &d.deps).await.unwrap();
        assert_eq!(out, json!({"action": "none", "current": VA}));
        assert!(d.fetched.lock().unwrap().is_empty());
        assert!(d.kicks.0.lock().unwrap().is_empty());
        assert!(d.quiesced.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_target_whose_version_json_names_no_commit_is_refused_before_the_flip() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.version(VB, "template");
        let pin = f.root.join("versions").join(VB).join("version.json");
        std::fs::write(&pin, json!({ "version": VB }).to_string()).unwrap();
        f.current(VA);
        let d = quick(&f, &[Some(B)]);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(
            err.message(),
            format!(
                "{} names no commit: nothing /healthz could confirm",
                pin.display()
            )
        );
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert!(d.kicks.0.lock().unwrap().is_empty());
        assert!(d.quiesced.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_runtime_to_flip_refuses_with_the_first_install_and_touches_nothing() {
        let f = Fixture::new();
        f.version(VA, "template");
        let d = quick(&f, &[Some(B)]);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(
            err.message(),
            format!(
                "no runtime at {}: a first install is packaging/macos/install (just install)",
                f.root.join("current").display()
            )
        );
        assert_eq!(f.versions(), [VA]);
        assert!(d.fetched.lock().unwrap().is_empty());
        assert!(d.kicks.0.lock().unwrap().is_empty());
    }

    /// A launchctl that fails every call with exit 113 and no words.
    #[derive(Debug, Default)]
    struct SilentKicks(Mutex<usize>);

    impl Exec for SilentKicks {
        fn run(&self, _call: &Call) -> ExecRan {
            *self.0.lock().unwrap() += 1;
            ExecRan::code(113)
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[tokio::test]
    async fn a_core_job_that_fails_silently_before_and_after_the_flip_says_both_exit_codes() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        let launchctl = Arc::new(SilentKicks::default());
        d.deps.launchctl = Arc::<SilentKicks>::clone(&launchctl);
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert_eq!(
            err.message(),
            format!(
                "a job did not restart (launchctl kickstart exited 113); rolled back to {VA}, and a job did not restart on it either (launchctl kickstart exited 113)"
            )
        );
        assert_eq!(*launchctl.0.lock().unwrap(), 2);
        assert_eq!(f.readlink("current"), format!("versions/{VA}"));
        assert_eq!(f.versions(), [VA]);
    }

    /// A launchctl whose kickstart replaces the `current` link with a directory, so the flip back cannot rename over it.
    #[derive(Debug)]
    struct BlocksTheFlipBack(PathBuf);

    impl Exec for BlocksTheFlipBack {
        fn run(&self, _call: &Call) -> ExecRan {
            std::fs::remove_file(&self.0).unwrap();
            std::fs::create_dir_all(self.0.join("occupied")).unwrap();
            ExecRan::code(1).with_err("Could not find service")
        }
        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = ExecRan> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[tokio::test]
    async fn a_flip_back_that_cannot_be_made_reports_it_and_leaves_the_new_tree_in_place() {
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.launchctl = Arc::new(BlocksTheFlipBack(f.root.join("current")));
        let err = upgrade_to(VB, &d.deps).await.unwrap_err();
        assert!(matches!(err, Error::Internal(_)), "{err:?}");
        assert!(f.root.join("versions").join(VB).exists());
        assert_eq!(d.asked.load(Ordering::SeqCst), 0);
        assert!(!f.root.join("previous").exists());
    }

    #[tokio::test]
    async fn an_overlordd_that_cannot_be_asked_to_quiesce_is_logged_with_why() {
        let (_log, logs) = crate::tests::log_support::capture();
        let f = Fixture::new();
        f.version(VA, "template");
        f.current(VA);
        let mut d = quick(&f, &[Some(B)]);
        d.deps.quiesce = Arc::new(|| {
            Box::pin(std::future::ready(Err(Error::Unavailable(
                "connection refused".to_owned(),
            ))))
        });
        upgrade_to(VB, &d.deps).await.unwrap();
        assert!(
            logs.text().contains(
                "overlordd did not stop its sessions first (connection refused); restarting it anyway"
            ),
            "{}",
            logs.text()
        );
    }

    #[test]
    fn origin_brackets_an_ipv6_host_and_tail_keeps_the_last_lines() {
        assert_eq!(origin("::1", "8080"), "http://[::1]:8080");
        assert_eq!(origin("127.0.0.1", "8080"), "http://127.0.0.1:8080");
        assert_eq!(tail("a\nb\nc\nd\ne\nf\ng\nh\n"), "c\nd\ne\nf\ng\nh");
        assert_eq!(tail("  one \n"), "one");
        assert_eq!(tail(""), "");
    }

    #[test]
    fn a_job_that_took_no_request_names_no_log_when_there_is_no_job() {
        let Error::NeedsHuman { message, detail } = not_handed(None, "not loaded", "0.2.0") else {
            panic!("not a needs-human error");
        };
        assert_eq!(message, "not loaded");
        assert_eq!(
            (&detail["log"], &detail["command"], &detail["install"]),
            (&json!(""), &json!(""), &json!(""))
        );
        assert_eq!(detail["target"], "0.2.0");
        let apt = UpgradeJob::Apt {
            dir: PathBuf::from("/var/lib/overlord-upgrade"),
        };
        let Error::NeedsHuman { detail, .. } = not_handed(Some(&apt), "late", "0.2.0") else {
            panic!("not a needs-human error");
        };
        assert_eq!(detail["log"], "/var/lib/overlord-upgrade/upgrade.log");
        assert_eq!(
            detail["command"],
            "systemctl status overlord-upgrade.path overlord-upgrade.service"
        );
        assert_eq!(
            detail["install"],
            "as root: systemctl enable --now overlord-upgrade.path"
        );
    }

    #[test]
    fn the_debug_of_the_apply_deps_names_the_root_and_hides_the_closures() {
        let f = Fixture::new();
        let d = quick(&f, &[Some(B)]);
        let shown = format!("{:?}", d.deps);
        assert!(shown.starts_with("ApplyDeps { root: "), "{shown}");
        assert!(
            shown.contains(&f.root.to_string_lossy().into_owned()),
            "{shown}"
        );
        assert!(shown.ends_with(".. }"), "{shown}");
    }
}
