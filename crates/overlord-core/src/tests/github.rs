#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Translates the TS `repoOf`, `originRepoOf` and `branchPr` cases, with `crate::FakeExec` for the TS
//! `fakeRun`. Left out: `refreshDuePrs` (layer 13a).
//! Added: `url_pr`, `logins`, a failed read's error text, a malformed reply.

use crate::exec::{CallEnv, Ran};
use crate::github::{
    CheckState, Ci, GithubRepo, PrChecks, PrState, RollupItem, branch_pr, check_reads, checks_of,
    ci_of, logins, repo_of, url_pr, url_pr_with,
};
use crate::{Error, FakeExec};
use serde_json::{Value, json};

fn listed(over: &Value) -> String {
    let mut pr = json!({
        "headRefOid": "4b3097f0",
        "mergeCommit": null,
        "number": 215,
        "state": "OPEN",
        "statusCheckRollup": [{"conclusion": "SUCCESS", "status": "COMPLETED"}],
        "url": "https://github.com/Les-Sherpas/overlord/pull/215",
    });
    for (k, v) in over.as_object().unwrap() {
        pr[k] = v.clone();
    }
    json!([pr]).to_string()
}

fn repo() -> GithubRepo {
    GithubRepo {
        owner: "Les-Sherpas".into(),
        repo: "overlord".into(),
    }
}

#[test]
fn repo_of_reads_https_ssh_and_scp_like_remotes() {
    for url in [
        "git@github.com-perso:Les-Sherpas/overlord.git",
        "git@github.com:Les-Sherpas/overlord.git",
        "https://github.com/Les-Sherpas/overlord",
        "ssh://git@github.com/Les-Sherpas/overlord.git\n",
        "ssh://git@github.com:22/Les-Sherpas/overlord.git",
        "https://github.com:443/Les-Sherpas/overlord",
        "ssh://git@github.com-perso:22/Les-Sherpas/overlord.git",
        "https://www.github.com/Les-Sherpas/overlord/",
    ] {
        assert_eq!(repo_of(url), Some(repo()), "{url}");
    }
    for url in [
        "https://gitlab.com/a/b.git",
        "https://notgithub.com/a/b.git",
        "https://github.com.example.net/a/b",
        "git@mygithub.com:a/b.git",
    ] {
        assert_eq!(repo_of(url), None, "{url}");
    }
}

fn checks(rollup: &Value) -> PrChecks {
    let fake = FakeExec::new().on(
        "gh pr list",
        Ran::ok(listed(&json!({"statusCheckRollup": rollup}))),
    );
    branch_pr(&fake, &repo(), "feat/x").unwrap().unwrap().checks
}

#[test]
fn reads_the_newest_pull_request_and_the_checks_verdict() {
    assert_eq!(checks(&json!([])), PrChecks::None);
    assert_eq!(
        checks(&json!([{"conclusion": "SUCCESS", "status": "COMPLETED"}, {"state": "SUCCESS"}])),
        PrChecks::Pass
    );
    assert_eq!(
        checks(
            &json!([{"conclusion": "SUCCESS", "status": "COMPLETED"}, {"status": "IN_PROGRESS"}])
        ),
        PrChecks::Pending
    );
    assert_eq!(
        checks(&json!([{"conclusion": "FAILURE", "status": "COMPLETED"}, {"status": "QUEUED"}])),
        PrChecks::Fail
    );
    let fake = FakeExec::new().on(
        "gh pr list",
        Ran::ok(listed(
            &json!({"mergeCommit": {"oid": "f581d3d2"}, "state": "MERGED"}),
        )),
    );
    let pr = branch_pr(&fake, &repo(), "feat/x").unwrap().unwrap();
    assert_eq!(pr.merge_sha.as_deref(), Some("f581d3d2"));
    assert_eq!(pr.number, 215);
    assert_eq!(pr.state, PrState::Merged);
    assert_eq!(pr.state.as_str(), "MERGED");
    assert_eq!(pr.head_sha.as_deref(), Some("4b3097f0"));
    assert_eq!(PrChecks::Pending.as_str(), "pending");
}

