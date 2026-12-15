//! overlordd's `upgrade.advise` (cron `upgrade-advise`, every five minutes): whether a newer release of overlord is
//! out, and installing it without the user at the Mac.
//!
//! GitHub is asked at the first pass after the daemon starts and then every `upgrade.release-poll-seconds`; the
//! passes between read the answer kept in `<state>/upgrade/latest.json` and only settle rows and fire countdowns. A
//! release newer than the installed version is announced by the workspace's one `upgrade` pin. With `upgrade.auto` on (off by default) a
//! countdown is armed: the pin tells when it fires (what overlordd would tell the main session is a quiet kind, logged,
//! never sent), and `overlord upgrade --cancel` stops it. At
//! fire time the row is marked requested and handed to the upgrade job. It lands once the installed version holds the
//! target or the job reports it installed; it fails on the job's non-zero exit (the job's `--apply` fails it itself)
//! or on silence past `upgrade.no-result-seconds`, and a release that failed or was cancelled is never re-armed by
//! itself.
//! Every new installed version, however it got there, rewrites every workspace's briefs.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use overlord_core::state::{StateDir, hhmm};
use overlord_core::version::{Pin, read_pin, version_file};
use overlord_core::{Clock, Env, Error, Exec, RealExec};
use overlord_db::Db;
use serde_json::{Value, json};

use super::Fut;
use super::channel::{Channel, channel_in};
use super::pin::{PinRow, PinState, Want, pin_for};
use super::queue::{Handoff, LastResult, UpgradeJob, last_result};
use super::release::{self, Latest, holds, is_newer};
use super::run::{HandOffFn, contains, real_hand_off};
use super::source::UpgradeSource;
use super::store::{
    Upgrade, arm, cancel, fail, last_for, latest, mark_requested, mark_told, open_upgrade,
    record_installed, retarget,
};
use crate::config::stored::{AUTO_CHOICES, AUTO_DEFAULT, UPGRADE_AUTO};
use crate::github_app::daemon::DaemonGithub;
use crate::locks::lock;
use crate::notice::{Notice, OVERLORD};
use crate::pins::Store;
use crate::rpc::backend::Backend;
use crate::store::stored::stored_choice;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;

/// Who overlordd's advise pass appends upgrade facts as.
const ADVISE: &str = "overlordd advise";

pub const UPGRADE_CRON: &str = "upgrade-advise";
pub const UPGRADE_SCHEDULE: &str = "*/5 * * * *";
pub const PIN_SOURCE: &str = "upgrade";
/// `upgrade.no-result-seconds` at its code default, in seconds: a handoff with no install and no result by then is
/// reported failed.
#[cfg(test)]
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub const NO_RESULT_SECONDS: f64 = crate::config::daemon::UPGRADE_NO_RESULT_DEFAULT as f64;

/// `upgrade.no-result-seconds` (`overlordd.json`), in seconds.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub(crate) fn no_result(env: &Env) -> f64 {
    crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::UPGRADE_NO_RESULT,
        crate::config::daemon::UPGRADE_NO_RESULT_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::UPGRADE_NO_RESULT_DEFAULT) as f64
}
/// `upgrade.release-poll-seconds` (`overlordd.json`), in seconds: how old the kept answer may grow before GitHub is
/// asked again.
pub(crate) fn poll_seconds(env: &Env) -> f64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of seconds, far below f64's exact range"
    )]
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::RELEASE_POLL,
        crate::config::daemon::RELEASE_POLL_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::RELEASE_POLL_DEFAULT) as f64;
    seconds
}

/// The job's clock and overlordd's are the same host's; this only absorbs the seconds between the two writes.
const CLOCK_SLACK_SECONDS: f64 = 60.0;

/// Whether this daemon process has asked GitHub yet: its first pass always does.
static CHECKED_SINCE_START: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(false)));

/// Rewrite one workspace's briefs: `overlord reinject`'s `rebrief`.
pub type RebriefFn = Arc<dyn Fn(String) -> Fut<'static, Result<(), Error>> + Send + Sync>;
/// The upgrade job's last result.
pub type LastFn = Arc<dyn Fn() -> Option<LastResult> + Send + Sync>;

