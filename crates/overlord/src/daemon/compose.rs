//! The daemon's composition root (TS's `telemetryStart`, `runStartupSchedules`, `defaultPasses` and the job
//! handlers' import). Two halves, each filled by layer 11 and then by one appended line per later layer
//! (additions only):
//!
//! - [`early`], before the scheduler starts and before any runtime exists: [`Early::startup`]'s slots
//!   (`startup.set(ScheduleSlot::X, label, …)`, run right after `cron: scheduler up`), and [`Early::on_stop`], what the
//!   daemon awaits last, after `overlordd: stopped`. Layer 17's telemetry enters here: started in `early` (an
//!   async fn, as TS's `telemetryStart` runs first) with its shutdown pushed onto `on_stop`.
//! - [`parts`], once hosting is decided and the [`Runtime`] is built: `parts.passes.set(PassName::X, …)`,
//!   `parts.passes.set_restore(…)`, `parts.seeds.0.push(…)`, `parts.tables.push(<layer>_handlers(…))` (only a
//!   table that needs the runtime; the others are [`job_tables`]), `parts.loops.push(Box::new(|rt| …))`. The
//!   `jobs` pass is 11's: `daemon::main` sets it from the final `parts.seeds`.

use std::pin::Pin;
use std::sync::Arc;

use overlord_core::{Clock, Env, Error};
use overlord_db::Db;
use serde_json::Value;

use super::Loop;
use super::boot::{BootPasses, NewWorkspaceSeeds, OpenSwarm, ScheduleSlot, Startup};
use super::events::DaemonEvents;
use crate::backup::schedule::ensure_backup_schedule;
use crate::jobs::JobHandler;
use crate::locks::lock;
use crate::processes::loop_::RankedFor;
use crate::rpc::backend::Backend;
use crate::swarm::hooks::Hooks;

/// What every plug-in sees: the daemon's env and clock, the session host's verbs (`Hosting.rpc`, overlordd's own
/// supervisor on its runtime, behind `rpc::remote::Routed`), the nodes' uplinks `rpc` reaches a placed session over, a
/// fresh db handle per call, a `Swarm` over one (its `host` on `rpc`), and the Hindsight hooks
/// (`memory::hooks::MemoryHooks`, built by `daemon::main`).
#[derive(Clone)]
pub struct Runtime {
    pub env: Env,
    pub clock: Arc<dyn Clock>,
    /// The daemon's typed event bus: what a part of overlordd saw, published so the passes that weigh it run before
    /// their round's own wait (`daemon::events`). The timer stays the backstop.
    pub events: Arc<DaemonEvents>,
    pub rpc: Arc<dyn Backend>,
    /// The [`Links`](crate::node::link::Links) `rpc` routes through: the API's uplink route registers each node here.
    pub nodes: Arc<crate::node::link::Links>,
    pub open_db: Arc<dyn Fn() -> Result<Db, Error> + Send + Sync>,
    pub open_swarm: OpenSwarm,
    pub hooks: Arc<dyn Hooks>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("clock", &self.clock)
            .field("events", &self.events)
            .field("rpc", &self.rpc)
            .field("hooks", &self.hooks)
            .finish_non_exhaustive()
    }
}

/// A loop a later layer adds, built once the runtime is up.
pub type LoopFactory = Box<dyn FnOnce(&Runtime) -> Result<Box<dyn Loop>, Error> + Send>;

/// One step of the daemon's very end, after `overlordd: stopped` (layer 17's telemetry shutdown).
pub type OnStop = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send>;

/// What the daemon sets up before its scheduler: the start's schedules, what it awaits last, and the MCP analytics
/// `/api/mcp` reports through.
pub struct Early {
    pub startup: Startup,
    pub on_stop: Vec<OnStop>,
    /// While the perso secret `POSTHOG_PROJECT_TOKEN` is set (`telemetry::mcp_analytics`).
    pub mcp_analytics: Option<Arc<posthog::mcp::McpAnalytics>>,
}

impl std::fmt::Debug for Early {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Early")
            .field("startup", &self.startup)
            .field("on_stop", &self.on_stop.len())
            .field("mcp_analytics", &self.mcp_analytics.is_some())
            .finish()
    }
}

