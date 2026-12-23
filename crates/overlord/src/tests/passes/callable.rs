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

/// écluse's API, in process at `http://ecluse.test`: answers `GET /v1/queues` with `queues`.
fn fake_ecluse(fx: &Fx, queues: serde_json::Value) -> String {
    fx.world.env.http_routes().serve(
        "http://ecluse.test",
        overlord_core::http::HttpRoute::from_fn(move |_req: http::Request<Vec<u8>>| {
            http::Response::builder()
                .status(200)
                .body(queues.to_string().into_bytes())
                .unwrap()
        }),
    );
    "http://ecluse.test".to_owned()
}

/// overlordd's own GitHub App, installed on `MERGE_REPO`: the identity that labels for écluse. Keep the rig while the
/// test runs.
pub(super) fn app_installed(fx: &mut Fx) -> crate::github_app::daemon::tests::Rig {
    app_installed_at(fx, &["/repos/alice-dev/minutier/installation"])
}

fn app_installed_at(
    fx: &mut Fx,
    installations: &[&'static str],
) -> crate::github_app::daemon::tests::Rig {
    let mut app = crate::github_app::daemon::tests::rig(installations);
    fx.swarm.github = Arc::new(std::mem::replace(
        &mut app.github,
        crate::github_app::daemon::DaemonGithub::none(),
    ));
    app
}

/// GitHub's answer to a label overlordd adds to or takes off `#5` for écluse.
pub(super) fn github_takes_labels(fx: &Fx) {
    fx.exec.on("/issues/5/labels", Ran::ok("[]"));
}

/// The reviews posted on `#5`: none ever, since Overlord posts no GitHub review.
fn posted_reviews(fx: &Fx) -> Vec<String> {
    fx.exec.calls("/pulls/5/reviews")
}

/// One écluse queue on `MERGE_REPO`'s main holding `entries`.
fn queue_of(entries: &serde_json::Value) -> serde_json::Value {
    json!([{
        "repo": MERGE_REPO, "base": "main", "depth": 1, "configured_depth": 1, "paused": false, "halted": null,
        "reds": 0, "health": null, "entries": entries, "recent": [],
    }])
}

#[tokio::test]
async fn a_queued_entrys_candidate_checks_are_recorded_as_its_links_queue_build() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    let candidate = "c".repeat(40);
    let url = fake_ecluse(
        &fx,
        queue_of(&json!([{
            "id": 41, "pr": 5, "head_sha": HEAD_A, "title": "fix: x (#5)", "requested_by": "slot #1 (Ann)",
            "state": "building", "candidate": candidate, "build_started": T0, "eject_reason": null, "detail": null,
            "created": T0, "updated": T0,
            "checks": [
                {"name": "main / rust", "status": "pending", "url": "https://ci.example/1"},
                {"name": "main / web", "status": "success", "url": null},
            ],
        }])),
    );
    fx.exec.on(
        &format!("--include repos/{MERGE_REPO}/commits/{candidate}/check-runs"),
        crate::tests::rest_fake::printed(
            200,
            &json!({"check_runs": [
                {"name": "rust-gates / lint", "status": "completed", "conclusion": "success"},
                {"name": "rust-gates / test 1", "status": "queued", "conclusion": null},
                {"name": "main / web", "status": "completed", "conclusion": "success"},
            ]})
            .to_string(),
        ),
    );
    fx.exec.on(
        &format!("--include repos/{MERGE_REPO}/commits/{candidate}/status"),
        crate::tests::rest_fake::printed(200, &json!({"statuses": []}).to_string()),
    );
    crate::store::stored::store_value(&fx.db(), KEY, crate::merge::ecluse::URL, &url, T0).unwrap();
    std::fs::write(fx.state().join("ecluse-token"), "tok\n").unwrap();
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;
    let links = crate::swarm::links::task_links(&fx.db(), KEY, &["fix".to_owned()]).unwrap();
    let trunk = &links["fix"].links[0].trunk;
    assert_eq!(trunk.len(), 1, "{trunk:?}");
    assert_eq!(
        (trunk[0].kind, trunk[0].sha.as_str()),
        (
            crate::store::task_link_checks::TrunkCiKind::Queue,
            candidate.as_str()
        )
    );
    let runs: Vec<(&str, crate::swarm::links::RunState)> = trunk[0]
        .checks
        .runs
        .iter()
        .map(|r| (r.name.as_str(), r.state))
        .collect();
    assert_eq!(
        runs,
        [
            ("rust", crate::swarm::links::RunState::Running),
            ("rust-gates / lint", crate::swarm::links::RunState::Passed),
            ("rust-gates / test 1", crate::swarm::links::RunState::Queued),
            ("web", crate::swarm::links::RunState::Passed),
        ],
        "every job GitHub shows on the candidate, and écluse's required check GitHub does not show yet, named as \
         GitHub's reads name them"
    );
}

