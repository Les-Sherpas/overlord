//! The land: a called slot is merged by overlordd itself, one step per round of the slots pass. A green, up-to-date
//! head merges through the GitHub API; a head behind its base is brought up to date first, and the slot returns to
//! its owner for a review on the update commit. A conflict and a red check send the slot back to its session.

use super::*;
use crate::merge::land::{
    ADOPTED, BLOCKED, FAILED, MERGED, REQUIRED_CHECKS_MISSING_SECONDS, SENT_BACK, UPDATED,
};
use crate::merge::slots::{
    Call, NewSelfReview, ReviewTool, call, self_review_on, test_record_review,
};

const MERGE_SHA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const BASE_TIP: &str = "cccccccccccccccccccccccccccccccccccccccc";

pub(super) fn record_passing_review(fx: &Fx, sha: &str, at: f64) {
    let slot = merge_slot_now(fx);
    test_record_review(
        &fx.db(),
        KEY,
        &slot,
        &NewSelfReview {
            sha,
            tool: ReviewTool::OmpReview,
            findings: 0,
            summary: "Checked the PR diff and found no open findings.",
            session: &slot.session,
        },
        at,
    )
    .unwrap();
}

pub(super) fn call_reviewed_slot(fx: &Fx, head: &str, at: f64) {
    call(
        &fx.db(),
        KEY,
        &Call {
            slot_no: 1,
            caller: "Orch",
            current_head: head,
            depends: false,
            ttl_minutes: 20,
        },
        at,
    )
    .unwrap();
}

/// Ann's slot #1 called on `HEAD_A` until `T0 + 3600`, the orchestrator `Orch` running, a squash repository whose
/// owner needs no Conventional Commit title, a tree that keeps the repository, and the diff of each head.
fn called(fx: &Fx) {
    merge_slot(fx, "called");
    orchestrator(fx);
    fx.sql(&format!(
        "UPDATE merge_slot SET expires_ts={} WHERE workspace='{KEY}' AND slot_no=1",
        T0 + 3600.0
    ));
    crate::store::stored::store_value(&fx.db(), KEY, "merge.conventional-owners", "", T0).unwrap();
    fx.exec.on(
        &format!("gh api repos/{MERGE_REPO}"),
        Ran::ok(
            json!({
                "id": 1, "full_name": MERGE_REPO, "default_branch": "main", "allow_squash_merge": true,
            })
            .to_string(),
        ),
    );
    fx.no_ecluse_file();
    fx.exec.on(
        "git/trees/",
        Ran::ok(
            json!({
                "truncated": false,
                "tree": [
                    { "path": "Cargo.toml", "type": "blob" }, { "path": "src", "type": "tree" },
                    { "path": "src/a.rs", "type": "blob" },
                ],
            })
            .to_string(),
        ),
    );
    for head in [HEAD_A, HEAD_B] {
        fx.exec.on(
            &format!("compare/main...{head}"),
            Ran::ok(
                "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,2 @@\n \
                 ctx\n+new\n"
                    .to_owned(),
            ),
        );
    }
    behind(fx, 0);
    // `main` requires no check: neither a ruleset nor its classic protection names one.
    fx.exec.on("branches/main --jq", Ran::ok(String::new()));
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/pulls/5/merge"),
        Ran::ok(format!(
            "HTTP/2.0 200 OK\nContent-Type: application/json; charset=utf-8\r\n\r\n{}",
            json!({ "sha": MERGE_SHA, "merged": true })
        )),
    );
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/pulls/5/update-branch"),
        Ran::ok(format!(
            "HTTP/2.0 202 Accepted\nContent-Type: application/json; charset=utf-8\r\n\r\n{}",
            json!({ "message": "Updating pull request branch." })
        )),
    );
}

/// How many commits `main` has that the head lacks.
fn behind(fx: &Fx, n: i64) {
    fx.exec.on("--jq .behind_by", Ran::ok(n.to_string()));
}

