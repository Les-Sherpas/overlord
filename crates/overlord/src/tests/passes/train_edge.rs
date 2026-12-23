//! The trains step on the rounds the main scenarios skip: a carried pull request settled outside its train, a head the
//! train already holds, notices a session refuses, a failing close told on its third failure, and rows whose slots
//! are gone.

use super::*;

fn member_heads(fx: &Fx) -> Vec<(i64, String)> {
    crate::merge::train::active_members(&fx.db(), KEY)
        .unwrap()
        .into_iter()
        .map(|m| (m.pr.unwrap_or_default(), m.head_sha))
        .collect()
}

fn told_to(fx: &Fx, who: &str) -> Vec<String> {
    fx.told
        .sent()
        .into_iter()
        .filter(|(to, _)| to == who)
        .map(|(_, text)| text)
        .collect()
}

#[tokio::test]
async fn new_commits_the_train_already_holds_drop_its_members_old_readiness() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "OPEN", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_C, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("compare/", Ran::ok("ahead"));
    train_land_waits(&fx);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(
        member_heads(&fx),
        vec![(5, HEAD_C.to_owned()), (6, HEAD_B.to_owned())]
    );
    assert_eq!(slot_with_pr(&fx, 5).head_sha, HEAD_C);
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Preparing);
    assert!(
        events_of(&fx, 5)
            .iter()
            .any(|e| e == &("carried-head".to_owned(), HEAD_C.to_owned())),
        "{:?}",
        events_of(&fx, 5)
    );
    none(&fx.told.sent());
}

#[tokio::test]
async fn a_carried_pull_request_merged_or_closed_outside_its_open_train_settles_its_slot_and_is_told()
 {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "OPEN", HEAD_A, None);
    on_pr(&fx, 5, "MERGED", HEAD_A, Some("m5"));
    on_pr(&fx, 6, "CLOSED", HEAD_B, None);
    train_land_waits(&fx);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Merged);
    assert_eq!(slot_with_pr(&fx, 6).state, SlotState::Cancelled);
    none(&member_heads(&fx));
    let orchestrator = told_to(&fx, "Orch");
    assert_eq!(orchestrator.len(), 2, "{orchestrator:?}");
    assert!(
        orchestrator.iter().any(|t| t.contains(
            "`alice-dev/minutier#5` was merged outside its train `alice-dev/minutier#30`: its commits are in the base already."
        )),
        "{orchestrator:?}"
    );
    assert!(
        orchestrator
            .iter()
            .any(|t| t.contains("was closed unmerged outside its train")
                && t.contains("`merge_train_drop` leaves it as it is")),
        "{orchestrator:?}"
    );
    // Only the closed one asks the train's session to clean its branch; the merged one needs nothing from it. Each
    // carried slot's holder hears its own pull request settle, as task-link notices.
    let ann = told_to(&fx, "Ann");
    let (links, train): (Vec<&String>, Vec<&String>) =
        ann.iter().partition(|t| t.contains("task link: "));
    assert_eq!(train.len(), 1, "{ann:?}");
    assert!(train[0].contains("closed unmerged outside"), "{ann:?}");
    assert_eq!(links.len(), 1, "{ann:?}");
    assert!(
        links[0].starts_with("[fix] task link: alice-dev/minutier#6 closed"),
        "{ann:?}"
    );
    let bob = told_to(&fx, "Bob");
    assert!(
        bob.iter()
            .any(|t| t.starts_with("[one] task link: every pull request merged")),
        "{bob:?}"
    );
}

#[tokio::test]
async fn a_head_moved_notice_the_sessions_refuse_is_still_recorded_and_not_retried() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    fx.exec.on("compare/", Ran::ok("ahead"));
    fx.exec
        .on(&format!("compare/{HEAD_C}"), Ran::ok("diverged"));
    on_pr(&fx, 30, "OPEN", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_C, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.told.refuse(Some("rpc is down"));
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    none(&fx.told.sent());
    let tries = *fx.told.tries.lock().unwrap();
    assert!(tries > 0, "the notices were tried");
    assert!(
        events_of(&fx, 5)
            .iter()
            .any(|e| e == &("carried-head-moved".to_owned(), HEAD_C.to_owned())),
        "{:?}",
        events_of(&fx, 5)
    );
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(
        *fx.told.tries.lock().unwrap(),
        tries,
        "a recorded head move is not told again"
    );
}