/// What one pass runs with; [`AdviseDeps::of`] is overlordd's.
#[derive(Clone)]
pub struct AdviseDeps {
    pub now: f64,
    /// `gh`, for the release check.
    pub exec: Arc<dyn Exec>,
    pub rebrief: RebriefFn,
    pub pin: Pin,
    /// The installed version overlord last reinjected for.
    pub cursor: PathBuf,
    /// The state dir, where the release check is kept.
    pub state: PathBuf,
    /// Whether this process asked GitHub already; false makes the pass ask.
    pub checked: Arc<AtomicBool>,
    pub hand_off: HandOffFn,
    /// Who installs a release here: off macOS nothing is armed, and only apt's upgrade unit is handed a release too.
    pub source: UpgradeSource,
    pub last_result: LastFn,
    /// The upgrade job, named in the failure notice and pin; `None` where none installs releases.
    pub job: Option<UpgradeJob>,
    /// The environment the release check runs under.
    pub env: Env,
    /// Who the release check reads GitHub as: overlordd's App where it is installed on the channel's repository.
    pub github: Arc<DaemonGithub>,
}

impl fmt::Debug for AdviseDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdviseDeps")
            .field("pin", &self.pin)
            .finish_non_exhaustive()
    }
}

impl AdviseDeps {
    /// overlordd's: `gh` through `RealExec`, `rebrief` on a db of its own, the upgrade job of `source` (the host's,
    /// [`UpgradeSource::of_host`]).
    pub fn of(
        db_path: &Path,
        env: &Env,
        clock: &Arc<dyn Clock>,
        rpc: Arc<dyn Backend>,
        source: UpgradeSource,
    ) -> Result<AdviseDeps, Error> {
        let state = StateDir::resolve(env)?;
        let state_path = state.path().to_path_buf();
        let (rebrief_env, rebrief_clock, path) =
            (env.clone(), Arc::clone(clock), db_path.to_path_buf());
        let job = UpgradeJob::of(source, env)?;
        let last_job = job.clone();
        Ok(AdviseDeps {
            now: clock.now(),
            exec: Arc::new(RealExec::new(env.clone())),
            rebrief: Arc::new(move |key: String| {
                let (env, clock, path) = (
                    rebrief_env.clone(),
                    Arc::clone(&rebrief_clock),
                    path.clone(),
                );
                let rpc = Arc::clone(&rpc);
                Box::pin(async move {
                    let swarm = Swarm::of(Db::open(&path, &env)?, &env, clock, rpc)?;
                    crate::swarm::rebrief::rebrief(&swarm, &key, true).await?;
                    Ok(())
                })
            }),
            pin: read_pin(&version_file(env)),
            cursor: state_path.join("upgrade-installed"),
            state: state_path,
            checked: Arc::clone(&CHECKED_SINCE_START),
            hand_off: real_hand_off(env, Arc::clone(clock), source),
            source,
            last_result: Arc::new(move || last_job.as_ref().and_then(last_result)),
            job,
            env: env.clone(),
            github: DaemonGithub::shared(env),
        })
    }
}

/// The newest release on `channel` as this pass sees it: asked of GitHub when this process never asked, or the kept
/// answer is missing, older than `upgrade.release-poll-seconds` (the daemon's `overlordd.json`, which
/// [`AdviseDeps::env`] carries) or another channel's; the kept answer otherwise.
async fn latest_release(deps: &AdviseDeps, channel: Channel) -> Option<Latest> {
    let kept = release::cached(&deps.state, channel);
    let poll = poll_seconds(&deps.env);
    let stale = kept
        .as_ref()
        .is_none_or(|k| deps.now - k.checked_ts >= poll);
    if !stale && deps.checked.load(Ordering::SeqCst) {
        return kept;
    }
    deps.checked.store(true, Ordering::SeqCst);
    let app = match deps.github.app_auth(channel.repo()).await {
        Ok(app) => app,
        Err(e) => {
            tracing::info!("overlordd: upgrade: GitHub App: {}", e.message());
            None
        }
    };
    let (exec, env, dir, now) = (
        Arc::clone(&deps.exec),
        deps.env.clone(),
        deps.state.clone(),
        deps.now,
    );
    let latest = tokio::task::spawn_blocking(move || {
        release::check(exec.as_ref(), &env, app.as_ref(), channel, &dir, now)
    })
    .await
    .ok();
    if let Some(e) = latest.as_ref().and_then(|l| l.error.as_deref()) {
        tracing::info!("overlordd: upgrade: release check failed: {e}");
    }
    latest.or(kept)
}

