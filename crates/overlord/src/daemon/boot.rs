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

use super::Loop;
use crate::cron::seed::{CronSeed, ensure_live_cron};
use crate::rpc::backend::BoxFuture;
use crate::swarm::Swarm;

/// The wait between two rounds of passes once restored (`SNAPSHOT_SECONDS`).
pub const SNAPSHOT_SECONDS: Duration = Duration::from_secs(60);
/// The wait after a busy or failed restore, or a failed pass (`RESTORE_RETRY`).
pub const RESTORE_RETRY: Duration = Duration::from_secs(10);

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
pub struct BootLoop {
    passes: BootPasses,
    open: OpenSwarm,
    restored: bool,
    wait: Duration,
}

impl std::fmt::Debug for BootLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BootLoop")
            .field("passes", &self.passes)
            .field("restored", &self.restored)
            .field("wait", &self.wait)
            .finish_non_exhaustive()
    }
}

impl BootLoop {
    pub fn new(passes: BootPasses, open: OpenSwarm) -> BootLoop {
        BootLoop {
            passes,
            open,
            restored: false,
            wait: SNAPSHOT_SECONDS,
        }
    }

    /// One round: the wait it chose.
    async fn round(&mut self) -> Duration {
        match self.try_round().await {
            Ok(wait) => wait,
            Err(e) => {
                let stage = if self.restored { "snapshot" } else { "restore" };
                tracing::info!("overlordd: {stage}: {}", e.message());
                RESTORE_RETRY
            }
        }
    }

    async fn try_round(&mut self) -> Result<Duration, Error> {
        let swarm = (self.open)()?;
        if self.restored {
            for name in PASS_ORDER {
                if let Some(pass) = self.passes.passes.get_mut(&name) {
                    pass.run(&swarm).await?;
                }
            }
            return Ok(SNAPSHOT_SECONDS);
        }
        let out = self.passes.restore.restore(&swarm).await?;
        if let Some(busy) = out.busy {
            tracing::info!("overlordd: restore: {busy}, retrying");
            return Ok(RESTORE_RETRY);
        }
        if let Some(seed) = &out.seed {
            tracing::info!("restore: seed {}", dumps(seed));
        }
        for workspace in &out.workspaces {
            tracing::info!("restore: {}", dumps(workspace));
        }
        self.restored = !out.workspaces.iter().any(|w| w.get("failed").is_some());
        Ok(SNAPSHOT_SECONDS)
    }
}

impl Loop for BootLoop {
    fn name(&self) -> &'static str {
        "restore"
    }

    fn interval(&self) -> Duration {
        self.wait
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