#[tokio::test]
async fn a_repo_with_no_github_accounts_entry_closes_nothing_and_leaves_its_carried_slots_on_the_train()
 {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    crate::store::stored::forget_value(&fx.db(), KEY, "github.accounts").unwrap();
    fx.sql(
        // The stored spelling (step 95); the reads below name it `Acme/app`, so they still prove case-insensitive
        // matching.
        "UPDATE merge_slot SET repo='acme/app'; UPDATE merge_train_member SET repo='acme/app'; UPDATE merge_train SET repo='acme/app'",
    );
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    fx.exec.on("compare/", Ran::ok("ahead"));
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    none(&fx.exec.calls("gh pr close"));
    for pr in [5, 6] {
        let t = newest_slot_of_pr(&fx.db(), KEY, "Acme/app", pr)
            .unwrap()
            .unwrap();
        assert_eq!(t.state, SlotState::Ready, "#{pr}");
    }
    assert_eq!(member_heads(&fx).len(), 2);
}

#[tokio::test]
async fn compatibility_train_closes_the_proven_new_head_without_carrying_old_readiness() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, repo_id, base, branch, pr, state, how, slot_no, seen_ts)
         VALUES ('{KEY}', 'one', '{MERGE_REPO}', 101, 'main', 'pr-5', 5, 'open', 'merge-slot', 2, {T0})"
    ));
    callable::in_label_lane(&fx);
    on_pr(&fx, 6, "CLOSED", HEAD_B, None);
    fx.exec.on("compare/", Ran::ok("ahead"));
    for (pr, head, merged) in [(5, HEAD_C, false), (30, HEAD_A, true)] {
        let path = format!("--include repos/{MERGE_REPO}/pulls/{pr}");
        fx.exec.on(
            &path,
            crate::tests::rest_fake::printed(
                200,
                &json!({
                    "number": pr, "state": if merged { "closed" } else { "open" },
                    "title": "fix: synthetic train", "node_id": format!("PR_train_member_{pr}"),
                    "head": {"ref": format!("pr-{pr}"), "sha": head},
                    "base": {"ref": "main", "sha": "base", "repo": {"id": 101}},
                    "merged_at": merged.then_some("2025-01-01T10:00:00Z"),
                    "merge_commit_sha": merged.then_some("train-landed"),
                })
                .to_string(),
            ),
        );
        fx.exec.on(
            &format!("{path}/files"),
            crate::tests::rest_fake::printed(200, "[]"),
        );
    }
    fx.exec.on(
        "addComment(input:",
        Ran::ok(r#"{"data":{"addComment":{"subject":{"id":"PR_train_member_5"}}}}"#),
    );
    fx.exec.on("closePullRequest(input:", Ran::ok(r#"{"data":{"closePullRequest":{"pullRequest":{"id":"PR_train_member_5","closed":true}}}}"#));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let closes = fx.exec.calls("closePullRequest(input:");
    assert_eq!(closes.len(), 1, "{closes:?}");
    assert!(closes[0].contains("pr=PR_train_member_5"));
    assert_eq!(fx.exec.calls("addComment(input:").len(), 1);
    none(&fx.exec.calls("gh pr close"));
    none(&fx.exec.calls("/pulls/5/merge"));
    let member = slot_with_pr(&fx, 5);
    assert_eq!(member.state, SlotState::Merged);
    assert_eq!(member.head_sha, HEAD_C);
    assert!(events_of(&fx, 5).iter().all(|(kind, _)| kind != "ready"));
}

#[tokio::test]
async fn a_close_that_keeps_failing_is_told_to_the_orchestrator_on_its_third_failure_only() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "CLOSED", HEAD_B, None);
    fx.exec.on("compare/", Ran::ok("ahead"));
    fx.exec.on(
        "gh pr close",
        Ran::code(1).with_err("GraphQL: Resource not accessible"),
    );
    let mut closes_told = Vec::new();
    for _ in 0..5 {
        SlotsPass::compatibility_fixture(fx.exec())
            .run(&fx.swarm)
            .await
            .unwrap();
        closes_told.push(
            told_to(&fx, "Orch")
                .iter()
                .filter(|t| t.contains("merged without GitHub letting overlord close"))
                .count(),
        );
    }
    assert_eq!(closes_told, [0, 0, 1, 1, 1]);
    let told = told_to(&fx, "Orch");
    let text = told
        .iter()
        .find(|t| t.contains("letting overlord close"))
        .unwrap();
    assert!(
        text.contains("`alice-dev/minutier#5`") && text.contains("Resource not accessible"),
        "{text}"
    );
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    assert_eq!(
        events_of(&fx, 5)
            .iter()
            .filter(|(kind, _)| kind == "carried-close-failed")
            .count(),
        5
    );
}

