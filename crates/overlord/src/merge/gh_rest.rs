//! What overlordd reads of pull requests through GitHub's REST API (`gh api --include <path>`), which draws on the
//! `core` pool, not GraphQL's: a pull request, its files, the check runs and commit statuses on its head, a branch's
//! open or newest pull request, a repository's open pull requests and its id. GraphQL stays only where REST cannot
//! answer (a revert, a branch's history of checks).
//!
//! Every reply is kept per token and path ([`RestCache`]) and asked again with its `ETag` (`If-None-Match`): GitHub's
//! `304 Not Modified` costs no request of the hour's 5000. Only what cannot change under its key answers without asking:
//! the files of one head, for [`FILES_FRESH_SECONDS`]. A pull request, its checks and a branch's pull request are
//! always asked again: a land reads them seconds apart (`daemon::boot::PARTIAL_GAP`) and must see a push or a check
//! that just finished.
//! Every reply's `x-ratelimit-*` headers go to the token's [`crate::github_quota::QuotaBook`]; while the pool is spent
//! a read is refused at once with the reset time, and a refusal for the rate limit (HTTP 403 or 429) marks it spent
//! until GitHub's reset. A write overlord makes on a pull request forgets the replies of its repository's pull requests
//! ([`forget_pulls`]), so the next read sees it.

use std::collections::HashMap;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::{OpenPr, PrState, RollupItem};
use overlord_core::json::js_trim;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::gh::{HttpReply, PrView, call_with, http_reply, names_dependency};
use crate::github_app::daemon::{GhAuth, GhLedger};
use crate::github_quota::{Pool, SECONDARY_WAIT_SECONDS, refusal, token_key};
use crate::locks::lock;
use crate::store::task_links::ticket_marker;

/// How long the files of one head answer without asking: they change with the head, which is in their key.
pub const FILES_FRESH_SECONDS: f64 = 3600.0;
/// The replies kept; past it, those GitHub has not vouched for within [`KEPT_UNUSED_SECONDS`] go, then the oldest.
const MAX_KEPT: usize = 1024;
/// A reply no read asked about for this long is worth no `ETag`: its token was rotated, or its pull request left.
const KEPT_UNUSED_SECONDS: f64 = 3600.0;
/// The page every list asks for: GitHub's largest, and what the GraphQL reads it replaces asked.
pub const PAGE: usize = 100;

/// One kept reply, with the pagination metadata an HTTP 304 may omit.
#[derive(Debug, Clone)]
struct Kept {
    etag: Option<String>,
    body: String,
    has_next_page: bool,
    at: f64,
}

/// The REST replies kept, by token key and cache key.
#[derive(Debug, Default)]
pub struct RestCache {
    kept: Mutex<HashMap<(String, String), Kept>>,
}

impl RestCache {
    fn get(&self, token: &str, key: &str) -> Option<Kept> {
        lock(&self.kept)
            .get(&(token.to_owned(), key.to_owned()))
            .cloned()
    }

    fn put(&self, token: &str, key: &str, kept: Kept) {
        let mut all = lock(&self.kept);
        if all.len() >= MAX_KEPT {
            let now = kept.at;
            all.retain(|_, k| now - k.at < KEPT_UNUSED_SECONDS);
        }
        if all.len() >= MAX_KEPT {
            let oldest = all
                .iter()
                .min_by(|a, b| a.1.at.total_cmp(&b.1.at))
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                all.remove(&oldest);
            }
        }
        all.insert((token.to_owned(), key.to_owned()), kept);
    }

    fn forget_where(&self, gone: impl Fn(&str) -> bool) {
        lock(&self.kept).retain(|(_, key), _| !gone(key));
    }
}

/// Forget every reply `ledger` keeps about `repo`'s pull requests, for every token: what a write on one of them
/// changed.
pub fn forget_pulls(ledger: &GhLedger, repo: &str) {
    let prefix = format!("repos/{}/pulls", repo.to_ascii_lowercase());
    ledger
        .rest
        .forget_where(|key| key.to_ascii_lowercase().starts_with(&prefix));
}

/// One GET: `path` (`repos/o/r/pulls/5`), kept under `key`, answering without asking for `fresh_for` seconds.
struct Get<'a> {
    path: &'a str,
    key: &'a str,
    fresh_for: f64,
}

