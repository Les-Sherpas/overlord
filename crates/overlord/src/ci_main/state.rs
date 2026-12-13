//! What the main-CI watch did about each red commit of main, kept in `<state>/ci-main.json` by sha so a restart neither
//! restarts a pipeline twice nor opens a second ticket for the same commit. Only the [`KEEP`] most recently written
//! notes are kept.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::Error;
use serde::{Deserialize, Serialize};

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

/// The red run the watch restarted once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restarted {
    /// Its run id: the restart's verdict is the same run's next attempt.
    #[serde(default)]
    pub run_id: u64,
    /// The attempt the run showed when it was restarted: the restart's verdict is a higher one.
    #[serde(default)]
    pub attempt: u64,
    /// Whether a round has seen the run pending since the restart: `gh run rerun` first resets the failed jobs to
    /// pending, and only a verdict read after that pending round is the restart's own, never the first attempt's red
    /// still visible in the seconds after the rerun.
    #[serde(default)]
    pub pending_seen: bool,
    /// Its page.
    pub url: String,
    /// Its red checks.
    pub failed: Vec<String>,
}

/// One commit's record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunNote {
    /// The highest run id the note was written for: what [`State::flaky`] lists by. Notes written before the watch
    /// read GitHub Actions, and a note for a commit no check reported on, have none (0).
    #[serde(default)]
    pub run_id: u64,
    /// When the note was last written, as a count of writes: what [`State::save`] keeps the highest of, so the note
    /// just written is never the one dropped. Notes from before this field have 0 and go first.
    #[serde(default)]
    pub written: u64,
    #[serde(default)]
    pub restarted: Option<Restarted>,
    #[serde(default)]
    pub acted: Option<Acted>,
    /// The main session was told this commit posted no check at all within the stale window.
    #[serde(default)]
    pub stale_told: bool,
    /// The main session was told a tag pipeline on this commit failed.
    #[serde(default)]
    pub tag_failure_told: bool,
}

/// A commit green on its restart, as a ticket lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlakyRun {
    pub sha: String,
    pub restarted: Restarted,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    runs: BTreeMap<String, RunNote>,
}

