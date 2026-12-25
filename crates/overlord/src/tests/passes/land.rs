//! The land: a called slot is merged by overlordd itself, one step per round of the slots pass. A green, up-to-date
//! head merges through the GitHub API; a head behind its base is brought up to date first and merges once the checks
//! on the head GitHub made are green; a conflict and a red check send the slot back to its session, which never merges.

use super::*;
use crate::merge::land::MERGED;

const MERGE_SHA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const BASE_TIP: &str = "cccccccccccccccccccccccccccccccccccccccc";

#[test]
fn an_old_landing_response_cannot_send_back_a_new_call_on_the_same_head() {
    use crate::merge::slots::{CalledChange, change_called};

    let fx = Fx::new();
    merge_slot(&fx, "called");
    let old = merge_slot_now(&fx);
    fx.sql(&format!(
        "UPDATE merge_slot SET called_ts={} WHERE slot_no=1",
        T0 + 1.0,
    ));
    assert!(
        !change_called(
            &fx.db(),
            &old,
            CalledChange::SendBack {
                note: "old conflict"
            },
            T0 + 2.0,
        )
        .unwrap()
    );
    let current = merge_slot_now(&fx);
    assert_eq!(current.state, SlotState::Called);
    assert_eq!(current.called_ts, Some(T0 + 1.0));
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

/// An independent prior direct merge, used as the production upgrade's positive legacy-route evidence.
fn prior_native_merge(fx: &Fx) {
    fx.sql(&format!(
        "UPDATE task_links SET repo_id=1 WHERE slot_no=1;
         INSERT INTO merge_slot (workspace,slot_no,repo,base,pr,slug,session,head_sha,state,ordered_ts,updated_ts)
           VALUES ('{KEY}',2,'{MERGE_REPO}','main',4,'fix','Ann','{HEAD_B}','merged',{T0},{T0});
         INSERT INTO task_links (workspace,slug,repo,base,branch,pr,state,how,slot_no,seen_ts,repo_id,merge_sha)
           VALUES ('{KEY}','fix','{MERGE_REPO}','main','old',4,'merged','merge-slot',2,{T0},1,'{BASE_TIP}');
         INSERT INTO merge_event (workspace,slot_no,ts,kind,detail)
           VALUES ('{KEY}',2,{T0},'land-merged','{BASE_TIP}');"
    ));
}

pub(super) fn immutable_pr(fx: &Fx, repo_id: i64, node: &str) {
    fx.exec.on(
        &format!("--include repos/{MERGE_REPO}/pulls/5"),
        crate::tests::rest_fake::printed(
            200,
            &json!({
                "number": 5, "node_id": node, "state": "open", "title": "fix: x", "labels": [],
                "head": {"ref": "fix", "sha": HEAD_A},
                "base": {"ref": "main", "sha": BASE_TIP, "repo": {"id": repo_id}},
                "mergeable": true, "mergeable_state": "clean", "changed_files": 1, "additions": 1
            })
            .to_string(),
        ),
    );
    fx.exec.on(
        &format!("--include repos/{MERGE_REPO}/pulls/5/files"),
        crate::tests::rest_fake::printed(200, r#"[{"filename":"src/a.rs"}]"#),
    );
}

#[tokio::test]
async fn upgrade_keeps_legacy_route_but_registered_strict_lane_never_falls_back_to_it() {
    use crate::merge::execution::{
        authority,
        contract::{BranchRef, Forge, LaneKey, RepoId, Selection},
    };

    let fx = Fx::new();
    called(&fx);
    prior_native_merge(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    immutable_pr(&fx, 1, "PR_verified");
    fx.exec.on(
        "mergePullRequest(input:",
        Ran::ok(
            json!({
                "data": {"mergePullRequest": {"pullRequest": {
                    "id": "PR_verified", "merged": true, "mergeCommit": {"oid": MERGE_SHA}
                }}}
            })
            .to_string(),
        ),
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    let writes = fx.exec.calls("mergePullRequest(input:");
    assert_eq!(writes.len(), 1);
    assert!(writes[0].ends_with(&format!(
        " -f pr=PR_verified -f head={HEAD_A} -f method=SQUASH"
    )));
    assert!(!writes[0].contains(MERGE_REPO));
    assert_eq!(count_events(&fx.db(), KEY, 1, MERGED).unwrap(), 1);
    none(&merges(&fx));
    let key = LaneKey {
        forge: Forge::GitHub,
        repo: RepoId::parse(1).unwrap(),
        target: BranchRef::from_branch("main").unwrap(),
    };
    assert!(matches!(
        authority::status(&fx.db(), &key).unwrap().unwrap().phase,
        authority::Phase::Compatibility { .. }
    ));
    authority::select(&fx.db(), &key, Selection::Default, 1_800_000_001).unwrap();
    // A restart and the same authenticated legacy config cannot turn the explicit strict lane back into legacy.
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 2.0).await;
    assert_eq!(fx.exec.calls("mergePullRequest(input:"), writes);
    none(&merges(&fx));
    none(&fx.exec.calls("update-branch"));
    none(&fx.exec.calls("/labels"));
    let status = authority::status(&fx.db(), &key).unwrap().unwrap();
    assert_eq!(
        status.description(),
        "Overlord selected as default; waiting to fence old owner Overlord"
    );
}

/// GitHub merges `PR_verified` on `HEAD_A` as [`MERGE_SHA`] when asked.
fn merge_accepted(fx: &Fx) {
    immutable_pr(fx, 1, "PR_verified");
    fx.exec.on(
        "mergePullRequest(input:",
        Ran::ok(
            json!({
                "data": {"mergePullRequest": {"pullRequest": {
                    "id": "PR_verified", "merged": true, "mergeCommit": {"oid": MERGE_SHA}
                }}}
            })
            .to_string(),
        ),
    );
}

/// A repository Overlord has never merged on lands its first called slot through the native route instead of
/// waiting for proof that no provider can give.
#[tokio::test]
async fn a_repository_overlord_never_merged_on_lands_its_first_called_slot_natively() {
    let fx = Fx::new();
    called(&fx);
    fx.sql("UPDATE task_links SET repo_id=1 WHERE slot_no=1");
    merge_accepted(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let writes = fx.exec.calls("mergePullRequest(input:");
    assert_eq!(writes.len(), 1, "{:?}", merge_slot_now(&fx).note);
    assert!(writes[0].ends_with(&format!(
        " -f pr=PR_verified -f head={HEAD_A} -f method=SQUASH"
    )));
    none(&merges(&fx));
    assert_eq!(count_events(&fx.db(), KEY, 1, MERGED).unwrap(), 1);
    assert_eq!(
        merge_slot_now(&fx).note.as_deref(),
        Some("landing: merged as eeeeeee")
    );
    let slot = merge_slot_now(&fx);
    let status = crate::merge::slots::slot_json(&fx.db(), &slot, T0 + 1.0).unwrap();
    assert_eq!(
        status["execution_status"],
        "Overlord · existing compatibility route (not a strict grant)"
    );
}

#[tokio::test]
async fn native_compatibility_refuses_a_name_reused_by_another_repo() {
    let fx = Fx::new();
    called(&fx);
    prior_native_merge(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    immutable_pr(&fx, 2, "PR_other_repo");
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    none(&fx.exec.calls("mergePullRequest(input:"));
    none(&merges(&fx));
    assert_eq!(count_events(&fx.db(), KEY, 1, MERGED).unwrap(), 0);
    assert!(
        merge_slot_now(&fx)
            .note
            .as_deref()
            .is_some_and(|note| note.contains("did not prove repository 1"))
    );
}

#[tokio::test]
async fn native_compatibility_refuses_an_update_without_an_immutable_pr_head_guard() {
    let fx = Fx::new();
    called(&fx);
    prior_native_merge(&fx);
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "BEHIND",
        &[("pr / rust", Some("SUCCESS"))],
    );
    immutable_pr(&fx, 1, "PR_verified");
    behind(&fx, 1);
    let original_deadline = merge_slot_now(&fx).expires_ts;
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    round(&fx, &mut pass, T0 + 2.0).await;

    none(&fx.exec.calls("update-branch"));
    none(&fx.exec.calls("updatePullRequestBranch"));
    let notices = told(&fx, "Ann");
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("rerun required CI, and record owner review on the new exact head")
    );
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.expires_ts, original_deadline);
    assert!(
        slot.note
            .as_deref()
            .is_some_and(|note| note.contains("expected PR-head guard"))
    );
}

#[tokio::test]
/// A lane with no recorded owner takes the native compatibility route once its pull request is open, but its check
/// still gates the merge: no merge, branch update or label write goes out while the pull request is not ready.
async fn native_execution_never_uses_legacy_rest_on_missing_lane_data() {
    let fx = Fx::new();
    called(&fx);
    fx.sql("UPDATE task_links SET repo_id=1 WHERE slot_no=1");
    open(
        &fx,
        HEAD_A,
        "MERGEABLE",
        "CLEAN",
        &[("pr / rust", Some("SUCCESS"))],
    );
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    none(&merges(&fx));
    none(&fx.exec.calls("update-branch"));
    none(&fx.exec.calls("/labels"));
    let slot = merge_slot_now(&fx);
    let status = crate::merge::slots::slot_json(&fx.db(), &slot, T0 + 1.0).unwrap();
    assert_eq!(
        status["execution_status"],
        "Overlord · existing compatibility route (not a strict grant)"
    );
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
