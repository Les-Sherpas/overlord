//! What a merge slot reads off GitHub through `gh`: a pull request's state, base and head, the checks on its head, and
//! the repository facts it merges by (its name, default branch and merge method), read at each use and never kept; and
//! what the land ([`super::land`]) reads and asks of a called slot's pull request ([`LandView`], [`update_branch`],
//! [`merge_pr`]). Sync over [`Exec`]; async callers wrap it once in `spawn_blocking`.

use overlord_core::Error;
use overlord_core::conventional::SquashMessage;
use overlord_core::exec::{Call, Exec, Ran};
use overlord_core::github::{PrChecks, PrState, RollupItem, checks_of};
use overlord_core::json::js_trim;
use overlord_db::Db;
use serde::Deserialize;

use super::facts::glob_match;
use crate::store::stored::stored_text;

use super::policy::MergeMethod;
use crate::github_app::daemon::GhAuth;

/// A pull request's identity, state, title, body, base and head, merge commit once merged, files, and head checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrView {
    /// The PR number in GitHub's payload, not the number used to fetch it.
    pub number: Option<i64>,
    /// The destination repository's GitHub ID, when reported.
    pub base_repo_id: Option<i64>,
    /// The source repository's GitHub ID, when reported; never inferred from the destination.
    pub head_repo_id: Option<i64>,
    pub state: PrState,
    /// Its title: the squash merge's subject (`overlord_core::conventional`).
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
    pub branch: String,
    pub merge_sha: Option<String>,
    pub files: Vec<String>,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN` (GitHub still computing), as the read saw it: the slots pass sends a
    /// conflicting slot's session its rebase notice from this (`super::rebase_needed`).
    pub mergeable: String,
    /// Its body names a pull request it depends on (`Depends on owner/repo#n`).
    pub depends: bool,
    /// The pull requests its body's `Carries #a, #b` line names: it is a merge train for them (`merge::train`).
    pub carries: Vec<i64>,
    /// The work ticket its body's `Ticket: <slug>` line names.
    pub marker: Option<String>,
    /// The status checks on its head, as GitHub rolls them up; [`call_checks`] reads which gate a call.
    pub rollup: Vec<RollupItem>,
}

impl PrView {
    /// The pull request `number` as its squash merge reads it.
    pub fn merged_as(&self, number: i64) -> overlord_core::conventional::MergedPr<'_> {
        overlord_core::conventional::MergedPr {
            number,
            title: &self.title,
            body: &self.body,
        }
    }
}

pub(crate) type Env = [(String, String)];

/// `argv` with `env` on top of the runner's environment.
pub(crate) fn call_with(argv: &[&str], env: &Env) -> Call {
    env.iter().fold(
        Call::new(argv.iter().map(|a| (*a).to_owned())),
        |call, (name, value)| call.env_add(name, value.clone()),
    )
}

/// `merge.ignored-checks`: patterns of check names (a status context or a check run's name) that never gate a call,
/// comma separated, matched as [`super::facts::glob_match`] matches paths and in any case: `*` within a `/` segment.
pub const IGNORED_CHECKS: &str = "merge.ignored-checks";
/// None: every check gates until the workspace names one.
pub const IGNORED_CHECKS_DEFAULT: &str = "";

/// The workspace's `merge.ignored-checks` patterns, lowercased; empty when the setting was emptied.
pub fn ignored_checks(db: &Db, key: &str) -> Result<Vec<String>, Error> {
    Ok(super::facts::list(&stored_text(
        db,
        key,
        IGNORED_CHECKS,
        IGNORED_CHECKS_DEFAULT,
    )?)
    .into_iter()
    .map(|p| p.to_ascii_lowercase())
    .collect())
}

/// The verdict of the checks on the head that gate a call: every check whose name matches none of `ignored`
/// (lowercased patterns, [`ignored_checks`]).
pub fn call_checks(rollup: &[RollupItem], ignored: &[String]) -> PrChecks {
    let gating: Vec<RollupItem> = rollup
        .iter()
        .filter(|c| {
            let name = c.label().to_ascii_lowercase();
            !ignored.iter().any(|p| glob_match(p, &name))
        })
        .cloned()
        .collect();
    checks_of(&gating)
}

/// Whether a PR body names one it depends on: `Depends on` followed by a `#n` or `owner/repo#n` reference, in any case.
pub fn names_dependency(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.match_indices("depends on").any(|(at, found)| {
        lower[at + found.len()..]
            .split_whitespace()
            .next()
            .is_some_and(|reference| {
                reference
                    .trim_matches(|c: char| matches!(c, '`' | '*' | ',' | '.' | ':' | '(' | ')'))
                    .contains('#')
            })
    })
}

/// The error of a `gh` call that failed: the call, then `gh`'s words.
fn gh_failed(call: &str, err: &str) -> Error {
    Error::internal(format!("{call}: {}", js_trim(err)))
}

/// Pull request `repo#pr` with its files and the checks on its head, read over REST ([`super::gh_rest`]) as `auth`.
pub fn read_pr(exec: &dyn Exec, repo: &str, pr: u64, auth: &GhAuth) -> Result<PrView, Error> {
    let number = i64::try_from(pr).map_err(Error::internal)?;
    let now = crate::github_quota::wall_now();
    let found = super::gh_rest::pull(exec, auth, repo, number, now)?.ok_or_else(|| {
        Error::internal(format!("{repo}#{pr}: GitHub knows no such pull request"))
    })?;
    super::gh_rest::view(exec, auth, repo, number, found, now)
}

/// Close `repo#pr` with `comment`, as `account` (`None`: the active one): what a carried pull request gets once its
/// train merged.
pub fn close_pr_with_comment(
    exec: &dyn Exec,
    repo: &str,
    pr: u64,
    comment: &str,
    auth: &GhAuth,
) -> Result<(), Error> {
    let env = auth.env();
    let number = pr.to_string();
    let closed = exec.run(&call_with(
        &[
            "gh",
            "pr",
            "close",
            &number,
            "--repo",
            repo,
            "--comment",
            comment,
        ],
        env,
    ));
    if closed.code != 0 {
        return Err(Error::internal(format!(
            "gh pr close {repo}#{pr}: {}",
            js_trim(&closed.err)
        )));
    }
    Ok(())
}

