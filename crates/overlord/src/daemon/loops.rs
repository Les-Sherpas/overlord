//! overlordd's background loops beside the boot loop: the job consumers (TS's `agentLoop`), and the cron scheduler's
//! tick and its change listener (`start`, `listen`). Each is a [`Loop`]: TS's `while (!stop.isSet())` is the daemon's `run_loop`, its
//! `stop.wait(s)` the loop's `interval`.

use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;

use super::{Loop, Stop, Wake};
use crate::cron::scheduler::{
    CHANGES_POLL_SECONDS, CronScheduler, RECONCILE_SECONDS, apply_changes, reconcile,
};
use crate::daemon::events::DaemonEvents;
use crate::jobs::queue::{BLOCK, ClaimFilter, WorkOpts, work_once};
use crate::jobs::{JobDeps, JobTables};

type PassFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// This machine's name (`os.hostname()`): the consumers' name prefix and telemetry's `service.instance.id`.
pub fn hostname() -> String {
    rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned()
}

/// `agentLoop`'s consumer name: `<host>-<n>`.
pub fn consumer_name(host: &str, n: usize) -> String {
    format!("{host}-{n}")
}

/// One job consumer (`agentLoop`): each pass is one `work_once`, whose claim poll blocks up to `BLOCK` and ends early
/// when the daemon stops. The next pass follows at once; after an error (`jobs: consumer <name>: <message>`) it waits
/// `BLOCK`.
pub struct Consumer {
    name: String,
    deps: JobDeps,
    tables: Arc<JobTables>,
    opts: WorkOpts,
    stop: Option<Stop>,
    wait: Duration,
}

impl std::fmt::Debug for Consumer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Consumer")
            .field("name", &self.name)
            .field("opts", &self.opts)
            .finish_non_exhaustive()
    }
}

impl Consumer {
    /// Consumer `name` over `deps` (its own db handle), claiming what `filter` lets it.
    pub fn new(
        name: String,
        deps: JobDeps,
        tables: Arc<JobTables>,
        filter: ClaimFilter,
    ) -> Consumer {
        Consumer {
            name,
            deps,
            tables,
            opts: WorkOpts {
                filter,
                ..WorkOpts::default()
            },
            stop: None,
            wait: Duration::ZERO,
        }
    }
}

impl Loop for Consumer {
    fn name(&self) -> &str {
        &self.name
    }

    fn interval(&self) -> Duration {
        self.wait
    }

    fn started(&mut self, stop: Stop) {
        self.stop = Some(stop);
    }

    fn pass(&mut self) -> PassFuture<'_> {
        Box::pin(async move {
            let stop = self.stop.clone();
            let stopped = move || stop.as_ref().is_some_and(Stop::is_set);
            let worked =
                work_once(&self.deps, &self.tables, &self.name, &self.opts, &stopped).await;
            self.wait = match worked {
                Ok(_) => Duration::ZERO,
                Err(e) => {
                    tracing::info!("jobs: consumer {}: {}", self.name, e.message());
                    BLOCK
                }
            };
        })
    }
}

/// The scheduler's clock (`start`'s running scheduler): its due jobs fired every second.
#[derive(Debug)]
pub struct CronTick {
    scheduler: CronScheduler,
    clock: Arc<dyn Clock>,
}

impl CronTick {
    pub fn new(s: CronScheduler, clock: Arc<dyn Clock>) -> CronTick {
        CronTick {
            scheduler: s,
            clock,
        }
    }
}

impl Loop for CronTick {
    fn name(&self) -> &'static str {
        "cron"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn pass(&mut self) -> PassFuture<'_> {
        Box::pin(async move { self.scheduler.tick(self.clock.now()).await })
    }
}

/// The daemon's events loop: it drains the cross-process rows a producer in a session's or the CLI's own process
/// appended ([`crate::daemon::events::publish`]) into the in-process bus, and fires the job passes an event can make
/// due — the supervisor's own pass (`supervisor.pass`), the upgrade advise's (`upgrade.advise`) and the sweeper's
/// (`sweeper.pass`) — now instead of at their cron row's next slot.
///
/// The bus the supervisor publishes into directly wakes the boot loop by itself; this loop's own poll is the
/// cross-process half, which no `Notify` can carry. Both go through the same `DaemonEvents`, so a drain that finds
/// rows publishes them exactly as the supervisor would have.
///
/// The job rows are a workspace's, and an event names no workspace: every live workspace's row fires, exactly as a
/// `* * * * *` tick would have fired them a minute later. A disabled or absent row is skipped by the firing itself.
/// One job fires at most once per [`JOB_FIRE_GAP`]: a flag raised inside the gap is held, not dropped, and fires once
/// the gap has passed.
#[derive(Debug)]
pub struct EventsLoop {
    db: Arc<Mutex<Db>>,
    scheduler: CronScheduler,
    events: Arc<DaemonEvents>,
    clock: Arc<dyn Clock>,
    /// The job passes in [`DaemonEvents::take_jobs`]' order: the supervisor's, the upgrade advise's, the sweeper's.
    jobs: [EventJob; 3],
}

