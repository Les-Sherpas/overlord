//! `overlord daemon`, the long-lived process (overlordd's role), and the runtime its loops and its API run in. The
//! boot loop and its slots are [`boot`], the other loops [`loops`], what fills the slots [`compose`]; each later layer
//! adds its parts there.
//!
//! An API that cannot bind ends the daemon non-zero, so its supervisor starts it again, where a daemon without its API
//! would run on and look healthy to its supervisor. SIGTERM or SIGINT stops the sessions' children at once (kept for the next
//! start), then the loops once they end their pass, waiting at most [`LOOP_GRACE`].

pub mod boot;
pub mod compose;
pub mod events;
pub mod fds;
pub mod loops;
pub mod restart;

use std::future::IntoFuture;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use overlord_core::clock::{Clock, SystemClock};
use overlord_core::state::{StateDir, api_port};
use overlord_core::version::{read_pin, version_file};
use overlord_core::{Env, Error};
use overlord_db::Db;
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

use self::boot::{BootLoop, JobsPass, OpenSwarm, PassName, Startup};
use self::compose::{Parts, Runtime};
use self::events::DaemonEvents;
use self::loops::{Consumer, CronListener, CronTick, EventsLoop, consumer_name, hostname};
use crate::api::{VerbAdmission, VerbIntake};
use crate::config::daemon::JOB_CONSUMERS_DEFAULT;
use crate::cron::scheduler::{CronScheduler, FireDeps, reconcile};
use crate::jobs::queue::ClaimFilter;
use crate::jobs::{JobDeps, JobTables};
use crate::memory::hooks::MemoryHooks;
use crate::notice::RpcNotify;
use crate::rpc::backend::Backend;
use crate::rpc::hosting::{Hosting, HostingOptions, StoreLease};
use crate::swarm::Swarm;
use crate::swarm::hooks::Hooks;

/// Opens one handle of the state dir's db; each loop and each pass takes its own.
type OpenDb = Arc<dyn Fn() -> Result<Db, Error> + Send + Sync>;

/// How long shutdown waits for the loops to end their pass; a container's runtime kills it 10 s after its SIGTERM by default.
pub const LOOP_GRACE: Duration = Duration::from_secs(5);

/// A loop's wake channel: whoever holds a clone can make the loop run its next pass now instead of at its interval.
/// A wake while the pass runs is kept, so the loop runs once more right after.
#[derive(Clone, Debug, Default)]
pub struct Wake(Arc<Notify>);

impl Wake {
    pub fn new() -> Wake {
        Wake::default()
    }

    pub fn wake(&self) {
        self.0.notify_one();
    }

    async fn woken(&self) {
        self.0.notified().await;
    }
}

/// The daemon's stop, as a loop sees it: set once shutdown begins. Given to
/// [`Loop::started`], so a pass that blocks (a consumer's claim poll) ends its wait early.
#[derive(Clone, Debug)]
pub struct Stop(watch::Receiver<bool>);

impl Stop {
    /// Whether shutdown has begun.
    pub fn is_set(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolves when shutdown starts, for a loop that spends its pass listening.
    pub(crate) async fn stopped(&self) {
        stopped(&mut self.0.clone()).await;
    }
}

/// One background loop of the daemon: a pass at boot, then one every `interval`, or sooner when woken. `interval` is
/// read after every pass, so a pass chooses the wait that follows it.
pub trait Loop: Send {
    fn name(&self) -> &str;
    fn interval(&self) -> Duration;
    /// The channel other parts of the daemon wake it through; none by default.
    fn wake(&self) -> Option<Wake> {
        None
    }
    /// The loop was woken, not reached by its own interval. A loop whose wake can carry no work (the boot loop's bus:
    /// `Notify` keeps one permit, so an event a round already ran wakes it once more) tells its next `pass` so, and
    /// that pass may then wait instead of doing what its interval would have asked for. Nothing by default.
    fn woken(&mut self) {}
    /// Called once before the first pass with the daemon's stop; nothing by default.
    fn started(&mut self, _stop: Stop) {}
    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// The daemon's runtime: its loops, its clock, and the API it serves.
pub struct Daemon {
    clock: Arc<dyn Clock>,
    loops: Vec<Box<dyn Loop>>,
    verb_intake: Option<VerbIntake>,
}

impl std::fmt::Debug for Daemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.loops.iter().map(|l| l.name()).collect();
        f.debug_struct("Daemon")
            .field("clock", &self.clock)
            .field("loops", &names)
            .finish_non_exhaustive()
    }
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
    // An error means the sender is gone, which only happens once `run` returns: stopped either way.
    let _ = stop.wait_for(|stop| *stop).await;
}

async fn woken(wake: Option<&Wake>) {
    match wake {
        Some(wake) => wake.woken().await,
        None => std::future::pending().await,
    }
}

async fn run_loop(mut each: Box<dyn Loop>, clock: Arc<dyn Clock>, mut stop: watch::Receiver<bool>) {
    let wake = each.wake();
    each.started(Stop(stop.clone()));
    while !*stop.borrow() {
        each.pass().await;
        if *stop.borrow() {
            break;
        }
        let mut by_wake = false;
        tokio::select! {
            () = stopped(&mut stop) => break,
            () = clock.sleep(each.interval()) => {}
            () = woken(wake.as_ref()) => by_wake = true,
        }
        if by_wake {
            each.woken();
        }
    }
}

impl Daemon {
    pub fn new(clock: Arc<dyn Clock>) -> Daemon {
        Daemon {
            clock,
            loops: Vec::new(),
            verb_intake: None,
        }
    }

