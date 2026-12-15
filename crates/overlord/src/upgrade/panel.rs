//! The upgrade as the web app drives it: one status read (the installed version, the newest release as the last
//! check found it, the open row, `upgrade.auto` on the host workspace the advise cron runs for), and the user's three
//! buttons. Reads never ask GitHub: the advise pass does, at start and every six hours, and Check now and
//! `overlord upgrade` on demand.

use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use overlord_core::state::StateDir;
use overlord_core::version::{Pin, read_pin, version_file};
use overlord_core::{Clock, Env, Error, Exec, RealExec};
use overlord_db::Db;
use serde::Serialize;
use utoipa::ToSchema;

use super::advise::{LastFn, settle_open};
use super::channel::{Channel, channel_in};
use super::queue::UpgradeJob;
use super::release::{Latest, cached, check, is_newer};
use super::run::{
    HandOffFn, UpgradeCancelled, UpgradeDeps, User, cancelled_on, real_hand_off, real_last_result,
    request_hand_off,
};
use super::source::UpgradeSource;
use super::store::{Upgrade, last_for, latest as newest_upgrade, open_upgrade};
use crate::config::stored::{AUTO_CHOICES, AUTO_DEFAULT, UPGRADE_AUTO};
use crate::github_app::daemon::GhAuth;
use crate::store::stored::stored_choice;
use crate::store::workspaces::host_workspace;

/// Who a status read settles the open row as.
const READ: &str = "overlordd status read";
/// How much of the upgrade job's log end a status read reads: its last lines, never the whole appended file.
const LOG_TAIL_BYTES: u64 = 8192;
/// How many of the log's last lines the status carries.
const LOG_TAIL_LINES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum UpgradeState {
    Unknown,
    Current,
    Available,
    Armed,
    Running,
    Failed,
}

/// The status the web shows.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UpgradeStatus {
    pub auto: bool,
    /// When GitHub was last asked; `None` when never on this install.
    #[schema(required = true)]
    pub checked_ts: Option<f64>,
    /// Why the last check failed.
    #[schema(required = true)]
    pub check_error: Option<String>,
    #[schema(required = true)]
    pub fire_ts: Option<f64>,
    /// Set when this app arms no countdown (apt on a server, the container image, a host's own install): the sentence
    /// the web shows instead of its Upgrade automatically switch. `None` on macOS, whose upgrade job arms them.
    #[schema(required = true)]
    pub host_managed: Option<String>,
    /// Whether Upgrade now hands a release to an upgrade job here: the `LaunchAgent` on macOS, the root
    /// `overlord-upgrade.service` on an apt server.
    pub installs_now: bool,
    /// The last lines of the upgrade job's log, verbatim, while an upgrade runs or once it failed; `None` otherwise or
    /// when the log is missing.
    #[schema(required = true)]
    pub log_tail: Option<String>,
    /// The installed version.
    #[schema(required = true)]
    pub installed: Option<String>,
    #[schema(required = true)]
    pub installed_commit: Option<String>,
    #[schema(required = true)]
    pub installed_why: Option<String>,
    /// The newest release the last check found.
    #[schema(required = true)]
    pub latest: Option<String>,
    /// That release's page: its notes.
    #[schema(required = true)]
    pub notes_url: Option<String>,
    #[schema(required = true)]
    pub outcome: Option<String>,
    /// The host workspace, whose `upgrade.auto` the advise cron reads.
    pub workspace: String,
    #[schema(required = true)]
    pub requested_ts: Option<f64>,
    #[schema(inline)]
    pub state: UpgradeState,
    /// What Upgrade now installs, or what is armed or running.
    #[schema(required = true)]
    pub target: Option<String>,
    /// When a person (`overlord upgrade`, the web's Upgrade now) requested the newest upgrade; `None` when overlordd's
    /// countdown fired it or none was ever requested. The web reloads onto a new build at once after such an upgrade,
    /// and waits for a safe moment after an automatic one.
    #[schema(required = true)]
    pub requested_by_hand_ts: Option<f64>,
}