/// Answers a `gh pr` read only with the token `readable_by` names; every other call is `inner`'s.
#[derive(Debug)]
struct Scripted {
    inner: FakeExec,
    readable_by: &'static str,
}

impl crate::Exec for Scripted {
    fn run(&self, call: &crate::exec::Call) -> Ran {
        let ran = self.inner.run(call);
        let tokened = matches!(&call.env, CallEnv::Add(v) if v.get("GH_TOKEN").is_some_and(|t| t == self.readable_by));
        if call.argv.get(1).is_some_and(|a| a == "pr") && !tokened {
            return Ran::code(1).with_err("GraphQL: Could not resolve to a PullRequest");
        }
        ran
    }

    #[cfg(feature = "rt")]
    fn run_async<'a>(
        &'a self,
        call: &'a crate::exec::Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

const THREE_ACCOUNTS: &str = r#"{"hosts":{"github.com":[
    {"login":"octocat-bot","active":false,"state":"success"},
    {"login":"broken","active":false,"state":"error"},
    {"login":"octocat","active":true,"state":"success"},
    {"login":"hubot","active":false,"state":"success"}]}}"#;

#[test]
fn retries_with_the_token_of_another_signed_in_account() {
    let inner = FakeExec::new()
        .on("gh auth status", Ran::ok(THREE_ACCOUNTS))
        .on("gh auth token -u octocat-bot", Ran::ok("tok-bot\n"))
        .on("gh auth token -u hubot", Ran::ok("tok-hubot\n"))
        .on("gh pr list", Ran::ok(listed(&json!({}))));
    let fake = Scripted {
        inner,
        readable_by: "tok-hubot",
    };
    assert_eq!(
        branch_pr(&fake, &repo(), "feat/x").unwrap().unwrap().number,
        215
    );
    let calls = fake.inner.calls();
    let lines: Vec<String> = calls.iter().map(|c| c.argv.join(" ")).collect();
    assert_eq!(lines.len(), 6, "{lines:?}");
    assert!(lines[0].starts_with("gh pr list"));
    assert_eq!(lines[1], "gh auth status --json hosts");
    assert_eq!(lines[2], "gh auth token -u octocat-bot");
    assert!(lines[3].starts_with("gh pr list"));
    assert_eq!(lines[4], "gh auth token -u hubot");
    assert!(
        matches!(&calls[5].env, CallEnv::Add(v) if v.get("GH_TOKEN").map(String::as_str) == Some("tok-hubot"))
    );
    assert!(matches!(&calls[0].env, CallEnv::Add(v) if v.is_empty()));
}

#[test]
fn an_active_account_whose_token_is_broken_still_leaves_the_working_one_tried() {
    let status = r#"{"hosts":{"github.com":[
        {"login":"octocat","active":true,"state":"error"},
        {"login":"hubot","active":false,"state":"success"}]}}"#;
    let inner = FakeExec::new()
        .on(
            "gh auth status",
            Ran {
                code: 1,
                out: status.to_owned(),
                ..Ran::default()
            },
        )
        .on("gh auth token -u hubot", Ran::ok("tok-hubot\n"))
        .on("gh pr list", Ran::ok(listed(&json!({}))));
    let fake = Scripted {
        inner,
        readable_by: "tok-hubot",
    };
    assert_eq!(
        branch_pr(&fake, &repo(), "feat/x").unwrap().unwrap().number,
        215
    );
    let asked: Vec<String> = fake
        .inner
        .calls()
        .iter()
        .map(|c| c.argv.join(" "))
        .filter(|l| l.contains("auth"))
        .collect();
    assert_eq!(
        asked,
        ["gh auth status --json hosts", "gh auth token -u hubot"]
    );
}

