//! The daemon's boot thread and start: `restoreLoop` ([`BootLoop`]: the restore, then every pass of [`PASS_ORDER`]
//! whose slot is filled), `runStartupSchedules` ([`Startup`]: the schedules seeded at start, one slot each), and
//! `seedNewWorkspaces` ([`JobsPass`]). Layer 11 fills the `jobs` pass and the `Notify` slot; each later
//! layer fills its own (plan Decisions 9, 10). `SNAPSHOT_SECONDS` and `RESTORE_RETRY` are owned here (Decision 7).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::json::{dumps, stringify};
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;
use serde_json::Value;

use super::events::DaemonEvents;
use super::{Loop, Wake};
use crate::cron::seed::{CronSeed, ensure_live_cron};
use crate::rpc::backend::BoxFuture;
use crate::swarm::Swarm;

/// The wait between two rounds of passes once restored (`SNAPSHOT_SECONDS`).
pub const SNAPSHOT_SECONDS: Duration = Duration::from_secs(60);
/// The wait after a busy or failed restore, or a failed pass (`RESTORE_RETRY`).
pub const RESTORE_RETRY: Duration = Duration::from_secs(10);

/// The floor between two event-driven partial rounds. An event makes the passes that weigh it run before the round's
/// own wait; a burst (one turn's tool results, a merge's events) would otherwise run those passes once per event, and
/// they read the whole workspace and reach GitHub. A partial round runs at most once per this, and what arrived
/// meanwhile waits: five seconds is twelve times sooner than the round's own minute, which is the point of the event,
/// and it bounds what a burst of them costs.
pub const PARTIAL_GAP: Duration = Duration::from_secs(5);

/// The boot loop's passes, by `BootPasses`' names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PassName {
    Snapshot,
    PromptOverrides,
    Prs,
    Reconcile,
    Wake,
    Hung,
    Fallback,
    Mimic,
    Anthropic429,
    CiMain,
    Nodes,
    Waits,
    Todos,
    Pins,
    McpLogins,
    Alert,
    Rules,
    Guard,
    Reviewers,
    Orchestrator,
    Sweeper,
    Tickets,
    Telemetry,
    Jobs,
}

/// The order a round runs them in: prs before reconcile, whose weighing reads the pull requests it records; nodes
/// before waits, which releases the `node:<name>` facts the nodes pass holds.
pub const PASS_ORDER: [PassName; 24] = [
    PassName::Snapshot,
    PassName::PromptOverrides,
    PassName::Prs,
    PassName::Reconcile,
    PassName::Wake,
    PassName::Hung,
    PassName::Fallback,
    PassName::Mimic,
    PassName::Anthropic429,
    PassName::CiMain,
    PassName::Nodes,
    PassName::Waits,
    PassName::Todos,
    PassName::Pins,
    PassName::McpLogins,
    PassName::Alert,
    PassName::Rules,
    PassName::Guard,
    PassName::Reviewers,
    PassName::Orchestrator,
    PassName::Sweeper,
    PassName::Tickets,
    PassName::Telemetry,
    PassName::Jobs,
];

/// One pass of a round, on that round's swarm; it holds its own memory (episodes, a pool, a cursor) between rounds.
/// An error ends the round.
pub trait Pass: Send {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()>;
}

/// What a restore did: `busy` when the session host was not ready (retried), the seed it recorded, and one entry per
/// workspace (one holding `"failed"` makes the restore retried).
#[derive(Debug, Clone, Default)]
pub struct RestoreOutcome {
    pub busy: Option<String>,
    pub seed: Option<Value>,
    pub workspaces: Vec<Value>,
}

/// The restore run before the first round (`restoreNow`, 12a's).
pub trait Restore: Send {
    fn restore<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, RestoreOutcome>;
}

/// The default restore until 12a's: restored at once, no workspace, nothing logged.
#[derive(Debug, Default)]
struct Restored;

impl Restore for Restored {
    fn restore<'a>(&'a mut self, _s: &'a Swarm) -> BoxFuture<'a, RestoreOutcome> {
        Box::pin(async { Ok(RestoreOutcome::default()) })
    }
}

/// A fresh swarm over a fresh db handle: one per round (TS's `connect` per pass).
pub type OpenSwarm = Arc<dyn Fn() -> Result<Swarm, Error> + Send + Sync>;

