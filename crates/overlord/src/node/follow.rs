//! A node follows its central's release. After each `hello` naming another release than its own, the central sends
//! `upgrade` with its own ([`super::link`]); a newer one, the node moves to it ([`Follow::want`]). An older one is
//! refused, reported as the move's failure in its `load`s: the central never downgrades a node, the node's own
//! installer (apt on Debian, the Mac's `overlord-mac-node` for a container) does.
//!
//! 1. Check that the node can move ([`Install`]): a Debian node's `overlord` package is root's, so the move hands the
//!    version to the package's root upgrade unit; a node in a container on a Mac hands it to its Mac's upgrade job
//!    ([`UpgradeJob::MacNode`]), which verifies and starts that release's image. Its sessions run on.
//! 2. Wait for its sessions' turns to end (the central's own upgrade's quiet point, bounded by
//!    [`crate::rpc::supervisor::QUIET_BOUND`]), stopping and keeping them.
//! 3. Leave [`MARKER`] in the state dir, hand the version to the job and wait for its run (apt: the unit installs it
//!    and restarts the node's unit; a container: the Mac's job replaces it), and stop: the node's service manager
//!    (systemd's `Restart=always`, Docker's restart policy) starts the new binary, which resumes the sessions.
//!
//! A failure before step 2 leaves the node on its release with its sessions running; one after it (the job's run) is
//! written to the marker and the node restarts on its own release, which reads it. Either way the node reports the
//! failure in its `load`s and tries the same release again only on a later connection (the central sends one `upgrade`
//! per `hello`) or for another release: never in a loop.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use overlord_core::version::SemVer;
use overlord_core::{Clock, Env, Error};
use overlord_node_proto::{NodeUpgrade, NodeUpgradeState};
use serde::{Deserialize, Serialize};

use crate::rpc::backend::BoxFuture;
use crate::upgrade::queue::{
    APT_DIR, Handoff, HandoffOptions, MAC_NODE_UPGRADE_DIR, UpgradeJob, hand_off, last_result,
};

/// The file a move leaves in the node's state dir for the run that starts after it: the release it left, the one it
/// moved to, and why it failed when it did.
pub const MARKER: &str = "node-upgrade.json";
/// How long the upgrade job (apt's unit, the Mac's job) has to take a request.
const JOB_TAKE_SECONDS: u64 = 30;
/// How long the upgrade job may run: the apt unit's `TimeoutStartSec` (20 min), an image pull on a Mac, and room.
const JOB_RUN_WITHIN: Duration = Duration::from_mins(25);
/// How often the node reads the upgrade job's `last`.
const JOB_POLL: Duration = Duration::from_secs(2);

/// How this node's overlord was installed, which says how it moves to another release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// The `overlord` apt package (a Debian node): root's upgrade unit installs the release the node hands it.
    Apt { job: UpgradeJob },
    /// A container on a Mac ([`UpgradeJob::MacNode`]): the Mac's upgrade job starts the release's image.
    Container { job: UpgradeJob },
    /// Neither: whatever installed it moves it.
    Unmanaged { why: String },
}

impl Install {
    /// The install of the binary this process runs, links resolved: a container whose Mac shares its upgrade job's
    /// directory ([`MAC_NODE_UPGRADE_DIR`]), the apt package where dpkg owns it.
    pub fn of_running(env: &Env) -> Install {
        if let Some(dir) = env.get(MAC_NODE_UPGRADE_DIR).filter(|d| !d.is_empty())
            && crate::upgrade::source::UpgradeSource::of_host()
                == crate::upgrade::source::UpgradeSource::Container
        {
            return Install::Container {
                job: UpgradeJob::MacNode {
                    dir: PathBuf::from(dir),
                },
            };
        }
        let exe = match std::env::current_exe().and_then(std::fs::canonicalize) {
            Ok(exe) => exe,
            Err(e) => {
                return Install::Unmanaged {
                    why: format!("this process's binary cannot be read: {e}"),
                };
            }
        };
        let apt = crate::upgrade::source::UpgradeSource::of_host()
            == crate::upgrade::source::UpgradeSource::Apt;
        Install::of(&exe, apt)
    }