    pub fn add_loop(&mut self, each: Box<dyn Loop>) {
        self.loops.push(each);
    }

    /// Run every loop and serve `router` on `api` until `shutdown` resolves; then stop the server and let each loop
    /// end its pass, waiting at most [`LOOP_GRACE`] (real time: shutdown is not a test-clock wait). A loop or the
    /// server that ends before then is a fault: the rest stops the same way, and the daemon answers the error that
    /// names it, so its supervisor starts it again.
    pub async fn run(
        self,
        api: Option<TcpListener>,
        router: Router,
        shutdown: impl Future<Output = ()> + Send,
    ) -> Result<(), Error> {
        let (stop, watcher) = watch::channel(false);
        let mut loops = JoinSet::new();
        for each in self.loops {
            loops.spawn(run_loop(each, Arc::clone(&self.clock), watcher.clone()));
        }
        let mut server = api.map(|listener| {
            let mut watcher = watcher.clone();
            tokio::spawn(
                axum::serve(listener, router)
                    .with_graceful_shutdown(async move { stopped(&mut watcher).await })
                    .into_future(),
            )
        });
        tokio::pin!(shutdown);
        let mut server_ended = false;
        let fault = tokio::select! {
            () = &mut shutdown => None,
            Some(ended) = loops.join_next() => Some(match ended {
                Ok(()) => "a loop ended before the stop".to_owned(),
                Err(e) => format!("a loop failed: {e}"),
            }),
            ended = async {
                match server.as_mut() {
                    Some(handle) => handle.await,
                    None => std::future::pending().await,
                }
            } => {
                server_ended = true;
                Some(match ended {
                    Ok(Ok(())) => "the api server ended before the stop".to_owned(),
                    Ok(Err(e)) => format!("the api server stopped with: {e}"),
                    Err(e) => format!("the api server failed: {e}"),
                })
            }
        };
        if server_ended {
            server = None;
        }
        // A fault can end the run without executing the normal stop future.
        if let Some(intake) = &self.verb_intake {
            intake.close();
        }
        // Every receiver is alive until the tasks above end: the send cannot fail before then.
        let _ = stop.send(true);
        // One deadline for the loops and the server together: shutdown never takes longer than the grace.
        let deadline = tokio::time::Instant::now() + LOOP_GRACE;
        drain_loops(&mut loops, deadline).await;
        if let Some(server) = server {
            stop_server(server, deadline).await;
        }
        fault.map_or(Ok(()), |why| {
            tracing::error!("overlordd: {why}");
            Err(Error::internal(format!("overlordd: {why}")))
        })
    }
}

/// Lets each loop end its pass until `deadline`, then aborts the ones still running.
async fn drain_loops(loops: &mut JoinSet<()>, deadline: tokio::time::Instant) {
    let ended = tokio::time::timeout_at(deadline, async {
        while loops.join_next().await.is_some() {}
    })
    .await;
    if ended.is_err() {
        tracing::info!("overlordd: a loop did not end its pass within the grace; stopping anyway");
        loops.abort_all();
    }
}

/// Waits for the stopped API server until `deadline`; how it ended is logged, never the daemon's answer.
async fn stop_server(
    server: tokio::task::JoinHandle<std::io::Result<()>>,
    deadline: tokio::time::Instant,
) {
    match tokio::time::timeout_at(deadline, server).await {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(e))) => tracing::info!("overlordd: api stopped with: {e}"),
        Ok(Err(e)) => tracing::info!("overlordd: api task failed: {e}"),
        Err(_) => tracing::info!("overlordd: api did not stop within the grace"),
    }
}

/// Resolves on the first SIGTERM or SIGINT (the daemon's stop).
pub(crate) fn signals() -> Result<impl Future<Output = ()> + Send, Error> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
    })
}

/// The API's listener, or why it cannot listen (logged, and the daemon's error).
async fn listen(env: &Env) -> Result<TcpListener, Error> {
    let port = api_port(env);
    let not_listening = |why: String| {
        tracing::info!("overlordd: api not listening: {why}");
        Error::internal(format!("overlordd: api not listening: {why}"))
    };
    // overlordd.json's `OVERLORD_API_HOST`, else the environment's: a malformed file leaves the API unbound.
    let host =
        crate::config::daemon::api_host(env).map_err(|e| not_listening(e.message().to_owned()))?;
    let port: u16 = port
        .parse()
        .map_err(|_| not_listening(format!("port {port:?} is not a port number")))?;
    if !["127.0.0.1", "::1", "localhost"].contains(&host.as_str()) {
        tracing::info!("api: listening on {host}, beyond loopback");
    }
    let listener = TcpListener::bind((host.as_str(), port))
        .await
        .map_err(|e| not_listening(format!("{host}:{port}: {e}")))?;
    let shown = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    tracing::info!("overlordd: api on http://{shown}:{port}/");
    Ok(listener)
}

/// The API overlordd serves, over its own swarm: the bearer token, the web app, the SPA, and the nodes' routes, whose
/// uplink registers each node into `rt.nodes`, the `Links` `rt.rpc` reaches a placed session through. One that cannot
/// build is the API not listening, as one that cannot bind.
pub(crate) fn api_router(
    rt: &Runtime,
    commit: Option<&str>,
    footprint_running: Option<crate::api::routes::panel::FootprintRunning>,
    lavish: Arc<crate::lavish::Lavish>,
    mcp_analytics: Option<Arc<posthog::mcp::McpAnalytics>>,
    admission: Option<VerbAdmission>,
) -> Result<crate::api::DaemonApp, Error> {
    (rt.open_swarm)()
        .and_then(|swarm| {
            crate::api::daemon_app(
                swarm,
                Arc::clone(&rt.rpc),
                commit,
                footprint_running,
                lavish,
                mcp_analytics,
                Arc::clone(&rt.nodes),
                admission,
            )
        })
        .map_err(|e| {
            let why = e.message().to_owned();
            tracing::info!("overlordd: api not listening: {why}");
            Error::internal(format!("overlordd: api not listening: {why}"))
        })
}

