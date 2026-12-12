//! What the main-CI watch reads off GitHub: main's newest commits, each with the commit statuses Woodpecker posted on it
//! (`ci/woodpecker/push/<workflow>`), in one GraphQL call through `gh api`, as the repository's `gh` account (the token
//! in `env`), never the host's active one. The statuses are where Woodpecker already reports each push pipeline's
//! verdict, so reading them needs no credential beyond the `gh` account the merge path already uses.

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use serde::Deserialize;

use crate::date_parse::date_parse;
use crate::merge::gh::call_with;
use crate::secrets::store::whole_seconds;

/// The prefix of the commit-status contexts a Woodpecker push pipeline posts, one per workflow.
pub const PUSH_CONTEXT_PREFIX: &str = "ci/woodpecker/push/";
/// The prefix of a tag pipeline's statuses (`macos-release`, `linux-homebrew-tap`): they land on the tagged commit,
/// which is one of main's own.
pub const TAG_CONTEXT_PREFIX: &str = "ci/woodpecker/tag/";
/// Main's commits read a round: the span a ticket can list merges over and look back for the last green pipeline.
pub const HISTORY: usize = 50;

/// GitHub's state of one commit status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    /// Woodpecker's pending, running, blocked or created.
    Pending,
    Success,
    /// Woodpecker's failure or declined.
    Failure,
    /// Woodpecker's error, killed, canceled or skipped: GitHub has no state to tell them apart.
    Error,
}

impl CheckState {
    /// The GraphQL `StatusState`; `EXPECTED` (a required context not reported yet) is pending.
    fn parse(state: &str) -> Option<CheckState> {
        match state {
            "PENDING" | "EXPECTED" => Some(CheckState::Pending),
            "SUCCESS" => Some(CheckState::Success),
            "FAILURE" => Some(CheckState::Failure),
            "ERROR" => Some(CheckState::Error),
            _ => None,
        }
    }

    pub fn red(self) -> bool {
        matches!(self, CheckState::Failure | CheckState::Error)
    }
}

/// A Woodpecker pipeline, as a status's link names it: `<server>/repos/<repo_id>/pipeline/<number>[/<workflow pid>]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PipelineRef {
    pub repo_id: u64,
    pub number: u64,
}

impl PipelineRef {
    /// The pipeline a status link names, when the link is on `server` (`https://ci.example`): a link elsewhere names
    /// no pipeline of ours, and the Woodpecker token is only ever sent to `server`.
    pub fn parse(link: &str, server: &str) -> Option<PipelineRef> {
        let path = link.strip_prefix(server.trim_end_matches('/'))?;
        let mut parts = path.strip_prefix("/repos/")?.split('/');
        let repo_id = parts.next()?.parse().ok()?;
        if parts.next()? != "pipeline" {
            return None;
        }
        let number = parts.next()?.parse().ok()?;
        Some(PipelineRef { repo_id, number })
    }

    /// The pipeline's page on `server`.
    pub fn url(self, server: &str) -> String {
        format!(
            "{}/repos/{}/pipeline/{}",
            server.trim_end_matches('/'),
            self.repo_id,
            self.number
        )
    }
}

/// One workflow's status on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The workflow's name: the context without [`PUSH_CONTEXT_PREFIX`] (`linux-rust`, `linux-web`, `macos-rust`).
    pub name: String,
    pub state: CheckState,
    pub pipeline: PipelineRef,
    /// The workflow's page.
    pub url: String,
}

/// One commit of main, newest first in [`main_history`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    /// The first line of its message.
    pub subject: String,
    pub author: String,
    /// When it was committed, epoch seconds; none when GitHub gave no readable date. A squash merge's commit is made
    /// at the merge, so this is when the push happened.
    pub committed_secs: Option<i64>,
    /// Its Woodpecker push statuses, the newest per workflow; empty when no pipeline reported on it.
    pub checks: Vec<Check>,
    /// Its Woodpecker tag statuses: the release pipeline of a `vX.Y.Z` tag on this commit. They never count toward
    /// main's verdict; a red one is told to the main session once.
    pub tag_checks: Vec<Check>,
}

