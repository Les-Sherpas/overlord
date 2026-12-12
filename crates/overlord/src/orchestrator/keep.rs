//! overlordd keeps one orchestrator (and one sweeper) per running workspace, the way it keeps the reviewer pool (`reviewer::pool`) at a
//! size of one. A missing orchestrator is spawned; one whose pane is gone on two ticks in a row (one session host
//! hiccup never respawns it) is spawned again; and an idle one on another model than a set `orchestrator.model` is
//! relaunched on it. A spawn that fails waits [`SPAWN_BACKOFF_SECONDS`] before the next try. A stopped workspace is
//! left alone. The daemon's `orchestrator` pass ([`OrchestratorPass`]) keeps every
//! workspace's.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::{ORCHESTRATOR_MODEL, SWEEPER_ENABLED, SWEEPER_MODEL, stored_value};
use crate::daemon::boot::Pass;
use crate::profile::Profile;
use crate::reviewer::pool::SPAWN_BACKOFF_SECONDS;
use crate::rpc::backend::BoxFuture;
use crate::session_host::SessionPane;
use crate::store::sessions::{Session, standing_sessions};
use crate::store::workspaces::{is_stopped, list_workspaces};
use crate::swarm::Swarm;
use crate::swarm::set_model::{SetModelOptions, set_model};
use crate::swarm::spawn::{SpecialSpawn, spawn_special};

/// A standing role kept one per workspace: its profile, the setting naming its model, and whether the workspace wants it
/// spawned now.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    pub profile: Profile,
    pub model_setting: &'static str,
    pub wanted: fn(&Db, &str) -> Result<bool, Error>,
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of `Standing::wanted`"
)]
fn always(_: &Db, _: &str) -> Result<bool, Error> {
    Ok(true)
}

fn sweeper_on(db: &Db, key: &str) -> Result<bool, Error> {
    Ok(stored_value(db, key, SWEEPER_ENABLED)? == "on")
}

pub const ORCHESTRATOR: Standing = Standing {
    profile: Profile::Orchestrator,
    model_setting: ORCHESTRATOR_MODEL,
    wanted: always,
};

/// The sweeper is spawned while `sweeper.enabled` is on; one already running is left alone when it goes off.
pub const SWEEPER: Standing = Standing {
    profile: Profile::Sweeper,
    model_setting: SWEEPER_MODEL,
    wanted: sweeper_on,
};

/// What the keeper remembers between ticks, for the daemon's life; keyed by workspace.
#[derive(Debug, Default, Clone)]
pub struct KeepMemory {
    /// Workspaces whose orchestrator's pane read gone on the last tick: gone again on this one, it is dead.
    pub suspect: HashSet<String>,
    /// When each workspace's last spawn failed.
    pub failed: HashMap<String, f64>,
}

/// What a tick does to the world: production's is [`SwarmKeeper`], a test's records.
pub trait KeepOps: Send + Sync {
    /// The session host's view of a home; none when it is gone.
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>>;
    /// Spawn the workspace's orchestrator on `model` (none: the one it ran, else the workspace's); its name.
    fn spawn<'a>(&'a self, key: &'a str, model: Option<&'a str>) -> BoxFuture<'a, String>;
    /// Relaunch the orchestrator on `model`, its session kept.
    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()>;
}