/// `#5`'s repository is in écluse's label lane: `.github/ecluse.toml` on `main` names the label `queue`. Its head keeps
/// the repository's tree, its diff changes `src/a.rs`, and `main` declares no sequenced path.
pub(super) fn in_label_lane(fx: &Fx) {
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::ok("label = \"queue\"\ndepth = 2\n"),
    );
    fx.exec.on(
        "git/trees/",
        Ran::ok(
            json!({"truncated": false, "tree": [{"path": "src/a.rs", "type": "blob"}]}).to_string(),
        ),
    );
    fx.exec.on("branches/main --jq", Ran::ok(""));
    fx.exec.on(
        "contents/.overlord/merge.toml",
        Ran::code(1).with_err("gh: Not Found (HTTP 404)"),
    );
    for head in [HEAD_A, HEAD_B] {
        diff_changes(fx, head, "src/a.rs");
    }
}

/// `head`'s diff against `main` changes `file`; `main` has nothing `head` lacks.
fn diff_changes(fx: &Fx, head: &str, file: &str) {
    fx.exec.on(
        &format!("compare/main...{head}"),
        Ran::ok(format!(
            "diff --git a/{file} b/{file}\nindex 1..2 100644\n--- a/{file}\n+++ b/{file}\n@@ -1,1 +1,2 @@\n ctx\n+{head}\n"
        )),
    );
    fx.exec.on("--jq .behind_by", Ran::ok("0"));
}

/// A ready slot of the label lane, green on `HEAD_A`.
fn labelled_lane_slot(fx: &mut Fx) -> crate::github_app::daemon::tests::Rig {
    let app = app_installed(fx);
    merge_slot(fx, "ready");
    orchestrator(fx);
    open_with_checks(fx, HEAD_A, "SUCCESS");
    in_label_lane(fx);
    github_takes_labels(fx);
    app
}

pub(super) fn added_labels(fx: &Fx) -> Vec<String> {
    fx.exec
        .calls("/issues/5/labels")
        .into_iter()
        .filter(|c| c.contains("-X POST"))
        .collect()
}

fn removed_labels(fx: &Fx) -> Vec<String> {
    fx.exec.calls("-X DELETE")
}

#[tokio::test]
async fn a_callable_slot_of_the_label_lane_is_labelled_by_overlordds_app_once_per_head_with_no_review()
 {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;

    assert_eq!(posted_reviews(&fx), Vec::<String>::new());
    let added = added_labels(&fx);
    assert_eq!(added.len(), 1, "labelled once: {added:?}");
    assert!(added[0].contains("labels[]=queue"), "{added:?}");
    assert_eq!(
        fx.exec.tokens("/issues/5/labels"),
        [Some("ghs_app".to_owned())],
        "as overlordd's App"
    );
    assert_eq!(
        told_orch(&fx),
        Vec::<String>::new(),
        "never offered for a call"
    );
    assert_eq!(removed_labels(&fx), Vec::<String>::new());
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
}

#[tokio::test]
async fn the_label_comes_off_once_its_slot_is_cancelled() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    fx.sql("UPDATE merge_slot SET state='cancelled' WHERE slot_no=1");
    round(&fx, T0 + 2.0).await;
    round(&fx, T0 + 3.0).await;
    let removed = removed_labels(&fx);
    assert_eq!(removed.len(), 1, "taken off once: {removed:?}");
    assert!(
        removed[0].contains("repos/alice-dev/minutier/issues/5/labels/queue"),
        "{removed:?}"
    );
}

