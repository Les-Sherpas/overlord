//! Sequenced paths: a repository declares them in `.overlord/merge.toml`; a slot whose head changes one its base changed
//! since the branch point is never sent back to its session: the orchestrator renumbers it at its call, with the one push
//! the guard lets it make, and the land merges the fix-up head once its review approved it.

use super::*;
use crate::merge::land::MERGED;
use crate::merge::renumber::{RENUMBER_ASKED, RENUMBERED, renumber_push_allowed};
use crate::merge::sequenced::{CLAIMED, COLLISION};
use crate::merge::slots::slot_json;
use crate::reviewer::requests::open_merge_request;
use crate::sha::short;

const MIGRATIONS: &str = "crates/db/src/migrations.rs";
/// The newest commit of `main` that changes `MIGRATIONS`.
const BASE_STEP: &str = "dddddddddddddddddddddddddddddddddddddddd";

/// What `main` declares sequenced.
fn declare(fx: &Fx, text: &str) {
    fx.exec.on(
        "contents/.overlord/merge.toml?ref=main",
        Ran::ok(text.to_owned()),
    );
}

/// `head`'s diff against `main` changes `file`, the added line `line`; `main` has nothing `head` lacks.
fn diff(fx: &Fx, head: &str, file: &str, line: &str) {
    fx.exec.on(
        &format!("compare/main...{head}"),
        Ran::ok(format!(
            "diff --git a/{file} b/{file}\nindex 1..2 100644\n--- a/{file}\n+++ b/{file}\n@@ -1,1 +1,2 @@\n ctx\n+{line}\n"
        )),
    );
    fx.exec.on("--jq .behind_by", Ran::ok("0"));
}

/// `main`'s newest commit changing `MIGRATIONS` is `BASE_STEP`, and `head` holds it (`ahead`) or not (`diverged`).
fn base_step(fx: &Fx, head: &str, status: &str) {
    fx.exec.on(
        &format!("commits?sha=main&path={MIGRATIONS}"),
        Ran::ok(BASE_STEP),
    );
    fx.exec.on(
        &format!("compare/{BASE_STEP}...{head} --jq .status"),
        Ran::ok(status),
    );
}

/// `#5` open on `head`, green and up to date with `main`, as both the round's read and the land read it.
fn open_green(fx: &Fx, head: &str, mergeable: &str) {
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "body": "", "headRefOid": head, "headRefName": "fix",
                "baseRefName": "main", "baseRefOid": "cccccccccccccccccccccccccccccccccccccccc",
                "additions": 1, "deletions": 0, "changedFiles": 1, "isDraft": false, "mergeable": mergeable,
                "mergeStateStatus": if mergeable == "CONFLICTING" { "DIRTY" } else { "CLEAN" },
                "statusCheckRollup": [{
                    "name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS",
                    "detailsUrl": "https://ci.example/run/9",
                }],
            })
            .to_string(),
        ),
    );
    fx.exec.on("--jq .behind_by", Ran::ok("0"));
    fx.exec.on("branches/main --jq", Ran::ok(""));
}

/// `#5` approved on `head` by its reviewer `Rev`.
fn approve(fx: &Fx, head: &str, at: f64) {
    fx.sql(&format!(
        "UPDATE merge_slot SET reviewer='Rev' WHERE pr=5;
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 5, '{head}', 'Rev', 'approved', 'ok', {at});"
    ));
}

fn told(fx: &Fx, who: &str) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|(to, _)| to == who)
        .map(|sent| body(sent).to_owned())
        .collect()
}

async fn round(fx: &Fx, pass: &mut SlotsPass, at: f64) {
    fx.at(at);
    pass.run(&fx.swarm).await.unwrap();
}

fn ready_to_call() -> String {
    format!(
        "slot #1 ({MERGE_REPO}#5) is ready to call: approved, green on {}. Call it (`merge_call` with `slot`: 1).",
        short(HEAD_A)
    )
}

#[tokio::test]
async fn a_repository_that_declares_nothing_has_no_path_checked_and_its_slot_is_told_callable() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_green(&fx, HEAD_A, "MERGEABLE");
    diff(&fx, HEAD_A, MIGRATIONS, "step 58");
    approve(&fx, HEAD_A, T0);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(told(&fx, "Orch"), [ready_to_call()]);
    none(&fx.exec.calls("commits?sha="));
    assert_eq!(count_events(&fx.db(), KEY, 1, COLLISION).unwrap(), 0);
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
}

