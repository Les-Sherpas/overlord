//! overlordd's sessions' children: its own [`Supervisor`], kept in the store (`session-host.json`), one overlordd per
//! state dir. [`Hosting::load`] takes the store's lock, drops the forms the previous children raised, reads the store
//! and reaps the children a previous overlordd left running; [`Hosting::resume`] relaunches the stored sessions, once
//! the API listens (an omp child connects to `/api/mcp` once, at its start); [`Hosting::close`] stops every child at
//! once, keeping each for the next start. An upgrade's restart stops them at their quiet point first
//! ([`Supervisor::quiesce`]).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use overlord_core::state::{StateDir, open_lock_file};
use overlord_core::{Clock, Env, Error, SystemClock};
use overlord_db::Db;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::backend::{AskSink, Backend};
use super::on_runtime::OnRuntime;
use super::owner_review::{self, ReviewSink};
use super::supervisor::process::{OsProcesses, Processes};
use super::supervisor::{AccessOverlays, LogFn, SessionRecords, Supervisor, SupervisorOptions};
use crate::daemon::events::DaemonEvents;
use crate::locks::lock;
use crate::mesh::Mesh;
use crate::omp::daemon_dir;
use crate::session_access::overlays_for_spawn;
use crate::store::asks::StoreAsks;
use crate::store::sessions::no_record;

/// How often a child whose restart delay elapsed is started again.
pub const TICK: Duration = Duration::from_millis(250);
/// How long [`Hosting::load`] retries a held store lock, and how often: a flock lives on the open file description, so
/// an overlordd that just ended keeps it alive through a child forked meanwhile until that child's `exec` closes it.
const CLAIM_PATIENCE: Duration = Duration::from_secs(1);
const CLAIM_STEP: Duration = Duration::from_millis(20);
/// How long overlordd waits, after an upgrade's stop ([`Supervisor::quiesce`]), for the restart that stop announced
/// (`overlord upgrade --apply` kickstarts the core job at once): past it, [`Hosting::quiesce_lapsed`] resolves and
/// overlordd exits by itself, so its supervisor starts it again and the boot resumes the sessions the stop left stopped.
pub const QUIESCE_GRACE: Duration = Duration::from_secs(120);

/// What the hosting needs.
pub struct HostingOptions {
    /// The kept entries (`session-host.json`); its lock is `<store>.lock`.
    pub store: PathBuf,
    /// The environment every child starts from.
    pub env: Env,
    pub clock: Arc<dyn Clock>,
    /// Where the children's forms go; `None`: each is cancelled at once.
    pub asks: Option<Arc<dyn AskSink>>,
    pub log: LogFn,
    /// How the children are spawned and signalled.
    pub processes: Arc<dyn Processes>,
    /// The children's access overlays, rebuilt at each start on a stored spec; `None`: the stored ones stand.
    pub access: Option<AccessOverlays>,
    /// Each child held to its `sessions` row ([`SessionRecords`]); `None`: no row is read.
    pub records: Option<SessionRecords>,
    /// The daemon's event bus, handed to its supervisor: what a child reports wakes the passes that weigh it
    /// ([`crate::daemon::events`]). `None`: nothing is published (a node's own hosting).
    pub events: Option<Arc<DaemonEvents>>,
    pub(crate) review_sink: Option<ReviewSink>,
}

impl std::fmt::Debug for HostingOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostingOptions")
            .field("store", &self.store)
            .field("clock", &self.clock)
            .field("asks", &self.asks)
            .finish_non_exhaustive()
    }
}

