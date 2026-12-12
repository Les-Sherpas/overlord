//! overlordd keeps each workspace's reviewer pool at `reviewers.pool_size`. A missing slot is
//! spawned; a slot whose pane is gone on two ticks in a row (one session host hiccup never respawns the pool) has its
//! review taken back to the head of the queue and is spawned again; an idle slot above the size is retired (a busy
//! one once its review closes); and an idle reviewer on another model than a set `reviewers.model` is relaunched on
//! it. A spawn that fails waits [`SPAWN_BACKOFF_SECONDS`] before the next try: each try picks a session name. A
//! stopped workspace is left alone. The daemon's `reviewers` pass ([`ReviewersPass`]) keeps every pool, then hands the
//! waiting requests out (`dispatch_all`); between the two, a reviewer idle on a review with no verdict is nudged, then
//! replaced (`held`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use super::dispatch::dispatch_all;
use super::held::watch_held;
use super::requests::{held_by, queue_is_starved, take_back_from};
use crate::config::stored::{
    POOL_MODEL, POOL_SIZE, POOL_SIZE_DEFAULT, QUEUE_MINUTES, QUEUE_SETTING,
};
use crate::daemon::boot::Pass;
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_host::SessionPane;
use crate::store::sessions::{Session, standing_sessions};
use crate::store::stored::{stored_int, stored_text};
use crate::store::workspaces::{is_stopped, list_workspaces};
use crate::swarm::Swarm;
use crate::swarm::sessions_life::retire_home;
use crate::swarm::set_model::{SetModelOptions, set_model};
use crate::swarm::spawn::{SpawnedRows, SpecialSpawn, spawn_special};

/// How long a slot whose spawn failed waits before the next try.
pub const SPAWN_BACKOFF_SECONDS: f64 = 600.0;
/// The wait after a failed spawn while a review waits past `reviewers.queue-minutes` for a reviewer.
pub const STARVED_BACKOFF_SECONDS: f64 = 60.0;

/// What the keeper remembers between ticks, for the daemon's life; keyed `<workspace>:<slot>`.
#[derive(Debug, Default, Clone)]
pub struct PoolMemory {
    /// Slots whose pane read gone on the last tick: gone again on this one, they are dead.
    pub suspect: HashSet<String>,
    /// When each slot's last spawn failed.
    pub failed: HashMap<String, f64>,
    /// Since when each assigned request's reviewer has read idle without a verdict, by request id ([`super::held`]).
    pub idle_since: HashMap<i64, f64>,
    /// Take-backs whose notice to the main session has not been delivered yet, retried each pass until it is.
    pub untold: Vec<super::held::UntoldTakeBack>,
}

/// What a tick does to the world: production's is [`SwarmPool`], a test's records.
pub trait PoolOps: Send + Sync {
    /// The session host's view of a home; none when it is gone.
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>>;
    /// Spawn the reviewer of `slot` on `model` (none: the one it ran, else the workspace's); its name.
    fn spawn<'a>(
        &'a self,
        key: &'a str,
        slot: &'a str,
        model: Option<&'a str>,
    ) -> BoxFuture<'a, String>;
    /// Close an extra reviewer's home and drop its row.
    fn retire<'a>(&'a self, key: &'a str, reviewer: &'a Session) -> BoxFuture<'a, ()>;
    /// Relaunch an idle reviewer on `model`, its session kept.
    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()>;
}

fn locked(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one tick reads once and every slot shares.
struct PoolRun<'a> {
    db: &'a Mutex<Db>,
    key: &'a str,
    now: f64,
    model: String,
    /// A request has waited past `reviewers.queue-minutes`: a slot whose start failed is retried at once.
    starved: bool,
    out: Vec<String>,
}