/// What a status read stands on.
#[derive(Debug, Clone)]
pub struct StatusInput {
    pub workspace: String,
    /// `upgrade.auto` as it counts: always off where this app arms no countdown.
    pub auto: bool,
    /// [`UpgradeSource::host_says`].
    pub host_managed: Option<&'static str>,
    /// [`UpgradeSource::installs_now`].
    pub installs_now: bool,
    /// The upgrade job's log end ([`log_tail`]), shown while running or failed.
    pub log_tail: Option<String>,
    pub pin: Pin,
    pub latest: Option<Latest>,
    pub open: Option<Upgrade>,
    /// The newest row for the newest release.
    pub last: Option<Upgrade>,
    /// The newest row of all, settled or not.
    pub newest: Option<Upgrade>,
}

/// The state the web shows; the first that holds wins: running, armed, unknown, current, failed, available.
pub fn status_of(input: StatusInput) -> UpgradeStatus {
    let release = input.latest.as_ref().and_then(|l| l.release.clone());
    let mut s = UpgradeStatus {
        auto: input.auto,
        checked_ts: input.latest.as_ref().map(|l| l.checked_ts),
        check_error: input.latest.as_ref().and_then(|l| l.error.clone()),
        fire_ts: None,
        host_managed: input.host_managed.map(str::to_owned),
        installs_now: input.installs_now,
        log_tail: None,
        installed: input.pin.version.clone(),
        installed_commit: input.pin.commit.clone(),
        installed_why: input.pin.why.clone(),
        latest: release.as_ref().map(|r| r.version.clone()),
        notes_url: release.as_ref().map(|r| r.notes_url.clone()),
        outcome: None,
        workspace: input.workspace,
        requested_ts: None,
        state: UpgradeState::Unknown,
        target: None,
        requested_by_hand_ts: input
            .newest
            .as_ref()
            .filter(|row| row.by_hand())
            .and_then(|row| row.requested_ts),
    };
    if let Some(open) = &input.open {
        s.target = Some(open.target.clone());
        if open.requested_ts.is_some() {
            s.requested_ts = open.requested_ts;
            s.state = UpgradeState::Running;
            s.log_tail = input.log_tail;
        } else {
            s.fire_ts = open.fire_ts;
            s.state = UpgradeState::Armed;
        }
        return s;
    }
    let Some(release) = release else {
        return s;
    };
    if !is_newer(&release.version, s.installed.as_deref()) {
        if s.installed.is_some() {
            s.state = UpgradeState::Current;
        }
        return s;
    }
    let outcome = input.last.and_then(|l| l.outcome);
    s.state = if outcome.as_deref().is_some_and(|o| o.starts_with("failed")) {
        s.log_tail = input.log_tail;
        UpgradeState::Failed
    } else {
        UpgradeState::Available
    };
    s.outcome = outcome;
    s.target = Some(release.version);
    s
}

/// What overlordd reads and hands off with; tests point it at a throwaway state dir and a fake upgrade job.
#[derive(Clone)]
pub struct PanelDeps {
    pub env: Env,
    /// Where the release check is kept.
    pub state: PathBuf,
    pub pin: Arc<dyn Fn() -> Pin + Send + Sync>,
    pub exec: Arc<dyn Exec>,
    pub clock: Arc<dyn Clock>,
    pub hand_off: HandOffFn,
    /// Who installs a release here; where none does, no upgrade job is ever asked.
    pub source: UpgradeSource,
    pub last_result: LastFn,
    /// The upgrade job, whose log end the status shows; `None` where none installs releases.
    pub job: Option<UpgradeJob>,
}

impl fmt::Debug for PanelDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PanelDeps")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl PanelDeps {
    /// overlordd's own: the pin, state dir and the upgrade job of this host.
    pub fn of(env: &Env, clock: Arc<dyn Clock>) -> Result<PanelDeps, Error> {
        let state = StateDir::resolve(env)?.path().to_path_buf();
        let pin_env = env.clone();
        let source = UpgradeSource::of_host();
        Ok(PanelDeps {
            env: env.clone(),
            state,
            pin: Arc::new(move || read_pin(&version_file(&pin_env))),
            exec: Arc::new(RealExec::new(env.clone())),
            hand_off: real_hand_off(env, Arc::clone(&clock), source),
            source,
            clock,
            last_result: real_last_result(env, source),
            job: UpgradeJob::of(source, env)?,
        })
    }
}

