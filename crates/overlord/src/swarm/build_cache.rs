//! Freeing a closed ticket's build caches: `target/` and `node_modules/.cache` inside the worktree overlord recorded
//! for it (8 to 58 GB each; 69 closed worktrees once filled the host's disk). The worktree and its git state stay. A
//! close hook of `TicketHooks::baseline()` hands the delete to a detached OS thread and returns, and [`sweep_at_boot`]
//! frees the worktrees of tickets closed before the same way. Never a tokio blocking task: a verb runs on a per-call
//! runtime whose drop waits for every blocking task already started, so the close's reply would wait for the delete.
//!
//! What is deleted is bounded four ways: only a worktree a closed ticket records by an absolute path and no open ticket
//! records, links resolved, read again right before the delete; only a linked git worktree (`git rev-parse` gives a
//! `--git-dir` other than its `--git-common-dir`: never a clone, a submodule or a `--separate-git-dir` checkout); only a
//! cache git ignores and holds no tracked file of; only a cache path whose every component is a real directory, so a
//! symlinked `target` (or `node_modules`) is left alone and its target never reached. `remove_dir_all` removes a link
//! met inside a cache without following it.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::physical_path::physical_path;
use overlord_core::{Error, RealExec};
use overlord_db::Db;

use super::Swarm;
use super::tickets::{CloseHook, HookFuture};
use crate::store::tickets::Closed;

/// The cache directories freed, relative to the worktree's top.
pub const BUILD_CACHES: [&str; 2] = ["target", "node_modules/.cache"];

/// Ceiling on one git call.
const GIT_TIMEOUT: Duration = Duration::from_secs(30);

/// One cache directory removed, and the disk space it gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreedCache {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Remove [`BUILD_CACHES`] inside `worktree`, a linked git worktree. Nothing is removed when it is not one; a cache
/// that is missing, reached through a link, tracked or not ignored is left as it is; a cache that fails to go is
/// logged and the next one still goes. Each removal is logged.
pub fn free_build_caches(exec: &dyn Exec, worktree: &Path) -> Vec<FreedCache> {
    if !is_linked_worktree(exec, worktree) {
        return Vec::new();
    }
    let mut freed = Vec::new();
    for cache in BUILD_CACHES {
        let path = worktree.join(cache);
        if !real_directory_path(worktree, cache) || !disposable(exec, worktree, cache) {
            continue;
        }
        let bytes = freed_bytes(&path);
        if let Err(e) = std::fs::remove_dir_all(&path) {
            tracing::info!("build cache: removing {}: {e}", path.display());
            continue;
        }
        tracing::info!(
            "build cache: freed {} ({} MB)",
            path.display(),
            bytes / 1_000_000
        );
        freed.push(FreedCache { path, bytes });
    }
    freed
}

fn git(exec: &dyn Exec, dir: &Path, words: &[&str]) -> Option<String> {
    let mut argv = vec!["git", "-C", dir.to_str()?];
    argv.extend_from_slice(words);
    let ran = exec.run(&Call::new(argv).timeout(GIT_TIMEOUT));
    (ran.code == 0).then_some(ran.out)
}

/// `worktree` is the top of a linked git worktree: an absolute real directory (not a link) whose git dir is not its
/// common dir.
fn is_linked_worktree(exec: &dyn Exec, worktree: &Path) -> bool {
    if !worktree.is_absolute() || !std::fs::symlink_metadata(worktree).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let Some(out) = git(
        exec,
        worktree,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ],
    ) else {
        return false;
    };
    let mut lines = out.lines().map(str::trim);
    match (lines.next(), lines.next()) {
        (Some(dir), Some(common)) => !dir.is_empty() && !common.is_empty() && dir != common,
        _ => false,
    }
}

/// Git ignores `cache` in `worktree` and tracks no file under it.
fn disposable(exec: &dyn Exec, worktree: &Path, cache: &str) -> bool {
    let ignored = git(exec, worktree, &["check-ignore", "-q", cache]).is_some();
    let untracked =
        git(exec, worktree, &["ls-files", "--", cache]).is_some_and(|out| out.trim().is_empty());
    if !(ignored && untracked) {
        tracing::info!(
            "build cache: {} kept, git tracks it or does not ignore it",
            worktree.join(cache).display()
        );
    }
    ignored && untracked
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

/// The disk space removing `dir` gives back: each entry's blocks, links counted as themselves and never followed, a
/// hard-linked file only once all its links lie under `dir` (cargo hard-links its outputs); unreadable entries count
/// nothing.
fn freed_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut links: HashMap<(u64, u64), u64> = HashMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(m) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if m.is_dir() {
                pending.push(entry.path());
            } else if m.nlink() > 1 {
                let seen = links.entry((m.dev(), m.ino())).or_insert(0);
                *seen += 1;
                if *seen < m.nlink() {
                    continue;
                }
            }
            total += m.blocks() * 512;
        }
    }
    total
}