/// `#5` open on `head`, as both the round's batched read and the land read it: `mergeable` and `status` as GitHub
/// computes them, `checks` each `(name, conclusion)` (`None`: still running).
fn open(fx: &Fx, head: &str, mergeable: &str, status: &str, checks: &[(&str, Option<&str>)]) {
    let rollup: Vec<Value> = checks
        .iter()
        .map(|(name, conclusion)| match conclusion {
            Some(c) => json!({
                "name": name, "status": "COMPLETED", "conclusion": c, "detailsUrl": "https://ci.example/run/9",
            }),
            None => json!({ "name": name, "status": "IN_PROGRESS", "conclusion": "", "detailsUrl": "" }),
        })
        .collect();
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "body": "", "headRefOid": head, "headRefName": "fix",
                "baseRefName": "main", "baseRefOid": BASE_TIP, "isDraft": false, "mergeable": mergeable,
                "mergeStateStatus": status, "statusCheckRollup": rollup,
                "additions": 1, "deletions": 0, "changedFiles": 1,
            })
            .to_string(),
        ),
    );
}

async fn round(fx: &Fx, pass: &mut SlotsPass, at: f64) {
    fx.at(at);
    pass.run(&fx.swarm).await.unwrap();
}

fn merges(fx: &Fx) -> Vec<String> {
    fx.exec.calls(&format!("repos/{MERGE_REPO}/pulls/5/merge"))
}

fn told(fx: &Fx, who: &str) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|(to, _)| to == who)
        .map(|sent| body(sent).to_owned())
        .collect()
}

#[tokio::test]
async fn a_green_up_to_date_called_slot_is_merged_by_overlord_pinned_to_its_head() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(
        merges(&fx),
        [format!(
            "gh api --include -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_A}"
        )]
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, MERGED).unwrap(), 1);
    assert_eq!(
        merge_slot_now(&fx).note.as_deref(),
        Some("landing: merged as eeeeeee")
    );
    assert!(
        told(&fx, "Ann").is_empty(),
        "the session is never asked to merge"
    );

    fx.exec.on("gh pr view", merged_on_head_a(MERGE_SHA));
    round(&fx, &mut pass, T0 + 60.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Merged);
    assert_eq!(merges(&fx).len(), 1, "merged once");
}

/// GitHub's refusal of a REST read once the account's hour is spent, resetting at `reset`.
fn rest_quota_spent(reset: f64) -> Ran {
    Ran {
        code: 1,
        out: format!(
            "HTTP/2.0 403 Forbidden\r\nX-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: {reset}\r\n\
             X-Ratelimit-Resource: core\r\n\r\n{{\"message\":\"API rate limit exceeded\"}}"
        ),
        err: "gh: API rate limit exceeded (HTTP 403)".to_owned(),
        ..Ran::default()
    }
}

#[tokio::test]
async fn a_spent_rest_quota_holds_the_land_until_its_reset_says_so_and_asks_github_nothing_more() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let reset = (crate::github_quota::wall_now() + 1800.0).ceil();
    fx.exec.on("--include repos/", rest_quota_spent(reset));
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    let asked = fx.exec.calls("gh api --include repos/").len();
    assert_eq!(asked, 1, "the first refusal is the last read");
    assert_eq!(merges(&fx), Vec::<String>::new());
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Called, "the call stands");
    let note = slot.note.unwrap_or_default();
    assert_eq!(
        note,
        format!(
            "landing: waiting for GitHub's REST quota of the active gh account to reset at {}",
            overlord_core::time::hhmm(reset)
        )
    );
    let alerts =
        crate::github_quota::status_lines(&fx.db(), crate::github_quota::wall_now()).unwrap();
    assert_eq!(
        alerts,
        [format!(
            "GitHub REST quota of the active gh account spent until {}",
            overlord_core::time::hhmm(reset)
        )]
    );
    round(&fx, &mut pass, T0 + 60.0).await;
    assert_eq!(
        fx.exec.calls("gh api --include repos/").len(),
        asked,
        "nothing is asked again before the reset"
    );
}

#[tokio::test]
async fn a_private_repository_whose_plan_has_no_rulesets_lands_on_its_classic_protection_alone() {
    let fx = Fx::new();
    called(&fx);
    // A private repository of a personal account on GitHub Free (Ephasme/iac-platform, slot #838): GitHub refuses
    // every rulesets read there, and its classic protection requires nothing.
    fx.exec.on(
        "rules/branches/main",
        Ran {
            code: 1,
            ..Ran::default()
        }
        .with_err(
            "gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)\n",
        ),
    );
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(merges(&fx).len(), 1);
    assert_eq!(count_events(&fx.db(), KEY, 1, MERGED).unwrap(), 1);
    assert_eq!(count_events(&fx.db(), KEY, 1, FAILED).unwrap(), 0);
}

