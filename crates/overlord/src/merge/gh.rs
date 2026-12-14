//! What a merge slot reads off GitHub through `gh`: a pull request's state, base and head, the checks on its head, and
//! the repository facts it merges by (its name, default branch and merge method), read at each use and never kept. Sync over [`Exec`]; async callers wrap it once in `spawn_blocking`.

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::github::{PrChecks, PrState, RollupItem, checks_of};
use overlord_core::json::js_trim;
use overlord_db::Db;
use serde::Deserialize;

use super::facts::glob_match;
use crate::store::stored::stored_text;
use crate::store::task_links::ticket_marker;

use super::policy::MergeMethod;

/// A pull request as `gh pr view` reports it: its state, title, body, base and head and head branch, its merge commit
/// once merged, the files it changes, and the checks on its head that gate a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrView {
    pub state: PrState,
    /// Its title: the squash merge's subject (`overlord_core::conventional`).
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
    pub branch: String,
    pub merge_sha: Option<String>,
    pub files: Vec<String>,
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

/// The `gh` environment one call needs: `account`'s token, never the host's active account's; none for `None`, the
/// active account itself.
pub fn gh_env(exec: &dyn Exec, account: Option<&str>) -> Result<Vec<(String, String)>, Error> {
    let Some(account) = account else {
        return Ok(Vec::new());
    };
    let token = exec.run(&Call::new(["gh", "auth", "token", "-u", account]));
    let text = js_trim(&token.out);
    if token.code != 0 || text.is_empty() {
        return Err(Error::internal(format!(
            "gh auth token -u {account} failed: {}",
            js_trim(&token.err)
        )));
    }
    Ok(vec![("GH_TOKEN".to_owned(), text.to_owned())])
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Deserialize)]
struct FilePath {
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrJson {
    state: PrState,
    title: String,
    head_ref_oid: String,
    head_ref_name: String,
    base_ref_name: String,
    merge_commit: Option<Oid>,
    files: Option<Vec<FilePath>>,
    body: Option<String>,
    status_check_rollup: Option<Vec<RollupItem>>,
}

/// `merge.ignored-checks`: patterns of check names (a status context or a check run's name) that never gate a call,
/// comma separated, matched as [`super::facts::glob_match`] matches paths and in any case: `*` within a `/` segment.
pub const IGNORED_CHECKS: &str = "merge.ignored-checks";
/// The pull request's macOS release dry run: an informational build of the release packaging, never a gate. The
/// check run's name, spaces and all: `glob_match` matches the name as GitHub shows it.
pub const IGNORED_CHECKS_DEFAULT: &str = "pr / macos";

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

const PR_FIELDS: &str =
    "state,title,headRefOid,headRefName,baseRefName,mergeCommit,files,body,statusCheckRollup";

fn read_pr_with(exec: &dyn Exec, env: &Env, repo: &str, pr: u64) -> Result<PrView, Error> {
    let number = pr.to_string();
    let read = exec.run(&call_with(
        &[
            "gh", "pr", "view", &number, "--repo", repo, "--json", PR_FIELDS,
        ],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh pr view {repo}#{pr}: {}",
            js_trim(&read.err)
        )));
    }
    let view: PrJson = serde_json::from_str(&read.out)
        .map_err(|e| Error::internal(format!("gh pr view {repo}#{pr}: malformed reply: {e}")))?;
    let body = view.body.unwrap_or_default();
    Ok(PrView {
        rollup: view.status_check_rollup.unwrap_or_default(),
        state: view.state,
        title: view.title,
        head: view.head_ref_oid,
        base: view.base_ref_name,
        branch: view.head_ref_name,
        merge_sha: view.merge_commit.map(|m| m.oid),
        files: view
            .files
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.path)
            .collect(),
        depends: names_dependency(&body),
        carries: super::train::parse_carries(&body),
        marker: ticket_marker(&body),
        body,
    })
}

/// `gh pr view`, with `account`'s token when one is named, else the host's active account.
pub fn read_pr(
    exec: &dyn Exec,
    repo: &str,
    pr: u64,
    account: Option<&str>,
) -> Result<PrView, Error> {
    let env = gh_env(exec, account)?;
    read_pr_with(exec, &env, repo, pr)
}

/// Close `repo#pr` with `comment`, as `account` (`None`: the active one): what a carried pull request gets once its
/// train merged.
pub fn close_pr_with_comment(
    exec: &dyn Exec,
    repo: &str,
    pr: u64,
    comment: &str,
    account: Option<&str>,
) -> Result<(), Error> {
    let env = gh_env(exec, account)?;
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
        &env,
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
    account: Option<&str>,
) -> Result<bool, Error> {
    let env = gh_env(exec, account)?;
    Ok(compare_status(exec, &env, repo, commit, head)? == CompareStatus::Holds)
}

