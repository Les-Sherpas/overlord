//! The daily clean of artifacts: an artifact is kept 30 days after it ended, then its row and, for an archived one,
//! the archive folder `lavish::archive` wrote go. The `artifacts-clean` cron row fires the `artifacts.clean` job.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Map, Value, json};

use super::store::{self, Artifact, ArtifactState};
use crate::cron::seed::{CronSeed, ensure_host_cron};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use crate::store::workspaces::host_workspace;

pub const ARTIFACTS_CRON: &str = "artifacts-clean";
pub const ARTIFACTS_SCHEDULE: &str = "17 4 * * *";
/// 30 days.
pub const KEEP_SECONDS: f64 = 2_592_000.0;

/// Delete the rows that ended at least [`KEEP_SECONDS`] before `now`, and the archive folders of the archived ones. A
/// folder is removed only when it is the row's own, `<state>/artifacts/<slug>/<id>/` holding `index.html`: an `ended`
/// row still points at the author's own file. A folder that cannot be removed keeps its row, to be tried at the next run.
pub fn clean(db: &Db, state: &Path, now: f64) -> Result<Value, Error> {
    let archives = state.join("artifacts");
    let archives = std::fs::canonicalize(&archives).unwrap_or(archives);
    let (mut rows, mut removed) = (0_u64, 0_u64);
    for artifact in store::ended_before(db, now - KEEP_SECONDS)? {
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
    Ok(json!({ "rows": rows, "archives": removed }))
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
