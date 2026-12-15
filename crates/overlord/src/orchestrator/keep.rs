//! overlordd keeps one orchestrator (and one sweeper) per running workspace, the way it keeps the reviewer pool (`reviewer::pool`) at a
//! size of one. A missing orchestrator is spawned; one whose pane is gone on two ticks in a row (one session host
//! hiccup never respawns it) is spawned again, on the role's model (`role_models`); a live one keeps the model it runs.
//! A spawn that fails waits `reviewers.spawn-backoff-seconds` before the next try. A stopped workspace is
//! left alone. The daemon's `orchestrator` pass ([`OrchestratorPass`]) keeps every
//! workspace's.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::{
    SPAWN_BACKOFF_SECONDS, SPAWN_BACKOFF_SETTING, SWEEPER_ENABLED, stored_value,
};
use crate::daemon::boot::Pass;
use crate::locks::lock;
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_host::SessionPane;
use crate::store::sessions::{Session, standing_sessions};
use crate::store::stored::stored_int;
use crate::store::workspaces::{is_stopped, list_workspaces};
use crate::swarm::Swarm;
use crate::swarm::spawn::{SpecialSpawn, spawn_special};

/// A standing role kept one per workspace: its profile, and whether the workspace wants it spawned now.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    pub profile: Profile,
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
    wanted: always,
};

/// The sweeper is spawned while `sweeper.enabled` is on; one already running is left alone when it goes off.
pub const SWEEPER: Standing = Standing {
    profile: Profile::Sweeper,
    wanted: sweeper_on,
};

/// A whole number of seconds setting as `f64`: every backoff of a standing keeper is seconds, far below `2^53`.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a stored number of seconds, far below f64's exact range"
)]
pub(crate) fn seconds(db: &Db, key: &str, id: &str, fallback: i64) -> Result<f64, Error> {
    Ok(stored_int(db, key, id, fallback)? as f64)
}

/// Whether a standing session's pane is alive, from the session host's answer to its `status` (none: the session has
/// no pane, so it is not). An error is the session host's silence, which says nothing of the pane.
pub(crate) async fn pane_alive(
    status: Option<BoxFuture<'_, Option<SessionPane>>>,
) -> Result<bool, Error> {
    match status {
        Some(status) => Ok(status.await?.is_some()),
        None => Ok(false),
    }
}

/// What one tick's pane read makes of a standing session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaneLife {
    Alive,
    /// Gone on this tick only: one session host hiccup never respawns it.
    Suspect,
    /// Gone on this tick and the last: it is dead.
    Dead,
}

/// Fold this tick's pane read of `id` into `suspect` (the ids whose pane read gone on the last tick): gone twice in a
/// row means dead, and a dead or alive id leaves the set.
pub(crate) fn pane_life(suspect: &mut HashSet<String>, id: &str, alive: bool) -> PaneLife {
    if alive {
        suspect.remove(id);
        return PaneLife::Alive;
    }
    if suspect.insert(id.to_owned()) {
        return PaneLife::Suspect;
    }
    suspect.remove(id);
    PaneLife::Dead
}