/// One workspace's tick: what it did, one line per slot it touched.
pub async fn keep_pool(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    ops: &dyn PoolOps,
    memory: &mut PoolMemory,
) -> Result<Vec<String>, Error> {
    let (size, model, rows, starved) = {
        let db = locked(db);
        if is_stopped(&db, key)? {
            return Ok(Vec::new());
        }
        let size = stored_int(&db, key, POOL_SIZE, POOL_SIZE_DEFAULT)?.max(1);
        let model = stored_text(&db, key, POOL_MODEL, "")?.trim().to_owned();
        let rows: Vec<Session> = standing_sessions(&db, key)?
            .into_iter()
            .filter(|a| a.profile == Some(Profile::Reviewer))
            .collect();
        let queue_minutes = stored_int(&db, key, QUEUE_SETTING, QUEUE_MINUTES)?.max(1);
        let starved = queue_is_starved(&db, key, queue_minutes, now)?;
        (size, model, rows, starved)
    };
    let mut run = PoolRun {
        db,
        key,
        now,
        model,
        starved,
        out: Vec::new(),
    };
    for n in 1..=size {
        let slot = n.to_string();
        let row = rows.iter().find(|r| r.instance.as_deref() == Some(&*slot));
        keep_slot(ops, &mut run, memory, &slot, row).await?;
    }
    for row in &rows {
        let beyond = row
            .instance
            .as_deref()
            .and_then(|i| i.trim().parse::<f64>().ok())
            .is_some_and(|n| n > f64::from(u32::try_from(size).unwrap_or(u32::MAX)));
        if beyond {
            retire_extra(ops, &mut run, row).await?;
        }
    }
    Ok(run.out)
}

/// One slot's tick: a live reviewer relaunched onto the workspace's model, a missing one spawned, a gone one given
/// back.
async fn keep_slot(
    ops: &dyn PoolOps,
    run: &mut PoolRun<'_>,
    memory: &mut PoolMemory,
    slot: &str,
    row: Option<&Session>,
) -> Result<(), Error> {
    let key = run.key;
    let id = format!("{key}:{slot}");
    if let Some(row) = row {
        let alive = match &row.pane {
            Some(pane) => match ops.status(pane).await {
                Ok(found) => found.is_some(),
                // The session host did not answer: nothing is known of the pane, so nothing moves this tick.
                Err(e) => {
                    tracing::info!("reviewers {key}: status of {}: {}", row.name, e.message());
                    return Ok(());
                }
            },
            None => false,
        };
        if alive {
            memory.suspect.remove(&id);
            let model = run.model.clone();
            if !model.is_empty()
                && row.model.as_deref() != Some(model.as_str())
                && held_by(&locked(run.db), key, &row.name)?.is_none()
            {
                match ops.relaunch(key, &row.name, &model).await {
                    Ok(()) => run
                        .out
                        .push(format!("{slot} {}: relaunched on {model}", row.name)),
                    Err(e) => {
                        tracing::info!("reviewers {key}: relaunch {}: {}", row.name, e.message());
                    }
                }
            }
            return Ok(());
        }
        if memory.suspect.insert(id.clone()) {
            return Ok(());
        }
        memory.suspect.remove(&id);
        let back = take_back_from(
            &locked(run.db),
            key,
            &row.name,
            run.now,
            &format!("{}'s pane is gone", row.name),
        )?;
        let tail = if back.is_empty() {
            String::new()
        } else {
            format!(", {} back in the queue", back.join(", "))
        };
        run.out
            .push(format!("{slot} {}: pane gone{tail}", row.name));
    }
    let backoff = if run.starved {
        STARVED_BACKOFF_SECONDS
    } else {
        SPAWN_BACKOFF_SECONDS
    };
    if let Some(failed_at) = memory.failed.get(&id)
        && run.now - failed_at < backoff
    {
        return Ok(());
    }
    let model = (!run.model.is_empty()).then(|| run.model.clone());
    match ops.spawn(key, slot, model.as_deref()).await {
        Ok(name) => {
            memory.failed.remove(&id);
            run.out.push(format!("{slot}: spawned {name}"));
        }
        Err(e) => {
            memory.failed.insert(id, run.now);
            tracing::info!("reviewers {key}: spawn slot {slot}: {}", e.message());
        }
    }
    Ok(())
}

