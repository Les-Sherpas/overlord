//! A node follows its central's release. After each `hello` naming another release than its own, the central sends
//! `upgrade` with its own ([`super::link`]); a newer one, the node moves to it ([`Follow::want`]). An older one is
//! refused, reported as the move's failure in its `load`s: the central never downgrades a node, the node's own
//! installer (the node role, or apt on Debian) does.
//!
//! 1. Install it beside the running one, the way the node role does ([`Install`]): in the role's tarball layout,
//!    `<opt>/overlord-<X.Y.Z>/` from the release's darwin-arm64 tarball, checked against its `SHA256SUMS`, itself
//!    checked first against its `SHA256SUMS.sig` and the release key this binary pins
//!    ([`crate::upgrade::signature`]; an unsigned release is refused), and smoked (a version the role or an earlier
//!    move left there is checked and kept); on a Debian node the `overlord` package is root's, so the move hands the
//!    version to the package's root upgrade unit instead, and a node in a container on a Mac hands it to its Mac's
//!    upgrade job ([`UpgradeJob::MacNode`]), which verifies and starts that release's image. Its sessions run on.
//! 2. Wait for its sessions' turns to end (the central's own upgrade's quiet point, bounded by
//!    [`crate::rpc::supervisor::QUIET_BOUND`]), stopping and keeping them.
//! 3. Point `<opt>/overlord` at the new tree (apt: the unit installs it; a container: the Mac's job replaces it), leave
//!    [`MARKER`] in the state dir, and stop: the node's service manager (launchd's `KeepAlive`, systemd's
//!    `Restart=always`, Docker's restart policy) starts the new binary, which resumes the sessions.
//!
//! A failure before step 2 leaves the node on its release with its sessions running; one after it (the link, the apt
//! unit) is written to the marker and the node restarts on its own release, which reads it. A new release that fails
//! to start, or that its service manager starts a second time before it settled (it died on the way), rolls the link
//! back to the one it came from ([`roll_back`]). Either way the node reports the failure in its `load`s and tries the
//! same release again only on a later connection (the central sends one `upgrade` per `hello`) or for another release:
//! never in a loop.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use futures_util::StreamExt as _;
use overlord_core::version::{RELEASE_REPO, SemVer};
use overlord_core::{Clock, Env, Error, Exec};
use overlord_node_proto::{NodeUpgrade, NodeUpgradeState};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;

use crate::rpc::backend::BoxFuture;
use crate::upgrade::queue::{
    APT_DIR, Handoff, HandoffOptions, MAC_NODE_UPGRADE_DIR, UpgradeJob, hand_off, last_result,
};
use crate::upgrade::release::{SUMS, download_timeout, tarball_name};
use crate::upgrade::runtime::{
    TREE_OVERLORD, check_tree, run_step_or_refuse, step_timeout, swap_link, unpack, verify,
};
use crate::upgrade::signature::{ReleaseKey, SIGNATURE};

/// Where the release tarballs come from: the GitHub Releases the node role downloads them from.
pub fn releases_url() -> String {
    format!("https://github.com/{RELEASE_REPO}/releases/download")
}

/// The file a move leaves in the node's state dir for the run that starts after it: the release it left, the one it
/// moved to, and why it failed when it did.
pub const MARKER: &str = "node-upgrade.json";
/// The link the node's service runs `bin/overlord` through, in the role's layout.
pub const OPT_LINK: &str = "overlord";
/// How long the upgrade job (apt's unit, the Mac's job) has to take a request.
const JOB_TAKE_SECONDS: u64 = 30;
/// How long the upgrade job may run: the apt unit's `TimeoutStartSec` (20 min), an image pull on a Mac, and room.
const JOB_RUN_WITHIN: Duration = Duration::from_mins(25);
/// How often the node reads the upgrade job's `last`.
const JOB_POLL: Duration = Duration::from_secs(2);

