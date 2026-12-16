//! The hand-off to the upgrade job, the one process that installs a release outside overlordd: the upgrade
//! `LaunchAgent` on macOS (`io.spare-cycles.overlord.upgrade`, `packaging/macos/upgrade-job.sh`), the root
//! `overlord-upgrade.service` on a Debian server (`packaging/linux/overlord-upgrade.sh`), which its
//! `overlord-upgrade.path` starts. overlordd cannot upgrade itself: the restart an upgrade performs kills overlordd, and
//! on a server the install needs root. overlord only renames one request into the job's queue directory, where launchd
//! (`QueueDirectories`) or systemd (`PathExists=`) starts the job, which runs the install outside overlordd. The job
//! takes the request by renaming it out of the queue, and overlord takes back one nobody took with the same rename, so
//! exactly one side owns it. The job's `last` file is `<epoch> <request> <exit code>` once its run ends ([`UpgradeJob`]
//! names each file).

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use overlord_core::exec::Call;
use overlord_core::state::StateDir;
use overlord_core::version::SemVer;
use overlord_core::{Clock, Env, Error, Exec};
use regex::Regex;

use super::source::UpgradeSource;

/// The request that asks the job for the previous version instead of a commit.
pub const ROLLBACK: &str = "rollback";
/// How long the job has to take a request before overlord takes it back: launchd throttles a respawn to 10 s.
pub const TAKE_SECONDS: u64 = 30;

/// One of the launch jobs' labels (`core`, `upgrade`) for the install this process runs in: every
/// plist carries `OVERLORD_LABEL_SUFFIX` (`.scratch` for `install --scratch`, empty for the live install).
pub fn job_label(env: &Env, name: &str) -> String {
    format!(
        "io.spare-cycles.overlord.{name}{}",
        env.raw("OVERLORD_LABEL_SUFFIX").unwrap_or("")
    )
}

/// This user's launchd domain, where the three launch sessions live.
pub fn launchd_domain() -> String {
    format!("gui/{}", rustix::process::getuid().as_raw())
}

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
    /// macOS: the upgrade `LaunchAgent` `label`, its files under `<state>/upgrade`, its log `<state>/logs/upgrade.log`.
    Launchd { state: PathBuf, label: String },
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
    /// own install). The launchd job lives under the state dir `env` names.
    pub fn of(source: UpgradeSource, env: &Env) -> Result<Option<UpgradeJob>, Error> {
        Ok(match source {
            UpgradeSource::Launchd => Some(UpgradeJob::Launchd {
                state: StateDir::resolve(env)?.path().to_path_buf(),
                label: job_label(env, "upgrade"),
            }),
            UpgradeSource::Apt => Some(UpgradeJob::Apt {
                dir: PathBuf::from(APT_DIR),
            }),
            UpgradeSource::Stack => Some(UpgradeJob::Stack {
                dir: PathBuf::from(STACK_DIR),
            }),
            UpgradeSource::Container | UpgradeSource::Host => None,
        })
    }

    /// Where a request waits for the job.
    pub fn queue(&self) -> PathBuf {
        match self {
            UpgradeJob::Launchd { state, .. } => state.join("upgrade/queue"),
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("queue")
            }
        }
    }

    /// Where a request is written before its rename into the queue. launchd starts its job on any entry of the queue,
    /// so its staging stays outside it; on apt only `queue/` is overlord's, and the path unit watches `request` alone.
    fn staging(&self) -> PathBuf {
        match self {
            UpgradeJob::Launchd { state, .. } => state.join("upgrade/request.tmp"),
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("queue/request.tmp")
            }
        }
    }

    /// Where overlord takes back a request nobody took, before removing it.
    fn withdrawn(&self) -> PathBuf {
        match self {
            UpgradeJob::Launchd { state, .. } => state.join("upgrade/request.withdrawn"),
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("queue/request.withdrawn")
            }
        }
    }

    /// `<epoch> <request> <exit code>` of the job's last finished run.
    pub fn last(&self) -> PathBuf {
        match self {
            UpgradeJob::Launchd { state, .. } => state.join("upgrade/last"),
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("last")
            }
        }
    }

    /// The job's output: appended by launchd (`StandardOutPath`), one run's by systemd (`StandardOutput=truncate:`).
    pub fn log(&self) -> PathBuf {
        match self {
            UpgradeJob::Launchd { state, .. } => state.join("logs/upgrade.log"),
            UpgradeJob::Apt { dir } | UpgradeJob::Stack { dir } | UpgradeJob::MacNode { dir } => {
                dir.join("upgrade.log")
            }
        }
    }

    /// What a person runs to see why the job did not run.
    pub fn check_command(&self) -> String {
        match self {
            UpgradeJob::Launchd { label, .. } => {
                format!("launchctl print {}/{label}", launchd_domain())
            }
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
            UpgradeJob::Launchd { .. } => "packaging/macos/install (Overlord.app's installer)",
            UpgradeJob::Apt { .. } => "as root: systemctl enable --now overlord-upgrade.path",
            UpgradeJob::Stack { .. } => {
                "overlord-ansible's stack play, or as root on the host: systemctl enable --now overlord-stack-follow.path"
            }
            UpgradeJob::MacNode { .. } => "overlord-mac-node install",
        }
    }

    /// Where the job runs, as the notices and the pin say it.
    pub fn place(&self) -> &'static str {
        match self {
            UpgradeJob::Launchd { .. } | UpgradeJob::MacNode { .. } => "on the Mac",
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

/// What a hand-off waits with: the clock it sleeps on, the `launchctl` it asks once a launchd request was not taken,
/// and the job.
#[derive(Debug, Clone, Copy)]
pub struct HandoffOptions<'a> {
    pub clock: &'a dyn Clock,
    pub launchctl: &'a dyn Exec,
    pub take_seconds: u64,
    pub job: &'a UpgradeJob,
}