    /// The install `exe` belongs to, with the apt package installed (`apt`) or not.
    pub fn of(exe: &Path, apt: bool) -> Install {
        if apt {
            return Install::Apt {
                job: UpgradeJob::Apt {
                    dir: PathBuf::from(APT_DIR),
                },
            };
        }
        Install::Unmanaged {
            why: format!(
                "{} is neither the overlord apt package nor a container with its Mac's upgrade job: whatever installed it upgrades it",
                exe.display()
            ),
        }
    }
}

/// What [`MARKER`] holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Marker {
    from: String,
    to: String,
    at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}

fn read_marker(file: &Path) -> Option<Marker> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn write_marker(file: &Path, marker: &Marker) -> Result<(), Error> {
    let text = serde_json::to_vec(marker).map_err(Error::internal)?;
    crate::atomic_file::write(file, &text, None).map_err(Error::internal)
}

/// What the run that starts makes of the marker the last one left.
#[derive(Debug, Clone, PartialEq)]
pub enum Started {
    /// No move was under way.
    Fresh,
    /// The restart into this release came, from release `from`.
    Arrived { from: String },
    /// The move failed: the node runs its release still.
    Failed(NodeUpgrade),
}

/// Read the marker at `marker` for a run of release `running` at `now`. Kept until [`settle_start`].
pub fn at_start(marker: &Path, running: &str, now: f64) -> Started {
    let Some(left) = read_marker(marker) else {
        return Started::Fresh;
    };
    if left.failed.is_none() && left.to == running {
        return Started::Arrived { from: left.from };
    }
    let failed = |detail: String| {
        Started::Failed(NodeUpgrade {
            state: NodeUpgradeState::Failed,
            version: left.to.clone(),
            detail: Some(detail),
            at: now,
        })
    };
    match &left.failed {
        Some(why) => failed(why.clone()),
        None => failed(format!(
            "the restart into {} came back on {running}",
            left.to
        )),
    }
}

/// The run started: drop the marker.
pub fn settle_start(marker: &Path) {
    let _ = std::fs::remove_file(marker);
}

/// Stops every session at its quiet point, kept for the next start ([`crate::rpc::backend::Backend::quiesce`]).
pub type Quiesce = Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>;
/// Sends a `load` now, so the central hears a new state at once.
pub type Announce = Arc<dyn Fn() + Send + Sync>;

/// What a [`Follow`] is given.
#[derive(Debug, Clone)]
pub struct FollowConfig {
    /// The release this process runs.
    pub running: String,
    pub install: Install,
    /// [`MARKER`] in the node's state dir.
    pub marker: PathBuf,
    /// Whether a service manager starts the node again once it stops ([`supervised`]).
    pub supervised: bool,
}

/// Whether a service manager starts this process again once it exits: a system unit's systemd, or a container's
/// init, is its parent (pid 1); a systemd unit sets `INVOCATION_ID`.
pub fn supervised(env: &Env) -> bool {
    rustix::process::getppid().is_some_and(rustix::process::Pid::is_init)
        || env.get("INVOCATION_ID").is_some_and(|id| !id.is_empty())
}

#[derive(Debug, Default)]
struct State {
    upgrade: Option<NodeUpgrade>,
    busy: bool,
    /// A release that failed in the run before this one: its `upgrade` on this run's first connection is not tried.
    skip_once: Option<String>,
}

/// The node's end of following the central's release.
pub struct Follow {
    config: FollowConfig,
    clock: Arc<dyn Clock>,
    quiesce: Quiesce,
    announce: OnceLock<Announce>,
    state: Mutex<State>,
    /// The release the node stops to restart into, once set.
    restart: tokio::sync::watch::Sender<Option<String>>,
}

