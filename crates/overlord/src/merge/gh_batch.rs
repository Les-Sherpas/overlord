//! One GitHub read per repository per round (docs/design/2026-12-12-task-prs): every pull request the round needs, with
//! its state, head, base, body, files and the checks on its head, the open pull request of every pending link's branch,
//! the newest pull request of every branch a ticket's work is on, and the repository's open pull requests, in one `gh
//! api graphql` call as the repository's `gh` account ([`RepoAsk`]). The slots pass reads its slots and the `prs` pass
//! its tickets through it, instead of one `gh pr view` or `gh pr list` each. GitHub's `rateLimit` cost and what remains
//! come back with it, so the budget is measured, not guessed.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::{OpenPr, PrState, RollupItem};
use overlord_core::json::js_trim;
use serde::Deserialize;
use serde_json::Value;

use super::gh::{PrView, call_with, names_dependency};
use crate::github_app::daemon::GhAuth;
use crate::store::task_links::ticket_marker;

/// The open pull requests one read lists: GitHub's page size, newest first. A repository with more open than this has
/// its oldest ones unseen by a ticket's set.
pub const OPEN_LIST: usize = 100;

/// What one read asks of a repository.
#[derive(Debug, Clone, Copy, Default)]
pub struct RepoAsk<'a> {
    /// Pull requests by number.
    pub prs: &'a [i64],
    /// Branches whose open pull request is wanted (a pending link's).
    pub open_on: &'a [String],
    /// Branches whose newest pull request, in any state, is wanted (a ticket's).
    pub newest_on: &'a [String],
    /// The repository's open pull requests, the newest [`OPEN_LIST`].
    pub open_list: bool,
}

impl RepoAsk<'_> {
    fn is_empty(&self) -> bool {
        self.prs.is_empty()
            && self.open_on.is_empty()
            && self.newest_on.is_empty()
            && !self.open_list
    }
}

/// What one repository's read gave: its pull requests by number (one GitHub does not know is absent), the open pull
/// request of each `open_on` branch (`None` while none is open), the newest pull request of each `newest_on` branch
/// (`None` while it has none), the open list when asked, and GitHub's rate limit as it answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoRead {
    pub prs: BTreeMap<i64, PrView>,
    pub branches: BTreeMap<String, Option<i64>>,
    pub newest: BTreeMap<String, Option<(i64, PrView)>>,
    pub open: Option<Vec<OpenPr>>,
    /// The points this query cost and what remains of the hour's budget.
    pub cost: Option<i64>,
    pub remaining: Option<i64>,
    /// GitHub's id of the repository the name resolved to.
    pub repo_id: Option<i64>,
}

const PR_FRAGMENT: &str = "fragment F on PullRequest { number state title body headRefOid headRefName baseRefName \
mergeCommit { oid } files(first: 100) { nodes { path } } commits(last: 1) { nodes { commit { statusCheckRollup { \
contexts(first: 100) { nodes { ... on CheckRun { name status conclusion detailsUrl startedAt completedAt } \
... on StatusContext { context state targetUrl startedAt: createdAt } } } } } } } }";

