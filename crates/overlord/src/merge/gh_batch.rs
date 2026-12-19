//! One read per repository per round (docs/design/2026-12-12-task-prs): every pull request the round needs, with its
//! state, head, base, body, files and the checks on its head, the open pull request of every pending link's branch,
//! the newest pull request of every branch a ticket's work is on, the repository's open pull requests and its id, as the
//! repository's `gh` account ([`RepoAsk`]). The slots pass reads its slots and the `prs` pass its tickets through it.
//! It reads over REST ([`super::gh_rest`]), whose `ETags` make an unchanged answer free, and never spends GraphQL's
//! points, which the sessions' own `gh` and the plugins share: the GraphQL batch it replaced cost the account about
//! 700 points an hour (traced 18/12).

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::OpenPr;

use super::gh::PrView;
use super::gh_rest;
use crate::github_app::daemon::GhAuth;
use crate::github_quota::{Pool, token_key, wall_now};

/// The open pull requests one read lists: GitHub's page size, newest first. A repository with more open than this has
/// its oldest ones unseen by a ticket's set.
pub const OPEN_LIST: usize = gh_rest::PAGE;

/// The pull requests whose files and checks one read asks for at once.
const AT_ONCE: usize = 8;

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
    /// GitHub's id of the repository the name resolves to.
    pub repo_id: bool,
}

impl RepoAsk<'_> {
    fn is_empty(&self) -> bool {
        self.prs.is_empty()
            && self.open_on.is_empty()
            && self.newest_on.is_empty()
            && !self.open_list
            && !self.repo_id
    }
}

/// What one repository's read gave: its pull requests by number (one GitHub does not know is absent), the open pull
/// request of each `open_on` branch (`None` while none is open), the newest pull request of each `newest_on` branch
/// (`None` while it has none), the open list and the repository's id when asked, and what remains of the account's
/// REST hour as GitHub last said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoRead {
    pub prs: BTreeMap<i64, PrView>,
    pub branches: BTreeMap<String, Option<i64>>,
    pub newest: BTreeMap<String, Option<(i64, PrView)>>,
    pub open: Option<Vec<OpenPr>>,
    /// The REST requests left this hour.
    pub remaining: Option<i64>,
    /// GitHub's id of the repository the name resolved to.
    pub repo_id: Option<i64>,
}

/// `numbers`' pull requests with their files and checks, [`AT_ONCE`] at a time: `None` for one GitHub does not know.
fn read_views(
    exec: &dyn Exec,
    repo: &str,
    numbers: &[i64],
    auth: &GhAuth,
    now: f64,
) -> Result<Vec<(i64, Option<PrView>)>, Error> {
    let mut out = Vec::with_capacity(numbers.len());
    for chunk in numbers.chunks(AT_ONCE) {
        let read: Vec<Result<(i64, Option<PrView>), Error>> = std::thread::scope(|scope| {
            let running: Vec<_> = chunk
                .iter()
                .map(|n| {
                    scope.spawn(move || {
                        let view = gh_rest::pull(exec, auth, repo, *n, now)?
                            .map(|pr| gh_rest::view(exec, auth, repo, pr, now))
                            .transpose()?;
                        Ok((*n, view))
                    })
                })
                .collect();
            running
                .into_iter()
                .map(|r| {
                    r.join()
                        .unwrap_or_else(|_| Err(Error::internal("a pull request read panicked")))
                })
                .collect()
        });
        for r in read {
            out.push(r?);
        }
    }
    Ok(out)
}

