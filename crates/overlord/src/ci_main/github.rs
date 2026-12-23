//! What the main-CI watch reads off GitHub: main's newest commits, each with the check runs GitHub Actions posted on
//! it (`main / <job>` on main's pushes, `release / <job>` on the release one), in one GraphQL call through `gh api`,
//! as the repository's `gh` account (the token in `env`), never the host's active one. The check runs are where
//! Actions already reports each job's verdict, so reading them needs no credential beyond the `gh` account the merge
//! path already uses.

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::{
    CheckRead, CheckState as LinkCheckState, CiCheck, RollupItem, live_items,
};
use overlord_core::json::js_trim;
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

use crate::date_parse::date_parse;
use crate::merge::gh::call_with;
use crate::secrets::store::whole_seconds;

/// The prefix of the check-run names main's gate posts, one per job of the `main` workflow.
pub const MAIN_CHECK_PREFIX: &str = "main / ";
/// The prefix of the `release` workflow's check runs (`release / please`, `release / macos`, …): they land on the
/// commit the release was merged or tagged on, which is one of main's own.
pub const RELEASE_CHECK_PREFIX: &str = "release / ";
/// The release workflow's gate check: a red one on main's head is main's failure, not a release build's.
pub const RELEASE_WORKFLOW: &str = "release / please";
/// Main's commits read a round: the span a ticket can list merges over and look back for the last green pipeline.
pub const HISTORY: usize = 50;

/// GitHub's state of one check on a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    /// Queued or in progress; a legacy status's pending or expected; a run cancelled with no run of the same check
    /// replacing it on the commit (a newer push superseded it, main.yml's `concurrency` cancels it, or someone stopped
    /// it), or one GitHub marked stale, which a newer run supersedes; as `overlord_core::github::check_reads` reads
    /// them: no verdict, red or green.
    Pending,
    /// Succeeded, neutral, or skipped (a job its `if` kept from running on this event).
    Success,
    /// Failed, timed out, action required, or a startup failure.
    Failure,
    /// A legacy status's error.
    Error,
}

impl CheckState {
    /// A legacy commit status's `state`.
    fn parse_status(state: &str) -> Option<CheckState> {
        match state {
            "PENDING" | "EXPECTED" => Some(CheckState::Pending),
            "SUCCESS" => Some(CheckState::Success),
            "FAILURE" => Some(CheckState::Failure),
            "ERROR" => Some(CheckState::Error),
            _ => None,
        }
    }

    /// A check run's `conclusion` once it finished ([`RollupItem::run_finished`]).
    fn parse_run(item: &RollupItem) -> Option<CheckState> {
        if !item.run_finished() {
            return Some(CheckState::Pending);
        }
        Self::completed(item.conclusion.as_deref()?)
    }

    pub(super) fn completed(conclusion: &str) -> Option<Self> {
        for (names, state) in [
            (&["success", "neutral", "skipped"][..], Self::Success),
            (&["cancelled", "stale"][..], Self::Pending),
            (
                &["failure", "timed_out", "action_required", "startup_failure"][..],
                Self::Failure,
            ),
        ] {
            if names
                .iter()
                .any(|name| conclusion.eq_ignore_ascii_case(name))
            {
                return Some(state);
            }
        }
        None
    }

    pub fn red(self) -> bool {
        matches!(self, CheckState::Failure | CheckState::Error)
    }
}

/// A GitHub Actions run id, with the attempt its check run shows when the URL names one: a rerun keeps the run id and
/// posts a higher attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunRef {
    pub run_id: u64,
    pub attempt: u64,
}

impl RunRef {
    /// The run a check's link names: `https://github.com/<owner>/<repo>/actions/runs/<id>[/attempts/<n>]`. A link
    /// elsewhere (a legacy status's page) names no run.
    pub fn parse(link: &str) -> Option<RunRef> {
        let at = link.find("/actions/runs/")? + "/actions/runs/".len();
        let rest = &link[at..];
        let (run_id, rest) = take_digits(rest)?;
        let attempt = rest
            .strip_prefix("/attempts/")
            .and_then(take_digits)
            .map_or(0, |(n, _)| n);
        Some(RunRef { run_id, attempt })
    }