#[tokio::test]
async fn a_carried_slot_cancelled_leaves_its_train_and_a_member_with_no_slot_waits() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    crate::merge::slots::cancel(&fx.db(), KEY, 2, Some("not needed"), T0).unwrap();
    fx.sql(&format!(
        "DELETE FROM merge_slot WHERE pr=6 AND workspace='{KEY}'"
    ));
    on_pr(&fx, 30, "OPEN", HEAD_A, None);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(member_heads(&fx), vec![(0, HEAD_B.to_owned())]);
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Cancelled);
    assert_eq!(
        crate::merge::train::train_of_id(&fx.db(), KEY, 1)
            .unwrap()
            .unwrap()
            .state,
        crate::merge::train::TrainState::Live,
        "a carried slot cancelled leaves its train running"
    );
}

#[tokio::test]
async fn members_of_a_train_whose_slot_is_gone_stay_untouched() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    fx.sql("UPDATE merge_train SET slot_no=NULL; DELETE FROM merge_slot WHERE pr=30");
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(member_heads(&fx).len(), 2);
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    none(&fx.told.sent());
}

/// A train declared from ordered slots carries one before its pull request exists: once that pull request opens on the
/// slot's branch, the next slots round attaches it to the carried slot, which stays on the train, with no
/// `merge_attach` by hand.
#[tokio::test]
async fn a_carried_slot_whose_pull_request_opens_after_the_train_is_declared_attaches_it_on_the_next_round()
 {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    fx.sql(&format!(
        "UPDATE merge_slot SET pr=NULL, head_sha='', state='ordered' WHERE workspace='{KEY}' AND slot_no=3;
         DELETE FROM merge_train_member WHERE workspace='{KEY}';
         DELETE FROM merge_train WHERE workspace='{KEY}';
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
           VALUES ('{KEY}', 'fix', '{MERGE_REPO}', 'main', 'feat/late', NULL, 'pending', 'merge-slot', 3, {T0});"
    ));
    crate::merge::train::declare_train(
        &fx.db(),
        KEY,
        &crate::merge::train::NewTrain {
            repo: MERGE_REPO,
            base: "main",
            driver: "Ann",
            slots: &[2, 3],
            note: None,
        },
        T0,
    )
    .unwrap();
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
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    let pass = || async {
        SlotsPass::compatibility_fixture(fx.exec())
            .run(&fx.swarm)
            .await
            .unwrap();
    };
    pass().await;
    assert_eq!(slot_of_no(&fx.db(), KEY, 3).unwrap().unwrap().pr, None);

    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on(
        &format!("gh pr list --repo {MERGE_REPO} --head feat/late "),
        Ran::ok(
            json!([{
                "number": 6, "state": "OPEN", "title": "fix: pull request 6", "headRefOid": HEAD_B,
                "headRefName": "feat/late", "baseRefName": "main",
            }])
            .to_string(),
        ),
    );
    pass().await;
    let attached = slot_of_no(&fx.db(), KEY, 3).unwrap().unwrap();
    assert_eq!((attached.pr, attached.head_sha.as_str()), (Some(6), HEAD_B));
    assert!(
        crate::merge::train::carrying_slot(&fx.db(), KEY, 3)
            .unwrap()
            .is_some(),
        "the attached slot still rides its train"
    );
    assert!(
        told_to(&fx, "Ann").iter().any(|t| t.contains(&format!(
            "overlord attached `{MERGE_REPO}#6` on {} to slot #3",
            &HEAD_B[..7]
        ))),
        "{:?}",
        fx.told.sent()
    );
}