/// Read what `ask` names in `repo` (`owner/name`) as `auth`. Nothing asked: nothing read. Any read but the open list's
/// that fails fails the whole: the round settles that repository's slots on the clock alone.
pub fn read_repo_prs(
    exec: &dyn Exec,
    repo: &str,
    ask: &RepoAsk<'_>,
    auth: &GhAuth,
) -> Result<RepoRead, Error> {
    if ask.is_empty() {
        return Ok(RepoRead::default());
    }
    if !repo.contains('/') {
        return Err(Error::refused(format!(
            "{repo}: the repository is owner/name"
        )));
    }
    let now = wall_now();
    let mut read = RepoRead::default();
    if ask.repo_id {
        read.repo_id = gh_rest::repo_id(exec, auth, repo, now)?;
    }
    for (n, view) in read_views(exec, repo, ask.prs, auth, now)? {
        if let Some(view) = view {
            read.prs.insert(n, view);
        }
    }
    for branch in ask.open_on {
        let open = gh_rest::open_on(exec, auth, repo, branch, now)?;
        read.branches.insert(branch.clone(), open);
    }
    for branch in ask.newest_on {
        let newest = match gh_rest::newest_on(exec, auth, repo, branch, now)? {
            Some(pr) => {
                let number = pr.number;
                Some((number, gh_rest::view(exec, auth, repo, pr, now)?))
            }
            None => None,
        };
        read.newest.insert(branch.clone(), newest);
    }
    // Its list failing leaves a ticket's set unread this round (`swarm::pr_facts`), never its own pull request.
    if ask.open_list {
        read.open = match gh_rest::open_list(exec, auth, repo, now) {
            Ok(open) => Some(open),
            Err(e) => {
                tracing::info!("{repo}: its open pull requests: {}", e.message());
                None
            }
        };
    }
    read.remaining = auth
        .ledger()
        .quota
        .window(&token_key(auth), Pool::Core, now)
        .map(|w| w.remaining);
    Ok(read)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::merge::gh_rest::replied;
    use overlord_core::exec::{FakeExec, Ran};
    use overlord_core::github::{PrState, RollupItem};

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn pr7() -> String {
        serde_json::json!({
            "number": 7, "state": "open", "title": "fix: x", "body": "Ticket: t\nCarries #3, #4",
            "head": { "ref": "feat/t", "sha": SHA }, "base": { "ref": "main", "sha": "b" },
            "merged_at": null, "merge_commit_sha": "test-merge",
        })
        .to_string()
    }

    /// The files and checks rules, which must come before a pull request's own (its path is their prefix).
    fn rest() -> FakeExec {
        FakeExec::new()
            .on("pulls/7/files", replied(200, r#"[{"filename":"a.rs"}]"#))
            .on("pulls/4/files", replied(200, "[]"))
            .on(
                "check-runs",
                replied(
                    200,
                    r#"{"check_runs":[
                        {"name":"pr / rust","status":"completed","conclusion":"failure","details_url":"https://github.com/o/r/actions/runs/7"},
                        {"name":"lint","status":"completed","conclusion":"success","details_url":"https://github.com/o/r/actions/runs/7"}]}"#,
                ),
            )
            .on("/status", replied(200, r#"{"statuses":[]}"#))
    }

    #[test]
    fn every_pull_request_and_branch_of_a_repository_is_read_over_rest_with_its_checks() {
        let exec = rest()
            .on("repos/o/r/pulls/7", replied(200, &pr7()))
            .on(
                "repos/o/r/pulls/8",
                replied(404, r#"{"message":"Not Found"}"#),
            )
            .on(
                "head=o:feat/u&state=open",
                replied(
                    200,
                    &format!("[{}]", pr7().replace("\"number\":7", "\"number\":9")),
                ),
            )
            .on("head=o:feat/v&state=open", replied(200, "[]"));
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
                view.base.as_str(),
                view.merge_sha.as_deref()
            ),
            (PrState::Open, SHA, "feat/t", "main", None)
        );
        assert_eq!(
            (view.marker.as_deref(), view.carries.clone()),
            (Some("t"), vec![3, 4])
        );
        assert_eq!(view.files, ["a.rs"]);
        let labels: Vec<&str> = view.rollup.iter().map(RollupItem::label).collect();
        assert_eq!(labels, ["pr / rust", "lint"]);
        assert!(
            !read.prs.contains_key(&8),
            "a pull request GitHub does not know is left out"
        );
        assert_eq!(read.branches["feat/u"], Some(9));
        assert_eq!(read.branches["feat/v"], None);
        assert_eq!(read.repo_id, None, "the id is read only when asked");
        let lines: Vec<String> = exec.calls().iter().map(|c| c.argv.join(" ")).collect();
        assert!(
            lines
                .iter()
                .all(|l| l.starts_with("gh api --include repos/o/r")),
            "no GraphQL, no `gh pr view`: {lines:?}"
        );
    }

    #[test]
    fn a_failed_read_fails_the_repository_and_nothing_asked_reads_nothing() {
        let exec = FakeExec::new().on("pulls/7", Ran::code(1).with_err("HTTP 502"));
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
    fn the_newest_pull_request_of_each_branch_the_open_list_and_the_id() {
        let merged = serde_json::json!([{
            "number": 4, "state": "closed", "title": "fix: y", "body": null,
            "head": { "ref": "feat/s", "sha": SHA }, "base": { "ref": "main", "sha": "b" },
            "merged_at": "2026-12-18T08:00:00Z", "merge_commit_sha": SHA,
        }]);
        let open = serde_json::json!([
            { "number": 8, "state": "open", "title": "t", "body": "Ticket: s",
              "head": { "ref": "feat/s-wrapper", "sha": "x" }, "base": { "ref": "main", "sha": "b" } },
            { "number": 9, "state": "open", "title": "t", "body": null,
              "head": { "ref": "feat/x", "sha": "y" }, "base": { "ref": "feat/s-wrapper", "sha": "b" } },
        ]);
        let exec = rest()
            .on("head=o:feat/s&state=all", replied(200, &merged.to_string()))
            .on("head=o:feat/none&state=all", replied(200, "[]"))
            .on("pulls?state=open", replied(200, &open.to_string()))
            .on("repos/o/r", replied(200, r#"{"id":41}"#));
        let newest_on = ["feat/s".to_owned(), "feat/none".to_owned()];
        let ask = RepoAsk {
            newest_on: &newest_on,
            open_list: true,
            repo_id: true,
            ..RepoAsk::default()
        };
        let read = read_repo_prs(&exec, "o/r", &ask, &GhAuth::active()).unwrap();
        let (number, view) = read.newest["feat/s"].clone().unwrap();
        assert_eq!(
            (number, view.state, view.merge_sha.as_deref()),
            (4, PrState::Merged, Some(SHA))
        );
        assert_eq!(read.newest["feat/none"], None);
        assert_eq!(read.repo_id, Some(41));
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
    }

    #[test]
    fn many_pull_requests_are_all_read() {
        let mut exec = rest();
        let numbers: Vec<i64> = (1..=20).collect();
        for n in &numbers {
            exec = exec.on(&format!("pulls/{n}/files"), replied(200, "[]"));
        }
        // Longest number first: `pulls/2` is a prefix of `pulls/20`.
        for n in numbers.iter().rev() {
            let pr = pr7().replace("\"number\":7", &format!("\"number\":{n}"));
            exec = exec.on(&format!("repos/o/r/pulls/{n}"), replied(200, &pr));
        }
        let ask = RepoAsk {
            prs: &numbers,
            ..RepoAsk::default()
        };
        let read = read_repo_prs(&exec, "o/r", &ask, &GhAuth::active()).unwrap();
        assert_eq!(read.prs.keys().copied().collect::<Vec<_>>(), numbers);
    }
}