/// The worktrees open tickets record, in every workspace, links resolved.
pub(crate) fn open_worktrees(db: &Db) -> Result<Vec<PathBuf>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT worktree FROM subjects WHERE closed_ts IS NULL AND worktree IS NOT NULL AND worktree != ''",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(physical_path(Path::new(&row?)));
    }
    Ok(out)
}

/// The worktrees closed tickets record by an absolute path that no open ticket records, links resolved, each once,
/// sorted.
pub fn closed_worktrees(db: &Db) -> Result<Vec<PathBuf>, Error> {
    let open = open_worktrees(db)?;
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT worktree FROM subjects WHERE closed_ts IS NOT NULL AND worktree IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut closed = Vec::new();
    for row in rows {
        let recorded = PathBuf::from(row?);
        if recorded.is_absolute() {
            closed.push(physical_path(&recorded));
        }
    }
    closed.retain(|w| !open.contains(w));
    closed.sort();
    closed.dedup();
    Ok(closed)
}

/// Free the build caches of `worktree`, recorded by a ticket just closed, unless an open ticket records it too. The
/// open tickets are read under the lock, which is released before anything is removed.
pub fn free_closed_worktree(
    db: &Mutex<Db>,
    exec: &dyn Exec,
    worktree: &Path,
) -> Result<Vec<FreedCache>, Error> {
    let worktree = physical_path(worktree);
    let open = open_worktrees(&db.lock().unwrap_or_else(PoisonError::into_inner))?;
    if open.contains(&worktree) {
        tracing::info!(
            "build cache: {} kept, an open ticket works in it",
            worktree.display()
        );
        return Ok(Vec::new());
    }
    Ok(free_build_caches(exec, &worktree))
}

/// Free the build caches of every worktree [`closed_worktrees`] lists, the open tickets read again before each one.
pub fn sweep(db: &Db, exec: &dyn Exec) -> Result<Vec<FreedCache>, Error> {
    let mut freed = Vec::new();
    for worktree in closed_worktrees(db)? {
        if open_worktrees(db)?.contains(&worktree) {
            continue;
        }
        freed.extend(free_build_caches(exec, &worktree));
    }
    Ok(freed)
}

/// Run `work` on a detached OS thread named `build-cache`: nothing waits for it, no runtime's drop included.
fn detached<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<std::thread::JoinHandle<T>> {
    match std::thread::Builder::new()
        .name("build-cache".to_owned())
        .spawn(work)
    {
        Ok(handle) => Some(handle),
        Err(e) => {
            tracing::info!("build cache: no thread to free caches on: {e}");
            None
        }
    }
}

/// overlordd's start: [`sweep`] on its own db handle, on a detached thread the start never waits for.
pub fn sweep_at_boot(
    open_db: Arc<dyn Fn() -> Result<Db, Error> + Send + Sync>,
    exec: Arc<dyn Exec>,
) {
    detached(
        move || match open_db().and_then(|db| sweep(&db, exec.as_ref())) {
            Ok(freed) => tracing::info!(
                "build cache: boot sweep freed {} caches, {} MB",
                freed.len(),
                freed.iter().map(|f| f.bytes).sum::<u64>() / 1_000_000
            ),
            Err(e) => tracing::info!("build cache: boot sweep failed: {}", e.message()),
        },
    );
}

/// The close hook that frees the closed ticket's build caches on a detached thread. `exec` runs git: none means the
/// real one.
#[derive(Debug, Default)]
pub struct FreeBuildCaches {
    pub exec: Option<Arc<dyn Exec>>,
}

impl FreeBuildCaches {
    /// Start the delete for `closed`'s worktree; `None` when it records no absolute one (or no thread starts). The
    /// handle answers what was freed; dropping it detaches the delete.
    pub fn queue(
        &self,
        swarm: &Swarm,
        closed: &Closed,
    ) -> Option<std::thread::JoinHandle<Result<Vec<FreedCache>, Error>>> {
        let worktree = PathBuf::from(closed.ticket.worktree.as_deref()?);
        if !worktree.is_absolute() {
            return None;
        }
        let exec: Arc<dyn Exec> = self
            .exec
            .clone()
            .unwrap_or_else(|| Arc::new(RealExec::new(swarm.env.clone())));
        let db = Arc::clone(&swarm.db);
        let slug = closed.ticket.slug.clone();
        detached(move || {
            let freed = free_closed_worktree(&db, exec.as_ref(), &worktree);
            if let Err(e) = &freed {
                tracing::info!("close {slug}: free build caches: {}", e.message());
            }
            freed
        })
    }
}

impl CloseHook for FreeBuildCaches {
    fn name(&self) -> &'static str {
        "free build caches"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, _key: &'a str, closed: &'a Closed) -> HookFuture<'a> {
        Box::pin(async move {
            drop(self.queue(swarm, closed));
            Ok(())
        })
    }
}
