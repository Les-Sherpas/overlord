//! What rides on other verbs, routed by `memory.backend`: the swarm's [`Hooks`] (a dispatch's recalled context, a new
//! workspace's setup) and the close hook that keeps the memory current. `hindsight` runs the remote bank's hooks as
//! they always ran; `local` searches the in-process index and queues `memory.index` when a ticket closes; `off` does
//! nothing. Hooks stay off for test keys (`/test/…`) and under `OVERLORD_HINDSIGHT=off`, whatever the backend. A
//! recall for a dispatch is best-effort: it logs `memory: skipped recall for dispatch: …` and answers nothing.

use std::sync::PoisonError;

use overlord_core::json::stringify;
use overlord_core::{Env, Error};
use serde_json::{Map, Value};

use super::embed::{embedder_for, reranker_for};
use super::index::{open_db, sync_records};
use super::recall::{RERANK_TOP, Request, dispatch_facts, search};
use super::{Backend, backend};
use crate::hindsight::bank::{CONTEXT_FACTS, TIMEOUT, hooks_enabled};
use crate::hindsight::handlers::queue_retain;
use crate::hindsight::hooks::{HindsightHooks, outcome_item};
use crate::jobs::queue::enqueue;
use crate::rpc::backend::BoxFuture;
use crate::store::tickets::Closed;
use crate::swarm::Swarm;
use crate::swarm::hooks::Hooks;
use crate::swarm::tickets::{CloseHook, HookFuture};

/// The swarm's hooks, over whichever backend each workspace has set.
#[derive(Debug)]
pub struct MemoryHooks {
    env: Env,
    hindsight: HindsightHooks,
}

impl MemoryHooks {
    /// Production: the state dir's db and `<agent dir>/mcp.json`.
    pub fn of(env: &Env) -> Result<MemoryHooks, Error> {
        Ok(MemoryHooks::over(env, HindsightHooks::of(env)?))
    }

    /// The hooks whose Hindsight backend is `hindsight`.
    pub fn over(env: &Env, hindsight: HindsightHooks) -> MemoryHooks {
        MemoryHooks {
            env: env.clone(),
            hindsight,
        }
    }

    async fn local_context(&self, key: &str, query: &str) -> Result<String, Error> {
        let db = open_db(&self.env)?;
        sync_records(&db, key)?;
        let embedder = embedder_for(&self.env, &db, key);
        let reranker = reranker_for(&self.env, &db, key);
        let found = search(
            db,
            Request {
                key: key.to_owned(),
                query: query.to_owned(),
                limit: RERANK_TOP,
                embedder,
                reranker,
                deadline: TIMEOUT,
            },
        )
        .await?;
        let lines: Vec<String> = dispatch_facts(&found)
            .into_iter()
            .take(CONTEXT_FACTS)
            .map(|h| format!("- {}", h.doc.text.replace('\n', " ")))
            .collect();
        if lines.is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            "\n\n## Workspace memory (local index, recalled for this subject; may be stale)\n{}\n\n\
             More: the `memory_recall` tool searches this workspace's memory.",
            lines.join("\n")
        ))
    }
}

/// Queue a `memory.index` pass for `key`, unless one waits unclaimed already. Never fails: a queue that cannot be
/// written logs `memory: skipped index: queue unreachable: …`.
pub fn queue_index(db: &overlord_db::Db, key: &str, now: f64) {
    let mut payload = Map::new();
    payload.insert("key".to_owned(), Value::from(key));
    let waiting: rusqlite::Result<i64> = db.conn().query_row(
        "SELECT count(*) FROM jobs WHERE type='memory.index' AND payload=? AND claimed_by IS NULL",
        [stringify(&Value::Object(payload.clone()))],
        |r| r.get(0),
    );
    if waiting.is_ok_and(|n| n > 0) {
        return;
    }
    if let Err(e) = enqueue(db, "memory.index", &payload, now) {
        tracing::info!("memory: skipped index: queue unreachable: {}", e.message());
    }
}

impl Hooks for MemoryHooks {
    fn context_block<'a>(&'a self, key: &'a str, query: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move {
            if !hooks_enabled(&self.env, key) {
                return Ok(String::new());
            }
            let chosen = open_db(&self.env).and_then(|db| backend(&db, key));
            match chosen {
                Ok(Backend::Hindsight) => self.hindsight.context_block(key, query).await,
                Ok(Backend::Local) => {
                    Ok(self.local_context(key, query).await.unwrap_or_else(|e| {
                        tracing::info!("memory: skipped recall for dispatch: {}", e.message());
                        String::new()
                    }))
                }
                Ok(Backend::Off) => Ok(String::new()),
                Err(e) => {
                    tracing::info!("memory: skipped recall for dispatch: {}", e.message());
                    Ok(String::new())
                }
            }
        })
    }

    /// `onCreate`: Hindsight makes a workspace's bank when it is created; the local index is built by its first pass.
    fn on_create<'a>(&'a self, key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if hooks_enabled(&self.env, key)
                && matches!(
                    open_db(&self.env).and_then(|db| backend(&db, key)),
                    Ok(Backend::Hindsight)
                )
            {
                return self.hindsight.on_create(key).await;
            }
            Ok(())
        })
    }

    fn hooks_enabled(&self, key: &str) -> bool {
        hooks_enabled(&self.env, key)
    }
}

/// The close hook that keeps the memory current: Hindsight gets the closed ticket's outcome as one retained document,
/// as it always did; the local memory gets a `memory.index` pass (the ticket's brief and notes are what it indexes, not
/// an outcome line); off gets nothing. Never fails.
#[derive(Debug)]
pub struct RetainOutcome;

impl CloseHook for RetainOutcome {
    fn name(&self) -> &'static str {
        "memory retain"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> HookFuture<'a> {
        Box::pin(async move {
            let db = swarm.db.lock().unwrap_or_else(PoisonError::into_inner);
            match backend(&db, key) {
                Ok(Backend::Hindsight) => {
                    queue_retain(
                        &db,
                        swarm.hooks.as_ref(),
                        key,
                        vec![outcome_item(&closed.ticket)],
                        &format!("retain {}", closed.ticket.slug),
                        swarm.now(),
                    );
                }
                Ok(Backend::Local) if swarm.hooks.hooks_enabled(key) => {
                    queue_index(&db, key, swarm.now());
                }
                Ok(_) => {}
                Err(e) => tracing::info!(
                    "memory: skipped close of {}: {}",
                    closed.ticket.slug,
                    e.message()
                ),
            }
            Ok(())
        })
    }
}
