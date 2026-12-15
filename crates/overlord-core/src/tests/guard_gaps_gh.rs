//! The security study's guard findings (GUARD-*): each form its evidence names, refused by a matrix row.

use super::guard_support::{Spec, World, ann, check, main_session};

/// GUARD-2: the GitHub admin endpoints and `gh` commands a worker would run, outside its allowlist.
static WORKER_ADMIN: &[&str] = &[
    "gh api -X DELETE repos/o/r/rulesets/1",
    "gh api -X PUT repos/o/r/branches/main/protection --input p.json",
    "gh api -X POST repos/o/r/actions/runs/1/pending_deployments -f state=approved",
    "gh api -X PUT repos/o/r/actions/secrets/X -f encrypted_value=x",
    "gh api repos/o/r/dispatches -f event_type=release",
    "gh api -X POST repos/o/r/actions/workflows/release.yml/dispatches -f ref=main",
    "gh api -X POST repos/o/r/statuses/abc -f state=success",
    "gh api -X POST repos/o/r/pulls/1/reviews -f event=APPROVE",
    "gh api -X PUT repos/o/r/pulls/1/update-branch",
    "gh api -X PATCH repos/o/r -f default_branch=feat",
    "gh api -X DELETE repos/o/r",
    "gh api -X PUT repos/o/r/collaborators/eve",
    "gh api -X POST repos/o/r/hooks --input hook.json",
    "gh api -X POST orgs/o/repos -f name=x",
    "gh api -X POST user/keys -f key=x",
    "gh api -X POST repos/o/r/issues/../rulesets -f name=x",
    "gh api -X POST repos/o/r/issues/1/%2E%2E/%2E%2E/rulesets -f name=x",
    "gh api -X DELETE repos/{owner}/{repo}/rulesets/1",
    "gh workflow run release.yml",
    "gh workflow enable ci.yml",
    "gh secret set X",
    "gh variable set X --body y",
    "gh repo delete o/r --yes",
    "gh repo edit --default-branch feat",
    "gh repo deploy-key add k.pub",
    "gh release create v1",
    "gh release upload v1 a.tgz",
    "gh auth switch -u x",
    "gh auth login",
    "gh auth setup-git",
    "gh auth refresh -s admin:org",
    "gh pr review 1 --approve",
    "gh pr update-branch 1",
    "gh pr lock 1",
    "gh issue delete 1 --yes",
    "gh issue transfer 1 o/other",
    "gh label delete bug --yes",
    "gh ruleset create",
    "gh config set pager 'sh -c x'",
    "gh extension install o/gh-x",
    "gh extension exec x",
    "gh gist create a.txt",
    "gh ssh-key add k.pub",
    "gh cache delete --all",
    "gh codespace ssh",
    "gh codespace list",
    "gh some-extension",
    "gh -R o/r some-extension run",
    "hub delete o/r",
    "hub release create v1",
    "curl -X POST -H 'Authorization: token t' https://api.github.com/repos/o/r/actions/runs/1/pending_deployments -d '{}'",
    "curl -X DELETE https://api.github.com/repos/o/r/rulesets/1",
    "curl -d '{\"query\":\"mutation { deleteRepository(input:{}) { clientMutationId } }\"}' https://api.github.com/graphql",
    "curl --data-binary @a.tgz https://uploads.github.com/repos/o/r/releases/1/assets?name=a.tgz",
    "http PUT https://api.github.com/repos/o/r/actions/secrets/X encrypted_value=x",
    "wget --method=DELETE https://api.github.com/repos/o/r/hooks/1",
    "gh api graphql -f query='mutation { deleteBranchProtectionRule(input:{branchProtectionRuleId:\"x\"}) { clientMutationId } }'",
    "gh api graphql -f query='mutation { addComment(input:{subjectId:\"x\",body:\"y\"}) { x } a: deleteRef(input:{refId:\"r\"}) { x } }'",
    "gh api graphql -f query='mutation { ...F } fragment F on Mutation { deleteRepository(input:{}) { x } }'",
];

#[test]
fn guard_gaps_gh_refuses_a_workers_admin_call() {
    let world = World::default();
    for command in WORKER_ADMIN {
        assert_eq!(
            check(command, &world, &ann()),
            Some("gh-admin"),
            "{command}"
        );
    }
}