/// Whether `head` holds `commit` on GitHub (`compare/<commit>...<head>` says `ahead` or `identical`), as `account`
/// (`None`: the active one).
pub fn holds_commit(
    exec: &dyn Exec,
    repo: &str,
    commit: &str,
    head: &str,
    auth: &GhAuth,
) -> Result<bool, Error> {
    let env = auth.env();
    Ok(compare_status(exec, env, repo, commit, head)? == CompareStatus::Holds)
}

/// The newest commit of `git_ref`'s history that changes `path` (a file, or a directory: anything under it), as
/// `account`; `None` when none does.
pub fn last_commit_touching(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    git_ref: &str,
    path: &str,
) -> Result<Option<String>, Error> {
    let env = auth.env();
    let full = format!("repos/{repo}/commits?sha={git_ref}&path={path}&per_page=1");
    let read = exec.run(&call_with(
        &["gh", "api", &full, "--jq", ".[0].sha // \"\""],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh api {full}: {}",
            js_trim(&read.err)
        )));
    }
    let sha = js_trim(&read.out);
    if sha.is_empty() {
        return Ok(None);
    }
    if !crate::sha::is_sha40(sha) {
        return Err(Error::internal(format!(
            "gh api {full}: {sha:?} is no full sha"
        )));
    }
    Ok(Some(sha.to_owned()))
}

/// What `compare/<commit>...<head>` says: `Holds` when `head` has `commit` (`ahead` or `identical`), `Diverged`
/// otherwise (a squash or a rebase rewrote the history).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompareStatus {
    Holds,
    Diverged,
}

fn compare_status(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    commit: &str,
    head: &str,
) -> Result<CompareStatus, Error> {
    let path = format!("repos/{repo}/compare/{commit}...{head}");
    let read = exec.run(&call_with(&["gh", "api", &path, "--jq", ".status"], env));
    if read.code != 0 {
        return Err(gh_failed(&format!("gh api {path}"), &read.err));
    }
    Ok(match js_trim(&read.out) {
        "ahead" | "identical" => CompareStatus::Holds,
        _ => CompareStatus::Diverged,
    })
}

/// What GitHub answers to `gh api <path> -H "Accept: application/vnd.github.diff"`: a unified diff.
fn diff_at(exec: &dyn Exec, env: &Env, repo: &str, path: &str) -> Result<String, Error> {
    let full = format!("repos/{repo}/{path}");
    let read = exec.run(&call_with(
        &[
            "gh",
            "api",
            &full,
            "-H",
            "Accept: application/vnd.github.v3.diff",
        ],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh api {full} (diff): {}",
            js_trim(&read.err)
        )));
    }
    Ok(read.out)
}

/// The raw text of `path` at `git_ref` (a branch or a commit) of `repo` (`gh api …/contents/<path>?ref=<ref>`, raw
/// media type), with `account`'s token when one is named, else the host's active account. `None` when GitHub answers
/// that `path` does not exist there (HTTP 404).
pub fn file_at(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    path: &str,
    git_ref: &str,
) -> Result<Option<String>, Error> {
    let env = auth.env();
    let full = format!("repos/{repo}/contents/{path}?ref={git_ref}");
    let read = exec.run(&call_with(
        &[
            "gh",
            "api",
            &full,
            "-H",
            "Accept: application/vnd.github.raw",
        ],
        env,
    ));
    if read.code != 0 {
        if read.err.contains("HTTP 404") {
            return Ok(None);
        }
        return Err(Error::internal(format!(
            "gh api {full}: {}",
            js_trim(&read.err)
        )));
    }
    Ok(Some(read.out))
}

/// Whether the merged train holds the carried pull request `pr`, however its commits were rewritten on the way in:
/// the train's head has the carried head (`compare/<carried head>...<train head>` says `ahead` or `identical`), or the
/// commit the train merged as (`merge_sha`, a squash or a rebase) changes every line the pull request changes. The
/// second answer is `git cherry`'s: a squash makes GitHub's comparison `diverged`, so a bare head-sha check would call
/// every carriage left behind and request it again (the incident of train PR #322). An empty or unreadable patch is
/// never held, and a patch GitHub cannot read is an error, so a round that cannot tell settles nothing.
pub fn holds_changes(
    exec: &dyn Exec,
    repo: &str,
    pr: i64,
    carried_head: &str,
    train_head: &str,
    merge_sha: &str,
    auth: &GhAuth,
) -> Result<bool, Error> {
    let env = auth.env();
    if compare_status(exec, env, repo, carried_head, train_head)? == CompareStatus::Holds {
        return Ok(true);
    }
    let merged = diff_at(exec, env, repo, &format!("commits/{merge_sha}"))?;
    let carried = diff_at(exec, env, repo, &format!("pulls/{pr}"))?;
    Ok(super::facts::holds_patch(&merged, &carried))
}

#[derive(Deserialize)]
struct RepoView {
    allow_merge_commit: Option<bool>,
    allow_rebase_merge: Option<bool>,
    allow_squash_merge: Option<bool>,
    default_branch: String,
    full_name: String,
    id: i64,
}

/// Squash when the repo allows it, else a merge commit, else a rebase; `None` when it allows none.
fn method_of(view: &RepoView) -> Option<MergeMethod> {
    if view.allow_squash_merge == Some(true) {
        Some(MergeMethod::Squash)
    } else if view.allow_merge_commit == Some(true) {
        Some(MergeMethod::Merge)
    } else if view.allow_rebase_merge == Some(true) {
        Some(MergeMethod::Rebase)
    } else {
        None
    }
}

/// The facts of `repo` read off GitHub now as `account` (`None`: the active `gh` account): its id, canonical name,
/// default branch and merge method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFacts {
    /// GitHub's id: the repository's one identity, kept across renames and never given to another.
    pub id: i64,
    /// GitHub's `full_name`: the repository's one spelling.
    pub repo: String,
    pub default_branch: String,
    pub method: MergeMethod,
}

/// Read [`RepoFacts`] for `repo`; a refusal names the fact GitHub did not give.
pub fn read_repo(exec: &dyn Exec, repo: &str, auth: &GhAuth) -> Result<RepoFacts, Error> {
    let env = auth.env();
    let repo_read = exec.run(&call_with(&["gh", "api", &format!("repos/{repo}")], env));
    if repo_read.code != 0 {
        return Err(Error::refused(format!(
            "{repo}: its repo settings could not be read ({})",
            js_trim(&repo_read.err)
        )));
    }
    let view: RepoView = serde_json::from_str(&repo_read.out)
        .map_err(|e| Error::internal(format!("gh api repos/{repo}: malformed reply: {e}")))?;
    if view.allow_squash_merge.is_none()
        && view.allow_merge_commit.is_none()
        && view.allow_rebase_merge.is_none()
    {
        return Err(Error::refused(format!(
            "{}: {} cannot read its merge methods",
            view.full_name,
            auth.who()
        )));
    }
    let Some(method) = method_of(&view) else {
        return Err(Error::refused(format!(
            "{}: it allows no merge method",
            view.full_name
        )));
    };
    Ok(RepoFacts {
        id: view.id,
        repo: view.full_name,
        default_branch: view.default_branch,
        method,
    })
}