impl<'a> Get<'a> {
    /// A read of what can change under its path: always asked again, with its `ETag`.
    fn of(path: &'a str) -> Get<'a> {
        Get {
            path,
            key: path,
            fresh_for: 0.0,
        }
    }
}

/// Note the pool `reply`'s rate headers speak of.
fn note_rate(auth: &GhAuth, token: &str, reply: &HttpReply<'_>) {
    let pool = reply
        .header("x-ratelimit-resource")
        .and_then(Pool::of_resource);
    let remaining = reply
        .header("x-ratelimit-remaining")
        .and_then(|r| r.parse::<i64>().ok());
    let reset = reply
        .header("x-ratelimit-reset")
        .and_then(|r| r.parse::<f64>().ok());
    if let (Some(pool), Some(remaining), Some(reset)) = (pool, remaining, reset) {
        auth.ledger()
            .quota
            .note(token, auth.who(), pool, remaining, reset);
    }
}

/// When a refused `reply` may be asked again, when it is a refusal for the rate limit: GitHub's reset once the pool is
/// spent, its `retry-after`, else [`SECONDARY_WAIT_SECONDS`] for a secondary limit's words.
fn limited_until(reply: &HttpReply<'_>, now: f64) -> Option<f64> {
    if !matches!(reply.status, 403 | 429) {
        return None;
    }
    if reply.header("x-ratelimit-remaining") == Some("0")
        && let Some(reset) = reply
            .header("x-ratelimit-reset")
            .and_then(|r| r.parse::<f64>().ok())
    {
        return Some(reset);
    }
    if let Some(after) = reply
        .header("retry-after")
        .and_then(|r| r.parse::<f64>().ok())
    {
        return Some(now + after);
    }
    let words = reply.body.to_ascii_lowercase();
    (reply.status == 429 || words.contains("rate limit")).then_some(now + SECONDARY_WAIT_SECONDS)
}

fn has_next_page(link: &str) -> bool {
    link.split(',').any(|part| {
        part.split_once('>')
            .is_some_and(|(_, attrs)| attrs.split(';').any(|attr| attr.trim() == r#"rel="next""#))
    })
}

/// The body and pagination bit of `get` as `auth` at `now`; `None` when GitHub answers 404.
fn fetch(
    exec: &dyn Exec,
    auth: &GhAuth,
    get: &Get<'_>,
    now: f64,
) -> Result<Option<(String, bool)>, Error> {
    let what = format!("gh api {}", get.path);
    let token = token_key(auth);
    let ledger = auth.ledger();
    if let Some(reset) = ledger.quota.spent_until(&token, Pool::Core, now) {
        return Err(refusal(auth.who(), Pool::Core, reset, &what));
    }
    let kept = ledger.rest.get(&token, get.key);
    if kept.as_ref().is_some_and(|k| now - k.at < get.fresh_for) {
        return Ok(kept.map(|k| (k.body, k.has_next_page)));
    }
    let if_none_match = kept
        .as_ref()
        .and_then(|k| k.etag.as_ref())
        .map(|etag| format!("If-None-Match: {etag}"));
    let mut argv = vec!["gh", "api", "--include"];
    if let Some(header) = &if_none_match {
        argv.extend(["-H", header.as_str()]);
    }
    argv.push(get.path);
    let ran = exec.run(&call_with(&argv, auth.env()));
    let Some(reply) = http_reply(&ran.out) else {
        return Err(Error::internal(format!("{what}: {}", js_trim(&ran.err))));
    };
    note_rate(auth, &token, &reply);
    match reply.status {
        200..=299 => {
            let body = reply.body.to_owned();
            let has_next_page = reply.header("link").is_some_and(has_next_page);
            ledger.rest.put(
                &token,
                get.key,
                Kept {
                    etag: reply.header("etag").map(str::to_owned),
                    body: body.clone(),
                    has_next_page,
                    at: now,
                },
            );
            Ok(Some((body, has_next_page)))
        }
        304 => {
            let Some(mut k) = kept else {
                return Err(Error::internal(format!(
                    "{what}: GitHub answered 304 to a read that sent no ETag"
                )));
            };
            if let Some(link) = reply.header("link") {
                k.has_next_page = has_next_page(link);
            }
            let found = (k.body.clone(), k.has_next_page);
            ledger.rest.put(&token, get.key, Kept { at: now, ..k });
            Ok(Some(found))
        }
        404 => Ok(None),
        _ => {
            if let Some(reset) = limited_until(&reply, now) {
                ledger.quota.note(&token, auth.who(), Pool::Core, 0, reset);
                return Err(refusal(auth.who(), Pool::Core, reset, &what));
            }
            Err(Error::internal(format!(
                "{what}: HTTP {} {}: {}",
                reply.status,
                reply.reason,
                js_trim(&ran.err)
            )))
        }
    }
}

/// [`fetch`]'s body read as `T`.
fn fetch_json<T: DeserializeOwned>(
    exec: &dyn Exec,
    auth: &GhAuth,
    get: &Get<'_>,
    now: f64,
) -> Result<Option<T>, Error> {
    fetch(exec, auth, get, now)?
        .map(|(body, _)| decode(get.path, &body))
        .transpose()
}

fn decode<T: DeserializeOwned>(path: &str, body: &str) -> Result<T, Error> {
    serde_json::from_str(body)
        .map_err(|e| Error::internal(format!("gh api {path}: malformed reply: {e}")))
}

fn not_found(path: &str) -> Error {
    Error::internal(format!("gh api {path}: GitHub found nothing (HTTP 404)"))
}

/// [`fetch_json`], a 404 being an error naming `what`.
fn fetch_found<T: DeserializeOwned>(
    exec: &dyn Exec,
    auth: &GhAuth,
    get: &Get<'_>,
    now: f64,
) -> Result<T, Error> {
    fetch_json(exec, auth, get, now)?.ok_or_else(|| not_found(get.path))
}

/// Read every numbered page before returning a rollup that callers can use for a CI verdict.
/// Only follow the Link's presence; construct the next path locally under the same API endpoint.
fn append_check_pages<T, I>(
    exec: &dyn Exec,
    auth: &GhAuth,
    path: &str,
    now: f64,
    rollup: &mut Vec<RollupItem>,
    mut items: impl FnMut(T, &str, u64) -> I,
) -> Result<(), Error>
where
    T: DeserializeOwned,
    I: IntoIterator<Item = RollupItem>,
{
    let mut next;
    let mut current = path;
    let mut page = 1u64;
    loop {
        let (body, has_next) =
            fetch(exec, auth, &Get::of(current), now)?.ok_or_else(|| not_found(current))?;
        rollup.extend(items(decode(current, &body)?, &body, page));
        if !has_next {
            return Ok(());
        }
        page += 1;
        next = format!("{path}&page={page}");
        current = &next;
    }
}

/// A branch or a pull request's end, as REST names it.
#[derive(Debug, Clone, Deserialize)]
pub struct RestRef {
    #[serde(rename = "ref")]
    pub name: String,
    pub sha: String,
}

/// A pull request as `GET repos/{repo}/pulls/{n}` gives it; a list's entries lack the counts and the mergeability.
#[derive(Debug, Clone, Deserialize)]
pub struct RestPr {
    pub number: i64,
    /// `open` or `closed`; a merged one is `closed` with `merged_at`.
    pub state: String,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub merged_at: Option<String>,
    /// GitHub's test merge while open; the merge's commit only once merged.
    #[serde(default)]
    pub merge_commit_sha: Option<String>,
    pub head: RestRef,
    pub base: RestRef,
    #[serde(default)]
    pub draft: bool,
    /// `None` while GitHub still computes it.
    #[serde(default)]
    pub mergeable: Option<bool>,
    /// `behind`, `blocked`, `clean`, `dirty`, `draft`, `has_hooks`, `unknown`, `unstable`.
    #[serde(default)]
    pub mergeable_state: Option<String>,
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub additions: i64,
    #[serde(default)]
    pub deletions: i64,
    #[serde(default)]
    pub changed_files: i64,
}

impl RestPr {
    pub fn pr_state(&self) -> PrState {
        if self.merged_at.is_some() {
            PrState::Merged
        } else if self.state == "open" {
            PrState::Open
        } else {
            PrState::Closed
        }
    }

    /// The commit it merged as; none until it merged.
    pub fn merge_sha(&self) -> Option<String> {
        self.merged_at
            .as_ref()
            .and(self.merge_commit_sha.clone())
            .filter(|sha| !sha.is_empty())
    }
}

/// Pull request `repo#pr` now; `None` when GitHub knows none.
pub fn pull(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    now: f64,
) -> Result<Option<RestPr>, Error> {
    let path = format!("repos/{repo}/pulls/{pr}");
    fetch_json(exec, auth, &Get::of(&path), now)
}

#[derive(Deserialize)]
struct FileJson {
    filename: String,
}

/// The paths `repo#pr` changes at `head`, the first [`PAGE`].
pub fn files(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    head: &str,
    now: f64,
) -> Result<Vec<String>, Error> {
    let path = format!("repos/{repo}/pulls/{pr}/files?per_page={PAGE}");
    let key = format!("{path}@{head}");
    let get = Get {
        path: &path,
        key: &key,
        fresh_for: FILES_FRESH_SECONDS,
    };
    let found: Vec<FileJson> = fetch_found(exec, auth, &get, now)?;
    Ok(found.into_iter().map(|f| f.filename).collect())
}

#[derive(Deserialize)]
struct CheckRunsJson {
    check_runs: Vec<CheckRunJson>,
}

#[derive(Deserialize)]
struct CheckRunJson {
    name: String,
    status: Option<String>,
    conclusion: Option<String>,
    details_url: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
}

#[derive(Deserialize)]
struct CombinedStatusJson {
    statuses: Vec<StatusJson>,
}

#[derive(Deserialize)]
struct CombinedStatusProof<'a> {
    sha: &'a str,
    #[serde(borrow)]
    repository: StatusRepository<'a>,
}

#[derive(Deserialize)]
struct StatusRepository<'a> {
    id: i64,
    full_name: &'a str,
}

#[derive(Deserialize)]
struct StatusJson {
    context: String,
    state: Option<String>,
    target_url: Option<String>,
    created_at: Option<String>,
}

fn upper(word: Option<String>) -> Option<String> {
    word.map(|w| w.to_ascii_uppercase())
}

/// The checks on commit `sha` of `repo`, as GraphQL's `statusCheckRollup` lists them: each check run's latest attempt
/// (status and conclusion in capitals) and each status context's latest state.
pub fn checks(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    sha: &str,
    now: f64,
) -> Result<Vec<RollupItem>, Error> {
    check_rollup(exec, auth, repo, sha, now, |_, _| {})
}

/// The candidate's checks and the repository ID attested by every combined-status page.
/// Missing or inconsistent identity metadata leaves the rollup unproven, not unreadable.
///
/// # Errors
///
/// Returns an error if either endpoint cannot supply a complete, decodable rollup.
pub(crate) fn queue_checks(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    sha: &str,
    now: f64,
) -> Result<(Vec<RollupItem>, Option<i64>), Error> {
    let mut repository_id = None;
    let rollup = check_rollup(exec, auth, repo, sha, now, |body, page| {
        if page == 1 || repository_id.is_some() {
            // Decode the proof separately so absent or malformed metadata cannot hide checks.
            let observed_id = serde_json::from_str::<CombinedStatusProof<'_>>(body)
                .ok()
                .filter(|proof| {
                    proof.sha == sha
                        && proof.repository.full_name.eq_ignore_ascii_case(repo)
                        && proof.repository.id > 0
                })
                .map(|proof| proof.repository.id);
            repository_id = observed_id.filter(|id| page == 1 || repository_id == Some(*id));
        }
    })?;
    Ok((rollup, repository_id))
}

fn check_rollup(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    sha: &str,
    now: f64,
    mut observe_status: impl FnMut(&str, u64),
) -> Result<Vec<RollupItem>, Error> {
    let commit = format!("repos/{repo}/commits/{sha}");
    let mut rollup = Vec::new();
    append_check_pages(
        exec,
        auth,
        &format!("{commit}/check-runs?per_page={PAGE}"),
        now,
        &mut rollup,
        |runs: CheckRunsJson, _, _| {
            runs.check_runs.into_iter().map(|r| RollupItem {
                name: Some(r.name),
                status: upper(r.status),
                conclusion: upper(r.conclusion),
                details_url: r.details_url,
                started_at: r.started_at,
                completed_at: r.completed_at,
                ..RollupItem::default()
            })
        },
    )?;
    append_check_pages(
        exec,
        auth,
        &format!("{commit}/status?per_page={PAGE}"),
        now,
        &mut rollup,
        |statuses: CombinedStatusJson, body, page| {
            observe_status(body, page);
            statuses.statuses.into_iter().map(|s| RollupItem {
                context: Some(s.context),
                state: upper(s.state),
                target_url: s.target_url,
                started_at: s.created_at,
                ..RollupItem::default()
            })
        },
    )?;
    Ok(rollup)
}

/// `pr` as the slots pass and the tickets' reads see it: with its files and the checks on its head.
pub fn view(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    pr: RestPr,
    now: f64,
) -> Result<PrView, Error> {
    let files = files(exec, auth, repo, pr.number, &pr.head.sha, now)?;
    let rollup = checks(exec, auth, repo, &pr.head.sha, now)?;
    let body = pr.body.clone().unwrap_or_default();
    let mergeable = match pr.mergeable {
        Some(true) => "MERGEABLE",
        Some(false) => "CONFLICTING",
        None => "UNKNOWN",
    }
    .to_owned();
    Ok(PrView {
        mergeable,
        state: pr.pr_state(),
        merge_sha: pr.merge_sha(),
        title: pr.title,
        head: pr.head.sha,
        base: pr.base.name,
        branch: pr.head.name,
        files,
        depends: names_dependency(&body),
        carries: super::train::parse_carries(&body),
        marker: ticket_marker(&body),
        rollup,
        body,
    })
}

/// What a query value escapes: all but letters, digits and `-._~/:`.
const QUERY_VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b'/')
    .remove(b':');