/// What overlordd would tell the main session of `key`: a quiet kind, logged and never sent; the caller sets its
/// told-mark as if it were delivered.
fn tell_main(key: &str, subject: &str, body: &str) {
    let notice = Notice {
        tag: "upgrade",
        subject,
        from: OVERLORD,
        body,
    };
    tracing::info!(
        "overlordd: upgrade {key}: main session not told (quiet): {}",
        notice.text()
    );
}

fn read_cursor(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// A new installed version, however it got there, means every session's brief may have changed: rewrite them all, log
/// the main session's notice (quiet), then move the cursor. A failed rewrite leaves the cursor as it was, so the next
/// pass does it again; rewriting a brief to the same text is a no-op.
async fn reinject_if_new(
    db: &Mutex<Db>,
    key: &str,
    deps: &AdviseDeps,
    installed: &str,
) -> Result<(), Error> {
    if read_cursor(&deps.cursor).as_deref() == Some(installed) {
        return Ok(());
    }
    let workspaces = list_workspaces(&lock(db))?;
    let rewrite = async {
        for w in workspaces {
            (deps.rebrief)(w.key).await?;
        }
        tell_main(
            key,
            &format!("overlord {installed} installed"),
            &format!(
                "Overlord now runs `{installed}`. overlordd rewrote every session's brief (`overlord reinject`)."
            ),
        );
        std::fs::write(&deps.cursor, format!("{installed}\n")).map_err(Error::internal)?;
        tracing::info!("overlordd: upgrade: {installed} installed, briefs rewritten");
        Ok::<(), Error>(())
    };
    if let Err(e) = rewrite.await {
        tracing::info!("overlordd: upgrade: briefs not rewritten: {}", e.message());
    }
    Ok(())
}

/// Close the open row when its outcome is known: the installed version holds its target ([`record_installed`]), the
/// job's result for it (exit 0 is the install, health-checked; anything else fails it), or silence past
/// `upgrade.no-result-seconds`. Every verb that touches a row runs it first, and so does the web's status read, so a row
/// the job ended never refuses what follows.
pub fn settle_open(
    db: &Db,
    env: &Env,
    read_last: &dyn Fn() -> Option<LastResult>,
    installed: Option<&str>,
    now: f64,
    by: &str,
) -> Result<(), Error> {
    if record_installed(db, installed, &contains(installed), now, by)?.is_some() {
        tracing::info!(
            "overlordd: upgrade: {} installed, the open row landed",
            installed.unwrap_or("")
        );
        return Ok(());
    }
    let Some(open) = open_upgrade(db)? else {
        return Ok(());
    };
    let Some(requested) = open.requested_ts else {
        return Ok(());
    };
    let silent = no_result(env);
    let result = read_last();
    #[allow(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "epoch seconds are far below 2^52"
    )]
    let ours = result
        .as_ref()
        .filter(|r| r.target == open.target && r.ts as f64 >= requested - CLOCK_SLACK_SECONDS);
    match ours {
        Some(r) if r.code == 0 => {
            // The job exits 0 only once overlordd's /healthz reported the target: that is its install.
            if record_installed(db, Some(&open.target), &|_| true, now, by)?.is_some() {
                // The row landed on the job's own result: that result is the event `upgrade.no-result-seconds` waits
                // for, so the advise pass runs now instead of at the round's own wait.
                crate::daemon::events::publish(
                    db,
                    crate::daemon::events::DaemonEvent::UpgradeMoved,
                );
                tracing::info!(
                    "overlordd: upgrade: {} installed by the upgrade job, row landed",
                    open.target
                );
            }
        }
        Some(r) => {
            if fail(db, open.id, &format!("exit {}", r.code), now, by)? {
                crate::daemon::events::publish(
                    db,
                    crate::daemon::events::DaemonEvent::UpgradeMoved,
                );
                tracing::info!(
                    "overlordd: upgrade: {} failed: exit {}",
                    open.target,
                    r.code
                );
            }
        }
        None => {
            if now - requested > silent
                && fail(
                    db,
                    open.id,
                    &format!("no result after {} min", silent / 60.0),
                    now,
                    by,
                )?
            {
                tracing::info!(
                    "overlordd: upgrade: {} failed: no result from the upgrade job",
                    open.target
                );
            }
        }
    }
    Ok(())
}

