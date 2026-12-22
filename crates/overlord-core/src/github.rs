//! GitHub as overlord reads it: which repository a remote names, the token of an account, and a
//! branch's pull request. Sync over [`Exec`]; async callers wrap it in `spawn_blocking`.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::errors::Error;
use crate::exec::{Call, Exec, Ran};
use crate::json::js_trim;

/// A GitHub repository, spelled as the remote or URL naming it spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GithubRepo {
    pub owner: String,
    pub repo: String,
}

/// The host stands alone (`github.com`, `www.github.com`), or as an ssh alias (`github.com-perso`): a host that merely
/// contains it (`notgithub.com`, `github.com.example.net`) names no GitHub repository.
static REMOTE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[@/])(?:www\.)?github\.com(?:-[A-Za-z0-9_-]+)?(?::\d+)?[:/]+([^/\s]+)/([^/\s]+?)(?:\.git)?/?$",
    )
    .ok()
});

/// The `owner/repo` a GitHub remote names: https or `ssh://`, a port included, or scp-like with a host alias
/// (`git@github.com-perso:o/r`). `None` when the URL names no GitHub repository.
pub fn repo_of(url: &str) -> Option<GithubRepo> {
    let caps = REMOTE.as_ref()?.captures(js_trim(url))?;
    let owner = caps.get(1)?.as_str();
    let repo = caps.get(2)?.as_str();
    Some(GithubRepo {
        owner: owner.to_owned(),
        repo: repo.to_owned(),
    })
}

/// `owner/repo`, the form merge slots, wait targets and `--repo` spell a repository in.
pub fn repo_name(r: &GithubRepo) -> String {
    format!("{}/{}", r.owner, r.repo)
}

/// The URL `dir`'s `origin` remote names; `None` when git cannot read one.
pub fn origin_url(exec: &dyn Exec, dir: &Path) -> Option<String> {
    let out = exec.run(&Call::new([
        "git".to_owned(),
        "-C".to_owned(),
        dir.to_string_lossy().into_owned(),
        "remote".to_owned(),
        "get-url".to_owned(),
        "origin".to_owned(),
    ]));
    (out.code == 0).then(|| js_trim(&out.out).to_owned())
}

/// The GitHub repository `dir`'s `origin` names, its case kept. `None` when git cannot read `origin` or it names no
/// GitHub repository.
pub fn origin_repo_of(exec: &dyn Exec, dir: &Path) -> Option<GithubRepo> {
    repo_of(&origin_url(exec, dir)?)
}

/// `gh auth token` for one signed-in account. Errors naming the account (and `gh`'s stderr) when it is not signed in
/// here: the read exits non-zero or prints no token.
pub fn account_token(exec: &dyn Exec, account: &str) -> Result<String, Error> {
    let ran = exec.run(&Call::new(["gh", "auth", "token", "-u", account]));
    let token = js_trim(&ran.out);
    if ran.code != 0 || token.is_empty() {
        return Err(Error::internal(format!(
            "gh auth token -u {account} failed: {}",
            js_trim(&ran.err)
        )));
    }
    Ok(token.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

impl PrState {
    pub fn as_str(self) -> &'static str {
        match self {
            PrState::Open => "OPEN",
            PrState::Merged => "MERGED",
            PrState::Closed => "CLOSED",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrChecks {
    Pass,
    Fail,
    Pending,
    None,
}

impl PrChecks {
    pub fn as_str(self) -> &'static str {
        match self {
            PrChecks::Pass => "pass",
            PrChecks::Fail => "fail",
            PrChecks::Pending => "pending",
            PrChecks::None => "none",
        }
    }
}

/// A branch's newest pull request, as `overlord table` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub number: i64,
    pub url: String,
    pub state: PrState,
    pub checks: PrChecks,
    pub merge_sha: Option<String>,
    pub head_sha: Option<String>,
}

/// One check on a pull request's head, as `gh pr view --json statusCheckRollup` lists it: a check run (`name`,
/// `status`, `conclusion`, `detailsUrl`, `startedAt`, `completedAt`) or a commit status context (`context`, `state`,
/// `targetUrl`, and `startedAt`: when the status now shown was posted, `createdAt` in GraphQL).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct RollupItem {
    pub name: Option<String>,
    pub context: Option<String>,
    pub conclusion: Option<String>,
    pub state: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "detailsUrl")]
    pub details_url: Option<String>,
    #[serde(rename = "targetUrl")]
    pub target_url: Option<String>,
    /// RFC 3339; `gh` writes an unset time as `0001-01-01T00:00:00Z`.
    #[serde(default, rename = "startedAt")]
    pub started_at: Option<String>,
    #[serde(default, rename = "completedAt")]
    pub completed_at: Option<String>,
}