#[tokio::test]
async fn a_land_that_fails_says_why_on_the_slot_and_tells_the_orchestrator_once_never_silent() {
    let fx = Fx::new();
    called(&fx);
    fx.exec.on(
        "rules/branches/main",
        Ran {
            code: 1,
            ..Ran::default()
        }
        .with_err("gh: Resource not accessible by integration (HTTP 403)\n"),
    );
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    round(&fx, &mut pass, T0 + 60.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Called, "the next round tries again");
    assert_eq!(merges(&fx), Vec::<String>::new());
    let note = slot.note.unwrap_or_default();
    assert!(
        note.starts_with("landing: failed: ")
            && note.contains("Resource not accessible by integration"),
        "{note}"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, FAILED).unwrap(), 1);
    let orch = told(&fx, "Orch");
    assert_eq!(orch.len(), 1, "told once per head and cause: {orch:?}");
    assert!(
        orch[0].contains("its land failed on")
            && orch[0].contains("Resource not accessible by integration"),
        "{orch:?}"
    );
    assert_eq!(told(&fx, "Ann"), Vec::<String>::new());

    // The cause clears: the next round lands it.
    fx.exec.on("rules/branches/main", Ran::ok(String::new()));
    round(&fx, &mut pass, T0 + 120.0).await;
    assert_eq!(merges(&fx).len(), 1);
}

#[tokio::test]
async fn a_called_slot_of_a_repository_with_an_ecluse_file_on_its_default_branch_is_never_merged_by_overlord()
 {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::ok("label = \"queue\"\n"),
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(merges(&fx), Vec::<String>::new());
    assert_eq!(
        merge_slot_now(&fx).note.as_deref(),
        Some("landing: écluse lands this repository: this call ends unmerged")
    );
}

#[tokio::test]
async fn a_called_slot_whose_ecluse_file_cannot_be_read_is_not_merged_until_it_is() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::code(1).with_err("gh: Server Error (HTTP 502)"),
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(merges(&fx), Vec::<String>::new(), "fail closed");
    let note = merge_slot_now(&fx).note.unwrap_or_default();
    assert!(
        note.starts_with("landing: failed: ")
            && note.contains("whether écluse lands it is unknown"),
        "{note}"
    );

    fx.no_ecluse_file();
    round(&fx, &mut pass, T0 + 2.0).await;
    assert_eq!(merges(&fx).len(), 1, "landed once the file reads as absent");
}

#[tokio::test]
async fn a_squash_under_conventional_owners_lands_its_title_and_changelog_lines_as_the_commit() {
    let fx = Fx::new();
    called(&fx);
    crate::store::stored::store_value(&fx.db(), KEY, "merge.conventional-owners", "alice-dev", T0)
        .unwrap();
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "feat(merge): land", "body": "Ticket: fix\nChangelog: fix(db): step 99\n",
                "headRefOid": HEAD_A, "headRefName": "fix", "baseRefName": "main", "baseRefOid": BASE_TIP,
                "isDraft": false, "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN",
                "statusCheckRollup": [{ "name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS" }],
                "additions": 1, "deletions": 0, "changedFiles": 1,
            })
            .to_string(),
        ),
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(
        merges(&fx),
        [format!(
            "gh api --include -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_A} \
             -f commit_title=feat(merge): land (#5) \
             -f commit_message=BEGIN_NESTED_COMMIT\nfix(db): step 99 (#5)\nEND_NESTED_COMMIT"
        )]
    );
}

