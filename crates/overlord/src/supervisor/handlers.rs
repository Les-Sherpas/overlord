//! The supervisor's job handler (one workspace's pass, on the consumer's connection),
//! and `daemon.ts`'s `seedSupervisor`: the cron row every live workspace runs it from.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::RealExec;
use overlord_core::jobs::{JobName, job_spec};
use overlord_core::state::StateDir;
use overlord_db::Db;
use serde_json::{Map, Value};

use super::pass::{PassDeps, StagnationSeams, pass_workspace};
use super::stalls::{DeadSeen, Relaunch, StallSeams};
use crate::cron::seed::{CronSeed, ensure_live_cron};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler, payload_key};
use crate::locks::lock;
use crate::processes::files::processes_dir;
use crate::processes::tree::SystemTrees;
use crate::rpc::Backend;
use crate::session_host::RpcHost;
use crate::swarm::start::settle_sessions;

/// `supervisor.pass`: one set of session tails read for the whole workspace: incidents, stagnation and the due pushes;
/// then each idle session settled (`swarm::start::settle_sessions`): a waiting ticket started, a session between
/// tickets moved home. Payload `{key}`; the pass's outcome, with `settled` the steps taken.
pub async fn supervisor_pass(
    p: JobPayload,
    deps: JobDeps,
    rpc: Arc<dyn Backend>,
    relaunch: Arc<dyn Relaunch>,
    dead: Arc<DeadSeen>,
) -> Result<Value, Error> {
    let key = payload_key(&p);
    let state = StateDir::resolve(&deps.env);
    let processes = state.as_ref().ok().map(|s| processes_dir(s.path()));
    let exec = RealExec::new(deps.env.clone());
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of seconds, far below f64's exact range"
    )]
    let window = {
        let db = lock(&deps.db);
        crate::store::stored::stored_int(
            &db,
            &key,
            crate::config::stored::INCIDENT_WINDOW_SETTING,
            crate::config::stored::INCIDENT_WINDOW_SECONDS,
        )? as f64
    };
    let out = pass_workspace(&PassDeps {
        db: &deps.db,
        key: &key,
        now: deps.clock.now(),
        notify: deps.notify.as_ref(),
        window,
        rpc: rpc.as_ref(),
        stagnation: StagnationSeams {
            processes: processes.as_deref(),
            trees: &SystemTrees,
            exec: &exec,
        },
        stalls: StallSeams {
            relaunch: relaunch.as_ref(),
            dead: dead.as_ref(),
        },
    })
    .await?;
    let host = RpcHost::new(Arc::clone(&rpc), Arc::clone(&deps.db));
    // After the pass's own work: a settle that fails is logged, never the pass's failure.
    let settled = match state {
        Ok(state) => settle_sessions(&host, &deps.db, &key, state.path(), deps.clock.as_ref())
            .await
            .unwrap_or_else(|e| {
                tracing::info!("settle {key}: {}", e.message());
                Vec::new()
            }),
        Err(e) => {
            tracing::info!("settle {key}: {}", e.message());
            Vec::new()
        }
    };
    let mut out = serde_json::to_value(out).map_err(Error::internal)?;
    if let Some(map) = out.as_object_mut() {
        map.insert("settled".to_owned(), Value::from(settled));
    }
    Ok(out)
}

/// The job table this layer adds (`SUPERVISOR_HANDLERS`): the pass reads the session host through `rpc`, relaunches a
/// dead holder through `relaunch`, and keeps when it first read each one dead across its runs.
pub fn supervisor_handlers(
    rpc: Arc<dyn Backend>,
    relaunch: Arc<dyn Relaunch>,
) -> Vec<(&'static str, JobHandler)> {
    let dead = Arc::new(DeadSeen::default());
    vec![(
        job_spec(JobName::Supervisor).action,
        handler(move |p, deps| {
            supervisor_pass(
                p,
                deps,
                Arc::clone(&rpc),
                Arc::clone(&relaunch),
                Arc::clone(&dead),
            )
        }),
    )]
}

/// The supervisor's cron row: `supervisor-pass`, every minute, queuing `supervisor.pass`.
pub fn supervisor_seed() -> CronSeed {
    let spec = job_spec(JobName::Supervisor);
    CronSeed {
        name: spec.cron.to_owned(),
        schedule: spec.schedule.to_owned(),
        action: spec.action.to_owned(),
        args: Map::new(),
    }
}

/// `seedSupervisor`: give every live workspace the supervisor's cron row if it has none; a row already there, edited
/// or disabled, is left as it is. `{<key>: "added"|"present"}`.
pub fn seed_supervisor(db: &Db, now: f64) -> Result<Value, Error> {
    Ok(Value::Object(
        ensure_live_cron(db, &supervisor_seed(), now)?
            .into_iter()
            .map(|(key, how)| (key, Value::from(how)))
            .collect(),
    ))
}