impl RollupItem {
    /// What the check is called: a check run's `name`, else a status context's `context`.
    pub fn label(&self) -> &str {
        self.name
            .as_deref()
            .or(self.context.as_deref())
            .unwrap_or_default()
    }

    /// Whether this check run has finished: `COMPLETED`, or carrying a `conclusion` or a `completedAt` whatever its
    /// `status` says (GitHub was seen serving `IN_PROGRESS` with a `SUCCESS` conclusion and a completion time).
    pub fn run_finished(&self) -> bool {
        self.status.as_deref() == Some("COMPLETED")
            || self.conclusion.as_deref().is_some_and(|c| !c.is_empty())
            || epoch_seconds(self.completed_at.as_deref()).is_some()
    }
}

/// One check of a head's CI: its name (a check run reads `rust`, not `main / rust`) and the page that shows why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CiCheck {
    pub name: String,
    pub url: String,
}

impl CiCheck {
    /// `rust (https://github.com/o/r/actions/runs/7)`, or the name alone when it has no page.
    pub fn describe(&self) -> String {
        if self.url.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.url)
        }
    }
}

/// What a head's checks say, by name: the ones that failed and the ones still running. A head with neither is green,
/// or has no check at all (`total` 0).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ci {
    pub red: Vec<CiCheck>,
    pub pending: Vec<CiCheck>,
    pub total: usize,
}

impl Ci {
    pub fn is_red(&self) -> bool {
        !self.red.is_empty()
    }

    /// Nothing failed and something still runs.
    pub fn is_running(&self) -> bool {
        self.red.is_empty() && !self.pending.is_empty()
    }
}

/// The prefixes stripped from a check's display name: the CI workflow a check run's name leads with (`main / rust`
/// reads `rust`), and the Woodpecker ones a status read before the GitHub Actions migration (older pull requests
/// still show them).
const CHECK_NAME_PREFIXES: [&str; 5] = [
    "pr / ",
    "main / ",
    "release / ",
    "ci/woodpecker/pr/",
    "ci/woodpecker/push/",
];

fn check_name(item: &RollupItem) -> String {
    let name = item
        .name
        .as_deref()
        .filter(|n| !n.is_empty())
        .or(item.context.as_deref())
        .unwrap_or("unnamed check");
    display_check_name(name).to_owned()
}

/// `name`, a check run's name or a status's context, as [`CheckRead`] names it: less a [`CHECK_NAME_PREFIXES`] prefix.
pub fn display_check_name(name: &str) -> &str {
    CHECK_NAME_PREFIXES
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .unwrap_or(name)
}

/// `PrChecks`'s rule per item: a check run reads its `conclusion` once finished ([`RollupItem::run_finished`]), a
/// commit status its `state`; a missing verdict is pending. A `STALE` conclusion (GitHub's, for a run a newer one
/// supersedes) is neither failed nor passed, so it reads pending: the newer run gives the verdict, and a stale check
/// with none holds a called slot only until its call expires (`merge_slot.expires_ts`).
fn item_verdict(c: &RollupItem) -> &str {
    let verdict = match c.status.as_deref() {
        Some(status) if !status.is_empty() => {
            if c.run_finished() {
                c.conclusion.as_deref()
            } else {
                Some("PENDING")
            }
        }
        _ => c.state.as_deref(),
    };
    verdict.unwrap_or("PENDING")
}

