//! The land: a called slot is merged by overlordd itself, one step per round of the slots pass. A green, up-to-date
//! head merges through the GitHub API; a head behind its base is brought up to date first and merges once the checks
//! on the head GitHub made are green; a conflict and a red check send the slot back to its session, which never merges.

use super::*;
use crate::merge::land::{ADOPTED, DEQUEUED, ENQUEUED, MERGED, SENT_BACK, UPDATED};

const MERGE_SHA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const BASE_TIP: &str = "cccccccccccccccccccccccccccccccccccccccc";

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
    repo_is(fx, json!({}));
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
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/pulls/5/merge"),
        Ran::ok(json!({ "sha": MERGE_SHA, "merged": true }).to_string()),
    );
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/pulls/5/update-branch"),
        Ran::ok(json!({ "message": "Updating pull request branch." }).to_string()),
    );
}

/// `MERGE_REPO`'s settings, a squash repository with `extra`'s fields, and the tree that keeps it: the settings' rule
/// names every `gh api repos/<repo>…` read, so the tree's rule goes ahead of it.
fn repo_is(fx: &Fx, extra: Value) {
    let mut settings = json!({
        "id": 1, "full_name": MERGE_REPO, "default_branch": "main", "allow_squash_merge": true,
    });
    if let (Some(s), Value::Object(e)) = (settings.as_object_mut(), extra) {
        s.extend(e);
    }
    fx.exec.on(
        &format!("gh api repos/{MERGE_REPO}"),
        Ran::ok(settings.to_string()),
    );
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
            "gh api -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_A}"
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
                "isDraft": false, "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "statusCheckRollup": [],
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
            "gh api -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_A} \
             -f commit_title=feat(merge): land (#5) \
             -f commit_message=BEGIN_NESTED_COMMIT\nfix(db): step 99 (#5)\nEND_NESTED_COMMIT"
        )]
    );
}

#[tokio::test]
async fn a_branch_behind_its_base_is_updated_then_lands_once_the_new_heads_checks_are_green() {
    let fx = Fx::new();
    called(&fx);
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

    assert_eq!(
        fx.exec.calls("update-branch"),
        [format!(
            "gh api -X PUT repos/{MERGE_REPO}/pulls/5/update-branch -f expected_head_sha={HEAD_A}"
        )]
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

    // GitHub merged main into the branch: HEAD_B, whose first parent is HEAD_A. Its checks run.
    fx.exec.on(
        &format!("commits/{HEAD_B}"),
        Ran::ok(format!("{HEAD_A} {BASE_TIP}")),
    );
    open(&fx, HEAD_B, "MERGEABLE", "UNSTABLE", &[("pr / rust", None)]);
    round(&fx, &mut pass, T0 + 60.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Called, HEAD_B),
        "the land's own update is no push"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, ADOPTED).unwrap(), 1);
    assert_eq!(
        slot.note.as_deref(),
        Some("landing: waiting for 1 check on bbbbbbb")
    );
    assert!(merges(&fx).is_empty(), "never merged before its checks");
    assert_eq!(
        fx.exec.calls("update-branch").len(),
        1,
        "updated once per call"
    );

    open(
        &fx,
        HEAD_B,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    round(&fx, &mut pass, T0 + 120.0).await;
    assert_eq!(
        merges(&fx),
        [format!(
            "gh api -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_B}"
        )]
    );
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
             preparing until its session fixes it and marks it ready again; call it then."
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
    assert_eq!(orch.len(), 1, "{orch:?}");
    assert!(
        orch[0].contains("GitHub's branch policy on main blocks its merge")
            && orch[0].contains("`BLOCKED:`"),
        "{orch:?}"
    );
    assert_eq!(told(&fx, "Ann"), Vec::<String>::new());
}