#[tokio::test]
async fn live_label_withdrawal_waits_for_the_original_repository_id_to_resolve() {
    use crate::merge::ecluse::{LABELLED, Lanes, withdraw_labels};
    use crate::merge::slots::event;

    let mut fx = Fx::new();
    let old_name = "alice-dev/old-minutier";
    let _app = app_installed_at(
        &mut fx,
        &[
            "/repos/alice-dev/old-minutier/installation",
            "/repos/alice-dev/minutier/installation",
        ],
    );
    merge_slot(&fx, "cancelled");
    in_label_lane(&fx);
    fx.sql(&format!(
        "UPDATE merge_slot SET repo='{old_name}' WHERE workspace='{KEY}' AND slot_no=1"
    ));
    event(&fx.db(), KEY, 1, T0, "merge-pr-destination", "id:42").unwrap();
    event(&fx.db(), KEY, 1, T0, LABELLED, &format!("{HEAD_A} queue")).unwrap();
    // Even a successful DELETE at the old name is unsafe: the replacement can have the same PR number.
    fx.exec.on("-X DELETE", Ran::ok(""));
    fx.exec.on(
        "gh api repositories/42",
        Ran {
            code: 1,
            out: json!({"message": "Not Found", "status": "404"}).to_string(),
            ..Ran::default()
        },
    );
    let mut lanes = Lanes::default();
    withdraw_labels(&fx.swarm, &fx.exec(), &mut lanes, KEY, T0 + 1.0).await;
    assert_eq!(removed_labels(&fx), Vec::<String>::new());

    fx.exec.on(
        "gh api repositories/42",
        Ran::ok(json!({"full_name": MERGE_REPO}).to_string()),
    );
    withdraw_labels(&fx.swarm, &fx.exec(), &mut lanes, KEY, T0 + 2.0).await;
    withdraw_labels(&fx.swarm, &fx.exec(), &mut lanes, KEY, T0 + 3.0).await;
    let removed = removed_labels(&fx);
    assert_eq!(removed.len(), 1, "{removed:?}");
    assert!(
        removed[0].contains(&format!("repos/{MERGE_REPO}/issues/5/labels/queue")),
        "{removed:?}"
    );
}

#[test]
fn deleting_a_held_carriage_ticket_retires_its_combined_pull_request() {
    use crate::merge::slots::{HoldEdit, Update, refresh};
    use crate::merge::train::{TrainState, members_of_train, train_of_id};

    let fx = Fx::new();
    train_of_two(&fx, "ready");
    let db = fx.db();
    refresh(
        &db,
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
            ..Update::default()
        },
        T0 + 1.0,
    )
    .unwrap();

    crate::store::tickets::remove_deallocating(&db, KEY, "one", T0 + 2.0).unwrap();
    assert!(slot_of_no(&db, KEY, 2).unwrap().is_none());
    assert_eq!(
        train_of_id(&db, KEY, 1).unwrap().unwrap().state,
        TrainState::Ended
    );
    assert_eq!(members_of_train(&db, KEY, 1).unwrap(), []);
    assert_eq!(
        slot_of_no(&db, KEY, 3).unwrap().unwrap().state,
        SlotState::Ready,
        "the other original pull request returns to the queue"
    );
    let error = refresh(
        &db,
        KEY,
        1,
        &Update {
            ready: true,
            ..Update::default()
        },
        T0 + 3.0,
    )
    .unwrap_err();
    assert!(
        error.message().contains("use the original pull requests"),
        "{error}"
    );
}

#[test]
fn deleting_a_merged_train_ticket_waits_for_carriage_settlement() {
    let fx = Fx::new();
    train_of_two(&fx, "merged");
    let db = fx.db();
    let error = crate::store::tickets::remove_deallocating(&db, KEY, "fix", T0 + 1.0).unwrap_err();
    assert!(error.message().contains("wait for settlement"), "{error}");
    assert_eq!(
        slot_of_no(&db, KEY, 1).unwrap().unwrap().state,
        SlotState::Merged
    );
    assert_eq!(
        crate::store::tickets::record_of(&db, KEY, "fix")
            .unwrap()
            .session
            .as_deref(),
        Some("Ann"),
        "the failed deletion rolls back deallocation"
    );
}