/// What one advise pass knows when it decides what to do with the open row.
struct AdviseFacts<'a> {
    /// `upgrade.auto` is on and this host lets the upgrade job install.
    auto: bool,
    now: f64,
    /// The newest release when it is past the installed version.
    newer: Option<&'a str>,
    installed: Option<&'a str>,
}

/// Arm, retarget, cancel, or fire the open row; every decision keeps at most one row open.
async fn act(
    db: &Mutex<Db>,
    env: &Env,
    facts: AdviseFacts<'_>,
    hand: &HandOffFn,
) -> Result<Option<Upgrade>, Error> {
    let AdviseFacts {
        auto,
        now,
        newer,
        installed,
    } = facts;
    let fired = {
        let db = lock(db);
        let mut open = open_upgrade(&db)?;
        if let Some(o) = open.as_ref().filter(|o| o.requested_ts.is_none() && !auto) {
            cancel(&db, &format!("{UPGRADE_AUTO} off"), now)?;
            tracing::info!(
                "overlordd: upgrade: {} cancelled, {UPGRADE_AUTO} is off",
                o.target
            );
            open = None;
        }
        let Some(newer) = newer else {
            return open_upgrade(&db);
        };
        let refused = last_for(&db, newer)?
            .and_then(|l| l.outcome)
            .is_some_and(|o| o.starts_with("failed") || o.starts_with("cancelled"));
        if open.is_none() && auto && !refused {
            let armed = arm(&db, env, newer, now, installed)?;
            tracing::info!(
                "overlordd: upgrade: {newer} armed, fires at {}",
                hhmm(armed.fire_ts.unwrap_or(now))
            );
            return Ok(Some(armed));
        }
        let Some(mut row) = open.filter(|o| o.requested_ts.is_none()) else {
            return open_upgrade(&db);
        };
        if row.target != newer {
            if !retarget(&db, row.id, newer, now)? {
                tracing::info!(
                    "overlordd: upgrade: row {} no longer armed, not retargeted: no change",
                    row.id
                );
            }
            let Some(again) = open_upgrade(&db)? else {
                return Ok(None);
            };
            row = again;
        }
        if now >= row.fire_ts.unwrap_or(now) {
            mark_requested(&db, row.id, now, installed)?
        } else {
            return Ok(Some(row));
        }
    };
    let why = match hand(fired.target.clone()).await {
        Ok(Handoff::Taken) => {
            tracing::info!(
                "overlordd: upgrade: {} handed to the upgrade job",
                fired.target
            );
            None
        }
        Ok(Handoff::NotTaken(why)) => Some(why),
        Err(e) => Some(e.message().to_owned()),
    };
    let db = lock(db);
    if let Some(why) = why {
        fail(&db, fired.id, &why, now, ADVISE)?;
        tracing::info!("overlordd: upgrade: {} not handed off: {why}", fired.target);
    }
    open_upgrade(&db)
}

/// The two notices, both quiet (logged, marked told): the countdown once it is armed, and a failure once it is known.
fn tell_states(
    db: &Mutex<Db>,
    key: &str,
    deps: &AdviseDeps,
    notes_url: Option<&str>,
    open: Option<&Upgrade>,
) -> Result<(), Error> {
    let now = deps.now;
    if let Some(open) = open.filter(|o| o.requested_ts.is_none() && o.told.is_none()) {
        let notes = notes_url.map_or_else(String::new, |u| format!(" Its notes: {u}."));
        let body = [
            format!(
                "It installs release {}, then restarts overlord on it.{notes}",
                open.target
            ),
            "`overlord upgrade --cancel` stops it; a newer release arms it again.".to_owned(),
        ]
        .join("\n\n");
        let subject = format!(
            "overlord upgrades itself to {} at {}",
            open.target,
            hhmm(open.fire_ts.unwrap_or(now))
        );
        tell_main(key, &subject, &body);
        mark_told(&lock(db), open.id, "armed", now)?;
    }
    let newest = latest(&lock(db))?;
    if let Some(newest) = newest.filter(|n| {
        n.outcome
            .as_deref()
            .is_some_and(|o| o.starts_with("failed"))
            && n.told.as_deref() != Some("failed")
    }) {
        let (log, check, repair, place) = deps.job.as_ref().map_or_else(
            || (String::new(), String::new(), "", "here"),
            |j| {
                (
                    j.log().to_string_lossy().into_owned(),
                    j.check_command(),
                    j.repair(),
                    j.place(),
                )
            },
        );
        let body = [
            format!(
                "{}. The log is {log}; `{check}` shows the job.",
                newest.outcome.as_deref().unwrap_or(""),
            ),
            format!(
                "A newer release arms it again; `overlord upgrade --ref {}` retries now. When the job is missing: {repair}.",
                newest.target,
            ),
        ]
        .join("\n\n");
        let subject = format!("{} failed {place}", newest.target);
        tell_main(key, &subject, &body);
        mark_told(&lock(db), newest.id, "failed", now)?;
    }
    Ok(())
}