    /// The run's page on `github.com/<repo>`.
    pub fn url(self, repo: &str) -> String {
        format!("https://github.com/{repo}/actions/runs/{}", self.run_id)
    }
}

/// An Actions link with a repository and exact path segments. An arbitrary URL containing `/actions/runs/`
/// is not proof of repository, run, attempt or job identity.
pub(super) fn actions_link(url: &str) -> Option<(&str, RunRef, Option<u64>)> {
    let path = url.split(['?', '#']).next()?.strip_prefix("https://")?;
    let (host, path) = path.split_once('/')?;
    if !host.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let (repo, rest) = path.split_once("/actions/runs/")?;
    let (owner, name) = repo.split_once('/')?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    let (run_id, rest) = take_digits(rest)?;
    if run_id == 0 {
        return None;
    }
    let (attempt, job) = if let Some(attempt) = rest.strip_prefix("/attempts/") {
        (attempt.parse::<std::num::NonZeroU64>().ok()?.get(), None)
    } else if let Some(id) = rest.strip_prefix("/job/") {
        (0, Some(id.parse::<std::num::NonZeroU64>().ok()?.get()))
    } else if rest.is_empty() {
        (0, None)
    } else {
        return None;
    };
    Some((repo, RunRef { run_id, attempt }, job))
}

fn take_digits(text: &str) -> Option<(u64, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    Some((digits.parse().ok()?, rest))
}

/// One check on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The check's name as GitHub shows it: `main / rust`, `release / please`.
    pub name: String,
    pub state: CheckState,
    /// The Actions run it belongs to; `run_id` 0 when the check is a legacy status whose link names no run.
    pub run: RunRef,
    /// The check's page (the run, or the attempt it ran in).
    pub url: String,
}

impl Check {
    /// This check as a link's check reads it: pending, passed or failed, with no GitHub times (the history read asks
    /// for none), so a running one counts from when overlordd first read it.
    pub fn read(&self) -> CheckRead {
        CheckRead {
            check: CiCheck {
                name: self.name.clone(),
                url: self.url.clone(),
            },
            state: match self.state {
                CheckState::Pending => LinkCheckState::Pending,
                CheckState::Success => LinkCheckState::Pass,
                CheckState::Failure | CheckState::Error => LinkCheckState::Fail,
            },
            queued: false,
            started: None,
            finished: None,
        }
    }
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
    /// Its gate checks (`main / *` and `release / please`), the newest per job; empty when none reported on it.
    pub checks: Vec<Check>,
    /// Its release-machinery checks (`release / macos`, `release / deb`, `release / apt`, `release / tap`). They
    /// never count toward main's verdict; a red one is told to the main session once.
    pub release_checks: Vec<Check>,
}

impl Commit {
    /// The release-machinery checks that failed on this commit.
    pub fn failed_release_checks(&self) -> impl Iterator<Item = &Check> {
        self.release_checks.iter().filter(|c| c.state.red())
    }
}

/// What a commit's checks say together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A check is still pending: no verdict yet.
    Running,
    Green,
    Red,
}

/// A commit's gate checks and their verdict together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub sha: String,
    /// The Actions run its checks belong to: the red checks' when any is red (the one a restart targets), else the
    /// newest. 0 when every check is a legacy status without a run.
    pub run_id: u64,
    pub attempt: u64,
    /// The run's page; empty when there is no run.
    pub url: String,
    pub verdict: Verdict,
    pub checks: Vec<Check>,
}

impl Run {
    /// The run on `commit` (`repo` is `owner/name`); none when no gate check reported on it.
    pub fn of(commit: &Commit, repo: &str) -> Option<Run> {
        let picked = commit
            .checks
            .iter()
            .max_by_key(|check| (check.state.red(), check.run))?
            .run;
        let verdict = if commit.checks.iter().any(|c| c.state == CheckState::Pending) {
            Verdict::Running
        } else if commit.checks.iter().any(|c| c.state.red()) {
            Verdict::Red
        } else {
            Verdict::Green
        };
        Some(Run {
            sha: commit.sha.clone(),
            run_id: picked.run_id,
            attempt: picked.attempt,
            url: if picked.run_id == 0 {
                String::new()
            } else {
                picked.url(repo)
            },
            verdict,
            checks: commit.checks.clone(),
        })
    }