/// A cancelled check run: a newer push superseded its run (the workflows' `concurrency` cancels it), or someone stopped
/// it. No verdict on the head, red or green.
fn is_cancelled(item: &RollupItem) -> bool {
    item_verdict(item) == "CANCELLED"
}

/// The checks of `rollup` that speak for the commit: a cancelled check run is dropped when another check of the same
/// name (its replacement run on the same commit) is not cancelled. A check whose every run was cancelled stays and reads
/// pending, running since its start, as a stale one does: the commit waits for a run that answers, and a called slot
/// only until its call expires (`merge_slot.expires_ts`).
pub fn live_items(rollup: &[RollupItem]) -> Vec<&RollupItem> {
    rollup
        .iter()
        .filter(|item| {
            !is_cancelled(item)
                || !rollup
                    .iter()
                    .any(|other| other.label() == item.label() && !is_cancelled(other))
        })
        .collect()
}

/// What one check says: failed, passed (or neutral, or skipped), or not finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Pass,
    Fail,
    Pending,
}

impl CheckState {
    pub const fn as_str(self) -> &'static str {
        match self {
            CheckState::Pass => "pass",
            CheckState::Fail => "fail",
            CheckState::Pending => "pending",
        }
    }

    pub fn parse(word: &str) -> Option<CheckState> {
        [CheckState::Pass, CheckState::Fail, CheckState::Pending]
            .into_iter()
            .find(|s| s.as_str() == word)
    }
}

/// One check of a `statusCheckRollup` and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckRead {
    pub check: CiCheck,
    pub state: CheckState,
    /// A pending check that has not started: a check run `QUEUED`, `WAITING`, `REQUESTED` or `PENDING`, a required
    /// status not yet posted (`EXPECTED`). False for every other state.
    pub queued: bool,
    /// When it started (epoch seconds): a check run's `startedAt`; a commit status's only while it is pending, since a
    /// finished status's time is when it finished. None when GitHub gave none.
    pub started: Option<f64>,
    /// When a check run completed (epoch seconds); None while it runs, and for a commit status.
    pub finished: Option<f64>,
}

/// Epoch seconds of `at`, a GitHub RFC 3339 time; None for none, an unreadable one, or `gh`'s zero time (year 1).
fn epoch_seconds(at: Option<&str>) -> Option<f64> {
    let ts: jiff::Timestamp = at?.parse().ok()?;
    let seconds = ts.as_duration().as_secs_f64();
    (seconds > 0.0).then_some(seconds)
}

/// Whether a pending `item` has not started yet.
fn is_queued(item: &RollupItem) -> bool {
    match item.status.as_deref() {
        Some(status) if !status.is_empty() => {
            matches!(status, "QUEUED" | "WAITING" | "REQUESTED" | "PENDING")
        }
        _ => item.state.as_deref() == Some("EXPECTED"),
    }
}

/// Every check of a `statusCheckRollup` that speaks for the head ([`live_items`]), by name, with what it says.
pub fn check_reads(rollup: &[RollupItem]) -> Vec<CheckRead> {
    live_items(rollup)
        .into_iter()
        .map(|item| {
            let verdict = item_verdict(item);
            let state = if FAILED.contains(&verdict) {
                CheckState::Fail
            } else if matches!(verdict, "SUCCESS" | "NEUTRAL" | "SKIPPED") {
                CheckState::Pass
            } else {
                CheckState::Pending
            };
            let check_run = item.status.as_deref().is_some_and(|s| !s.is_empty());
            let queued = state == CheckState::Pending && is_queued(item);
            CheckRead {
                queued,
                started: if queued || (!check_run && state != CheckState::Pending) {
                    None
                } else {
                    epoch_seconds(item.started_at.as_deref())
                },
                finished: if check_run && state != CheckState::Pending {
                    epoch_seconds(item.completed_at.as_deref())
                } else {
                    None
                },
                check: CiCheck {
                    name: check_name(item),
                    url: item
                        .details_url
                        .as_deref()
                        .or(item.target_url.as_deref())
                        .unwrap_or_default()
                        .to_owned(),
                },
                state,
            }
        })
        .collect()
}