#[tokio::test]
async fn a_branch_update_needs_its_own_passing_review_before_it_lands() {
    let fx = Fx::new();
    called(&fx);
    crate::merge::slots::set_ci_override(&fx.db(), KEY, 1, &["rust".to_owned()]).unwrap();
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "UNSTABLE",
        &[("pr / rust", Some("FAILURE"))],
    );
    behind(&fx, 2);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(
        fx.exec.calls("update-branch"),
        [format!(
            "gh api --include -X PUT repos/{MERGE_REPO}/pulls/5/update-branch -f expected_head_sha={HEAD_A}"
        )],
        "slot: {:?}; notices: {:?}",
        merge_slot_now(&fx),
        fx.told.sent()
    );
    assert!(merges(&fx).is_empty(), "never merged behind its base");
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Called);
    assert_eq!(
        slot.expires_ts,
        Some(T0 + 1.0 + 20.0 * 60.0),
        "an update restarts the call's deadline"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, UPDATED).unwrap(), 1);

    // GitHub merged main into the branch: HEAD_B, whose first parent is HEAD_A.
    fx.exec.on(
        &format!("commits/{HEAD_B}"),
        Ran::ok(format!("{HEAD_A} {BASE_TIP}")),
    );
    behind(&fx, 0);
    open(
        &fx,
        HEAD_B,
        "MERGEABLE",
        "UNSTABLE",
        &[("pr / rust", Some("FAILURE"))],
    );
    round(&fx, &mut pass, T0 + 60.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_B),
        "the land adopts the update commit but ends the call"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, ADOPTED).unwrap(), 1);
    assert!(self_review_on(&fx.db(), KEY, &slot).unwrap().is_none());
    let ci = crate::merge::ci::slot_ci(&fx.db(), KEY, 1)
        .unwrap()
        .unwrap();
    assert_eq!(ci.covered_on(HEAD_A), ["rust"]);
    assert_eq!(ci.covered_on(HEAD_B), Vec::<String>::new());

    open(
        &fx,
        HEAD_B,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    round(&fx, &mut pass, T0 + 120.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert!(merges(&fx).is_empty(), "green does not replace the review");

    record_passing_review(&fx, HEAD_B, T0 + 121.0);
    round(&fx, &mut pass, T0 + 122.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    call_reviewed_slot(&fx, HEAD_B, T0 + 123.0);
    round(&fx, &mut pass, T0 + 124.0).await;
    assert_eq!(fx.exec.calls("update-branch").len(), 1);
    assert_eq!(
        merges(&fx),
        [format!(
            "gh api --include -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_B}"
        )]
    );
}

/// Asking GitHub for an update keeps the TTL from the call, not the workspace default. Seeing the resulting commit
/// ends that call entirely.
#[tokio::test]
async fn an_update_restarts_the_call_for_the_ttl_it_was_called_for_not_the_workspace_default() {
    let fx = Fx::new();
    called(&fx);
    fx.sql(&format!(
        "UPDATE merge_slot SET call_ttl_minutes=60 WHERE workspace='{KEY}' AND slot_no=1"
    ));
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    behind(&fx, 2);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(count_events(&fx.db(), KEY, 1, UPDATED).unwrap(), 1);
    assert_eq!(
        merge_slot_now(&fx).expires_ts,
        Some(T0 + 1.0 + 60.0 * 60.0),
        "the update restarts the call for its own 60 minutes"
    );

    fx.exec.on(
        &format!("commits/{HEAD_B}"),
        Ran::ok(format!("{HEAD_A} {BASE_TIP}")),
    );
    open(&fx, HEAD_B, "MERGEABLE", "UNSTABLE", &[("pr / rust", None)]);
    round(&fx, &mut pass, T0 + 60.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(count_events(&fx.db(), KEY, 1, ADOPTED).unwrap(), 1);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_B),
    );
    assert_eq!(
        (slot.called_ts, slot.expires_ts, slot.call_ttl_minutes),
        (None, None, None),
        "the old call lease is cleared at adoption"
    );
}

#[tokio::test]
async fn an_adopted_branch_update_warns_its_owner_when_required_ci_never_starts() {
    let fx = Fx::new();
    called(&fx);
    behind(&fx, 2);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "BEHIND",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    fx.exec.on(
        &format!("commits/{HEAD_B}"),
        Ran::ok(format!("{HEAD_A} {BASE_TIP}")),
    );
    behind(&fx, 0);
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/rules/branches/main"),
        Ran::ok("ci/woodpecker/pr/unit\n"),
    );
    open(
        &fx,
        HEAD_B,
        "MERGEABLE",
        "BLOCKED",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let adopted_at = T0 + 60.0;
    round(&fx, &mut pass, adopted_at).await;
    let deadline = adopted_at + REQUIRED_CHECKS_MISSING_SECONDS;
    round(&fx, &mut pass, deadline - 1.0).await;
    let missing_ci_notices = || {
        told(&fx, "Ann")
            .into_iter()
            .filter(|notice| notice.contains("never reported on its head"))
            .collect::<Vec<_>>()
    };
    assert!(missing_ci_notices().is_empty(), "time starts at adoption");

    round(&fx, &mut pass, deadline).await;
    round(&fx, &mut pass, deadline + 1.0).await;
    let notices = missing_ci_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains(&format!(
        "never reported on its head {} in 10 minutes (ci/woodpecker/pr/unit)",
        crate::sha::short(HEAD_B)
    )));
    assert!(notices[0].contains("`git commit --allow-empty"));
    let slot = merge_slot_now(&fx);
    assert_eq!(
        (
            slot.state,
            slot.head_sha.as_str(),
            slot.called_ts,
            slot.expires_ts
        ),
        (SlotState::Preparing, HEAD_B, None, None),
        "warning about CI neither restores the former call nor readies the update"
    );

    open(
        &fx,
        HEAD_B,
        "MERGEABLE",
        "CLEAN",
        &[("ci/woodpecker/pr/unit", Some("SUCCESS"))],
    );
    round(&fx, &mut pass, deadline + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert!(merges(&fx).is_empty(), "green does not replace the review");

    record_passing_review(&fx, HEAD_B, deadline + 3.0);
    round(&fx, &mut pass, deadline + 4.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert!(
        merges(&fx).is_empty(),
        "ready does not restore the former call"
    );
}

#[tokio::test]
async fn a_renumbered_fixup_warns_its_owner_about_missing_ci_even_in_an_ecluse_repository() {
    use crate::merge::renumber::{RENUMBER_ASKED, RENUMBERED};
    use crate::merge::slots::event;

    let fx = Fx::new();
    called(&fx);
    event(
        &fx.db(),
        KEY,
        1,
        T0 + 1.0,
        RENUMBER_ASKED,
        &format!("{HEAD_A} fix migrations.rs"),
    )
    .unwrap();
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::ok("label = \"queue\"\n"),
    );
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/rules/branches/main"),
        Ran::ok("ci/woodpecker/pr/unit\n"),
    );
    open(&fx, HEAD_B, "MERGEABLE", "BLOCKED", &[]);

    let mut pass = SlotsPass::new(fx.exec());
    let adopted_at = T0 + 60.0;
    round(&fx, &mut pass, adopted_at).await;
    assert_eq!(count_events(&fx.db(), KEY, 1, RENUMBERED).unwrap(), 1);
    assert_eq!(count_events(&fx.db(), KEY, 1, ADOPTED).unwrap(), 0);

    let deadline = adopted_at + REQUIRED_CHECKS_MISSING_SECONDS;
    round(&fx, &mut pass, deadline - 1.0).await;
    let notices = || {
        told(&fx, "Ann")
            .into_iter()
            .filter(|notice| notice.contains("ci/woodpecker/pr/unit"))
            .collect::<Vec<_>>()
    };
    assert_eq!(notices(), Vec::<String>::new());
    round(&fx, &mut pass, deadline).await;
    round(&fx, &mut pass, deadline + 1.0).await;
    let notices = notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("still preparing on its new head"));
    let slot = merge_slot_now(&fx);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_B)
    );
    assert_eq!((slot.called_ts, slot.expires_ts), (None, None));
    assert_eq!(merges(&fx), Vec::<String>::new());
}

