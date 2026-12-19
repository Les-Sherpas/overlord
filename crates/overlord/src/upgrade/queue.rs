//! The hand-off to the upgrade job, the one process that installs a release outside overlordd: the root
//! `overlord-upgrade.service` on a Debian server (`packaging/linux/overlord-upgrade.sh`), which its
//! `overlord-upgrade.path` starts, the host's `overlord-stack-follow.service` for a server's compose stack, or the Mac's
//! follow job for a node in a container. overlordd cannot upgrade itself: the restart an upgrade performs kills
//! overlordd, and on a server the install needs root. overlord only renames one request into the job's queue
//! directory, where systemd (`PathExists=`) or launchd (`QueueDirectories`) starts the job, which runs the install
//! outside overlordd. The job takes the request by renaming it out of the queue, and overlord takes back one nobody
//! took with the same rename, so exactly one side owns it. The job's `last` file is `<epoch> <request> <exit code>`
//! once its run ends ([`UpgradeJob`] names each file).

use std::path::PathBuf;
use std::time::Duration;

use overlord_core::version::SemVer;
use overlord_core::{Clock, Error};

use super::source::UpgradeSource;

/// How long the job has to take a request before overlord takes it back.
pub const TAKE_SECONDS: u64 = 30;

/// The directory the apt upgrade unit keeps its files in: root's, with `queue/` overlord's (`overlord.postinst`).
pub const APT_DIR: &str = "/var/lib/overlord-upgrade";
/// The systemd units of the apt upgrade job, without their `.path` / `.service` suffix.
pub const APT_UNIT: &str = "overlord-upgrade";
/// The directory a server's compose stack shares with its host's upgrade job: root's on the host, `queue/` overlord's,
/// mounted at the same path in overlordd's container (`docker/server/compose.yml`, made by `overlord-stack up`).
pub const STACK_DIR: &str = "/var/lib/overlord-stack-upgrade";
/// The host's systemd units that run `overlord-stack follow` on a request, without their `.path` / `.service` suffix.
pub const STACK_UNIT: &str = "overlord-stack-follow";

/// The job this host hands a request to, and the files it shares with overlord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeJob {
    /// A Debian server: `overlord-upgrade.path` starts the root `overlord-upgrade.service` on `<dir>/queue/request`;
    /// `<dir>` ([`APT_DIR`]) holds its `last` and its log.
    Apt { dir: PathBuf },
    /// A server's compose stack: the host's `overlord-stack-follow.path` starts `overlord-stack-follow.service`
    /// (`overlord-stack follow`) on `<dir>/queue/request` ([`STACK_DIR`]), which pulls, verifies and starts that
    /// release's images. Same files as [`Self::Apt`].
    Stack { dir: PathBuf },
    /// A node in a container on a Mac: the Mac's `io.spare-cycles.overlord.mac-node.follow` `LaunchAgent` runs
    /// `overlord-mac-node follow` on `<dir>/queue/request` (the Mac's directory, mounted at `<dir>` by
    /// [`MAC_NODE_UPGRADE_DIR`]), which pulls, verifies and starts that release's image. Same files as [`Self::Apt`].
    MacNode { dir: PathBuf },
}

/// The setting naming the directory a node in a container shares with its Mac's upgrade job ([`UpgradeJob::MacNode`]).
pub const MAC_NODE_UPGRADE_DIR: &str = "OVERLORD_NODE_UPGRADE_DIR";
/// The Mac's upgrade job for a node in a container.
pub const MAC_NODE_FOLLOW_LABEL: &str = "io.spare-cycles.overlord.mac-node.follow";

impl UpgradeJob {
    /// The job of a host whose releases come from `source`; `None` where no job installs them (a container, a host's
    /// own install).
    pub fn of(source: UpgradeSource) -> Option<UpgradeJob> {
        match source {
            UpgradeSource::Apt => Some(UpgradeJob::Apt {
                dir: PathBuf::from(APT_DIR),
            }),
            UpgradeSource::Stack => Some(UpgradeJob::Stack {
                dir: PathBuf::from(STACK_DIR),
            }),
            UpgradeSource::Container | UpgradeSource::Host => None,
        }
    }