/// The checks of a `statusCheckRollup`, by name.
pub fn ci_of(rollup: &[RollupItem]) -> Ci {
    let reads = check_reads(rollup);
    let mut ci = Ci {
        total: reads.len(),
        ..Ci::default()
    };
    for read in reads {
        match read.state {
            CheckState::Fail => ci.red.push(read.check),
            CheckState::Pending => ci.pending.push(read.check),
            CheckState::Pass => {}
        }
    }
    ci
}

#[derive(Deserialize)]
struct MergeCommit {
    oid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrJson {
    number: i64,
    url: String,
    state: PrState,
    merge_commit: Option<MergeCommit>,
    head_ref_oid: Option<String>,
    status_check_rollup: Option<Vec<RollupItem>>,
}

const PR_FIELDS: &str = "number,url,state,mergeCommit,statusCheckRollup,headRefOid";

const FAILED: [&str; 5] = [
    "ACTION_REQUIRED",
    "ERROR",
    "FAILURE",
    "STARTUP_FAILURE",
    "TIMED_OUT",
];

/// The checks' verdict ([`live_items`]): any failure fails, else anything unfinished (a check whose only run was
/// cancelled too) is pending, else they pass; none when empty.
pub fn checks_of(rollup: &[RollupItem]) -> PrChecks {
    if rollup.is_empty() {
        return PrChecks::None;
    }
    let verdicts: Vec<&str> = live_items(rollup).into_iter().map(item_verdict).collect();
    if verdicts.iter().any(|v| FAILED.contains(v)) {
        PrChecks::Fail
    } else if verdicts
        .iter()
        .all(|v| matches!(*v, "SUCCESS" | "NEUTRAL" | "SKIPPED"))
    {
        PrChecks::Pass
    } else {
        PrChecks::Pending
    }
}

fn pull_request_of(pr: PrJson) -> PullRequest {
    PullRequest {
        checks: checks_of(pr.status_check_rollup.as_deref().unwrap_or(&[])),
        head_sha: pr.head_ref_oid,
        merge_sha: pr.merge_commit.map(|m| m.oid),
        number: pr.number,
        state: pr.state,
        url: pr.url,
    }
}

/// The github.com accounts `gh auth status --json hosts` reports as working, each with whether it is the active one.
fn working_accounts(status: &str) -> Vec<(bool, String)> {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(status) else {
        return Vec::new();
    };
    let Some(accounts) = parsed
        .get("hosts")
        .and_then(|h| h.get("github.com"))
        .and_then(serde_json::Value::as_array)
    else {
        return Vec::new();
    };
    accounts
        .iter()
        .filter(|a| a.get("state").and_then(serde_json::Value::as_str) == Some("success"))
        .filter_map(|a| {
            let login = a.get("login").and_then(serde_json::Value::as_str)?;
            let active = a
                .get("active")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            Some((active, login.to_owned()))
        })
        .collect()
}

/// The github.com logins `gh auth status --json hosts` reports as working, the active one first.
pub fn logins(status: &str) -> Vec<String> {
    let mut ok = working_accounts(status);
    ok.sort_by_key(|(active, _)| !*active);
    ok.into_iter().map(|(_, login)| login).collect()
}

/// The working logins other than the active one: the active account was already tried without a token, and one whose
/// token is broken is not listed at all.
fn other_logins(status: &str) -> Vec<String> {
    working_accounts(status)
        .into_iter()
        .filter(|(active, _)| !active)
        .map(|(_, login)| login)
        .collect()
}

/// A `gh` read's final attempt. Try the active account first, then each other working account until one succeeds:
/// a repository one account cannot see, another may.
fn gh_read(exec: &dyn Exec, mut call: Call) -> Ran {
    let mut out = exec.run(&call);
    if out.code != 0 {
        // `auth status` exits 1 when any account's token is broken; its JSON still lists the working ones.
        let status = exec.run(&Call::new(["gh", "auth", "status", "--json", "hosts"]));
        for account in other_logins(&status.out) {
            if let Ok(token) = account_token(exec, &account) {
                call = call.env_add("GH_TOKEN", token);
                out = exec.run(&call);
                if out.code == 0 {
                    break;
                }
            }
        }
    }
    out
}

fn gh_failure_text(out: &Ran) -> &str {
    js_trim(if out.err.is_empty() {
        &out.out
    } else {
        &out.err
    })
}

fn malformed(what: &str, e: &serde_json::Error) -> Error {
    Error::internal(format!("{what}: malformed gh reply: {e}"))
}

/// The newest pull request whose head is `branch`, or `None` when there is none. Only the tests read a pull request
/// by branch: they pin the `PR_FIELDS` reply parsing [`url_pr`] shares.
#[cfg(test)]
pub fn branch_pr(
    exec: &dyn Exec,
    repo: &GithubRepo,
    branch: &str,
) -> Result<Option<PullRequest>, Error> {
    let name = repo_name(repo);
    let call = Call::new([
        "gh", "pr", "list", "--repo", &name, "--head", branch, "--state", "all", "--limit", "1",
        "--json", PR_FIELDS,
    ]);
    let out = gh_read(exec, call);
    let what = format!("gh pr list {name} {branch}");
    if out.code != 0 {
        return Err(Error::internal(format!(
            "{what}: {}",
            gh_failure_text(&out)
        )));
    }
    let prs: Vec<PrJson> = serde_json::from_str(&out.out).map_err(|e| malformed(&what, &e))?;
    Ok(prs.into_iter().next().map(pull_request_of))
}

/// One open pull request of a repository, drafts included, with what decides whose it is: its head and base branches
/// and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenPr {
    pub number: i64,
    pub head: String,
    pub base: String,
    pub body: String,
}

