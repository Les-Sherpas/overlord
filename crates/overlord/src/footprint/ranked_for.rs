//! The process queue's door into the footprint: a request's repository's ranked
//! commands, as `load_of` reads them, and where its analysis stands, for the page. Synchronous, as the process pass is;
//! it never fails, so pricing never fails a pass (no ranks: the launcher's class prices the request).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use overlord_core::Exec;
use overlord_db::Db;

use super::git::repo_root_of;
use super::status::{FootprintStatus, footprint_status};
use super::store::{due, ranked_of, repo_row};
use crate::locks::lock;
use crate::processes::load::Ranked;
use crate::processes::pass::RankRequest;

/// Starts an analysis of workspace `key`'s repository `repo`, which is due one.
pub type Want = Arc<dyn Fn(&str, &str) + Send + Sync>;
/// Whether an analysis of `repo` runs now.
pub type Running = Arc<dyn Fn(&str) -> bool + Send + Sync>;
/// Epoch seconds.
pub type Now = Arc<dyn Fn() -> f64 + Send + Sync>;
/// The main checkout's root a directory belongs to; `None` for no checkout.
pub type RootOf = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// [`repo_root_of`] through `exec`.
pub fn git_root_of(exec: Arc<dyn Exec>) -> RootOf {
    Arc::new(move |cwd: &str| repo_root_of(exec.as_ref(), cwd))
}

/// What the door reads through.
#[derive(Clone)]
pub struct DoorOptions {
    /// Starts an analysis of a repository that is due one; `None`, the door only reads (the panel).
    pub want: Option<Want>,
    pub running: Running,
    pub now: Now,
    pub root_of: RootOf,
}

impl std::fmt::Debug for DoorOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DoorOptions")
            .field("want", &self.want.is_some())
            .finish_non_exhaustive()
    }
}

/// How long a directory with no root found is answered from the cache before git is asked again: `None` is also what
/// a timed-out or failed `git rev-parse` gives, so it must not stick for the daemon's life.
const NO_ROOT_RETRY_SECONDS: f64 = 60.0;

/// A directory's cached lookup.
#[derive(Debug, Clone)]
enum CachedRoot {
    /// Kept for the process's life: a request's cwd keeps its repository.
    Found(String),
    /// No checkout, or the lookup failed; asked again from `retry_at` (epoch seconds).
    Missing { retry_at: f64 },
}

/// The door: its options, and each directory's repository, resolved once when found (one git call per directory),
/// and again every [`NO_ROOT_RETRY_SECONDS`] while not.
#[derive(Debug)]
pub struct FootprintDoor {
    opts: DoorOptions,
    roots: Mutex<HashMap<String, CachedRoot>>,
}

impl FootprintDoor {
    pub fn new(opts: DoorOptions) -> FootprintDoor {
        FootprintDoor {
            opts,
            roots: Mutex::new(HashMap::new()),
        }
    }

    /// The git call runs outside the `roots` lock, so one slow lookup never stalls the others; two racing lookups of
    /// one directory both run and the last insert wins, which is harmless.
    fn root(&self, cwd: &str) -> Option<String> {
        let now = (self.opts.now)();
        match lock(&self.roots).get(cwd) {
            Some(CachedRoot::Found(root)) => return Some(root.clone()),
            Some(CachedRoot::Missing { retry_at }) if now < *retry_at => return None,
            _ => {}
        }
        let found = (self.opts.root_of)(cwd);
        let cached = match &found {
            Some(root) => CachedRoot::Found(root.clone()),
            None => CachedRoot::Missing {
                retry_at: now + NO_ROOT_RETRY_SECONDS,
            },
        };
        lock(&self.roots).insert(cwd.to_owned(), cached);
        found
    }

