//! overlordd marks a slot ready itself once its head is approved (or low-risk, where that merges before review) and passes
//! the ready gate, whatever its session does; a held slot, a red or running check, a conflict and a head the land sent back never are.

use super::callable::{
    added_labels, app_installed, approve, github_takes_reviews_and_labels, in_label_lane,
    ready_to_call, round, told_orch,
};
use super::*;

/// `#5` open on `head`, its rust check concluded `rust` (`SUCCESS`, `FAILURE`; `IN_PROGRESS` while running) and GitHub
/// saying `mergeable` (`MERGEABLE`, `CONFLICTING`); `main` requires no check and the head keeps the repository's tree.
fn open_for_gate(fx: &Fx, head: &str, rust: &str, mergeable: &str) {
    let (status, conclusion) = match rust {
        "IN_PROGRESS" => ("IN_PROGRESS", ""),
        done => ("COMPLETED", done),
    };
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "headRefOid": head, "headRefName": "fix",
                "baseRefName": "main", "baseRefOid": "b".repeat(40), "mergeable": mergeable,
                "additions": 1, "deletions": 0, "changedFiles": 1,
                "statusCheckRollup": [{"name": "pr / rust", "status": status, "conclusion": conclusion}],
            })
            .to_string(),
        ),
    );
    fx.exec.on(
        "git/trees/",
        Ran::ok(
            json!({"truncated": false, "tree": [{"path": "src/a.rs", "type": "blob"}]}).to_string(),
        ),
    );
    fx.exec.on("branches/main --jq", Ran::ok(""));
}

/// The `overlord marked slot #1 … ready` notices the slot's holder `Ann` was sent.
fn auto_ready_notices(fx: &Fx) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|n| n.0 == "Ann" && body(n).starts_with("overlord marked slot #1 "))
        .map(|n| body(n).to_owned())
        .collect()
}

fn auto_readies(fx: &Fx) -> i64 {
    count_events(&fx.db(), KEY, 1, "ready-auto").unwrap()
}

#[tokio::test]
async fn an_approved_green_slot_whose_session_never_acts_is_ready_and_its_holder_told_once() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(
        (
            auto_readies(&fx),
            count_events(&fx.db(), KEY, 1, "ready").unwrap()
        ),
        (1, 1),
        "the session's own `ready` transition, logged `ready-auto` beside it"
    );
    let told = auto_ready_notices(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("`hold: true`"), "{}", told[0]);
    assert_eq!(
        told_orch(&fx),
        [ready_to_call(HEAD_A)],
        "callable the same round"
    );
    round(&fx, T0 + 2.0).await;
    assert_eq!((auto_readies(&fx), auto_ready_notices(&fx).len()), (1, 1));
}

#[tokio::test]
async fn an_approved_green_slot_of_the_label_lane_is_ready_and_labelled_the_same_round() {
    let mut fx = Fx::new();
    let _app = app_installed(&mut fx);
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    in_label_lane(&fx);
    github_takes_reviews_and_labels(&fx, "");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    let added = added_labels(&fx);
    assert_eq!(added.len(), 1, "{added:?}");
    assert!(added[0].contains("labels[]=queue"), "{added:?}");
}

#[tokio::test]
async fn a_held_slot_is_never_marked_ready() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    fx.sql("UPDATE merge_slot SET hold_reason='the release waits for #331' WHERE slot_no=1");
    approve(&fx, HEAD_A, T0);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert_eq!(auto_readies(&fx), 0);
}

#[tokio::test]
async fn a_red_or_running_check_or_a_conflict_never_makes_a_slot_ready() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    approve(&fx, HEAD_A, T0);
    for (at, rust, mergeable) in [
        (1.0, "FAILURE", "MERGEABLE"),
        (2.0, "IN_PROGRESS", "MERGEABLE"),
        (3.0, "SUCCESS", "CONFLICTING"),
    ] {
        open_for_gate(&fx, HEAD_A, rust, mergeable);
        round(&fx, T0 + at).await;
        assert_eq!(
            merge_slot_now(&fx).state,
            SlotState::Preparing,
            "{rust} {mergeable}"
        );
    }
    assert_eq!(auto_readies(&fx), 0);
}

