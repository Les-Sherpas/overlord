//! `overlord upgrade`. Resolve a release (the newest, or `X.Y.Z`) and hand its version to the host's upgrade job
//! ([`super::queue`]: apt's unit, a server stack's follow unit), which installs it outside overlordd. No caller installs
//! in-process: the install restarts overlordd, and one inside an rpc child lives under it.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::StateDir;
use overlord_core::version::{RELEASE_REPO, read_pin, version_file};
use overlord_core::{Clock, Env, Error, Exec};
use overlord_db::Db;
use serde_json::{Map, Value};

use super::Fut;
use super::advise::{LastFn, settle_open};
use super::queue::{Handoff, HandoffOptions, TAKE_SECONDS, UpgradeJob, hand_off, last_result};
use super::release::{self, Release, holds};
use super::source::UpgradeSource;
use super::store::{fail, request_now};

fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who is running `overlord upgrade --ref`, against the workspace db: the CLI asks the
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

/// `queue::hand_off` on `clock` to the job of `source` ([`UpgradeJob::of`]).
pub fn real_hand_off(clock: Arc<dyn Clock>, source: UpgradeSource) -> HandOffFn {
    Arc::new(move |request: String| {
        let clock = Arc::clone(&clock);
        Box::pin(async move {
            let job = job_of(source)?;
            hand_off(
                &request,
                HandoffOptions {
                    clock: clock.as_ref(),
                    take_seconds: TAKE_SECONDS,
                    job: &job,
                },
            )
            .await
        })
    })
}

/// The job's last result, for the job of `source`; `None` without one.
pub fn real_last_result(source: UpgradeSource) -> LastFn {
    let job = UpgradeJob::of(source);
    Arc::new(move || job.as_ref().and_then(last_result))
}

/// The upgrade job of `source`; refused where no job installs releases.
pub fn job_of(source: UpgradeSource) -> Result<UpgradeJob, Error> {
    source.ensure_installs_now()?;
    UpgradeJob::of(source)
        .ok_or_else(|| Error::refused("no upgrade job installs releases on this host"))
}

/// What `--ref` and `--check` run with.
#[derive(Clone)]
pub struct UpgradeDeps {
    pub env: Env,
    /// `gh`, for the release lookups.
    pub exec: Arc<dyn Exec>,
    pub clock: Arc<dyn Clock>,
    pub identify: Arc<dyn Identify>,
    pub hand_off: HandOffFn,
    /// Who installs a release here: the upgrade job of apt or a server's stack; nothing is handed off elsewhere.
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
                log: job_of(deps.source)?.log().to_string_lossy().into_owned(),
                row: row.id,
            })
        }
        Handoff::NotTaken(why) => {
            fail(&lock(db), row.id, &why, deps.clock.now(), &who)?;
            let job = UpgradeJob::of(deps.source);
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

/// The release `reference` names: `latest` (asked of GitHub now, and kept for every reader), else `X.Y.Z` / `vX.Y.Z`.
pub fn resolve(reference: &str, deps: &UpgradeDeps) -> Result<Release, Error> {
    if reference == "latest" {
        let state = state_path(&deps.env)?;
        let latest = release::check(deps.exec.as_ref(), None, &state, deps.clock.now());
        if let Some(e) = latest.error {
            return Err(Error::refused(format!(
                "cannot read the newest release: {e}"
            )));
        }
        return latest.release.ok_or_else(|| {
            Error::refused(format!("{RELEASE_REPO} has no release carrying a .deb yet"))
        });
    }
    release::fetch_release(deps.exec.as_ref(), None, release::version_arg(reference)?)
}

/// `--ref` and `--check`. `latest` is up to date once the installed version is at it or past it (a dev build ahead of
/// the newest release: never a downgrade); a named version,
/// only when it is the installed one.
pub async fn upgrade(check: bool, reference: &str, deps: &UpgradeDeps) -> Result<Value, Error> {
    let pin = read_pin(&version_file(&deps.env));
    let target = resolve(reference, deps)?;
    let installed = pin.version.as_deref();
    let current = installed == Some(target.version.as_str())
        || (reference == "latest" && installed.is_some_and(|i| holds(i, &target.version)));
    let mut report = Map::new();
    report.insert("installed".into(), pin.version.clone().into());
    report.insert("installed_commit".into(), pin.commit.clone().into());
    report.insert("installed_why".into(), pin.why.clone().into());
    report.insert("repo".into(), RELEASE_REPO.into());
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

/// Whether the installed version holds `target`: what lands a row.
pub fn contains(installed: Option<&str>) -> impl Fn(&str) -> bool + '_ {
    move |target: &str| installed.is_some_and(|i| holds(i, target))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

    use serde_json::json;

    use super::*;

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
}