    /// Where a request waits for the job.
    pub fn queue(&self) -> PathBuf {
        match self {
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("queue")
            }
        }
    }

    /// Where a request is written before its rename into the queue: only `queue/` is overlord's, and the path unit
    /// watches `request` alone.
    fn staging(&self) -> PathBuf {
        match self {
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("queue/request.tmp")
            }
        }
    }

    /// Where overlord takes back a request nobody took, before removing it.
    fn withdrawn(&self) -> PathBuf {
        match self {
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("queue/request.withdrawn")
            }
        }
    }

    /// `<epoch> <request> <exit code>` of the job's last finished run.
    pub fn last(&self) -> PathBuf {
        match self {
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("last")
            }
        }
    }

    /// The job's output: one run's, by systemd (`StandardOutput=truncate:`).
    pub fn log(&self) -> PathBuf {
        match self {
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("upgrade.log")
            }
        }
    }

    /// What a person runs to see why the job did not run.
    pub fn check_command(&self) -> String {
        match self {
            UpgradeJob::Apt { .. } => {
                format!("systemctl status {APT_UNIT}.path {APT_UNIT}.service")
            }
            UpgradeJob::Stack { .. } => {
                format!("systemctl status {STACK_UNIT}.path {STACK_UNIT}.service")
            }
            UpgradeJob::MacNode { .. } => {
                format!("launchctl print gui/$(id -u)/{MAC_NODE_FOLLOW_LABEL}")
            }
        }
    }

    /// What puts a missing job back.
    pub fn repair(&self) -> &'static str {
        match self {
            UpgradeJob::Apt { .. } => "as root: systemctl enable --now overlord-upgrade.path",
            UpgradeJob::Stack { .. } => {
                "overlord-ansible's stack play, or as root on the host: systemctl enable --now overlord-stack-follow.path"
            }
            UpgradeJob::MacNode { .. } => "overlord-mac-node install",
        }
    }

    /// Where the job runs, as the notices and the alert say it.
    pub fn place(&self) -> &'static str {
        match self {
            UpgradeJob::MacNode { .. } => "on the Mac",
            UpgradeJob::Apt { .. } | UpgradeJob::Stack { .. } => "on the server",
        }
    }
}

/// Whether the job took the request, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handoff {
    Taken,
    NotTaken(String),
}

/// What a hand-off waits with: the clock it sleeps on, and the job.
#[derive(Debug, Clone, Copy)]
pub struct HandoffOptions<'a> {
    pub clock: &'a dyn Clock,
    pub take_seconds: u64,
    pub job: &'a UpgradeJob,
}

/// Whether `request` is one the job takes: a release version (`X.Y.Z`).
pub fn is_request(request: &str) -> bool {
    SemVer::parse(request).is_some()
}