/// The runtime overlordd composes on: `local`, the hosting's session host, behind
/// [`Routed`](crate::rpc::remote::Routed), which reaches a session placed on a node over that node's uplink, and the
/// one [`Links`](crate::node::link::Links) holding the uplinks, shared by `Routed` and the API's uplink route
/// ([`api_router`]): a node that links is the node `node list` and `node spawn` see. `Links` keeps the placements on a
/// db handle of its own, and starts from what an earlier run left there.
pub(crate) fn runtime(
    env: &Env,
    clock: &Arc<dyn Clock>,
    open_db: &OpenDb,
    hooks: Arc<dyn Hooks>,
    local: Arc<dyn Backend>,
    events: Arc<DaemonEvents>,
) -> Result<Runtime, Error> {
    let state = StateDir::resolve(env)?;
    let nodes = crate::node::link::Links::new(
        Arc::clone(clock),
        shared(open_db()?),
        state.node_transcripts_dir(),
        Arc::new(crate::node::channel::CentralKey::load_or_create(
            &state.central_key_file(),
        )?),
    )?;
    let rpc: Arc<dyn Backend> =
        Arc::new(crate::rpc::remote::Routed::new(local, Arc::clone(&nodes)));
    let open_swarm: OpenSwarm = {
        let (open_db, env, clock, rpc, hooks) = (
            Arc::clone(open_db),
            env.clone(),
            Arc::clone(clock),
            Arc::clone(&rpc),
            Arc::clone(&hooks),
        );
        Arc::new(move || {
            let mut swarm = Swarm::of(open_db()?, &env, Arc::clone(&clock), Arc::clone(&rpc))?;
            swarm.hooks = Arc::clone(&hooks);
            Ok(swarm)
        })
    };
    Ok(Runtime {
        env: env.clone(),
        clock: Arc::clone(clock),
        events,
        rpc,
        nodes,
        open_db: Arc::clone(open_db),
        open_swarm,
        hooks,
    })
}

/// [`job_consumers`](crate::config::daemon::job_consumers), its default when the setting cannot be read.
fn consumer_count(env: &Env) -> usize {
    let count = crate::config::daemon::job_consumers(env).unwrap_or(JOB_CONSUMERS_DEFAULT);
    usize::try_from(count).unwrap_or_default()
}

/// A db handle behind the lock every loop shares with its passes.
fn shared(db: Db) -> Arc<Mutex<Db>> {
    Arc::new(Mutex::new(db))
}

/// One consumer's dependencies on its own db handle: each consumer connects its own.
fn job_deps(rt: &Runtime) -> Result<JobDeps, Error> {
    let db = shared((rt.open_db)()?);
    Ok(JobDeps {
        notify: Arc::new(RpcNotify::new(Arc::clone(&rt.rpc))),
        db,
        env: rt.env.clone(),
        clock: Arc::clone(&rt.clock),
        rpc: Arc::clone(&rt.rpc),
    })
}

/// The daemon's loops in `main`'s order: `cron`, `cron listener`, `restore`, the later layers' loops, then the
/// consumers. Answers the daemon and its consumer count.
fn compose_loops(
    rt: &Runtime,
    parts: Parts,
    tables: JobTables,
    scheduler: &CronScheduler,
) -> Result<(Daemon, usize), Error> {
    let mut daemon = Daemon::new(Arc::clone(&rt.clock));
    daemon.add_loop(Box::new(CronTick::new(
        scheduler.clone(),
        Arc::clone(&rt.clock),
    )));
    daemon.add_loop(Box::new(CronListener::new(
        shared((rt.open_db)()?),
        scheduler.clone(),
        Arc::clone(&rt.clock),
    )));
    daemon.add_loop(Box::new(fds::FdWatchLoop::new(
        (rt.open_db)()?,
        Arc::clone(&rt.clock),
    )));
    daemon.add_loop(Box::new(
        BootLoop::new(
            parts.passes,
            Arc::clone(&rt.open_swarm),
            Arc::clone(&rt.clock),
        )
        .with_events(Arc::clone(&rt.events)),
    ));
    // What an event makes due: the cross-process rows a producer in a session's own process appended, drained into
    // the bus, and the job passes an event fires now instead of at their row's next slot.
    daemon.add_loop(Box::new(EventsLoop::new(
        shared((rt.open_db)()?),
        scheduler.clone(),
        Arc::clone(&rt.events),
        Arc::clone(&rt.clock),
    )));
    for factory in parts.loops {
        daemon.add_loop(factory(rt)?);
    }
    let tables = Arc::new(tables);
    let host = hostname();
    let general = consumer_count(&rt.env);
    let review = vec![crate::merge::head_review::REVIEW_ACTION.to_owned()];
    for n in 0..general {
        daemon.add_loop(Box::new(Consumer::new(
            consumer_name(&host, n),
            job_deps(rt)?,
            Arc::clone(&tables),
            ClaimFilter {
                except: Some(review.clone()),
                ..ClaimFilter::default()
            },
        )));
    }
    // Head reviews run on consumers of their own, one job per claim: a review is minutes of omp that would hold every
    // other job behind it, and their number caps how many run at once.
    for n in general..general + crate::merge::head_review::CONSUMERS {
        daemon.add_loop(Box::new(Consumer::new(
            consumer_name(&host, n),
            job_deps(rt)?,
            Arc::clone(&tables),
            ClaimFilter {
                only: Some(review.clone()),
                batch: Some(1),
                ..ClaimFilter::default()
            },
        )));
    }
    Ok((daemon, general))
}