/// The query for `ask`: each pull request aliased `p<number>`, each `open_on` branch `b<i>` (variable `$b<i>`), each
/// `newest_on` branch `n<i>` (variable `$n<i>`), the open list `open`.
fn query(ask: &RepoAsk<'_>) -> String {
    use std::fmt::Write as _;
    let mut vars = String::new();
    let mut fields = String::new();
    for n in ask.prs {
        let _ = write!(fields, " p{n}: pullRequest(number: {n}) {{ ...F }}");
    }
    for i in 0..ask.open_on.len() {
        let _ = write!(vars, ", $b{i}: String!");
        let _ = write!(
            fields,
            " b{i}: pullRequests(headRefName: $b{i}, states: OPEN, first: 1) {{ nodes {{ number }} }}"
        );
    }
    for i in 0..ask.newest_on.len() {
        let _ = write!(vars, ", $n{i}: String!");
        let _ = write!(
            fields,
            " n{i}: pullRequests(headRefName: $n{i}, first: 1, orderBy: {{field: CREATED_AT, direction: DESC}}) \
             {{ nodes {{ ...F }} }}"
        );
    }
    if ask.open_list {
        let _ = write!(
            fields,
            " open: pullRequests(states: OPEN, first: {OPEN_LIST}, orderBy: {{field: CREATED_AT, direction: DESC}}) \
             {{ nodes {{ number headRefName baseRefName body }} }}"
        );
    }
    // GraphQL refuses a fragment no field spreads: a read of pending branches or the open list alone has none.
    let fragment = if ask.prs.is_empty() && ask.newest_on.is_empty() {
        ""
    } else {
        PR_FRAGMENT
    };
    format!(
        "query($owner: String!, $name: String!{vars}) {{ repository(owner: $owner, name: $name) {{ databaseId{fields} }} \
         rateLimit {{ cost remaining }} }} {fragment}"
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrNode {
    number: i64,
    state: PrState,
    title: String,
    body: Option<String>,
    head_ref_oid: String,
    head_ref_name: String,
    base_ref_name: String,
    merge_commit: Option<Oid>,
    files: Option<Nodes<Path>>,
    commits: Option<Nodes<CommitNode>>,
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Deserialize)]
struct Path {
    path: String,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: CommitJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitJson {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Nodes<RollupItem>,
}

#[derive(Deserialize)]
struct Number {
    number: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenNode {
    number: i64,
    head_ref_name: String,
    base_ref_name: String,
    body: Option<String>,
}

#[derive(Deserialize)]
struct RateLimit {
    cost: Option<i64>,
    remaining: Option<i64>,
}

fn view_of(node: PrNode) -> PrView {
    let body = node.body.unwrap_or_default();
    let rollup = node
        .commits
        .and_then(|c| c.nodes.into_iter().next())
        .and_then(|c| c.commit.status_check_rollup)
        .map_or_else(Vec::new, |r| {
            r.contexts
                .nodes
                .into_iter()
                .filter(|i| i.name.is_some() || i.context.is_some())
                .collect()
        });
    PrView {
        state: node.state,
        title: node.title,
        head: node.head_ref_oid,
        base: node.base_ref_name,
        branch: node.head_ref_name,
        merge_sha: node.merge_commit.map(|m| m.oid),
        files: node
            .files
            .map_or_else(Vec::new, |f| f.nodes.into_iter().map(|p| p.path).collect()),
        depends: names_dependency(&body),
        carries: super::train::parse_carries(&body),
        marker: ticket_marker(&body),
        rollup,
        body,
    }
}

/// The read `reply` (`gh api graphql`'s output) gives for `ask`. GitHub answers a pull request it does not know with
/// `null` beside an `errors` entry: it is left out, and the rest stands.
fn parse(repo: &str, reply: &str, ask: &RepoAsk<'_>) -> Result<RepoRead, Error> {
    let malformed = |e: &dyn std::fmt::Display| {
        Error::internal(format!(
            "gh api graphql ({repo} pull requests): malformed reply: {e}"
        ))
    };
    let value: Value = serde_json::from_str(reply).map_err(|e| malformed(&e))?;
    let data = value
        .get("data")
        .filter(|d| !d.is_null())
        .ok_or_else(|| malformed(&format!("no data: {}", js_trim(reply))))?;
    let mut read = RepoRead::default();
    if let Some(rate) = data.get("rateLimit").filter(|r| !r.is_null()) {
        let rate: RateLimit = serde_json::from_value(rate.clone()).map_err(|e| malformed(&e))?;
        read.cost = rate.cost;
        read.remaining = rate.remaining;
    }
    let Some(repository) = data.get("repository").and_then(Value::as_object) else {
        return Err(Error::internal(format!(
            "{repo}: GitHub knows no such repository"
        )));
    };
    let branch_at = |alias: &str, prefix: char, branches: &[String]| {
        alias
            .strip_prefix(prefix)
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| branches.get(i))
            .cloned()
    };
    for (alias, node) in repository {
        if node.is_null() {
            continue;
        }
        if alias == "databaseId" {
            read.repo_id = node.as_i64();
        } else if alias == "open" {
            let found: Nodes<OpenNode> =
                serde_json::from_value(node.clone()).map_err(|e| malformed(&e))?;
            read.open = Some(
                found
                    .nodes
                    .into_iter()
                    .map(|n| OpenPr {
                        number: n.number,
                        head: n.head_ref_name,
                        base: n.base_ref_name,
                        body: n.body.unwrap_or_default(),
                    })
                    .collect(),
            );
        } else if alias.starts_with('p') {
            let node: PrNode = serde_json::from_value(node.clone()).map_err(|e| malformed(&e))?;
            read.prs.insert(node.number, view_of(node));
        } else if let Some(branch) = branch_at(alias, 'b', ask.open_on) {
            let found: Nodes<Number> =
                serde_json::from_value(node.clone()).map_err(|e| malformed(&e))?;
            read.branches
                .insert(branch, found.nodes.first().map(|n| n.number));
        } else if let Some(branch) = branch_at(alias, 'n', ask.newest_on) {
            let found: Nodes<PrNode> =
                serde_json::from_value(node.clone()).map_err(|e| malformed(&e))?;
            read.newest.insert(
                branch,
                found
                    .nodes
                    .into_iter()
                    .next()
                    .map(|n| (n.number, view_of(n))),
            );
        }
    }
    Ok(read)
}

/// Read what `ask` names in `repo` (`owner/name`), as `account` (`None`: the active one), in one call. Nothing asked:
/// nothing read.
pub fn read_repo_prs(
    exec: &dyn Exec,
    repo: &str,
    ask: &RepoAsk<'_>,
    auth: &GhAuth,
) -> Result<RepoRead, Error> {
    if ask.is_empty() {
        return Ok(RepoRead::default());
    }
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| Error::refused(format!("{repo}: the repository is owner/name")))?;
    let env = auth.env();
    let mut words: Vec<String> = vec![
        "gh".into(),
        "api".into(),
        "graphql".into(),
        "-f".into(),
        format!("query={}", query(ask)),
        "-f".into(),
        format!("owner={owner}"),
        "-f".into(),
        format!("name={name}"),
    ];
    for (prefix, branches) in [('b', ask.open_on), ('n', ask.newest_on)] {
        for (i, branch) in branches.iter().enumerate() {
            words.push("-f".into());
            words.push(format!("{prefix}{i}={branch}"));
        }
    }
    let argv: Vec<&str> = words.iter().map(String::as_str).collect();
    let ran = exec.run(&call_with(&argv, env));
    // GitHub answers an unknown pull request with an error beside the others' data, and `gh` then exits non-zero: the
    // data still stands.
    if ran.code != 0 && !ran.out.contains("\"data\"") {
        return Err(Error::internal(format!(
            "gh api graphql ({repo} pull requests): {}",
            js_trim(&ran.err)
        )));
    }
    parse(repo, &ran.out, ask)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use overlord_core::exec::{FakeExec, Ran};

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn reply() -> String {
        serde_json::json!({
            "data": {
                "repository": {
                    "p7": {
                        "number": 7, "state": "OPEN", "title": "fix: x", "body": "Ticket: t\nCarries #3, #4",
                        "headRefOid": SHA, "headRefName": "feat/t", "baseRefName": "main", "mergeCommit": null,
                        "files": { "nodes": [{ "path": "a.rs" }] },
                        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
                            { "name": "pr / rust", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://github.com/o/r/actions/runs/7" },
                            { "name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://github.com/o/r/actions/runs/7" },
                            {}
                        ] } } } }] }
                    },
                    "p8": null,
                    "b0": { "nodes": [{ "number": 9 }] },
                    "b1": { "nodes": [] }
                },
                "rateLimit": { "cost": 1, "remaining": 4999 }
            },
            "errors": [{ "message": "Could not resolve to a PullRequest with the number of 8." }]
        })
        .to_string()
    }

    #[test]
    fn one_call_reads_every_pull_request_and_branch_of_a_repository_with_its_checks_and_the_budget()
    {
        let exec = FakeExec::new()
            .on("gh auth token -u octocat", Ran::ok("tok\n"))
            .on(
                "gh api graphql",
                Ran {
                    code: 1,
                    out: reply(),
                    err: "GraphQL: Could not resolve".into(),
                    ..Ran::default()
                },
            );
        let branches = ["feat/u".to_owned(), "feat/v".to_owned()];
        let ask = RepoAsk {
            prs: &[7, 8],
            open_on: &branches,
            ..RepoAsk::default()
        };
        let read = read_repo_prs(
            &exec,
            "o/r",
            &ask,
            &GhAuth::account("octocat", "tok".to_owned()),
        )
        .unwrap();
        let view = &read.prs[&7];
        assert_eq!(
            (
                view.state,
                view.head.as_str(),
                view.branch.as_str(),
                view.base.as_str()
            ),
            (PrState::Open, SHA, "feat/t", "main")
        );
        assert_eq!(
            (view.marker.as_deref(), view.carries.clone()),
            (Some("t"), vec![3, 4])
        );
        assert_eq!(view.files, ["a.rs"]);
        let labels: Vec<&str> = view.rollup.iter().map(RollupItem::label).collect();
        assert_eq!(
            labels,
            ["pr / rust", "lint"],
            "an empty context node is no check"
        );
        assert!(
            !read.prs.contains_key(&8),
            "a pull request GitHub does not know is left out"
        );
        assert_eq!(read.branches["feat/u"], Some(9));
        assert_eq!(read.branches["feat/v"], None);
        assert_eq!((read.cost, read.remaining), (Some(1), Some(4999)));
        let call = exec
            .calls()
            .into_iter()
            .find(|c| c.argv.contains(&"graphql".to_owned()))
            .unwrap();
        assert!(
            call.argv.contains(&"b1=feat/v".to_owned()),
            "{:?}",
            call.argv
        );
        assert!(
            call.argv
                .iter()
                .any(|a| a.contains("p7: pullRequest(number: 7)")),
            "{:?}",
            call.argv
        );
    }

    #[test]
    fn a_failed_call_with_no_data_is_an_error_and_nothing_asked_reads_nothing() {
        let exec = FakeExec::new().on("gh api graphql", Ran::code(1).with_err("HTTP 502"));
        let prs = RepoAsk {
            prs: &[7],
            ..RepoAsk::default()
        };
        let err = read_repo_prs(&exec, "o/r", &prs, &GhAuth::active()).unwrap_err();
        assert!(err.message().contains("HTTP 502"), "{}", err.message());
        assert_eq!(
            read_repo_prs(&exec, "o/r", &RepoAsk::default(), &GhAuth::active()).unwrap(),
            RepoRead::default()
        );
        assert_eq!(exec.calls().len(), 1);
    }

    #[test]
    fn a_read_of_branches_and_the_open_list_alone_sends_no_unused_fragment() {
        let open_on = ["feat/u".to_owned()];
        for ask in [
            RepoAsk {
                open_on: &open_on,
                ..RepoAsk::default()
            },
            RepoAsk {
                open_list: true,
                ..RepoAsk::default()
            },
        ] {
            assert!(!query(&ask).contains("fragment F"), "{}", query(&ask));
        }
        let newest = RepoAsk {
            newest_on: &open_on,
            ..RepoAsk::default()
        };
        assert!(query(&newest).contains("...F") && query(&newest).contains("fragment F"));
    }

    #[test]
    fn the_newest_pull_request_of_each_branch_and_the_open_list_read_in_the_same_call() {
        let reply = serde_json::json!({
            "data": {
                "repository": {
                    "n0": { "nodes": [{
                        "number": 4, "state": "MERGED", "title": "fix: y", "body": null, "headRefOid": SHA,
                        "headRefName": "feat/s", "baseRefName": "main", "mergeCommit": { "oid": SHA },
                        "files": null, "commits": null
                    }] },
                    "n1": { "nodes": [] },
                    "open": { "nodes": [
                        { "number": 8, "headRefName": "feat/s-wrapper", "baseRefName": "main", "body": "Ticket: s" },
                        { "number": 9, "headRefName": "feat/x", "baseRefName": "feat/s-wrapper", "body": null }
                    ] }
                },
                "rateLimit": { "cost": 1, "remaining": 4990 }
            }
        })
        .to_string();
        let exec = FakeExec::new().on("gh api graphql", Ran::ok(reply));
        let newest_on = ["feat/s".to_owned(), "feat/none".to_owned()];
        let ask = RepoAsk {
            newest_on: &newest_on,
            open_list: true,
            ..RepoAsk::default()
        };
        let read = read_repo_prs(&exec, "o/r", &ask, &GhAuth::active()).unwrap();
        let (number, view) = read.newest["feat/s"].clone().unwrap();
        assert_eq!(
            (number, view.state, view.merge_sha.as_deref()),
            (4, PrState::Merged, Some(SHA))
        );
        assert_eq!(read.newest["feat/none"], None);
        assert_eq!(
            read.open.unwrap(),
            [
                OpenPr {
                    number: 8,
                    head: "feat/s-wrapper".into(),
                    base: "main".into(),
                    body: "Ticket: s".into()
                },
                OpenPr {
                    number: 9,
                    head: "feat/x".into(),
                    base: "feat/s-wrapper".into(),
                    body: String::new()
                },
            ]
        );
        let call = exec.calls().into_iter().next().unwrap();
        assert!(
            call.argv.contains(&"n1=feat/none".to_owned()),
            "{:?}",
            call.argv
        );
    }
}