#[tokio::test]
async fn deleting_a_legacy_labelled_ticket_withdraws_its_label_but_keeps_the_handoff_fence() {
    use crate::merge::ecluse::{LABELLED, Lanes, withdraw_labels};
    use crate::merge::slots::{HoldEdit, Update, event, refresh};

    let mut fx = Fx::new();
    let _app = app_installed(&mut fx);
    train_of_two(&fx, "ready");
    let old_name = "alice-dev/old-minutier";
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, created_ts)
         VALUES ('{KEY}', 'old-ticket', '', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state,
                                 ordered_ts, phase_ts, updated_ts)
         VALUES ('{KEY}', 4, '{old_name}', 30, 'main', 'old-ticket', 'Ann', '{HEAD_A}', 'cancelled',
                 {T0}, {T0}, {T0});
         INSERT INTO task_links (workspace, slug, repo, pr, branch, how, state, slot_no, seen_ts, repo_id)
         VALUES ('{KEY}', 'old-ticket', '{old_name}', 30, 'old', 'merge-slot', 'open', 4, {T0}, 42),
                ('{KEY}', 'fix', '{MERGE_REPO}', 30, 'new', 'merge-slot', 'open', 1, {T0}, 42)"
    ));
    fx.exec.on(
        "gh api repositories/42",
        Ran::ok(json!({"full_name": MERGE_REPO}).to_string()),
    );
    fx.exec.on("-X DELETE", Ran::ok(""));
    event(&fx.db(), KEY, 4, T0, LABELLED, &format!("{HEAD_A} queue")).unwrap();

    crate::store::tickets::remove_at(&fx.db(), KEY, "old-ticket", T0 + 1.0).unwrap();
    assert!(slot_of_no(&fx.db(), KEY, 4).unwrap().is_none());
    let mut lanes = Lanes::default();
    withdraw_labels(&fx.swarm, &fx.exec(), &mut lanes, KEY, T0 + 2.0).await;
    withdraw_labels(&fx.swarm, &fx.exec(), &mut lanes, KEY, T0 + 3.0).await;
    let removed = removed_labels(&fx);
    assert_eq!(removed.len(), 1, "{removed:?}");
    assert!(
        removed[0].contains(&format!("repos/{MERGE_REPO}/issues/30/labels/queue")),
        "{removed:?}"
    );

    let error = refresh(
        &fx.db(),
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
            ..Update::default()
        },
        T0 + 4.0,
    )
    .unwrap_err();
    assert!(
        error
            .message()
            .contains("already handed this pull request off"),
        "{error}"
    );
}

#[tokio::test]
async fn a_labelled_pr_leaves_ecluse_when_a_train_takes_its_slot() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    fx.sql(&format!(
        "INSERT INTO merge_train (id, workspace, repo, base, driver, state, created_ts, updated_ts)
           VALUES (1, '{KEY}', '{MERGE_REPO}', 'main', 'Ann', 'assembling', {T0}, {T0});
         INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 1, 1, 1, '{HEAD_A}', {T0});"
    ));
    round(&fx, T0 + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(added_labels(&fx).len(), 1);
    assert_eq!(removed_labels(&fx).len(), 1);
}

#[tokio::test]
async fn a_labelled_slot_keeps_its_label_when_the_plan_defers_it_behind_an_overlapping_called_slot()
{
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    fx.sql("UPDATE merge_slot SET areas='[\"src\"]' WHERE slot_no=1");
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    // Another slot of the same base is called on the same area: the plan defers #1 behind it.
    fx.session("Bob");
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, session, created_ts)
         VALUES ('{KEY}', 'other', '', 'Bob', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, areas, ordered_ts,
                                 called_ts, expires_ts, phase_ts, updated_ts)
         VALUES ('{KEY}', 2, '{MERGE_REPO}', NULL, 'main', 'other', 'Bob', '{HEAD_B}', 'called', '[\"src\"]', {T0},
                 {T0}, {T0} + 7200, {T0}, {T0})"
    ));
    round(&fx, T0 + 2.0).await;
    round(&fx, T0 + 3.0).await;
    let planned = crate::merge::slots::plan(&fx.db(), KEY, T0 + 3.0).unwrap();
    assert!(
        !planned.callable.contains(&1),
        "the plan defers #1 behind the called #2: {:?}",
        planned.places
    );
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(
        removed_labels(&fx),
        Vec::<String>::new(),
        "a deferral never dequeues a pull request already in écluse's queue"
    );
}

#[tokio::test]
async fn the_label_comes_off_when_its_head_moves_before_it_lands() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    open_with_checks(&fx, HEAD_B, "SUCCESS");
    round(&fx, T0 + 2.0).await;
    round(&fx, T0 + 3.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert_eq!(removed_labels(&fx).len(), 1);
    assert_eq!(
        added_labels(&fx).len(),
        1,
        "the new head waits for its session to ready it again"
    );
}

#[tokio::test]
async fn a_legacy_ecluse_label_is_withdrawn_while_a_carriage_is_held() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    crate::merge::slots::event(
        &fx.db(),
        KEY,
        1,
        T0,
        crate::merge::ecluse::LABELLED,
        &format!("{HEAD_A} queue"),
    )
    .unwrap();
    fx.sql("UPDATE merge_slot SET hold_reason='wait for approval' WHERE slot_no=2");
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx), Vec::<String>::new());
    assert_eq!(removed_labels(&fx).len(), 1);
    round(&fx, T0 + 2.0).await;
    assert_eq!(added_labels(&fx), Vec::<String>::new());
}

