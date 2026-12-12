//! The backup domain's job handler, the run the `backup` cron row fires. The run is sync I/O,
//! so it goes to the blocking pool with its own db handle: the daemon's shared handle is never held across a copy.

use std::path::PathBuf;
use std::sync::PoisonError;

use overlord_core::{Error, RealExec};
use overlord_db::Db;
use serde_json::Value;

use super::snapshot::SnapshotSources;
use super::{Failure, run_recorded};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};

/// `backup.run`: payload `{target?}`; the run's `{file, bytes, parts, pruned}`. A failure is recorded and logged by
/// [`run_recorded`]; the job stores it as `Error: <message>`.
pub async fn backup_run(p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let target = p.get("target").and_then(Value::as_str).map(str::to_owned);
    let db_path: PathBuf = deps
        .db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .path()
        .to_owned();
    let run = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let db = Db::open(&db_path, &deps.env)?;
        let sources = SnapshotSources {
            db_file: Some(db_path),
            ..SnapshotSources::default()
        };
        let out = run_recorded(
            &db,
            &deps.env,
            &RealExec::new(deps.env.clone()),
            deps.clock.as_ref(),
            target.as_deref(),
            &sources,
        )?;
        Ok(out.json())
    })
    .await
    .map_err(Error::internal)?;
    run.map_err(|f| Error::internal(f.message()))
}

/// The job table this layer adds (`BACKUP_HANDLERS`).
pub fn backup_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![("backup.run", handler(backup_run))]
}