fn pin_row(u: &Upgrade) -> PinRow {
    PinRow {
        requested_ts: u.requested_ts,
        target: u.target.clone(),
        fire_ts: u.fire_ts,
        outcome: u.outcome.clone(),
    }
}

/// One pass for `key` (the pin and the notices are its); the install and the reinject are every workspace's. Returns
/// `{summary}`.
pub async fn advise_pass(db: &Mutex<Db>, key: &str, deps: &AdviseDeps) -> Result<Value, Error> {
    let installed = deps.pin.version.clone();
    // A tree from before releases names only its commit: that is what moved, for the reinject.
    if let Some(mark) = installed.clone().or_else(|| deps.pin.commit.clone()) {
        reinject_if_new(db, key, deps, &mark).await?;
    }
    settle_open(
        &lock(db),
        &deps.env,
        deps.last_result.as_ref(),
        installed.as_deref(),
        deps.now,
        ADVISE,
    )?;
    let channel = channel_in(&lock(db), key)?;
    let checked = latest_release(deps, channel).await;
    let release = checked.as_ref().and_then(|c| c.release.clone());
    let newer = release
        .as_ref()
        .map(|r| r.version.clone())
        .filter(|v| is_newer(v, installed.as_deref()));
    // Only the upgrade job installs and restarts: where the host installs releases itself, `upgrade.auto` arms nothing.
    let auto = deps.source.host_says().is_none()
        && stored_choice(&lock(db), key, UPGRADE_AUTO, &AUTO_CHOICES, AUTO_DEFAULT)? == "on";
    let open = act(
        db,
        &deps.env,
        AdviseFacts {
            auto,
            now: deps.now,
            newer: newer.as_deref(),
            installed: installed.as_deref(),
        },
        &deps.hand_off,
    )
    .await?;
    tell_states(
        db,
        key,
        deps,
        release.as_ref().map(|r| r.notes_url.as_str()),
        open.as_ref(),
    )?;

    let db = lock(db);
    let open = open_upgrade(&db)?;
    let last = match &newer {
        Some(n) => last_for(&db, n)?,
        None => None,
    };
    let want = pin_for(&PinState {
        installed: installed.as_deref(),
        newer: newer.as_deref(),
        open: open.as_ref().map(pin_row),
        last: last.as_ref().map(pin_row),
        now: deps.now,
        job: deps.job.as_ref(),
    });
    let kept = match want {
        Want::Close => Store::new(&db, key)
            .keep_source_pin(PIN_SOURCE, deps.now, None)?
            .action
            .name(),
        Want::Pin(p) => Store::new(&db, key)
            .keep_source_pin(PIN_SOURCE, deps.now, Some(&p))?
            .action
            .name(),
    };
    let state = match &open {
        Some(o) if o.requested_ts.is_some() => "requested",
        Some(_) => "armed",
        None if newer.is_some() => "available",
        None if installed
            .as_deref()
            .zip(release.as_ref())
            .is_some_and(|(i, r)| holds(i, &r.version)) =>
        {
            "current"
        }
        None => "unknown",
    };
    let shown = newer
        .or(installed)
        .unwrap_or_else(|| "unversioned".to_owned());
    Ok(json!({ "summary": format!("{state} {shown} pin {kept}") }))
}