/// The boot loop's slots: one pass per name, and the restore.
pub struct BootPasses {
    passes: BTreeMap<PassName, Box<dyn Pass>>,
    restore: Box<dyn Restore>,
}

impl std::fmt::Debug for BootPasses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BootPasses")
            .field("passes", &self.passes.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Default for BootPasses {
    fn default() -> BootPasses {
        BootPasses::new()
    }
}

impl BootPasses {
    /// Every pass slot empty, the default restore.
    pub fn new() -> BootPasses {
        BootPasses {
            passes: BTreeMap::new(),
            restore: Box::new(Restored),
        }
    }

    /// Fill (or replace) pass `n`.
    pub fn set(&mut self, n: PassName, p: Box<dyn Pass>) {
        self.passes.insert(n, p);
    }

    /// Replace the restore.
    pub fn set_restore(&mut self, r: Box<dyn Restore>) {
        self.restore = r;
    }
}

/// `restoreLoop`: restore until restored, then every filled pass in [`PASS_ORDER`], each round on a fresh swarm. A
/// busy or failed restore and a failed round wait [`RESTORE_RETRY`], a good round [`SNAPSHOT_SECONDS`]; nothing ever
/// stops the loop.
///
/// With [`DaemonEvents`] the round has two shapes. A **full** round is every pass, on the round's own schedule, and
/// it is the backstop that makes an event an optimisation and never a requirement: a pass whose event never fires
/// still runs here. A **partial** round runs only the passes an event made due, at most once per [`PARTIAL_GAP`], and
/// returns the time left before the next full round, so the full cadence is unchanged.
pub struct BootLoop {
    passes: BootPasses,
    open: OpenSwarm,
    restored: bool,
    wait: Duration,
    events: Option<Arc<DaemonEvents>>,
    clock: Arc<dyn Clock>,
    /// The monotonic second the last partial round ran at; `None` before the first.
    last_partial: Option<Duration>,
    /// The monotonic second the next full round is due at; `None` until the first one is scheduled.
    next_full: Option<Duration>,
    /// The last wake came from the bus, not from the interval: a round is only worth running if an event made a pass
    /// due since, and otherwise this waits the time left instead of running every pass.
    woken_without_work: bool,
}

impl std::fmt::Debug for BootLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BootLoop")
            .field("passes", &self.passes)
            .field("restored", &self.restored)
            .field("wait", &self.wait)
            .field("events", &self.events.is_some())
            .finish_non_exhaustive()
    }
}

impl BootLoop {
    pub fn new(passes: BootPasses, open: OpenSwarm, clock: Arc<dyn Clock>) -> BootLoop {
        BootLoop {
            passes,
            open,
            restored: false,
            wait: SNAPSHOT_SECONDS,
            events: None,
            clock,
            last_partial: None,
            next_full: None,
            woken_without_work: false,
        }
    }

    /// The bus the passes' producers publish into; `None` (a test, a daemon built without one): every round is full.
    #[must_use]
    pub fn with_events(mut self, events: Arc<DaemonEvents>) -> BootLoop {
        self.events = Some(events);
        self
    }

    /// One round: the wait it chose.
    async fn round(&mut self) -> Duration {
        match self.try_round().await {
            Ok(wait) => wait,
            Err(e) => {
                let stage = if self.restored { "snapshot" } else { "restore" };
                tracing::info!("overlordd: {stage}: {}", e.message());
                // The retry is the next full round, so a wake in between waits for it instead of retrying at the
                // event rate; it never moves a full round that was due sooner.
                let now = self.clock.monotonic();
                let retry = now + RESTORE_RETRY;
                self.next_full = Some(
                    self.next_full
                        .filter(|at| *at > now)
                        .map_or(retry, |at| at.min(retry)),
                );
                RESTORE_RETRY
            }
        }
    }

    /// The passes an event made due, whatever the gap: the bus's own set (empty before the restore, whose rounds are
    /// the restore's). [`try_round`](BootLoop::try_round) decides whether they may run now.
    fn due_passes(&self) -> std::collections::BTreeSet<PassName> {
        match self.events.as_ref().filter(|_| self.restored) {
            Some(events) => events.due_passes(),
            None => std::collections::BTreeSet::new(),
        }
    }

