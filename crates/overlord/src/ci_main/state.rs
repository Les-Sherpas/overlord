//! Main-CI's shared rerun reservations and workspace-local deliveries, kept in `<state>/ci-main.json`.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::Error;
use serde::{Deserialize, Serialize};

use super::github::actions_link;

/// Commits remembered; main's history read a round is fifty long, so older ones can no longer come up.
pub const KEEP: usize = 100;

/// What was done about a red commit, once it is final.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Acted {
    /// A fix ticket was dispatched.
    Ticket { slug: String },
    /// A fix ticket of an earlier failure was still open: its session was told.
    Appended { slug: String },
    /// No ticket could be dispatched: the main session was told.
    MainTold { why: String },
    /// Red on its first pipeline, green on the restart: no ticket, shown as flaky in the next ticket's body.
    Flaky,
    /// Red only in the release workflow on a release commit whose GitHub Release already exists (cut by hand before
    /// the pipeline ran): nothing to fix, no ticket.
    ReleaseCut { tag: String },
}

/// A red run reserved for one rerun, saved before submitting it to GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restarted {
    /// Its run id: the restart's verdict is the same run's next attempt.
    #[serde(default)]
    pub run_id: u64,
    /// The attempt the run showed when it was restarted: the restart's verdict is a higher one.
    #[serde(default)]
    pub attempt: u64,
    /// Its page.
    pub url: String,
    /// Its red checks.
    pub failed: Vec<String>,
    /// The jobs behind those checks before the rerun.
    #[serde(default)]
    pub baseline_jobs: Vec<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Delivery {
    #[serde(default)]
    run_id: u64,
    #[serde(default)]
    written: u64,
    #[serde(default)]
    acted: Option<Acted>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flaky: Option<Restarted>,
    #[serde(default)]
    stale_told: bool,
    #[serde(default)]
    tag_failure_told: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct LegacyNote {
    #[serde(flatten)]
    delivery: Delivery,
    #[serde(default)]
    restarted: Option<Restarted>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RerunNote {
    written: u64,
    restarted: Restarted,
}

/// A commit green on its restart, as a ticket lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlakyRun {
    pub sha: String,
    pub restarted: Restarted,
}

type Heads<T> = BTreeMap<String, T>;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Records {
    /// Old files did not identify delivery recipients. Never move a legacy delivery into the first scope to read it.
    #[serde(rename = "runs")]
    legacy: Heads<LegacyNote>,
    #[serde(default)]
    reruns: BTreeMap<String, Heads<RerunNote>>,
    #[serde(default)]
    deliveries: BTreeMap<String, BTreeMap<String, Heads<Delivery>>>,
}

#[derive(Clone, Copy)]
pub(super) enum Rerun<'a> {
    Unused,
    /// A reservation without a trustworthy baseline suppresses another submission, not a verdict.
    Suppressed,
    Tracked(&'a Restarted),
}

#[derive(Debug)]
pub struct State<'a> {
    records: Records,
    workspace: &'a str,
    repo: String,
}

fn keep_latest<T>(heads: &mut Heads<T>, age: impl Fn(&T) -> (u64, u64)) {
    if heads.len() > KEEP {
        let mut by_age: Vec<_> = heads.iter().map(|(sha, note)| (age(note), sha)).collect();
        by_age.sort_unstable();
        let expired: Vec<_> = by_age
            .into_iter()
            .take(heads.len() - KEEP)
            .map(|(_, sha)| sha.clone())
            .collect();
        for sha in expired {
            heads.remove(&sha);
        }
    }
}