/// Everything the daemon runs beyond its fixed loops.
pub struct Parts {
    pub passes: BootPasses,
    /// The rows the `jobs` pass gives a workspace created since the start.
    pub seeds: NewWorkspaceSeeds,
    pub tables: Vec<Vec<(&'static str, JobHandler)>>,
    /// Run after layer 11's loops, before the consumers.
    pub loops: Vec<LoopFactory>,
    /// Which footprint analyses run now: the process loop's runner, as the API's panel reads it.
    pub footprint_running: Option<crate::api::routes::panel::FootprintRunning>,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parts")
            .field("passes", &self.passes)
            .field("seeds", &self.seeds)
            .finish_non_exhaustive()
    }
}

/// `telemetryStart`: the OpenTelemetry SDK, when `otel.enabled` is on, started before anything else runs so every span
/// has a provider, its gauges reading a fresh connection per export, its shutdown (and last flush) pushed onto
/// `on_stop`. A setting or secret that can't be read leaves overlordd running without it.
fn telemetry_start(env: &Env, clock: &Arc<dyn Clock>, early: &mut Early) {
    let started = crate::telemetry::config::telemetry_config(env, clock.now()).and_then(|cfg| {
        let telemetry = crate::telemetry::otel::start_telemetry(cfg.as_ref())?;
        Ok(cfg.zip(telemetry))
    });
    match started {
        Ok(Some((cfg, telemetry))) => {
            let env = env.clone();
            let read: crate::telemetry::gauges::DbReader = Arc::new(move |f| {
                let dir = overlord_core::state::StateDir::resolve(&env)?;
                let db = Db::open_read_only(&overlord_db::path_in(dir.path()), &env)?;
                f(&db)
            });
            crate::telemetry::gauges::register_gauges(&read, clock);
            tracing::info!("overlordd: telemetry → {} ({})", cfg.endpoint, cfg.protocol);
            let telemetry = Arc::new(telemetry);
            early.on_stop.push(Box::new(move || {
                Box::pin(async move {
                    let _ = tokio::task::spawn_blocking(move || telemetry.shutdown()).await;
                })
            }));
        }
        Ok(None) => {}
        Err(e) => tracing::info!("overlordd: telemetry off: {}", e.message()),
    }
}

/// PostHog MCP Analytics, when the perso secret `POSTHOG_PROJECT_TOKEN` is set: the client's shutdown, which sends
/// what its batches still hold, pushed onto `on_stop`. A secret that can't be read leaves overlordd running without it.
async fn mcp_analytics_start(env: &Env, clock: &Arc<dyn Clock>, early: &mut Early) {
    let secret = &crate::secrets::OVERLORD_SECRETS.posthog_token;
    let token = match crate::secrets::read_secret(env, secret, clock.now()) {
        Ok(Some(token)) if !token.trim().is_empty() => token,
        Ok(_) => return,
        Err(e) => return tracing::info!("overlordd: MCP analytics off: {}", e.message()),
    };
    match crate::telemetry::mcp_analytics::start(token.trim()).await {
        Ok((analytics, client)) => {
            tracing::info!(
                "overlordd: MCP analytics → {}",
                crate::telemetry::mcp_analytics::POSTHOG_HOST
            );
            early.mcp_analytics = Some(analytics);
            early.on_stop.push(Box::new(move || {
                Box::pin(async move { client.shutdown().await })
            }));
        }
        Err(e) => tracing::info!("overlordd: MCP analytics off: {}", e.message()),
    }
}

/// The daemon's first half (see the module doc): telemetry and MCP analytics first, then the `Backup`, `Supervisor`,
/// `Upgrade` and `Artifacts` start slots.
pub async fn early(env: &Env, clock: &Arc<dyn Clock>) -> Early {
    let mut early = Early {
        startup: Startup::new(),
        on_stop: Vec::new(),
        mcp_analytics: None,
    };
    telemetry_start(env, clock, &mut early);
    mcp_analytics_start(env, clock, &mut early).await;
    early.startup.set(
        ScheduleSlot::Backup,
        "backup",
        Box::new(|db, env, now| {
            Box::pin(async move {
                let db = lock(&db);
                ensure_backup_schedule(&db, &env, now).map(Value::String)
            })
        }),
    );
    early.startup.set(
        ScheduleSlot::Supervisor,
        "supervisor",
        Box::new(|db, _env, now| {
            Box::pin(async move {
                let db = lock(&db);
                crate::supervisor::handlers::seed_supervisor(&db, now)
            })
        }),
    );
    early.startup.set(
        ScheduleSlot::Upgrade,
        "upgrade",
        Box::new(|db, env, now| {
            Box::pin(async move {
                let db = lock(&db);
                crate::upgrade::handlers::ensure_upgrade_schedule(&db, &env, now).map(Value::String)
            })
        }),
    );
    early.startup.set(
        ScheduleSlot::Artifacts,
        "artifacts",
        Box::new(|db, env, now| {
            Box::pin(async move {
                let db = lock(&db);
                crate::lavish::clean::ensure_artifacts_schedule(&db, &env, now).map(Value::String)
            })
        }),
    );
    early
}