/// Whether `request` is one the job takes: a release version (`X.Y.Z`), or `rollback`.
pub fn is_request(request: &str) -> bool {
    request == ROLLBACK || SemVer::parse(request).is_some()
}

/// Ask the job for `request` (a release version, or `rollback`): queue it and wait for the job to take it. One nobody
/// takes within `take_seconds` is taken back; launchd's own view of its job says why, and the apt unit's check is named.
pub async fn hand_off(request: &str, opts: HandoffOptions<'_>) -> Result<Handoff, Error> {
    if !is_request(request) {
        return Err(Error::refused(format!(
            "not a release version (X.Y.Z) nor {ROLLBACK}: {request}"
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
    let label = match opts.job {
        UpgradeJob::Launchd { label, .. } => label,
        UpgradeJob::Apt { .. } => {
            return Ok(Handoff::NotTaken(format!(
                "the upgrade unit {APT_UNIT}.path did not start {APT_UNIT}.service within {}s; `{}` says why, and {} enables it",
                opts.take_seconds,
                opts.job.check_command(),
                opts.job.repair()
            )));
        }
        UpgradeJob::Stack { .. } => {
            return Ok(Handoff::NotTaken(format!(
                "the host's upgrade unit {STACK_UNIT}.path did not start {STACK_UNIT}.service within {}s; on the host, `{}` says why, and {} enables it",
                opts.take_seconds,
                opts.job.check_command(),
                opts.job.repair()
            )));
        }
        UpgradeJob::MacNode { .. } => {
            return Ok(Handoff::NotTaken(format!(
                "the Mac's upgrade job {MAC_NODE_FOLLOW_LABEL} did not take the request within {}s; on the Mac, `{}` says why, and `{}` installs it",
                opts.take_seconds,
                opts.job.check_command(),
                opts.job.repair()
            )));
        }
    };
    let target = format!("{}/{label}", launchd_domain());
    let printed = opts
        .launchctl
        .run_async(&Call::new(["launchctl", "print", target.as_str()]))
        .await;
    Ok(Handoff::NotTaken(not_taken(
        label,
        printed.code,
        &format!("{}{}", printed.out, printed.err),
        opts.take_seconds,
    )))
}

static STATE_LINE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*((?:state|runs|last exit code) = .*)$").ok());
static SPACES: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\s+").ok());

/// Why the launchd job did not take a request, from `launchctl print`'s exit code and output, in launchctl's words.
fn not_taken(label: &str, code: i32, output: &str, take_seconds: u64) -> String {
    let said = SPACES.as_ref().map_or_else(
        || output.to_owned(),
        |re| re.replace_all(output, " ").trim().to_owned(),
    );
    if said.contains("Could not find service") {
        return format!(
            "the upgrade job {label} is not loaded (launchctl: {said}); run Overlord.app's installer (packaging/macos/install)"
        );
    }
    let late = format!("the upgrade job {label} did not take the request within {take_seconds}s");
    if code != 0 {
        let said = if said.is_empty() { "no output" } else { &said };
        return format!("{late}, and launchctl print failed (exit {code}): {said}");
    }
    let state: Vec<&str> = STATE_LINE.as_ref().map_or_else(Vec::new, |re| {
        re.captures_iter(output)
            .filter_map(|c| c.get(1).map(|m| m.as_str()))
            .collect()
    });
    let shown = if state.is_empty() {
        said
    } else {
        state.join(", ")
    };
    format!("{late} (launchctl: {shown})")
}

/// The job's last finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastResult {
    pub ts: i64,
    /// The request the run was for: a release version, or `rollback`.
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

    use overlord_core::exec::{FakeExec, Ran};

    use super::*;

    const VERSION: &str = "0.4.0";
    const LABEL: &str = "io.spare-cycles.overlord.upgrade";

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

    fn env(suffix: Option<&str>) -> Env {
        let env = Env::empty().with("HOME", "/nonexistent");
        match suffix {
            Some(s) => env.with("OVERLORD_LABEL_SUFFIX", s),
            None => env,
        }
    }

    fn launchd(state: &std::path::Path, env: &Env) -> UpgradeJob {
        UpgradeJob::Launchd {
            state: state.to_owned(),
            label: job_label(env, "upgrade"),
        }
    }

    fn opts<'a>(clock: &'a dyn Clock, lc: &'a dyn Exec, job: &'a UpgradeJob) -> HandoffOptions<'a> {
        HandoffOptions {
            clock,
            launchctl: lc,
            take_seconds: TAKE_SECONDS,
            job,
        }
    }

    #[tokio::test]
    async fn queues_the_request_and_returns_once_the_job_takes_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().to_owned();
        let queued = state.join("upgrade/queue/request");
        let taken = state.join("upgrade/taken");
        let (q, t) = (queued.clone(), taken.clone());
        let clock = StepClock::new(move || {
            if q.exists() {
                std::fs::rename(&q, &t).unwrap();
            }
        });
        let lc = FakeExec::new();
        let job = launchd(&state, &env(None));
        let out = hand_off(VERSION, opts(&clock, &lc, &job)).await.unwrap();
        assert_eq!(out, Handoff::Taken);
        assert_eq!(
            std::fs::read_to_string(&taken).unwrap(),
            format!("{VERSION}\n")
        );
        assert!(lc.calls().is_empty());
    }

    #[tokio::test]
    async fn withdraws_a_request_nobody_took_and_says_what_launchd_says() {
        let dir = tempfile::tempdir().unwrap();
        let clock = StepClock::new(|| {});
        let lc = FakeExec::new().otherwise(Ran::ok(
            "\tstate = not running\n\truns = 0\n\tlast exit code = 1\n",
        ));
        let job = launchd(dir.path(), &env(None));
        let out = hand_off(VERSION, opts(&clock, &lc, &job)).await.unwrap();
        assert_eq!(
            out,
            Handoff::NotTaken(format!(
                "the upgrade job {LABEL} did not take the request within 30s (launchctl: state = not running, runs = 0, last exit code = 1)"
            ))
        );
        assert!((*clock.slept.lock().unwrap() - 30.0).abs() < 1e-9);
        assert!(!dir.path().join("upgrade/queue/request").exists());
        assert!(!dir.path().join("upgrade/request.withdrawn").exists());
        let calls = lc.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].argv[..2], ["launchctl", "print"]);
        assert!(calls[0].argv[2].starts_with("gui/"));
        assert!(calls[0].argv[2].ends_with(&format!("/{LABEL}")));
    }

    #[tokio::test]
    async fn names_the_installer_when_the_job_is_not_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let lc = FakeExec::new().otherwise(Ran {
            code: 113,
            ..Ran::ok(format!(
                "Could not find service \"{LABEL}\" in domain for user gui: 501\n"
            ))
        });
        let job = launchd(dir.path(), &env(None));
        let clock = StepClock::new(|| {});
        let out = hand_off(ROLLBACK, opts(&clock, &lc, &job)).await.unwrap();
        let Handoff::NotTaken(why) = out else {
            panic!("taken")
        };
        assert!(why.contains("packaging/macos/install"), "{why}");
    }

    #[tokio::test]
    async fn asks_after_the_scratch_installs_own_job() {
        let dir = tempfile::tempdir().unwrap();
        let lc = FakeExec::new().otherwise(Ran::ok(""));
        let job = launchd(dir.path(), &env(Some(".scratch")));
        let clock = StepClock::new(|| {});
        let out = hand_off(VERSION, opts(&clock, &lc, &job)).await.unwrap();
        let Handoff::NotTaken(why) = out else {
            panic!("taken")
        };
        assert!(
            why.contains(&format!("{LABEL}.scratch did not take")),
            "{why}"
        );
        assert!(lc.calls()[0].argv[2].ends_with("/io.spare-cycles.overlord.upgrade.scratch"));
    }

    #[tokio::test]
    async fn refuses_a_request_that_is_neither_a_version_nor_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let job = launchd(dir.path(), &env(None));
        let (clock, lc) = (StepClock::new(|| {}), FakeExec::new());
        let err = hand_off("main", opts(&clock, &lc, &job)).await.unwrap_err();
        assert!(err.message().contains("not a release version"));
        assert!(!dir.path().join("upgrade/queue/request").exists());
    }

    #[tokio::test]
    async fn the_apt_unit_takes_the_request_from_its_queue_and_stages_it_inside_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let job = UpgradeJob::Apt {
            dir: dir.path().to_owned(),
        };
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
        let lc = FakeExec::new();
        let out = hand_off(VERSION, opts(&clock, &lc, &job)).await.unwrap();
        assert_eq!(out, Handoff::Taken);
        assert_eq!(
            std::fs::read_to_string(&taken).unwrap(),
            format!("{VERSION}\n")
        );
        assert!(lc.calls().is_empty());
        assert!(!dir.path().join("queue/request.tmp").exists());
    }

    #[tokio::test]
    async fn an_apt_request_nobody_took_is_withdrawn_and_names_the_path_unit() {
        let dir = tempfile::tempdir().unwrap();
        let job = UpgradeJob::Apt {
            dir: dir.path().to_owned(),
        };
        let (clock, lc) = (StepClock::new(|| {}), FakeExec::new());
        let out = hand_off(VERSION, opts(&clock, &lc, &job)).await.unwrap();
        assert_eq!(
            out,
            Handoff::NotTaken(
                "the upgrade unit overlord-upgrade.path did not start overlord-upgrade.service within 30s; \
                 `systemctl status overlord-upgrade.path overlord-upgrade.service` says why, and \
                 as root: systemctl enable --now overlord-upgrade.path enables it"
                    .to_owned()
            )
        );
        assert!(lc.calls().is_empty());
        let left: Vec<_> = std::fs::read_dir(dir.path().join("queue"))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn each_source_names_its_job_and_its_files() {
        let env = env(None).with("OVERLORD_STATE_DIR", "/s");
        let mac = UpgradeJob::of(UpgradeSource::Launchd, &env)
            .unwrap()
            .unwrap();
        assert_eq!(
            (mac.queue(), mac.last(), mac.log(), mac.place()),
            (
                PathBuf::from("/s/upgrade/queue"),
                PathBuf::from("/s/upgrade/last"),
                PathBuf::from("/s/logs/upgrade.log"),
                "on the Mac"
            )
        );
        assert!(mac.check_command().ends_with(&format!("/{LABEL}")));
        let apt = UpgradeJob::of(UpgradeSource::Apt, &env).unwrap().unwrap();
        assert_eq!(
            (apt.queue(), apt.last(), apt.log(), apt.place()),
            (
                PathBuf::from("/var/lib/overlord-upgrade/queue"),
                PathBuf::from("/var/lib/overlord-upgrade/last"),
                PathBuf::from("/var/lib/overlord-upgrade/upgrade.log"),
                "on the server"
            )
        );
        let stack = UpgradeJob::of(UpgradeSource::Stack, &env).unwrap().unwrap();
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
            assert_eq!(UpgradeJob::of(none, &env).unwrap(), None);
        }
    }

    #[test]
    fn reads_the_jobs_last_line() {
        let dir = tempfile::tempdir().unwrap();
        let job = UpgradeJob::Apt {
            dir: dir.path().to_owned(),
        };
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
        assert_eq!(last_result(&job).unwrap().target, "rollback");
        std::fs::write(&last, "garbage\n").unwrap();
        assert_eq!(last_result(&job), None);
    }
}
