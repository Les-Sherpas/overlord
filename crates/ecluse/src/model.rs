//! The words the queue is made of, shared by every module: a repository, a queue (repository and base), an entry and
//! its states, why an entry left the queue, a pull request as GitHub shows it, and a check's state on a commit.

use std::fmt;

use overlord_core::Error;
use serde::{Deserialize, Serialize};

/// An entry's id: the row id in `entries`, also the last segment of its queue branch.
pub type EntryId = i64;

/// `owner/name` of a GitHub repository, as GitHub spells it; compared case-insensitively.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RepoName {
    owner: String,
    name: String,
}

impl RepoName {
    /// `text` is `owner/name`: two non-empty segments of `[A-Za-z0-9._-]`, neither `.` nor `..` (they would put
    /// another path into an API URL).
    pub fn parse(text: &str) -> Result<RepoName, Error> {
        let bad = || Error::refused(format!("`{text}` is no repository: expected owner/name"));
        let (owner, name) = text.split_once('/').ok_or_else(bad)?;
        let segment = |s: &str| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        };
        if !segment(owner) || !segment(name) {
            return Err(bad());
        }
        Ok(RepoName {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The lowercased `owner/name`: the key rows and caches use, since GitHub ignores case.
    pub fn key(&self) -> String {
        format!("{}/{}", self.owner, self.name).to_ascii_lowercase()
    }
}

impl fmt::Display for RepoName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

impl TryFrom<String> for RepoName {
    type Error = String;
    fn try_from(text: String) -> Result<RepoName, String> {
        RepoName::parse(&text).map_err(|e| e.message().to_owned())
    }
}

impl From<RepoName> for String {
    fn from(r: RepoName) -> String {
        r.to_string()
    }
}

/// A base branch name as git accepts it for a queue: no `..`, no leading `-` or `/`, no space or control character,
/// none of `~^:?*[\`.
pub fn valid_base(base: &str) -> Result<(), Error> {
    let ok = !base.is_empty()
        && !base.starts_with(['-', '/'])
        && !base.ends_with(['/', '.'])
        && !base.contains("..")
        && !base.contains("//")
        && base.strip_suffix(".lock").is_none()
        && base.chars().all(|c| {
            !c.is_control() && !matches!(c, ' ' | '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        });
    if ok {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "`{base}` is no branch name a queue can have"
        )))
    }
}

/// `bytes` as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// One queue: a repository's base branch. Bases have nothing to order between them, so each has its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct QueueKey {
    pub repo: RepoName,
    pub base: String,
}

impl fmt::Display for QueueKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.repo, self.base)
    }
}

/// The branch an entry's cumulative build is pushed to: `mq/<base>/<entry id>`.
pub fn queue_branch(base: &str, id: EntryId) -> String {
    format!("mq/{base}/{id}")
}

/// Where an entry is. `Queued → Building → Passed → Landed`, or `Ejected` from any of the first three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryState {
    /// Waiting for a place in the window, or for its build to be (re)made.
    Queued,
    /// Its candidate is pushed and CI runs on it.
    Building,
    /// Every required check is green on its candidate; it lands once every entry ahead of it landed.
    Passed,
    /// GitHub merged its pull request.
    Landed,
    /// It left the queue without landing: [`EjectReason`].
    Ejected,
}

impl EntryState {
    pub fn as_str(self) -> &'static str {
        match self {
            EntryState::Queued => "queued",
            EntryState::Building => "building",
            EntryState::Passed => "passed",
            EntryState::Landed => "landed",
            EntryState::Ejected => "ejected",
        }
    }

    pub fn parse(text: &str) -> Result<EntryState, Error> {
        Ok(match text {
            "queued" => EntryState::Queued,
            "building" => EntryState::Building,
            "passed" => EntryState::Passed,
            "landed" => EntryState::Landed,
            "ejected" => EntryState::Ejected,
            other => return Err(Error::internal(format!("unknown entry state `{other}`"))),
        })
    }

    /// Landed or ejected: nothing happens to it any more.
    pub fn is_terminal(self) -> bool {
        matches!(self, EntryState::Landed | EntryState::Ejected)
    }
}

/// Why an entry left the queue without landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EjectReason {
    /// A required check is red on its candidate.
    ChecksFailed,
    /// A required check did not finish within the queue's check timeout.
    Timeout,
    /// Its pull request does not merge onto the entries ahead of it.
    Conflict,
    /// Its pull request's head moved after it was queued.
    HeadMoved,
    /// Its pull request was closed, or merged outside the queue.
    Closed,
    /// Taken out by the API, the CLI or the label's removal.
    Dequeued,
    /// GitHub refused the merge (a ruleset, a review it requires).
    NotMergeable,
}

