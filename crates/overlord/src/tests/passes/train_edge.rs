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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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
        SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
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

/// Interleave another writer at the response boundary, without sleeps or a real GitHub request.
struct DuringCall<F> {
    script: Arc<Script>,
    command: String,
    change: Mutex<Option<F>>,
}

impl<F> std::fmt::Debug for DuringCall<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DuringCall").finish_non_exhaustive()
    }
}

impl<F: FnOnce() + Send> Exec for DuringCall<F> {
    fn run(&self, call: &Call) -> Ran {
        let reply = self.script.run(call);
        if call.argv.join(" ").contains(&self.command)
            && let Some(change) = self.change.lock().unwrap().take()
        {
            change();
        }
        reply
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

async fn settle_with_interleaving(
    fx: &Fx,
    command: String,
    change: impl FnOnce() + Send + 'static,
) {
    let exec = Arc::new(DuringCall {
        script: Arc::clone(&fx.exec),
        command,
        change: Mutex::new(Some(change)),
    });
    SlotsPass::new(exec).run(&fx.swarm).await.unwrap();
}

fn merging_train(fx: &Fx, carried_head: &str) {
    train_of_two(fx, "called");
    on_pr(fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(fx, 5, "OPEN", carried_head, None);
    on_pr(fx, 6, "CLOSED", HEAD_B, None);
    fx.exec.on("compare/", Ran::ok("ahead"));
    fx.exec.on("gh pr close", Ran::ok(""));
}

fn reattach_carriage(s: &Swarm, head: &str) {
    crate::merge::slots::attach(
        &s.db(),
        KEY,
        2,
        &crate::merge::facts::HeadOf {
            repo: MERGE_REPO,
            pr: 5,
            base: "main",
            sha: head,
        },
        T0 + 1.0,
    )
    .unwrap();
}

fn assert_carriage_not_settled(fx: &Fx) {
    assert_eq!(member_heads(fx), vec![(5, HEAD_A.to_owned())]);
    assert_eq!(
        crate::merge::train::landed_of_slot(&fx.db(), KEY, 2).unwrap(),
        None
    );
    assert!(
        events_of(fx, 5)
            .iter()
            .all(|(kind, _)| kind != "merged-in-train" && kind != "left-behind")
    );
}

#[tokio::test]
async fn reattachment_during_comparison_blocks_both_close_and_left_behind() {
    for (compared_head, new_head, answer) in
        [(HEAD_A, HEAD_C, "ahead"), (HEAD_C, HEAD_B, "diverged")]
    {
        let fx = Fx::new();
        merging_train(&fx, compared_head);
        let compare = format!("compare/{compared_head}...");
        fx.exec.on(&compare, Ran::ok(answer));
        patches_differ(&fx);
        let s = fx.swarm.clone();
        settle_with_interleaving(&fx, compare, move || reattach_carriage(&s, new_head)).await;

        let slot = slot_with_pr(&fx, 5);
        assert_eq!(
            (slot.state, slot.head_sha.as_str()),
            (SlotState::Preparing, new_head)
        );
        none(&fx.exec.calls("gh pr close 5 "));
        assert_carriage_not_settled(&fx);
    }
}

#[tokio::test]
async fn a_comparison_cannot_close_a_reincarnated_carriage_of_the_same_pr_and_head() {
    let fx = Fx::new();
    merging_train(&fx, HEAD_A);
    let s = fx.swarm.clone();
    settle_with_interleaving(&fx, format!("compare/{HEAD_A}..."), move || {
        // The replacement has the same train, slot, PR, position and head.
        s.db()
            .conn()
            .execute(
                "UPDATE merge_train_member SET added_ts=added_ts+1 WHERE workspace=?1 AND slot_no=2",
                [KEY],
            )
            .unwrap();
    })
    .await;

    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    none(&fx.exec.calls("gh pr close 5 "));
    assert_carriage_not_settled(&fx);
}

#[tokio::test]
async fn a_remote_only_push_during_comparison_is_reconsidered_next_round() {
    let fx = Fx::new();
    merging_train(&fx, HEAD_A);
    let remote = Arc::clone(&fx.exec);
    settle_with_interleaving(&fx, format!("compare/{HEAD_A}..."), move || {
        remote.on(
            "gh pr view 5 --repo",
            Ran::ok(
                json!({
                    "state": "OPEN", "headRefOid": HEAD_C, "baseRefName": "main",
                    "headRefName": "pr-5", "title": "fix: pull request 5",
                })
                .to_string(),
            ),
        );
    })
    .await;

    none(&fx.exec.calls("gh pr close 5 "));
    assert_carriage_not_settled(&fx);

    fx.exec
        .on(&format!("compare/{HEAD_C}..."), Ran::ok("diverged"));
    patches_differ(&fx);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let slot = slot_with_pr(&fx, 5);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_C)
    );
    none(&fx.exec.calls("gh pr close 5 "));
    none(&member_heads(&fx));
}

#[tokio::test]
async fn a_replacement_repository_pr_cannot_settle_a_carriage() {
    for replaced in ["train", "carriage", "final-read"] {
        let fx = Fx::new();
        merging_train(&fx, HEAD_A);
        // Keep the train out of the ordinary live-slot pass: this is settlement of an ended train.
        fx.sql("UPDATE merge_slot SET state='expired' WHERE slot_no=1");
        fx.sql(&format!(
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
             VALUES ('{KEY}', 1, {T0}, 'merge-pr-destination', 'id:77'),
                    ('{KEY}', 2, {T0}, 'merge-pr-destination', 'id:77')"
        ));
        fx.exec.on(
            "gh api repositories/77",
            Ran::ok(json!({ "full_name": MERGE_REPO }).to_string()),
        );
        fx.exec.on(&format!("repo-id {MERGE_REPO}"), Ran::ok("77"));

        let replace_pr = |exec: &Script, pr, state| {
            exec.on(
                &format!("gh pr view {pr} --repo"),
                Ran::ok(
                    json!({
                        "state": state, "headRefOid": HEAD_A, "baseRefName": "main",
                        "headRefName": format!("pr-{pr}"), "mergeCommit": { "oid": "m30" },
                        "baseRepositoryId": 88,
                    })
                    .to_string(),
                ),
            );
        };
        match replaced {
            "train" => replace_pr(&fx.exec, 30, "MERGED"),
            "carriage" => replace_pr(&fx.exec, 5, "MERGED"),
            _ => {}
        }
        let remote = Arc::clone(&fx.exec);
        settle_with_interleaving(&fx, format!("compare/{HEAD_A}..."), move || {
            if replaced == "final-read" {
                replace_pr(&remote, 5, "OPEN");
            }
        })
        .await;

        assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready, "{replaced}");
        assert_eq!(
            crate::merge::train::landed_of_slot(&fx.db(), KEY, 2).unwrap(),
            None,
            "{replaced}"
        );
        none(&fx.exec.calls("gh pr close 5 "));
    }
}

