//! A slot that becomes callable tells the orchestrator once per head, and one left uncalled on a free base is chased:
//! a nudge after ten minutes, a Keep in mind pin for the main session after thirty.

use super::*;
use crate::pins::Store as Pins;
use crate::sha::short;

/// The callable windows as the pass reads them, in seconds: the settings' defaults, which this fixture stores nothing
/// for.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds"
)]
const NUDGE_AFTER_SECONDS: f64 = crate::config::stored::CALLABLE_NUDGE_SECONDS as f64;
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds"
)]
const PIN_AFTER_SECONDS: f64 = crate::config::stored::CALLABLE_PIN_SECONDS as f64;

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

/// Rev's approving verdict on `#5`'s `sha`, Rev the slot's reviewer.
fn approve(fx: &Fx, sha: &str, at: f64) {
    fx.sql(&format!(
        "UPDATE merge_slot SET reviewer='Rev' WHERE pr=5;
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 5, '{sha}', 'Rev', 'approved', 'ok', {at});"
    ));
}

/// The bodies of the notices the orchestrator `Orch` got, less the `CI red` ones (`ci_red_of`).
fn told_orch(fx: &Fx) -> Vec<String> {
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

fn ready_to_call(sha: &str) -> String {
    format!(
        "slot #1 ({MERGE_REPO}#5) is ready to call: approved, green on {}. Call it (`merge_call` with `slot`: 1).",
        short(sha)
    )
}

async fn round(fx: &Fx, at: f64) {
    fx.at(at);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
}

/// The open Keep in mind pins about uncalled slots, by source.
fn uncalled_pins(fx: &Fx) -> Vec<String> {
    Pins::new(&fx.db(), KEY)
        .list(false)
        .unwrap()
        .into_iter()
        .filter_map(|p| p.source)
        .filter(|s| s.starts_with("merge-uncalled:"))
        .collect()
}

#[tokio::test]
async fn a_ready_approved_green_slot_tells_the_orchestrator_once() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
    round(&fx, T0 + 2.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "told once per head");
}

#[tokio::test]
async fn a_ready_slot_tells_the_orchestrator_once_its_review_approves_and_its_checks_turn_green() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "PENDING");
    round(&fx, T0 + 1.0).await;
    approve(&fx, HEAD_A, T0 + 2.0);
    round(&fx, T0 + 3.0).await;
    assert_eq!(
        told_orch(&fx),
        Vec::<String>::new(),
        "approved, but its checks still run"
    );
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 4.0).await;
    assert_eq!(told_orch(&fx), [ready_to_call(HEAD_A)]);
}

#[tokio::test]
async fn an_unreviewed_or_red_slot_tells_nothing() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    approve(&fx, HEAD_A, T0 + 2.0);
    open_with_checks(&fx, HEAD_A, "FAILURE");
    round(&fx, T0 + 3.0).await;
    assert_eq!(told_orch(&fx), Vec::<String>::new());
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
    approve(&fx, HEAD_A, T0);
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
    approve(&fx, HEAD_A, T0);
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
    approve(&fx, HEAD_A, T0);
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
    approve(&fx, HEAD_A, T0);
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
    // Its session marks it ready on HEAD_B and its review approves it: told once, on the new head.
    fx.sql("UPDATE merge_slot SET state='ready' WHERE pr=5");
    approve(&fx, HEAD_B, T0 + 4.0);
    round(&fx, T0 + 5.0).await;
    round(&fx, T0 + 6.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 3, "{told:?}");
    assert_eq!(told[2], ready_to_call(HEAD_B));
}