impl std::fmt::Debug for Follow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Follow")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Follow {
    /// The follower of a run that `started` as it did.
    pub fn new(
        config: FollowConfig,
        started: &Started,
        clock: Arc<dyn Clock>,
        quiesce: Quiesce,
    ) -> Arc<Follow> {
        let state = match started {
            Started::Failed(upgrade) => State {
                skip_once: Some(upgrade.version.clone()),
                upgrade: Some(upgrade.clone()),
                busy: false,
            },
            Started::Fresh | Started::Arrived { .. } => State::default(),
        };
        Arc::new(Follow {
            config,
            clock,
            quiesce,
            announce: OnceLock::new(),
            state: Mutex::new(state),
            restart: tokio::sync::watch::channel(None).0,
        })
    }

    /// How the follower tells the central of a new state at once; set once the uplink is up.
    pub fn set_announce(&self, announce: Announce) {
        let _ = self.announce.set(announce);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        crate::locks::lock(&self.state)
    }

    /// The release this process runs.
    pub fn running(&self) -> &str {
        &self.config.running
    }

    /// Where the move stands, as the `load` reports it.
    pub fn upgrade(&self) -> Option<NodeUpgrade> {
        self.state().upgrade.clone()
    }

    /// A move is under way: the node takes no new session until it restarted.
    pub fn moving(&self) -> bool {
        self.state().busy
    }

    /// Resolves with the release to restart into once a move stopped the sessions; never otherwise.
    pub async fn restart_requested(&self) -> String {
        let mut rx = self.restart.subscribe();
        let to = rx
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|to| to.clone());
        match to {
            Some(to) => to,
            None => std::future::pending().await,
        }
    }

    fn set(&self, state: NodeUpgradeState, version: &str, detail: Option<String>) {
        {
            let mut s = self.state();
            s.upgrade = Some(NodeUpgrade {
                state,
                version: version.to_owned(),
                detail,
                at: self.clock.now(),
            });
            if state == NodeUpgradeState::Failed {
                s.busy = false;
            }
        }
        if let Some(announce) = self.announce.get() {
            announce();
        }
    }

    /// The central runs `version`: move to it unless this process runs it, a move is under way, or it failed in the
    /// run before this one and this is that run's first word of it. A `version` older than the running one is
    /// refused and reported as a failed move ([`Follow::downgrade_refusal`]); nothing is downloaded or handed off.
    pub fn want(self: &Arc<Self>, version: &str) {
        if version == self.config.running {
            return;
        }
        let Some(semver) = SemVer::parse(version) else {
            tracing::warn!("node: the central runs {version:?}, no release version: not followed");
            return;
        };
        match SemVer::parse(&self.config.running) {
            Some(running) if semver == running => return,
            Some(running) if semver > running => {}
            _ => {
                let why = self.downgrade_refusal(version);
                let skip = {
                    let s = self.state();
                    s.busy
                        || s.upgrade.as_ref().is_some_and(|u| {
                            u.state == NodeUpgradeState::Failed
                                && u.version == version
                                && u.detail.as_deref() == Some(why.as_str())
                        })
                };
                if !skip {
                    tracing::warn!("node: {why}");
                    self.set(NodeUpgradeState::Failed, version, Some(why));
                }
                return;
            }
        }
        {
            let mut s = self.state();
            if s.busy {
                return;
            }
            if s.skip_once.take().as_deref() == Some(version) {
                tracing::info!(
                    "node: {version} failed in the run before this one: tried again on the next connection"
                );
                return;
            }
            s.busy = true;
        }
        tracing::info!(
            "node: the central runs {version}: moving from {}",
            self.config.running
        );
        self.set(NodeUpgradeState::Installing, version, None);
        let this = Arc::clone(self);
        tokio::spawn(async move { this.move_to(semver).await });
    }

    /// Why a move to `version`, older than the running release (or not comparable with it), is refused, with the
    /// local command that downgrades this install.
    fn downgrade_refusal(&self, version: &str) -> String {
        let running = &self.config.running;
        let how = match &self.config.install {
            Install::Apt { .. } => {
                format!("`sudo apt-get install overlord={version}` on this machine")
            }
            Install::Container { .. } => {
                format!(
                    "`overlord-mac-node rollback` or `overlord-mac-node upgrade v{version}` on the Mac"
                )
            }
            Install::Unmanaged { .. } => format!("reinstall overlord {version} by hand"),
        };
        format!(
            "refuses to downgrade from {running} to {version}: a node follows its central only to a newer release; to downgrade, {how}"
        )
    }

    async fn move_to(&self, version: SemVer) {
        let v = version.to_string();
        if let Err(e) = self.check_install() {
            tracing::warn!("node: {v} not installed: {}", e.message());
            self.set(NodeUpgradeState::Failed, &v, Some(e.message().to_owned()));
            return;
        }
        self.set(NodeUpgradeState::Restarting, &v, None);
        if let Err(e) = (self.quiesce)().await {
            self.set(
                NodeUpgradeState::Failed,
                &v,
                Some(format!("its sessions did not stop: {}", e.message())),
            );
            return;
        }
        // The sessions are stopped and no new one starts: from here every outcome is a restart, the failure told by
        // the marker to the run that starts.
        let mut marker = Marker {
            from: self.config.running.clone(),
            to: v.clone(),
            at: self.clock.now(),
            failed: None,
        };
        let moved = match write_marker(&self.config.marker, &marker) {
            Ok(()) => self.switch(&v).await,
            Err(e) => Err(e),
        };
        if let Err(e) = moved {
            tracing::warn!("node: {v} not switched to: {}", e.message());
            marker.failed = Some(e.message().to_owned());
            if let Err(e) = write_marker(&self.config.marker, &marker) {
                tracing::error!(
                    "node: the failure of {v} is not kept for the restart: {}",
                    e.message()
                );
            }
        }
        tracing::info!("node: restarting into {v}");
        self.restart.send_replace(Some(v));
    }

    /// Step 1: refused where the node cannot move.
    fn check_install(&self) -> Result<(), Error> {
        if !self.config.supervised {
            return Err(Error::refused(
                "no service manager starts this node again (no systemd unit, no container restart policy): upgrade it by hand",
            ));
        }
        match &self.config.install {
            Install::Apt { .. } | Install::Container { .. } => Ok(()),
            Install::Unmanaged { why } => Err(Error::refused(why.clone())),
        }
    }

    /// Step 3: the upgrade job's install of the release.
    async fn switch(&self, version: &str) -> Result<(), Error> {
        match &self.config.install {
            Install::Apt { job } | Install::Container { job } => {
                self.hand_to_job(job, version).await
            }
            Install::Unmanaged { why } => Err(Error::refused(why.clone())),
        }
    }

    /// Hand `version` to the upgrade job and wait for its run: the apt package's postinst restarts the node's unit on
    /// it; the Mac's job replaces the node's container, ending this run.
    async fn hand_to_job(&self, job: &UpgradeJob, version: &str) -> Result<(), Error> {
        let since = self.clock.now().floor();
        let handed = hand_off(
            version,
            HandoffOptions {
                clock: self.clock.as_ref(),
                take_seconds: JOB_TAKE_SECONDS,
                job,
            },
        )
        .await?;
        if let Handoff::NotTaken(why) = handed {
            return Err(Error::refused(why));
        }
        #[allow(
            clippy::cast_precision_loss,
            clippy::as_conversions,
            reason = "epoch seconds, far below 2^52"
        )]
        let ran =
            || last_result(job).filter(|last| last.target == version && last.ts as f64 >= since);
        while self.clock.now() - since < JOB_RUN_WITHIN.as_secs_f64() {
            if let Some(last) = ran() {
                return if last.code == 0 {
                    Ok(())
                } else {
                    Err(Error::refused(format!(
                        "the upgrade job {} failed (exit {}): see {}",
                        job.place(),
                        last.code,
                        job.log().display()
                    )))
                };
            }
            self.clock.sleep(JOB_POLL).await;
        }
        Err(Error::refused(format!(
            "the upgrade job {} did not finish {version} within {} min: see {}",
            job.place(),
            JOB_RUN_WITHIN.as_secs() / 60,
            job.log().display()
        )))
    }
}

#[cfg(test)]
mod tests;