fn locked(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One workspace's tick: what it did, one line per thing it did.
pub async fn keep_standing(
    standing: &Standing,
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    ops: &dyn KeepOps,
    memory: &mut KeepMemory,
) -> Result<Vec<String>, Error> {
    let (model, row, wanted) = {
        let db = locked(db);
        if is_stopped(&db, key)? {
            return Ok(Vec::new());
        }
        let model = stored_value(&db, key, standing.model_setting)?
            .trim()
            .to_owned();
        let row: Option<Session> = standing_sessions(&db, key)?
            .into_iter()
            .find(|a| a.profile == Some(standing.profile));
        (model, row, (standing.wanted)(&db, key)?)
    };
    let mut out = Vec::new();
    if let Some(row) = &row {
        let pane = match &row.pane {
            Some(pane) => match ops.status(pane).await {
                Ok(found) => found,
                // The session host did not answer: nothing is known of the pane, so nothing moves this tick.
                Err(e) => {
                    tracing::info!(
                        "orchestrator {key}: status of {}: {}",
                        row.name,
                        e.message()
                    );
                    return Ok(out);
                }
            },
            None => None,
        };
        if let Some(pane) = pane {
            memory.suspect.remove(key);
            // Only between turns: a relaunch mid-turn would cut a call it is weighing.
            if !model.is_empty()
                && row.model.as_deref() != Some(model.as_str())
                && pane.status.as_deref() == Some("idle")
            {
                match ops.relaunch(key, &row.name, &model).await {
                    Ok(()) => out.push(format!("{}: relaunched on {model}", row.name)),
                    Err(e) => {
                        tracing::info!(
                            "orchestrator {key}: relaunch {}: {}",
                            row.name,
                            e.message()
                        );
                    }
                }
            }
            return Ok(out);
        }
        if memory.suspect.insert(key.to_owned()) {
            return Ok(out);
        }
        memory.suspect.remove(key);
        out.push(format!("{}: pane gone", row.name));
    }
    if !wanted {
        return Ok(out);
    }
    if let Some(failed_at) = memory.failed.get(key)
        && now - failed_at < SPAWN_BACKOFF_SECONDS
    {
        return Ok(out);
    }
    let model = (!model.is_empty()).then_some(model);
    match ops.spawn(key, model.as_deref()).await {
        Ok(name) => {
            memory.failed.remove(key);
            out.push(format!("spawned {name}"));
        }
        Err(e) => {
            memory.failed.insert(key.to_owned(), now);
            tracing::info!("orchestrator {key}: spawn: {}", e.message());
        }
    }
    Ok(out)
}

/// Spawn the workspace's session of `profile`: the special-role spawn.
pub async fn spawn_standing(
    s: &Swarm,
    key: &str,
    profile: Profile,
    model: Option<&str>,
) -> Result<String, Error> {
    let spawned = spawn_special(
        s,
        key,
        &SpecialSpawn {
            profile,
            instance: None,
            record: None,
            model,
        },
    )
    .await?;
    Ok(spawned.name)
}

/// The production ops of a tick, over the daemon's swarm.
#[derive(Debug, Clone, Copy)]
pub struct SwarmKeeper<'s>(pub &'s Swarm, pub Profile);

impl KeepOps for SwarmKeeper<'_> {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        self.0.host.status(pane)
    }

    fn spawn<'a>(&'a self, key: &'a str, model: Option<&'a str>) -> BoxFuture<'a, String> {
        Box::pin(spawn_standing(self.0, key, self.1, model))
    }

    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            set_model(self.0, key, name, model, &SetModelOptions::default()).await?;
            Ok(())
        })
    }
}

/// The boot loop's `orchestrator` and `sweeper` passes: each running workspace's session of one standing role kept.
/// Holds the keeper's memory for the daemon's life.
#[derive(Debug)]
pub struct StandingPass {
    standing: Standing,
    memory: KeepMemory,
}

impl StandingPass {
    pub fn new(standing: Standing) -> StandingPass {
        StandingPass {
            standing,
            memory: KeepMemory::default(),
        }
    }
}