impl HostingOptions {
    /// overlordd's: the state dir's store, the system clock, an `info` event per log line, the forms its children raise
    /// kept on `db` ([`StoreAsks`]), each resumed child's access rebuilt from the settings on `access_db`, and the
    /// session rows each child is held to on `sessions_db`, each a handle of its own (the supervisor asks the last two
    /// under its state lock, so neither shares a lock with anything else). `events` is the daemon's bus, handed to its
    /// supervisor.
    pub fn for_daemon(
        env: &Env,
        db: Db,
        access_db: Db,
        sessions_db: Db,
        events: Arc<DaemonEvents>,
    ) -> Result<HostingOptions, Error> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let access_db = Mutex::new(access_db);
        let access_env = env.clone();
        let access: AccessOverlays = Arc::new(move |spawn_env| {
            overlays_for_spawn(&lock(&access_db), &access_env, spawn_env)
        });
        let sessions_db = Arc::new(Mutex::new(sessions_db));
        let records = records_on(Arc::clone(&sessions_db));
        let review_db = Arc::clone(&sessions_db);
        let review_sink = ReviewSink::new(move |owner, request, receipt, now| {
            owner_review::save(&lock(&review_db), owner, request, receipt, now)
        })
        .with_admission(move |owner, request, run_id, now| {
            crate::merge::slots::admit_owner_review(
                &lock(&sessions_db),
                owner,
                request,
                run_id,
                now,
            )
        });
        Ok(HostingOptions {
            store: StateDir::resolve(env)?.session_host_store(),
            env: env.clone(),
            clock: Arc::clone(&clock),
            asks: Some(Arc::new(StoreAsks::new(db, clock))),
            log: Arc::new(|line: &str| tracing::info!("{line}")),
            processes: Arc::new(OsProcesses),
            access: Some(access),
            records: Some(records),
            events: Some(events),
            review_sink: Some(review_sink),
        })
    }

    /// A node's (`overlord daemon --node`): the node's state dir's store, the system clock, an `info` event per log
    /// line, and no db: a form a child raises is cancelled at once (the node has no ask store; carrying forms to the
    /// central is a later layer), each child keeps the access its spec stored, and every stored entry is resumed (the
    /// nodes' sessions are the central's rows, which a node does not hold).
    pub fn for_node(env: &Env) -> Result<HostingOptions, Error> {
        Ok(HostingOptions {
            store: StateDir::resolve(env)?.session_host_store(),
            env: env.clone(),
            clock: Arc::new(SystemClock),
            asks: None,
            log: Arc::new(|line: &str| tracing::info!("{line}")),
            processes: Arc::new(OsProcesses),
            access: None,
            records: None,
            events: None,
            review_sink: None,
        })
    }
}

/// The `sessions` rows of `db` as [`SessionRecords`]: the workspace and session a spawn environment names
/// (`OVERLORD_KEY`, `OVERLORD_SESSION`) and why its row does not hold ([`no_record`]); an environment naming neither is
/// no workspace session, and holds.
pub fn records_on(db: Arc<Mutex<Db>>) -> SessionRecords {
    Arc::new(move |spawn_env| {
        let (Some(key), Some(session)) = (
            spawn_env.get("OVERLORD_KEY").filter(|v| !v.is_empty()),
            spawn_env.get("OVERLORD_SESSION").filter(|v| !v.is_empty()),
        ) else {
            return Ok(None);
        };
        no_record(&lock(&db), key, session)
    })
}

/// The original open file description of a locked sessions store. Never unlock while borrowers are running.
pub(crate) struct StoreLease {
    store: PathBuf,
    file: Arc<File>,
}

impl StoreLease {
    pub(crate) async fn claim(store: PathBuf) -> Result<Self, Error> {
        let file = Arc::new(claim_store(&store).await?);
        Ok(Self { store, file })
    }
}

/// overlordd's children, from its boot to its stop.
pub struct Hosting {
    /// Every op on overlordd's own runtime ([`OnRuntime`]): the API's, the passes', and the verbs', whose runtimes end
    /// with them.
    pub rpc: Arc<dyn Backend>,
    /// overlordd's peer on its sessions' omp mesh: the supervisor's notices go through it, and the mesh bridge
    /// ([`crate::mesh_bridge`]) reads the sessions on it.
    pub mesh: Arc<Mesh>,
    supervisor: Supervisor,
    clock: Arc<dyn Clock>,
    log: LogFn,
    /// The loaded sessions [`Hosting::resume`] relaunches.
    to_resume: Mutex<Vec<String>>,
    tick: Mutex<Option<JoinHandle<()>>>,
    /// Held while this host runs and by any native verb worker that still runs after shutdown.
    store_lock: Arc<File>,
}

