//! Footprint analyses run inside overlordd, one per repository at a time, each on its own
//! connection. Not a job: a general job consumer runs its claimed jobs one after the other, and an analysis is minutes
//! of model calls that would hold the other jobs behind it. The in-flight set is process memory: a restart drops a run,
//! and the next process pass asks again.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::exec::RealExec;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;
use tokio::sync::Notify;

use super::analyse::{AnalyseDeps, analyse};
use crate::model::Omp;

/// A fresh connection for one analysis, the one it closes (drops) when it ends.
pub type Open = Arc<dyn Fn() -> Result<Arc<Mutex<Db>>, Error> + Send + Sync>;

struct Inner {
    deps: AnalyseDeps,
    open: Open,
    runs: Mutex<HashSet<String>>,
    done: Notify,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").finish_non_exhaustive()
    }
}

/// Footprint analyses in flight: the process pass starts them, the panel reads which are running.
#[derive(Debug, Clone)]
pub struct Runner {
    inner: Arc<Inner>,
}

impl Runner {
    pub fn new(deps: AnalyseDeps, open: Open) -> Runner {
        Runner {
            inner: Arc::new(Inner {
                deps,
                open,
                runs: Mutex::new(HashSet::new()),
                done: Notify::new(),
            }),
        }
    }

    /// Start an analysis of `repo` for the workspace at `key`, unless one of `repo` is running. Runs on the current
    /// tokio runtime.
    pub fn want(&self, key: &str, repo: &str) {
        let mut runs = self
            .inner
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !runs.insert(repo.to_owned()) {
            return;
        }
        let (inner, key, repo) = (Arc::clone(&self.inner), key.to_owned(), repo.to_owned());
        // Spawned under the lock: the run's own removal waits for the insert above to be seen.
        tokio::spawn(async move {
            inner.start(&key, &repo).await;
            inner
                .runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&repo);
            inner.done.notify_waiters();
        });
    }

    /// Whether an analysis of `repo` runs now.
    pub fn running(&self, repo: &str) -> bool {
        self.inner
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(repo)
    }

    /// `running` as a shareable closure, for the door and the API.
    pub fn running_fn(&self) -> Arc<dyn Fn(&str) -> bool + Send + Sync> {
        let this = self.clone();
        Arc::new(move |repo: &str| this.running(repo))
    }

    /// `want` as a shareable closure, for the door.
    pub fn want_fn(&self) -> crate::footprint::ranked_for::Want {
        let this = self.clone();
        Arc::new(move |key: &str, repo: &str| this.want(key, repo))
    }

    /// Every run in flight, settled: tests await it.
    pub async fn idle(&self) {
        loop {
            let notified = self.inner.done.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self
                .inner
                .runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
            {
                return;
            }
            notified.await;
        }
    }

    /// overlordd's runner: the live model and credentials, each analysis on a connection of its own.
    pub fn overlordd(
        env: &Env,
        clock: Arc<dyn Clock>,
        open_db: Arc<dyn Fn() -> Result<Db, Error> + Send + Sync>,
    ) -> Runner {
        let deps = AnalyseDeps {
            model: Arc::new(Omp),
            exec: Arc::new(RealExec::new(env.clone())),
            env: env.clone(),
            now: Arc::new(move || clock.now()),
        };
        Runner::new(
            deps,
            Arc::new(move || open_db().map(|db| Arc::new(Mutex::new(db)))),
        )
    }
}

impl Inner {
    async fn start(&self, key: &str, repo: &str) {
        let outcome = match (self.open)() {
            Ok(db) => analyse(&db, key, repo, &self.deps).await,
            Err(e) => Err(e),
        };
        if let Err(e) = outcome {
            tracing::info!("footprint: {repo}: not analysed: {}", e.message());
        }
    }
}