/// The pull requests of `repo` whose head is `branch` of its owner, in `state` (`open`, `all`), the newest first.
fn on_branch(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    branch: &str,
    state: &str,
    now: f64,
) -> Result<Vec<RestPr>, Error> {
    let owner = repo.split_once('/').map_or(repo, |(owner, _)| owner);
    let head = utf8_percent_encode(&format!("{owner}:{branch}"), QUERY_VALUE).to_string();
    let path = format!(
        "repos/{repo}/pulls?head={head}&state={state}&sort=created&direction=desc&per_page=1"
    );
    fetch_found(exec, auth, &Get::of(&path), now)
}

/// The number of the open pull request whose head is `branch`; `None` while none is open.
pub fn open_on(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    branch: &str,
    now: f64,
) -> Result<Option<i64>, Error> {
    Ok(on_branch(exec, auth, repo, branch, "open", now)?
        .first()
        .map(|p| p.number))
}

/// The newest pull request whose head is `branch`, in any state; `None` while it has none.
pub fn newest_on(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    branch: &str,
    now: f64,
) -> Result<Option<RestPr>, Error> {
    Ok(on_branch(exec, auth, repo, branch, "all", now)?
        .into_iter()
        .next())
}

/// `repo`'s open pull requests, drafts included, the newest [`PAGE`] first.
pub fn open_list(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    now: f64,
) -> Result<Vec<OpenPr>, Error> {
    let path = format!("repos/{repo}/pulls?state=open&sort=created&direction=desc&per_page={PAGE}");
    let found: Vec<RestPr> = fetch_found(exec, auth, &Get::of(&path), now)?;
    Ok(found
        .into_iter()
        .map(|p| OpenPr {
            number: p.number,
            head: p.head.name,
            base: p.base.name,
            body: p.body.unwrap_or_default(),
        })
        .collect())
}

