//! A worker session lives as long as its ticket: when the ticket closes, the session is retired (home closed, brief
//! deleted), by whoever closed it. The main session and the orchestrator hold no ticket of theirs and
//! are never touched; a worker still holding another open ticket (one from before this rule) goes when its last one
//! closes.
//!
//! Once no session works in it any more (its holder retired, or it had none) and no open ticket records it, the closed
//! ticket's git worktree goes too ([`remove_clean_worktree`]) when it is clean: nothing uncommitted, nothing untracked;
//! its branch stays. A dirty one is kept, its build output trimmed (`CACHEDIR.TAG`-signed directories,
//! [`crate::trim`]), and a log line says why.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use overlord_core::exec::Exec;
use overlord_core::physical_path::physical_path;
use overlord_core::{Error, RealExec};

use super::Swarm;
use super::build_cache::open_worktrees;
use super::sessions_life::retire;
use super::tickets::CloseHook;
use super::worktree::{WorktreeRemoval, remove_clean_worktree};
use crate::future::BoxFuture;
use crate::locks::lock;
use crate::profile::Profile;
use crate::store::sessions::{read_session, session_load};
use crate::store::tickets::Closed;
use crate::trim::{self, Descend};

/// The close hook that retires the closed ticket's worker session, then removes its clean worktree. `exec` runs git:
/// none means the real one.
#[derive(Debug, Default)]
pub struct RetireSession {
    pub exec: Option<Arc<dyn Exec>>,
}

impl CloseHook for RetireSession {
    fn name(&self) -> &'static str {
        "retire-session"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !retire_holder(swarm, key, closed).await? {
                return Ok(());
            }
            let exec: Arc<dyn Exec> = self
                .exec
                .clone()
                .unwrap_or_else(|| Arc::new(RealExec::new(swarm.env.clone())));
            let db = Arc::clone(&swarm.db);
            let ticket = closed.ticket.clone();
            tokio::task::spawn_blocking(move || {
                let open = open_worktrees(&lock(&db))?;
                drop_worktree(
                    exec.as_ref(),
                    &ticket.slug,
                    ticket.repo.as_deref(),
                    ticket.worktree.as_deref(),
                    &open,
                );
                Ok::<_, Error>(())
            })
            .await
            .map_err(Error::internal)?
        })
    }
}

/// Retire the closed ticket's holder when it is a worker with no other open ticket. True once no session works on the
/// ticket any more: it had no holder, its holder is retired (by this close or before), or its row is gone.
/// A failed retirement stops worktree cleanup; the ticket itself is already closed.
async fn retire_holder(swarm: &Swarm, key: &str, closed: &Closed) -> Result<bool, Error> {
    let Some(name) = closed.ticket.session.as_deref() else {
        return Ok(true);
    };
    {
        let db = swarm.db();
        let Some(s) = read_session(&db, key, name)? else {
            return Ok(true);
        };
        if s.retired_ts.is_some() {
            return Ok(true);
        }
        let worker = s.profile.is_none_or(Profile::is_ticket_session);
        if s.main || !worker || !session_load(&db, key, name, swarm.now())?.idle {
            return Ok(false);
        }
    }
    retire(swarm, key, name).await?;
    Ok(true)
}

/// Remove the closed ticket `slug`'s worktree when it is clean, else trim it; one log line either way. Nothing for a
/// ticket that records no absolute worktree or no repository, nor for a worktree an open ticket still records, nor
/// for one inside a repository's own checkout.
fn drop_worktree(
    exec: &dyn Exec,
    slug: &str,
    repo: Option<&str>,
    worktree: Option<&str>,
    open: &[PathBuf],
) {
    let (Some(repo), Some(worktree)) = (repo, worktree) else {
        return;
    };
    let path = Path::new(worktree);
    if !path.is_absolute() || !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return;
    }
    if open.contains(&physical_path(path)) {
        tracing::info!("close {slug}: worktree {worktree} kept, an open ticket works in it");
        return;
    }
    let why = match remove_clean_worktree(exec, repo, worktree) {
        WorktreeRemoval::Removed => {
            tracing::info!("close {slug}: worktree {worktree} removed, it was clean");
            return;
        }
        WorktreeRemoval::NotLinked => {
            tracing::info!(
                "close {slug}: worktree {worktree} kept, it is no linked worktree of {repo}"
            );
            return;
        }
        WorktreeRemoval::Dirty(changes) => {
            format!("it has uncommitted or untracked changes ({changes})")
        }
        WorktreeRemoval::Failed(e) => format!("its removal failed: {e}"),
    };
    let trimmed = if trim::home_allowed(path) {
        trim::trim(path, Descend::OwnTree).summary()
    } else {
        "nothing, it lies in a repository's own checkout".to_owned()
    };
    tracing::info!("close {slug}: worktree {worktree} kept, {why}; trimmed {trimmed}");
}
