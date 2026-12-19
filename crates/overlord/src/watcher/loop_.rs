//! The watchers' loop: once a second, give every open ticket a row and schedule the ones a session is on (backfill),
//! claim the due ones and run each on its own db handle, never holding the loop's handle across a model call. A
//! ticket queued behind its session's current one has no run: its session's conversation is another ticket's. A
//! ticket waiting on a card or task link still runs: a run with no new turns is a skip, with no model call.
//! `next_run_ts` is the whole schedule, so a restart resumes every row; a stop aborts the runs in flight.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::Clock;
use overlord_db::Db;
use tokio::task::JoinSet;

use super::run::{self, WatcherDeps};
use super::store;
use crate::daemon::compose::Runtime;
use crate::daemon::{Loop, Stop};

/// How many tickets one pass runs at once.
pub const MAX_RUNS: usize = 2;

/// The daemon's watcher loop.
pub struct WatcherLoop {
    open_db: OpenDb,
    deps: Arc<WatcherDeps>,
    clock: Arc<dyn Clock>,
    stop: Option<Stop>,
    running: JoinSet<()>,
    /// When the history was last pruned (once a day).
    last_prune: Option<f64>,
}

impl std::fmt::Debug for WatcherLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatcherLoop")
            .field("running", &self.running.len())
            .finish_non_exhaustive()
    }
}

/// How a run opens its own db handle.
pub type OpenDb = Arc<dyn Fn() -> Result<Db, overlord_core::Error> + Send + Sync>;

impl WatcherLoop {
    /// The daemon's loop: its db, the shared HTTP client, its clock.
    pub fn new(rt: &Runtime) -> Result<WatcherLoop, overlord_core::Error> {
        Ok(WatcherLoop::with(
            Arc::clone(&rt.open_db),
            Arc::new(run::deps(rt.env.clone())?),
            Arc::clone(&rt.clock),
        ))
    }

    /// A loop over `open_db`, `deps` and `clock`, not yet started.
    pub fn with(open_db: OpenDb, deps: Arc<WatcherDeps>, clock: Arc<dyn Clock>) -> WatcherLoop {
        WatcherLoop {
            open_db,
            deps,
            clock,
            stop: None,
            running: JoinSet::new(),
            last_prune: None,
        }
    }
}

impl Loop for WatcherLoop {
    fn name(&self) -> &'static str {
        "watchers"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn started(&mut self, stop: Stop) {
        self.stop = Some(stop);
    }

    fn pass(&mut self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            while let Some(done) = self.running.try_join_next() {
                if let Err(err) = done {
                    tracing::info!("watchers: a run ended badly: {err}");
                }
            }
            if self.stop.as_ref().is_some_and(Stop::is_set) {
                self.running.abort_all();
                return;
            }
            let now = self.clock.now();
            let db = match (self.open_db)() {
                Ok(db) => db,
                Err(err) => {
                    tracing::info!("watchers: no db handle: {}", err.message());
                    return;
                }
            };
            if self.last_prune.is_none_or(|at| now - at > 86_400.0) {
                match store::prune(&db, now) {
                    Ok(_) => self.last_prune = Some(now),
                    Err(err) => tracing::info!("watchers: prune: {}", err.message()),
                }
            }
            if let Err(err) = store::ensure_open(&db, now) {
                tracing::info!("watchers: backfill: {}", err.message());
            }
            let room = MAX_RUNS.saturating_sub(self.running.len());
            if room == 0 {
                return;
            }
            let due = match store::claim_due(&db, now, room) {
                Ok(due) => due,
                Err(err) => {
                    tracing::info!("watchers: due: {}", err.message());
                    return;
                }
            };
            for store::Claimed {
                workspace: key,
                slug,
            } in due
            {
                let open_db = Arc::clone(&self.open_db);
                let deps = Arc::clone(&self.deps);
                self.running.spawn(async move {
                    let db = match open_db() {
                        Ok(db) => db,
                        Err(err) => {
                            tracing::info!(
                                "watchers: {key}/{slug}: no db handle: {}",
                                err.message()
                            );
                            return;
                        }
                    };
                    if let Err(err) = run::tick(db, &key, &slug, &deps, now).await {
                        tracing::info!("watchers: {key}/{slug}: {}", err.message());
                    }
                });
            }
        })
    }
}