#[derive(Deserialize)]
struct RepoById {
    full_name: Option<String>,
    status: Option<String>,
}

/// The `owner/name` GitHub gives repository `id` now, read as `account` (`None`: the active one); `None` when GitHub
/// answers it is not found: deleted, or never visible to that account.
pub fn repo_name_of_id(exec: &dyn Exec, id: i64, auth: &GhAuth) -> Result<Option<String>, Error> {
    let env = auth.env();
    let path = format!("repositories/{id}");
    let ran = exec.run(&call_with(&["gh", "api", &path], env));
    // `gh api` prints GitHub's JSON reply on an HTTP error too: a 404 says so in its `status` field.
    let reply: RepoById = serde_json::from_str(&ran.out)
        .map_err(|_| Error::internal(format!("gh api {path}: {}", js_trim(&ran.err))))?;
    match (ran.code, reply.full_name, reply.status.as_deref()) {
        (0, Some(name), _) => Ok(Some(name)),
        (_, _, Some("404")) => Ok(None),
        _ => Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&ran.err)
        ))),
    }
}

/// A pull request as the land reads it: what the merge depends on, over REST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandView {
    pub state: PrState,
    pub number: Option<i64>,
    pub base_repo_id: Option<i64>,
    pub head_repo_id: Option<i64>,
    pub head: String,
    pub base: String,
    /// The pull request's head branch: the one branch a renumber may push to.
    pub branch: String,
    pub is_draft: bool,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN` (GitHub still computing).
    pub mergeable: String,
    /// GitHub's `mergeable_state` in capitals: `BEHIND`, `BLOCKED`, `CLEAN`, `DIRTY`, `DRAFT`, `HAS_HOOKS`, `UNKNOWN`,
    /// `UNSTABLE`.
    pub merge_state_status: String,
    pub rollup: Vec<RollupItem>,
    pub title: String,
    pub body: String,
}

/// The pull request `repo#pr` as the land reads it, as `auth`.
pub(crate) fn read_land_view(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
) -> Result<LandView, Error> {
    let now = crate::github_quota::wall_now();
    let found = super::gh_rest::pull(exec, auth, repo, pr, now)?.ok_or_else(|| {
        Error::internal(format!("{repo}#{pr}: GitHub knows no such pull request"))
    })?;
    let rollup = super::gh_rest::checks(exec, auth, repo, &found.head.sha, now)?;
    let mergeable = match found.mergeable {
        Some(true) => "MERGEABLE",
        Some(false) => "CONFLICTING",
        None => "UNKNOWN",
    };
    Ok(LandView {
        state: found.pr_state(),
        number: found.number,
        base_repo_id: found.base.repository_id(),
        head_repo_id: found.head.repository_id(),
        is_draft: found.draft,
        mergeable: mergeable.to_owned(),
        merge_state_status: found
            .mergeable_state
            .as_deref()
            .unwrap_or("unknown")
            .to_ascii_uppercase(),
        rollup,
        title: found.title,
        body: found.body.unwrap_or_default(),
        head: found.head.sha,
        base: found.base.name,
        branch: found.head.name,
    })
}

/// How many commits `base` has that `head` lacks.
pub(crate) fn behind_by(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    base: &str,
    head: &str,
) -> Result<i64, Error> {
    let path = format!("repos/{repo}/compare/{base}...{head}");
    let read = exec.run(&call_with(&["gh", "api", &path, "--jq", ".behind_by"], env));
    if read.code != 0 {
        return Err(gh_failed(&format!("gh api {path}"), &read.err));
    }
    js_trim(&read.out).parse().map_err(|_| {
        Error::internal(format!(
            "gh api {path}: behind_by is no number: {:?}",
            read.out
        ))
    })
}

/// What `base` changed since it and `head` diverged: the files it touched and its commits, oldest first, each a
/// `(sha, subject)`. GitHub lists at most 300 files and 250 commits of a comparison.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub struct BaseSide {
    pub files: Vec<String>,
    pub commits: Vec<(String, String)>,
}

/// [`BaseSide`] of `repo`'s `base` against pull request head `head` (`compare/<head>...<base>`).
pub(crate) fn base_side(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    base: &str,
    head: &str,
) -> Result<BaseSide, Error> {
    let path = format!("repos/{repo}/compare/{head}...{base}");
    let read = exec.run(&call_with(
        &[
            "gh",
            "api",
            &path,
            "--jq",
            "{files: [.files[].filename], commits: [.commits[] | [.sha, (.commit.message | split(\"\\n\")[0])]]}",
        ],
        env,
    ));
    if read.code != 0 {
        return Err(gh_failed(&format!("gh api {path}"), &read.err));
    }
    serde_json::from_str(&read.out)
        .map_err(|e| Error::internal(format!("gh api {path}: unreadable answer: {e}")))
}

/// The parents of commit `sha`, first parent first.
pub(crate) fn parents(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    sha: &str,
) -> Result<Vec<String>, Error> {
    let path = format!("repos/{repo}/commits/{sha}");
    let read = exec.run(&call_with(
        &["gh", "api", &path, "--jq", "[.parents[].sha] | join(\" \")"],
        env,
    ));
    if read.code != 0 {
        return Err(gh_failed(&format!("gh api {path}"), &read.err));
    }
    Ok(js_trim(&read.out)
        .split_whitespace()
        .map(str::to_owned)
        .collect())
}

/// What GitHub answers a rulesets read on a private repository whose plan has no rulesets (a personal account on
/// GitHub Free): no ruleset can require a check there.
const RULESETS_NOT_ON_PLAN: &str = "Upgrade to GitHub Pro or make this repository public";