/// A reviewer above the workspace's size, retired once it holds nothing.
async fn retire_extra(
    ops: &dyn PoolOps,
    run: &mut PoolRun<'_>,
    row: &Session,
) -> Result<(), Error> {
    let key = run.key;
    if held_by(&locked(run.db), key, &row.name)?.is_some() {
        return Ok(());
    }
    match ops.retire(key, row).await {
        Ok(()) => run.out.push(format!(
            "{} {}: retired",
            row.instance.as_deref().unwrap_or(""),
            row.name
        )),
        Err(e) => tracing::info!("reviewers {key}: retire {}: {}", row.name, e.message()),
    }
    Ok(())
}

/// Spawn the reviewer of `slot`: the special-role spawn, which starts it as the newest idle.
pub async fn spawn_reviewer(
    s: &Swarm,
    key: &str,
    slot: &str,
    model: Option<&str>,
) -> Result<String, Error> {
    // `RecordFn` is a `'static` trait object: the closure owns its slot.
    let own_slot = slot.to_owned();
    let record = move |conn: &rusqlite::Connection, rows: &SpawnedRows<'_>| {
        conn.execute(
            "UPDATE sessions SET idle_ts=? WHERE workspace=? AND profile='reviewer' AND instance=?
               AND retired_ts IS NULL",
            params![rows.now, rows.key, own_slot],
        )
        .map(drop)
    };
    let spawned = spawn_special(
        s,
        key,
        &SpecialSpawn {
            profile: Profile::Reviewer,
            instance: Some(slot),
            record: Some(&record),
            model,
        },
    )
    .await?;
    Ok(spawned.name)
}

/// The production ops of a tick, over the daemon's swarm.
#[derive(Debug, Clone, Copy)]
pub struct SwarmPool<'s>(pub &'s Swarm);

impl PoolOps for SwarmPool<'_> {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        self.0.host.status(pane)
    }

    fn spawn<'a>(
        &'a self,
        key: &'a str,
        slot: &'a str,
        model: Option<&'a str>,
    ) -> BoxFuture<'a, String> {
        Box::pin(spawn_reviewer(self.0, key, slot, model))
    }

    fn retire<'a>(&'a self, key: &'a str, reviewer: &'a Session) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            retire_home(
                self.0,
                key,
                reviewer.pane.as_deref(),
                reviewer.brief.as_deref(),
            )
            .await?;
            self.0.db().conn().execute(
                "DELETE FROM sessions WHERE workspace=? AND name=? AND profile='reviewer'",
                params![key, reviewer.name],
            )?;
            Ok(())
        })
    }

    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            set_model(self.0, key, name, model, &SetModelOptions::default()).await?;
            Ok(())
        })
    }
}

/// The boot loop's `reviewers` pass: each workspace's pool kept at its size, then its waiting review requests handed
/// to idle reviewers. Holds the pool's memory for the daemon's life.
#[derive(Debug, Default)]
pub struct ReviewersPass {
    memory: PoolMemory,
}

impl Pass for ReviewersPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let keys: Vec<String> = list_workspaces(&s.db())?
                .into_iter()
                .map(|w| w.key)
                .collect();
            let ops = SwarmPool(s);
            for key in &keys {
                match keep_pool(&s.db, key, s.now(), &ops, &mut self.memory).await {
                    Ok(kept) if !kept.is_empty() => {
                        tracing::info!("overlordd: reviewers {key}: {}", kept.join("; "));
                    }
                    Ok(_) => {}
                    Err(e) => tracing::info!("overlordd: reviewers {key}: {}", e.message()),
                }
            }
            for key in &keys {
                match watch_held(
                    &s.db,
                    key,
                    s.now(),
                    &ops,
                    s.notify.as_ref(),
                    &mut self.memory,
                )
                .await
                {
                    Ok(held) if !held.is_empty() => {
                        tracing::info!("overlordd: reviewers {key}: {}", held.join("; "));
                    }
                    Ok(_) => {}
                    Err(e) => tracing::info!("overlordd: reviewers {key}: {}", e.message()),
                }
            }
            let sent = dispatch_all(&s.db, s.notify.as_ref(), s.now()).await;
            if !sent.is_empty() {
                tracing::info!("overlordd: reviews: {}", sent.join("; "));
            }
            Ok(())
        })
    }
}