/// The last [`LOG_TAIL_LINES`] lines of the upgrade job's log, read from its last [`LOG_TAIL_BYTES`] bytes; `None`
/// when the log is missing or empty.
pub fn log_tail(log: &Path) -> Option<String> {
    let mut file = std::fs::File::open(log).ok()?;
    let len = file.metadata().ok()?.len();
    let from = len.saturating_sub(LOG_TAIL_BYTES);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    // A read that starts mid-file starts mid-line: that first piece is dropped.
    let whole = if from > 0 {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        &text
    };
    let lines: Vec<&str> = whole.trim_end().lines().collect();
    let shown = lines
        .get(lines.len().saturating_sub(LOG_TAIL_LINES)..)
        .unwrap_or_default()
        .join("\n");
    (!shown.trim().is_empty()).then_some(shown)
}

/// The status now, from the last release check; GitHub is never asked. The open row is settled first
/// ([`settle_open`]), so an upgrade that ended reads as ended, not as running until the next advise pass.
pub fn read_status(db: &Db, deps: &PanelDeps) -> Result<UpgradeStatus, Error> {
    let pin = (deps.pin)();
    let workspace = host_workspace(db, &deps.env, "OVERLORD_UPGRADE_WORKSPACE")?;
    settle_open(
        db,
        &deps.env,
        deps.last_result.as_ref(),
        pin.version.as_deref(),
        deps.clock.now(),
        READ,
    )?;
    let latest = cached(&deps.state, channel_in(db, &workspace)?);
    let auto = deps.source.host_says().is_none()
        && stored_choice(db, &workspace, UPGRADE_AUTO, &AUTO_CHOICES, AUTO_DEFAULT)? == "on";
    let last = match latest.as_ref().and_then(|l| l.release.as_ref()) {
        Some(r) => last_for(db, &r.version)?,
        None => None,
    };
    let open = open_upgrade(db)?;
    // Only a running or a failed upgrade shows its log: the file is read for those alone.
    let shows_log = open.as_ref().is_some_and(|o| o.requested_ts.is_some())
        || last
            .as_ref()
            .and_then(|l| l.outcome.as_deref())
            .is_some_and(|o| o.starts_with("failed"));
    let log_tail = deps
        .job
        .as_ref()
        .filter(|_| shows_log)
        .and_then(|job| log_tail(&job.log()));
    Ok(status_of(StatusInput {
        workspace,
        auto,
        host_managed: deps.source.host_says(),
        installs_now: deps.source.installs_now(),
        log_tail,
        pin,
        latest,
        open,
        last,
        newest: newest_upgrade(db)?,
    }))
}

/// What upgrading now answers: the request the job took.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UpgradeRequested {
    #[schema(required = true)]
    pub installed: Option<String>,
    pub target: String,
    #[schema(required = true)]
    pub notes_url: Option<String>,
    #[schema(inline)]
    pub action: HandOffAction,
    pub log: String,
    pub row: i64,
}

/// The one action a taken request reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub enum HandOffAction {
    #[serde(rename = "handed-off")]
    HandedOff,
}

/// Upgrade now: hand `target`, the version the page showed, to the upgrade job as `overlord upgrade --ref` does.
/// `status` is [`read_status`]'s, read first off the async workers. Refused when the target moved since the page read
/// it, when there is nothing to install, or while an upgrade runs.
pub async fn upgrade_now(
    db: &Mutex<Db>,
    status: UpgradeStatus,
    target: &str,
    by: &str,
    deps: &PanelDeps,
) -> Result<UpgradeRequested, Error> {
    deps.source.ensure_installs_now()?;
    if status.state == UpgradeState::Running {
        let place = deps.job.as_ref().map_or("here", UpgradeJob::place);
        return Err(Error::refused(format!(
            "the upgrade to {} is already running {place}",
            status.target.as_deref().unwrap_or("")
        )));
    }
    let Some(shown) = status.target else {
        return Err(Error::refused(
            "nothing to upgrade to: no release is newer than the installed version",
        ));
    };
    if shown != target {
        return Err(Error::refused(format!(
            "the upgrade target moved to {shown} since this page read it: read it again and confirm"
        )));
    }
    let run = UpgradeDeps {
        env: deps.env.clone(),
        exec: Arc::clone(&deps.exec),
        clock: Arc::clone(&deps.clock),
        identify: Arc::new(User),
        hand_off: Arc::clone(&deps.hand_off),
        source: deps.source,
        last_result: Arc::clone(&deps.last_result),
    };
    let handed = request_hand_off(db, by, target, &run, status.installed.as_deref()).await?;
    Ok(UpgradeRequested {
        installed: status.installed,
        target: target.to_owned(),
        notes_url: status.notes_url,
        action: HandOffAction::HandedOff,
        log: handed.log,
        row: handed.row,
    })
}