    /// The checks that are red.
    pub fn red_checks(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| c.state.red())
    }
}

const HISTORY_QUERY: &str = "query($owner: String!, $name: String!, $branch: String!, $count: Int!) { \
repository(owner: $owner, name: $name) { databaseId ref(qualifiedName: $branch) { target { ... on Commit { \
history(first: $count) { nodes { oid messageHeadline committedDate author { name } \
statusCheckRollup { contexts(first: 100) { nodes { ... on CheckRun { name status conclusion detailsUrl } \
... on StatusContext { context state targetUrl } } } } } } } } } } }";

#[derive(Deserialize)]
struct Reply<'a> {
    #[serde(borrow)]
    data: Data<'a>,
}

#[derive(Deserialize)]
struct Data<'a> {
    #[serde(borrow)]
    repository: Option<RepositoryJson<'a>>,
}

#[derive(Deserialize)]
struct RepositoryJson<'a> {
    #[serde(default, rename = "databaseId")]
    database_id: Value,
    #[serde(borrow, rename = "ref")]
    branch: Option<&'a RawValue>,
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
    status_check_rollup: Option<RollupJson>,
}

#[derive(Deserialize)]
struct RollupJson {
    contexts: ContextsJson,
}

#[derive(Deserialize)]
struct ContextsJson {
    nodes: Vec<RollupItem>,
}

#[derive(Deserialize)]
struct AuthorJson {
    name: Option<String>,
}

/// The check one rollup item is, when it is one of ours: a check run or status named under [`MAIN_CHECK_PREFIX`],
/// [`RELEASE_CHECK_PREFIX`], or the release workflow itself; the release-please check is a gate, the release
/// build's are not. Pre-migration Woodpecker statuses are nobody's.
fn check(item: &RollupItem, repo: &str) -> Option<(&'static str, Check)> {
    let raw = item.label();
    // A pre-migration Woodpecker status (`ci/woodpecker/push/linux-rust`) is not ours any more: Actions never
    // reruns it, so counting it as a gate or release machinery would wedge main on a check that can never clear.
    if raw.starts_with("ci/woodpecker/") {
        return None;
    }
    let name = raw.to_owned();
    let url = item
        .details_url
        .as_deref()
        .or(item.target_url.as_deref())
        .unwrap_or_default()
        .to_owned();
    let state = match item.status.as_deref() {
        Some(status) if !status.is_empty() => CheckState::parse_run(item)?,
        _ => CheckState::parse_status(item.state.as_deref()?)?,
    };
    let run = actions_link(&url)
        .filter(|(link_repo, _, _)| link_repo.eq_ignore_ascii_case(repo))
        .map_or(
            RunRef {
                run_id: 0,
                attempt: 0,
            },
            |(_, run, _)| run,
        );
    // Gate: main's own jobs, plus the release workflow's release-please job (main's release machinery used to gate
    // there, so a red release-please on main's head is still main's failure). Release machinery: the release build and
    // the tap, told to the main session instead of gating.
    let gate = name.starts_with(MAIN_CHECK_PREFIX) || name == RELEASE_WORKFLOW;
    if !gate && !name.starts_with(RELEASE_CHECK_PREFIX) {
        return None;
    }
    Some((
        if gate { "gate" } else { "release" },
        Check {
            name,
            state,
            run,
            url,
        },
    ))
}

/// Main's newest [`HISTORY`] commits on `repo` (`owner/name`), newest first, with the Actions checks on them.
pub async fn main_history(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    branch: &str,
) -> Result<Vec<Commit>, Error> {
    main_history_with_repo_id(exec, env, repo, branch)
        .await?
        .commits
}

/// The same response can identify the repository even when its branch history is unavailable.
pub(crate) struct HistoryRead {
    pub repo_id: Option<i64>,
    pub commits: Result<Vec<Commit>, Error>,
}

/// Read branch history and repository identity from the same GitHub response.
///
/// # Errors
///
/// Returns an error when the name is malformed, the request fails, or the reply has no readable
/// repository. A missing or unreadable branch is returned separately from the repository ID.
pub(crate) async fn main_history_with_repo_id(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    branch: &str,
) -> Result<HistoryRead, Error> {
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
    parse_history(&ran.out, repo, branch)
}

