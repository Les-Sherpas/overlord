//! One `gh api graphql` call per `gh` account: the open pull requests that ask the account for a review or are assigned
//! to it, and, on the first call only, the state of every pull request or issue a legacy line links to (`resource(url:)`
//! aliases). Read-only; no per-pull-request call.

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use super::legacy::{GithubRef, seconds};
use crate::github_app::daemon::{GhAuth, account_auth};
use crate::merge::gh::call_with;

/// Pull requests read per search; one account seldom owes more.
const SEARCH_FIRST: usize = 50;

const PR_FIELDS: &str = "number title url isDraft createdAt updatedAt reviewDecision \
repository{nameWithOwner} author{login}";

/// Why a pull request waits on the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PrReason {
    /// A review is requested from the user.
    Review,
    /// The pull request is assigned to the user and someone else wrote it (their own pull requests wait on others).
    Assigned,
}

/// An open pull request waiting on the user.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct DuePr {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub draft: bool,
    /// `APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED`; null when the repository asks for none.
    #[schema(required = true)]
    pub review_decision: Option<String>,
    pub created_ts: f64,
    pub updated_ts: f64,
    /// Every reason it waits on the user, review first.
    pub reasons: Vec<PrReason>,
    /// The `gh` account it waits on.
    pub account: String,
}

/// What one account's read found.
#[derive(Debug, Default, PartialEq)]
pub struct Read {
    pub prs: Vec<DuePr>,
    pub states: Vec<(GithubRef, String)>,
}

fn search(alias: &str, filter: &str) -> String {
    format!(
        "{alias}: search(query:\"is:pr is:open archived:false {filter}\", type:ISSUE, first:{SEARCH_FIRST}){{nodes{{... on PullRequest{{{PR_FIELDS}}}}}}}"
    )
}

/// The query: the two searches, then one `l<i>` alias per linked reference. A reference's URL is rebuilt from its
/// checked parts ([`GithubRef::parse`]), so no quote reaches the query.
pub fn query(links: &[GithubRef]) -> String {
    let mut parts = vec![
        search("review", "review-requested:@me"),
        search("assigned", "assignee:@me -author:@me"),
    ];
    parts.extend(links.iter().enumerate().map(|(i, link)| {
        format!(
            "l{i}: resource(url:\"{}\"){{... on PullRequest{{state}} ... on Issue{{state}}}}",
            link.url()
        )
    }));
    format!("query{{{}}}", parts.join(" "))
}

fn epoch(text: &str) -> f64 {
    text.parse::<jiff::Timestamp>()
        .map_or(0.0, |t| seconds(t.as_second()))
}

fn pr_of(node: &Value, reason: PrReason, account: &str) -> Option<DuePr> {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    Some(DuePr {
        repo: text(node.pointer("/repository/nameWithOwner")?)?,
        number: node.get("number")?.as_u64()?,
        title: node.get("title").and_then(text).unwrap_or_default(),
        url: node.get("url").and_then(text)?,
        author: node
            .pointer("/author/login")
            .and_then(text)
            .unwrap_or_default(),
        draft: node
            .get("isDraft")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        review_decision: node.get("reviewDecision").and_then(text),
        created_ts: node
            .get("createdAt")
            .and_then(Value::as_str)
            .map_or(0.0, epoch),
        updated_ts: node
            .get("updatedAt")
            .and_then(Value::as_str)
            .map_or(0.0, epoch),
        reasons: vec![reason],
        account: account.to_owned(),
    })
}

/// The pull requests and link states of one reply's `data`; a pull request in both searches is listed once with both
/// reasons.
pub fn parse(data: &Value, links: &[GithubRef], account: &str) -> Read {
    let mut prs: Vec<DuePr> = Vec::new();
    for (alias, reason) in [
        ("review", PrReason::Review),
        ("assigned", PrReason::Assigned),
    ] {
        let nodes = data
            .pointer(&format!("/{alias}/nodes"))
            .and_then(Value::as_array);
        for pr in nodes
            .into_iter()
            .flatten()
            .filter_map(|n| pr_of(n, reason, account))
        {
            match prs.iter_mut().find(|p| p.url == pr.url) {
                Some(known) => known.reasons.push(reason),
                None => prs.push(pr),
            }
        }
    }
    let states = links
        .iter()
        .enumerate()
        .filter_map(|(i, link)| {
            let state = data.pointer(&format!("/l{i}/state"))?.as_str()?;
            Some((link.clone(), state.to_owned()))
        })
        .collect();
    Read { prs, states }
}