/// `MERGE_REPO` lands through GitHub's merge queue, its squash defaults the pull request's title and description.
fn queue_lane(fx: &Fx) {
    crate::store::stored::store_value(&fx.db(), KEY, "merge.github-queue", MERGE_REPO, T0).unwrap();
    repo_is(
        fx,
        json!({ "squash_merge_commit_title": "PR_TITLE", "squash_merge_commit_message": "PR_BODY" }),
    );
    fx.exec.on(
        "enqueuePullRequest",
        Ran::ok(
            json!({ "data": { "enqueuePullRequest": { "mergeQueueEntry": { "enqueuedAt": "2026-12-14T10:00:00Z" } } } })
                .to_string(),
        ),
    );
    fx.exec.on(
        "dequeuePullRequest",
        Ran::ok(json!({ "data": { "dequeuePullRequest": { "mergeQueueEntry": { "state": "QUEUED" } } } }).to_string()),
    );
    in_queue(fx, None, None);
}

/// `#5` as GitHub's merge queue holds it: its entry `(state, position)` while queued, its last removal `(at, reason)`.
fn in_queue(fx: &Fx, entry: Option<(&str, i64)>, removed: Option<(&str, &str)>) {
    let entry = entry.map_or(
        Value::Null,
        |(state, position)| json!({ "state": state, "position": position }),
    );
    let nodes: Vec<Value> = removed
        .map(|(at, reason)| json!({ "createdAt": at, "reason": reason }))
        .into_iter()
        .collect();
    fx.exec.on(
        "REMOVED_FROM_MERGE_QUEUE_EVENT",
        Ran::ok(
            json!({ "data": { "repository": { "pullRequest": {
                "id": "PR_kw5", "mergeQueueEntry": entry, "timelineItems": { "nodes": nodes },
            } } } })
            .to_string(),
        ),
    );
}

fn enqueues(fx: &Fx) -> Vec<String> {
    fx.exec.calls("enqueuePullRequest")
}

#[tokio::test]
async fn a_queue_lane_enqueues_the_called_head_then_github_merges_it_and_overlord_never_updates_or_merges()
 {
    let fx = Fx::new();
    called(&fx);
    queue_lane(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "BLOCKED",
        &[("pr / rust", Some("SUCCESS"))],
    );
    behind(&fx, 4);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let asked = enqueues(&fx);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("-f id=PR_kw5") && asked[0].contains(&format!("-f head={HEAD_A}")),
        "{asked:?}"
    );
    assert!(merges(&fx).is_empty(), "GitHub's queue merges it");
    assert!(
        fx.exec.calls("update-branch").is_empty(),
        "the queue tests it on the newest base"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, ENQUEUED).unwrap(), 1);
    assert_eq!(
        merge_slot_now(&fx).note.as_deref(),
        Some("landing: aaaaaaa put in GitHub's merge queue")
    );

    // Not shown in the queue yet: waits, never enqueues twice.
    round(&fx, &mut pass, T0 + 30.0).await;
    assert_eq!(enqueues(&fx).len(), 1);

    in_queue(&fx, Some(("AWAITING_CHECKS", 0)), None);
    round(&fx, &mut pass, T0 + 3000.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(
        slot.note.as_deref(),
        Some("landing: aaaaaaa is in GitHub's merge queue at position 1: awaiting checks")
    );
    assert_eq!(
        slot.expires_ts,
        Some(T0 + 3000.0 + 20.0 * 60.0),
        "GitHub decides when: the call stays alive"
    );
    round(&fx, &mut pass, T0 + 3000.0 + 1000.0).await;
    assert_eq!(
        merge_slot_now(&fx).state,
        SlotState::Called,
        "never expires while queued"
    );

    assert!(
        told(&fx, "Ann").is_empty(),
        "the session is never asked to merge"
    );

    fx.exec.on("gh pr view", merged_on_head_a(MERGE_SHA));
    round(&fx, &mut pass, T0 + 5000.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Merged);
    assert_eq!(enqueues(&fx).len(), 1);
}