#[test]
fn logins_are_the_working_accounts_active_first() {
    assert_eq!(logins(THREE_ACCOUNTS), ["octocat", "octocat-bot", "hubot"]);
    assert_eq!(logins("not json"), Vec::<String>::new());
    assert_eq!(logins("{}"), Vec::<String>::new());
    assert_eq!(
        logins(r#"{"hosts":{"github.com":"broken"}}"#),
        Vec::<String>::new()
    );
}

#[test]
fn a_failed_read_errors_with_what_and_the_trimmed_text() {
    let fake = FakeExec::new()
        .on("gh auth token", Ran::code(1).with_err("not signed in"))
        .on("gh pr list", Ran::code(1).with_err("HTTP 502\n"));
    let err = branch_pr(&fake, &repo(), "feat/x").unwrap_err();
    assert_eq!(
        err,
        Error::internal("gh pr list Les-Sherpas/overlord feat/x: HTTP 502")
    );
}

#[test]
fn a_malformed_reply_is_an_internal_error_and_url_pr_reads_one() {
    let fake = FakeExec::new().on("gh pr list", Ran::ok("not json"));
    let err = branch_pr(&fake, &repo(), "b").unwrap_err();
    assert!(
        err.message().contains("malformed gh reply"),
        "{}",
        err.message()
    );
    let one = FakeExec::new().on(
        "gh pr view",
        Ran::ok(
            listed(&json!({}))
                .trim_start_matches('[')
                .trim_end_matches(']'),
        ),
    );
    let pr = url_pr(&one, "https://github.com/Les-Sherpas/overlord/pull/215").unwrap();
    assert_eq!((pr.number, pr.checks), (215, PrChecks::Pass));
}

#[test]
fn url_pr_distinguishes_gh_absence_from_operational_failures() {
    let url = "https://github.com/o/r/pull/404";
    for (reply, missing, detail) in [
        (
            Ran::code(1).with_err("GraphQL: Could not resolve to a PullRequest"),
            true,
            "Could not resolve to a PullRequest",
        ),
        (
            Ran::code(1)
                .with_err("GraphQL: Could not resolve to a PullRequest with the number of 404."),
            true,
            "with the number of 404",
        ),
        (
            Ran::code(1)
                .with_err("GraphQL: Could not resolve to a Repository with the name 'o/r'."),
            true,
            "with the name 'o/r'",
        ),
        (
            Ran {
                out: "gh: Not Found (HTTP 404)\n".to_owned(),
                ..Ran::code(1)
            },
            true,
            "HTTP 404",
        ),
        (
            Ran::code(1).with_err(format!("Post {url}: could not resolve host")),
            false,
            "could not resolve host",
        ),
        (Ran::ok("not json"), false, "malformed gh reply"),
    ] {
        let fake = FakeExec::new().on("gh pr view", reply);
        for err in [
            url_pr(&fake, url).unwrap_err(),
            url_pr_with(&fake, &[], url).unwrap_err(),
        ] {
            assert_eq!(matches!(&err, Error::NotFound(_)), missing, "{err}");
            assert!(err.message().starts_with(&format!("gh pr view {url}: ")));
            assert!(err.message().contains(detail), "{err}");
        }
    }
}

#[test]
fn url_pr_tries_other_accounts_when_the_active_account_cannot_see_the_pull() {
    let inner = FakeExec::new()
        .on("gh auth status", Ran::ok(THREE_ACCOUNTS))
        .on("gh auth token -u octocat-bot", Ran::ok("tok-bot\n"))
        .on(
            "gh pr view",
            Ran::ok(
                listed(&json!({}))
                    .trim_start_matches('[')
                    .trim_end_matches(']'),
            ),
        );
    let fake = Scripted {
        inner,
        readable_by: "tok-bot",
    };
    let pr = url_pr(&fake, "https://github.com/Les-Sherpas/overlord/pull/215").unwrap();
    assert_eq!(pr.number, 215);
}

#[test]
fn a_cancelled_run_is_no_verdict_and_its_replacement_on_the_head_answers_for_it() {
    let item = |name: &str, conclusion: &str| RollupItem {
        name: Some(name.to_owned()),
        status: Some("COMPLETED".to_owned()),
        conclusion: Some(conclusion.to_owned()),
        ..RollupItem::default()
    };
    let replaced = [
        item("pr / rust", "CANCELLED"),
        item("pr / leaks", "CANCELLED"),
        item("pr / rust", "SUCCESS"),
        item("pr / leaks", "SUCCESS"),
    ];
    assert_eq!(checks_of(&replaced), PrChecks::Pass);
    assert_eq!(
        ci_of(&replaced),
        Ci {
            total: 2,
            ..Ci::default()
        }
    );

    let only_cancelled = [
        RollupItem {
            started_at: Some("2026-12-14T10:00:00Z".to_owned()),
            completed_at: Some("2026-12-14T10:05:00Z".to_owned()),
            ..item("pr / rust", "CANCELLED")
        },
        item("pr / web", "SUCCESS"),
    ];
    assert_eq!(checks_of(&only_cancelled), PrChecks::Pending);
    let reads = check_reads(&only_cancelled);
    assert_eq!(
        (
            reads[0].state,
            reads[0].queued,
            reads[0].started,
            reads[0].finished
        ),
        (CheckState::Pending, false, Some(1_797_242_400.0), None),
        "running since its start, waiting for a run that answers"
    );

    for failed in ["FAILURE", "TIMED_OUT", "STARTUP_FAILURE"] {
        let rollup = [item("pr / rust", "CANCELLED"), item("pr / rust", failed)];
        assert_eq!(checks_of(&rollup), PrChecks::Fail, "{failed}");
        assert_eq!(ci_of(&rollup).red.len(), 1, "{failed}");
    }
}

#[test]
fn a_stale_check_reads_pending_running_since_its_start_never_red() {
    let rollup: Vec<RollupItem> = serde_json::from_value(json!([
        {"name": "pr / rust", "status": "COMPLETED", "conclusion": "STALE",
         "startedAt": "2026-12-14T10:00:00Z", "completedAt": "2026-12-14T10:05:00Z"},
        {"name": "pr / web", "status": "COMPLETED", "conclusion": "SUCCESS",
         "startedAt": "2026-12-14T10:00:00Z", "completedAt": "2026-12-14T10:02:30Z"}
    ]))
    .unwrap();
    let rust = &check_reads(&rollup)[0];
    assert_eq!(
        (
            rust.check.name.as_str(),
            rust.state,
            rust.queued,
            rust.started,
            rust.finished
        ),
        (
            "rust",
            CheckState::Pending,
            false,
            Some(1_797_242_400.0),
            None
        )
    );
    assert_eq!(crate::github::checks_of(&rollup), PrChecks::Pending);
    let ci = crate::github::ci_of(&rollup);
    assert!(
        ci.red.is_empty(),
        "a stale check is never red: {:?}",
        ci.red
    );
    assert_eq!(
        ci.pending
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["rust"]
    );
}

/// What a test reads of a `CheckRead`: its name, state, whether queued, its start and its finish.
type Seen<'a> = (&'a str, CheckState, bool, Option<f64>, Option<f64>);