impl Commit {
    /// The tag workflows that failed on this commit.
    pub fn failed_tag_checks(&self) -> impl Iterator<Item = &Check> {
        self.tag_checks.iter().filter(|c| c.state.red())
    }
}

/// What a commit's checks say together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A workflow is still pending: no verdict yet.
    Running,
    Green,
    Red,
}

/// The newest Woodpecker pipeline on one commit and its verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub sha: String,
    /// The highest pipeline its checks name: a restart is a new, higher one.
    pub pipeline: PipelineRef,
    /// That pipeline's page.
    pub url: String,
    pub verdict: Verdict,
    pub checks: Vec<Check>,
}

impl Run {
    /// The run on `commit`; none when no Woodpecker push pipeline reported on it.
    pub fn of(commit: &Commit, server: &str) -> Option<Run> {
        let pipeline = commit.checks.iter().map(|c| c.pipeline).max()?;
        let verdict = if commit.checks.iter().any(|c| c.state == CheckState::Pending) {
            Verdict::Running
        } else if commit.checks.iter().any(|c| c.state.red()) {
            Verdict::Red
        } else {
            Verdict::Green
        };
        Some(Run {
            sha: commit.sha.clone(),
            pipeline,
            url: pipeline.url(server),
            verdict,
            checks: commit.checks.clone(),
        })
    }

    /// The workflows that are red.
    pub fn red_checks(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| c.state.red())
    }
}

const HISTORY_QUERY: &str = "query($owner: String!, $name: String!, $branch: String!, $count: Int!) { \
repository(owner: $owner, name: $name) { ref(qualifiedName: $branch) { target { ... on Commit { \
history(first: $count) { nodes { oid messageHeadline committedDate author { name } \
status { contexts { context state targetUrl } } } } } } } } }";

#[derive(Deserialize)]
struct Reply {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: Option<RepositoryJson>,
}

#[derive(Deserialize)]
struct RepositoryJson {
    #[serde(rename = "ref")]
    branch: Option<RefJson>,
}

#[derive(Deserialize)]
struct RefJson {
    target: TargetJson,
}

#[derive(Deserialize)]
struct TargetJson {
    history: HistoryJson,
}