/// `overlord daemon`: hold the sessions' store through boot, serving, and runtime shutdown.
pub(crate) fn main(env: Env, builder: tokio::runtime::Builder) -> Result<(), Error> {
    on_central_runtime(env, builder, async |env, lease| {
        run_until(env, lease, signals()?).await
    })
}

pub(crate) fn on_central_runtime(
    env: Env,
    mut builder: tokio::runtime::Builder,
    run: impl AsyncFnOnce(Env, &StoreLease) -> Result<(), Error>,
) -> Result<(), Error> {
    let store = StateDir::resolve(&env)?.session_host_store();
    // Declare the lease first: the runtime must drop and join running blocking work before the store unlocks,
    // including on unwind. A task may outlive whoever awaited it without being able to outlive this runtime.
    let lease;
    let runtime = builder.build()?;
    lease = runtime.block_on(StoreLease::claim(store))?;
    runtime.block_on(run(env, &lease))
}

/// Compose the early half, serve until signalled, then run its stop callbacks even if serving failed.
async fn run_until(
    env: Env,
    lease: &StoreLease,
    signal: impl Future<Output = ()> + Send,
) -> Result<(), Error> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    match fds::raise_limit() {
        (before, after) if before != after => {
            tracing::info!("overlordd: open files limit {before:?} → {after:?}");
        }
        (_, after) => tracing::info!("overlordd: open files limit {after:?}"),
    }
    let early = compose::early(&env, &clock).await;
    let open_db = state_db(&env);
    let ran = serve(
        env,
        lease,
        clock,
        early.startup,
        early.mcp_analytics,
        open_db,
        signal,
    )
    .await;
    for stop in early.on_stop {
        stop().await;
    }
    ran
}

/// The opener of the state dir's db: every handle overlordd takes is its own, as the loops' passes each want one.
fn state_db(env: &Env) -> OpenDb {
    let env = env.clone();
    Arc::new(move || {
        let dir = StateDir::resolve(&env)?;
        Db::open(&overlord_db::path_in(dir.path()), &env)
    })
}