impl EjectReason {
    pub fn as_str(self) -> &'static str {
        match self {
            EjectReason::ChecksFailed => "checks_failed",
            EjectReason::Timeout => "timeout",
            EjectReason::Conflict => "conflict",
            EjectReason::HeadMoved => "head_moved",
            EjectReason::Closed => "closed",
            EjectReason::Dequeued => "dequeued",
            EjectReason::NotMergeable => "not_mergeable",
        }
    }

    pub fn parse(text: &str) -> Result<EjectReason, Error> {
        Ok(match text {
            "checks_failed" => EjectReason::ChecksFailed,
            "timeout" => EjectReason::Timeout,
            "conflict" => EjectReason::Conflict,
            "head_moved" => EjectReason::HeadMoved,
            "closed" => EjectReason::Closed,
            "dequeued" => EjectReason::Dequeued,
            "not_mergeable" => EjectReason::NotMergeable,
            other => return Err(Error::internal(format!("unknown eject reason `{other}`"))),
        })
    }

    /// A red build: what counts toward the automatic drop to depth 1.
    pub fn is_red_build(self) -> bool {
        matches!(self, EjectReason::ChecksFailed | EjectReason::Timeout)
    }
}

/// One pull request in one queue, as the `entries` table holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub queue: QueueKey,
    pub pr: u64,
    /// The pull request head the entry was admitted with; any other head ejects it (`head_moved`).
    pub head_sha: String,
    /// The squash commit's subject and body GitHub is asked to write.
    pub title: String,
    pub message: String,
    /// Who queued it: `label`, or `api:<token name>` and what the caller said.
    pub requested_by: String,
    /// It came in by the queue's label: its removal dequeues it, and écluse removes the label when it ejects it.
    pub via_label: bool,
    pub state: EntryState,
    /// The commit its candidate was built on: the base tip, or the candidate of the entry ahead of it.
    pub built_on: Option<String>,
    /// The cumulative commit pushed to its queue branch, and that commit's tree.
    pub candidate: Option<String>,
    pub candidate_tree: Option<String>,
    /// When its current candidate was pushed (unix seconds).
    pub build_started: Option<i64>,
    /// The commit GitHub's merge made on the base.
    pub landed_sha: Option<String>,
    pub eject_reason: Option<EjectReason>,
    /// The red checks with their links, the conflicting paths, or GitHub's words.
    pub detail: Option<String>,
    /// The `écluse` check run on its pull request head, and the state it last reported there.
    pub check_run_id: Option<u64>,
    pub reported: Option<String>,
    /// The label was taken off its pull request after it left the queue (always true for an entry not queued by label).
    pub label_cleared: bool,
    pub created: i64,
    pub updated: i64,
}

impl Entry {
    pub fn branch(&self) -> String {
        queue_branch(&self.queue.base, self.id)
    }
}

/// A pull request as GitHub's REST API shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub number: u64,
    /// GitHub's `state`: open or closed (a merged pull request is closed).
    pub open: bool,
    pub merged: bool,
    pub draft: bool,
    pub head_sha: String,
    pub base_ref: String,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    /// The commit GitHub's merge made, once merged.
    pub merge_commit_sha: Option<String>,
}

/// A required check's state on one commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pending,
    Success,
    Failure,
}

/// One check on a commit: a commit status (its context) or a check run (its name), the latest of that name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckState {
    pub name: String,
    pub status: CheckStatus,
    pub url: Option<String>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_repository_name_is_two_safe_segments() {
        let r = RepoName::parse("Les-Sherpas/mimic").unwrap();
        assert_eq!(
            (r.owner(), r.name(), r.key().as_str()),
            ("Les-Sherpas", "mimic", "les-sherpas/mimic")
        );
        for bad in ["mimic", "a/b/c", "a/..", "./b", "a/b c", "/b", "a/"] {
            assert!(RepoName::parse(bad).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn a_base_is_a_branch_name_git_takes() {
        for good in ["main", "dev", "release/2026-12", "hotFix/x"] {
            valid_base(good).unwrap();
        }
        for bad in ["", "-x", "a..b", "a b", "a:b", "a/", "x.lock", "a//b"] {
            assert!(valid_base(bad).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn states_and_reasons_read_back_what_they_write() {
        for s in [
            EntryState::Queued,
            EntryState::Building,
            EntryState::Passed,
            EntryState::Landed,
            EntryState::Ejected,
        ] {
            assert_eq!(EntryState::parse(s.as_str()).unwrap(), s);
        }
        for r in [
            EjectReason::ChecksFailed,
            EjectReason::Timeout,
            EjectReason::Conflict,
            EjectReason::HeadMoved,
            EjectReason::Closed,
            EjectReason::Dequeued,
            EjectReason::NotMergeable,
        ] {
            assert_eq!(EjectReason::parse(r.as_str()).unwrap(), r);
        }
        assert!(EntryState::parse("lost").is_err());
    }

    #[test]
    fn an_entry_builds_on_its_own_queue_branch() {
        assert_eq!(queue_branch("release/x", 12), "mq/release/x/12");
    }
}