#[derive(Deserialize)]
struct HistoryJson {
    nodes: Vec<CommitJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitJson {
    oid: String,
    message_headline: String,
    committed_date: Option<String>,
    author: Option<AuthorJson>,
    status: Option<StatusJson>,
}

#[derive(Deserialize)]
struct AuthorJson {
    name: Option<String>,
}

#[derive(Deserialize)]
struct StatusJson {
    contexts: Vec<ContextJson>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ContextJson {
    context: String,
    state: String,
    target_url: Option<String>,
}

/// The Woodpecker check a status is, when it is one: a context under `prefix` linking to a pipeline on `server`.
fn check(status: ContextJson, prefix: &str, server: &str) -> Option<Check> {
    let name = status.context.strip_prefix(prefix)?.to_owned();
    let url = status.target_url?;
    Some(Check {
        name,
        state: CheckState::parse(&status.state)?,
        pipeline: PipelineRef::parse(&url, server)?,
        url,
    })
}

/// The Woodpecker checks under `prefix` among a commit's statuses.
fn statuses(status: Option<&StatusJson>, prefix: &str, server: &str) -> Vec<Check> {
    status.map_or_default(|s| {
        s.contexts
            .iter()
            .filter_map(|status| check(status.clone(), prefix, server))
            .collect()
    })
}

/// Main's newest [`HISTORY`] commits on `repo` (`owner/name`), newest first, with the Woodpecker checks on `server`.
pub async fn main_history(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    branch: &str,
    server: &str,
) -> Result<Vec<Commit>, Error> {
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| Error::refused(format!("{repo}: the repository is owner/name")))?;
    let query = format!("query={HISTORY_QUERY}");
    let owner = format!("owner={owner}");
    let name = format!("name={name}");
    let branch_ref = format!("branch=refs/heads/{branch}");
    let count = format!("count={HISTORY}");
    let argv = [
        "gh",
        "api",
        "graphql",
        "-f",
        &query,
        "-f",
        &owner,
        "-f",
        &name,
        "-f",
        &branch_ref,
        "-F",
        &count,
    ];
    let ran = exec.run_async(&call_with(&argv, env)).await;
    if ran.code != 0 {
        return Err(Error::internal(format!(
            "gh api graphql ({repo} {branch} history): {}",
            js_trim(&ran.err)
        )));
    }
    let reply: Reply = serde_json::from_str(&ran.out).map_err(|e| {
        Error::internal(format!(
            "gh api graphql ({repo} {branch} history): malformed reply: {e}"
        ))
    })?;
    let branch_json = reply
        .data
        .repository
        .and_then(|r| r.branch)
        .ok_or_else(|| Error::internal(format!("{repo}: no branch {branch}")))?;
    Ok(branch_json
        .target
        .history
        .nodes
        .into_iter()
        .map(|c| Commit {
            sha: c.oid,
            subject: c.message_headline,
            author: c.author.and_then(|a| a.name).unwrap_or_default(),
            committed_secs: c
                .committed_date
                .as_deref()
                .and_then(date_parse)
                .map(whole_seconds),
            checks: statuses(c.status.as_ref(), PUSH_CONTEXT_PREFIX, server),
            tag_checks: statuses(c.status.as_ref(), TAG_CONTEXT_PREFIX, server),
        })
        .collect())
}

/// The push workflow that tags a merged release pull request and creates its GitHub Release
/// (`.woodpecker/linux-release-please.yaml`).
pub const RELEASE_WORKFLOW: &str = "linux-release-please";

/// The tag a release-please release commit cuts: `chore(main): release 9.0.1 (#1076)` is `v9.0.1`; any other subject
/// none.
pub fn release_tag(subject: &str) -> Option<String> {
    let version = subject
        .strip_prefix("chore(main): release ")?
        .split_whitespace()
        .next()?;
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| format!("v{version}"))
}