#[tokio::test]
async fn a_carriage_hold_is_refused_after_ecluse_handoff_even_with_a_new_head_and_no_label() {
    use crate::merge::slots::{HoldEdit, Update, refresh};

    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    let hold = Update {
        hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
        ..Update::default()
    };
    let refuse = |at| {
        let err = refresh(&fx.db(), KEY, 2, &hold, at).unwrap_err();
        assert!(
            err.message()
                .contains("already handed this pull request off")
        );
        assert!(
            slot_of_no(&fx.db(), KEY, 2)
                .unwrap()
                .unwrap()
                .hold
                .is_none()
        );
    };
    refuse(T0 + 2.0);

    refresh(
        &fx.db(),
        KEY,
        1,
        &Update {
            head: Some(HEAD_B.to_owned()),
            ..Update::default()
        },
        T0 + 3.0,
    )
    .unwrap();
    refuse(T0 + 4.0); // GitHub labels belong to the PR, not its head.

    open_with_checks(&fx, HEAD_B, "SUCCESS");
    round(&fx, T0 + 5.0).await;
    assert_eq!(removed_labels(&fx).len(), 1);
    refuse(T0 + 6.0); // Écluse could have read HEAD_B before it observed withdrawal.
}

#[tokio::test]
async fn an_ambiguous_ecluse_admission_blocks_a_hold_but_a_fresh_head_can_reenter_after_withdrawal()
{
    use crate::merge::slots::{HoldEdit, Update, refresh};

    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    fx.exec.on(
        "-X POST",
        Ran::code(1).with_err("connection lost after sending label"),
    );
    fx.exec.on("-X DELETE", Ran::code(1).with_err("HTTP 502"));
    round(&fx, T0 + 1.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 1));

    fx.exec.on("-X DELETE", Ran::code(1).with_err("HTTP 404"));
    round(&fx, T0 + 2.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 2));
    let hold = Update {
        hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
        ..Update::default()
    };
    let err = refresh(&fx.db(), KEY, 2, &hold, T0 + 2.5).unwrap_err();
    assert!(
        err.message()
            .contains("already handed this pull request off")
    );

    fx.exec.on("-X POST", Ran::ok("[]"));
    round(&fx, T0 + 3.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 3));
    fx.exec.on("-X DELETE", Ran::ok(""));
    round(&fx, T0 + 4.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 4));
    round(&fx, T0 + 5.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 4));
    let err = refresh(&fx.db(), KEY, 2, &hold, T0 + 5.5).unwrap_err();
    assert!(
        err.message()
            .contains("already handed this pull request off")
    );
    super::auto_ready::self_reviewed(&fx, HEAD_B, 0, T0 + 5.5);
    super::auto_ready::open_for_gate(&fx, HEAD_B, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 6.0).await;
    round(&fx, T0 + 7.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (2, 4));
}

#[tokio::test]
async fn a_proxy_rate_limit_does_not_clear_the_ecluse_admission_fence() {
    use crate::merge::slots::{HoldEdit, Update, refresh};

    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    fx.exec.on(
        "-X POST",
        Ran {
            code: 1,
            out: "HTTP/2.0 429 Too Many Requests\nContent-Type: application/json\r\n\r\n\
                  {\"message\":\"Too Many Requests\"}"
                .to_owned(),
            err: "Too Many Requests (HTTP 429)".to_owned(),
            ..Ran::default()
        },
    );
    fx.exec.on("-X DELETE", Ran::code(1).with_err("HTTP 404"));
    round(&fx, T0 + 1.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 1));
    let err = refresh(
        &fx.db(),
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
            ..Update::default()
        },
        T0 + 2.0,
    )
    .unwrap_err();
    assert!(
        err.message()
            .contains("already handed this pull request off")
    );
}

#[tokio::test]
async fn a_definite_ecluse_rejection_does_not_strand_the_train_or_prevent_a_hold() {
    for (status, reason, message) in [
        (410, "Gone", "Gone"),
        (429, "Too Many Requests", "API rate limit exceeded"),
    ] {
        assert_label_rejection_leaves_hold_available(status, reason, message).await;
    }
}

