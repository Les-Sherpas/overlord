//! Freeing a closed ticket's build caches: `target/` and `node_modules/.cache` inside the worktree overlord recorded
//! for it (8 to 58 GB each; 69 closed worktrees once filled the host's disk). The worktree and its git state stay. A
//! close hook of `TicketHooks::baseline()` queues the delete on the blocking pool and returns, so a slow delete never
//! holds a close; [`sweep_at_boot`] frees the worktrees of tickets closed before.
//!
//! What is deleted is bounded three ways: only a worktree a closed ticket records and no open ticket records, links
//! resolved; only one that is a linked git worktree (its `.git` a file, never a clone's directory, so a shared checkout
//! recorded by an older dispatch is never touched); only a cache path whose every component is a real directory, so
//! a symlinked `target` (or `node_modules`) is left alone and its target never reached. `remove_dir_all` removes a
//! link met inside a cache without following it.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::physical_path::physical_path;
use overlord_db::Db;

use super::Swarm;
use super::tickets::{CloseHook, HookFuture};
use crate::store::tickets::Closed;

/// The cache directories freed, relative to the worktree's top.
pub const BUILD_CACHES: [&str; 2] = ["target", "node_modules/.cache"];

/// One cache directory removed, and the disk space its files held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreedCache {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Remove [`BUILD_CACHES`] inside `worktree`, a linked git worktree. Nothing is removed when it is not one; a cache
/// that is missing, or reached through a link, is left as it is. Each removal is logged.
pub fn free_build_caches(worktree: &Path) -> Result<Vec<FreedCache>, Error> {
    if !is_linked_worktree(worktree) {
        return Ok(Vec::new());
    }
    let mut freed = Vec::new();
    for cache in BUILD_CACHES {
        let path = worktree.join(cache);
        if !real_directory_path(worktree, cache) {
            continue;
        }
        let bytes = disk_bytes(&path);
        std::fs::remove_dir_all(&path)
            .map_err(|e| Error::internal(format!("removing {}: {e}", path.display())))?;
        tracing::info!(
            "build cache: freed {} ({} MB)",
            path.display(),
            bytes / 1_000_000
        );
        freed.push(FreedCache { path, bytes });
    }
    Ok(freed)
}

/// `worktree` is the top of a linked git worktree: a real directory whose `.git` is a regular file pointing at its
/// clone. A clone's own checkout has a `.git` directory, and a link is never taken for either.
fn is_linked_worktree(worktree: &Path) -> bool {
    worktree.is_absolute()
        && std::fs::symlink_metadata(worktree).is_ok_and(|m| m.is_dir())
        && std::fs::symlink_metadata(worktree.join(".git")).is_ok_and(|m| m.is_file())
}

/// Every component of `relative` under `top` exists and is a directory, not a link to one.
fn real_directory_path(top: &Path, relative: &str) -> bool {
    let mut at = top.to_path_buf();
    for part in relative.split('/') {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(m) if m.file_type().is_symlink() => {
                tracing::info!("build cache: {} is a link, not followed", at.display());
                return false;
            }
            _ => return false,
        }
    }
    true
}

/// The disk space the files under `dir` hold, links counted as themselves and never followed; unreadable entries
/// count nothing.
fn disk_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(m) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            total += m.blocks() * 512;
            if m.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    total
}

/// The worktrees open tickets record, in every workspace, links resolved.
fn open_worktrees(db: &Db) -> Result<Vec<PathBuf>, Error> {
    recorded_worktrees(db, "closed_ts IS NULL")
}

fn recorded_worktrees(db: &Db, filter: &str) -> Result<Vec<PathBuf>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT DISTINCT worktree FROM subjects WHERE {filter} AND worktree IS NOT NULL AND worktree != ''"
    ))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(physical_path(Path::new(&row?)));
    }
    Ok(out)
}

/// The worktrees closed tickets record that no open ticket records, links resolved, each once, sorted.
pub fn closed_worktrees(db: &Db) -> Result<Vec<PathBuf>, Error> {
    let open = open_worktrees(db)?;
    let mut closed: Vec<PathBuf> = recorded_worktrees(db, "closed_ts IS NOT NULL")?
        .into_iter()
        .filter(|w| !open.contains(w))
        .collect();
    closed.sort();
    closed.dedup();
    Ok(closed)
}

/// Free the build caches of `worktree`, recorded by a ticket just closed, unless an open ticket records it too. The
/// open tickets are read under the lock, which is released before anything is removed.
pub fn free_closed_worktree(db: &Mutex<Db>, worktree: &Path) -> Result<Vec<FreedCache>, Error> {
    let worktree = physical_path(worktree);
    let open = open_worktrees(&db.lock().unwrap_or_else(PoisonError::into_inner))?;
    if open.contains(&worktree) {
        tracing::info!(
            "build cache: {} kept, an open ticket works in it",
            worktree.display()
        );
        return Ok(Vec::new());
    }
    free_build_caches(&worktree)
}

/// Free the build caches of every worktree [`closed_worktrees`] lists; one worktree's failure is logged and the next
/// goes on.
pub fn sweep(db: &Db) -> Result<Vec<FreedCache>, Error> {
    let mut freed = Vec::new();
    for worktree in closed_worktrees(db)? {
        match free_build_caches(&worktree) {
            Ok(caches) => freed.extend(caches),
            Err(e) => tracing::info!("build cache: {}: {}", worktree.display(), e.message()),
        }
    }
    Ok(freed)
}

/// overlordd's start: [`sweep`] on its own db handle, on the blocking pool, never awaited by the start.
pub fn sweep_at_boot(open_db: Arc<dyn Fn() -> Result<Db, Error> + Send + Sync>) {
    tokio::task::spawn_blocking(move || match open_db().and_then(|db| sweep(&db)) {
        Ok(freed) => tracing::info!(
            "build cache: boot sweep freed {} caches, {} MB",
            freed.len(),
            freed.iter().map(|f| f.bytes).sum::<u64>() / 1_000_000
        ),
        Err(e) => tracing::info!("build cache: boot sweep failed: {}", e.message()),
    });
}

/// The close hook that frees the closed ticket's build caches, off the close: the delete runs on the blocking pool.
#[derive(Debug)]
pub struct FreeBuildCaches;

impl FreeBuildCaches {
    /// Queue the delete for `closed`'s worktree; `None` when it records none. The handle answers what was freed.
    pub fn queue(
        swarm: &Swarm,
        closed: &Closed,
    ) -> Option<tokio::task::JoinHandle<Result<Vec<FreedCache>, Error>>> {
        let worktree = PathBuf::from(
            closed
                .ticket
                .worktree
                .as_deref()
                .filter(|w| !w.is_empty())?,
        );
        let db = Arc::clone(&swarm.db);
        Some(tokio::task::spawn_blocking(move || {
            free_closed_worktree(&db, &worktree)
        }))
    }
}

impl CloseHook for FreeBuildCaches {
    fn name(&self) -> &'static str {
        "free build caches"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, _key: &'a str, closed: &'a Closed) -> HookFuture<'a> {
        Box::pin(async move {
            if let Some(handle) = FreeBuildCaches::queue(swarm, closed) {
                let slug = closed.ticket.slug.clone();
                tokio::spawn(async move {
                    match handle.await {
                        Ok(Ok(_)) => {}
                        Ok(Err(e)) => {
                            tracing::info!("close {slug}: free build caches: {}", e.message());
                        }
                        Err(e) => tracing::info!("close {slug}: free build caches: {e}"),
                    }
                });
            }
            Ok(())
        })
    }
}
