//! A slot that becomes callable tells the orchestrator once per head, and one left uncalled on a free base is chased:
//! a nudge after ten minutes. Under `merge.auto-merge: ask` the user is asked through the main session's `go` question.

use super::*;
use crate::lenses::questions::{Question, QuestionKind};
use crate::sha::short;
use crate::store::asks::{AskKind, pending_asks};

/// The callable windows as the pass reads them, in seconds: the settings' defaults, which this fixture stores nothing
/// for.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds"
)]
const NUDGE_AFTER_SECONDS: f64 = crate::config::stored::CALLABLE_NUDGE_SECONDS as f64;

/// `#5` open on `head`, its rust check in `linux` (`SUCCESS`, `PENDING`…) and a docs preview check that failed, which
/// the workspace's `merge.ignored-checks` ignores.
fn open_with_checks(fx: &Fx, head: &str, linux: &str) {
    crate::store::stored::store_value(
        &fx.db(),
        KEY,
        crate::merge::gh::IGNORED_CHECKS,
        "pr / docs-*",
        T0,
    )
    .unwrap();
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN",
                "title": "fix: x",
                "headRefOid": head,
                "headRefName": "fix",
                "baseRefName": "main",
                "baseRefOid": "b".repeat(40),
                "additions": 1,
                "deletions": 0,
                "changedFiles": 1,
                "statusCheckRollup": [
                    {"name": "pr / rust", "status": "COMPLETED", "conclusion": linux},
                    {"name": "pr / docs-preview", "status": "COMPLETED", "conclusion": "FAILURE"},
                ],
            })
            .to_string(),
        ),
    );
}

/// The bodies of the notices the orchestrator `Orch` got, less the `CI red` ones (`ci_red_of`).
pub(super) fn told_orch(fx: &Fx) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|sent| sent.0 == "Orch" && !head(sent).contains(" CI red "))
        .map(|sent| body(sent).to_owned())
        .collect()
}

/// The checks the `CI red` notices `Orch` got name, in order.
fn ci_red_of(fx: &Fx) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|sent| sent.0 == "Orch")
        .filter_map(|sent| {
            head(sent)
                .split_once(" CI red ")
                .map(|(_, rest)| rest.to_owned())
        })
        .collect()
}

pub(super) fn ready_to_call(sha: &str) -> String {
    format!(
        "slot #1 ({MERGE_REPO}#5) is ready to call: green on {}. Call it (`merge_call` with `slot`: 1).",
        short(sha)
    )
}

pub(super) async fn round(fx: &Fx, at: f64) {
    fx.at(at);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
}

/// The main session's open questions asking the user to approve a slot's call.
fn approval_questions(fx: &Fx) -> Vec<Question> {
    pending_asks(&fx.db(), &["Lead".to_owned()])
        .unwrap()
        .into_iter()
        .filter(|a| a.kind == AskKind::Question && a.request.starts_with("merge-call-"))
        .map(|a| serde_json::from_str(&a.html).unwrap())
        .collect()
}

#[tokio::test]
async fn a_ready_green_slot_tells_the_orchestrator_once() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
    round(&fx, T0 + 2.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "told once per head");
}

#[tokio::test]
async fn a_ready_slot_tells_the_orchestrator_once_its_checks_turn_green() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "PENDING");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 3.0).await;
    assert_eq!(told_orch(&fx), Vec::<String>::new(), "its checks still run");
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 4.0).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
}

#[tokio::test]
async fn a_red_slot_tells_nothing() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    open_with_checks(&fx, HEAD_A, "FAILURE");
    round(&fx, T0 + 3.0).await;
    assert_eq!(
        told_orch(&fx),
        [ready_to_call(HEAD_A)],
        "only the green round told it: the red one tells nothing"
    );
    assert_eq!(
        ci_red_of(&fx),
        [format!("{MERGE_REPO}#5 head {HEAD_A}: rust")],
        "the docs preview is among merge.ignored-checks"
    );
}

#[tokio::test]
async fn the_docs_preview_check_gates_once_the_user_empties_the_ignored_checks() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    crate::store::stored::store_value(&fx.db(), KEY, crate::merge::gh::IGNORED_CHECKS, "", T0)
        .unwrap();
    round(&fx, T0 + 1.0).await;
    assert_eq!(
        told_orch(&fx),
        Vec::<String>::new(),
        "its docs preview check failed"
    );
    assert_eq!(
        ci_red_of(&fx),
        [format!("{MERGE_REPO}#5 head {HEAD_A}: docs-preview")]
    );
}

#[tokio::test]
async fn a_callable_notice_nobody_took_is_sent_again_next_round() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    fx.told.refuse(Some("rpc host down"));
    round(&fx, T0 + 1.0).await;
    assert_eq!(fx.told.sent(), Vec::<(String, String)>::new());
    fx.told.refuse(None);
    round(&fx, T0 + 2.0).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
    round(&fx, T0 + 3.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "recorded once it was taken");
}

