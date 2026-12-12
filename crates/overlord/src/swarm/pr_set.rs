//! Reading a ticket's whole set of pull requests, for the `prs` pass ([`super::pr_facts`]). The rule that says which
//! pull requests are a ticket's lives in [`crate::store::task_links`]; this reads its inputs: the branches the ticket's
//! work has been on (its own `feat/<slug>`, the branch its worktree is on, every branch that worktree ever checked out),
//! and, from the round's one GitHub read of the repository (`merge::gh_batch`), its open pull requests and the current
//! state of each recorded one that left that list.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::github::{GithubRepo, OpenPr, PrState, origin_repo_of};
use overlord_core::json::js_trim;

use super::worktree::subject_branch;
use crate::merge::gh::PrView;
use crate::store::task_links::{Claim, Held, claims};

/// What a ticket's set read found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetRead {
    /// Its open pull requests.
    pub claims: Vec<Claim>,
    /// Its recorded pull requests that are no longer open, in the state GitHub reports.
    pub settled: Vec<(i64, PrState)>,
}

/// The branches a git worktree has been on: the one it is on and every branch its `HEAD` reflog moved from or to,
/// without the repository's default branch.
fn worktree_branches(exec: &dyn Exec, worktree: &str) -> Vec<String> {
    let git = |args: &[&str]| {
        let mut argv = vec!["git", "-C", worktree];
        argv.extend_from_slice(args);
        exec.run(&Call::new(argv))
    };
    let mut names: Vec<String> = Vec::new();
    let current = git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    if current.code == 0 {
        names.push(js_trim(&current.out).to_owned());
    }
    let log = git(&["reflog", "show", "--format=%gs", "HEAD"]);
    if log.code == 0 {
        for line in log.out.lines() {
            // `checkout: moving from <a> to <b>`: branch names hold no space.
            let words: Vec<&str> = line.split_whitespace().collect();
            if let ["checkout:", "moving", "from", from, "to", to] = words.as_slice() {
                names.push((*from).to_owned());
                names.push((*to).to_owned());
            }
        }
    }
    let default = git(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]);
    let default = js_trim(&default.out)
        .strip_prefix("origin/")
        .map(str::to_owned);
    let mut seen = HashSet::new();
    names.retain(|n| {
        let sha = n.len() == 40 && n.bytes().all(|b| b.is_ascii_hexdigit());
        let base = matches!(n.as_str(), "" | "HEAD" | "main" | "master")
            || default.as_deref() == Some(n.as_str());
        !sha && !base && seen.insert(n.clone())
    });
    names
}

/// The repository `worktree`'s `origin` names.
pub fn worktree_repo(exec: &dyn Exec, worktree: &str) -> Option<GithubRepo> {
    origin_repo_of(exec, Path::new(worktree))
}

/// Every branch the ticket's work has been on: `feat/<slug>`, the branch recorded for it, and the worktree's.
pub fn ticket_branches(
    exec: &dyn Exec,
    slug: &str,
    branch: Option<&str>,
    worktree: Option<&str>,
) -> Vec<String> {
    let mut names = vec![subject_branch(slug)];
    names.extend(branch.map(str::to_owned));
    if let Some(w) = worktree {
        names.extend(worktree_branches(exec, w));
    }
    let mut seen = HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    names
}

/// Ticket `slug`'s open pull requests among `open` (the repository's), by the `branches` its work has been on and what it
/// `held`, and the state of each of `to_settle` that is not among them, as `prs` (the same read) shows it. Errors when
/// `prs` lacks one: the caller then records nothing of the set.
pub fn read_set(
    slug: &str,
    branches: &[String],
    held: &[Held],
    to_settle: &[i64],
    open: &[OpenPr],
    prs: &BTreeMap<i64, PrView>,
) -> Result<SetRead, Error> {
    let found = claims(slug, branches, held, open);
    let mut settled = Vec::new();
    for number in to_settle {
        if open.iter().any(|p| p.number == *number) {
            continue;
        }
        let view = prs.get(number).ok_or_else(|| {
            Error::internal(format!(
                "{slug}: GitHub did not answer for its pull request #{number}"
            ))
        })?;
        settled.push((*number, view.state));
    }
    Ok(SetRead {
        claims: found,
        settled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use overlord_core::exec::{FakeExec, Ran};

    #[test]
    fn a_worktree_reads_as_the_branches_its_reflog_moved_between_without_the_default_branch() {
        let exec = FakeExec::new()
            .on("rev-parse --abbrev-ref HEAD", Ran::ok("feat/c\n"))
            .on(
                "reflog show",
                Ran::ok(
                    "commit: x\ncheckout: moving from feat/b to feat/c\ncheckout: moving from main to feat/b\n\
                     checkout: moving from 0123456789012345678901234567890123456789 to main\nreset: moving to HEAD\n",
                ),
            )
            .on("symbolic-ref", Ran::ok("origin/main\n"));
        assert_eq!(worktree_branches(&exec, "/wt"), ["feat/c", "feat/b"]);
    }

    #[test]
    fn a_worktree_git_cannot_read_names_no_branch() {
        assert_eq!(
            worktree_branches(&FakeExec::new(), "/wt"),
            Vec::<String>::new()
        );
    }
}
