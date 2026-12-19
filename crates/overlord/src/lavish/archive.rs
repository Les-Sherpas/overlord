//! Archiving a closed ticket's artifacts: lavish's `export` inlines a page's local assets into one file, so what the user
//! reviewed outlives the worktree it was written in. A close hook of `TicketHooks::baseline()`, run inside the close,
//! before anything removes the checkout. `export` needs no lavish server, so this runs with lavish stopped.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Error, RealExec};

use super::store::{self, Artifact, ArtifactState};
use super::tools::Tools;
use crate::future::BoxFuture;
use crate::store::tickets::Closed;
use crate::swarm::Swarm;
use crate::swarm::panes::artifacts_dir;
use crate::swarm::tickets::CloseHook;

/// One export's ceiling: node plus a page and its local assets.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of what lavish printed a failure's message keeps.
const SAID_MAX: usize = 300;

/// The close hook that archives the closed ticket's artifacts. `exec` is how `export` runs: none means the real one.
#[derive(Debug, Default)]
pub struct ArchiveArtifacts {
    pub exec: Option<Arc<dyn Exec>>,
}

impl CloseHook for ArchiveArtifacts {
    fn name(&self) -> &'static str {
        "archive artifacts"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let real;
            let exec: &dyn Exec = if let Some(exec) = &self.exec {
                exec.as_ref()
            } else {
                real = RealExec::new(swarm.env.clone());
                &real
            };
            archive_ticket(swarm, exec, key, &closed.ticket.slug).await
        })
    }
}

/// End the ticket's open artifacts, then export each non-archived one to `<state>/artifacts/<workspace slug>/<id>/index.html`.
/// A failed export leaves its row `ended`; the others go on, and the error names each failure.
pub async fn archive_ticket(
    swarm: &Swarm,
    exec: &dyn Exec,
    key: &str,
    slug: &str,
) -> Result<(), Error> {
    let pending: Vec<Artifact> = {
        let db = swarm.db();
        store::list(
            &db,
            key,
            None,
            Some(slug),
            Some(store::ArtifactKind::Lavish),
        )?
        .into_iter()
        .filter(|a| a.state != ArtifactState::Archived)
        .collect()
    };
    if pending.is_empty() {
        return Ok(());
    }
    {
        let db = swarm.db();
        let now = swarm.now();
        for artifact in pending.iter().filter(|a| a.state == ArtifactState::Open) {
            store::set_ended(&db, key, &artifact.id, now)?;
        }
    }
    let tools = Tools::of(&swarm.env, exec)?;
    let dir = artifacts_dir(key, swarm.state_dir()?.path());
    let mut failed = Vec::new();
    for artifact in &pending {
        match export(exec, &tools, artifact, &dir).await {
            Ok(archive) => {
                let db = swarm.db();
                store::set_archived(&db, key, &artifact.id, &archive, swarm.now())?;
            }
            Err(why) => failed.push(format!("{}: {why}", artifact.id)),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(Error::internal(format!(
            "not archived, left ended: {}",
            failed.join("; ")
        )))
    }
}

/// One `export` into the artifact's own folder, `<dir>/<id>/index.html` (lavish serves a page's whole folder, so no two
/// archives share one): the archive's canonical path, or what went wrong. A failure removes the folder.
async fn export(
    exec: &dyn Exec,
    tools: &Tools,
    artifact: &Artifact,
    dir: &Path,
) -> Result<PathBuf, String> {
    let folder = dir.join(&artifact.id);
    // `export` writes its output without creating the folder. Canonical, so the path lavish is told, the path the row
    // keeps and the path the clean later compares are one.
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    let folder = tokio::fs::canonicalize(&folder)
        .await
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    let out = folder.join("index.html");
    let args = [
        "export".to_owned(),
        artifact.file.to_string_lossy().into_owned(),
        "--out".to_owned(),
        out.to_string_lossy().into_owned(),
    ];
    let mut call = Call::new(tools.argv(&args)).timeout(EXPORT_TIMEOUT);
    for (name, value) in tools.env() {
        call = call.env_add(&name, value);
    }
    let ran = exec.run_async(&call).await;
    if ran.timed_out || ran.code != 0 || !out.is_file() {
        let _ = tokio::fs::remove_dir_all(&folder).await;
        if ran.timed_out {
            return Err(format!(
                "export timed out after {} s",
                EXPORT_TIMEOUT.as_secs()
            ));
        }
        let said: String = format!("{}\n{}", ran.out.trim(), ran.err.trim())
            .trim()
            .chars()
            .take(SAID_MAX)
            .collect();
        return Err(format!("export exited {}: {said}", ran.code));
    }
    Ok(out)
}