async fn assert_label_rejection_leaves_hold_available(status: u16, reason: &str, message: &str) {
    use crate::merge::slots::{HoldEdit, Update, refresh};

    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    fx.exec.on(
        "-X POST",
        Ran {
            code: 1,
            out: format!(
                "HTTP/2.0 {status} {reason}\nX-GitHub-Request-Id: A12B:3C4D:5678:9ABC:DEF01234\r\n\
                 Content-Type: application/json; charset=utf-8\r\n\r\n{}",
                json!({"message": message, "status": status.to_string()})
            ),
            err: format!("{message} (HTTP {status})"),
            ..Ran::default()
        },
    );
    round(&fx, T0 + 1.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (1, 0));
    refresh(
        &fx.db(),
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
            ..Update::default()
        },
        T0 + 2.0,
    )
    .unwrap();
    refresh(
        &fx.db(),
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Release),
            ..Update::default()
        },
        T0 + 3.0,
    )
    .unwrap();
    super::auto_ready::self_reviewed(&fx, HEAD_A, 0, T0 + 3.0);
    super::auto_ready::open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    fx.exec.on("-X POST", Ran::ok("[]"));
    round(&fx, T0 + 4.0).await;
    assert_eq!((added_labels(&fx).len(), removed_labels(&fx).len()), (2, 0));
    let err = refresh(
        &fx.db(),
        KEY,
        1,
        &Update {
            hold: Some(HoldEdit::Hold(
                "too late on the train's own slot".to_owned(),
            )),
            ..Update::default()
        },
        T0 + 5.0,
    )
    .unwrap_err();
    assert!(
        err.message()
            .contains("already handed this pull request off")
    );
}

#[tokio::test]
async fn an_ordinary_slot_cannot_acknowledge_a_hold_after_ecluse_handoff() {
    use crate::merge::slots::{HoldEdit, Update, refresh};
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    fx.exec.on("-X POST", Ran::ok("[]"));
    round(&fx, T0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    let refused = refresh(
        &fx.db(),
        KEY,
        1,
        &Update {
            hold: Some(HoldEdit::Hold("too late".to_owned())),
            ..Update::default()
        },
        T0 + 1.0,
    )
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("already handed this pull request off")
    );
    assert!(merge_slot_now(&fx).hold.is_none());
}