#[tokio::test]
async fn a_callable_notice_the_main_session_took_for_the_orchestrator_is_not_sent_again() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    fx.told.fail_next("rpc Orch is not running");
    round(&fx, T0 + 1.0).await;
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "Lead");
    assert!(body(&sent[0]).ends_with(&ready_to_call(HEAD_A)), "{sent:?}");
    round(&fx, T0 + 2.0).await;
    assert_eq!(
        fx.told.sent().len(),
        1,
        "the main session was told: recorded"
    );
}

#[tokio::test]
async fn a_slot_whose_head_moved_tells_again_only_once_callable_on_the_new_head() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    // A push: the slot goes back to preparing on HEAD_B, and is not callable there yet.
    open_with_checks(&fx, HEAD_B, "SUCCESS");
    round(&fx, T0 + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    round(&fx, T0 + 3.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[1].contains("head moved"), "{told:?}");
    // Its session marks it ready on HEAD_B told once, on the new head.
    fx.sql("UPDATE merge_slot SET state='ready' WHERE pr=5");
    round(&fx, T0 + 5.0).await;
    round(&fx, T0 + 6.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 3, "{told:?}");
    assert_eq!(told[2], ready_to_call(HEAD_B));
}

#[tokio::test]
async fn a_slot_left_uncalled_is_nudged_once_and_asks_the_user_nothing() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    let told_at = T0 + 1.0;
    round(&fx, told_at).await;
    round(&fx, told_at + NUDGE_AFTER_SECONDS - 1.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "not yet");
    round(&fx, told_at + NUDGE_AFTER_SECONDS).await;
    round(&fx, told_at + NUDGE_AFTER_SECONDS + 60.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 2, "nudged once: {told:?}");
    assert!(
        told[1].starts_with(&format!(
            "slot #1 ({MERGE_REPO}#5) has been ready to call for 10 minutes and its base holds no call: green on \
             {}. Call it now",
            short(HEAD_A)
        )),
        "{told:?}"
    );
    round(&fx, told_at + 20.0 * NUDGE_AFTER_SECONDS).await;
    assert_eq!(told_orch(&fx).len(), 2, "nudged once, never again");
    assert_eq!(approval_questions(&fx), Vec::<Question>::new());
}

#[tokio::test]
async fn a_clean_owner_verdict_restarts_call_notices_after_findings_on_the_same_head() {
    use super::auto_ready::{open_for_gate, self_reviewed};

    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    let told = T0 + 1.0;
    round(&fx, told).await;
    round(&fx, told + NUDGE_AFTER_SECONDS).await;
    assert_eq!(told_orch(&fx).len(), 2);

    self_reviewed(&fx, HEAD_A, 1, told + NUDGE_AFTER_SECONDS + 1.0);
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    self_reviewed(&fx, HEAD_A, 0, told + NUDGE_AFTER_SECONDS + 2.0);
    let ready_again = told + NUDGE_AFTER_SECONDS + 3.0;
    round(&fx, ready_again).await;
    assert_eq!(told_orch(&fx).last(), Some(&ready_to_call(HEAD_A)));
    round(&fx, ready_again + NUDGE_AFTER_SECONDS - 1.0).await;
    let sent = told_orch(&fx).len();
    round(&fx, ready_again + NUDGE_AFTER_SECONDS).await;
    let nudged = told_orch(&fx);
    assert_eq!(nudged.len(), sent + 1);
    assert!(nudged.last().unwrap().contains("has been ready to call"));
}

#[tokio::test]
async fn a_slot_beside_a_call_on_its_base_is_not_nudged_and_counts_idle_from_when_the_base_freed() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.session("Bob");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    // Slot #2 of the same base is called, on files of its own: #1 stays callable beside it.
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, session, created_ts)
         VALUES ('{KEY}', 'other', '', 'Bob', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, called_ts,
                                 expires_ts, phase_ts, updated_ts)
         VALUES ('{KEY}', 2, '{MERGE_REPO}', NULL, 'main', 'other', 'Bob', '{HEAD_B}', 'called', {T0}, {T0},
                 {T0} + 7200, {T0}, {T0})"
    ));
    let told_at = T0 + 1.0;
    round(&fx, told_at).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
    round(&fx, told_at + NUDGE_AFTER_SECONDS + 1.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "its base holds a call");
    // #2's call ends: #1's idle time starts over from then.
    let freed = told_at + NUDGE_AFTER_SECONDS + 2.0;
    fx.sql(&format!(
        "UPDATE merge_slot SET state='expired' WHERE slot_no=2;
         INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES ('{KEY}', 2, {freed}, 'revoked', 'x');"
    ));
    round(&fx, freed + NUDGE_AFTER_SECONDS - 1.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "idle since the base freed");
    round(&fx, freed + NUDGE_AFTER_SECONDS).await;
    assert_eq!(told_orch(&fx).len(), 2);
}

fn set_auto_merge(fx: &Fx, mode: &str) {
    crate::store::stored::store_value(&fx.db(), KEY, "merge.auto-merge", mode, T0).unwrap();
}