/// One account's read (`None`: the host's active `gh` account, named `@me`).
pub fn read(exec: &dyn Exec, account: Option<&str>, links: &[GithubRef]) -> Result<Read, Error> {
    let auth = match account {
        Some(account) => account_auth(exec, account)?,
        None => GhAuth::active(),
    };
    let query = query(links);
    let argument = format!("query={query}");
    let ran = exec.run(&call_with(
        &["gh", "api", "graphql", "-f", &argument],
        auth.env(),
    ));
    if ran.code != 0 {
        return Err(Error::internal(format!(
            "gh api graphql: {}",
            js_trim(&ran.err).chars().take(300).collect::<String>()
        )));
    }
    let value: Value = serde_json::from_str(&ran.out)
        .map_err(|e| Error::internal(format!("gh api graphql: malformed reply: {e}")))?;
    // A `resource` GitHub cannot resolve (a deleted issue) is a partial error beside good data: keep the data.
    let data = value.get("data").filter(|d| !d.is_null()).ok_or_else(|| {
        Error::internal(format!(
            "gh api graphql: {}",
            value
                .get("errors")
                .map_or_else(String::new, Value::to_string)
                .chars()
                .take(300)
                .collect::<String>()
        ))
    })?;
    Ok(parse(data, links, account.unwrap_or("@me")))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "a test names what failed by panicking"
    )]
    use overlord_core::exec::{FakeExec, Ran};
    use serde_json::json;

    use super::*;

    fn link(n: u64) -> GithubRef {
        GithubRef {
            owner: "Les-Sherpas".to_owned(),
            repo: "sherpas-api".to_owned(),
            number: n,
        }
    }

    fn node(n: u64) -> Value {
        json!({"number": n, "title": format!("PR {n}"), "url": format!("https://github.com/Les-Sherpas/sherpas-api/pull/{n}"),
            "isDraft": false, "createdAt": "2026-12-01T10:00:00Z", "updatedAt": "2026-12-09T10:00:00Z",
            "reviewDecision": "REVIEW_REQUIRED", "repository": {"nameWithOwner": "Les-Sherpas/sherpas-api"},
            "author": {"login": "anna"}})
    }

    #[test]
    fn the_query_holds_both_searches_and_one_alias_per_link() {
        let q = query(&[link(1), link(2)]);
        assert!(q.contains(
            "review: search(query:\"is:pr is:open archived:false review-requested:@me\""
        ));
        assert!(q.contains(
            "assigned: search(query:\"is:pr is:open archived:false assignee:@me -author:@me\""
        ));
        assert!(
            q.contains("l1: resource(url:\"https://github.com/Les-Sherpas/sherpas-api/issues/2\")")
        );
    }

    #[test]
    fn a_pull_request_in_both_searches_is_listed_once_with_both_reasons_and_link_states_are_kept() {
        let data = json!({
            "review": {"nodes": [node(10), node(11)]},
            "assigned": {"nodes": [node(11), {}]},
            "l0": {"state": "MERGED"},
            "l1": null
        });
        let read = parse(&data, &[link(1), link(2)], "Labiche12");
        assert_eq!(
            read.prs
                .iter()
                .map(|p| (p.number, p.reasons.clone()))
                .collect::<Vec<_>>(),
            [
                (10, vec![PrReason::Review]),
                (11, vec![PrReason::Review, PrReason::Assigned])
            ]
        );
        assert_eq!(read.states, [(link(1), "MERGED".to_owned())]);
        assert!(
            read.prs
                .iter()
                .all(|p| p.account == "Labiche12" && p.created_ts > 0.0)
        );
    }

    #[test]
    fn a_failed_call_says_why_and_a_partial_error_keeps_the_data() {
        let broken = FakeExec::new().otherwise(Ran::code(1).with_err("HTTP 502"));
        let err = read(&broken, None, &[])
            .err()
            .map_or_else(String::new, |e| e.to_string());
        assert!(err.contains("502"), "{err}");
        let partial = json!({"data": {"review": {"nodes": [node(3)]}, "assigned": {"nodes": []}, "l0": null},
            "errors": [{"message": "Could not resolve to a node"}]});
        let ok = FakeExec::new().otherwise(Ran::ok(partial.to_string()));
        let read = read(&ok, None, &[link(9)]).unwrap_or_default();
        assert_eq!((read.prs.len(), read.states.len()), (1, 0));
        assert_eq!(read.prs.first().map(|p| p.account.as_str()), Some("@me"));
    }
}
