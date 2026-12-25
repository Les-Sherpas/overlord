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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(
        *fx.told.tries.lock().unwrap(),
        tries,
        "a recorded head move is not told again"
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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts, repo_id)
           VALUES ('{KEY}', 'fix', '{MERGE_REPO}', 'main', 'feat/late', NULL, 'pending', 'merge-slot', 3, {T0}, 1);"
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
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    let pass = || async {
        SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