    /// Whether a partial round may run now: not inside [`PARTIAL_GAP`] of the last one.
    fn past_gap(&self) -> bool {
        let now = self.clock.monotonic();
        self.last_partial
            .is_none_or(|at| now.saturating_sub(at) >= PARTIAL_GAP)
    }

    /// The wait before the next full round, floored at [`PARTIAL_GAP`] so a round never returns a zero wait and the
    /// loop never spins.
    fn wait_left(&self) -> Duration {
        let left = self.next_full.map_or(SNAPSHOT_SECONDS, |full| {
            full.saturating_sub(self.clock.monotonic())
        });
        left.max(PARTIAL_GAP)
    }

    async fn try_round(&mut self) -> Result<Duration, Error> {
        let woken = std::mem::take(&mut self.woken_without_work);
        // The full round goes first whenever its time has come, events or not: in a busy swarm something is always
        // due (a tool result, a turn end, a node's liveness), and partial rounds taking every turn would starve the
        // passes no event names. Before the restore, `next_full` is the restore's own retry time.
        let now = self.clock.monotonic();
        let full_due = self.next_full.is_none_or(|at| now >= at);
        if !full_due {
            let due = self.due_passes();
            if due.is_empty() {
                // Woken by the bus with nothing due: the permit an event left behind that a round already ran, or
                // (before the restore) any publish. Wait the time left instead of running every pass, or retrying
                // the restore, for nothing.
                if woken {
                    return Ok(self.wait_left());
                }
            } else {
                return self.partial_round(due).await;
            }
        }
        let swarm = (self.open)()?;
        if self.restored {
            // Every pass runs: what an event made due is covered, so it does not run again in a partial round next.
            if let Some(events) = self.events.as_ref() {
                let _ = events.take_passes();
            }
            // A full round publishes nothing either, for the same reason a partial one does not: it runs every pass,
            // so every pass that weighs what it writes already ran.
            crate::daemon::events::in_round(async {
                for name in PASS_ORDER {
                    if let Some(pass) = self.passes.passes.get_mut(&name) {
                        pass.run(&swarm).await?;
                    }
                }
                Ok::<(), Error>(())
            })
            .await?;
            self.next_full = Some(self.clock.monotonic() + SNAPSHOT_SECONDS);
            return Ok(SNAPSHOT_SECONDS);
        }
        let out = self.passes.restore.restore(&swarm).await?;
        let wait = if let Some(busy) = out.busy {
            tracing::info!("overlordd: restore: {busy}, retrying");
            RESTORE_RETRY
        } else {
            if let Some(seed) = &out.seed {
                tracing::info!("restore: seed {}", dumps(seed));
            }
            for workspace in &out.workspaces {
                tracing::info!("restore: {}", dumps(workspace));
            }
            self.restored = !out.workspaces.iter().any(|w| w.get("failed").is_some());
            SNAPSHOT_SECONDS
        };
        self.next_full = Some(self.clock.monotonic() + wait);
        Ok(wait)
    }

    /// The passes `due` alone, at most once per [`PARTIAL_GAP`]: the wait left before the full round.
    async fn partial_round(
        &mut self,
        due: std::collections::BTreeSet<PassName>,
    ) -> Result<Duration, Error> {
        // Woken with work the gap keeps for later: it is kept, not lost, and the loop comes back for it.
        if !self.past_gap() {
            return Ok(PARTIAL_GAP);
        }
        self.last_partial = Some(self.clock.monotonic());
        // Taken before they run, not after: an event published *while* this round runs (a frame that landed, a verb
        // a pass called) must stay due for the next one instead of being cleared unrun.
        if let Some(events) = self.events.as_ref() {
            let _ = events.take_passes();
        }
        // A round's own writes publish nothing: the passes write the very facts they weigh, so an event from one
        // would make it due again a second later, forever. The round already ran every pass that weighs what it just
        // wrote (`daemon::events::in_round`).
        let swarm = (self.open)()?;
        crate::daemon::events::in_round(async {
            for name in PASS_ORDER {
                if due.contains(&name)
                    && let Some(pass) = self.passes.passes.get_mut(&name)
                {
                    pass.run(&swarm).await?;
                }
            }
            Ok::<(), Error>(())
        })
        .await?;
        // A partial round never postpones the full one, and never returns a zero wait: the loop would spin.
        Ok(self.wait_left())
    }
}