/// `<state>/bind/`, a directory nothing reads or writes: removed once at start, best-effort.
fn remove_leftover_bind(bind: &Path) {
    match std::fs::remove_dir_all(bind) {
        Ok(()) => tracing::info!("overlordd: removed the leftover {}", bind.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("overlordd: leftover {} not removed: {e}", bind.display()),
    }
}

/// With the state dir already locked, load the sessions' store, start the cron scheduler and reconcile it, run the
/// start's schedules, compose the job tables (a mismatch is the
/// daemon's error), bind `OVERLORD_API_HOST`:`OVERLORD_API_PORT`, and only then relaunch the stored sessions: an omp
/// child connects to `/api/mcp` once, at its start, and the bound listener queues it until the API serves. Then run
/// every loop until `signal`, which stops the children at once; they stay in the store for the next start, as they do
/// when anything on the way fails.
async fn serve(
    env: Env,
    lease: &StoreLease,
    clock: Arc<dyn Clock>,
    startup: Startup,
    mcp_analytics: Option<Arc<posthog::mcp::McpAnalytics>>,
    open_db: OpenDb,
    signal: impl Future<Output = ()> + Send,
) -> Result<(), Error> {
    remove_leftover_bind(&StateDir::resolve(&env)?.path().join("bind"));
    migrate_skill_sources(&env, clock.as_ref(), &open_db);
    // Built before the children are loaded, so a failure leaves nothing to stop.
    let hooks: Arc<dyn Hooks> = Arc::new(MemoryHooks::of(&env)?);
    // The daemon's event bus, one per process: the supervisor's children publish into it as their frames land, and
    // the boot loop and the job firings wait on it (`daemon::events`). Built before the hosting, whose supervisor is
    // its first producer.
    let events = DaemonEvents::new();
    let hosting = Hosting::load_claimed(
        HostingOptions::for_daemon(
            &env,
            open_db()?,
            open_db()?,
            open_db()?,
            Arc::clone(&events),
        )?,
        lease,
    )
    .await?;
    let ran: Result<(), Error> = async {
        let rt = runtime(
            &env,
            &clock,
            &open_db,
            hooks,
            Arc::clone(&hosting.rpc),
            events,
        )?;
        // The scheduler gets a db handle of its own.
        let scheduler = CronScheduler::new(
            shared(open_db()?),
            FireDeps {
                clock: Arc::clone(&clock),
            },
        );
        let jobs = reconcile(&open_db()?, &scheduler, clock.now())?;
        tracing::info!(
            "cron: scheduler up, {}",
            serde_json::json!({ "jobs": jobs })
        );
        startup.run(open_db.as_ref(), &env, clock.as_ref()).await;
        let mesh_relaying = spawn_boot_background(&env, &clock, &open_db, &hosting, &rt);
        // The API's own connection: one that cannot open ends overlordd, as an API that cannot bind does.
        let db = open_db()?;
        let mut parts = compose::parts(&rt);
        // The daemon's own `jobs` pass, from every seed the parts gave.
        parts
            .passes
            .set(PassName::Jobs, Box::new(JobsPass::new(parts.seeds.clone())));
        let tables = std::mem::take(&mut parts.tables);
        let commit = read_pin(&version_file(&env)).commit;
        prepare_omp(&env, &clock).await;
        spawn_host_probes(&env);
        // The API both UIs read and act through: one that cannot bind or build ends overlordd non-zero, so its
        // supervisor starts it again, where an overlordd without its API would run on and look healthy to it.
        let tables = JobTables::compose(tables)?;
        let listener = listen(&env).await?;
        let vigie_inference = crate::vigie::inference::Server::start(&env)?;
        let lavish = Arc::new(crate::lavish::Lavish::new(&env, Arc::clone(&clock)));
        let intake = VerbIntake::new(hosting.store_lock());
        let crate::api::DaemonApp {
            router,
            terminals,
            spinoffs,
        } = api_router(
            &rt,
            commit.as_deref(),
            parts.footprint_running.clone(),
            Arc::clone(&lavish),
            mcp_analytics,
            Some(intake.admission()),
        )?;
        terminals.reap_orphans();
        let (mut daemon, consumers) = compose_loops(&rt, parts, tables, &scheduler)?;
        let stop_admission = intake.admission();
        daemon.verb_intake = Some(intake);
        // The API port is bound: no other overlordd runs on this host, so what its consumers held is the dead run's.
        restart::take_back(&db, &hostname());
        retire_legacy_homes(&rt, &hosting).await;
        // Bound, and only now: a relaunched omp child reaches `/api/mcp` at its start.
        hosting.resume().await;
        tracing::info!("overlordd: up, {consumers} consumers");
        // The signal stops the children at once, before the loops end their pass; so does the user's restart, and an
        // upgrade's stop that no restart followed within `QUIESCE_GRACE`: overlordd then exits by itself and its
        // supervisor starts it again.
        let stop = async {
            stop_asked(signal, &hosting).await;
            stop_admission.close();
            hosting.close().await;
            // Before the server stops: each terminal's socket is told overlord stopped, and no shell outlives it.
            terminals.close_all().await;
            spinoffs.close_all().await;
        };
        let ran = daemon.run(Some(listener), router, stop).await;
        if let Some(server) = vigie_inference {
            server.shutdown().await;
        }
        mesh_relaying.abort();
        // A fault ended the run without the stop above.
        terminals.close_all().await;
        spinoffs.close_all().await;
        lavish.shutdown().await;
        drop(db);
        ran
    }
    .await;
    hosting.close().await;
    tracing::info!("overlordd: stopped");
    ran
}

/// Before the sessions load and restore, so a role's first start reads the rewritten skill names; a failure never stops
/// the start (the access guard reads an entry it finds as it always does).
fn migrate_skill_sources(env: &Env, clock: &dyn Clock, open_db: &OpenDb) {
    if let Err(e) =
        open_db().and_then(|db| crate::skill_source_entries::migrate(&db, env, clock.now()))
    {
        tracing::warn!(
            "overlordd: skill source entries not migrated: {}",
            e.message()
        );
    }
}

/// The start's work that waits on the network or the disk and never on the start: Mimic's boot, the mesh relay (its
/// task, which the run aborts at its end), the Voice carried from Vigie, and the closed tickets' build caches.
fn spawn_boot_background(
    env: &Env,
    clock: &Arc<dyn Clock>,
    open_db: &OpenDb,
    hosting: &Hosting,
    rt: &Runtime,
) -> tokio::task::JoinHandle<()> {
    // Mimic: an older install's address and key taken once, then the models.yml omp reads written from what Mimic lists;
    // both wait on the network, so not on the start.
    tokio::spawn({
        let env = env.clone();
        async move { crate::mimic::sync::boot(&env).await }
    });
    // The mesh bridge: the central's sessions and its nodes' message each other over omp's IRC
    // (`crate::mesh_bridge`, `crate::node::mesh_relay`).
    let mesh_relaying = tokio::spawn({
        let bridge =
            crate::mesh_bridge::MeshBridge::new(Arc::clone(&hosting.mesh), Arc::clone(clock));
        let relay = crate::node::mesh_relay::CentralMeshRelay::install(&rt.nodes, &bridge);
        relay.run(Arc::clone(clock))
    });
    // The Voice an older install kept in Vigie's prompt, carried into the Voice setting once; it waits on Vigie.
    tokio::spawn(crate::prompts::voice::carry_legacy_at_boot(
        env.clone(),
        Arc::clone(open_db),
        Arc::clone(clock),
    ));
    // Closed tickets' build caches (`target/`), freed on a detached thread while the start goes on.
    crate::swarm::build_cache::sweep_at_boot(
        Arc::clone(open_db),
        Arc::new(overlord_core::RealExec::new(env.clone())),
    );
    mesh_relaying
}

/// The user's omp, not a copy an earlier doctor downloaded, is the one sessions run on. Whether omp can run sessions is
/// known before `/healthz` answers (an upgrade landing on a Mac without a usable omp must not see its commit there),
/// then again every minute, so installing omp heals it without a restart.
async fn prepare_omp(env: &Env, clock: &Arc<dyn Clock>) {
    match crate::omp::unlink_downloaded_omp(env) {
        Ok(true) => {
            tracing::info!("omp: removed bin/omp, a downloaded copy; sessions run the user's omp");
        }
        Ok(false) => {}
        Err(e) => tracing::warn!("omp: {e}"),
    }
    crate::omp::refresh_readiness(env).await;
    tokio::spawn({
        let (env, clock) = (env.clone(), Arc::clone(clock));
        async move {
            loop {
                clock.sleep(crate::omp::READINESS_EVERY).await;
                crate::omp::refresh_readiness(&env).await;
            }
        }
    });
}

/// The host checks that run off the runtime's threads, and not at all under a test.
///
/// A tool off its pin in packaging/pins.lock, or a program the runtime execs and this host lacks (`rsync`, say), is a
/// warning, never a refusal: probing runs each tool's version command. The image installs everything `pins.lock` names;
/// nothing else noticed an apt package missing from it until the feature that execs it failed.
///
/// The plugins' marketplace moved out of the Overlord repository: an omp that added it from there is pointed at
/// `plugins.marketplace` instead, its installed plugins kept (`crate::plugins::marketplace`).
fn spawn_host_probes(env: &Env) {
    if env.get("OVERLORD_UNDER_TEST").is_some() {
        return;
    }
    tokio::task::spawn_blocking({
        let env = env.clone();
        move || {
            crate::doctor::host::warn_off_pin(&env);
            crate::doctor::host::warn_missing_programs(&env);
        }
    });
    tokio::task::spawn_blocking({
        let env = env.clone();
        move || {
            let exec = overlord_core::RealExec::new(env.clone());
            crate::plugins::marketplace::migrate_at_start(&env, &exec);
        }
    });
    // The personal plugin workspace and its authoring skill, as this release ships them (crate::plugins::personal).
    let env = env.clone();
    tokio::task::spawn_blocking(move || {
        let exec = overlord_core::RealExec::new(env.clone());
        crate::plugins::personal::seed(&env, &exec);
    });
}

/// Before `hosting.resume()` and the boot loop's restore: each legacy scout or triager home leaves the hosting (the
/// entry dropped even when its stop failed) and its row is deleted, so neither starts it. A failure is logged, never
/// the start's.
async fn retire_legacy_homes(rt: &Runtime, hosting: &Hosting) {
    let forget = |pane: &str| {
        if hosting.forget(pane) {
            tracing::info!("overlordd: restart: the legacy home {pane} left the hosting");
        }
    };
    let retired = match (rt.open_swarm)() {
        Ok(swarm) => crate::swarm::legacy::retire_legacy_roles(&swarm, &forget).await,
        Err(e) => Err(e),
    };
    match retired {
        Ok(retired) if !retired.is_empty() => tracing::info!(
            "overlordd: restart: {} legacy session(s) retired",
            retired.len()
        ),
        Ok(_) => {}
        Err(e) => tracing::info!(
            "overlordd: restart: legacy sessions not retired: {}",
            e.message()
        ),
    }
}

/// Wait for what ends the run: the signal, the user's restart, or an upgrade's stop that no restart followed within
/// `QUIESCE_GRACE`; the last two are logged, as overlordd then exits by itself and its supervisor starts it again.
async fn stop_asked(signal: impl Future<Output = ()>, hosting: &Hosting) {
    tokio::select! {
        () = signal => {}
        () = hosting.restart_requested() => tracing::info!(
            "overlordd: restart asked: exiting, so its supervisor starts it again and the boot resumes the sessions"
        ),
        () = hosting.quiesce_lapsed() => tracing::info!(
            "overlordd: no restart came within {} s of an upgrade's stop: exiting, so the next start resumes the sessions",
            crate::rpc::hosting::QUIESCE_GRACE.as_secs()
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use std::sync::Mutex;
    use std::thread::ThreadId;

    use overlord_core::Env;
    use overlord_core::clock::SystemClock;
    use overlord_testkit::World;
    use serde_json::Value;

    use super::boot::ScheduleSlot;
    use super::{
        Arc, Duration, Error, OpenDb, Startup, StateDir, consumer_count, on_central_runtime, serve,
        state_db,
    };
    use crate::config::daemon::daemon_spec;

    #[test]
    fn a_second_central_refuses_through_the_cli_before_touching_state() {
        let world = World::new();
        let state = StateDir::resolve(&world.env).unwrap();
        let path = state.session_host_store().with_extension("json.lock");
        let held = overlord_core::state::open_lock_file(&path).unwrap();
        held.try_lock().unwrap();
        let bind = state.path().join("bind");
        std::fs::create_dir(&bind).unwrap();
        let db_path = overlord_db::path_in(state.path());

        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = crate::cli::registry(&world.env).unwrap().run(
            &["daemon".to_owned()],
            &world.env,
            &mut out,
            &mut err,
        );
        assert_eq!(code, 1);
        let reply: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            reply.get("error").and_then(Value::as_str).unwrap(),
            format!(
                "another overlordd hosts the sessions of {}: {} is held",
                state.session_host_store().display(),
                path.display(),
            ),
        );
        assert!(bind.is_dir());
        assert!(!db_path.exists());
    }

    #[test]
    fn daemon_node_modes_reach_enrollment_checks_without_claiming_the_central_store() {
        let world = World::new();
        let state = StateDir::resolve(&world.env).unwrap();
        let held = overlord_core::state::open_lock_file(
            &state.session_host_store().with_extension("json.lock"),
        )
        .unwrap();
        held.try_lock().unwrap();
        let registry = crate::cli::registry(&world.env).unwrap();

        let modes: [&[&str]; 2] = [&[], &["--vault-only", "--vault-unlock-socket", "/unused"]];
        for opts in modes {
            let argv = ["daemon", "--node", "http://127.0.0.1:1"]
                .into_iter()
                .chain(opts.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let mut out = Vec::new();
            let mut err = Vec::new();
            assert_eq!(registry.run(&argv, &world.env, &mut out, &mut err), 1);
            let reply: Value = serde_json::from_slice(&out).unwrap();
            let message = reply.get("error").and_then(Value::as_str).unwrap();
            assert!(
                message.contains("this machine is not enrolled as a node"),
                "{message}"
            );
            assert!(
                message.contains(state.node_identity_file().to_str().unwrap()),
                "{message}"
            );
        }
    }

    /// The API's own db handle is overlordd's like any other: one that cannot open ends the daemon with that error,
    /// where a daemon that ran on without an API would look healthy to its supervisor.
    #[test]
    fn an_api_db_that_cannot_open_ends_the_daemon_instead_of_running_on_without_an_api() {
        let world = World::new();
        let env = world
            .env
            .clone()
            .with("OVERLORD_API_HOST", "127.0.0.1")
            .with("OVERLORD_API_PORT", "0");
        // Armed with the thread the start runs on: the boot's detached threads (the build-cache sweep) open their own
        // handles meanwhile and must not consume the failure meant for the API's.
        let broken_on: Arc<Mutex<Option<ThreadId>>> = Arc::new(Mutex::new(None));
        let real = state_db(&env);
        let open: OpenDb = {
            let broken_on = Arc::clone(&broken_on);
            Arc::new(move || {
                let mut armed = broken_on.lock().unwrap();
                if *armed == Some(std::thread::current().id()) {
                    *armed = None;
                    Err(Error::internal("database is locked"))
                } else {
                    drop(armed);
                    real()
                }
            })
        };
        // The start's schedules run just before the API's handle opens, on the same thread: its next open fails.
        let mut startup = Startup::new();
        let arm = Arc::clone(&broken_on);
        startup.set(
            ScheduleSlot::Backup,
            "test",
            Box::new(move |_, _, _| {
                *arm.lock().unwrap() = Some(std::thread::current().id());
                Box::pin(async { Ok(Value::Null) })
            }),
        );
        let path = StateDir::resolve(&env)
            .unwrap()
            .session_host_store()
            .with_extension("json.lock");
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_all();
        let ran = on_central_runtime(env, builder, async move |env, lease| {
            tokio::time::timeout(
                Duration::from_secs(30),
                serve(
                    env,
                    lease,
                    Arc::new(SystemClock),
                    startup,
                    None,
                    open,
                    tokio::time::sleep(Duration::from_millis(500)),
                ),
            )
            .await
            .unwrap()
        });
        assert_eq!(ran.unwrap_err().message(), "database is locked");
        overlord_core::state::open_lock_file(&path)
            .unwrap()
            .try_lock()
            .unwrap();
    }

    /// A role's stored `@<source>` skill entry is rewritten before anything restores sessions: the start's schedules,
    /// which run ahead of the relaunch, already read the skill names.
    #[test]
    fn source_skill_entries_are_migrated_before_the_start_restores_sessions() {
        let world = World::new();
        let env = world
            .env
            .clone()
            .with("OVERLORD_API_HOST", "127.0.0.1")
            .with("OVERLORD_API_PORT", "0");
        let open = state_db(&env);
        open()
            .unwrap()
            .conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1);
                 INSERT INTO settings (workspace, id, value, updated_ts)
                   VALUES ('/w', 'sessions.skills.worker', '-@x', 1);",
            )
            .unwrap();
        let index = crate::omp::omp_dir(&env).join("skill-index.json");
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        std::fs::write(&index, r#"{"x": ["do", "ship"]}"#).unwrap();
        let seen = Arc::new(std::sync::Mutex::new(String::new()));
        let mut startup = Startup::new();
        let slot_seen = Arc::clone(&seen);
        startup.set(
            ScheduleSlot::Backup,
            "test",
            Box::new(move |db, _, _| {
                let value: String = db
                    .lock()
                    .unwrap()
                    .conn()
                    .query_row(
                        "SELECT value FROM settings WHERE id = 'sessions.skills.worker'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                *slot_seen.lock().unwrap() = value;
                Box::pin(async { Ok(Value::Null) })
            }),
        );
        let mut builder = tokio::runtime::Builder::new_multi_thread();
        builder.enable_all();
        on_central_runtime(env, builder, async move |env, lease| {
            tokio::time::timeout(
                Duration::from_secs(30),
                serve(
                    env,
                    lease,
                    Arc::new(SystemClock),
                    startup,
                    None,
                    open,
                    tokio::time::sleep(Duration::from_millis(500)),
                ),
            )
            .await
            .unwrap()
        })
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), "-do, -ship");
        assert!(!index.exists());
    }

    /// overlordd runs as many consumers as the settings row shows, whatever blanks lead the value.
    #[test]
    fn the_daemon_runs_the_consumer_count_its_settings_row_shows() {
        let row = daemon_spec(crate::config::daemon::JOB_CONSUMERS).unwrap();
        for value in ["4", " 4", "\u{feff}4", "\u{85}4", "4x", "-1", "x"] {
            let env = Env::empty().with("OVERLORD_JOB_CONSUMERS", value);
            assert_eq!(
                consumer_count(&env).to_string(),
                (row.current)(&env).unwrap(),
                "{value:?}"
            );
        }
    }

    struct Named(&'static str);

    impl super::Loop for Named {
        fn name(&self) -> &str {
            self.0
        }
        fn interval(&self) -> Duration {
            Duration::from_secs(1)
        }
        fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async {})
        }
    }

    #[test]
    fn a_daemon_shows_its_loops_by_name() {
        let mut daemon = super::Daemon::new(Arc::new(SystemClock));
        daemon.add_loop(Box::new(Named("cron")));
        daemon.add_loop(Box::new(Named("restore")));
        let shown = format!("{daemon:?}");
        assert!(shown.contains(r#"loops: ["cron", "restore"]"#), "{shown}");
    }

    #[tokio::test]
    async fn how_a_stopped_api_server_ended_is_logged_and_never_the_daemons_answer() {
        let (_guard, logs) = crate::tests::log_support::capture();
        let soon = || tokio::time::Instant::now() + Duration::from_millis(100);
        super::stop_server(tokio::spawn(async { Ok(()) }), soon()).await;
        assert_eq!(logs.text(), "");
        super::stop_server(
            tokio::spawn(async { Err(std::io::Error::other("socket closed")) }),
            soon(),
        )
        .await;
        super::stop_server(
            tokio::spawn(async {
                panic!("handler");
                #[allow(unreachable_code)]
                Ok(())
            }),
            soon(),
        )
        .await;
        super::stop_server(
            tokio::spawn(async {
                std::future::pending::<()>().await;
                Ok(())
            }),
            tokio::time::Instant::now() + Duration::from_millis(20),
        )
        .await;
        let text = logs.text();
        assert!(
            text.contains("overlordd: api stopped with: socket closed"),
            "{text}"
        );
        assert!(text.contains("overlordd: api task failed: "), "{text}");
        assert!(
            text.contains("overlordd: api did not stop within the grace"),
            "{text}"
        );
    }

    #[test]
    fn a_leftover_bind_directory_is_removed_and_one_that_cannot_be_is_said() {
        let (_guard, logs) = crate::tests::log_support::capture();
        let dir = tempfile::tempdir().unwrap();
        let bind = dir.path().join("bind");
        std::fs::create_dir_all(bind.join("nested")).unwrap();
        std::fs::write(bind.join("p1.json"), "{}").unwrap();
        super::remove_leftover_bind(&bind);
        assert!(!bind.exists());
        assert!(
            logs.text().contains(&format!(
                "overlordd: removed the leftover {}",
                bind.display()
            )),
            "{}",
            logs.text()
        );
        let before = logs.text();
        super::remove_leftover_bind(&bind);
        assert_eq!(logs.text(), before, "an absent directory is nothing to say");
        std::fs::write(&bind, "a file, not a directory").unwrap();
        super::remove_leftover_bind(&bind);
        assert!(bind.exists());
        assert!(
            logs.text().contains(&format!(
                "overlordd: leftover {} not removed: ",
                bind.display()
            )),
            "{}",
            logs.text()
        );
    }

    #[tokio::test]
    async fn a_loop_fault_closes_verb_intake_before_draining_other_passes() {
        use crate::api::{ChildVerbs, Ran, VerbIntake, Verbs};
        use crate::rpc::fake::{FakeHost, FakeRpc};
        use tokio::sync::{Notify, oneshot};

        struct Panics(Arc<Notify>);
        impl super::Loop for Panics {
            fn name(&self) -> &'static str {
                "panics"
            }
            fn interval(&self) -> Duration {
                Duration::from_secs(1)
            }
            fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
                Box::pin(async {
                    self.0.notified().await;
                    panic!("a pass broke");
                })
            }
        }

        struct Steady {
            running: Arc<Notify>,
            stop: Option<super::Stop>,
            verbs: ChildVerbs,
            witness: Option<oneshot::Sender<Result<Ran, Error>>>,
        }
        impl super::Loop for Steady {
            fn name(&self) -> &'static str {
                "steady"
            }
            fn interval(&self) -> Duration {
                Duration::from_secs(1)
            }
            fn started(&mut self, stop: super::Stop) {
                self.stop = Some(stop);
            }
            fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
                Box::pin(async {
                    self.running.notify_one();
                    super::stopped(&mut self.stop.as_mut().unwrap().0).await;
                    let result = self
                        .verbs
                        .run_for(&["version".to_owned()], crate::cli::Invocation::default());
                    self.witness.take().unwrap().send(result).unwrap();
                })
            }
        }

        let file = Arc::new(tempfile::tempfile().unwrap());
        file.try_lock().unwrap();
        let intake = VerbIntake::new(Arc::downgrade(&file));
        let rpc = Arc::new(FakeHost::of(Arc::new(Mutex::new(FakeRpc::new()))));
        let verbs = ChildVerbs::of(&Env::default(), rpc).with_admission(Some(intake.admission()));
        let mut daemon = super::Daemon::new(Arc::new(SystemClock));
        daemon.verb_intake = Some(intake);
        let running = Arc::new(Notify::new());
        let (witness, observed) = oneshot::channel();
        daemon.add_loop(Box::new(Steady {
            running: Arc::clone(&running),
            stop: None,
            verbs,
            witness: Some(witness),
        }));
        daemon.add_loop(Box::new(Panics(running)));
        let ran = daemon
            .run(None, axum::Router::new(), std::future::pending())
            .await;
        let message = ran.unwrap_err().message().to_owned();
        assert!(
            message.starts_with("overlordd: a loop failed: "),
            "{message}"
        );
        assert!(matches!(
            observed.await.unwrap(),
            Err(Error::Unavailable(message)) if message == "overlordd is shutting down"
        ));
    }

    #[tokio::test]
    async fn the_stop_signal_is_the_first_sigterm_or_sigint() {
        use rustix::process::{Pid, Signal, kill_process};
        let me = Pid::from_raw(i32::try_from(std::process::id()).unwrap()).unwrap();
        for signal in [Signal::TERM, Signal::INT] {
            let stop = super::signals().unwrap();
            kill_process(me, signal).unwrap();
            tokio::time::timeout(Duration::from_secs(5), stop)
                .await
                .unwrap_or_else(|_| panic!("{signal:?} did not stop it"));
        }
    }
}