/// The checks GitHub requires on a pull request into `repo`'s `base` before it merges, as a check run's `name` or a
/// commit status's `context` reads: the `required_status_checks` rules of every active ruleset on that branch, and its
/// classic branch protection's. A repository whose plan has no rulesets ([`RULESETS_NOT_ON_PLAN`]) has only the
/// classic protection's; any other failed read is the error, never taken for a base that requires nothing.
pub(crate) fn required_checks(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    base: &str,
) -> Result<Vec<String>, Error> {
    let reads = [
        (
            format!("repos/{repo}/rules/branches/{base}"),
            r#".[] | select(.type == "required_status_checks") | .parameters.required_status_checks[].context"#,
            true,
        ),
        (
            format!("repos/{repo}/branches/{base}"),
            "(.protection.required_status_checks // {}) | (.contexts // [])[], (.checks // [])[].context",
            false,
        ),
    ];
    let mut names = Vec::new();
    for (path, jq, rulesets) in &reads {
        let read = exec.run(&call_with(&["gh", "api", path, "--jq", jq], env));
        if read.code != 0 {
            if *rulesets && read.err.contains(RULESETS_NOT_ON_PLAN) {
                continue;
            }
            return Err(gh_failed(&format!("gh api {path}"), &read.err));
        }
        names.extend(
            read.out
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned),
        );
    }
    names.sort();
    names.dedup();
    Ok(names)
}

/// How many of a base branch's last commits [`base_ci_evidence`] reads for a check run or a commit status.
pub const NO_CI_HISTORY: u32 = 10;

/// The CI configurations [`base_ci_evidence`] looks for at the root of a base branch: GitHub Actions' workflows and
/// Woodpecker's pipelines (Les Sherpas' two CI systems), as `(alias, path)`.
const CI_PATHS: [(&str, &str); 4] = [
    ("actions", ".github/workflows"),
    ("woodpecker", ".woodpecker"),
    ("woodpeckerYml", ".woodpecker.yml"),
    ("woodpeckerYaml", ".woodpecker.yaml"),
];

/// Why `repo`'s `base` runs CI, read off GitHub now in one GraphQL read: a CI configuration on it ([`CI_PATHS`]), or a
/// check run or commit status on one of its last [`NO_CI_HISTORY`] commits. `None` when it shows neither: the
/// repository runs no CI on that branch, so a head no check ran on is not a head whose checks never started. The
/// checks the base requires are the caller's to read ([`required_checks`]).
pub(crate) fn base_ci_evidence(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    base: &str,
) -> Result<Option<String>, Error> {
    let Some((owner, name)) = repo.split_once('/') else {
        return Err(Error::internal(format!("{repo} is no owner/name")));
    };
    // `object(expression:)` answers null for a missing path, where `Commit.file` fails the whole read. The base travels
    // only in variables (`$<alias>` is `<base>:<path>`), never spliced into the query.
    let (mut params, mut objects) = (String::new(), String::new());
    for (alias, _) in CI_PATHS {
        use std::fmt::Write as _;
        let _ = write!(params, ", ${alias}: String!");
        let _ = write!(objects, "{alias}: object(expression: ${alias}) {{ oid }} ");
    }
    let query = format!(
        "query($owner: String!, $name: String!, $ref: String!, $n: Int!{params}) {{ repository(owner: $owner, name: \
         $name) {{ {objects}ref(qualifiedName: $ref) {{ target {{ ... on Commit {{ history(first: $n) {{ nodes {{ oid \
         statusCheckRollup {{ state }} }} }} }} }} }} }} }}"
    );
    let mut fields: Vec<String> = vec![
        format!("query={query}"),
        format!("owner={owner}"),
        format!("name={name}"),
        format!("ref=refs/heads/{base}"),
    ];
    fields.extend(
        CI_PATHS
            .iter()
            .map(|(alias, path)| format!("{alias}={base}:{path}")),
    );
    let history = format!("n={NO_CI_HISTORY}");
    let mut call = vec!["gh", "api", "graphql"];
    for field in &fields {
        call.extend(["-f", field.as_str()]);
    }
    call.extend(["-F", history.as_str()]);
    let read = exec.run(&call_with(&call, env));
    if read.code != 0 {
        return Err(gh_failed(
            &format!("gh api graphql (CI of {repo}@{base})"),
            &read.err,
        ));
    }
    let reply: serde_json::Value = serde_json::from_str(&read.out).map_err(|e| {
        Error::internal(format!("CI of {repo}@{base}: {e}: {}", js_trim(&read.out)))
    })?;
    ci_evidence_of(&reply, repo, base)
}

/// [`base_ci_evidence`]'s reading of GitHub's `reply`.
fn ci_evidence_of(
    reply: &serde_json::Value,
    repo: &str,
    base: &str,
) -> Result<Option<String>, Error> {
    let Some(repository) = reply.pointer("/data/repository").filter(|r| !r.is_null()) else {
        return Err(Error::internal(format!(
            "CI of {repo}@{base}: GitHub returned no repository: {reply}"
        )));
    };
    if let Some((_, path)) = CI_PATHS
        .iter()
        .find(|(alias, _)| repository.get(*alias).is_some_and(|o| !o.is_null()))
    {
        return Ok(Some(format!("{base} holds `{path}`")));
    }
    let Some(commits) = repository
        .pointer("/ref/target/history/nodes")
        .and_then(serde_json::Value::as_array)
    else {
        return Err(Error::internal(format!(
            "CI of {repo}@{base}: GitHub shows no history of {base}: {reply}"
        )));
    };
    Ok(commits
        .iter()
        .find(|c| c.get("statusCheckRollup").is_some_and(|r| !r.is_null()))
        .map(|c| {
            let oid = c
                .get("oid")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            format!("checks ran on {base}'s commit {}", crate::sha::short(oid))
        }))
}

/// What GitHub answered an update-branch or a merge the land asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    /// Done: for a merge, the commit it made.
    Done(String),
    /// The branch conflicts with its base.
    Conflict(String),
    /// Refused for another reason, in GitHub's words.
    Refused(String),
}

fn refused_text(err: &str) -> String {
    let text = js_trim(err);
    if text.is_empty() {
        "no reason given".to_owned()
    } else {
        text.to_owned()
    }
}

/// `PUT /repos/<repo>/pulls/<pr>/update-branch`, pinned to `head`: GitHub merges the base into the branch.
pub(crate) fn update_branch(exec: &dyn Exec, env: &Env, repo: &str, pr: i64, head: &str) -> Asked {
    let path = format!("repos/{repo}/pulls/{pr}/update-branch");
    let expected = format!("expected_head_sha={head}");
    let ran = exec.run(&call_with(
        &[
            "gh",
            "api",
            "--include",
            "-X",
            "PUT",
            &path,
            "-f",
            &expected,
        ],
        env,
    ));
    match written(&ran, http_reply(&ran.out).as_ref()) {
        Ok(_) => Asked::Done(String::new()),
        Err(not) => not,
    }
}