#[tokio::test]
async fn a_declared_path_the_base_changed_since_the_branch_point_is_logged_and_never_sent_to_the_session()
 {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_green(&fx, HEAD_A, "MERGEABLE");
    declare(&fx, &format!("sequenced = [\"{MIGRATIONS}\"]"));
    diff(&fx, HEAD_A, MIGRATIONS, "step 58");
    base_step(&fx, HEAD_A, "diverged");
    approve(&fx, HEAD_A, T0);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(
        slot.state,
        SlotState::Ready,
        "never demoted: renumbered at its call"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, COLLISION).unwrap(), 1);
    assert_eq!(
        slot_json(&fx.db(), &slot, T0 + 1.0).unwrap()["migrations"],
        format!("`{MIGRATIONS}` changed on main since its branch point: renumbered at its call")
    );
    none(&told(&fx, "Ann"));
    assert_eq!(told(&fx, "Orch"), [ready_to_call()]);

    round(&fx, &mut pass, T0 + 2.0).await;
    assert_eq!(
        count_events(&fx.db(), KEY, 1, COLLISION).unwrap(),
        1,
        "logged once per head and entry"
    );
}

#[tokio::test]
async fn a_declared_path_whose_base_change_the_branch_holds_is_clear() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_green(&fx, HEAD_A, "MERGEABLE");
    declare(&fx, "sequenced = [\"crates/db/src/\"]");
    diff(&fx, HEAD_A, MIGRATIONS, "step 58");
    fx.exec
        .on("commits?sha=main&path=crates/db/src&", Ran::ok(BASE_STEP));
    fx.exec.on(
        &format!("compare/{BASE_STEP}...{HEAD_A} --jq .status"),
        Ran::ok("ahead"),
    );
    approve(&fx, HEAD_A, T0);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(
        fx.exec.calls("commits?sha=").len(),
        1,
        "a directory entry is read as its path"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, COLLISION).unwrap(), 0);
    assert_eq!(told(&fx, "Orch"), [ready_to_call()]);
}

#[tokio::test]
async fn another_live_slot_changing_the_same_declared_path_is_logged_as_a_claim() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_green(&fx, HEAD_A, "MERGEABLE");
    declare(&fx, &format!("sequenced = [\"{MIGRATIONS}\"]"));
    diff(&fx, HEAD_A, MIGRATIONS, "step 58");
    base_step(&fx, HEAD_A, "ahead");
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts,
                                 phase_ts, updated_ts)
         VALUES ('{KEY}', 2, '{MERGE_REPO}', 6, 'main', 'fix', 'Ann', '{HEAD_B}', 'preparing', {T0}, {T0}, {T0});
         INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 6, '{HEAD_B}', 'p6', '[\"{MIGRATIONS}\"]', 1, {T0});"
    ));
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    assert_eq!(count_events(&fx.db(), KEY, 1, CLAIMED).unwrap(), 1);
    let slot = merge_slot_now(&fx);
    assert_eq!(
        slot_json(&fx.db(), &slot, T0 + 1.0).unwrap()["migrations"],
        format!("`{MIGRATIONS}` also changed by #2")
    );
}