impl Loop for BootLoop {
    fn name(&self) -> &'static str {
        "restore"
    }

    /// Remembered for the next `pass`: `Notify` keeps one permit, so an event a round already ran wakes this loop
    /// once more, and the round that would follow is a full one (every pass, GitHub reads included) for nothing.
    fn woken(&mut self) {
        self.woken_without_work = true;
    }

    fn interval(&self) -> Duration {
        self.wait
    }

    /// The bus's wake: an event makes its passes due now instead of at the round's own wait. Without one, nothing
    /// ever wakes this loop before its interval, which is what a test wants.
    fn wake(&self) -> Option<Wake> {
        self.events.as_ref().map(|events| events.passes_wake())
    }

    fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            self.wait = self.round().await;
        })
    }
}

/// `runStartupSchedules`' steps, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduleSlot {
    Backup,
    Supervisor,
    Upgrade,
    Artifacts,
}

/// One start step on its own fresh db handle, given the environment and the time: what it logs after
/// `<label> schedule `.
pub type Ensure = Box<dyn Fn(Arc<Mutex<Db>>, Env, f64) -> BoxFuture<'static, Value> + Send + Sync>;

/// The schedules seeded at the daemon's start (`runStartupSchedules`), one slot each, run in [`ScheduleSlot`] order.
#[derive(Default)]
pub struct Startup {
    slots: BTreeMap<ScheduleSlot, (&'static str, Ensure)>,
}

impl std::fmt::Debug for Startup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Startup")
            .field("slots", &self.slots.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Startup {
    pub fn new() -> Startup {
        Startup::default()
    }

    /// Fill (or replace) slot `s`: `label` names it in its log line.
    pub fn set(&mut self, s: ScheduleSlot, label: &'static str, e: Ensure) {
        self.slots.insert(s, (label, e));
    }

    /// Every filled slot in order (`seedSchedule`): `overlordd: <label> schedule <result>` (a string as is, else
    /// compact JSON), or `overlordd: <label> schedule not checked: <message>`; a failure never stops the next.
    pub async fn run(
        &self,
        open: &(dyn Fn() -> Result<Db, Error> + Send + Sync),
        env: &Env,
        clock: &dyn Clock,
    ) {
        for (label, ensure) in self.slots.values() {
            let ran = match open() {
                Ok(db) => ensure(Arc::new(Mutex::new(db)), env.clone(), clock.now()).await,
                Err(e) => Err(e),
            };
            match ran {
                Ok(Value::String(text)) => {
                    tracing::info!("overlordd: {label} schedule {text}");
                }
                Ok(value) => {
                    tracing::info!("overlordd: {label} schedule {}", stringify(&value));
                }
                Err(e) => {
                    tracing::info!("overlordd: {label} schedule not checked: {}", e.message());
                }
            }
        }
    }
}

/// The cron rows a workspace created since the daemon's start is given by the `jobs` pass (13b adds the
/// supervisor's).
#[derive(Debug, Clone, Default)]
pub struct NewWorkspaceSeeds(pub Vec<CronSeed>);

/// `seedNewWorkspaces`: every seed's row for each live workspace that has none. Nothing is added, nothing is logged;
/// a failure is logged, never the round's.
#[derive(Debug)]
pub struct JobsPass {
    seeds: NewWorkspaceSeeds,
}

impl JobsPass {
    pub fn new(seeds: NewWorkspaceSeeds) -> JobsPass {
        JobsPass { seeds }
    }

    fn seed(&self, s: &Swarm) -> Result<(), Error> {
        let now = s.now();
        let mut added: Vec<String> = Vec::new();
        for seed in &self.seeds.0 {
            let done = ensure_live_cron(&s.db(), seed, now)?;
            for (key, how) in done {
                if how == "added" && !added.contains(&key) {
                    added.push(key);
                }
            }
        }
        if added.is_empty() {
            return Ok(());
        }
        // A seed's cron name read as words: `supervisor-pass` is TS's "supervisor pass".
        let names: Vec<String> = self
            .seeds
            .0
            .iter()
            .map(|s| s.name.replace('-', " "))
            .collect();
        tracing::info!(
            "overlordd: {} added in {}",
            names.join(", "),
            added.join(", ")
        );
        Ok(())
    }
}

impl Pass for JobsPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Err(e) = self.seed(s) {
                tracing::info!("overlordd: new workspaces' jobs: {}", e.message());
            }
            Ok(())
        })
    }
}