/// Ask the job for `request` (a release version): queue it and wait for the job to take it. One nobody takes within
/// `take_seconds` is taken back, and the job's own check says why.
pub async fn hand_off(request: &str, opts: HandoffOptions<'_>) -> Result<Handoff, Error> {
    if !is_request(request) {
        return Err(Error::refused(format!(
            "not a release version (X.Y.Z): {request}"
        )));
    }
    let queue = opts.job.queue();
    let queued = queue.join("request");
    std::fs::create_dir_all(&queue).map_err(Error::internal)?;
    // Written beside the request, then renamed in: the job wakes on the request, never on half a file.
    let tmp = opts.job.staging();
    std::fs::write(&tmp, format!("{request}\n")).map_err(Error::internal)?;
    std::fs::rename(&tmp, &queued).map_err(Error::internal)?;
    #[allow(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "a take window of seconds is far below 2^52"
    )]
    let deadline = opts.clock.now() + opts.take_seconds as f64;
    while queued.exists() && opts.clock.now() < deadline {
        opts.clock.sleep(Duration::from_secs(1)).await;
    }
    if !queued.exists() {
        return Ok(Handoff::Taken);
    }
    let withdrawn = opts.job.withdrawn();
    if std::fs::rename(&queued, &withdrawn).is_err() {
        // The job took it between the last look and the rename: it is the job's now.
        return Ok(Handoff::Taken);
    }
    let _ = std::fs::remove_file(&withdrawn);
    Ok(Handoff::NotTaken(match opts.job {
        UpgradeJob::Apt { .. } => format!(
            "the upgrade unit {APT_UNIT}.path did not start {APT_UNIT}.service within {}s; `{}` says why, and {} enables it",
            opts.take_seconds,
            opts.job.check_command(),
            opts.job.repair()
        ),
        UpgradeJob::Stack { .. } => format!(
            "the host's upgrade unit {STACK_UNIT}.path did not start {STACK_UNIT}.service within {}s; on the host, `{}` says why, and {} enables it",
            opts.take_seconds,
            opts.job.check_command(),
            opts.job.repair()
        ),
        UpgradeJob::MacNode { .. } => format!(
            "the Mac's upgrade job {MAC_NODE_FOLLOW_LABEL} did not take the request within {}s; on the Mac, `{}` says why, and `{}` installs it",
            opts.take_seconds,
            opts.job.check_command(),
            opts.job.repair()
        ),
    }))
}

/// The job's last finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastResult {
    pub ts: i64,
    /// The request the run was for: a release version.
    pub target: String,
    pub code: i32,
}