#[derive(Deserialize)]
struct RepoIdJson {
    id: i64,
}

/// GitHub's id of the repository `repo` names now; `None` when GitHub knows none.
pub fn repo_id(exec: &dyn Exec, auth: &GhAuth, repo: &str, now: f64) -> Result<Option<i64>, Error> {
    let path = format!("repos/{repo}");
    let found: Option<RepoIdJson> = fetch_json(exec, auth, &Get::of(&path), now)?;
    Ok(found.map(|r| r.id))
}

/// What `gh api --include` gives for an HTTP `status` reply with `body` and no rate headers: exit 0 for a 2xx, else 1.
#[cfg(test)]
pub(crate) fn replied(status: u16, body: &str) -> overlord_core::exec::Ran {
    overlord_core::exec::Ran {
        code: i32::from(!(200..300).contains(&status)),
        out: format!("HTTP/2.0 {status} X\r\nContent-Type: application/json\r\n\r\n{body}"),
        err: if (200..300).contains(&status) {
            String::new()
        } else {
            format!("gh: HTTP {status}")
        },
        ..overlord_core::exec::Ran::default()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use std::fmt::Write as _;

    use overlord_core::exec::{CallEnv, FakeExec, Ran};

    use super::*;

    const T0: f64 = 1_800_000_000.0;

    /// What `gh api --include` prints for a reply: the status line, the headers, an empty line, the body.
    fn printed(status: &str, headers: &[(&str, &str)], body: &str) -> String {
        let mut out = format!("HTTP/2.0 {status}\r\n");
        for (name, value) in headers {
            let _ = write!(out, "{name}: {value}\r\n");
        }
        out.push_str("\r\n");
        out.push_str(body);
        out
    }

    /// A `gh api --include` that exited 1: `err` on stderr, the reply GitHub gave on stdout.
    fn failed(err: &str, out: String) -> Ran {
        Ran {
            code: 1,
            out,
            err: err.to_owned(),
            ..Ran::default()
        }
    }

    fn ok(etag: &str, remaining: &str, body: &str) -> Ran {
        Ran::ok(printed(
            "200 OK",
            &[
                ("Etag", etag),
                ("X-Ratelimit-Remaining", remaining),
                ("X-Ratelimit-Reset", "1800003600"),
                ("X-Ratelimit-Resource", "core"),
            ],
            body,
        ))
    }

    fn pr_json(state: &str, merged: bool) -> String {
        serde_json::json!({
            "number": 7, "state": state, "title": "feat: x", "body": "Ticket: dock-tabs\nDepends on o/r#3",
            "merged_at": merged.then_some("2026-12-18T08:00:00Z"), "merge_commit_sha": "m1",
            "head": {"ref": "feat/x", "sha": "h1"}, "base": {"ref": "main", "sha": "b1"},
            "draft": false, "mergeable": true, "mergeable_state": "clean", "node_id": "PR_1",
            "additions": 3, "deletions": 1, "changed_files": 2,
        })
        .to_string()
    }

    fn if_none_match(call: &overlord_core::exec::Call) -> Option<String> {
        call.argv
            .iter()
            .find_map(|a| a.strip_prefix("If-None-Match: ").map(str::to_owned))
    }

    #[test]
    fn a_pull_request_is_read_over_rest_never_graphql() {
        let exec = FakeExec::new().on(
            "repos/o/r/pulls/7",
            ok("\"e1\"", "4999", &pr_json("closed", true)),
        );
        let auth = GhAuth::account("octocat", "tok".to_owned());
        let pr = pull(&exec, &auth, "o/r", 7, T0).unwrap().unwrap();
        assert_eq!(pr.pr_state(), PrState::Merged);
        assert_eq!(pr.merge_sha().as_deref(), Some("m1"));
        let calls = exec.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].argv,
            ["gh", "api", "--include", "repos/o/r/pulls/7"],
            "a REST read, not `gh pr view` nor `gh api graphql`"
        );
        let CallEnv::Add(vars) = &calls[0].env;
        assert_eq!(vars.get("GH_TOKEN").map(String::as_str), Some("tok"));
    }

    #[test]
    fn an_open_pull_request_has_no_merge_commit_and_a_closed_one_is_closed() {
        let open: RestPr = serde_json::from_str(&pr_json("open", false)).unwrap();
        assert_eq!((open.pr_state(), open.merge_sha()), (PrState::Open, None));
        let closed: RestPr = serde_json::from_str(&pr_json("closed", false)).unwrap();
        assert_eq!(closed.pr_state(), PrState::Closed);
    }

    #[test]
    fn a_pull_request_is_asked_again_each_time_with_its_etag() {
        let exec = FakeExec::new().on(
            "repos/o/r/pulls/7",
            ok("\"e1\"", "4999", &pr_json("open", false)),
        );
        let auth = GhAuth::active();
        pull(&exec, &auth, "o/r", 7, T0).unwrap();
        pull(&exec, &auth, "o/r", 7, T0).unwrap();
        let calls = exec.calls();
        assert_eq!(
            calls.len(),
            2,
            "a pull request is never served unasked: a push must show at once"
        );
        assert_eq!(if_none_match(&calls[0]), None);
        assert_eq!(if_none_match(&calls[1]).as_deref(), Some("\"e1\""));
    }

    #[test]
    fn a_304_serves_the_kept_reply() {
        let not_modified = failed(
            "gh: HTTP 304",
            printed("304 Not Modified", &[("Etag", "\"e1\"")], ""),
        );
        let exec = FakeExec::new().on("If-None-Match", not_modified).on(
            "repos/o/r/pulls/7",
            ok("\"e1\"", "4999", &pr_json("open", false)),
        );
        let auth = GhAuth::active();
        pull(&exec, &auth, "o/r", 7, T0).unwrap();
        let pr = pull(&exec, &auth, "o/r", 7, T0 + 60.0).unwrap().unwrap();
        assert_eq!((pr.title.as_str(), pr.head.sha.as_str()), ("feat: x", "h1"));
        assert_eq!(exec.calls().len(), 2);
    }

    #[test]
    fn a_spent_pool_refuses_until_its_reset_without_asking_then_asks_again() {
        let spent = failed(
            "gh: API rate limit exceeded (HTTP 403)",
            printed(
                "403 Forbidden",
                &[
                    ("X-Ratelimit-Remaining", "0"),
                    ("X-Ratelimit-Reset", "1800000600"),
                    ("X-Ratelimit-Resource", "core"),
                ],
                r#"{"message":"API rate limit exceeded"}"#,
            ),
        );
        let exec = FakeExec::new().on("repos/o/r/pulls/7", spent);
        let auth = GhAuth::account("octocat", "tok".to_owned());
        let e = pull(&exec, &auth, "o/r", 7, T0).unwrap_err();
        assert!(e.is_refusal());
        assert!(
            e.message()
                .contains("REST quota of gh account octocat is spent until"),
            "{}",
            e.message()
        );
        assert!(
            e.message().contains("(epoch 1800000600)"),
            "{}",
            e.message()
        );
        let again = pull(&exec, &auth, "o/r", 7, T0 + 599.0).unwrap_err();
        assert!(
            again.message().contains("(epoch 1800000600)"),
            "{}",
            again.message()
        );
        assert_eq!(exec.calls().len(), 1, "nothing is asked before the reset");
        let _ = pull(&exec, &auth, "o/r", 7, T0 + 600.0);
        assert_eq!(exec.calls().len(), 2, "the reset frees the pool");
    }

    #[test]
    fn a_secondary_limit_waits_its_retry_after() {
        let limited = failed(
            "gh: HTTP 429",
            printed(
                "429 Too Many Requests",
                &[("Retry-After", "30")],
                r#"{"message":"You have exceeded a secondary rate limit"}"#,
            ),
        );
        let exec = FakeExec::new().on("repos/o/r/pulls/7", limited);
        let auth = GhAuth::active();
        pull(&exec, &auth, "o/r", 7, T0).unwrap_err();
        assert_eq!(
            auth.ledger().quota.spent_until("active", Pool::Core, T0),
            Some(T0 + 30.0)
        );
    }

    #[test]
    fn the_rate_headers_of_every_reply_are_noted() {
        let exec = FakeExec::new().on(
            "repos/o/r/pulls/7",
            ok("\"e1\"", "1234", &pr_json("open", false)),
        );
        let auth = GhAuth::active();
        pull(&exec, &auth, "o/r", 7, T0).unwrap();
        let w = auth
            .ledger()
            .quota
            .window("active", Pool::Core, T0)
            .unwrap();
        assert_eq!((w.remaining, w.reset), (1234, 1_800_003_600.0));
    }

    #[test]
    fn an_unknown_pull_request_is_none_and_another_failure_names_the_status() {
        let missing = failed(
            "gh: Not Found (HTTP 404)",
            printed("404 Not Found", &[], r#"{"message":"Not Found"}"#),
        );
        let broken = failed(
            "gh: Server Error (HTTP 502)",
            printed("502 Bad Gateway", &[], ""),
        );
        let exec = FakeExec::new()
            .on("pulls/8", missing)
            .on("pulls/9", broken)
            .on(
                "pulls/10",
                Ran::code(1).with_err("error connecting to api.github.com"),
            );
        let auth = GhAuth::active();
        assert!(pull(&exec, &auth, "o/r", 8, T0).unwrap().is_none());
        let e = pull(&exec, &auth, "o/r", 9, T0).unwrap_err();
        assert_eq!(
            e.message(),
            "gh api repos/o/r/pulls/9: HTTP 502 Bad Gateway: gh: Server Error (HTTP 502)"
        );
        let e = pull(&exec, &auth, "o/r", 10, T0).unwrap_err();
        assert_eq!(
            e.message(),
            "gh api repos/o/r/pulls/10: error connecting to api.github.com"
        );
    }

    #[test]
    fn a_heads_checks_read_as_the_rollup_with_verdicts_in_capitals() {
        let runs = r#"{"total_count":1,"check_runs":[{"name":"pr / rust","status":"completed","conclusion":"failure",
            "details_url":"https://github.com/o/r/actions/runs/9","started_at":"2026-12-18T08:00:00Z","completed_at":"2026-12-18T08:05:00Z"}]}"#;
        let status = r#"{"state":"pending","statuses":[{"context":"ci/woodpecker/pr/test","state":"pending",
            "target_url":"https://ci/1","created_at":"2026-12-18T08:01:00Z"}]}"#;
        let exec = FakeExec::new()
            .on("commits/h1/check-runs", ok("\"r\"", "4990", runs))
            .on("commits/h1/status", ok("\"s\"", "4989", status));
        let rollup = checks(&exec, &GhAuth::active(), "o/r", "h1", T0).unwrap();
        assert_eq!(
            rollup,
            vec![
                RollupItem {
                    name: Some("pr / rust".to_owned()),
                    status: Some("COMPLETED".to_owned()),
                    conclusion: Some("FAILURE".to_owned()),
                    details_url: Some("https://github.com/o/r/actions/runs/9".to_owned()),
                    started_at: Some("2026-12-18T08:00:00Z".to_owned()),
                    completed_at: Some("2026-12-18T08:05:00Z".to_owned()),
                    ..RollupItem::default()
                },
                RollupItem {
                    context: Some("ci/woodpecker/pr/test".to_owned()),
                    state: Some("PENDING".to_owned()),
                    target_url: Some("https://ci/1".to_owned()),
                    started_at: Some("2026-12-18T08:01:00Z".to_owned()),
                    ..RollupItem::default()
                },
            ]
        );
    }

    fn candidate_status(sha: &str, repo: &str, id: i64) -> String {
        serde_json::json!({
            "sha": sha,
            "repository": {"id": id, "full_name": repo},
            "statuses": [{"context": "policy", "state": "success"}],
        })
        .to_string()
    }

    #[test]
    fn queue_checks_require_a_candidate_sha_and_repository_match() {
        for (body, expected) in [
            (candidate_status("h1", "O/R", 42), Some(42)),
            (candidate_status("h2", "o/r", 42), None),
            (candidate_status("h1", "o/other", 42), None),
            (candidate_status("h1", "o/r", 0), None),
            (
                r#"{"statuses":[{"context":"policy","state":"success"}]}"#.to_owned(),
                None,
            ),
            (
                r#"{"sha":"h1","repository":{"id":"42","full_name":"o/r"},"statuses":[{"context":"policy","state":"success"}]}"#.to_owned(),
                None,
            ),
        ] {
            let exec = FakeExec::new()
                .on(
                    "commits/h1/check-runs",
                    ok("\"r\"", "4990", r#"{"check_runs":[]}"#),
                )
                .on("commits/h1/status", ok("\"s\"", "4989", &body));
            let (rollup, id) = queue_checks(&exec, &GhAuth::active(), "o/r", "h1", T0).unwrap();
            assert_eq!(id, expected, "{body}");
            assert_eq!(rollup[0].context.as_deref(), Some("policy"));
            assert_eq!(rollup[0].state.as_deref(), Some("SUCCESS"));
            assert_eq!(exec.calls().len(), 2);
        }
    }

    #[test]
    fn queue_checks_require_every_status_page_to_attest_the_same_identity() {
        let matching = candidate_status("h1", "o/r", 42);
        let conflicting = candidate_status("h1", "o/r", 43);
        let missing = r#"{"statuses":[]}"#;
        for (first, second, expected) in [
            (matching.as_str(), matching.as_str(), Some(42)),
            (matching.as_str(), conflicting.as_str(), None),
            (matching.as_str(), missing, None),
            (missing, matching.as_str(), None),
        ] {
            let first_page = Ran::ok(printed(
                "200 OK",
                &[(
                    "Link",
                    r#"<https://api.github.com/repositories/42/commits/h1/status?per_page=100&page=2>; rel="next""#,
                )],
                first,
            ));
            let exec = FakeExec::new()
                .on(
                    "commits/h1/check-runs",
                    ok("\"r\"", "4990", r#"{"check_runs":[]}"#),
                )
                .on(
                    "commits/h1/status?per_page=100&page=2",
                    ok("\"s2\"", "4989", second),
                )
                .on("commits/h1/status", first_page);
            let (_, id) = queue_checks(&exec, &GhAuth::active(), "o/r", "h1", T0).unwrap();
            assert_eq!(id, expected, "page 1: {first}; page 2: {second}");
            assert_eq!(exec.calls().len(), 3);
        }
    }

    #[test]
    fn checks_on_later_pages_still_gate_after_a_not_modified_response() {
        use crate::merge::ci::rollup_verdict;
        use overlord_core::github::PrChecks;

        let paged =
            |etag, next, body| Ran::ok(printed("200 OK", &[("Etag", etag), ("Link", next)], body));
        let unchanged = failed("gh: HTTP 304", printed("304 Not Modified", &[], ""));
        let exec = FakeExec::new()
            .on(r#"If-None-Match: "r1""#, unchanged.clone())
            .on(r#"If-None-Match: "s1""#, unchanged)
            .on("check-runs?per_page=100&page=2", ok("\"r2\"", "4990",
                r#"{"check_runs":[{"name":"build","status":"in_progress"}]}"#))
            .on("/status?per_page=100&page=2", ok("\"s2\"", "4989",
                r#"{"statuses":[{"context":"deploy","state":"failure"}]}"#))
            .on("check-runs?", paged("\"r1\"",
                r#"<https://api.github.com/repositories/1/commits/h1/check-runs?per_page=100&page=2>; rel="next""#,
                r#"{"check_runs":[{"name":"lint","status":"completed","conclusion":"success"}]}"#))
            .on("/status?", paged("\"s1\"",
                r#"<https://api.github.com/repositories/1/commits/h1/status?per_page=100&page=2>; rel="next""#,
                r#"{"statuses":[{"context":"policy","state":"success"}]}"#));
        let auth = GhAuth::active();
        for now in [T0, T0 + 60.0] {
            let rollup = checks(&exec, &auth, "o/r", "h1", now).unwrap();
            assert_eq!(
                rollup_verdict(&rollup, &[]),
                (PrChecks::Fail, Some("deploy".to_owned()))
            );
            assert_eq!(
                rollup_verdict(&rollup, &["deploy".to_owned()]),
                (PrChecks::Pending, None)
            );
        }
    }

    #[test]
    fn a_view_carries_the_files_of_its_head_and_its_body_facts() {
        let exec = FakeExec::new()
            .on(
                "pulls/7/files",
                ok(
                    "\"f\"",
                    "4990",
                    r#"[{"filename":"a.ts"},{"filename":"b/c.ts"}]"#,
                ),
            )
            .on("check-runs", ok("\"r\"", "4990", r#"{"check_runs":[]}"#))
            .on("/status", ok("\"s\"", "4990", r#"{"statuses":[]}"#));
        let pr: RestPr = serde_json::from_str(&pr_json("open", false)).unwrap();
        let auth = GhAuth::active();
        let v = view(&exec, &auth, "o/r", pr.clone(), T0).unwrap();
        assert_eq!(v.files, ["a.ts", "b/c.ts"]);
        assert_eq!(
            (v.head.as_str(), v.base.as_str(), v.branch.as_str()),
            ("h1", "main", "feat/x")
        );
        assert_eq!(v.marker.as_deref(), Some("dock-tabs"));
        assert!(v.depends);
        view(&exec, &auth, "o/r", pr, T0 + FILES_FRESH_SECONDS - 1.0).unwrap();
        assert_eq!(
            exec.calls()
                .iter()
                .filter(|c| c.argv.join(" ").contains("/files"))
                .count(),
            1,
            "the files of one head are read once"
        );
    }

    #[test]
    fn a_branch_is_looked_up_by_owner_and_escaped_name() {
        let exec = FakeExec::new().on("pulls?head=", ok("\"l\"", "4990", "[]"));
        assert_eq!(
            open_on(&exec, &GhAuth::active(), "o/r", "feat/a b#1", T0).unwrap(),
            None
        );
        assert_eq!(
            exec.calls()[0].argv.last().unwrap(),
            "repos/o/r/pulls?head=o:feat/a%20b%231&state=open&sort=created&direction=desc&per_page=1"
        );
    }

    #[test]
    fn a_write_forgets_the_repositorys_pull_requests_only() {
        let exec = FakeExec::new()
            .on(
                "repos/o/r/pulls/7",
                ok("\"e1\"", "4999", &pr_json("open", false)),
            )
            .on("repos/o/r", ok("\"e2\"", "4999", r#"{"id":41}"#));
        let auth = GhAuth::active();
        pull(&exec, &auth, "o/r", 7, T0).unwrap();
        repo_id(&exec, &auth, "o/r", T0).unwrap();
        forget_pulls(auth.ledger(), "O/R");
        pull(&exec, &auth, "o/r", 7, T0 + 1.0).unwrap();
        repo_id(&exec, &auth, "o/r", T0 + 1.0).unwrap();
        let calls = exec.calls();
        assert_eq!(calls.len(), 4);
        assert_eq!(
            if_none_match(&calls[2]),
            None,
            "the pull request's reply was forgotten"
        );
        assert_eq!(
            if_none_match(&calls[3]).as_deref(),
            Some("\"e2\""),
            "the repository's reply was kept"
        );
    }
}