#[tokio::test]
async fn a_held_original_pr_stays_blocked_in_another_workspace_after_its_train_ends() {
    use crate::merge::slots::{HoldEdit, Update, refresh};
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    fx.sql(&format!(
        "UPDATE merge_slot SET pr=10, head_sha='{HEAD_A}', state='preparing' WHERE slot_no=2"
    ));
    init_workspace(&fx.db(), "/other", "Al", T0, &WorkspaceFields::default()).unwrap();
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES ('/other', 'a', '', 'Al', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, state, ordered_ts, phase_ts, updated_ts)
           VALUES ('/other', 1, '{MERGE_REPO}', 10, 'main', 'a', 'Al', 'ready', {T0}, {T0}, {T0});"
    ));
    let db = fx.db();
    refresh(
        &db,
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Hold("wait".to_owned())),
            ..Update::default()
        },
        T0,
    )
    .unwrap();
    let train = crate::merge::train::train_of_pr(&db, KEY, MERGE_REPO, 5)
        .unwrap()
        .unwrap();
    crate::merge::train::drop_carried(&db, KEY, &train, 2, "leave it held", T0).unwrap();
    let alias = slot_of_no(&db, "/other", 1).unwrap().unwrap();
    assert!(
        crate::merge::train::hold_blocker(&db, &alias)
            .unwrap()
            .unwrap()
            .contains("held in another workspace")
    );
    refresh(
        &db,
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Release),
            ..Update::default()
        },
        T0,
    )
    .unwrap();
    assert!(
        crate::merge::train::hold_blocker(&db, &alias)
            .unwrap()
            .is_none()
    );
    let retired = slot_of_no(&db, KEY, 1).unwrap().unwrap();
    assert!(
        crate::merge::train::hold_blocker(&db, &retired)
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn hold_and_handoff_fence_the_same_train_pr_across_workspaces() {
    use crate::merge::slots::{Call, HoldEdit, Update, call, refresh};

    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    carry_ordered_slot(&fx);
    init_workspace(&fx.db(), "/other", "Al", T0, &WorkspaceFields::default()).unwrap();
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES ('/other', 'a', '', 'Al', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, state, ordered_ts, phase_ts, updated_ts)
           VALUES ('/other', 1, '{MERGE_REPO}', 5, 'main', 'a', 'Al', 'ready', {T0}, {T0}, {T0});"
    ));
    let hold = Update {
        hold: Some(HoldEdit::Hold("wait for approval".to_owned())),
        ..Update::default()
    };
    refresh(&fx.db(), KEY, 2, &hold, T0).unwrap();
    let refused = call(
        &fx.db(),
        "/other",
        &Call {
            slot_no: 1,
            caller: "Orch",
            current_head: HEAD_A,
            depends: false,
            ttl_minutes: 20,
        },
        T0,
    )
    .unwrap_err();
    assert!(refused.message().contains("held in another workspace"));
    assert!(!refused.message().contains("wait for approval"));
    fx.sql(&format!(
        "UPDATE merge_slot SET state='called', called_ts={T0} WHERE workspace='/other' AND slot_no=1"
    ));
    refresh(
        &fx.db(),
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Release),
            ..Update::default()
        },
        T0,
    )
    .unwrap();
    refresh(&fx.db(), KEY, 2, &hold, T0).unwrap();
    let foreign = slot_of_no(&fx.db(), "/other", 1).unwrap().unwrap();
    assert_eq!(
        (foreign.state, foreign.called_ts),
        (SlotState::Preparing, None)
    );
    refresh(
        &fx.db(),
        KEY,
        2,
        &Update {
            hold: Some(HoldEdit::Release),
            ..Update::default()
        },
        T0,
    )
    .unwrap();
    fx.sql("UPDATE merge_slot SET state='ready' WHERE workspace='/other' AND slot_no=1");
    crate::merge::slots::event(
        &fx.db(),
        "/other",
        1,
        T0,
        crate::merge::ecluse::LABELLED,
        &format!("{HEAD_A} queue"),
    )
    .unwrap();
    let err = refresh(&fx.db(), KEY, 2, &hold, T0 + 1.0).unwrap_err();
    assert!(
        err.message()
            .contains("already handed this pull request off")
    );
    super::auto_ready::self_reviewed(&fx, HEAD_A, 0, T0 + 1.0);
    super::auto_ready::open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    let writes: Vec<_> = fx
        .exec
        .calls("/issues/5/labels")
        .into_iter()
        .filter_map(|call| {
            if call.contains("-X DELETE") {
                Some("withdraw alias")
            } else if call.contains("-X POST") {
                Some("admit owner")
            } else {
                None
            }
        })
        .collect();
    assert_eq!(writes, ["withdraw alias", "admit owner"]);
}

#[tokio::test]
async fn an_unreadable_ecluse_file_labels_and_calls_nothing_until_it_reads() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::code(1).with_err("gh: Server Error (HTTP 502)"),
    );
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx), Vec::<String>::new());
    assert_eq!(
        told_orch(&fx),
        Vec::<String>::new(),
        "not offered for a call either"
    );

    in_label_lane(&fx);
    round(&fx, T0 + 2.0).await;
    assert_eq!(added_labels(&fx).len(), 1, "labelled once the file reads");
}

#[tokio::test]
async fn a_head_that_deletes_the_repository_is_never_labelled() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    fx.exec.on(
        &format!("git/trees/{HEAD_A}"),
        Ran::ok(json!({"truncated": false, "tree": []}).to_string()),
    );
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;
    assert_eq!(added_labels(&fx), Vec::<String>::new());
    let told = told_orch(&fx);
    assert_eq!(told.len(), 1, "told once: {told:?}");
    assert!(told[0].contains("cannot be labelled"), "{}", told[0]);
}

const MIGRATIONS: &str = "crates/db/src/migrations.rs";
/// The newest commit of `main` that changes `MIGRATIONS`.
const BASE_STEP: &str = "dddddddddddddddddddddddddddddddddddddddd";

/// `main` declares `MIGRATIONS` sequenced and changed it last in `BASE_STEP`, which `head` holds (`ahead`) or not
/// (`diverged`); `head` changes it too.
fn migration_on(fx: &Fx, head: &str, status: &str) {
    fx.exec.on(
        "contents/.overlord/merge.toml?ref=main",
        Ran::ok(format!("sequenced = [\"{MIGRATIONS}\"]")),
    );
    diff_changes(fx, head, MIGRATIONS);
    fx.exec.on(
        &format!("commits?sha=main&path={MIGRATIONS}"),
        Ran::ok(BASE_STEP),
    );
    fx.exec.on(
        &format!("compare/{BASE_STEP}...{head} --jq .status"),
        Ran::ok(status),
    );
}