#[tokio::test]
async fn under_ask_a_callable_slot_raises_a_go_question_once_and_is_told_to_call_only_when_approved()
 {
    let fx = Fx::new();
    set_auto_merge(&fx, "ask");
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("merge.auto-merge is ask: overlord asked the user")
            && told[0].contains("Do not call it before"),
        "{}",
        told[0]
    );
    let asked = approval_questions(&fx);
    assert_eq!(asked.len(), 1, "one question, in the main session's chat");
    let q = &asked[0];
    assert_eq!(q.id, "merge-call-1");
    assert_eq!(q.title, "Call merge slot #1?");
    let context = q.context.join("\n");
    assert!(context.contains(MERGE_REPO), "{context}");
    assert!(context.contains("`main`"), "{context}");
    assert!(context.contains("no deploy listed"), "{context}");
    let QuestionKind::Go { sets_going, .. } = &q.kind else {
        panic!("not a go question: {q:?}");
    };
    assert!(
        sets_going.contains("`overlord merge approve --slot 1`"),
        "{sets_going}"
    );

    round(&fx, T0 + 2.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "asked once per head");
    assert_eq!(
        approval_questions(&fx).len(),
        1,
        "the question stays while it waits"
    );

    // The user's yes: the slot is callable like under `yes`, the orchestrator is told to call it.
    crate::merge::slots::approve(&fx.db(), KEY, 1, T0 + 3.0).unwrap();
    round(&fx, T0 + 4.0).await;
    assert_eq!(told_orch(&fx).last(), Some(&ready_to_call(HEAD_A)));
    assert_eq!(approval_questions(&fx), Vec::<Question>::new());
}

#[tokio::test]
async fn owner_review_cutover_reasks_a_withdrawn_approval_on_the_same_head() {
    use super::auto_ready::{open_for_gate, self_reviewed};

    let fx = Fx::new();
    set_auto_merge(&fx, "ask");
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert_eq!(approval_questions(&fx).len(), 1);

    crate::daemon::restart::retire_daemon_reviews(&fx.db(), T0 + 2.0).unwrap();
    round(&fx, T0 + 3.0).await;
    assert_eq!(approval_questions(&fx), Vec::<Question>::new());
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);

    self_reviewed(&fx, HEAD_A, 0, T0 + 4.0);
    round(&fx, T0 + 5.0).await;
    assert_eq!(approval_questions(&fx).len(), 1);
    round(&fx, T0 + 6.0).await;
    assert_eq!(approval_questions(&fx).len(), 1);
}

#[tokio::test]
async fn under_ask_the_question_is_withdrawn_once_the_slot_no_longer_waits_for_it() {
    let fx = Fx::new();
    set_auto_merge(&fx, "ask");
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    assert_eq!(approval_questions(&fx).len(), 1);
    // The slot is cancelled: it leaves the plan, its question goes, the card marked withdrawn.
    fx.sql("UPDATE merge_slot SET state='cancelled' WHERE slot_no=1");
    round(&fx, T0 + 2.0).await;
    assert_eq!(approval_questions(&fx), Vec::<Question>::new());
    let last = crate::store::asks::latest_question(&fx.db(), "Lead", "merge-call-1")
        .unwrap()
        .unwrap();
    assert_eq!(last.state, crate::store::asks::AskState::Superseded);
}

#[tokio::test]
async fn under_deploys_ask_a_slot_of_a_repo_that_deploys_raises_the_question_like_under_ask() {
    let fx = Fx::new();
    set_auto_merge(&fx, "deploys-ask");
    crate::store::stored::store_value(&fx.db(), KEY, "merge.deploys", "Alice-Dev/*", T0).unwrap();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(
            "merge.auto-merge is deploys-ask and merge.deploys lists its repository: overlord asked the user"
        ) && told[0].contains("Do not call it before"),
        "{}",
        told[0]
    );
    let asked = approval_questions(&fx);
    assert_eq!(asked.len(), 1, "one question for the user");
    let context = asked[0].context.join("\n");
    assert!(context.contains("a merge there deploys"), "{context}");
}

#[tokio::test]
async fn under_deploys_ask_a_slot_of_a_repo_that_does_not_deploy_is_told_to_call_like_under_yes() {
    let fx = Fx::new();
    set_auto_merge(&fx, "deploys-ask");
    crate::store::stored::store_value(
        &fx.db(),
        KEY,
        "merge.deploys",
        "acme/*, alice-dev/other",
        T0,
    )
    .unwrap();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
    assert_eq!(approval_questions(&fx), Vec::<Question>::new());
}

#[tokio::test]
async fn under_no_a_ready_slot_tells_nobody_and_raises_no_question() {
    let fx = Fx::new();
    set_auto_merge(&fx, "no");
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 3.0 * NUDGE_AFTER_SECONDS).await;
    assert_eq!(told_orch(&fx), Vec::<String>::new());
    assert_eq!(approval_questions(&fx), Vec::<Question>::new());
}