#[tokio::test]
async fn a_slot_left_uncalled_is_nudged_once_then_pinned_and_the_pin_ends_with_its_call() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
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
            "slot #1 ({MERGE_REPO}#5) has been ready to call for 10 minutes and its base holds no call: approved, \
             green on {}. Call it now",
            short(HEAD_A)
        )),
        "{told:?}"
    );
    assert_eq!(uncalled_pins(&fx), Vec::<String>::new());
    round(&fx, told_at + PIN_AFTER_SECONDS).await;
    round(&fx, told_at + PIN_AFTER_SECONDS + 60.0).await;
    assert_eq!(uncalled_pins(&fx), ["merge-uncalled:1"]);
    assert_eq!(
        told_orch(&fx).len(),
        2,
        "the pin tells the orchestrator nothing"
    );
    let pin = Pins::new(&fx.db(), KEY).list(false).unwrap().remove(0);
    assert_eq!(pin.title, "Merge slot #1 uncalled for 15 min");
    // Called at last: the pin is done.
    fx.sql(&format!(
        "UPDATE merge_slot SET state='called', called_ts={0}, expires_ts={0} + 3600 WHERE pr=5",
        told_at + PIN_AFTER_SECONDS + 120.0
    ));
    round(&fx, told_at + PIN_AFTER_SECONDS + 180.0).await;
    assert_eq!(uncalled_pins(&fx), Vec::<String>::new());
}

#[tokio::test]
async fn a_slot_beside_a_call_on_its_base_is_not_nudged_and_counts_idle_from_when_the_base_freed() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.session("Bob");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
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
async fn under_ask_a_callable_slot_raises_a_high_note_for_the_user_once_and_is_told_to_call_only_when_approved()
 {
    let fx = Fx::new();
    set_auto_merge(&fx, "ask");
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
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
    let pins = Pins::new(&fx.db(), KEY).list(false).unwrap();
    assert_eq!(pins.len(), 1, "one note for the user");
    assert_eq!(pins[0].source.as_deref(), Some("merge-uncalled:1"));
    assert_eq!(pins[0].level, overlord_core::levels::Level::High);
    assert_eq!(
        pins[0].cmd.as_deref(),
        Some("overlord merge approve --slot 1")
    );
    assert!(pins[0].text.contains(MERGE_REPO), "{}", pins[0].text);
    assert!(pins[0].text.contains("`main`"), "{}", pins[0].text);
    assert!(
        pins[0].text.contains("no deploy listed"),
        "{}",
        pins[0].text
    );

    round(&fx, T0 + 2.0).await;
    assert_eq!(told_orch(&fx).len(), 1, "asked once per head");
    assert_eq!(uncalled_pins(&fx).len(), 1, "the note stays while it waits");

    // The user's yes: the slot is callable like under `yes`, its note ends, the orchestrator is told to call it.
    crate::merge::slots::approve(&fx.db(), KEY, 1, T0 + 3.0).unwrap();
    round(&fx, T0 + 4.0).await;
    assert_eq!(told_orch(&fx).last(), Some(&ready_to_call(HEAD_A)));
    assert_eq!(uncalled_pins(&fx), Vec::<String>::new());
}

#[tokio::test]
async fn under_no_a_ready_slot_tells_nobody_and_raises_no_note() {
    let fx = Fx::new();
    set_auto_merge(&fx, "no");
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + NUDGE_AFTER_SECONDS + PIN_AFTER_SECONDS).await;
    assert_eq!(told_orch(&fx), Vec::<String>::new());
    assert_eq!(uncalled_pins(&fx), Vec::<String>::new());
}

/// A slot of a repository écluse lands: `merge.ecluse-repos` names it, and its head keeps the repository's tree (the
/// mass-deletion gate reads the trees of its head and base first).
fn in_ecluse_lane(fx: &Fx) {
    crate::store::stored::store_value(&fx.db(), KEY, crate::merge::ecluse::REPOS, MERGE_REPO, T0)
        .unwrap();
    fx.exec.on(
        "git/trees/",
        Ran::ok(
            json!({"truncated": false, "tree": [{"path": "src/a.rs", "type": "blob"}]}).to_string(),
        ),
    );
    fx.exec.on("branches/main --jq", Ran::ok(""));
}