#[tokio::test]
async fn a_colliding_migration_is_renumbered_by_the_orchestrator_before_its_label_then_labelled_on_the_new_head()
 {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    migration_on(&fx, HEAD_A, "diverged");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;
    assert_eq!(
        added_labels(&fx),
        Vec::<String>::new(),
        "not labelled while it collides"
    );
    let told = told_orch(&fx);
    assert_eq!(told.len(), 1, "asked once: {told:?}");
    assert!(
        told[0].contains("is ready for écluse, but its head aaaaaaa changes")
            && told[0].contains("labels it for écluse"),
        "{}",
        told[0]
    );
    assert!(
        crate::merge::renumber::renumber_push_allowed(
            &fx.db(),
            KEY,
            MERGE_REPO,
            "fix",
            Some("Orch")
        )
        .unwrap(),
        "the guard lets the orchestrator push its fix-up"
    );

    // The orchestrator pushes the renumbered head: adopted, still ready, and labelled once green there.
    open_with_checks(&fx, HEAD_B, "SUCCESS");
    migration_on(&fx, HEAD_B, "ahead");
    github_takes_labels(&fx);
    round(&fx, T0 + 3.0).await;
    round(&fx, T0 + 4.0).await;
    let slot = merge_slot_now(&fx);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Ready, HEAD_B)
    );
    let added = added_labels(&fx);
    assert_eq!(added.len(), 1, "labelled once, on the new head: {added:?}");
    assert!(
        crate::merge::slots::event_logged(
            &fx.db(),
            KEY,
            1,
            crate::merge::ecluse::LABELLED,
            &format!("{HEAD_B} queue")
        )
        .unwrap()
    );
    assert_eq!(posted_reviews(&fx), Vec::<String>::new());
}

/// `#5`'s head as GitHub shows it: `checks` are (name, conclusion) check runs.
fn open_with_rollup(fx: &Fx, head: &str, checks: &[(&str, &str)]) {
    let rollup: Vec<_> = checks
        .iter()
        .map(|(name, conclusion)| {
            json!({"name": name, "status": "COMPLETED", "conclusion": conclusion})
        })
        .collect();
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
                "statusCheckRollup": rollup,
            })
            .to_string(),
        ),
    );
}

#[tokio::test]
async fn a_slot_whose_only_red_check_is_ecluses_own_is_labelled() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    open_with_rollup(&fx, HEAD_A, &[("rust", "SUCCESS"), ("écluse", "FAILURE")]);
    // The slot was marked ready again on this head over écluse's ejection (`ci_override` naming it).
    fx.sql(&format!(
        "UPDATE merge_slot SET ci_override_head='{HEAD_A}', ci_override_checks='[\"écluse\"]' WHERE slot_no=1"
    ));
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1);
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
}

#[tokio::test]
async fn a_slot_with_a_red_admission_check_is_not_labelled() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::ok("label = \"queue\"\nadmission_checks = [\"rust\"]\n"),
    );
    open_with_rollup(&fx, HEAD_A, &[("rust", "FAILURE"), ("écluse", "SUCCESS")]);
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx), Vec::<String>::new());
}

#[tokio::test]
async fn an_override_on_the_head_lets_a_red_admission_check_it_names_through() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    fx.exec.on(
        "contents/.github/ecluse.toml?ref=main",
        Ran::ok("label = \"queue\"\nadmission_checks = [\"rust\", \"web\"]\n"),
    );
    // `rust` is red but covered by the override on this head.
    open_with_rollup(&fx, HEAD_A, &[("rust", "FAILURE"), ("web", "SUCCESS")]);
    fx.sql(&format!(
        "UPDATE merge_slot SET ci_override_head='{HEAD_A}', ci_override_checks='[\"rust\"]' WHERE slot_no=1"
    ));
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx).len(), 1, "covered: labelled");
}

#[tokio::test]
async fn an_override_does_not_cover_an_admission_check_it_does_not_name() {
    let mut fx = Fx::new();
    let _app = labelled_lane_slot(&mut fx);
    open_with_rollup(&fx, HEAD_A, &[("rust", "FAILURE"), ("web", "FAILURE")]);
    fx.sql(&format!(
        "UPDATE merge_slot SET ci_override_head='{HEAD_A}', ci_override_checks='[\"rust\"]' WHERE slot_no=1"
    ));
    round(&fx, T0 + 1.0).await;
    assert_eq!(added_labels(&fx), Vec::<String>::new());
}
