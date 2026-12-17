//! The last read and when the next one is due. A read runs on a blocking thread, never on a request: `GET /actions-due`
//! answers the last view at once and starts a read when it is stale. A failed read keeps the previous view on show and
//! says why.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_core::exec::Exec;

use super::ActionsDueView;
use super::github::{self, DuePr};
use super::legacy::{self, GithubRef};

/// Seconds between two reads: one GraphQL call per account, a few points of the hourly quota.
pub const REFRESH_SECONDS: f64 = 300.0;
/// Seconds before a failed read is tried again.
pub const RETRY_SECONDS: f64 = 120.0;

/// What one read needs, and the key its view is kept under: two workspaces with different `github.accounts` never
/// share a view, so neither sees the pull requests waiting on the other's accounts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReadPlan {
    /// The `gh` accounts to ask (`github.accounts`' accounts, each once); empty: the host's active account.
    pub accounts: Vec<String>,
    pub legacy_file: PathBuf,
}

#[derive(Debug, Default)]
struct State {
    view: ActionsDueView,
    attempted_ts: Option<f64>,
    failed: bool,
}

#[derive(Debug)]
pub struct ActionsDueCache {
    exec: Arc<dyn Exec>,
    states: Mutex<HashMap<ReadPlan, State>>,
}

/// The pull requests of every account's read, each once (the first account's), and the link states.
/// What one read of every account found: the pull requests, and each link's GitHub state.
type Found = (Vec<DuePr>, Vec<(GithubRef, String)>);

fn read_all(exec: &dyn Exec, accounts: &[String], links: &[GithubRef]) -> Result<Found, Error> {
    let asked: Vec<Option<&str>> = if accounts.is_empty() {
        vec![None]
    } else {
        accounts.iter().map(|a| Some(a.as_str())).collect()
    };
    let mut prs: Vec<DuePr> = Vec::new();
    let mut states = Vec::new();
    for (i, account) in asked.into_iter().enumerate() {
        let read = github::read(exec, account, if i == 0 { links } else { &[] })?;
        states.extend(read.states);
        for pr in read.prs {
            if prs.iter().all(|p| p.url != pr.url) {
                prs.push(pr);
            }
        }
    }
    Ok((prs, states))
}