/// Match `gh`'s missing PR/repository diagnostics, not arbitrary resolution errors or numbers in a URL.
fn gh_pr_missing(line: &str) -> bool {
    let line = js_trim(line);
    if let Some(reason) = line.strip_prefix("GraphQL: Could not resolve to a ") {
        return ["PullRequest", "Repository"].into_iter().any(|kind| {
            reason
                .strip_prefix(kind)
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(' '))
        });
    }
    matches!(line, "gh: Not Found (HTTP 404)" | "HTTP 404") || line.starts_with("HTTP 404:")
}

fn pr_reply(out: &Ran, url: &str) -> Result<PullRequest, Error> {
    if out.code != 0 {
        let missing = out.err.lines().chain(out.out.lines()).any(gh_pr_missing);
        let message = format!("gh pr view {url}: {}", gh_failure_text(out));
        return Err(if missing {
            Error::NotFound(message)
        } else {
            Error::Internal(message)
        });
    }
    let pr: PrJson =
        serde_json::from_str(&out.out).map_err(|e| malformed(&format!("gh pr view {url}"), &e))?;
    Ok(pull_request_of(pr))
}

/// The pull request at `url`, read once with `env` on top of the runner's (a `GH_TOKEN`): no other account is tried.
pub fn url_pr_with(
    exec: &dyn Exec,
    env: &[(String, String)],
    url: &str,
) -> Result<PullRequest, Error> {
    let call = env.iter().fold(
        Call::new(["gh", "pr", "view", url, "--json", PR_FIELDS]),
        |call, (name, value)| call.env_add(name, value.clone()),
    );
    pr_reply(&exec.run(&call), url)
}

/// The pull request at `url` (`gh pr view --json PR_FIELDS`), read as the active account, then each other working
/// account. An explicit missing pull request or repository in the final attempt is [`Error::NotFound`].
pub fn url_pr(exec: &dyn Exec, url: &str) -> Result<PullRequest, Error> {
    let call = Call::new(["gh", "pr", "view", url, "--json", PR_FIELDS]);
    pr_reply(&gh_read(exec, call), url)
}