#[tokio::test]
async fn an_unapproved_head_is_never_marked_ready() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
}

#[tokio::test]
async fn a_push_after_auto_ready_drops_ready_and_readies_the_new_head_only_once_approved_and_green()
{
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    approve(&fx, HEAD_A, T0);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);

    open_for_gate(&fx, HEAD_B, "IN_PROGRESS", "MERGEABLE");
    round(&fx, T0 + 2.0).await;
    let moved = merge_slot_now(&fx);
    assert_eq!(
        (moved.state, moved.head_sha.as_str()),
        (SlotState::Preparing, HEAD_B)
    );
    approve(&fx, HEAD_B, T0 + 3.0);
    round(&fx, T0 + 4.0).await;
    assert_eq!(
        merge_slot_now(&fx).state,
        SlotState::Preparing,
        "approved, its checks still run"
    );
    open_for_gate(&fx, HEAD_B, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 5.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(auto_readies(&fx), 2);
}

#[tokio::test]
async fn a_head_the_land_sent_back_is_left_to_its_session() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    approve(&fx, HEAD_A, T0);
    crate::merge::slots::event(
        &fx.db(),
        KEY,
        1,
        T0,
        crate::merge::land::SENT_BACK,
        &format!("{HEAD_A} its pull request is a draft"),
    )
    .unwrap();
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
}

/// `#5`'s head `HEAD_A` changes only a doc, and its repository merges low-risk heads before their review.
fn low_risk_before_review(fx: &Fx) {
    crate::store::stored::store_value(&fx.db(), KEY, "merge.async_review.repos", MERGE_REPO, T0)
        .unwrap();
    fx.sql(&format!(
        "INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts)
         VALUES ('{KEY}', lower('{MERGE_REPO}'), 5, '{HEAD_A}', 'p1', '[\"docs/design/note.md\"]', 3, {T0})"
    ));
}

#[tokio::test]
async fn a_low_risk_head_is_ready_before_its_review_and_callable() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    low_risk_before_review(&fx);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    let told = auto_ready_notices(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("low-risk"), "{}", told[0]);
}

#[tokio::test]
async fn a_low_risk_head_of_the_label_lane_waits_for_its_verdict() {
    let mut fx = Fx::new();
    let _app = app_installed(&mut fx);
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    low_risk_before_review(&fx);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    in_label_lane(&fx);
    github_takes_reviews_and_labels(&fx, "");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert_eq!(auto_readies(&fx), 0);
}

#[tokio::test]
async fn a_head_touching_guarded_code_waits_for_its_verdict_even_where_low_risk_heads_go_first() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    low_risk_before_review(&fx);
    fx.sql("UPDATE merge_head_facts SET files='[\"crates/overlord/src/merge/slots.rs\"]'");
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
}

/// Les-Sherpas/sherpas-gitops: no workflow, no required check, no check on its base. An approved head no check ran on
/// is ready there, logged `no-ci`; the same head where the repository runs CI waits for its checks.
#[tokio::test]
async fn an_approved_head_no_check_ran_on_is_ready_only_where_its_repository_runs_no_ci() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    approve(&fx, HEAD_A, T0);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "headRefOid": HEAD_A, "headRefName": "fix",
                "baseRefName": "main", "baseRefOid": "b".repeat(40), "mergeable": "MERGEABLE",
                "additions": 1, "deletions": 0, "changedFiles": 1, "statusCheckRollup": [],
            })
            .to_string(),
        ),
    );
    round(&fx, T0 + 1.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);

    fx.exec.on(
        "history(first: $n)",
        Ran::ok(
            json!({ "data": { "repository": {
                "actions": null, "woodpecker": null, "woodpeckerYml": null, "woodpeckerYaml": null,
                "ref": { "target": { "history": { "nodes": [{ "oid": "b".repeat(40), "statusCheckRollup": null }] } } }
            } } })
            .to_string(),
        ),
    );
    round(&fx, T0 + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, "no-ci").unwrap(), 1);
    let told = auto_ready_notices(&fx);
    assert!(told[0].contains("no CI on this repository"), "{told:?}");
}