/// How this node's overlord was installed, which says how it moves to another release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// The node role's tarball layout (macOS): each release in `<opt>/overlord-<X.Y.Z>/`, and `<opt>/overlord` the
    /// link the service runs `bin/overlord` through.
    Opt { opt: PathBuf },
    /// The `overlord` apt package (a Debian node): root's upgrade unit installs the release the node hands it.
    Apt { job: UpgradeJob },
    /// A container on a Mac ([`UpgradeJob::MacNode`]): the Mac's upgrade job starts the release's image.
    Container { job: UpgradeJob },
    /// Neither: whatever installed it moves it.
    Unmanaged { why: String },
}

impl Install {
    /// The install of the binary this process runs, links resolved: a container whose Mac shares its upgrade job's
    /// directory ([`MAC_NODE_UPGRADE_DIR`]), the role's layout on an Apple Silicon Mac (the one platform the release's
    /// tarball is built for), the apt package where dpkg owns it.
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
        let tarball = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let apt = crate::upgrade::source::UpgradeSource::of_host()
            == crate::upgrade::source::UpgradeSource::Apt;
        Install::of(&exe, tarball, apt)
    }

    /// The install `exe` belongs to, on a platform the release's tarball is (`tarball`) or is not built for, with the
    /// apt package installed (`apt`) or not.
    pub fn of(exe: &Path, tarball: bool, apt: bool) -> Install {
        if let Some(opt) = opt_of(exe) {
            return if tarball {
                Install::Opt { opt }
            } else {
                Install::Unmanaged {
                    why: format!(
                        "{} is in the node role's layout, but a release carries a darwin-arm64 tarball alone",
                        exe.display()
                    ),
                }
            };
        }
        if apt {
            return Install::Apt {
                job: UpgradeJob::Apt {
                    dir: PathBuf::from(APT_DIR),
                },
            };
        }
        Install::Unmanaged {
            why: format!(
                "{} is neither in the node role's layout (<opt>/overlord-<X.Y.Z>/bin/overlord beside the link <opt>/overlord) nor the overlord apt package: whatever installed it upgrades it",
                exe.display()
            ),
        }
    }
}

/// `<opt>` when `exe` is `<opt>/overlord-<X.Y.Z>/bin/overlord` and `<opt>/overlord` is a link.
fn opt_of(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    if exe.file_name()? != "overlord" || bin.file_name()? != "bin" {
        return None;
    }
    let tree = bin.parent()?;
    SemVer::parse(tree.file_name()?.to_str()?.strip_prefix("overlord-")?)?;
    let opt = tree.parent()?;
    opt.join(OPT_LINK)
        .symlink_metadata()
        .ok()?
        .file_type()
        .is_symlink()
        .then(|| opt.to_path_buf())
}

/// What [`MARKER`] holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Marker {
    from: String,
    to: String,
    at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
    /// How many runs of `to` started on this marker: a second means the first died before it settled.
    #[serde(default)]
    starts: u32,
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
    /// This release started once already on its move and died before it settled: the link is back at the release it
    /// came from, and this run ends so its service manager starts that one.
    RolledBack,
}