/// A check the base requires holds the land until it reports. If it never does, the slot returns to its owner
/// instead of treating the missing check as a policy block.
#[tokio::test]
async fn a_called_head_waits_for_a_missing_required_check_then_goes_back_to_its_session() {
    let fx = Fx::new();
    called(&fx);
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/rules/branches/main"),
        Ran::ok("ci/woodpecker/pr/unit\n".to_owned()),
    );
    open(&fx, HEAD_A, "MERGEABLE", "BLOCKED", &[]);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 120.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Called);
    assert_eq!(
        slot.note.as_deref(),
        Some("landing: waiting for 1 check main requires to start on aaaaaaa")
    );
    assert_eq!(merges(&fx), Vec::<String>::new());
    assert_eq!(
        count_events(&fx.db(), KEY, 1, BLOCKED).unwrap(),
        0,
        "a head its CI has not built yet is no policy block"
    );

    round(&fx, &mut pass, T0 + REQUIRED_CHECKS_MISSING_SECONDS).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(
        slot.note.as_deref(),
        Some("sent back from its land: the checks main requires never started on its head")
    );
    assert_eq!(merges(&fx), Vec::<String>::new());
    let ann = told(&fx, "Ann");
    assert_eq!(ann.len(), 1, "{ann:?}");
    assert!(
        ann[0].contains("never reported on its head aaaaaaa in 10 minutes (ci/woodpecker/pr/unit)")
            && ann[0].contains("`git pull --ff-only`")
            && ann[0].contains("`git commit --allow-empty")
            && ann[0].contains("`merge_review`"),
        "{ann:?}"
    );
}

