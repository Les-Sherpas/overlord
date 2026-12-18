//! The backup domain's job handler, the run the `backup` cron row fires. The run is sync I/O,
//! so it goes to the blocking pool with its own db handle: the daemon's shared handle is never held across a copy.

use std::path::PathBuf;

use overlord_core::{Error, RealExec};
use overlord_db::Db;
use serde_json::{Value, json};

use super::snapshot::SnapshotSources;
use super::{Failure, run_recorded};
use crate::config::daemon::configured_backup_target;
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use crate::locks::lock;

/// `backup.run`: payload `{target?}`; the run's `{file, bytes, parts, pruned}`. A failure is recorded and logged by
/// [`run_recorded`]; the job stores it as `Error: <message>`. With no target in the payload and no `backup.target`
/// set, the run is a skip (`{skipped}`: the job is done, no `backups` row): a host deliberately without a target
/// keeps a `backup` row (one carried over from an earlier install) without a failed job every hour. `backup run` by
/// hand still fails, naming `backup.target`.
pub async fn backup_run(p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let target = p
        .get("target")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    if target.is_none() && configured_backup_target(&deps.env)?.is_none() {
        return Ok(json!({ "skipped": "no backup.target" }));
    }
    let db_path: PathBuf = lock(&deps.db).path().to_owned();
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