/// The job tables a handler builds from nothing but its job's deps, in TS's `PARTS` order, then layer 18's, the upgrade
/// advisor's and the artifacts' clean. A table whose handlers need the runtime is pushed by [`parts`] after these. The
/// bodies live in their domain.
pub fn job_tables() -> Vec<Vec<(&'static str, JobHandler)>> {
    vec![
        crate::backup::handlers::backup_handlers(),
        crate::hindsight::handlers::hindsight_handlers(),
        crate::memory::index::memory_handlers(),
        crate::upgrade::handlers::upgrade_handlers(),
        crate::lavish::clean::lavish_handlers(),
        crate::sweeper::pass::sweeper_handlers(),
    ]
}

/// The daemon's second half (see the module doc): the boot passes, the job tables, the new workspace's seeds and the
/// loops.
pub fn parts(rt: &Runtime) -> Parts {
    let passes = boot_passes(rt);
    let mut tables = job_tables();
    tables.push(crate::supervisor::handlers::supervisor_handlers(
        Arc::clone(&rt.rpc),
    ));
    let (loops, footprint_running) = loops(rt);
    Parts {
        passes,
        seeds: new_workspace_seeds(),
        tables,
        loops,
        footprint_running: Some(footprint_running),
    }
}

/// The passes a boot round runs, by name.
fn boot_passes(rt: &Runtime) -> BootPasses {
    let mut passes = BootPasses::new();
    passes.set_restore(Box::new(crate::swarm::restore::BootRestore));
    passes.set(
        super::boot::PassName::Snapshot,
        Box::new(crate::swarm::snapshot::SnapshotPass),
    );
    passes.set(
        super::boot::PassName::Rules,
        Box::new(crate::swarm::rules_pass::RulesPass),
    );
    let exec: Arc<dyn overlord_core::exec::Exec> =
        Arc::new(overlord_core::exec::RealExec::new(rt.env.clone()));
    passes.set(
        super::boot::PassName::Prs,
        Box::new(crate::swarm::pr_facts::PrsPass::new(Arc::clone(&exec))),
    );
    passes.set(
        super::boot::PassName::Reconcile,
        Box::new(crate::swarm::reconcile::ReconcilePass::new(Arc::clone(
            &exec,
        ))),
    );
    passes.set(
        super::boot::PassName::Wake,
        Box::new(crate::swarm::idle::WakePass::default()),
    );
    passes.set(
        super::boot::PassName::Nodes,
        Box::new(crate::node::offline::NodesPass::new(Arc::clone(&rt.nodes))),
    );
    passes.set(
        super::boot::PassName::Waits,
        Box::new(crate::swarm::waits::WaitsPass::new(Arc::clone(&exec))),
    );
    passes.set(
        super::boot::PassName::Todos,
        Box::new(crate::vigie::reconcile::LinksPass::default()),
    );
    passes.set(
        super::boot::PassName::Pins,
        Box::new(crate::pins_pass::PinsPass::new(Arc::clone(&exec))),
    );
    passes.set(
        super::boot::PassName::McpLogins,
        Box::new(crate::mcp_auth::McpLoginsPass::new(Arc::clone(&exec))),
    );
    passes.set(
        super::boot::PassName::PromptOverrides,
        Box::new(crate::prompts::unreadable_pin::PromptOverridesPass),
    );
    passes.set(
        super::boot::PassName::Alert,
        Box::new(crate::swarm::alerts::AlertPass),
    );
    passes.set(
        super::boot::PassName::Guard,
        Box::new(crate::swarm::checkout_guard::GuardPass::new(Arc::clone(
            &exec,
        ))),
    );
    passes.set(
        super::boot::PassName::Hung,
        Box::new(crate::swarm::hung::HungPass::default()),
    );
    passes.set(
        super::boot::PassName::Fallback,
        Box::new(crate::swarm::fallback::FallbackPass::default()),
    );
    passes.set(
        super::boot::PassName::Mimic,
        Box::new(crate::mimic::sync::MimicPass::default()),
    );
    passes.set(
        super::boot::PassName::Reviewers,
        Box::new(crate::reviewer::pool::ReviewersPass::default()),
    );
    passes.set(
        super::boot::PassName::Orchestrator,
        Box::new(crate::orchestrator::keep::StandingPass::new(
            crate::orchestrator::keep::ORCHESTRATOR,
        )),
    );
    passes.set(
        super::boot::PassName::Sweeper,
        Box::new(crate::orchestrator::keep::StandingPass::new(
            crate::orchestrator::keep::SWEEPER,
        )),
    );
    passes.set(
        super::boot::PassName::Tickets,
        Box::new(crate::merge::pass::SlotsPass::new(Arc::clone(&exec))),
    );
    passes.set(
        super::boot::PassName::Anthropic429,
        Box::new(crate::watch429::pass::Anthropic429Pass::new(Arc::clone(
            &exec,
        ))),
    );
    passes.set(
        super::boot::PassName::CiMain,
        Box::new(crate::ci_main::pass::CiMainPass::new(Arc::clone(&exec))),
    );
    // Spans from the rows written since the last round: only while telemetry runs.
    if crate::telemetry::otel::telemetry_on() {
        passes.set(
            super::boot::PassName::Telemetry,
            Box::new(crate::telemetry::pass::TelemetryPass::default()),
        );
    }
    passes
}