/// One job pass an event can make due, and what the gap holds of it.
#[derive(Debug)]
struct EventJob {
    /// Its cron row's name.
    row: fn() -> String,
    /// An event made it due and it has not fired since: what the gap holds back.
    held: bool,
    /// When it last fired (monotonic).
    last_fired: Option<Duration>,
}

impl EventJob {
    fn new(row: fn() -> String) -> EventJob {
        EventJob {
            row,
            held: false,
            last_fired: None,
        }
    }
}

/// The least time between two event firings of one job pass. A watcher run's progress or a turn end comes often in a
/// busy swarm, and each would otherwise queue a pass of every workspace; the row's own slot still fires on its clock.
pub const JOB_FIRE_GAP: Duration = Duration::from_secs(30);

impl EventsLoop {
    pub fn new(
        db: Arc<Mutex<Db>>,
        scheduler: CronScheduler,
        events: Arc<DaemonEvents>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        EventsLoop {
            db,
            scheduler,
            events,
            clock,
            jobs: [
                EventJob::new(|| crate::supervisor::handlers::supervisor_seed().name),
                EventJob::new(|| crate::upgrade::advise::UPGRADE_CRON.to_owned()),
                EventJob::new(|| crate::sweeper::pass::sweeper_seed().name),
            ],
        }
    }
}

impl Loop for EventsLoop {
    fn name(&self) -> &'static str {
        "events"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(crate::daemon::events::EVENTS_POLL_SECONDS)
    }

    /// An event published in this process wakes the loop at once; the interval is the cross-process poll, whose rows
    /// no `Notify` can carry.
    fn wake(&self) -> Option<Wake> {
        Some(self.events.jobs_wake())
    }

    fn pass(&mut self) -> PassFuture<'_> {
        Box::pin(async move {
            // A producer in this process published straight into the bus; a producer in another left rows here.
            let rows = {
                let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
                crate::daemon::events::drain(&db)
            };
            match rows {
                Ok(events) => {
                    for event in events {
                        self.events.publish(event);
                    }
                }
                Err(e) => tracing::info!("events: drain: {}", e.message()),
            }
            let (supervisor, upgrade, sweeper) = self.events.take_jobs();
            let now = self.clock.monotonic();
            for (job, raised) in self.jobs.iter_mut().zip([supervisor, upgrade, sweeper]) {
                job.held |= raised;
                let past_gap = job
                    .last_fired
                    .is_none_or(|at| now.saturating_sub(at) >= JOB_FIRE_GAP);
                if job.held && past_gap {
                    job.held = false;
                    job.last_fired = Some(now);
                    self.scheduler.fire_now(&(job.row)()).await;
                }
            }
        })
    }
}

/// `listen`: every change a verb appended applied each `CHANGES_POLL_SECONDS`, and a full reconcile every
/// `RECONCILE_SECONDS` (on the monotonic clock), on its own db handle. Errors: `cron: listener: <message>`.
pub struct CronListener {
    db: Arc<Mutex<Db>>,
    scheduler: CronScheduler,
    clock: Arc<dyn Clock>,
    last_reconcile: Duration,
}

impl std::fmt::Debug for CronListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CronListener")
            .field("scheduler", &self.scheduler)
            .field("last_reconcile", &self.last_reconcile)
            .finish_non_exhaustive()
    }
}

impl CronListener {
    pub fn new(db: Arc<Mutex<Db>>, s: CronScheduler, clock: Arc<dyn Clock>) -> CronListener {
        let last_reconcile = clock.monotonic();
        CronListener {
            db,
            scheduler: s,
            clock,
            last_reconcile,
        }
    }

    fn listen_once(&mut self) -> Result<(), Error> {
        let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        apply_changes(&db, &self.scheduler, self.clock.now())?;
        let at = self.clock.monotonic();
        if at.saturating_sub(self.last_reconcile) >= Duration::from_secs(RECONCILE_SECONDS) {
            reconcile(&db, &self.scheduler, self.clock.now())?;
            self.last_reconcile = self.clock.monotonic();
        }
        Ok(())
    }
}

impl Loop for CronListener {
    fn name(&self) -> &'static str {
        "cron listener"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(CHANGES_POLL_SECONDS)
    }

    fn pass(&mut self) -> PassFuture<'_> {
        Box::pin(async move {
            if let Err(e) = self.listen_once() {
                tracing::info!("cron: listener: {}", e.message());
            }
        })
    }
}