#[tokio::test]
async fn a_carriage_is_closed_at_its_original_repositorys_new_name() {
    let fx = Fx::new();
    merging_train(&fx, HEAD_A);
    fx.sql("UPDATE merge_slot SET state='expired' WHERE slot_no=1");
    fx.sql(&format!(
        "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
         VALUES ('{KEY}', 1, {T0}, 'merge-pr-destination', 'id:77'),
                ('{KEY}', 2, {T0}, 'merge-pr-destination', 'id:77'),
                ('{KEY}', 3, {T0}, 'merge-pr-destination', 'id:77')"
    ));
    let renamed = "alice-dev/original-minutier";
    fx.exec.on(
        "gh api repositories/77",
        Ran::ok(json!({ "full_name": renamed }).to_string()),
    );
    fx.exec.on(&format!("repo-id {MERGE_REPO}"), Ran::ok("88"));
    fx.exec.on(&format!("repo-id {renamed}"), Ran::ok("77"));

    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();

    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Merged);
    assert_eq!(
        fx.exec
            .calls(&format!("gh pr close 5 --repo {renamed} "))
            .len(),
        1
    );
    none(
        &fx.exec
            .calls(&format!("gh pr close 5 --repo {MERGE_REPO} ")),
    );
}

#[tokio::test]
async fn a_close_response_cannot_settle_a_locally_reattached_revision() {
    let fx = Fx::new();
    merging_train(&fx, HEAD_A);
    let s = fx.swarm.clone();
    settle_with_interleaving(&fx, "gh pr close 5 ".to_owned(), move || {
        reattach_carriage(&s, HEAD_C);
    })
    .await;

    assert_eq!(fx.exec.calls("gh pr close 5 ").len(), 1);
    let slot = slot_with_pr(&fx, 5);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_C)
    );
    assert_carriage_not_settled(&fx);
}

#[test]
fn replaying_a_completed_carriage_settlement_cannot_rewrite_its_landing() {
    let fx = Fx::new();
    train_of_two(&fx, "merged");
    let db = fx.db();
    let m = crate::merge::train::active_members(&db, KEY)
        .unwrap()
        .into_iter()
        .find(|m| m.slot_no == 2)
        .unwrap();
    assert!(crate::merge::train::carried_merged(&db, KEY, &m, "landed", T0).unwrap());
    assert!(!crate::merge::train::carried_merged(&db, KEY, &m, "stale", T0 + 1.0).unwrap());
    assert_eq!(
        crate::merge::train::landed_of_slot(&db, KEY, 2).unwrap(),
        Some((Some(30), "landed".to_owned(), T0))
    );
    drop(db);
    assert_eq!(
        events_of(&fx, 5)
            .iter()
            .filter(|(kind, _)| kind == "merged-in-train")
            .count(),
        1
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
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
           VALUES ('{KEY}', 'fix', '{MERGE_REPO}', 'main', 'feat/late', NULL, 'pending', 'merge-slot', 3, {T0});"
    ));
    crate::merge::train::declare_train(
        &fx.db(),
        KEY,
        &crate::merge::train::NewTrain {
            repo: MERGE_REPO,
            repo_id: 1,
            base: "main",
            driver: "Ann",
            branch: Some("train/fix"),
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
    let pass = || async { SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap() };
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