/// Whether `id`'s last spawn failed (`failed` holds when) less than `backoff` seconds before `now`: no try yet.
pub(crate) fn backing_off(failed: &HashMap<String, f64>, id: &str, now: f64, backoff: f64) -> bool {
    failed
        .get(id)
        .is_some_and(|failed_at| now - failed_at < backoff)
}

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
    /// Spawn the workspace's session of the role on the role's model; its name.
    fn spawn<'a>(&'a self, key: &'a str) -> BoxFuture<'a, String>;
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
    let (row, wanted, backoff) = {
        let db = lock(db);
        if is_stopped(&db, key)? {
            return Ok(Vec::new());
        }
        let row: Option<Session> = standing_sessions(&db, key)?
            .into_iter()
            .find(|a| a.profile == Some(standing.profile));
        let backoff = seconds(&db, key, SPAWN_BACKOFF_SETTING, SPAWN_BACKOFF_SECONDS)?;
        (row, (standing.wanted)(&db, key)?, backoff)
    };
    let mut out = Vec::new();
    if let Some(row) = &row {
        let alive = match pane_alive(row.pane.as_deref().map(|pane| ops.status(pane))).await {
            Ok(alive) => alive,
            // The session host did not answer: nothing is known of the pane, so nothing moves this tick.
            Err(e) => {
                tracing::info!(
                    "orchestrator {key}: status of {}: {}",
                    row.name,
                    e.message()
                );
                return Ok(out);
            }
        };
        if pane_life(&mut memory.suspect, key, alive) != PaneLife::Dead {
            return Ok(out);
        }
        out.push(format!("{}: pane gone", row.name));
    }
    if !wanted || backing_off(&memory.failed, key, now, backoff) {
        return Ok(out);
    }
    match ops.spawn(key).await {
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

/// Spawn the workspace's session of `profile` on `model` (none: the role's): the special-role spawn.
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

    fn spawn<'a>(&'a self, key: &'a str) -> BoxFuture<'a, String> {
        Box::pin(spawn_standing(self.0, key, self.1, None))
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

    use super::{KeepMemory, KeepOps, ORCHESTRATOR, keep_standing};
    use crate::config::stored::SPAWN_BACKOFF_SECONDS;
    use crate::rpc::backend::BoxFuture;
    use crate::session_host::SessionPane;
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
        spawned: Mutex<Vec<String>>,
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

        fn spawn<'a>(&'a self, key: &'a str) -> BoxFuture<'a, String> {
            Box::pin(async move {
                if *self.fail_spawn.lock().unwrap() {
                    return Err(Error::refused("session host down"));
                }
                let mut spawned = self.spawned.lock().unwrap();
                let name = format!("O{}", spawned.len());
                spawned.push(name.clone());
                let db = self.db.lock().unwrap();
                db.conn()
                    .execute(
                        "DELETE FROM sessions WHERE profile='orchestrator' AND workspace=?",
                        [key],
                    )
                    .unwrap();
                add_orchestrator(&db, &name, None);
                Ok(name)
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
        assert_eq!(*fake.spawned.lock().unwrap(), ["O0"]);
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
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of seconds"
    )]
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
            fake.tick(&mut memory, T0 + SPAWN_BACKOFF_SECONDS as f64)
                .await,
            ["spawned O0"]
        );
    }

    #[tokio::test]
    async fn a_live_one_on_another_model_than_its_role_s_is_left_on_it() {
        let db = keeper_db();
        {
            let db = db.lock().unwrap();
            add_orchestrator(&db, "Old", Some("anthropic/a"));
            crate::role_models::write_role_model(
                &db,
                KEY,
                crate::profile::Profile::Orchestrator,
                &crate::role_models::RoleModel {
                    model: Some("anthropic/b".to_owned()),
                    effort: None,
                },
                T0,
            )
            .unwrap();
        }
        let fake = Fake::new(&db);
        let mut memory = KeepMemory::default();
        assert_eq!(fake.tick(&mut memory, T0).await, Vec::<String>::new());
        assert!(fake.spawned.lock().unwrap().is_empty());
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

    #[test]
    fn a_pane_is_dead_only_when_gone_twice_in_a_row() {
        use super::{PaneLife, pane_life};
        let mut suspect = std::collections::HashSet::new();
        assert_eq!(pane_life(&mut suspect, "w:1", false), PaneLife::Suspect);
        assert_eq!(pane_life(&mut suspect, "w:1", true), PaneLife::Alive);
        assert!(suspect.is_empty(), "a live read clears the suspicion");
        assert_eq!(pane_life(&mut suspect, "w:1", false), PaneLife::Suspect);
        assert_eq!(pane_life(&mut suspect, "w:2", false), PaneLife::Suspect);
        assert_eq!(pane_life(&mut suspect, "w:1", false), PaneLife::Dead);
        assert_eq!(suspect.len(), 1, "a dead id leaves the set: {suspect:?}");
        assert_eq!(pane_life(&mut suspect, "w:1", false), PaneLife::Suspect);
    }

    #[test]
    fn a_failed_spawn_backs_off_for_exactly_its_backoff() {
        use super::backing_off;
        let failed = std::collections::HashMap::from([("w".to_owned(), 100.0)]);
        assert!(backing_off(&failed, "w", 129.0, 30.0));
        assert!(!backing_off(&failed, "w", 130.0, 30.0));
        assert!(!backing_off(&failed, "other", 100.0, 30.0));
    }
}