impl State {
    /// The file's state; none yet is the empty state, a file that does not parse is an error naming it (the next pass
    /// would otherwise restart and re-ticket everything).
    pub fn load(path: &Path) -> Result<State, Error> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                Error::internal(format!("{}: not a ci-main state file: {e}", path.display()))
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(Error::internal(format!("{}: {e}", path.display()))),
        }
    }

    /// Write the state, the least recently written notes past [`KEEP`] dropped, by rename so a crash leaves the old
    /// file whole.
    pub fn save(&mut self, path: &Path) -> Result<(), Error> {
        if self.runs.len() > KEEP {
            let mut by_age: Vec<(u64, u64, String)> = self
                .runs
                .iter()
                .map(|(sha, note)| (note.written, note.run_id, sha.clone()))
                .collect();
            by_age.sort();
            for (_, _, sha) in by_age.iter().take(self.runs.len() - KEEP) {
                self.runs.remove(sha);
            }
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&self).map_err(Error::internal)?;
        std::fs::write(&tmp, format!("{text}\n")).map_err(Error::internal)?;
        std::fs::rename(&tmp, path).map_err(Error::internal)
    }

    pub fn note(&self, sha: &str) -> Option<&RunNote> {
        self.runs.get(sha)
    }

    pub fn restarted(&self, sha: &str) -> Option<&Restarted> {
        self.note(sha).and_then(|n| n.restarted.as_ref())
    }

    pub fn acted(&self, sha: &str) -> Option<&Acted> {
        self.note(sha).and_then(|n| n.acted.as_ref())
    }

    fn entry(&mut self, sha: &str, run_id: u64) -> &mut RunNote {
        let written = self.runs.values().map(|n| n.written).max().unwrap_or(0) + 1;
        let note = self.runs.entry(sha.to_owned()).or_default();
        note.run_id = note.run_id.max(run_id);
        note.written = written;
        note
    }

    pub fn stale_told(&self, sha: &str) -> bool {
        self.note(sha).is_some_and(|n| n.stale_told)
    }

    pub fn set_stale_told(&mut self, sha: &str) {
        self.entry(sha, 0).stale_told = true;
    }

    pub fn tag_failure_told(&self, sha: &str) -> bool {
        self.note(sha).is_some_and(|n| n.tag_failure_told)
    }

    pub fn set_tag_failure_told(&mut self, sha: &str) {
        self.entry(sha, 0).tag_failure_told = true;
    }

    pub fn set_restarted(&mut self, sha: &str, restarted: Restarted) {
        let run_id = restarted.run_id;
        self.entry(sha, run_id).restarted = Some(restarted);
    }

    /// Notes that a round has seen the restarted run pending, arming the same-run verdict to count as the
    /// restart's ([`super::decide`]).
    pub fn set_restarted_pending(&mut self, sha: &str) {
        if let Some(restarted) = self.entry(sha, 0).restarted.as_mut() {
            restarted.pending_seen = true;
        }
    }

    pub fn set_acted(&mut self, sha: &str, run_id: u64, acted: Acted) {
        self.entry(sha, run_id).acted = Some(acted);
    }

    /// The commits noted flaky, highest run first, at most `max`.
    pub fn flaky(&self, max: usize) -> Vec<FlakyRun> {
        let mut flaky: Vec<(u64, FlakyRun)> = self
            .runs
            .iter()
            .filter(|(_, note)| note.acted == Some(Acted::Flaky))
            .filter_map(|(sha, note)| {
                Some((
                    note.run_id,
                    FlakyRun {
                        sha: sha.clone(),
                        restarted: note.restarted.clone()?,
                    },
                ))
            })
            .collect();
        flaky.sort_by_key(|(pipeline, _)| std::cmp::Reverse(*pipeline));
        flaky.into_iter().take(max).map(|(_, run)| run).collect()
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
            pending_seen: false,
        }
    }

    #[test]
    fn what_was_done_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::load(&path).unwrap();
        state.set_restarted("abc", restarted(7));
        state.set_acted(
            "abc",
            8,
            Acted::Ticket {
                slug: "ci-main-abc".to_owned(),
            },
        );
        state.save(&path).unwrap();
        let again = State::load(&path).unwrap();
        assert_eq!(again.restarted("abc"), Some(&restarted(7)));
        assert_eq!(
            again.note("abc").unwrap().run_id,
            8,
            "the highest run noted"
        );
        assert_eq!(
            again.acted("abc"),
            Some(&Acted::Ticket {
                slug: "ci-main-abc".to_owned()
            })
        );
        assert!(again.restarted("def").is_none());
    }

    #[test]
    fn only_the_most_recently_written_notes_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::default();
        let keep = u64::try_from(KEEP).unwrap();
        for n in 1..=(keep + 5) {
            state.set_acted(&format!("sha{n}"), n, Acted::Flaky);
        }
        state.save(&path).unwrap();
        let kept = State::load(&path).unwrap();
        assert!(kept.note("sha5").is_none());
        assert!(kept.note("sha6").is_some());
        assert!(kept.note(&format!("sha{}", keep + 5)).is_some());
    }

    #[test]
    fn a_file_from_before_the_run_ids_loads_and_its_notes_go_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        std::fs::write(
            &path,
            r#"{"runs": {"abc": {"pipeline": 7, "acted": {"kind": "flaky"}}}}"#,
        )
        .unwrap();
        let mut state = State::load(&path).unwrap();
        assert_eq!(
            state.note("abc").unwrap().run_id,
            0,
            "the old field is dropped"
        );
        assert!(
            state.flaky(5).is_empty(),
            "a stale note has no restarted run to list"
        );
        for n in 1..=u64::try_from(KEEP).unwrap() {
            state.set_acted(&format!("sha{n}"), n, Acted::Flaky);
        }
        state.save(&path).unwrap();
        assert!(State::load(&path).unwrap().note("abc").is_none());
    }

    #[test]
    fn flaky_commits_are_listed_highest_run_first() {
        let mut state = State::default();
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
    fn a_stale_notice_is_told_once_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::default();
        assert!(!state.stale_told("abc"));
        state.set_stale_told("abc");
        state.save(&path).unwrap();
        let again = State::load(&path).unwrap();
        assert!(again.stale_told("abc"));
        assert!(!again.stale_told("def"));
        assert!(again.acted("abc").is_none(), "no verdict was acted on");
    }

    #[test]
    fn a_stale_notice_noted_into_a_full_file_is_kept_so_it_is_not_told_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        let mut state = State::default();
        for n in 1..=u64::try_from(KEEP).unwrap() {
            state.set_acted(&format!("sha{n}"), n, Acted::Flaky);
        }
        state.save(&path).unwrap();
        let mut state = State::load(&path).unwrap();
        state.set_stale_told("head");
        state.save(&path).unwrap();
        let again = State::load(&path).unwrap();
        assert!(
            again.stale_told("head"),
            "the note just written survives the save"
        );
        assert!(again.note("sha1").is_none(), "the oldest note made room");
    }

    #[test]
    fn a_file_that_does_not_parse_is_refused_naming_it_rather_than_read_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci-main.json");
        std::fs::write(&path, "{not json").unwrap();
        let err = State::load(&path).unwrap_err();
        assert!(
            err.message()
                .contains("ci-main.json: not a ci-main state file"),
            "{}",
            err.message()
        );
    }
}