/// Whether `repo` (`owner/name`) has a GitHub Release for `tag`, asked as the repository's `gh` account.
pub async fn release_exists(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    tag: &str,
) -> Result<bool, Error> {
    let path = format!("repos/{repo}/releases/tags/{tag}");
    let ran = exec
        .run_async(&call_with(&["gh", "api", &path, "--jq", ".id"], env))
        .await;
    if ran.code == 0 {
        return Ok(true);
    }
    if ran.err.contains("HTTP 404") {
        return Ok(false);
    }
    Err(Error::internal(format!(
        "gh api {path}: {}",
        js_trim(&ran.err)
    )))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SERVER: &str = "https://ci.example";

    fn status(context: &str, state: &str, url: &str) -> ContextJson {
        ContextJson {
            context: context.to_owned(),
            state: state.to_owned(),
            target_url: Some(url.to_owned()),
        }
    }

    fn commit(checks: &[(&str, CheckState, u64)]) -> Commit {
        Commit {
            sha: "a".repeat(40),
            subject: String::new(),
            author: String::new(),
            committed_secs: None,
            checks: checks
                .iter()
                .map(|(name, state, number)| Check {
                    name: (*name).to_owned(),
                    state: *state,
                    pipeline: PipelineRef {
                        repo_id: 3,
                        number: *number,
                    },
                    url: format!("{SERVER}/repos/3/pipeline/{number}/1"),
                })
                .collect(),
            tag_checks: Vec::new(),
        }
    }

    #[test]
    fn a_status_link_names_its_pipeline_only_on_the_configured_server() {
        assert_eq!(
            PipelineRef::parse("https://ci.example/repos/3/pipeline/9/2", SERVER),
            Some(PipelineRef {
                repo_id: 3,
                number: 9
            })
        );
        assert_eq!(
            PipelineRef::parse(
                "https://ci.example/repos/3/pipeline/9",
                "https://ci.example/"
            ),
            Some(PipelineRef {
                repo_id: 3,
                number: 9
            })
        );
        assert_eq!(
            PipelineRef::parse("https://evil.example/repos/3/pipeline/9/2", SERVER),
            None
        );
        assert_eq!(
            PipelineRef::parse("https://ci.example/repos/3/builds/9", SERVER),
            None
        );
        assert_eq!(
            PipelineRef::parse("https://ci.example/repos/x/pipeline/9", SERVER),
            None
        );
    }

    #[test]
    fn only_woodpecker_push_statuses_on_the_server_are_checks() {
        let rust = check(
            status(
                "ci/woodpecker/push/linux-rust",
                "FAILURE",
                "https://ci.example/repos/3/pipeline/9/1",
            ),
            PUSH_CONTEXT_PREFIX,
            SERVER,
        )
        .unwrap();
        assert_eq!(rust.name, "linux-rust");
        assert_eq!(rust.state, CheckState::Failure);
        assert_eq!(
            rust.pipeline,
            PipelineRef {
                repo_id: 3,
                number: 9
            }
        );
        for (context, url) in [
            (
                "ci/woodpecker/pr/linux-rust",
                "https://ci.example/repos/3/pipeline/9/1",
            ),
            (
                "ci/woodpecker/push/linux-rust",
                "https://evil.example/repos/3/pipeline/9/1",
            ),
            ("github/actions", "https://ci.example/repos/3/pipeline/9/1"),
        ] {
            assert_eq!(
                check(status(context, "SUCCESS", url), PUSH_CONTEXT_PREFIX, SERVER),
                None,
                "{context} {url}"
            );
        }
    }

    #[test]
    fn the_verdict_is_running_while_any_check_is_pending_then_red_if_any_is_red() {
        use CheckState::{Error, Failure, Pending, Success};
        let verdict = |checks: &[(&str, CheckState, u64)]| {
            Run::of(&commit(checks), SERVER).map(|r| r.verdict)
        };
        assert_eq!(verdict(&[]), None, "no status: no run");
        assert_eq!(
            verdict(&[("linux-rust", Success, 9), ("linux-web", Success, 9)]),
            Some(Verdict::Green)
        );
        assert_eq!(
            verdict(&[("linux-rust", Failure, 9), ("linux-web", Success, 9)]),
            Some(Verdict::Red)
        );
        assert_eq!(verdict(&[("linux-rust", Error, 9)]), Some(Verdict::Red));
        assert_eq!(
            verdict(&[("linux-rust", Failure, 9), ("linux-web", Pending, 9)]),
            Some(Verdict::Running)
        );
    }

    #[test]
    fn a_pending_macos_workflow_keeps_a_head_running_that_the_linux_ones_have_greened() {
        use CheckState::{Failure, Pending, Success};
        let verdict = |checks: &[(&str, CheckState, u64)]| {
            Run::of(&commit(checks), SERVER).map(|r| r.verdict)
        };
        let linux = [("linux-rust", Success, 9), ("linux-web", Success, 9)];
        assert_eq!(
            verdict(&[linux[0], linux[1], ("macos-rust", Pending, 9)]),
            Some(Verdict::Running)
        );
        assert_eq!(
            verdict(&[linux[0], linux[1], ("macos-rust", Success, 9)]),
            Some(Verdict::Green)
        );
        assert_eq!(
            verdict(&[linux[0], linux[1], ("macos-rust", Failure, 9)]),
            Some(Verdict::Red)
        );
    }

    #[test]
    fn a_run_is_the_highest_pipeline_its_checks_name() {
        use CheckState::{Failure, Pending};
        let run = Run::of(
            &commit(&[("linux-rust", Pending, 12), ("linux-web", Failure, 9)]),
            SERVER,
        )
        .unwrap();
        assert_eq!(run.pipeline.number, 12);
        assert_eq!(run.url, "https://ci.example/repos/3/pipeline/12");
    }

    #[test]
    fn graphql_states_map_to_check_states() {
        assert_eq!(CheckState::parse("EXPECTED"), Some(CheckState::Pending));
        assert_eq!(CheckState::parse("ERROR"), Some(CheckState::Error));
        assert_eq!(CheckState::parse("NEUTRAL"), None);
    }
}