/// The cron rows a workspace created since the start gets.
fn new_workspace_seeds() -> NewWorkspaceSeeds {
    let mut seeds = NewWorkspaceSeeds::default();
    seeds.0.push(crate::supervisor::handlers::supervisor_seed());
    seeds.0.push(crate::sweeper::pass::sweeper_seed());
    seeds
}

/// The daemon's own loops, and which footprint analyses run now (the process loop's runner, as the panel reads it).
fn loops(
    rt: &Runtime,
) -> (
    Vec<LoopFactory>,
    crate::api::routes::panel::FootprintRunning,
) {
    let mut loops: Vec<LoopFactory> = Vec::new();
    // Footprint analyses in flight: the process pass starts them, the panel reads which are running.
    let footprint = crate::footprint::runner::Runner::overlordd(
        &rt.env,
        Arc::clone(&rt.clock),
        Arc::clone(&rt.open_db),
    );
    let running = footprint.running_fn();
    // The processing queue: one admission pass a second over what sessions and gates asked to run.
    loops.push(Box::new(move |rt| {
        Ok(Box::new(crate::processes::loop_::ProcessLoop::overlordd(
            &rt.env,
            Arc::clone(&rt.clock),
            Arc::clone(&rt.rpc),
            rt.open_db.as_ref(),
            footprint_door(rt, &footprint),
        )?))
    }));
    // Tickets close themselves on their own clock: no GitHub read or mail call stands before a close.
    loops.push(Box::new(|rt| {
        Ok(Box::new(crate::swarm::self_close::SelfCloseLoop::new(
            Arc::clone(&rt.open_swarm),
            Arc::clone(&rt.clock),
        )))
    }));
    // The watchers: one structured call per open ticket every ~30 s; the loop backs the rows up and runs what is due.
    loops.push(Box::new(|rt| {
        Ok(Box::new(crate::watcher::loop_::WatcherLoop::new(rt)?))
    }));
    // The events overlordd sends to Vigie: signed, retried until Vigie takes each. Idle with nothing queued.
    loops.push(Box::new(|rt| {
        Ok(Box::new(crate::vigie::outbox::OutboxLoop::new(
            (rt.open_db)()?,
            rt.env.clone(),
            Arc::clone(&rt.clock),
        )))
    }));
    (loops, running)
}

/// The process pass's ranking: each request's repository has its commands ranked by a model, through the analyses
/// `footprint` runs, asked again only when their files move.
fn footprint_door(rt: &Runtime, footprint: &crate::footprint::runner::Runner) -> RankedFor {
    use crate::footprint::ranked_for::{DoorOptions, FootprintDoor, git_root_of};
    let now_clock = Arc::clone(&rt.clock);
    let exec: Arc<dyn overlord_core::Exec> =
        Arc::new(overlord_core::exec::RealExec::new(rt.env.clone()));
    let door = FootprintDoor::new(DoorOptions {
        want: Some(footprint.want_fn()),
        running: footprint.running_fn(),
        now: Arc::new(move || now_clock.now()),
        root_of: git_root_of(exec),
    });
    Box::new(move |db, request| door.ranked_for(db, request))
}