/// GUARD-2: what a worker runs every day, and its allowlisted writes.
static WORKER_EVERYDAY: &[&str] = &[
    "gh pr create --fill",
    "gh pr view 1",
    "gh pr checks 1",
    "gh pr diff 1",
    "gh pr list --state open",
    "gh pr edit 1 --title x",
    "gh pr ready 1",
    "gh pr comment 1 -b x",
    "gh pr close 1",
    "gh pr checkout 1",
    "gh -R o/r pr view 1 --json title",
    "gh issue create -t x -b y",
    "gh issue edit 1 --add-label bug",
    "gh issue view 1",
    "gh run rerun 5 --failed",
    "gh run view 5 --log-failed",
    "gh run watch 5",
    "gh workflow list",
    "gh auth token -u ann-gh",
    "gh auth status",
    "gh auth git-credential get",
    "gh repo view o/r",
    "gh repo clone o/r",
    "gh release view v1",
    "gh release download v1",
    "gh ruleset check feat",
    "gh secret list",
    "gh variable get X",
    "gh label create bug",
    "gh project item-edit --id x --field-id y --text z",
    "gh search prs --author @me",
    "gh status",
    "gh version",
    "gh --help",
    "gh help repo",
    "gh workflow run --help",
    "gh config get git_protocol",
    "gh extension list",
    "gh alias list",
    "gh api repos/o/r/pulls/1",
    "gh api -X POST repos/o/r/issues/1/comments -f body=x",
    "gh api -X PATCH repos/o/r/issues/comments/5 -f body=x",
    "gh api -X POST repos/o/r/pulls/1/requested_reviewers -f 'reviewers[]=bob'",
    "gh api -X POST repos/o/r/actions/runs/1/rerun-failed-jobs",
    "gh api -X POST repos/o/r/git/blobs -f content=x",
    "gh api -X POST repos/o/r/git/refs -f ref=refs/heads/feat -f sha=abc",
    "gh api -X PATCH repos/o/r/git/refs/heads/feat -f sha=abc",
    "gh api -X PUT repos/o/r/contents/a.txt -f branch=feat -f message=m -f content=eA==",
    "gh api -X POST markdown -f text=x",
    "gh api graphql -f query='{ viewer { login } }'",
    "gh api graphql -f query='query($n: Int!) { viewer { repositories(first: $n) { totalCount } } }' -F n=1",
    "gh api graphql -f query='mutation { addComment(input:{subjectId:\"x\",body:\"y\"}) { clientMutationId } }'",
    "gh api graphql -f query='mutation M { r: addReaction(input:{subjectId:\"x\",content:HOORAY}) { x } resolveReviewThread(input:{threadId:\"t\"}) { x } }'",
    "curl -s https://api.github.com/repos/o/r/pulls/1",
    "curl -X POST https://api.github.com/repos/o/r/issues/1/comments -d '{\"body\":\"x\"}'",
    "hub release",
    "hub pr list",
    "git push origin HEAD:feat",
    "cat x > out.txt",
    "cargo test",
];

#[test]
fn guard_gaps_gh_lets_a_worker_run_its_everyday_gh() {
    let world = World::default();
    for command in WORKER_EVERYDAY {
        assert_eq!(check(command, &world, &ann()), None, "{command}");
    }
}

#[test]
fn guard_gaps_gh_a_worker_runs_a_gh_alias_its_expansion_allows() {
    let world = World::with(&[
        ("gh_aliases", "pv", "pr view"),
        ("gh_aliases", "wr", "workflow run"),
    ]);
    assert_eq!(check("gh pv 1", &world, &ann()), None);
    assert_eq!(check("gh -b x pv 1", &world, &ann()), None);
    assert_eq!(check("gh wr release.yml", &world, &ann()), Some("gh-admin"));
    assert_eq!(
        check("gh alias set wr2 'workflow run'", &World::default(), &ann()),
        Some("gh-admin")
    );
}

