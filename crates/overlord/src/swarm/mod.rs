//! The swarm: what the swarm verbs act through ([`Swarm`]), the reads of who runs
//! where (`panes`, `status`, `which_id`), and a brief's values (`brief`). Later layers add the
//! verbs that change it (spawn, dispatch, retire, …) and the seams they still need on [`Swarm`]: `pause_cron` and
//! `hooks` (11). The notice seam (`notify`) and the close hooks (`tickets`, 10's) are here; so are the ticket
//! table (`table`) and `waitsOf` (`waits`).

pub mod alerts;
pub mod aside;
pub mod assembly;
pub mod brief;
pub mod brief_notice;
pub mod build_cache;
pub mod checkout_guard;
pub mod dispatch;
pub mod fallback;
pub mod fresh;
pub mod handoff;
pub mod hooks;
pub mod hung;
pub mod idle;
pub mod launch;
pub mod legacy;
pub mod links;
pub mod models;
pub mod names;
pub mod panel_read;
pub mod panes;
pub mod part_edit;
pub mod parts;
pub mod peers;
pub mod placement;
pub mod pr_facts;
pub mod pr_set;
pub mod reassign;
pub mod rebrief;
pub mod reconcile;
pub mod repo;
pub mod restart;
pub mod restore;
pub mod retire_on_close;
pub mod rule_store;
pub mod rules;
pub mod rules_pass;
pub mod self_close;
pub mod sessions_life;
pub mod set_model;
pub mod snapshot;
pub mod spawn;
pub mod stack;
pub mod start;
pub mod status;
pub mod stop;
pub mod table;
pub mod tickets;
pub mod waiting_on;
pub mod waits;
pub mod which_id;
pub mod worktree;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;

use self::models::{CatalogModels, SessionModels};
use self::tickets::TicketHooks;
use crate::daemon::events::DaemonEvents;
use crate::notice::{Notify, RpcNotify};
use crate::rpc::backend::Backend;
use crate::session_host::{RpcHost, SessionHost};

/// What a swarm verb acts through; tests replace every field.
#[derive(Clone)]
pub struct Swarm {
    /// Behind a lock so an async verb can share it with the host (`RpcHost::is_main`) and stay `Send`: never hold the
    /// guard across an await.
    pub db: Arc<Mutex<Db>>,
    pub host: Arc<dyn SessionHost>,
    /// What a model selector resolves to, and what a session file records (`set-model`).
    pub models: Arc<dyn SessionModels>,
    /// Every read of time; `sleep` too.
    pub clock: Arc<dyn Clock>,
    /// Where the state dir is, overlordd's address, …: the environment the verb runs in.
    pub env: Env,
    /// What overlordd and the verbs tell a session (`notice`): a prompt into its omp.
    pub notify: Arc<dyn Notify>,
    /// A draw in `[0, 1)` for a fresh session name (`names::pick_name`); tests make it deterministic.
    pub random: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// What every committed close runs (`TicketHooks`).
    pub tickets: TicketHooks,
    /// Disabling a cron row (`pauseCron`).
    pub pause_cron: Arc<dyn CronPause>,
    /// The memory hooks (`memory::hooks::MemoryHooks`; a test swaps in [`hooks::NoHooks`]).
    pub hooks: Arc<dyn hooks::Hooks>,
    /// The daemon's event bus: a verb that moved a fact a pass weighs publishes it here, so that pass runs before its
    /// round's own wait ([`crate::daemon::events`]). `None` in every CLI process, whose verbs have no boot loop to
    /// wake, and in a test that replaces every field.
    pub events: Option<Arc<DaemonEvents>>,
}

impl std::fmt::Debug for Swarm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Swarm")
            .field("db", &self.db)
            .field("host", &self.host)
            .field("models", &self.models)
            .field("clock", &self.clock)
            .field("env", &self.env)
            .field("notify", &self.notify)
            .field("tickets", &self.tickets)
            .field("pause_cron", &self.pause_cron)
            .field("hooks", &self.hooks)
            .finish_non_exhaustive()
    }
}

impl Swarm {
    /// The production seams over one db: `rpc` (overlordd's session host) behind [`RpcHost`] and [`RpcNotify`], and
    /// the real agent.
    pub fn of(
        db: Db,
        env: &Env,
        clock: Arc<dyn Clock>,
        rpc: Arc<dyn Backend>,
    ) -> Result<Swarm, Error> {
        let db = Arc::new(Mutex::new(db));
        Ok(Swarm {
            host: Arc::new(RpcHost::new(Arc::clone(&rpc), Arc::clone(&db))),
            notify: Arc::new(RpcNotify::new(rpc)),
            random: Arc::new(names::hashed_random),
            db,
            models: Arc::new(CatalogModels { env: env.clone() }),
            clock,
            env: env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::memory::hooks::MemoryHooks::of(env)?),
            events: None,
        })
    }

    /// Epoch seconds now, from the clock.
    pub fn now(&self) -> f64 {
        self.clock.now()
    }

    /// The state dir the environment names.
    pub fn state_dir(&self) -> Result<StateDir, Error> {
        StateDir::resolve(&self.env)
    }

    /// The db, locked: drop the guard before any await.
    pub fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `context.ts`'s `pauseCron`: disable workspace `key`'s cron row `name`, answering the scheduler's word (`published`
/// or why not). Production's is `cron::index::SetEnabled`.
pub trait CronPause: Send + Sync + std::fmt::Debug {
    fn pause(&self, db: &Db, key: &str, name: &str, now: f64) -> Result<String, Error>;
}