/// Les-Sherpas/sherpas-gitops, 19/12: no workflow, no required check, no check on its base. A called head there with no
/// check merges; the same head in a repository that runs CI waits for its checks.
#[tokio::test]
async fn a_called_head_with_no_check_merges_where_its_repository_runs_no_ci() {
    let fx = Fx::new();
    called(&fx);
    open(&fx, HEAD_A, "MERGEABLE", "CLEAN", &[]);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(merges(&fx), Vec::<String>::new());
    assert_eq!(
        merge_slot_now(&fx).note.as_deref(),
        Some("landing: waiting for checks to start on aaaaaaa")
    );

    fx.exec.on(
        "history(first: $n)",
        Ran::ok(
            json!({ "data": { "repository": {
                "actions": null, "woodpecker": null, "woodpeckerYml": null, "woodpeckerYaml": null,
                "ref": { "target": { "history": { "nodes": [{ "oid": BASE_TIP, "statusCheckRollup": null }] } } }
            } } })
            .to_string(),
        ),
    );
    round(&fx, &mut pass, T0 + 30.0).await;
    assert_eq!(merges(&fx).len(), 1);
}

#[tokio::test]
async fn a_conflict_sends_the_slot_back_to_its_session_with_the_rebase_to_do() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "CONFLICTING",
        "DIRTY",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(
        slot.note.as_deref(),
        Some("sent back from its land: it conflicts with main")
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, SENT_BACK).unwrap(), 1);
    assert_eq!(merges(&fx), Vec::<String>::new());
    assert_eq!(fx.exec.calls("update-branch"), Vec::<String>::new());
    let ann = told(&fx, "Ann");
    assert_eq!(ann.len(), 1, "{ann:?}");
    assert!(
        ann[0].starts_with("slot #1 came back from its land: it conflicts with main ")
            && ann[0].contains("`git rebase origin/main`"),
        "{ann:?}"
    );
    assert_eq!(
        told(&fx, "Orch"),
        [format!(
            "slot #1 (`{MERGE_REPO}#5`) came back from its land to its session: it conflicts with main. It is \
             preparing until its session fixes it and it is ready again; call it then."
        )]
    );
    round(&fx, &mut pass, T0 + 60.0).await;
    assert_eq!(told(&fx, "Ann").len(), 1, "sent back once");
}

#[tokio::test]
async fn a_red_check_on_the_landing_head_sends_it_back_and_is_never_merged() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "UNSTABLE",
        &[
            ("pr / rust", Some("FAILURE")),
            ("pr / web", Some("SUCCESS")),
        ],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 1);
    assert_eq!(merges(&fx), Vec::<String>::new());
}

#[tokio::test]
async fn a_push_during_the_land_sends_the_slot_back_to_preparing() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_B,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_B)
    );
    assert_eq!(merges(&fx), Vec::<String>::new());
}