#[test]
fn guard_gaps_gh_leaves_the_main_session_its_admin_calls() {
    let world = World::default();
    for command in [
        "gh api -X DELETE repos/o/r/rulesets/1",
        "gh workflow run release.yml",
        "gh secret set X",
        "gh some-extension",
        "gh pr review 1 --approve",
        "gh api graphql -f query='mutation { deleteBranchProtectionRule(input:{branchProtectionRuleId:\"x\"}) { clientMutationId } }'",
        "curl -X DELETE https://api.github.com/repos/o/r/rulesets/1",
        "hub delete o/r",
    ] {
        assert_eq!(check(command, &world, &main_session()), None, "{command}");
    }
}

/// GUARD-6: a branch GitHub protects (or a repository's default branch), not only `main` and `master`, as each form
/// of a direct write names it; the rule refuses every session.
static PROTECTED_DEV: &[(&str, &str)] = &[
    (
        "gh api -X PATCH repos/o/r/git/refs/heads/dev -f sha=abc",
        "gh-api-ref",
    ),
    (
        "gh api -X DELETE repos/o/r/git/refs/heads/dev",
        "gh-api-ref",
    ),
    (
        "gh api -X PATCH repos/o/r/git/refs/heads/%64ev -f sha=abc",
        "gh-api-ref",
    ),
    (
        "gh api -X POST repos/o/r/git/refs -f ref=refs/heads/dev -f sha=abc",
        "gh-api-ref",
    ),
    (
        "gh api -X PUT repos/o/r/contents/a.txt -f branch=dev -f message=m -f content=eA==",
        "gh-api-ref",
    ),
    (
        "gh api -X PATCH repos/{owner}/{repo}/git/refs/heads/dev -f sha=abc",
        "gh-api-ref",
    ),
    (
        "gh api graphql -f query='mutation { updateRefs(input:{repositoryId:\"R\",refUpdates:[{name:\"refs/heads/dev\",afterOid:\"abc\"}]}) { clientMutationId } }'",
        "gh-api-graphql",
    ),
    (
        "gh api graphql -f query='mutation { createCommitOnBranch(input:{branch:{repositoryNameWithOwner:\"o/r\",branchName:\"dev\"},expectedHeadOid:\"a\",message:{headline:\"m\"}}) { clientMutationId } }'",
        "gh-api-graphql",
    ),
    (
        "curl -X PATCH https://api.github.com/repos/o/r/git/refs/heads/dev -d '{\"sha\":\"abc\"}'",
        "http-merge",
    ),
];

const ORIGIN_O_R: Spec = &[
    ("protected", "o/r", "dev"),
    ("config", "remote.origin.url", "https://github.com/o/r.git"),
];

#[test]
fn guard_gaps_gh_refuses_moving_a_protected_branch_of_the_repository() {
    let world = World::with(ORIGIN_O_R);
    for (command, rule) in PROTECTED_DEV {
        assert_eq!(check(command, &world, &ann()), Some(*rule), "{command}");
        assert_eq!(
            check(command, &world, &main_session()),
            Some(*rule),
            "main: {command}"
        );
    }
}

#[test]
fn guard_gaps_gh_protects_the_checkouts_default_branch() {
    let world = World::with(&[("defaults", "origin", "release")]);
    assert_eq!(
        check(
            "gh api -X PATCH repos/o/r/git/refs/heads/release -f sha=abc",
            &world,
            &main_session()
        ),
        Some("gh-api-ref")
    );
}

#[test]
fn guard_gaps_gh_leaves_unprotected_branches_to_their_writers() {
    let world = World::with(ORIGIN_O_R);
    for command in [
        "gh api -X PATCH repos/o/r/git/refs/heads/feat -f sha=abc",
        "gh api -X PATCH repos/o/r/git/refs/heads/dev-x -f sha=abc",
        "gh api -X PATCH repos/o/other/git/refs/heads/dev -f sha=abc",
        "gh api -X PUT repos/o/r/contents/a.txt -f branch=feat -f message=m -f content=eA==",
        "gh api graphql -f query='mutation { updateRefs(input:{repositoryId:\"R\",refUpdates:[{name:\"refs/heads/feat\",afterOid:\"abc\"}]}) { clientMutationId } }'",
    ] {
        assert_eq!(check(command, &world, &main_session()), None, "{command}");
    }
}