impl<'a> State<'a> {
    /// A missing file starts empty; an unreadable file must not cause another restart or ticket.
    pub fn load(path: &Path, workspace: &'a str, repo: &str) -> Result<Self, Error> {
        let records = match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                Error::internal(format!("{}: not a ci-main state file: {e}", path.display()))
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Records::default(),
            Err(e) => return Err(Error::internal(format!("{}: {e}", path.display()))),
        };
        Ok(Self {
            records,
            workspace,
            repo: repo.trim().to_ascii_lowercase(),
        })
    }

    /// Keep a separate retention budget for each scope and for the legacy suppression records.
    pub fn save(&mut self, path: &Path) -> Result<(), Error> {
        keep_latest(&mut self.records.legacy, |n| {
            (n.delivery.written, n.delivery.run_id)
        });
        if let Some(heads) = self.records.reruns.get_mut(&self.repo) {
            keep_latest(heads, |n| (n.written, n.restarted.run_id));
        }
        if let Some(heads) = self
            .records
            .deliveries
            .get_mut(self.workspace)
            .and_then(|repos| repos.get_mut(&self.repo))
        {
            keep_latest(heads, |n| (n.written, n.run_id));
        }
        let text = serde_json::to_string_pretty(&self.records).map_err(Error::internal)?;
        crate::atomic_file::write(path, format!("{text}\n").as_bytes(), None)
            .map_err(Error::internal)
    }

    fn deliveries(&self) -> Option<&Heads<Delivery>> {
        self.records.deliveries.get(self.workspace)?.get(&self.repo)
    }

    fn delivery(&self, sha: &str) -> Option<&Delivery> {
        self.deliveries()?.get(sha)
    }

    fn legacy_delivery(&self, sha: &str) -> Option<&Delivery> {
        self.records.legacy.get(sha).map(|n| &n.delivery)
    }

    fn reruns(&self) -> Option<&Heads<RerunNote>> {
        self.records.reruns.get(&self.repo)
    }

    pub(super) fn rerun(&self, sha: &str) -> Rerun<'_> {
        if let Some(note) = self.reruns().and_then(|heads| heads.get(sha)) {
            let restart = &note.restarted;
            if restart.run_id == 0 || restart.attempt == 0 || restart.baseline_jobs.is_empty() {
                return Rerun::Suppressed;
            }
            return Rerun::Tracked(restart);
        }
        let legacy = self
            .records
            .legacy
            .get(sha)
            .and_then(|n| n.restarted.as_ref());
        if legacy.is_some_and(|r| {
            actions_link(&r.url)
                .filter(|(_, run, _)| run.run_id == r.run_id || r.run_id == 0)
                .is_none_or(|(repo, _, _)| repo.eq_ignore_ascii_case(&self.repo))
        }) {
            return Rerun::Suppressed;
        }
        Rerun::Unused
    }

    pub fn acted(&self, sha: &str) -> Option<&Acted> {
        self.delivery(sha)
            .and_then(|n| n.acted.as_ref())
            .or_else(|| self.legacy_delivery(sha).and_then(|n| n.acted.as_ref()))
    }

    fn entry(&mut self, sha: &str, run_id: u64) -> &mut Delivery {
        let heads = self
            .records
            .deliveries
            .entry(self.workspace.to_owned())
            .or_default()
            .entry(self.repo.clone())
            .or_default();
        let written = heads
            .values()
            .map(|n| n.written)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let note = heads.entry(sha.to_owned()).or_default();
        note.run_id = note.run_id.max(run_id);
        note.written = written;
        note
    }

    pub fn stale_told(&self, sha: &str) -> bool {
        self.delivery(sha).is_some_and(|n| n.stale_told)
            || self.legacy_delivery(sha).is_some_and(|n| n.stale_told)
    }

    pub fn set_stale_told(&mut self, sha: &str) {
        self.entry(sha, 0).stale_told = true;
    }

    pub fn tag_failure_told(&self, sha: &str) -> bool {
        self.delivery(sha).is_some_and(|n| n.tag_failure_told)
            || self
                .legacy_delivery(sha)
                .is_some_and(|n| n.tag_failure_told)
    }

    pub fn set_tag_failure_told(&mut self, sha: &str) {
        self.entry(sha, 0).tag_failure_told = true;
    }

    pub fn set_restarted(&mut self, sha: &str, restarted: Restarted) {
        let heads = self.records.reruns.entry(self.repo.clone()).or_default();
        let written = heads
            .values()
            .map(|n| n.written)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        heads.insert(sha.to_owned(), RerunNote { written, restarted });
    }

    /// Clear only the exact reservation GitHub rejected; legacy and delivery history are independent.
    pub(super) fn clear_rejected_restart(&mut self, sha: &str, run_id: u64, attempt: u64) -> bool {
        if let Some(heads) = self.records.reruns.get_mut(&self.repo)
            && heads.get(sha).is_some_and(|note| {
                note.restarted.run_id == run_id && note.restarted.attempt == attempt
            })
        {
            heads.remove(sha);
            return true;
        }
        false
    }

    pub fn set_acted(&mut self, sha: &str, run_id: u64, acted: Acted) {
        let flaky = match self.rerun(sha) {
            Rerun::Tracked(restarted) if acted == Acted::Flaky => Some(restarted.clone()),
            _ => None,
        };
        let delivery = self.entry(sha, run_id);
        delivery.acted = Some(acted);
        delivery.flaky = flaky;
    }

    /// The commits this recipient noted flaky, highest run first, at most `max`.
    pub fn flaky(&self, max: usize) -> Vec<FlakyRun> {
        let mut flaky: Vec<_> = self
            .deliveries()
            .into_iter()
            .flatten()
            .filter_map(|(sha, note)| {
                Some((std::cmp::Reverse(note.run_id), sha, note.flaky.as_ref()?))
            })
            .collect();
        flaky.sort_unstable_by_key(|&(run, sha, _)| (run, sha));
        flaky
            .into_iter()
            .take(max)
            .map(|(_, sha, restarted)| FlakyRun {
                sha: sha.clone(),
                restarted: restarted.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn restarted(run_id: u64) -> Restarted {
        Restarted {
            run_id,
            attempt: 1,
            url: format!("https://github.com/o/r/actions/runs/{run_id}"),
            failed: vec!["main / rust".to_owned()],
            baseline_jobs: vec![4201],
        }
    }

    #[test]
    fn only_the_most_recently_written_notes_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::load(&path, "workspace", "o/r").unwrap();
        let keep = u64::try_from(KEEP).unwrap();
        for n in 1..=(keep + 5) {
            state.set_acted(&format!("sha{n}"), n, Acted::Flaky);
        }
        state.save(&path).unwrap();
        let kept = State::load(&path, "workspace", "o/r").unwrap();
        assert!(kept.acted("sha5").is_none());
        assert!(kept.acted("sha6").is_some());
        assert!(kept.acted(&format!("sha{}", keep + 5)).is_some());
    }

    #[test]
    fn legacy_delivery_survives_scoped_retention() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        std::fs::write(
            &path,
            r#"{"runs": {"abc": {"pipeline": 7, "acted": {"kind": "flaky"}}}}"#,
        )
        .unwrap();
        let mut state = State::load(&path, "workspace", "o/r").unwrap();
        assert_eq!(state.acted("abc"), Some(&Acted::Flaky));
        assert!(
            state.flaky(5).is_empty(),
            "legacy delivery is not attributed"
        );
        for n in 1..=KEEP {
            state.set_acted(&format!("sha{n}"), 0, Acted::Flaky);
        }
        state.save(&path).unwrap();
        let state = State::load(&path, "other", "o/r").unwrap();
        assert_eq!(state.acted("abc"), Some(&Acted::Flaky));
        assert!(state.acted("sha1").is_none());
    }

    #[test]
    fn flaky_commits_are_listed_highest_run_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::load(&path, "workspace", "o/r").unwrap();
        for n in [4, 9, 6] {
            let sha = format!("sha{n}");
            state.set_restarted(&sha, restarted(n));
            state.set_acted(&sha, n, Acted::Flaky);
        }
        state.set_restarted("red", restarted(10));
        let listed: Vec<String> = state.flaky(2).into_iter().map(|f| f.sha).collect();
        assert_eq!(listed, ["sha9", "sha6"]);
    }

    #[test]
    fn rerun_retention_does_not_evict_a_recipients_flaky_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut first = State::load(&path, "workspace", "o/r").unwrap();
        first.set_restarted("initial", restarted(1));
        first.set_acted("initial", 1, Acted::Flaky);
        first.save(&path).unwrap();

        let mut other = State::load(&path, "other", "O/R").unwrap();
        assert_eq!(other.flaky(1), []);
        for n in 2..=(u64::try_from(KEEP).unwrap() + 1) {
            let sha = format!("sha{n}");
            other.set_restarted(&sha, restarted(n));
            other.set_acted(&sha, n, Acted::Flaky);
        }
        other.save(&path).unwrap();

        let first = State::load(&path, "workspace", "O/R").unwrap();
        assert!(
            matches!(first.rerun("initial"), Rerun::Unused),
            "the shared rerun expired"
        );
        assert_eq!(
            first.flaky(1).first().map(|run| run.sha.as_str()),
            Some("initial"),
            "its local record has not expired"
        );
    }

    #[test]
    fn legacy_rerun_attribution_uses_a_proven_repo_but_never_invents_delivery_scope() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        std::fs::write(&path, r#"{"runs": {"abc": {
            "tag_failure_told": true,
            "restarted": {"run_id": 9, "attempt": 1, "url": "https://github.com/O/R/actions/runs/9", "failed":[]}
        }}}"#).unwrap();
        let original = State::load(&path, "workspace", "o/r").unwrap();
        let fork = State::load(&path, "other", "fork/r").unwrap();
        assert!(matches!(original.rerun("abc"), Rerun::Suppressed));
        assert!(matches!(fork.rerun("abc"), Rerun::Unused));
        assert!(original.tag_failure_told("abc") && fork.tag_failure_told("abc"));
    }

    #[test]
    fn a_stale_notice_noted_into_a_full_file_is_kept_so_it_is_not_told_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::load(&path, "workspace", "o/r").unwrap();
        for n in 1..=u64::try_from(KEEP).unwrap() {
            state.set_acted(&format!("sha{n}"), n, Acted::Flaky);
        }
        state.save(&path).unwrap();
        let mut state = State::load(&path, "workspace", "o/r").unwrap();
        state.set_stale_told("head");
        state.save(&path).unwrap();
        let again = State::load(&path, "workspace", "o/r").unwrap();
        assert!(
            again.stale_told("head"),
            "the note just written survives the save"
        );
        assert!(again.acted("sha1").is_none(), "the oldest note made room");
    }

    #[test]
    fn a_file_that_does_not_parse_is_refused_naming_it_rather_than_read_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        std::fs::write(&path, "{not json").unwrap();
        let err = State::load(&path, "workspace", "o/r").unwrap_err();
        assert!(
            err.message()
                .contains("ci-main.json: not a ci-main state file"),
            "{}",
            err.message()
        );
    }
}