#[test]
fn a_check_read_tells_queued_from_running_and_keeps_githubs_times_only_where_they_mean_start_and_finish()
 {
    let rollup: Vec<RollupItem> = serde_json::from_value(json!([
        {"name": "rust", "status": "IN_PROGRESS", "startedAt": "2026-12-14T10:00:00Z", "completedAt": "0001-01-01T00:00:00Z"},
        {"name": "web", "status": "QUEUED", "startedAt": "0001-01-01T00:00:00Z"},
        {"name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS",
         "startedAt": "2026-12-14T10:00:00Z", "completedAt": "2026-12-14T10:02:30Z"},
        {"context": "ci/woodpecker/pr/linux", "state": "PENDING", "startedAt": "2026-12-14T10:01:00Z"},
        {"context": "deploy", "state": "SUCCESS", "startedAt": "2026-12-14T10:05:00Z"},
        {"context": "required", "state": "EXPECTED"}
    ]))
    .unwrap();
    let t0 = 1_797_242_400.0;
    let reads = check_reads(&rollup);
    let seen: Vec<Seen<'_>> = reads
        .iter()
        .map(|r| {
            (
                r.check.name.as_str(),
                r.state,
                r.queued,
                r.started,
                r.finished,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("rust", CheckState::Pending, false, Some(t0), None),
            ("web", CheckState::Pending, true, None, None),
            ("lint", CheckState::Pass, false, Some(t0), Some(t0 + 150.0)),
            ("linux", CheckState::Pending, false, Some(t0 + 60.0), None),
            ("deploy", CheckState::Pass, false, None, None),
            ("required", CheckState::Pending, true, None, None),
        ]
    );
}