/// The renumber, end to end: the land asks the orchestrator once, the guard opens the slot's branch to it alone, the
/// fix-up head it pushes is adopted and reviewed, and only an approved, green fix-up merges.
#[tokio::test]
async fn a_called_slot_whose_declared_path_collides_is_renumbered_by_the_orchestrator_then_reviewed_then_landed()
 {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    orchestrator(&fx);
    fx.sql(&format!(
        "UPDATE merge_slot SET expires_ts={} WHERE workspace='{KEY}' AND slot_no=1",
        T0 + 3600.0
    ));
    crate::store::stored::store_value(&fx.db(), KEY, "merge.conventional-owners", "", T0).unwrap();
    fx.exec.on(
        &format!("gh api repos/{MERGE_REPO}"),
        Ran::ok(
            json!({ "id": 1, "full_name": MERGE_REPO, "default_branch": "main", "allow_squash_merge": true })
                .to_string(),
        ),
    );
    fx.no_ecluse_file();
    fx.exec.on(
        "git/trees/",
        Ran::ok(
            json!({ "truncated": false, "tree": [
                { "path": "Cargo.toml", "type": "blob" }, { "path": "crates", "type": "tree" },
            ] })
            .to_string(),
        ),
    );
    fx.exec.on(
        &format!("repos/{MERGE_REPO}/pulls/5/merge"),
        Ran::ok(format!(
            "HTTP/2.0 200 OK\nContent-Type: application/json; charset=utf-8\r\n\r\n{}",
            json!({ "sha": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee", "merged": true })
        )),
    );
    // The step the head adds conflicts with the one main took meanwhile.
    open_green(&fx, HEAD_A, "CONFLICTING");
    declare(&fx, &format!("sequenced = [\"{MIGRATIONS}\"]"));
    diff(&fx, HEAD_A, MIGRATIONS, "step 58");
    base_step(&fx, HEAD_A, "diverged");
    approve(&fx, HEAD_A, T0);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let orch = told(&fx, "Orch");
    assert_eq!(orch.len(), 1, "{orch:?}");
    assert!(
        orch[0].starts_with(&format!(
            "slot #1 (`{MERGE_REPO}#5`) is called, but its head aaaaaaa changes `{MIGRATIONS}`, a sequenced path, and \
             main changed it since the branch point: renumber it before it lands."
        )),
        "{orch:?}"
    );
    assert!(
        orch[0].contains(&format!(
            "`git push --force-with-lease=fix:{HEAD_A} origin HEAD:fix`"
        )),
        "{orch:?}"
    );
    // The conflict is never sent back to its session.
    none(&told(&fx, "Ann"));
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Called);
    assert_eq!(
        slot.note.as_deref(),
        Some(
            format!("landing: waiting for the orchestrator to renumber `{MIGRATIONS}` onto main")
                .as_str()
        )
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, RENUMBER_ASKED).unwrap(), 1);
    none(&fx.exec.calls("update-branch"));
    none(&fx.exec.calls("pulls/5/merge"));

    // The guard opens the slot's branch to the orchestrator alone, and no other branch or repository.
    {
        let db = fx.db();
        assert!(renumber_push_allowed(&db, KEY, MERGE_REPO, "fix", Some("Orch")).unwrap());
        assert!(
            renumber_push_allowed(&db, KEY, "ALICE-DEV/Minutier", "fix", Some("Orch")).unwrap()
        );
        assert!(!renumber_push_allowed(&db, KEY, MERGE_REPO, "fix", Some("Ann")).unwrap());
        assert!(!renumber_push_allowed(&db, KEY, MERGE_REPO, "main", Some("Orch")).unwrap());
        assert!(!renumber_push_allowed(&db, KEY, "alice-dev/other", "fix", Some("Orch")).unwrap());
        assert!(!renumber_push_allowed(&db, KEY, MERGE_REPO, "fix", None).unwrap());
    }

    round(&fx, &mut pass, T0 + 2.0).await;
    assert_eq!(told(&fx, "Orch").len(), 1, "asked once per head");

    // The orchestrator rebased on main, renumbered and pushed one fix-up commit.
    open_green(&fx, HEAD_B, "MERGEABLE");
    diff(&fx, HEAD_B, MIGRATIONS, "step 62");
    base_step(&fx, HEAD_B, "ahead");
    round(&fx, &mut pass, T0 + 3.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(
        slot.state,
        SlotState::Called,
        "a renumber is adopted, never a push that sends it back"
    );
    assert_eq!(slot.head_sha, HEAD_B);
    assert_eq!(count_events(&fx.db(), KEY, 1, RENUMBERED).unwrap(), 1);
    assert!(
        open_merge_request(&fx.db(), KEY, MERGE_REPO, 5, HEAD_B)
            .unwrap()
            .is_some(),
        "the fix-up's review is asked while it is called"
    );
    assert_eq!(
        slot.note.as_deref(),
        Some("landing: waiting for the review of the renumber bbbbbbb")
    );
    none(&fx.exec.calls("pulls/5/merge"));
    assert!(
        !renumber_push_allowed(&fx.db(), KEY, MERGE_REPO, "fix", Some("Orch")).unwrap(),
        "the push closes once its head is adopted"
    );
    none(&told(&fx, "Ann"));

    approve(&fx, HEAD_B, T0 + 4.0);
    round(&fx, &mut pass, T0 + 5.0).await;
    assert_eq!(
        merge_slot_now(&fx).note,
        Some("landing: merged as eeeeeee".to_owned())
    );
    assert_eq!(
        fx.exec.calls(&format!("repos/{MERGE_REPO}/pulls/5/merge")),
        [format!(
            "gh api --include -X PUT repos/{MERGE_REPO}/pulls/5/merge -f merge_method=squash -f sha={HEAD_B}"
        )]
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, MERGED).unwrap(), 1);
}