/// Check now: ask `channel` for the newest release as the advise pass does, the answer (or its failure) kept in
/// `<state>/upgrade/latest.json` for every reader. Nothing is handed off. Blocks on `gh`: run it off the async workers
/// and without the db.
pub fn check_now(deps: &PanelDeps, app: Option<&GhAuth>, channel: Channel) -> Latest {
    check(
        deps.exec.as_ref(),
        &deps.env,
        app,
        channel,
        &deps.state,
        deps.clock.now(),
    )
}

/// Cancel countdown: `overlord upgrade --cancel` as `by`.
pub fn cancel_now(db: &Db, by: &str, deps: &PanelDeps) -> Result<UpgradeCancelled, Error> {
    cancelled_on(
        db,
        &deps.env,
        by,
        (deps.pin)().version.as_deref(),
        &deps.last_result,
        deps.clock.now(),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::release::Release;
    use super::*;

    const T0: f64 = 1_800_000_000.0;

    fn pin_of(version: Option<&str>) -> Pin {
        Pin {
            version: version.map(str::to_owned),
            tag: version.map(|v| format!("v{v}")),
            commit: version.map(|_| "a".repeat(40)),
            file: PathBuf::from("test"),
            why: version.is_none().then(|| "no pin".to_owned()),
        }
    }

    fn row(outcome: Option<&str>, fire: Option<f64>, requested: Option<f64>) -> Upgrade {
        Upgrade {
            id: 1,
            target: "0.4.0".into(),
            by: "t".into(),
            armed_ts: fire.map(|f| f - 600.0),
            fire_ts: fire,
            requested_ts: requested,
            outcome: outcome.map(str::to_owned),
            outcome_ts: None,
            told: None,
            installed: Some("0.3.0".into()),
        }
    }

    fn latest(version: Option<&str>) -> Latest {
        Latest {
            checked_ts: T0,
            channel: Channel::Repository,
            release: version.map(|v| Release {
                version: v.into(),
                tag: format!("v{v}"),
                notes_url: format!("https://github.com/Les-Sherpas/overlord/releases/tag/v{v}"),
            }),
            error: None,
        }
    }

    fn base() -> StatusInput {
        StatusInput {
            workspace: "/test/r".into(),
            auto: false,
            host_managed: None,
            installs_now: true,
            log_tail: Some("apt said".into()),
            pin: pin_of(Some("0.3.0")),
            latest: Some(latest(Some("0.4.0"))),
            open: None,
            last: None,
            newest: None,
        }
    }

    #[test]
    fn the_log_tail_shows_while_running_and_once_failed_only() {
        let running = status_of(StatusInput {
            open: Some(row(None, None, Some(T0))),
            ..base()
        });
        assert_eq!(running.log_tail.as_deref(), Some("apt said"));
        let failed = status_of(StatusInput {
            last: Some(row(Some("failed: exit 100"), None, None)),
            ..base()
        });
        assert_eq!(failed.log_tail.as_deref(), Some("apt said"));
        let armed = status_of(StatusInput {
            open: Some(row(None, Some(T0 + 600.0), None)),
            ..base()
        });
        assert_eq!(armed.log_tail, None);
        assert_eq!(status_of(base()).log_tail, None);
        assert!(status_of(base()).installs_now);
    }

    #[test]
    fn the_log_tail_is_the_last_whole_lines_of_the_log_end() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("upgrade.log");
        assert_eq!(log_tail(&log), None);
        std::fs::write(&log, "\n\n").unwrap();
        assert_eq!(log_tail(&log), None);
        std::fs::write(&log, "one\ntwo\n").unwrap();
        assert_eq!(log_tail(&log).as_deref(), Some("one\ntwo"));
        // A log longer than the bytes read: the cut first line is dropped, and only the last lines are kept.
        let numbered: Vec<String> = (0..2000).map(|i| format!("line {i}")).collect();
        std::fs::write(&log, numbered.join("\n") + "\n").unwrap();
        let tail = log_tail(&log).unwrap();
        let lines: Vec<&str> = tail.lines().collect();
        assert_eq!(lines.len(), LOG_TAIL_LINES);
        assert_eq!(lines.first().copied(), Some("line 1988"));
        assert_eq!(lines.last().copied(), Some("line 1999"));
        let one_long_line = "x".repeat(10_000);
        std::fs::write(&log, &one_long_line).unwrap();
        assert_eq!(log_tail(&log), None);
    }

    #[test]
    fn a_row_handed_to_the_mac_is_running_and_an_armed_one_armed() {
        let s = status_of(StatusInput {
            open: Some(row(None, None, Some(T0))),
            ..base()
        });
        assert_eq!(
            (s.state, s.requested_ts, s.target.as_deref()),
            (UpgradeState::Running, Some(T0), Some("0.4.0"))
        );
        let s = status_of(StatusInput {
            open: Some(row(None, Some(T0 + 600.0), None)),
            ..base()
        });
        assert_eq!(
            (s.state, s.fire_ts),
            (UpgradeState::Armed, Some(T0 + 600.0))
        );
    }

    #[test]
    fn a_newer_release_is_available_with_its_notes_and_a_failed_row_is_failed() {
        let s = status_of(base());
        assert_eq!(
            (s.state, s.target.as_deref()),
            (UpgradeState::Available, Some("0.4.0"))
        );
        assert_eq!(
            s.notes_url.as_deref(),
            Some("https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0")
        );
        let s = status_of(StatusInput {
            last: Some(row(Some("failed: exit 1"), None, None)),
            ..base()
        });
        assert_eq!(s.state, UpgradeState::Failed);
    }

    #[test]
    fn current_at_or_past_the_newest_and_unknown_without_a_check_or_a_version() {
        for (installed, newest) in [("0.4.0", "0.4.0"), ("0.5.0", "0.4.0")] {
            let s = status_of(StatusInput {
                pin: pin_of(Some(installed)),
                latest: Some(latest(Some(newest))),
                ..base()
            });
            assert_eq!((s.state, s.target), (UpgradeState::Current, None));
        }
        assert_eq!(
            status_of(StatusInput {
                latest: None,
                ..base()
            })
            .state,
            UpgradeState::Unknown
        );
        let s = status_of(StatusInput {
            pin: pin_of(None),
            latest: Some(latest(None)),
            ..base()
        });
        assert_eq!(s.state, UpgradeState::Unknown);
        assert_eq!(s.installed_why.as_deref(), Some("no pin"));
    }

    #[test]
    fn an_install_with_no_version_is_offered_the_newest_release() {
        let s = status_of(StatusInput {
            pin: pin_of(None),
            ..base()
        });
        assert_eq!(
            (s.state, s.target.as_deref()),
            (UpgradeState::Available, Some("0.4.0"))
        );
    }

    #[test]
    fn the_newest_row_names_its_request_time_only_when_a_person_asked_for_it() {
        let by = |who: &str| Upgrade {
            by: who.into(),
            ..row(Some("landed"), None, Some(T0))
        };
        let s = status_of(StatusInput {
            newest: Some(by("user")),
            ..base()
        });
        assert_eq!(s.requested_by_hand_ts, Some(T0));
        let s = status_of(StatusInput {
            newest: Some(by(super::super::store::COUNTDOWN_BY)),
            ..base()
        });
        assert_eq!(s.requested_by_hand_ts, None);
        let armed = Upgrade {
            by: "user".into(),
            ..row(None, Some(T0 + 600.0), None)
        };
        let s = status_of(StatusInput {
            newest: Some(armed),
            ..base()
        });
        assert_eq!(s.requested_by_hand_ts, None);
        assert_eq!(status_of(base()).requested_by_hand_ts, None);
    }
}
