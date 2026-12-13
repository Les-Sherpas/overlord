//! The daily clean of artifacts: an artifact is kept 30 days after it ended, then its row and, for an archived one,
//! the archive folder `lavish::archive` wrote go. The `artifacts-clean` cron row fires the `artifacts.clean` job.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Map, Value, json};

use super::store::{self, Artifact, ArtifactState};
use crate::config::stored::{LAVISH_KEEP_SECONDS, LAVISH_KEEP_SETTING};
use crate::cron::seed::{CronSeed, ensure_host_cron};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use crate::store::stored::stored_int;
use crate::store::workspaces::host_workspace;

pub const ARTIFACTS_CRON: &str = "artifacts-clean";
pub const ARTIFACTS_SCHEDULE: &str = "17 4 * * *";
/// Delete the rows that ended at least `lavish.keep-seconds` before `now`, and the archive folders of the archived
/// ones. The setting is per workspace, so each row is weighed against its own. A folder is removed only when it is the
/// row's own, `<state>/artifacts/<slug>/<id>/` holding `index.html`: an `ended` row still points at the author's own
/// file. A folder that cannot be removed keeps its row, to be tried at the next run. Then the day's retention pass
/// ([`crate::retention`]) on the same handle and clock.
pub fn clean(db: &Db, state: &Path, now: f64) -> Result<Value, Error> {
    let archives = state.join("artifacts");
    let archives = std::fs::canonicalize(&archives).unwrap_or(archives);
    let (mut rows, mut removed) = (0_u64, 0_u64);
    let keeps = keeps(db)?;
    // The earliest the query may list: no row any workspace still keeps is read.
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of seconds"
    )]
    let earliest = keeps
        .values()
        .copied()
        .fold(LAVISH_KEEP_SECONDS as f64, f64::min);
    for artifact in store::ended_before(db, now - earliest)? {
        let keep = keeps.get(&artifact.workspace).copied().unwrap_or(earliest);
        if artifact.ended_ts.is_some_and(|ended| now - ended < keep) {
            continue;
        }
        if let Some(folder) = own_folder(&artifact, &archives) {
            match std::fs::remove_dir_all(folder) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::info!(
                        "overlordd: artifacts-clean: {}: {}: {e}",
                        artifact.id,
                        folder.display()
                    );
                    continue;
                }
            }
        }
        if store::delete(db, &artifact.workspace, &artifact.id)? {
            rows += 1;
        }
    }
    let retention = crate::retention::prune(db, now)?;
    Ok(json!({
        "rows": rows,
        "archives": removed,
        "retention": retention.json(),
    }))
}

/// The archive folder `lavish::archive` wrote for `artifact`: an archived row's `<archives>/<slug>/<id>/index.html`,
/// its folder named by the row's id. None for anything else.
fn own_folder<'a>(artifact: &'a Artifact, archives: &Path) -> Option<&'a Path> {
    let folder = artifact.file.parent()?;
    let own = artifact.state == ArtifactState::Archived
        && artifact
            .file
            .file_name()
            .is_some_and(|name| name == "index.html")
        && folder
            .file_name()
            .is_some_and(|name| name == artifact.id.as_str())
        && folder.parent().and_then(Path::parent) == Some(archives);
    own.then_some(folder)
}

/// `artifacts.clean`: payload `{}`; `{rows, archives}`. The sync file work runs in the blocking pool on its own db handle.
pub async fn artifacts_clean(_p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let db_path: PathBuf = deps
        .db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .path()
        .to_owned();
    let state = StateDir::resolve(&deps.env)?.path().to_owned();
    let now = deps.clock.now();
    let env = deps.env.clone();
    tokio::task::spawn_blocking(move || {
        let db = Db::open(&db_path, &env)?;
        clean(&db, &state, now)
    })
    .await
    .map_err(Error::internal)?
}

/// The job table this layer adds.
pub fn lavish_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![("artifacts.clean", handler(artifacts_clean))]
}

/// Every workspace's `lavish.keep-seconds`, in seconds: an artifact is weighed against the keep of the workspace that
/// made it, so a workspace that keeps them longer than another never loses a row to the other's setting.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a stored number of seconds, far below f64's exact range"
)]
fn keeps(db: &Db) -> Result<std::collections::BTreeMap<String, f64>, Error> {
    let mut keeps = std::collections::BTreeMap::new();
    for key in crate::store::workspaces::workspace_keys(db)? {
        let keep = stored_int(db, &key, LAVISH_KEEP_SETTING, LAVISH_KEEP_SECONDS)? as f64;
        keeps.insert(key, keep);
    }
    Ok(keeps)
}

/// overlordd's start: add the daily `artifacts-clean` row to the host workspace (`OVERLORD_ARTIFACTS_WORKSPACE`,
/// `host_workspace`) if no workspace has one. An edited or disabled row is left as it is.
pub fn ensure_artifacts_schedule(db: &Db, env: &Env, now: f64) -> Result<String, Error> {
    let row = CronSeed {
        name: ARTIFACTS_CRON.to_owned(),
        schedule: ARTIFACTS_SCHEDULE.to_owned(),
        action: "artifacts.clean".to_owned(),
        args: Map::new(),
    };
    ensure_host_cron(
        db,
        &host_workspace(db, env, "OVERLORD_ARTIFACTS_WORKSPACE")?,
        &row,
        now,
    )
}