fn parse_history(out: &str, repo: &str, branch: &str) -> Result<HistoryRead, Error> {
    let malformed = |e| {
        Error::internal(format!(
            "gh api graphql ({repo} {branch} history): malformed reply: {e}"
        ))
    };
    let no_branch = || Error::internal(format!("{repo}: no branch {branch}"));
    let reply: Reply<'_> = serde_json::from_str(out).map_err(malformed)?;
    let repository = reply.data.repository.ok_or_else(no_branch)?;
    let repo_id = repository.database_id.as_i64().filter(|&id| id > 0);
    let commits = repository
        .branch
        .ok_or_else(no_branch)
        .and_then(|branch| serde_json::from_str(branch.get()).map_err(malformed))
        .map(|branch| commits_of(branch, repo));
    Ok(HistoryRead { repo_id, commits })
}

fn commits_of(branch: RefJson, repo: &str) -> Vec<Commit> {
    branch
        .target
        .history
        .nodes
        .into_iter()
        .map(|c| {
            let mut checks = Vec::new();
            let mut release_checks = Vec::new();
            let rollup = c.status_check_rollup.map_or_default(|r| r.contexts.nodes);
            for item in live_items(&rollup) {
                match check(item, repo) {
                    Some(("gate", one)) => checks.push(one),
                    Some((_, one)) => release_checks.push(one),
                    None => {}
                }
            }
            Commit {
                sha: c.oid,
                subject: c.message_headline,
                author: c.author.and_then(|a| a.name).unwrap_or_default(),
                committed_secs: c
                    .committed_date
                    .as_deref()
                    .and_then(date_parse)
                    .map(whole_seconds),
                checks,
                release_checks,
            }
        })
        .collect()
}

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
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    fn run_item(name: &str, status: &str, conclusion: Option<&str>, url: &str) -> RollupItem {
        RollupItem {
            name: Some(name.to_owned()),
            status: Some(status.to_owned()),
            conclusion: conclusion.map(str::to_owned),
            details_url: Some(url.to_owned()),
            ..RollupItem::default()
        }
    }

    fn status_item(context: &str, state: &str, url: &str) -> RollupItem {
        RollupItem {
            context: Some(context.to_owned()),
            state: Some(state.to_owned()),
            target_url: Some(url.to_owned()),
            ..RollupItem::default()
        }
    }

    #[test]
    fn a_run_link_names_its_id_and_attempt() {
        assert_eq!(
            RunRef::parse("https://github.com/o/r/actions/runs/123/attempts/2"),
            Some(RunRef {
                run_id: 123,
                attempt: 2
            })
        );
        assert_eq!(
            RunRef::parse("https://github.com/o/r/actions/runs/123"),
            Some(RunRef {
                run_id: 123,
                attempt: 0
            })
        );
        assert_eq!(
            RunRef::parse("https://ci.example/repos/3/pipeline/9/1"),
            None,
            "a legacy status's page names no run"
        );
        assert_eq!(RunRef::parse("https://github.com/o/r/actions/runs/x"), None);
    }

    #[test]
    fn only_the_gate_and_release_checks_are_ours() {
        let gate = |name: &str, item: RollupItem| check(&item, "o/r").unwrap().1.name == name;
        assert!(gate(
            "main / rust",
            run_item(
                "main / rust",
                "COMPLETED",
                Some("FAILURE"),
                "https://github.com/o/r/actions/runs/9"
            )
        ));
        assert!(gate(
            "release / please",
            run_item(
                "release / please",
                "COMPLETED",
                Some("SUCCESS"),
                "https://github.com/o/r/actions/runs/10"
            )
        ));
        for (name, item) in [
            (
                "pr / rust",
                run_item("pr / rust", "COMPLETED", Some("FAILURE"), ""),
            ),
            ("rust", run_item("rust", "COMPLETED", Some("FAILURE"), "")),
            (
                "other ci",
                status_item("other ci", "FAILURE", "https://ci.example/x"),
            ),
        ] {
            assert_eq!(check(&item, "o/r"), None, "{name} is not ours");
        }
    }

    #[test]
    fn conclusions_map_to_check_states() {
        let state = |conclusion: Option<&str>| {
            check(
                &run_item(
                    "main / rust",
                    "COMPLETED",
                    conclusion,
                    "https://github.com/o/r/actions/runs/9",
                ),
                "o/r",
            )
            .unwrap()
            .1
            .state
        };
        assert_eq!(state(Some("SUCCESS")), CheckState::Success);
        assert_eq!(state(Some("SKIPPED")), CheckState::Success);
        assert_eq!(state(Some("FAILURE")), CheckState::Failure);
        assert_eq!(state(Some("TIMED_OUT")), CheckState::Failure);
        assert_eq!(
            state(Some("CANCELLED")),
            CheckState::Pending,
            "a cancelled run no other run replaced is no verdict, red or green"
        );
        assert_eq!(
            state(Some("STALE")),
            CheckState::Pending,
            "a run a newer one supersedes waits for that one, as the pull request reader does"
        );
        assert!(
            check(
                &run_item(
                    "main / rust",
                    "COMPLETED",
                    None,
                    "https://github.com/o/r/actions/runs/9",
                ),
                "o/r"
            )
            .is_none(),
            "a completed run with no conclusion is unreadable"
        );
        let running = check(
            &run_item(
                "main / rust",
                "IN_PROGRESS",
                None,
                "https://github.com/o/r/actions/runs/9",
            ),
            "o/r",
        )
        .unwrap()
        .1
        .state;
        assert_eq!(running, CheckState::Pending);
        assert!(
            check(
                &status_item("ci/woodpecker/push/linux-rust", "SUCCESS", ""),
                "o/r"
            )
            .is_none(),
            "a Woodpecker status is not ours any more"
        );
    }

    #[test]
    fn history_only_uses_a_positive_repository_database_id() {
        use serde_json::json;

        for (database_id, expected) in [
            (Some(json!(42)), Some(42)),
            (None, None),
            (Some(Value::Null), None),
            (Some(json!(0)), None),
            (Some(json!(-42)), None),
            (Some(json!("42")), None),
        ] {
            let mut reply = json!({
                "data": { "repository": { "ref": { "target": { "history": { "nodes": [
                    { "oid": "abcd", "messageHeadline": "Fix #5" }
                ] } } } } }
            });
            if let Some(id) = database_id {
                reply
                    .pointer_mut("/data/repository")
                    .and_then(Value::as_object_mut)
                    .unwrap()
                    .insert("databaseId".into(), id);
            }
            let read = parse_history(&reply.to_string(), "o/r", "main").unwrap();
            assert_eq!(read.repo_id, expected, "{reply}");
            let commits = read.commits.unwrap();
            let [commit] = commits.as_slice() else {
                panic!("expected history even without an ID, got {commits:?}");
            };
            assert_eq!(commit.sha, "abcd");
        }
    }

    #[test]
    fn history_retains_repository_identity_without_a_branch_or_commit_target() {
        for (out, expected_id, error) in [
            (
                r#"{"data":{"repository":{"databaseId":43,"ref":null}}}"#,
                Some(43),
                "o/r: no branch main",
            ),
            (
                r#"{"data":{"repository":{"databaseId":43,"ref":{"target":{}}}}}"#,
                Some(43),
                "gh api graphql (o/r main history): malformed reply:",
            ),
            (
                r#"{"data":{"repository":{"ref":null}}}"#,
                None,
                "o/r: no branch main",
            ),
        ] {
            let read = parse_history(out, "o/r", "main").unwrap();
            assert_eq!(read.repo_id, expected_id);
            assert!(read.commits.unwrap_err().message().starts_with(error));
        }
    }

    #[test]
    fn the_history_query_parses_with_the_variables_main_history_passes() {
        use graphql_parser::query::{Definition, OperationDefinition, parse_query};
        let doc = parse_query::<&str>(HISTORY_QUERY)
            .unwrap_or_else(|e| panic!("HISTORY_QUERY is not valid GraphQL: {e}"));
        let [Definition::Operation(OperationDefinition::Query(query))] = doc.definitions.as_slice()
        else {
            panic!("HISTORY_QUERY must be exactly one query operation, got {doc}");
        };
        let mut names: Vec<&str> = query.variable_definitions.iter().map(|v| v.name).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["branch", "count", "name", "owner"],
            "the -f/-F fields main_history sends"
        );
    }
}