impl std::fmt::Debug for Hosting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hosting")
            .field("rpc", &self.rpc)
            .field("supervisor", &self.supervisor)
            .finish_non_exhaustive()
    }
}

impl Hosting {
    /// overlordd's boot, before its API binds: the store's lock (refused while another overlordd holds it, before
    /// anything is reaped), the previous children's forms dropped (`gone(None)`: a relaunched child does not hold its
    /// predecessor's forms), the store read and its orphans reaped. Nothing is relaunched yet.
    pub async fn load(opts: HostingOptions) -> Result<Hosting, Error> {
        let lease = StoreLease::claim(opts.store.clone()).await?;
        Self::load_claimed(opts, &lease).await
    }

    /// The central already holds this store from before boot and keeps it through runtime teardown.
    pub(crate) async fn load_claimed(
        opts: HostingOptions,
        lease: &StoreLease,
    ) -> Result<Hosting, Error> {
        if opts.store != lease.store {
            return Err(Error::internal(
                "session hosting requires the lock for its own store",
            ));
        }
        if let Some(asks) = &opts.asks {
            asks.gone(None);
        }
        let mesh = Arc::new(Mesh::new(
            daemon_dir(&opts.env),
            opts.store.parent().unwrap_or(Path::new("/")),
            Arc::clone(&opts.clock),
        ));
        let irc: Arc<dyn crate::mesh::Irc> = Arc::<Mesh>::clone(&mesh);
        let tmp_root = opts
            .store
            .parent()
            .map(|state| state.join(crate::rpc::supervisor::tmpdir::ROOT_NAME));
        let compact_timeout = {
            #[allow(
                clippy::as_conversions,
                clippy::cast_sign_loss,
                reason = "a whole number of seconds, refused below 1 when it is set"
            )]
            let seconds = crate::config::daemon::daemon_number(
                &opts.env,
                crate::config::daemon::COMPACT_TIMEOUT,
                crate::config::daemon::COMPACT_TIMEOUT_DEFAULT,
            )
            .unwrap_or(crate::config::daemon::COMPACT_TIMEOUT_DEFAULT)
            .max(1) as u64;
            Duration::from_secs(seconds)
        };
        let hibernate_after = {
            let minutes = crate::config::daemon::hibernate_after_minutes(&opts.env)
                .unwrap_or(crate::config::daemon::HIBERNATE_AFTER_DEFAULT);
            u64::try_from(minutes)
                .ok()
                .filter(|m| *m > 0)
                .map(|m| Duration::from_secs(m.saturating_mul(60)))
        };
        let supervisor = Supervisor::new(SupervisorOptions {
            env: opts.env,
            clock: Arc::clone(&opts.clock),
            store: Some(opts.store),
            asks: opts.asks,
            log: Arc::clone(&opts.log),
            processes: opts.processes,
            irc: Some(irc),
            on_exit: None,
            access: opts.access,
            tmp_root,
            records: opts.records,
            compact_timeout,
            events: opts.events,
            hibernate_after,
        });
        if let Some(sink) = opts.review_sink {
            supervisor.set_review_sink(sink)?;
        }
        let to_resume = supervisor.load_stored().await;
        let rpc: Arc<dyn Backend> = Arc::new(OnRuntime::new(
            Arc::new(supervisor.clone()),
            Handle::current(),
        ));
        Ok(Hosting {
            rpc,
            mesh,
            supervisor,
            clock: opts.clock,
            log: opts.log,
            to_resume: Mutex::new(to_resume),
            tick: Mutex::new(None),
            store_lock: Arc::clone(&lease.file),
        })
    }

    /// Admit each native verb against this exact lock, without keeping it alive in the idle router.
    pub(crate) fn store_lock(&self) -> Weak<File> {
        Arc::downgrade(&self.store_lock)
    }

    /// Install the node's verified receipt relay before any child is resumed.
    pub(crate) fn set_review_sink(&self, sink: ReviewSink) -> Result<(), Error> {
        self.supervisor.set_review_sink(sink)
    }

    /// Relaunch the loaded sessions on their session files (`--resume`; an interrupted turn continues) and start the
    /// restart tick. overlordd calls it once its API listens; a second call relaunches nothing.
    pub async fn resume(&self) {
        let sessions = std::mem::take(&mut *lock(&self.to_resume));
        if !sessions.is_empty() {
            (self.log)(&format!("overlordd: resuming {}", sessions.join(", ")));
        }
        self.supervisor.resume(&sessions).await;
        let mut tick = lock(&self.tick);
        if tick.is_none() {
            *tick = Some(spawn_tick(self.supervisor.clone(), Arc::clone(&self.clock)));
        }
    }

    /// Drop `session` for good: out of what [`Hosting::resume`] relaunches and out of the supervisor and its store
    /// ([`Supervisor::forget`]), whether or not a stop reached its child. False when neither held it.
    pub fn forget(&self, session: &str) -> bool {
        let queued = {
            let mut to_resume = lock(&self.to_resume);
            let before = to_resume.len();
            to_resume.retain(|s| s != session);
            to_resume.len() != before
        };
        self.supervisor.forget(session) || queued
    }

    /// overlordd stopping (SIGTERM, a failed start): every child stopped at once, each kept in the store for the next
    /// start. Again, it stops nothing more.
    pub async fn close(&self) {
        let tick = lock(&self.tick).take();
        if let Some(tick) = tick {
            tick.abort();
        }
        self.supervisor.shutdown().await;
    }

    /// Resolves [`QUIESCE_GRACE`] on the clock after an upgrade's stop completed ([`Supervisor::quiesced`]); never
    /// before one. overlordd's `serve` stops on it as on SIGTERM: an upgrade whose restart never came (the kickstart
    /// failed, `--apply` died) does not leave overlordd up with its sessions stopped and every start refused.
    pub async fn quiesce_lapsed(&self) {
        self.supervisor.quiesced().await;
        self.clock.sleep(QUIESCE_GRACE).await;
    }

    /// Resolves once the user asked overlordd to restart (`POST /api/restart`, [`Supervisor::request_restart`]). overlordd's
    /// `serve` stops on it as on SIGTERM and exits; its supervisor (the
    /// container's restart policy) starts it again, and the boot resumes the sessions.
    pub async fn restart_requested(&self) {
        self.supervisor.restart_requested().await;
    }
}

/// Take `store`'s lock (`<store>.lock`), retried for [`CLAIM_PATIENCE`]; refused while another overlordd holds it.
async fn claim_store(store: &Path) -> Result<File, Error> {
    let mut path = store.as_os_str().to_owned();
    path.push(".lock");
    let path = PathBuf::from(path);
    let file = open_lock_file(&path)?;
    let deadline = std::time::Instant::now() + CLAIM_PATIENCE;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        if std::time::Instant::now() >= deadline {
            return Err(Error::refused(format!(
                "another overlordd hosts the sessions of {}: {} is held",
                store.display(),
                path.display()
            )));
        }
        tokio::time::sleep(CLAIM_STEP).await;
    }
}

/// The tick loop: every `TICK` on `clock`, a `tick()` of its own (one that hangs in a handshake never holds the next).
fn spawn_tick(supervisor: Supervisor, clock: Arc<dyn Clock>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            clock.sleep(TICK).await;
            let supervisor = supervisor.clone();
            tokio::spawn(async move { supervisor.tick().await });
        }
    })
}