/// The newest commit of `git_ref`'s history that changes `path` (a file, or a directory: anything under it), as
/// `account`; `None` when none does.
pub fn last_commit_touching(
    exec: &dyn Exec,
    account: Option<&str>,
    repo: &str,
    git_ref: &str,
    path: &str,
) -> Result<Option<String>, Error> {
    let env = gh_env(exec, account)?;
    let full = format!("repos/{repo}/commits?sha={git_ref}&path={path}&per_page=1");
    let read = exec.run(&call_with(
        &["gh", "api", &full, "--jq", ".[0].sha // \"\""],
        &env,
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
        return Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&read.err)
        )));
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
    account: Option<&str>,
    repo: &str,
    path: &str,
    git_ref: &str,
) -> Result<Option<String>, Error> {
    let env = gh_env(exec, account)?;
    let full = format!("repos/{repo}/contents/{path}?ref={git_ref}");
    let read = exec.run(&call_with(
        &[
            "gh",
            "api",
            &full,
            "-H",
            "Accept: application/vnd.github.raw",
        ],
        &env,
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
    account: Option<&str>,
) -> Result<bool, Error> {
    let env = gh_env(exec, account)?;
    if compare_status(exec, &env, repo, carried_head, train_head)? == CompareStatus::Holds {
        return Ok(true);
    }
    let merged = diff_at(exec, &env, repo, &format!("commits/{merge_sha}"))?;
    let carried = diff_at(exec, &env, repo, &format!("pulls/{pr}"))?;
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
    #[serde(default)]
    squash_merge_commit_title: Option<String>,
    #[serde(default)]
    squash_merge_commit_message: Option<String>,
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
    /// The repository's default squash commit title and message (`PR_TITLE`, `COMMIT_OR_PR_TITLE`; `PR_BODY`,
    /// `COMMIT_MESSAGES`, `BLANK`): what GitHub's merge queue squashes with, since it takes no message of its own.
    /// `None` when GitHub did not give it.
    pub squash_title: Option<String>,
    pub squash_message: Option<String>,
}

/// Read [`RepoFacts`] for `repo`; a refusal names the fact GitHub did not give.
pub fn read_repo(exec: &dyn Exec, repo: &str, account: Option<&str>) -> Result<RepoFacts, Error> {
    let env = gh_env(exec, account)?;
    let repo_read = exec.run(&call_with(&["gh", "api", &format!("repos/{repo}")], &env));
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
            account.unwrap_or("the active gh account")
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
        squash_title: view.squash_merge_commit_title,
        squash_message: view.squash_merge_commit_message,
    })
}

#[derive(Deserialize)]
struct RepoById {
    full_name: Option<String>,
    status: Option<String>,
}