/// A `gh api --include` reply as gh prints it on stdout: the status line (`HTTP/2.0 405 Method Not Allowed`), each
/// header ending `\r\n`, an empty `\r\n` line, then the body. gh prints the status line and headers before it reads
/// the body, so they survive a body gh cannot parse.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HttpReply<'a> {
    pub status: u16,
    pub reason: &'a str,
    /// The header lines, each `Name: value`, `\r\n` between them.
    pub headers: &'a str,
    pub body: &'a str,
}

impl HttpReply<'_> {
    /// The value of header `name`, in any case, trimmed.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.split("\r\n").find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

/// `out` read as a [`HttpReply`]; `None` when gh printed no status line (it never reached GitHub).
pub(crate) fn http_reply(out: &str) -> Option<HttpReply<'_>> {
    let (status_line, rest) = out.split_once('\n')?;
    let mut words = status_line.trim_end().splitn(3, ' ');
    if !words.next()?.starts_with("HTTP/") {
        return None;
    }
    let status = words.next()?.parse().ok()?;
    let reason = words.next().unwrap_or_default();
    let (headers, body) = match rest.strip_prefix("\r\n") {
        Some(body) => ("", body),
        None => rest.split_once("\r\n\r\n")?,
    };
    Some(HttpReply {
        status,
        reason,
        headers,
        body,
    })
}

/// What a `gh api --include` write answered: the body of a 2xx reply, else why it was not done. GitHub's own words
/// when gh read them (gh then names the status, `… (HTTP 405)`); else the status and body gh could not read: for a
/// JSON-typed error reply whose body is empty or no JSON, gh's only words are its parser's (`unexpected end of JSON
/// input`), which name neither.
fn written<'a>(ran: &Ran, reply: Option<&HttpReply<'a>>) -> Result<&'a str, Asked> {
    match reply {
        Some(reply) if ran.code == 0 && (200..300).contains(&reply.status) => Ok(reply.body),
        Some(reply) if !js_trim(&ran.err).contains(&format!("HTTP {}", reply.status)) => {
            Err(Asked::Refused(unread_refusal(reply, &ran.err)))
        }
        _ => Err(not_done(&ran.err)),
    }
}

/// The refusal of a reply whose words gh did not read: its status, its body clipped, and what gh said.
fn unread_refusal(reply: &HttpReply<'_>, err: &str) -> String {
    let body = js_trim(reply.body);
    let body = if body.is_empty() {
        "an empty body".to_owned()
    } else {
        format!("the body {:?}", crate::clip::clip_chars(body, 300))
    };
    let status = format!("HTTP {} {}", reply.status, reply.reason);
    let gh_said = js_trim(err);
    if gh_said.is_empty() {
        format!("{} with {body}", status.trim_end())
    } else {
        format!("{} with {body} (gh: {gh_said})", status.trim_end())
    }
}

/// A refused update-branch or merge: a conflict when GitHub's words say so.
fn not_done(err: &str) -> Asked {
    let why = refused_text(err);
    if why.to_ascii_lowercase().contains("conflict") {
        Asked::Conflict(why)
    } else {
        Asked::Refused(why)
    }
}

#[derive(Deserialize)]
struct MergeReply {
    sha: String,
}

#[derive(Deserialize)]
struct MergeRejection<'a> {
    #[serde(borrow)]
    message: std::borrow::Cow<'a, str>,
}

/// A native merge answer and whether it proves this request did not merge.
pub(crate) struct MergeAnswer {
    pub asked: Asked,
    pub definitely_rejected: bool,
}

fn definite_merge_rejection(ran: &Ran, reply: Option<&HttpReply<'_>>) -> bool {
    // These are the merge endpoint's documented non-merge statuses. gh prints headers before the body:
    // require GitHub's request ID and a complete error response, not a proxy status or a transport diagnostic.
    ran.code == 1
        && !ran.timed_out
        && !ran.aborted
        && !ran.output_exceeded
        && reply.is_some_and(|reply| {
            matches!(reply.status, 403 | 404 | 405 | 409 | 422)
                && reply
                    .header("x-github-request-id")
                    .is_some_and(|id| !id.is_empty())
                && serde_json::from_str::<MergeRejection<'_>>(reply.body)
                    .is_ok_and(|error| !error.message.trim().is_empty())
        })
}