impl Pass for StandingPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let keys: Vec<String> = list_workspaces(&s.db())?
                .into_iter()
                .map(|w| w.key)
                .collect();
            let ops = SwarmKeeper(s, self.standing.profile);
            let role = self.standing.profile;
            for key in keys {
                match keep_standing(&self.standing, &s.db, &key, s.now(), &ops, &mut self.memory)
                    .await
                {
                    Ok(kept) if !kept.is_empty() => {
                        tracing::info!("overlordd: {role} {key}: {}", kept.join("; "));
                    }
                    Ok(_) => {}
                    Err(e) => tracing::info!("overlordd: {role} {key}: {}", e.message()),
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::sync::Mutex;

    use overlord_core::Error;
    use overlord_db::{Db, testdb};

    use super::{KeepMemory, KeepOps, ORCHESTRATOR, SPAWN_BACKOFF_SECONDS, keep_standing};
    use crate::config::stored::ORCHESTRATOR_MODEL;
    use crate::rpc::backend::BoxFuture;
    use crate::session_host::SessionPane;
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/workspace";
    const T0: f64 = 1_800_000_000.0;

    fn add_orchestrator(db: &Db, name: &str, model: Option<&str>) {
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, name, pane, home, model, created_ts)
                 VALUES ('orchestrator', ?, ?, ?, ?, ?, ?)",
                rusqlite::params![
                    KEY,
                    name,
                    format!("p-{name}"),
                    format!("h-{name}"),
                    model,
                    T0
                ],
            )
            .unwrap();
    }

    fn keeper_db() -> Mutex<Db> {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                name: Some("garden"),
                pane: Some("Lead"),
                home: Some("Lead"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        Mutex::new(db)
    }

    /// A tick's ops: a spawn writes the row the real one would, `O<n>` in pane `p-O<n>`.
    struct Fake<'a> {
        db: &'a Mutex<Db>,
        gone: Mutex<Vec<String>>,
        host_down: Mutex<bool>,
        /// The status every live pane reads: `idle` unless a test says otherwise.
        state: Mutex<&'static str>,
        fail_spawn: Mutex<bool>,
        spawned: Mutex<Vec<Option<String>>>,
        relaunched: Mutex<Vec<(String, String)>>,
    }

    impl<'a> Fake<'a> {
        fn new(db: &'a Mutex<Db>) -> Fake<'a> {
            Fake {
                db,
                gone: Mutex::default(),
                host_down: Mutex::new(false),
                state: Mutex::new("idle"),
                fail_spawn: Mutex::new(false),
                spawned: Mutex::default(),
                relaunched: Mutex::default(),
            }
        }

        async fn tick(&self, memory: &mut KeepMemory, now: f64) -> Vec<String> {
            keep_standing(&ORCHESTRATOR, self.db, KEY, now, self, memory)
                .await
                .unwrap()
        }

        fn names(&self) -> Vec<String> {
            let db = self.db.lock().unwrap();
            let mut stmt = db
                .conn()
                .prepare("SELECT name FROM sessions WHERE profile='orchestrator' AND workspace=?")
                .unwrap();
            stmt.query_map([KEY], |r| r.get(0))
                .unwrap()
                .collect::<Result<Vec<String>, _>>()
                .unwrap()
        }
    }

    impl KeepOps for Fake<'_> {
        fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
            let gone = self.gone.lock().unwrap().iter().any(|g| g == pane);
            let down = *self.host_down.lock().unwrap();
            let state = *self.state.lock().unwrap();
            Box::pin(async move {
                if down {
                    return Err(Error::Unavailable(
                        "the session host did not answer".to_owned(),
                    ));
                }
                Ok((!gone).then(|| SessionPane {
                    pane_id: pane.to_owned(),
                    session: None,
                    env_session: None,
                    status: Some(state.to_owned()),
                    home_id: None,
                    cwd: None,
                    node: None,
                    failed: None,
                }))
            })
        }

        fn spawn<'a>(&'a self, key: &'a str, model: Option<&'a str>) -> BoxFuture<'a, String> {
            Box::pin(async move {
                if *self.fail_spawn.lock().unwrap() {
                    return Err(Error::refused("session host down"));
                }
                let mut spawned = self.spawned.lock().unwrap();
                let name = format!("O{}", spawned.len());
                spawned.push(model.map(str::to_owned));
                let db = self.db.lock().unwrap();
                db.conn()
                    .execute(
                        "DELETE FROM sessions WHERE profile='orchestrator' AND workspace=?",
                        [key],
                    )
                    .unwrap();
                add_orchestrator(&db, &name, model);
                Ok(name)
            })
        }

        fn relaunch<'a>(
            &'a self,
            _key: &'a str,
            name: &'a str,
            model: &'a str,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.relaunched
                    .lock()
                    .unwrap()
                    .push((name.to_owned(), model.to_owned()));
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn spawns_one_orchestrator_and_leaves_a_live_one_alone() {
        let db = keeper_db();
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        assert_eq!(fake.tick(&mut memory, T0).await, ["spawned O0"]);
        assert_eq!(
            fake.tick(&mut memory, T0 + 60.0).await,
            Vec::<String>::new()
        );
        assert_eq!(fake.names(), ["O0"]);
        assert_eq!(*fake.spawned.lock().unwrap(), [None]);
    }

    #[tokio::test]
    async fn a_pane_gone_on_two_ticks_is_respawned_and_one_gone_tick_is_not() {
        let db = keeper_db();
        add_orchestrator(&db.lock().unwrap(), "Old", None);
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        fake.gone.lock().unwrap().push("p-Old".to_owned());
        assert_eq!(fake.tick(&mut memory, T0).await, Vec::<String>::new());
        assert_eq!(
            fake.tick(&mut memory, T0 + 60.0).await,
            ["Old: pane gone", "spawned O0"]
        );
        assert_eq!(fake.names(), ["O0"]);
    }

    #[tokio::test]
    async fn a_session_host_error_never_reads_as_a_gone_pane() {
        let db = keeper_db();
        add_orchestrator(&db.lock().unwrap(), "Old", None);
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        *fake.host_down.lock().unwrap() = true;
        fake.tick(&mut memory, T0).await;
        fake.tick(&mut memory, T0 + 60.0).await;
        assert!(fake.spawned.lock().unwrap().is_empty());
        assert!(memory.suspect.is_empty(), "{:?}", memory.suspect);
    }

    #[tokio::test]
    async fn a_failed_spawn_waits_out_its_backoff_before_the_next_try() {
        let db = keeper_db();
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        *fake.fail_spawn.lock().unwrap() = true;
        fake.tick(&mut memory, T0).await;
        *fake.fail_spawn.lock().unwrap() = false;
        assert_eq!(
            fake.tick(&mut memory, T0 + 60.0).await,
            Vec::<String>::new()
        );
        assert_eq!(
            fake.tick(&mut memory, T0 + SPAWN_BACKOFF_SECONDS).await,
            ["spawned O0"]
        );
    }

    #[tokio::test]
    async fn a_set_model_relaunches_a_live_one_on_another_and_spawns_a_missing_one_on_it() {
        let db = keeper_db();
        {
            let db = db.lock().unwrap();
            add_orchestrator(&db, "Old", Some("anthropic/a"));
            store_value(&db, KEY, ORCHESTRATOR_MODEL, " anthropic/b ", T0).unwrap();
        }
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        // Mid-turn it is left on its model.
        *fake.state.lock().unwrap() = "working";
        assert_eq!(fake.tick(&mut memory, T0).await, Vec::<String>::new());
        *fake.state.lock().unwrap() = "idle";
        assert_eq!(
            fake.tick(&mut memory, T0 + 30.0).await,
            ["Old: relaunched on anthropic/b"]
        );
        assert_eq!(
            *fake.relaunched.lock().unwrap(),
            [("Old".to_owned(), "anthropic/b".to_owned())]
        );
        db.lock()
            .unwrap()
            .conn()
            .execute("DELETE FROM sessions WHERE profile='orchestrator'", [])
            .unwrap();
        fake.tick(&mut memory, T0 + 60.0).await;
        assert_eq!(
            *fake.spawned.lock().unwrap(),
            [Some("anthropic/b".to_owned())]
        );
    }

    #[tokio::test]
    async fn a_stopped_workspace_spawns_nothing() {
        let db = keeper_db();
        db.lock()
            .unwrap()
            .conn()
            .execute(
                "UPDATE workspaces SET stopped_ts=? WHERE key=?",
                rusqlite::params![T0, KEY],
            )
            .unwrap();
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        assert_eq!(fake.tick(&mut memory, T0).await, Vec::<String>::new());
        assert_eq!(fake.names(), Vec::<String>::new());
    }
}