/// The `owner/name` GitHub gives repository `id` now, read as `account` (`None`: the active one); `None` when GitHub
/// answers it is not found: deleted, or never visible to that account.
pub fn repo_name_of_id(
    exec: &dyn Exec,
    id: i64,
    account: Option<&str>,
) -> Result<Option<String>, Error> {
    let env = gh_env(exec, account)?;
    let path = format!("repositories/{id}");
    let ran = exec.run(&call_with(&["gh", "api", &path], &env));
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
    fn a_pr_reads_its_state_base_and_head_with_the_accounts_token() {
        let reply = json!({
            "state": "MERGED",
            "title": "fix(dock): one tab per item",
            "headRefOid": "abc",
            "headRefName": "feat/x",
            "baseRefName": "dev",
            "mergeCommit": {"oid": "m1"},
            "files": [{"path": "a.ts"}, {"path": "b/c.ts"}],
            "body": "Ticket: dock-tabs",
            "statusCheckRollup": [
                {"name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS",
                 "detailsUrl": "https://github.com/o/r/actions/runs/9"},
                {"name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS",
                 "detailsUrl": "https://github.com/o/r/actions/runs/9"},
            ],
        });
        let exec = FakeExec::new()
            .on("auth token -u octocat", Ran::ok("  tok \n"))
            .on("pr view 7 --repo o/r", Ran::ok(reply.to_string()));
        assert_eq!(
            read_pr(&exec, "o/r", 7, Some("octocat")).unwrap(),
            PrView {
                state: PrState::Merged,
                title: "fix(dock): one tab per item".to_owned(),
                body: "Ticket: dock-tabs".to_owned(),
                head: "abc".to_owned(),
                base: "dev".to_owned(),
                branch: "feat/x".to_owned(),
                merge_sha: Some("m1".to_owned()),
                files: vec!["a.ts".to_owned(), "b/c.ts".to_owned()],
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
        let last = calls.last().unwrap();
        assert_eq!(
            last.env,
            CallEnv::Add(BTreeMap::from([("GH_TOKEN".to_owned(), "tok".to_owned())]))
        );
        // No account: the host's active one, no token asked for.
        let active = FakeExec::new().on("pr view", Ran::ok(reply.to_string()));
        read_pr(&active, "o/r", 7, None).unwrap();
        assert_eq!(active.calls().len(), 1);
    }

    #[test]
    fn a_call_is_gated_on_every_check_but_the_ignored_ones() {
        let check = |label: &str, state: &str| RollupItem {
            context: Some(label.to_owned()),
            state: Some(state.to_owned()),
            ..RollupItem::default()
        };
        let default = vec![IGNORED_CHECKS_DEFAULT.to_owned()];
        let linux = check("pr / rust", "SUCCESS");
        let mac_red = check("pr / macos", "FAILURE");
        let mac_pending = check("pr / macos", "PENDING");
        assert_eq!(
            call_checks(&[linux.clone(), mac_red.clone(), mac_pending], &default),
            PrChecks::Pass,
            "the default ignores the macOS dry run alone, in any case"
        );
        assert_eq!(
            call_checks(&[linux.clone(), check("pr / web", "PENDING")], &default),
            PrChecks::Pending
        );
        assert_eq!(
            call_checks(&[linux.clone(), check("pr / web", "FAILURE")], &default),
            PrChecks::Fail
        );
        assert_eq!(
            call_checks(&[check("main / macos", "FAILURE")], &default),
            PrChecks::Fail,
            "a check outside the pattern gates, macOS in its name or not"
        );
        assert_eq!(
            call_checks(&[linux, mac_red], &[]),
            PrChecks::Fail,
            "nothing ignored: the dry run gates again"
        );
    }

    #[test]
    fn ignored_checks_are_the_default_until_set_and_none_once_emptied() {
        let db = fresh();
        assert_eq!(ignored_checks(&db, KEY).unwrap(), [IGNORED_CHECKS_DEFAULT]);
        crate::store::stored::store_value(&db, KEY, IGNORED_CHECKS, "CI/*/Win-*, lint", T0)
            .unwrap();
        assert_eq!(ignored_checks(&db, KEY).unwrap(), ["ci/*/win-*", "lint"]);
        crate::store::stored::store_value(&db, KEY, IGNORED_CHECKS, "", T0).unwrap();
        assert_eq!(ignored_checks(&db, KEY).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_failed_read_names_what_failed() {
        let no_token = FakeExec::new().on("auth token", Ran::code(1).with_err("not logged in\n"));
        assert_eq!(
            read_pr(&no_token, "o/r", 1, Some("octocat"))
                .unwrap_err()
                .message(),
            "gh auth token -u octocat failed: not logged in"
        );
        let blank = FakeExec::new().on("auth token", Ran::ok("  \n"));
        assert!(gh_env(&blank, Some("octocat")).is_err());

        let gone = FakeExec::new().on("pr view", Ran::code(1).with_err("no such pr\n"));
        assert_eq!(
            read_pr(&gone, "o/r", 9, None).unwrap_err().message(),
            "gh pr view o/r#9: no such pr"
        );
        let junk = FakeExec::new().on("pr view", Ran::ok("{\"state\":\"OPEN\"}"));
        assert!(
            read_pr(&junk, "o/r", 9, None)
                .unwrap_err()
                .message()
                .starts_with("gh pr view o/r#9: malformed reply")
        );
    }

    #[test]
    fn a_repo_is_read_with_its_canonical_name_default_branch_and_squash_preferred() {
        let facts = read_repo(&Gh::new().exec(), "acme/new-thing", None).unwrap();
        assert_eq!(
            facts,
            RepoFacts {
                id: 41,
                repo: "Acme/New-Thing".to_owned(),
                default_branch: "main".to_owned(),
                method: MergeMethod::Squash,
                squash_title: None,
                squash_message: None,
            }
        );
    }

    #[test]
    fn a_repo_is_read_with_the_named_accounts_token_else_the_active_account() {
        let active = Gh::new().exec();
        read_repo(&active, "acme/new-thing", None).unwrap();
        assert!(
            active
                .calls()
                .iter()
                .all(|c| !c.argv.join(" ").contains("auth token")),
            "no account named: no token asked for"
        );

        let named = Gh::new().exec();
        read_repo(&named, "acme/new-thing", Some("octocat")).unwrap();
        let asked: Vec<String> = named
            .calls()
            .iter()
            .map(|c| c.argv.join(" "))
            .filter(|l| l.contains("auth token"))
            .collect();
        assert_eq!(asked, vec!["gh auth token -u octocat".to_owned()]);
    }

    #[test]
    fn a_repo_falls_back_to_a_merge_commit_then_a_rebase() {
        let mut merge = Gh::new();
        merge.repo = json!({"allow_squash_merge": false, "full_name": "acme/r"});
        assert_eq!(
            read_repo(&merge.exec(), "acme/r", None).unwrap().method,
            MergeMethod::Merge
        );
        let mut rebase_only = Gh::new();
        rebase_only.repo = json!({
            "allow_merge_commit": false, "allow_squash_merge": false, "full_name": "acme/s",
        });
        assert_eq!(
            read_repo(&rebase_only.exec(), "acme/s", None)
                .unwrap()
                .method,
            MergeMethod::Rebase
        );
    }

    #[test]
    fn a_repo_read_refuses_naming_the_fact_it_cannot_read() {
        let refusal = |gh: &Gh, repo: &str| {
            read_repo(&gh.exec(), repo, None)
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
}