#[tokio::test]
async fn a_head_github_removes_from_its_queue_goes_back_to_its_session_with_githubs_reason() {
    let fx = Fx::new();
    called(&fx);
    queue_lane(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "BLOCKED",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(enqueues(&fx).len(), 1);

    in_queue(
        &fx,
        None,
        Some(("2026-12-14T10:09:00Z", "The merge group failed: pr / rust")),
    );
    round(&fx, &mut pass, T0 + 600.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(
        slot.note.as_deref(),
        Some(
            "sent back from its land: GitHub removed it from its merge queue: The merge group failed: pr / rust"
        )
    );
    let ann = told(&fx, "Ann");
    assert_eq!(ann.len(), 1, "{ann:?}");
    assert!(
        ann[0].starts_with(
            "slot #1 came back from its land: GitHub removed its pull request from its merge queue (The merge group \
             failed: pr / rust)."
        ),
        "{ann:?}"
    );
    assert_eq!(
        enqueues(&fx).len(),
        1,
        "a removed head is never enqueued again by itself"
    );
}

#[tokio::test]
async fn a_queue_squash_under_conventional_owners_needs_the_repos_title_and_body_defaults_and_carries_its_changelog_in_the_body()
 {
    let fx = Fx::new();
    called(&fx);
    queue_lane(&fx);
    crate::store::stored::store_value(&fx.db(), KEY, "merge.conventional-owners", "alice-dev", T0)
        .unwrap();
    repo_is(
        &fx,
        json!({
            "squash_merge_commit_title": "COMMIT_OR_PR_TITLE", "squash_merge_commit_message": "COMMIT_MESSAGES",
        }),
    );
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "feat(merge): queue", "body": "Ticket: fix\nChangelog: fix(db): step 99",
                "headRefOid": HEAD_A, "headRefName": "fix", "baseRefName": "main", "baseRefOid": BASE_TIP,
                "isDraft": false, "mergeable": "MERGEABLE", "mergeStateStatus": "BLOCKED", "statusCheckRollup": [],
                "additions": 1, "deletions": 0, "changedFiles": 1,
            })
            .to_string(),
        ),
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert!(
        enqueues(&fx).is_empty(),
        "GitHub would squash with the commit messages"
    );
    let orch = told(&fx, "Orch");
    assert_eq!(orch.len(), 1, "{orch:?}");
    assert!(
        orch[0]
            .contains("squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY"),
        "{orch:?}"
    );

    queue_lane(&fx);
    fx.exec.on(
        &format!("-X PATCH repos/{MERGE_REPO}/pulls/5"),
        Ran::ok("{}"),
    );
    round(&fx, &mut pass, T0 + 60.0).await;
    assert_eq!(
        fx.exec.calls("-X PATCH"),
        [format!(
            "gh api -X PATCH repos/{MERGE_REPO}/pulls/5 -f body=Ticket: fix\nChangelog: fix(db): step 99\n\n\
             BEGIN_NESTED_COMMIT\nfix(db): step 99 (#5)\nEND_NESTED_COMMIT"
        )]
    );
    assert_eq!(enqueues(&fx).len(), 1);
}

#[tokio::test]
async fn a_revoked_call_takes_its_pull_request_out_of_githubs_queue() {
    let fx = Fx::new();
    called(&fx);
    queue_lane(&fx);
    in_queue(&fx, Some(("QUEUED", 2)), None);
    let slot = crate::merge::slots::revoke(&fx.db(), KEY, 1, "stuck", T0 + 10.0).unwrap();
    let taken = crate::merge::land::dequeue_ended(
        &fx.swarm.db,
        &fx.exec(),
        &slot,
        "its call was revoked",
        T0 + 10.0,
    )
    .await
    .unwrap();
    assert!(taken);
    assert_eq!(fx.exec.calls("dequeuePullRequest").len(), 1);
    assert_eq!(count_events(&fx.db(), KEY, 1, DEQUEUED).unwrap(), 1);

    in_queue(&fx, None, None);
    let again =
        crate::merge::land::dequeue_ended(&fx.swarm.db, &fx.exec(), &slot, "again", T0 + 20.0)
            .await
            .unwrap();
    assert!(!again, "a pull request no longer queued is left alone");
    crate::store::stored::store_value(&fx.db(), KEY, "merge.github-queue", "", T0).unwrap();
    in_queue(&fx, Some(("QUEUED", 0)), None);
    let off = crate::merge::land::dequeue_ended(&fx.swarm.db, &fx.exec(), &slot, "off", T0 + 30.0)
        .await
        .unwrap();
    assert!(!off, "a repository off the queue lane is never touched");
    assert_eq!(fx.exec.calls("dequeuePullRequest").len(), 1);
}