    /// The request's repository's ranks, asking for its analysis when due and the door can; none on any failure.
    pub fn ranked_for(&self, db: &Db, request: RankRequest<'_>) -> Vec<Ranked> {
        let Some(repo) = self.root(request.cwd) else {
            return Vec::new();
        };
        let read = || -> Result<Vec<Ranked>, overlord_core::Error> {
            if let Some(want) = &self.opts.want
                && due(repo_row(db, &repo)?.as_ref(), (self.opts.now)())
            {
                want(request.workspace, &repo);
            }
            ranked_of(db, &repo)
        };
        read().unwrap_or_else(|e| {
            tracing::info!("footprint: {repo}: ranks unread: {}", e.message());
            Vec::new()
        })
    }

    /// Where `cwd`'s repository's analysis stands; `None` for no checkout, or when it cannot be read.
    pub fn status_of(&self, db: &Db, cwd: &str) -> Option<FootprintStatus> {
        let root = self.root(cwd);
        footprint_status(db, root.as_deref(), &*self.opts.running).unwrap_or_else(|e| {
            tracing::info!("footprint: {cwd}: status unread: {}", e.message());
            None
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

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock, Weak};

    use overlord_db::testdb;

    use super::{DoorOptions, FootprintDoor, NO_ROOT_RETRY_SECONDS};
    use crate::processes::pass::RankRequest;

    const KEY: &str = "/test/workspace";
    const T0: f64 = 1_800_000_000.0;

    fn request(cwd: &str) -> RankRequest<'_> {
        RankRequest {
            cwd,
            workspace: KEY,
        }
    }

    #[test]
    fn a_missing_root_is_answered_from_the_cache_until_its_retry_time() {
        let db = testdb();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let wanted = Arc::new(AtomicUsize::new(0));
        let into = Arc::clone(&wanted);
        let door = FootprintDoor::new(DoorOptions {
            want: Some(Arc::new(move |_: &str, _: &str| {
                into.fetch_add(1, Ordering::SeqCst);
            })),
            running: Arc::new(|_: &str| false),
            now: Arc::new(|| T0),
            root_of: Arc::new(move |_: &str| {
                counted.fetch_add(1, Ordering::SeqCst);
                None
            }),
        });
        assert_eq!(door.ranked_for(&db, request("/nowhere")), []);
        assert_eq!(door.status_of(&db, "/nowhere"), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(wanted.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_root_found_after_a_failed_lookup_is_seen_once_the_retry_time_passes_and_then_kept() {
        let now = Arc::new(Mutex::new(T0));
        let clock = Arc::clone(&now);
        let answers = Arc::new(Mutex::new(vec![None, Some("/repo".to_owned()), None]));
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let door = FootprintDoor::new(DoorOptions {
            want: None,
            running: Arc::new(|_: &str| false),
            now: Arc::new(move || *clock.lock().unwrap()),
            root_of: Arc::new(move |_: &str| {
                counted.fetch_add(1, Ordering::SeqCst);
                answers.lock().unwrap().remove(0)
            }),
        });
        assert_eq!(door.root("/repo/sub"), None);
        *now.lock().unwrap() = T0 + NO_ROOT_RETRY_SECONDS - 1.0;
        assert_eq!(door.root("/repo/sub"), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        *now.lock().unwrap() = T0 + NO_ROOT_RETRY_SECONDS;
        assert_eq!(door.root("/repo/sub").as_deref(), Some("/repo"));
        *now.lock().unwrap() = T0 + 10.0 * NO_ROOT_RETRY_SECONDS;
        assert_eq!(door.root("/repo/sub").as_deref(), Some("/repo"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_git_lookup_runs_without_holding_the_roots_lock() {
        let slot: Arc<OnceLock<Weak<FootprintDoor>>> = Arc::new(OnceLock::new());
        let seen = Arc::clone(&slot);
        let door = Arc::new(FootprintDoor::new(DoorOptions {
            want: None,
            running: Arc::new(|_: &str| false),
            now: Arc::new(|| T0),
            root_of: Arc::new(move |_: &str| {
                let door = seen.get().and_then(Weak::upgrade).unwrap();
                assert!(
                    door.roots.try_lock().is_ok(),
                    "roots locked during git lookup"
                );
                Some("/repo".to_owned())
            }),
        }));
        slot.set(Arc::downgrade(&door)).unwrap();
        assert_eq!(door.root("/repo").as_deref(), Some("/repo"));
    }
}