/// Read the marker at `marker` for a run of release `running` at `now`, counting this start. Kept until
/// [`settle_start`]: a new release that fails to start rolls back from it.
pub fn at_start(marker: &Path, install: &Install, running: &str, now: f64) -> Started {
    let Some(mut left) = read_marker(marker) else {
        return Started::Fresh;
    };
    if left.failed.is_none() && left.to == running {
        if left.starts >= 1 {
            let started = Started::Arrived {
                from: left.from.clone(),
            };
            roll_back(
                marker,
                install,
                &started,
                running,
                "it stopped before it was ready to serve",
            );
            return Started::RolledBack;
        }
        left.starts += 1;
        if let Err(e) = write_marker(marker, &left) {
            tracing::warn!(
                "node: this start of {running} is not counted: {}",
                e.message()
            );
        }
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

/// The run started: drop the marker, and on the role's layout every tree but this release's and the one it came from
/// (the role keeps only the central's), with what an interrupted install left.
pub fn settle_start(marker: &Path, install: &Install, running: &str, started: &Started) {
    let _ = std::fs::remove_file(marker);
    let Install::Opt { opt } = install else {
        return;
    };
    let from = match started {
        Started::Arrived { from } => Some(from.as_str()),
        _ => None,
    };
    let Ok(entries) = std::fs::read_dir(opt) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let tree = name
            .strip_prefix("overlord-")
            .filter(|v| SemVer::parse(v).is_some());
        let leftover = name.starts_with(".overlord-") && name.ends_with(".download");
        let keep = tree.is_some_and(|v| v == running || Some(v) == from);
        if ((tree.is_some() && !keep) || leftover)
            && let Err(e) = std::fs::remove_dir_all(entry.path())
        {
            tracing::warn!("node: {} not removed: {e}", entry.path().display());
        }
    }
}

/// A release that arrived but cannot start (`why`, before it linked): on the role's layout point the link back at
/// the release it came from and leave the failure in the marker, for that release to report once its service manager
/// started it. The apt package is root's: nothing to roll back to there.
pub fn roll_back(marker: &Path, install: &Install, started: &Started, running: &str, why: &str) {
    let Started::Arrived { from } = started else {
        return;
    };
    let Install::Opt { opt } = install else {
        tracing::error!(
            "node: {running} does not start ({why}), and the package or image it came from cannot be put back by the node"
        );
        return;
    };
    let back = swap_link(&opt.join(OPT_LINK), &format!("overlord-{from}")).and_then(|()| {
        write_marker(
            marker,
            &Marker {
                from: from.clone(),
                to: running.to_owned(),
                at: 0.0,
                failed: Some(format!("{running} did not start: {why}")),
                starts: 0,
            },
        )
    });
    match back {
        Ok(()) => tracing::error!("node: {running} does not start ({why}): back to {from}"),
        Err(e) => tracing::error!(
            "node: {running} does not start ({why}), and the link back to {from} failed: {}",
            e.message()
        ),
    }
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
    /// Where `v<X.Y.Z>/<tarball>`, `v<X.Y.Z>/SHA256SUMS` and `v<X.Y.Z>/SHA256SUMS.sig` are downloaded from
    /// ([`releases_url`]).
    pub releases: String,
    /// The key `SHA256SUMS.sig` must verify against: [`ReleaseKey::pinned`] outside tests.
    pub release_key: ReleaseKey,
    /// [`MARKER`] in the node's state dir.
    pub marker: PathBuf,
    /// Whether a service manager starts the node again once it stops ([`supervised`]).
    pub supervised: bool,
    pub env: Env,
}

/// Whether a service manager starts this process again once it exits: launchd and a system unit's systemd are its
/// parent (pid 1); a systemd unit sets `INVOCATION_ID`.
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
    exec: Arc<dyn Exec>,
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
        exec: Arc<dyn Exec>,
        clock: Arc<dyn Clock>,
        quiesce: Quiesce,
    ) -> Arc<Follow> {
        let state = match started {
            Started::Failed(upgrade) => State {
                skip_once: Some(upgrade.version.clone()),
                upgrade: Some(upgrade.clone()),
                busy: false,
            },
            Started::Fresh | Started::Arrived { .. } | Started::RolledBack => State::default(),
        };
        Arc::new(Follow {
            config,
            exec,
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
            Install::Opt { .. } => {
                format!("run the node role with overlord {version} on this machine")
            }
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
        if let Err(e) = self.install(version).await {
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
            starts: 0,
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

    /// Step 1: the release installed beside the running one, checked and smoked; refused where the node cannot move.
    async fn install(&self, version: SemVer) -> Result<(), Error> {
        if !self.config.supervised {
            return Err(Error::refused(
                "no service manager starts this node again (no launchd job, no systemd unit): run it as the node role installs it, or upgrade it by hand",
            ));
        }
        match &self.config.install {
            Install::Opt { opt } => self.install_tree(opt, version).await,
            Install::Apt { .. } | Install::Container { .. } => Ok(()),
            Install::Unmanaged { why } => Err(Error::refused(why.clone())),
        }
    }

    async fn install_tree(&self, opt: &Path, version: SemVer) -> Result<(), Error> {
        let tree = opt.join(format!("overlord-{version}"));
        if !tree.join(TREE_OVERLORD).exists() {
            let work = opt.join(format!(".overlord-{version}.download"));
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&work).map_err(Error::internal)?;
            let placed = self.download_tree(&work, &tree, version).await;
            let _ = std::fs::remove_dir_all(&work);
            placed?;
        }
        check_tree(&tree, version)?;
        // A state dir of its own: the smoke reads no state of the node's, so a newer release migrates none of it.
        let scratch = tempfile::tempdir().map_err(Error::internal)?;
        let (bin, tree_s, scratch_s) = (
            tree.join(TREE_OVERLORD).to_string_lossy().into_owned(),
            tree.to_string_lossy().into_owned(),
            scratch.path().to_string_lossy().into_owned(),
        );
        run_step_or_refuse(
            self.exec.as_ref(),
            "smoke",
            &[&bin, "version", "--no-fetch"],
            None,
            &[
                ("OVERLORD_INSTALL_DIR", tree_s.as_str()),
                ("OVERLORD_STATE_DIR", scratch_s.as_str()),
            ],
            step_timeout(&self.config.env),
        )
        .await?;
        Ok(())
    }

    /// The release's `SHA256SUMS` and `SHA256SUMS.sig` downloaded into `work` and the signature checked against
    /// [`FollowConfig::release_key`]; only then its tarball, checked against `SHA256SUMS` and unpacked there, its tree
    /// renamed to `tree`. A release without the signature, or whose signature does not verify, is refused before its
    /// tarball is downloaded.
    async fn download_tree(&self, work: &Path, tree: &Path, version: SemVer) -> Result<(), Error> {
        let client = reqwest::Client::builder()
            .timeout(download_timeout(&self.config.env))
            .build()
            .map_err(Error::internal)?;
        let name = tarball_name(version);
        let base = format!(
            "{}/{}",
            self.config.releases.trim_end_matches('/'),
            version.tag()
        );
        let (tarball, sums, signature) = (work.join(&name), work.join(SUMS), work.join(SIGNATURE));
        fetch(&client, &format!("{base}/{SUMS}"), &sums).await?;
        if let Err(e) = fetch(&client, &format!("{base}/{SIGNATURE}"), &signature).await {
            return Err(Error::refused(format!(
                "the release carries no {SIGNATURE} ({}): an unsigned release is not installed",
                e.message()
            )));
        }
        self.config.release_key.verify_files(&sums, &signature)?;
        fetch(&client, &format!("{base}/{name}"), &tarball).await?;
        verify(&tarball, &sums)?;
        let unpacked = work.join("tree");
        unpack(&tarball, &unpacked)?;
        let from = unpacked.join(format!("overlord-{version}"));
        if !from.join(TREE_OVERLORD).exists() {
            return Err(Error::refused(format!(
                "{name} holds no overlord-{version}/{TREE_OVERLORD}"
            )));
        }
        check_tree(&from, version)?;
        if tree.exists() {
            std::fs::remove_dir_all(tree).map_err(Error::internal)?;
        }
        std::fs::rename(&from, tree).map_err(Error::internal)
    }

    /// Step 3: the layout's link at the new tree, or the apt unit's install of it.
    async fn switch(&self, version: &str) -> Result<(), Error> {
        match &self.config.install {
            Install::Opt { opt } => swap_link(&opt.join(OPT_LINK), &format!("overlord-{version}")),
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
                launchctl: self.exec.as_ref(),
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

/// GET `url` into `file`, refused on a status other than 2xx.
async fn fetch(client: &reqwest::Client, url: &str, file: &Path) -> Result<(), Error> {
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| Error::refused(format!("download {url}: {e}")))?;
    let mut out = tokio::fs::File::create(file)
        .await
        .map_err(Error::internal)?;
    let mut body = response.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| Error::refused(format!("download {url}: {e}")))?;
        out.write_all(&chunk).await.map_err(Error::internal)?;
    }
    out.flush().await.map_err(Error::internal)
}

#[cfg(test)]
mod tests;