/// écluse's API, in process at `http://ecluse.test`: answers `GET /v1/queues` with `queues` and each
/// `POST /v1/entries` with `{"id": 41}`, keeping the bodies it was posted.
fn fake_ecluse(
    fx: &Fx,
    queues: serde_json::Value,
) -> (
    String,
    std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
) {
    let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = std::sync::Arc::clone(&got);
    fx.world.env.http_routes().serve(
        "http://ecluse.test",
        overlord_core::http::HttpRoute::from_fn(move |req: http::Request<Vec<u8>>| {
            if req.method() == http::Method::GET {
                return http::Response::builder()
                    .status(200)
                    .body(queues.to_string().into_bytes())
                    .unwrap();
            }
            kept.lock()
                .unwrap()
                .push(serde_json::from_slice(req.body()).unwrap());
            http::Response::builder()
                .status(201)
                .body(b"{\"id\": 41, \"state\": \"queued\"}".to_vec())
                .unwrap()
        }),
    );
    ("http://ecluse.test".to_owned(), got)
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
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    let candidate = "c".repeat(40);
    let (url, _) = fake_ecluse(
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
    in_ecluse_lane(&fx);
    crate::store::stored::store_value(&fx.db(), KEY, crate::merge::ecluse::URL, &url, T0).unwrap();
    std::fs::write(fx.state().join("ecluse-token"), "tok\n").unwrap();
    round(&fx, T0 + 1.0).await;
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
    let runs: Vec<(&str, crate::swarm::links::RunState, Option<f64>)> = trunk[0]
        .checks
        .runs
        .iter()
        .map(|r| (r.name.as_str(), r.state, r.started))
        .collect();
    assert_eq!(
        runs,
        [
            (
                "main / rust",
                crate::swarm::links::RunState::Running,
                Some(T0)
            ),
            (
                "main / web",
                crate::swarm::links::RunState::Passed,
                Some(T0)
            ),
        ]
    );
}

#[tokio::test]
async fn a_callable_slot_of_a_repository_ecluse_lands_is_queued_there_once_and_never_offered_for_a_call()
 {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    let (url, got) = fake_ecluse(&fx, json!([]));
    in_ecluse_lane(&fx);
    crate::store::stored::store_value(&fx.db(), KEY, crate::merge::ecluse::URL, &url, T0).unwrap();
    std::fs::write(fx.state().join("ecluse-token"), "tok\n").unwrap();
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;
    let sent = got.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "queued once per head: {sent:?}");
    assert_eq!(
        (
            sent[0]["repo"].as_str(),
            sent[0]["pr"].as_i64(),
            sent[0]["head_sha"].as_str()
        ),
        (Some(MERGE_REPO), Some(5), Some(HEAD_A))
    );
    assert_eq!(sent[0]["title"], "fix: x (#5)");
    assert_eq!(
        told_orch(&fx),
        Vec::<String>::new(),
        "the orchestrator is never asked to call it"
    );
}

/// overlord#310, 18/12: slot #801 was ready on c4013d8, a head no Actions run ever built. A stale ready like that is
/// checked again before écluse queues it, and goes back to its session.
#[tokio::test]
async fn a_ready_slot_whose_head_no_check_ran_on_is_not_queued_in_ecluse_and_goes_back_to_its_session()
 {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "headRefOid": HEAD_A, "headRefName": "fix",
                "baseRefName": "main", "baseRefOid": "b".repeat(40), "mergeable": "MERGEABLE",
                "additions": 1, "deletions": 0, "changedFiles": 1,
                "statusCheckRollup": [],
            })
            .to_string(),
        ),
    );
    let (url, got) = fake_ecluse(&fx, json!([]));
    in_ecluse_lane(&fx);
    crate::store::stored::store_value(&fx.db(), KEY, crate::merge::ecluse::URL, &url, T0).unwrap();
    std::fs::write(fx.state().join("ecluse-token"), "tok\n").unwrap();
    round(&fx, T0 + 1.0).await;
    assert_eq!(got.lock().unwrap().len(), 0, "never queued");
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(
        slot.note.as_deref(),
        Some("not queued in écluse: no check ran on aaaaaaa")
    );
    let told = told_orch(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("was ready but not queued in écluse"),
        "{}",
        told[0]
    );
}

#[tokio::test]
async fn without_its_token_a_slot_ecluse_lands_is_reported_once_to_the_orchestrator() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    approve(&fx, HEAD_A, T0);
    open_with_checks(&fx, HEAD_A, "SUCCESS");
    in_ecluse_lane(&fx);
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 2.0).await;
    let told = told_orch(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("ecluse-token is missing"), "{}", told[0]);
}