impl ActionsDueCache {
    pub fn new(exec: Arc<dyn Exec>) -> ActionsDueCache {
        ActionsDueCache {
            exec,
            states: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<ReadPlan, State>> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `plan`'s view as last read; the empty view before its first read.
    pub fn view(&self, plan: &ReadPlan) -> ActionsDueView {
        self.lock()
            .get(plan)
            .map_or_else(ActionsDueView::default, |state| state.view.clone())
    }

    fn due(state: &State, now: f64) -> bool {
        let wait = if state.failed {
            RETRY_SECONDS
        } else {
            REFRESH_SECONDS
        };
        !state.view.reading && state.attempted_ts.is_none_or(|at| now - at >= wait)
    }

    /// Starts a read on a blocking thread when one is due; false when none was.
    pub fn refresh_if_due(self: &Arc<Self>, plan: ReadPlan, now: f64) -> bool {
        {
            let mut states = self.lock();
            let state = states.entry(plan.clone()).or_default();
            if !Self::due(state, now) {
                return false;
            }
            state.view.reading = true;
            state.attempted_ts = Some(now);
        }
        let cache = Arc::clone(self);
        tokio::task::spawn_blocking(move || cache.read_now(&plan, now));
        true
    }

    /// One read, stored: the legacy file (absent: no line), then GitHub. Sync over [`Exec`].
    pub fn read_now(&self, plan: &ReadPlan, now: f64) {
        let text = std::fs::read_to_string(&plan.legacy_file).ok();
        let mut lines = text
            .as_deref()
            .map_or_else(Vec::new, |t| legacy::parse(t, now));
        let mut known = HashSet::new();
        let refs: Vec<GithubRef> = lines
            .iter()
            .filter_map(|l| l.link.as_deref().and_then(GithubRef::parse))
            .filter(|r| known.insert(r.clone()))
            .collect();
        let read = read_all(self.exec.as_ref(), &plan.accounts, &refs);
        let mut states = self.lock();
        let state = states.entry(plan.clone()).or_default();
        state.view.reading = false;
        state.attempted_ts = Some(now);
        match read {
            Ok((prs, states)) => {
                legacy::mark_done(&mut lines, &states);
                state.failed = false;
                state.view = ActionsDueView {
                    read_ts: Some(now),
                    reading: false,
                    error: None,
                    prs,
                    legacy: lines,
                    legacy_file: text.map(|_| plan.legacy_file.display().to_string()),
                };
            }
            Err(e) => {
                state.failed = true;
                state.view.error = Some(e.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "a test names what failed by panicking"
    )]
    use overlord_core::exec::{FakeExec, Ran};

    use super::*;

    const EMPTY: &str =
        r#"{"data":{"review":{"nodes":[]},"assigned":{"nodes":[]},"l0":{"state":"MERGED"}}}"#;

    fn plan(dir: &std::path::Path) -> ReadPlan {
        ReadPlan {
            accounts: Vec::new(),
            legacy_file: dir.join("a-toi.md"),
        }
    }

    fn due_at(cache: &ActionsDueCache, plan: &ReadPlan, now: f64) -> bool {
        cache
            .lock()
            .get(plan)
            .is_none_or(|state| ActionsDueCache::due(state, now))
    }

    #[test]
    fn a_read_marks_merged_links_and_a_failed_one_keeps_the_last_view_and_is_retried_sooner() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("a temp dir: {e}"));
        std::fs::write(
            dir.path().join("a-toi.md"),
            "- [faire] fusionner · — · https://github.com/O/r/pull/1 · créé 01/12\n",
        )
        .unwrap_or_else(|e| panic!("the list: {e}"));
        let plan = plan(dir.path());
        let cache = ActionsDueCache::new(Arc::new(FakeExec::new().otherwise(Ran::ok(EMPTY))));
        cache.read_now(&plan, 1_796_904_000.0);
        let view = cache.view(&plan);
        assert_eq!(
            (
                view.read_ts.is_some(),
                view.legacy.len(),
                view.legacy.first().map(|l| l.probably_done)
            ),
            (true, 1, Some(true))
        );
        assert!(!due_at(&cache, &plan, 1_796_904_000.0 + RETRY_SECONDS));

        let broken = ActionsDueCache::new(Arc::new(
            FakeExec::new().otherwise(Ran::code(1).with_err("HTTP 502")),
        ));
        broken.lock().entry(plan.clone()).or_default().view = view;
        broken.read_now(&plan, 1_796_905_000.0);
        let after = broken.view(&plan);
        assert!(after.error.unwrap_or_default().contains("502"));
        assert_eq!(
            (after.legacy.len(), after.read_ts),
            (1, Some(1_796_904_000.0))
        );
        assert!(due_at(&broken, &plan, 1_796_905_000.0 + RETRY_SECONDS));
    }

    #[test]
    fn two_workspaces_with_different_accounts_never_see_each_others_view() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("a temp dir: {e}"));
        let pr = r#"{"data":{"review":{"nodes":[{"number":7,"title":"t","url":"https://github.com/A/r/pull/7","repository":{"nameWithOwner":"A/r"}}]},"assigned":{"nodes":[]}}}"#;
        let cache = ActionsDueCache::new(Arc::new(FakeExec::new().otherwise(Ran::ok(pr))));
        let acme = ReadPlan {
            accounts: vec!["acme-bot".to_owned()],
            ..plan(dir.path())
        };
        let other = ReadPlan {
            accounts: vec!["other-bot".to_owned()],
            ..plan(dir.path())
        };
        cache.read_now(&acme, 1_796_904_000.0);
        assert_eq!(cache.view(&acme).prs.len(), 1);
        assert_eq!(cache.view(&other), ActionsDueView::default());
        assert!(
            due_at(&cache, &other, 1_796_904_000.0),
            "its own first read is due at once"
        );
    }

    #[test]
    fn without_the_legacy_file_the_view_names_none() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("a temp dir: {e}"));
        let cache = ActionsDueCache::new(Arc::new(FakeExec::new().otherwise(Ran::ok(
            r#"{"data":{"review":{"nodes":[]},"assigned":{"nodes":[]}}}"#,
        ))));
        let plan = plan(dir.path());
        cache.read_now(&plan, 1_796_904_000.0);
        let view = cache.view(&plan);
        assert_eq!(
            (view.legacy_file, view.legacy.len(), view.error),
            (None, 0, None)
        );
    }
}