/// The job's last finished run; `None` when there is none yet or it is unreadable.
pub fn last_result(job: &UpgradeJob) -> Option<LastResult> {
    let text = std::fs::read_to_string(job.last()).ok()?;
    let mut parts = text.trim().split(' ');
    let (ts, target, code) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if parts.next().is_some() || !digits(ts) || !digits(code) || !is_request(target) {
        return None;
    }
    Some(LastResult {
        ts: ts.parse().ok()?,
        target: target.to_owned(),
        code: code.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use super::*;

    const VERSION: &str = "0.4.0";

    /// A clock whose sleep only moves its own time, running `on_sleep` at each tick (the job, when a test plays it).
    #[derive(Clone)]
    struct StepClock {
        now: Arc<Mutex<f64>>,
        slept: Arc<Mutex<f64>>,
        on_sleep: Arc<dyn Fn() + Send + Sync>,
    }

    impl std::fmt::Debug for StepClock {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("StepClock")
        }
    }

    impl StepClock {
        fn new(on_sleep: impl Fn() + Send + Sync + 'static) -> StepClock {
            StepClock {
                now: Arc::new(Mutex::new(1000.0)),
                slept: Arc::new(Mutex::new(0.0)),
                on_sleep: Arc::new(on_sleep),
            }
        }
    }

    impl Clock for StepClock {
        fn now(&self) -> f64 {
            *self.now.lock().unwrap()
        }
        fn monotonic(&self) -> Duration {
            Duration::ZERO
        }
        fn sleep(&self, d: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
            *self.now.lock().unwrap() += d.as_secs_f64();
            *self.slept.lock().unwrap() += d.as_secs_f64();
            (self.on_sleep)();
            Box::pin(std::future::ready(()))
        }
    }

    fn opts<'a>(clock: &'a dyn Clock, job: &'a UpgradeJob) -> HandoffOptions<'a> {
        HandoffOptions {
            clock,
            take_seconds: TAKE_SECONDS,
            job,
        }
    }

    fn apt(dir: &std::path::Path) -> UpgradeJob {
        UpgradeJob::Apt {
            dir: dir.to_owned(),
        }
    }

    #[tokio::test]
    async fn refuses_a_request_that_is_no_version() {
        let dir = tempfile::tempdir().unwrap();
        let job = apt(dir.path());
        let clock = StepClock::new(|| {});
        for request in ["main", "rollback"] {
            let err = hand_off(request, opts(&clock, &job)).await.unwrap_err();
            assert!(err.message().contains("not a release version"));
        }
        assert!(!dir.path().join("queue/request").exists());
    }

    #[tokio::test]
    async fn the_apt_unit_takes_the_request_from_its_queue_and_stages_it_inside_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let job = apt(dir.path());
        // The root's dir is not overlord's to write: only queue/ is (overlord.postinst).
        std::fs::create_dir(dir.path().join("queue")).unwrap();
        let queued = dir.path().join("queue/request");
        let taken = dir.path().join("taken");
        let (q, t, d) = (queued.clone(), taken.clone(), dir.path().to_owned());
        let clock = StepClock::new(move || {
            let entries: Vec<_> = std::fs::read_dir(&d)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(entries, ["queue"], "overlord wrote beside queue/");
            if q.exists() {
                std::fs::rename(&q, &t).unwrap();
            }
        });
        let out = hand_off(VERSION, opts(&clock, &job)).await.unwrap();
        assert_eq!(out, Handoff::Taken);
        assert_eq!(
            std::fs::read_to_string(&taken).unwrap(),
            format!("{VERSION}\n")
        );
        assert!(!dir.path().join("queue/request.tmp").exists());
    }

    #[tokio::test]
    async fn an_apt_request_nobody_took_is_withdrawn_and_names_the_path_unit() {
        let dir = tempfile::tempdir().unwrap();
        let job = apt(dir.path());
        let clock = StepClock::new(|| {});
        let out = hand_off(VERSION, opts(&clock, &job)).await.unwrap();
        assert_eq!(
            out,
            Handoff::NotTaken(
                "the upgrade unit overlord-upgrade.path did not start overlord-upgrade.service within 30s; \
                 `systemctl status overlord-upgrade.path overlord-upgrade.service` says why, and \
                 as root: systemctl enable --now overlord-upgrade.path enables it"
                    .to_owned()
            )
        );
        assert!((*clock.slept.lock().unwrap() - 30.0).abs() < 1e-9);
        let left: Vec<_> = std::fs::read_dir(dir.path().join("queue"))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn each_source_names_its_job_and_its_files() {
        let apt = UpgradeJob::of(UpgradeSource::Apt).unwrap();
        assert_eq!(
            (apt.queue(), apt.last(), apt.log(), apt.place()),
            (
                PathBuf::from("/var/lib/overlord-upgrade/queue"),
                PathBuf::from("/var/lib/overlord-upgrade/last"),
                PathBuf::from("/var/lib/overlord-upgrade/upgrade.log"),
                "on the server"
            )
        );
        let stack = UpgradeJob::of(UpgradeSource::Stack).unwrap();
        assert_eq!(
            (stack.queue(), stack.last(), stack.log(), stack.place()),
            (
                PathBuf::from("/var/lib/overlord-stack-upgrade/queue"),
                PathBuf::from("/var/lib/overlord-stack-upgrade/last"),
                PathBuf::from("/var/lib/overlord-stack-upgrade/upgrade.log"),
                "on the server"
            )
        );
        assert_eq!(
            stack.check_command(),
            "systemctl status overlord-stack-follow.path overlord-stack-follow.service"
        );
        for none in [UpgradeSource::Container, UpgradeSource::Host] {
            assert_eq!(UpgradeJob::of(none), None);
        }
    }

    #[test]
    fn reads_the_jobs_last_line() {
        let dir = tempfile::tempdir().unwrap();
        let job = apt(dir.path());
        assert_eq!(last_result(&job), None);
        let last = dir.path().join("last");
        std::fs::write(&last, format!("1800000000 {VERSION} 1\n")).unwrap();
        assert_eq!(
            last_result(&job),
            Some(LastResult {
                ts: 1_800_000_000,
                target: VERSION.into(),
                code: 1
            })
        );
        std::fs::write(&last, "1800000000 rollback 0\n").unwrap();
        assert_eq!(last_result(&job), None);
        std::fs::write(&last, "garbage\n").unwrap();
        assert_eq!(last_result(&job), None);
    }
}