/// `PUT /repos/<repo>/pulls/<pr>/merge` by `method`, pinned to `head`, with `message` for a squash.
pub(crate) fn merge_pr(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    pr: i64,
    head: &str,
    method: MergeMethod,
    message: Option<&SquashMessage>,
) -> MergeAnswer {
    let path = format!("repos/{repo}/pulls/{pr}/merge");
    let mut fields = vec![
        format!("merge_method={}", method.as_str()),
        format!("sha={head}"),
    ];
    if let Some(m) = message {
        fields.push(format!("commit_title={}", m.subject));
        if !m.body.is_empty() {
            fields.push(format!("commit_message={}", m.body));
        }
    }
    let mut argv: Vec<&str> = vec!["gh", "api", "--include", "-X", "PUT", &path];
    for f in &fields {
        argv.push("-f");
        argv.push(f);
    }
    let ran = exec.run(&call_with(&argv, env));
    let reply = http_reply(&ran.out);
    let body = match written(&ran, reply.as_ref()) {
        Ok(body) => body,
        Err(asked) => {
            return MergeAnswer {
                asked,
                definitely_rejected: definite_merge_rejection(&ran, reply.as_ref()),
            };
        }
    };
    let asked = match serde_json::from_str::<MergeReply>(body) {
        Ok(reply) => Asked::Done(reply.sha),
        Err(e) => Asked::Refused(format!("merged, but its reply is malformed: {e}")),
    };
    MergeAnswer {
        asked,
        definitely_rejected: false,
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

    use std::collections::BTreeMap;

    use overlord_core::exec::{CallEnv, FakeExec, Ran};
    use overlord_db::testdb;
    use serde_json::{Value, json};

    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/facts";
    const T0: f64 = 1_800_000_000.0;

    /// What a GitHub answers to the reader's two reads.
    struct Gh {
        /// Fields laid over the repo settings reply; a `null` removes one.
        repo: Value,
        gone: bool,
    }

    impl Gh {
        fn new() -> Gh {
            Gh {
                repo: json!({}),
                gone: false,
            }
        }

        fn exec(&self) -> FakeExec {
            let pr = json!({
                "baseRefName": "main",
                "headRefName": "feat",
                "headRefOid": "h1",
                "state": "OPEN",
                "title": "feat: x",
            });
            let repo = if self.gone {
                Ran::code(1).with_err("gh: Not Found (HTTP 404)")
            } else {
                let mut view = json!({
                    "allow_merge_commit": true,
                    "allow_rebase_merge": true,
                    "allow_squash_merge": true,
                    "default_branch": "main",
                    "full_name": "Acme/New-Thing",
                    "id": 41,
                });
                if let (Some(into), Some(over)) = (view.as_object_mut(), self.repo.as_object()) {
                    for (k, v) in over {
                        into.insert(k.clone(), v.clone());
                    }
                }
                Ran::ok(view.to_string())
            };
            FakeExec::new()
                .on("auth token", Ran::ok("token\n"))
                .on("pr view", Ran::ok(pr.to_string()))
                .on("gh api", repo)
        }
    }

    fn fresh() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Q", T0, &WorkspaceFields::default()).unwrap();
        db
    }

    #[test]
    fn a_pr_reads_its_state_base_head_files_and_checks_over_rest_with_the_accounts_token() {
        use crate::merge::gh_rest::replied;
        let pull = json!({
            "number": 7, "state": "closed", "merged_at": "2026-12-18T08:00:00Z", "merge_commit_sha": "m1",
            "title": "fix(dock): one tab per item", "body": "Ticket: dock-tabs",
            "head": {"ref": "feat/x", "sha": "abc"}, "base": {"ref": "dev", "sha": "b"},
        });
        let runs = json!({"check_runs": [
            {"name": "pr / rust", "status": "completed", "conclusion": "success",
             "details_url": "https://github.com/o/r/actions/runs/9"},
            {"name": "lint", "status": "completed", "conclusion": "success",
             "details_url": "https://github.com/o/r/actions/runs/9"},
        ]});
        let rest = || {
            FakeExec::new()
                .on(
                    "pulls/7/files",
                    replied(200, r#"[{"filename":"a.ts"},{"filename":"b/c.ts"}]"#),
                )
                .on("commits/abc/check-runs", replied(200, &runs.to_string()))
                .on("commits/abc/status", replied(200, r#"{"statuses":[]}"#))
                .on("repos/o/r/pulls/7", replied(200, &pull.to_string()))
        };
        let exec = rest();
        assert_eq!(
            read_pr(
                &exec,
                "o/r",
                7,
                &GhAuth::account("octocat", "tok".to_owned())
            )
            .unwrap(),
            PrView {
                number: Some(7),
                base_repo_id: None,
                head_repo_id: None,
                state: PrState::Merged,
                title: "fix(dock): one tab per item".to_owned(),
                body: "Ticket: dock-tabs".to_owned(),
                head: "abc".to_owned(),
                base: "dev".to_owned(),
                branch: "feat/x".to_owned(),
                merge_sha: Some("m1".to_owned()),
                files: vec!["a.ts".to_owned(), "b/c.ts".to_owned()],
                mergeable: "UNKNOWN".to_owned(),
                depends: false,
                carries: Vec::new(),
                marker: Some("dock-tabs".to_owned()),
                rollup: vec![
                    RollupItem {
                        name: Some("pr / rust".to_owned()),
                        status: Some("COMPLETED".to_owned()),
                        conclusion: Some("SUCCESS".to_owned()),
                        details_url: Some("https://github.com/o/r/actions/runs/9".to_owned()),
                        ..RollupItem::default()
                    },
                    RollupItem {
                        name: Some("lint".to_owned()),
                        status: Some("COMPLETED".to_owned()),
                        conclusion: Some("SUCCESS".to_owned()),
                        details_url: Some("https://github.com/o/r/actions/runs/9".to_owned()),
                        ..RollupItem::default()
                    },
                ],
            }
        );
        let calls = exec.calls();
        assert!(
            calls.iter().all(|c| c.argv.starts_with(&[
                "gh".to_owned(),
                "api".to_owned(),
                "--include".to_owned()
            ]) && c.env
                == CallEnv::Add(BTreeMap::from([("GH_TOKEN".to_owned(), "tok".to_owned())]))),
            "REST reads, each with the account's token: {calls:?}"
        );
        // The active account: no token.
        let active = rest();
        read_pr(&active, "o/r", 7, &GhAuth::active()).unwrap();
        assert!(
            active
                .calls()
                .iter()
                .all(|c| c.env == CallEnv::Add(BTreeMap::new()))
        );
    }

    #[test]
    fn a_call_is_gated_on_every_check_but_the_ignored_ones() {
        let check = |label: &str, state: &str| RollupItem {
            context: Some(label.to_owned()),
            state: Some(state.to_owned()),
            ..RollupItem::default()
        };
        let ignored = vec!["pr / docs-*".to_owned()];
        let linux = check("pr / rust", "SUCCESS");
        let docs_red = check("PR / Docs-Preview", "FAILURE");
        let docs_pending = check("pr / docs-preview", "PENDING");
        assert_eq!(
            call_checks(&[linux.clone(), docs_red.clone(), docs_pending], &ignored),
            PrChecks::Pass,
            "the pattern ignores the docs preview alone, in any case"
        );
        assert_eq!(
            call_checks(&[linux.clone(), check("pr / web", "PENDING")], &ignored),
            PrChecks::Pending
        );
        assert_eq!(
            call_checks(&[linux.clone(), check("pr / web", "FAILURE")], &ignored),
            PrChecks::Fail
        );
        assert_eq!(
            call_checks(&[check("main / docs-preview", "FAILURE")], &ignored),
            PrChecks::Fail,
            "a check outside the pattern gates, docs in its name or not"
        );
        assert_eq!(
            call_checks(&[linux, docs_red], &[]),
            PrChecks::Fail,
            "nothing ignored: the docs preview gates again"
        );
    }

    #[test]
    fn ignored_checks_are_the_default_until_set_and_none_once_emptied() {
        let db = fresh();
        assert_eq!(
            ignored_checks(&db, KEY).unwrap(),
            Vec::<String>::new(),
            "nothing ignored by default"
        );
        crate::store::stored::store_value(&db, KEY, IGNORED_CHECKS, "CI/*/Win-*, lint", T0)
            .unwrap();
        assert_eq!(ignored_checks(&db, KEY).unwrap(), ["ci/*/win-*", "lint"]);
        crate::store::stored::store_value(&db, KEY, IGNORED_CHECKS, "", T0).unwrap();
        assert_eq!(ignored_checks(&db, KEY).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_failed_read_names_what_failed() {
        use crate::merge::gh_rest::replied;
        let gone = FakeExec::new().on("pulls/9", replied(404, r#"{"message":"Not Found"}"#));
        assert_eq!(
            read_pr(&gone, "o/r", 9, &GhAuth::active())
                .unwrap_err()
                .message(),
            "o/r#9: GitHub knows no such pull request"
        );
        let junk = FakeExec::new().on("pulls/9", replied(200, r#"{"state":"open"}"#));
        let e = read_pr(&junk, "o/r", 9, &GhAuth::active()).unwrap_err();
        assert!(
            e.message()
                .starts_with("gh api repos/o/r/pulls/9: malformed reply"),
            "{}",
            e.message()
        );
    }

    #[test]
    fn a_repo_is_read_with_its_canonical_name_default_branch_and_squash_preferred() {
        let facts = read_repo(&Gh::new().exec(), "acme/new-thing", &GhAuth::active()).unwrap();
        assert_eq!(
            facts,
            RepoFacts {
                id: 41,
                repo: "Acme/New-Thing".to_owned(),
                default_branch: "main".to_owned(),
                method: MergeMethod::Squash,
            }
        );
    }

    #[test]
    fn a_repo_is_read_with_the_auths_token_else_the_active_account() {
        let token_of = |exec: &FakeExec| {
            let calls = exec.calls();
            let CallEnv::Add(vars) = &calls.last().unwrap().env;
            vars.get("GH_TOKEN").cloned()
        };
        let active = Gh::new().exec();
        read_repo(&active, "acme/new-thing", &GhAuth::active()).unwrap();
        assert_eq!(token_of(&active), None, "the active account: no token");

        let app = Gh::new().exec();
        read_repo(
            &app,
            "acme/new-thing",
            &GhAuth::app("overlord", "ghs_1".to_owned()),
        )
        .unwrap();
        assert_eq!(token_of(&app).as_deref(), Some("ghs_1"));
    }

    #[test]
    fn a_repo_falls_back_to_a_merge_commit_then_a_rebase() {
        let mut merge = Gh::new();
        merge.repo = json!({"allow_squash_merge": false, "full_name": "acme/r"});
        assert_eq!(
            read_repo(&merge.exec(), "acme/r", &GhAuth::active())
                .unwrap()
                .method,
            MergeMethod::Merge
        );
        let mut rebase_only = Gh::new();
        rebase_only.repo = json!({
            "allow_merge_commit": false, "allow_squash_merge": false, "full_name": "acme/s",
        });
        assert_eq!(
            read_repo(&rebase_only.exec(), "acme/s", &GhAuth::active())
                .unwrap()
                .method,
            MergeMethod::Rebase
        );
    }

    #[test]
    fn a_repo_read_refuses_naming_the_fact_it_cannot_read() {
        let refusal = |gh: &Gh, repo: &str| {
            read_repo(&gh.exec(), repo, &GhAuth::active())
                .unwrap_err()
                .message()
                .to_owned()
        };
        let mut gone = Gh::new();
        gone.gone = true;
        assert!(refusal(&gone, "acme/gone").contains("its repo settings could not be read"));

        let mut blind = Gh::new();
        blind.repo = json!({
            "allow_merge_commit": null, "allow_rebase_merge": null, "allow_squash_merge": null,
        });
        assert!(refusal(&blind, "acme/m").contains("cannot read its merge methods"));

        let mut none = Gh::new();
        none.repo = json!({
            "allow_merge_commit": false, "allow_rebase_merge": false, "allow_squash_merge": false,
        });
        assert!(refusal(&none, "acme/n").contains("allows no merge method"));
    }

    /// `gh api --include` stdout as gh 2.106.0 prints it: the status line ends `\n`, each header and the blank line
    /// after them `\r\n`.
    fn included(status: &str, body: &str) -> String {
        format!(
            "HTTP/2.0 {status}\nContent-Length: {}\r\nContent-Type: application/json; charset=utf-8\r\n\r\n{body}",
            body.len()
        )
    }

    /// gh exiting 1 with this stdout and stderr.
    fn exit1(out: String, err: &str) -> Ran {
        Ran {
            code: 1,
            out,
            ..Ran::default()
        }
        .with_err(err)
    }

    fn merge(ran: Ran) -> (Asked, FakeExec) {
        let exec = FakeExec::new().on("pulls/7/merge", ran);
        let answer = merge_pr(&exec, &[], "o/r", 7, "h1", MergeMethod::Squash, None);
        (answer.asked, exec)
    }

    #[test]
    fn a_merge_refused_with_an_empty_json_body_names_githubs_status_not_ghs_parser() {
        // gh exits 1 with only its JSON parser's words when GitHub answers >= 400, JSON-typed, with an empty body.
        let (asked, _) = merge(exit1(
            included("405 Method Not Allowed", ""),
            "unexpected end of JSON input\n",
        ));
        assert_eq!(
            asked,
            Asked::Refused(
                "HTTP 405 Method Not Allowed with an empty body (gh: unexpected end of JSON input)"
                    .to_owned()
            )
        );
        let (asked, _) = merge(exit1(
            included("409 Conflict", "<html>busy</html>"),
            "invalid character '<' looking for beginning of value\n",
        ));
        assert_eq!(
            asked,
            Asked::Refused(
                "HTTP 409 Conflict with the body \"<html>busy</html>\" (gh: invalid character '<' looking for \
                 beginning of value)"
                    .to_owned()
            ),
            "a status gh could not explain is no conflict with the base"
        );
    }

    #[test]
    fn a_merge_refused_in_githubs_words_keeps_them() {
        let message = "Repository rule violations found\n\nAt least 1 approving review is required by reviewers \
                       with write access.\n\n";
        let body = json!({ "message": message, "status": "405" }).to_string();
        let (asked, _) = merge(exit1(
            included("405 Method Not Allowed", &body),
            &format!("gh: {message} (HTTP 405)\n"),
        ));
        assert_eq!(
            asked,
            Asked::Refused(format!("gh: {message} (HTTP 405)").trim().to_owned())
        );
        let body = json!({ "message": "Merge conflict" }).to_string();
        let (asked, _) = merge(exit1(
            included("409 Conflict", &body),
            "gh: Merge conflict (HTTP 409)\n",
        ));
        assert_eq!(
            asked,
            Asked::Conflict("gh: Merge conflict (HTTP 409)".to_owned())
        );
    }

    #[test]
    fn a_merge_that_never_reached_github_is_refused_in_ghs_words() {
        let (asked, _) =
            merge(Ran::code(1).with_err("dial tcp: lookup api.github.com: no such host\n"));
        assert_eq!(
            asked,
            Asked::Refused("dial tcp: lookup api.github.com: no such host".to_owned())
        );
    }

    #[test]
    fn a_merge_done_reads_its_commit_past_the_status_and_headers() {
        let body =
            json!({ "sha": "m1", "merged": true, "message": "Pull Request successfully merged" });
        let (asked, exec) = merge(Ran::ok(included("200 OK", &body.to_string())));
        assert_eq!(asked, Asked::Done("m1".to_owned()));
        assert!(
            exec.calls()[0].argv.iter().any(|a| a == "--include"),
            "without --include gh hides the status of a reply it cannot parse"
        );
    }

    fn ci_reply(objects: &[&str], commits: &Value) -> Value {
        let mut repository = json!({ "ref": { "target": { "history": { "nodes": commits } } } });
        for (alias, _) in CI_PATHS {
            repository[alias] = if objects.contains(&alias) {
                json!({ "oid": "abc" })
            } else {
                Value::Null
            };
        }
        json!({ "data": { "repository": repository } })
    }

    #[test]
    fn a_base_with_no_ci_file_and_no_check_on_its_last_commits_runs_no_ci() {
        let quiet = json!([{ "oid": "a1", "statusCheckRollup": null }, { "oid": "b2", "statusCheckRollup": null }]);
        assert_eq!(
            ci_evidence_of(&ci_reply(&[], &quiet), "o/r", "main").unwrap(),
            None
        );
    }

    #[test]
    fn a_workflow_or_a_woodpecker_pipeline_on_the_base_shows_it_runs_ci_before_any_check_ran() {
        let quiet = json!([{ "oid": "a1", "statusCheckRollup": null }]);
        assert_eq!(
            ci_evidence_of(&ci_reply(&["actions"], &quiet), "o/r", "main").unwrap(),
            Some("main holds `.github/workflows`".to_owned())
        );
        assert_eq!(
            ci_evidence_of(&ci_reply(&["woodpeckerYml"], &quiet), "o/r", "main").unwrap(),
            Some("main holds `.woodpecker.yml`".to_owned())
        );
    }

    #[test]
    fn a_check_on_one_of_the_bases_last_commits_shows_it_runs_ci_without_a_config_file() {
        let checked = json!([
            { "oid": "a1", "statusCheckRollup": null },
            { "oid": "b2c3d4e5f6a7", "statusCheckRollup": { "state": "SUCCESS" } },
        ]);
        assert_eq!(
            ci_evidence_of(&ci_reply(&[], &checked), "o/r", "main").unwrap(),
            Some("checks ran on main's commit b2c3d4e".to_owned())
        );
    }

    #[test]
    fn an_unreadable_repository_or_base_is_an_error_never_no_ci() {
        assert!(ci_evidence_of(&json!({ "data": { "repository": null } }), "o/r", "main").is_err());
        let no_ref = json!({ "data": { "repository": { "ref": null } } });
        assert!(ci_evidence_of(&no_ref, "o/r", "main").is_err());
    }

    #[test]
    fn required_checks_join_the_branchs_rulesets_and_its_classic_protection_once_each() {
        let exec = FakeExec::new()
            .on(
                "repos/o/r/rules/branches/release/1",
                Ran::ok("ci/woodpecker/pr/unit\nci/woodpecker/pr/lint\n"),
            )
            .on(
                "repos/o/r/branches/release/1",
                Ran::ok("rust\nci/woodpecker/pr/unit\n"),
            );
        assert_eq!(
            required_checks(&exec, &[], "o/r", "release/1").unwrap(),
            ["ci/woodpecker/pr/lint", "ci/woodpecker/pr/unit", "rust"]
        );
        let unread = FakeExec::new()
            .on("rules/branches/main", Ran::ok(""))
            .on("branches/main", exit1(String::new(), "HTTP 502\n"));
        assert!(
            required_checks(&unread, &[], "o/r", "main").is_err(),
            "a base whose protection was not read is never taken for one that requires nothing"
        );
        let rulesets_unread = FakeExec::new()
            .on(
                "rules/branches/main",
                exit1(String::new(), "gh: Bad credentials (HTTP 401)\n"),
            )
            .on("branches/main", Ran::ok("rust\n"));
        assert!(
            required_checks(&rulesets_unread, &[], "o/r", "main").is_err(),
            "rulesets that were not read are never taken for none"
        );
    }

    #[test]
    fn a_private_repository_whose_plan_has_no_rulesets_requires_only_its_classic_protections_checks()
     {
        // GitHub's answer on a private repository of a personal account on GitHub Free (Ephasme/iac-platform).
        let exec = FakeExec::new()
            .on(
                "rules/branches/main",
                exit1(
                    r#"{"message":"Upgrade to GitHub Pro or make this repository public to enable this feature.","status":"403"}"#
                        .to_owned(),
                    "gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)\n",
                ),
            )
            .on("branches/main", Ran::ok("rust\n"));
        assert_eq!(
            required_checks(&exec, &[], "o/r", "main").unwrap(),
            ["rust"]
        );
    }

    #[test]
    fn an_update_branch_accepted_is_done_and_one_refused_bare_names_its_status() {
        let update = |ran: Ran| {
            let exec = FakeExec::new().on("update-branch", ran);
            update_branch(&exec, &[], "o/r", 7, "h1")
        };
        let accepted = json!({ "message": "Updating pull request branch." }).to_string();
        assert_eq!(
            update(Ran::ok(included("202 Accepted", &accepted))),
            Asked::Done(String::new())
        );
        assert_eq!(
            update(exit1(
                included("502 Bad Gateway", ""),
                "unexpected end of JSON input\n"
            )),
            Asked::Refused(
                "HTTP 502 Bad Gateway with an empty body (gh: unexpected end of JSON input)"
                    .to_owned()
            )
        );
    }
}