#[tokio::test]
async fn a_merge_the_base_branch_policy_blocks_goes_back_to_ready_and_the_orchestrator_raises_it() {
    let fx = Fx::new();
    called(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "BLOCKED",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Ready);
    assert!(
        merges(&fx).is_empty(),
        "`merge.admin` is `on`: overlord never lands past it"
    );
    let orch = told(&fx, "Orch");
    assert_eq!(orch.len(), 2, "{orch:?}");
    assert!(
        orch[0].contains("GitHub's branch policy on main blocks its merge")
            && orch[0].contains("`BLOCKED:`"),
        "{orch:?}"
    );
    assert!(
        orch[1].contains("is ready to call: green on aaaaaaa"),
        "the ready slot is callable again: {orch:?}"
    );
    assert_eq!(told(&fx, "Ann"), Vec::<String>::new());
}

/// [`called`], with overlordd's App installed on the repository (its token reads and lands everything else, but no
/// ruleset lists it as a bypass actor) and `merge.admin` `off`; `github.accounts` maps the owner to `alice`, another
/// person's account.
fn called_under_off(fx: &mut Fx) -> crate::github_app::daemon::tests::Rig {
    called(fx);
    let mut app =
        crate::github_app::daemon::tests::rig(&["/repos/alice-dev/minutier/installation"]);
    fx.swarm.github = Arc::new(std::mem::replace(
        &mut app.github,
        crate::github_app::daemon::DaemonGithub::none(),
    ));
    crate::store::stored::store_value(&fx.db(), KEY, "merge.admin", "off", T0).unwrap();
    crate::store::stored::store_value(&fx.db(), KEY, "github.accounts", "alice-dev=alice", T0)
        .unwrap();
    fx.exec
        .on("gh auth token -u alice", Ran::ok("gho_alice\n".to_owned()));
    open(
        fx,
        HEAD_A,
        "MERGEABLE",
        "BLOCKED",
        &[("pr / rust", Some("SUCCESS"))],
    );
    app
}

#[tokio::test]
async fn under_merge_admin_off_a_policy_blocked_merge_lands_as_the_hosts_own_user_only() {
    let mut fx = Fx::new();
    let _app = called_under_off(&mut fx);
    // The person who runs this Overlord, in another workspace: one login holds on the host.
    init_workspace(&fx.db(), "/other", "Other", T0, &WorkspaceFields::default()).unwrap();
    crate::store::stored::store_value(&fx.db(), "/other", "github.user", "loup", T0).unwrap();
    fx.exec
        .on("gh auth token -u loup", Ran::ok("gho_loup\n".to_owned()));
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(
        fx.exec.tokens(&format!("repos/{MERGE_REPO}/pulls/5/merge")),
        [Some("gho_loup".to_owned())],
        "merged once, as the host's own user"
    );
    assert!(
        fx.exec.calls("gh auth token -u alice").is_empty(),
        "another person's account is never read for it"
    );
    assert_eq!(
        fx.exec
            .tokens(&format!("--include repos/{MERGE_REPO}/pulls/5"))
            .first(),
        Some(&Some("ghs_app".to_owned())),
        "the reads stay the App's"
    );
    assert_eq!(
        merge_slot_now(&fx).note.as_deref(),
        Some("landing: merged as eeeeeee")
    );
    let line: String = fx
        .db()
        .conn()
        .query_row(
            "SELECT text FROM ticket_history WHERE workspace=?1 AND slug='fix' AND kind='pr_merged'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        line.contains("merged past its base branch policy as gh account loup")
            && line.contains("the required review was skipped"),
        "{line}"
    );
    assert_eq!(told(&fx, "Orch"), Vec::<String>::new(), "nothing to raise");
}

#[tokio::test]
async fn without_the_hosts_own_github_user_a_policy_blocked_merge_is_refused_never_tried_as_anyone_else()
 {
    let mut fx = Fx::new();
    let _app = called_under_off(&mut fx);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert!(
        merges(&fx).is_empty(),
        "no merge tried, as the App or as alice"
    );
    assert_eq!(
        fx.exec.calls("gh auth token -u alice"),
        Vec::<String>::new()
    );
    assert_eq!(merge_slot_now(&fx).state, SlotState::Called);
    let orch = told(&fx, "Orch");
    assert_eq!(orch.len(), 1, "{orch:?}");
    assert!(
        orch[0].contains("only as the person who runs it") && orch[0].contains("github.user"),
        "{orch:?}"
    );
}
