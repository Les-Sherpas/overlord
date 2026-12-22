//! The supervisor's child side against the in-process fake agent: the frames an agent reports (logged, relayed,
//! ignored), its dialogs, a start that never gets ready, a child that will not die, its stderr, the restart backoff, the
//! extensions it loads and the state it reports.

use crate::tests::rpc_support as support;

use std::sync::Arc;
use std::time::Duration;

use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::Backend;
use crate::rpc::on_runtime::OnRuntime;
use crate::rpc::supervisor::{
    BRIEF_PROMPT_TIMEOUT, COMMAND_TIMEOUT, KILL_TIMEOUT, READY_TIMEOUT, RESTART_CAP, STOP_TIMEOUT,
};
use crate::rpc::{BoxFuture, Supervisor, WatchFrame};
use base64::Engine as _;
use overlord_core::{Error, FakeClock};
use overlord_node_proto::session::{ContextUsage, ImageContent, StreamingBehavior};
use rustix::process::Signal;
use serde_json::{Value, json};
use support::{
    AskAnswer, Asks, FAKE_OMP, Fake, Logs, SESSION, T0, argvs, recorded, sleepers_above, spec,
    supervisor, until_logged,
};

fn clock() -> FakeClock {
    FakeClock::new(T0)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

async fn pid_of(sup: &Supervisor) -> u32 {
    sup.foreground(SESSION).await.unwrap().unwrap().pid
}

/// Two `get_state` round trips: the child has read, and answered after, every line written before the first.
async fn synced(sup: &Supervisor) {
    sup.status(SESSION).await.unwrap();
    sup.status(SESSION).await.unwrap();
}

const HELD_PROMPT: &str = "Start this synthetic ticket";

async fn held_prompt<'a>(sup: &'a Supervisor, fake: &Fake) -> (Value, BoxFuture<'a, ()>) {
    let mut prompt: BoxFuture<'_, ()> = Box::pin(sup.prompt(SESSION, HELD_PROMPT, None, &[]));
    let frame = tokio::select! {
        biased;
        result = &mut prompt => panic!("the child did not answer this prompt: {result:?}"),
        frame = until_logged(sup, SESSION, fake, |line| {
            line["type"] == "prompt" && line["message"] == HELD_PROMPT
        }) => frame,
    };
    (frame, prompt)
}

#[tokio::test]
async fn prompt_ack_child_exit_after_reading_the_prompt_is_not_a_refusal() {
    let fake = Fake::new().with("FAKE_AGENT_EXIT_PROMPT", HELD_PROMPT);
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let error = sup
        .prompt(SESSION, HELD_PROMPT, None, &[])
        .await
        .unwrap_err();
    assert!(recorded(&fake).iter().any(|e| e["message"] == HELD_PROMPT));
    assert!(
        matches!(&error, Error::Unanswered(why) if why.contains("exited 3")),
        "{error:?}"
    );
}

#[tokio::test]
async fn prompt_ack_forgetting_the_session_after_the_child_reads_it_is_not_a_refusal() {
    let fake = Fake::new().with("FAKE_AGENT_WITHHOLD_PROMPT", HELD_PROMPT);
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let (_, prompt) = held_prompt(&sup, &fake).await;
    assert!(sup.forget(SESSION));
    let error = prompt.await.unwrap_err();
    assert!(matches!(error, Error::Unanswered(_)), "{error:?}");
}

#[tokio::test]
async fn prompt_ack_timeout_after_the_child_reads_it_is_not_a_refusal() {
    let fake = Fake::new().with("FAKE_AGENT_WITHHOLD_PROMPT", HELD_PROMPT);
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let (_, prompt) = held_prompt(&sup, &fake).await;
    clock.advance(BRIEF_PROMPT_TIMEOUT);
    let error = prompt.await.unwrap_err();
    assert!(
        matches!(&error, Error::Unanswered(why) if why.contains("no answer")),
        "{error:?}"
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn prompt_ack_negative_error_frame_does_not_prove_non_delivery() {
    let fake = Fake::new().with("FAKE_AGENT_WITHHOLD_PROMPT", HELD_PROMPT);
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let (frame, prompt) = held_prompt(&sup, &fake).await;
    fake.processes.emit(
        pid,
        &json!({
            "type": "response", "id": frame["id"], "command": "prompt",
            "success": false, "error": "dispatch outcome unknown"
        }),
    );
    let error = prompt.await.unwrap_err();
    assert!(
        matches!(&error, Error::Unanswered(why) if why.contains("dispatch outcome unknown")),
        "{error:?}"
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn prompt_ack_ignores_invalid_responses_until_the_matching_ack_arrives() {
    let fake = Fake::new().with("FAKE_AGENT_WITHHOLD_PROMPT", HELD_PROMPT);
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let (frame, mut prompt) = held_prompt(&sup, &fake).await;
    for wrong in [
        json!({ "id": "different", "command": "prompt", "success": true }),
        json!({ "id": frame["id"], "command": "get_state", "success": true }),
        json!({ "id": frame["id"], "success": true }),
        json!({ "id": frame["id"], "command": "prompt", "success": "true" }),
        json!({ "id": frame["id"], "command": "prompt" }),
    ] {
        let mut wrong = wrong;
        wrong["type"] = json!("response");
        fake.processes.emit(pid, &wrong);
        // The child's stdout orders the subsequent get_state replies after the invalid response.
        synced(&sup).await;
        tokio::select! {
            biased;
            result = &mut prompt => panic!("answered by {wrong}: {result:?}"),
            () = std::future::ready(()) => {}
        }
    }
    fake.processes.emit(
        pid,
        &json!({
            "type": "response", "id": frame["id"], "command": "prompt", "success": true
        }),
    );
    prompt.await.unwrap();
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn prompt_ack_a_missing_session_refuses_before_sending() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    let error = sup
        .prompt(SESSION, HELD_PROMPT, None, &[])
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Refused { .. }), "{error:?}");
    assert_eq!(recorded(&fake), Vec::<Value>::new());
}

#[tokio::test]
async fn prompt_ack_a_timed_out_wake_handshake_refuses_before_sending_the_prompt() {
    let fake = Fake::new().with("FAKE_AGENT_HANG_STATE_ON_RESUME", "1");
    let clock = clock();
    let idle = Duration::from_mins(10);
    let (sup, _, _) = supervisor(&fake, &clock, |o| o.hibernate_after = Some(idle));
    sup.start(&spec(&fake)).await.unwrap();
    until_logged(&sup, SESSION, &fake, |line| {
        line["type"] == "get_available_commands"
    })
    .await;
    synced(&sup).await;
    clock.advance(idle);
    assert_eq!(sup.hibernate_idle().await, [SESSION]);
    let initial = recorded(&fake);
    let mut prompt = Box::pin(sup.prompt(SESSION, HELD_PROMPT, None, &[]));
    tokio::select! {
        biased;
        result = &mut prompt => panic!("the wake handshake did not finish: {result:?}"),
        _ = until_logged(&sup, SESSION, &fake, |line| {
            line["type"] == "get_state" && !initial.iter().any(|e| e["id"] == line["id"])
        }) => {}
    }
    clock.advance(COMMAND_TIMEOUT);
    let error = prompt.await.unwrap_err();
    assert!(
        matches!(&error, Error::Refused { message, .. } if message.contains("get_state: no answer")),
        "{error:?}"
    );
    assert!(!recorded(&fake).iter().any(|e| e["message"] == HELD_PROMPT));
}

#[tokio::test]
async fn prompt_ack_does_not_change_an_unrelated_command_refused_on_child_exit() {
    let fake = Fake::new().with("FAKE_AGENT_HANG_COMMANDS", "1");
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let diagnostic = until_logged(&sup, SESSION, &fake, |line| {
        line["type"] == "get_available_commands"
    })
    .await;
    let mut command = Box::pin(sup.command(SESSION, &AgentCommand::GetAvailableCommands));
    tokio::select! {
        biased;
        result = &mut command => panic!("the child did not answer this command: {result:?}"),
        _ = until_logged(&sup, SESSION, &fake, |line| {
            line["type"] == "get_available_commands" && line["id"] != diagnostic["id"]
        }) => {}
    }
    fake.kill(pid, Signal::KILL);
    let error = command.await.unwrap_err();
    assert!(
        matches!(&error, Error::Refused { message, .. } if message.contains("exited")),
        "{error:?}"
    );
}

#[test]
fn prompt_ack_losing_the_runtime_after_the_child_reads_it_is_not_a_refusal() {
    let fake = Fake::new()
        .with("FAKE_AGENT_WITHHOLD_PROMPT", HELD_PROMPT)
        .with("FAKE_AGENT_HANG_COMMANDS", "1");
    let worker = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let caller = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    let diagnostic = worker.block_on(async {
        sup.start(&spec(&fake)).await.unwrap();
        until_logged(&sup, SESSION, &fake, |line| {
            line["type"] == "get_available_commands"
        })
        .await
    });
    let rpc = OnRuntime::new(Arc::new(sup.clone()), worker.handle().clone());
    let (prompt, command) = caller.block_on(async {
        let mut prompt = rpc.prompt(SESSION, HELD_PROMPT, None, &[]);
        let mut command = rpc.command(SESSION, &AgentCommand::GetAvailableCommands);
        tokio::select! {
            biased;
            result = &mut prompt => panic!("the child answered a withheld prompt: {result:?}"),
            result = &mut command => panic!("the child answered a withheld command: {result:?}"),
            () = async {
                until_logged(&sup, SESSION, &fake, |line| {
                    line["type"] == "prompt" && line["message"] == HELD_PROMPT
                }).await;
                until_logged(&sup, SESSION, &fake, |line| {
                    line["type"] == "get_available_commands" && line["id"] != diagnostic["id"]
                }).await;
            } => {}
        }
        (prompt, command)
    });
    // Both requests were read without an answer; now the runtime cancels their waiting tasks.
    drop(worker);
    let (prompt, command) =
        caller.block_on(async { (prompt.await.unwrap_err(), command.await.unwrap_err()) });
    assert!(matches!(prompt, Error::Unanswered(_)), "{prompt:?}");
    assert!(matches!(command, Error::Internal(_)), "{command:?}");
}

fn responses(fake: &Fake) -> Vec<(String, bool)> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["type"] == "extension_ui_response")
        .map(|e| {
            (
                e["id"].as_str().unwrap().to_owned(),
                e["cancelled"] == json!(true),
            )
        })
        .collect()
}

/// One `rpc_chunk` line, as a child writes it: the payload base64-encoded under omp's own field names.
fn chunk_line(id: &str, index: usize, count: usize, byte_length: usize, payload: &[u8]) -> String {
    json!({
        "byteLength": byte_length,
        "chunkId": id,
        "count": count,
        "data": base64::engine::general_purpose::STANDARD.encode(payload),
        "index": index,
        "type": "rpc_chunk",
    })
    .to_string()
}

/// The `negotiate_protocol` commands the fake was asked, in order.
fn negotiations(fake: &Fake) -> Vec<Value> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["type"] == "negotiate_protocol")
        .collect()
}

fn kinds(frames: &[WatchFrame]) -> Vec<String> {
    frames
        .iter()
        .map(|frame| match frame {
            WatchFrame::Hello { .. } => "hello".to_owned(),
            WatchFrame::Event { event, .. } => event["type"].as_str().unwrap().to_owned(),
            WatchFrame::Reset { reason } => format!("reset: {reason}"),
        })
        .collect()
}

#[tokio::test]
async fn frames_the_agent_reports_are_logged_relayed_or_ignored_by_what_they_are() {
    let fake = Fake::new();
    let (sup, logs, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let mut watch = sup.watch(SESSION, None).await.unwrap();
    let frames = [
        json!({ "type": "prompt_result", "status": "aborted", "error": "boom" }),
        json!({ "type": "prompt_result", "status": "completed" }),
        json!({ "type": "prompt_result", "status": 5 }),
        json!({ "type": "notice", "level": "error", "message": "disk full" }),
        json!({ "type": "notice", "level": "info", "message": "hi" }),
        json!({ "type": "extension_error", "extensionPath": "/x.ts", "event": "turn_end", "error": "bad" }),
    ];
    for frame in &frames {
        fake.processes.emit(pid, frame);
    }
    for junk in ["", "not json", "[1]", r#"{"no":"type"}"#] {
        fake.processes.emit_raw(pid, junk);
    }
    fake.processes.emit(pid, &json!({ "type": "marker" }));
    let mut got = Vec::new();
    while kinds(&got).last().is_none_or(|last| last != "marker") {
        got.push(watch.next().await.unwrap());
    }
    assert_eq!(
        kinds(&got),
        [
            "hello",
            "prompt_result",
            "prompt_result",
            "prompt_result",
            "notice",
            "notice",
            "marker"
        ]
    );
    let lines = logs.lines();
    for said in [
        "rpc: ProbeAgent prompt aborted: boom",
        "rpc: ProbeAgent notice: disk full",
        "rpc: ProbeAgent extension_error: /x.ts on turn_end: bad",
    ] {
        assert!(lines.iter().any(|l| l == said), "{said}: {lines:?}");
    }
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("prompt completed") || l.contains("prompt ?") || l.contains("hi")),
        "{lines:?}"
    );
    drop(watch);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_dialog_is_kept_withdrawn_defaulted_or_ignored_by_its_method() {
    let fake = Fake::new();
    let (asks, mut raised) = Asks::new(AskAnswer::Keep);
    let sink = std::sync::Arc::clone(&asks);
    let (sup, _, _) = supervisor(&fake, &clock(), |o| o.asks = Some(sink));
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let dialog = |id: &str, method: &str| json!({ "type": "extension_ui_request", "id": id, "method": method });
    fake.processes.emit(
        pid,
        &json!({ "type": "extension_ui_request", "id": "f1", "method": "form", "html": "<form></form>" }),
    );
    let ask = raised.recv().await.unwrap();
    assert_eq!(
        (ask.request.as_str(), ask.html.as_str()),
        ("f1", "<form></form>")
    );
    assert!(sup.status(SESSION).await.unwrap().status.unwrap().asking);
    fake.processes.emit(
        pid,
        &json!({ "type": "extension_ui_request", "id": "c1", "method": "cancel", "targetId": "f1" }),
    );
    synced(&sup).await;
    assert!(!sup.status(SESSION).await.unwrap().status.unwrap().asking);
    assert_eq!(
        *asks.withdrawn.lock().unwrap(),
        [(SESSION.to_owned(), pid, "f1".to_owned())]
    );
    // A presentation update asks nothing; every dialog that waits for an answer gets its default at once.
    fake.processes.emit(pid, &dialog("p1", "setStatus"));
    for (id, method) in [
        ("s1", "select"),
        ("i1", "input"),
        ("e1", "editor"),
        ("k1", "confirm"),
        ("a1", "ask"),
    ] {
        fake.processes.emit(pid, &dialog(id, method));
    }
    fake.processes.emit(
        pid,
        &json!({ "type": "extension_ui_request", "method": "confirm" }),
    );
    synced(&sup).await;
    assert_eq!(
        responses(&fake),
        [
            ("s1", true),
            ("i1", true),
            ("e1", true),
            ("k1", true),
            ("a1", true)
        ]
        .map(|(id, cancelled)| (id.to_owned(), cancelled))
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_form_with_no_ask_sink_is_cancelled_at_once() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    fake.processes.emit(
        pid,
        &json!({ "type": "extension_ui_request", "id": "f1", "method": "form", "html": "<form></form>" }),
    );
    synced(&sup).await;
    assert_eq!(responses(&fake), [("f1".to_owned(), true)]);
    assert!(!sup.status(SESSION).await.unwrap().status.unwrap().asking);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_child_that_never_sends_ready_fails_the_start_at_the_ready_timeout_and_backs_off() {
    let fake = Fake::new().with("FAKE_AGENT_NO_READY", "1");
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    let before = clock.sleepers();
    let starting = tokio::spawn({
        let sup = sup.clone();
        let spec = spec(&fake);
        async move { sup.start(&spec).await }
    });
    sleepers_above(&clock, before).await;
    clock.advance(READY_TIMEOUT);
    let err = starting.await.unwrap().unwrap_err();
    assert_eq!(err.message(), "rpc ProbeAgent: no ready frame in 60s");
    exits.next().await;
    assert!(
        logs.has("rpc: ProbeAgent start failed: no ready frame in 60s, restarting in 1s"),
        "{:?}",
        logs.lines()
    );
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running && !status.ready);
}

#[tokio::test]
async fn a_child_that_exits_before_ready_fails_the_start_with_its_code_and_stderr() {
    let fake = Fake::new().with("FAKE_AGENT_EXIT_ON_START", "3");
    let (sup, logs, mut exits) = supervisor(&fake, &clock(), |_| {});
    let mut s = spec(&fake);
    s.restore = Some(fake.session_text());
    let err = sup.start(&s).await.unwrap_err();
    assert!(err.message().contains("exited 3"), "{err}");
    exits.next().await;
    assert!(
        logs.has("rpc: ProbeAgent stderr: fake agent: exiting 3 before ready"),
        "{:?}",
        logs.lines()
    );
    assert!(
        logs.has("rpc: ProbeAgent exited 3, restarting in 1s"),
        "{:?}",
        logs.lines()
    );
}

/// The storm this cap ends: an agent that dies at every start used to be relaunched every 60 s forever, each launch
/// loading every MCP server and refreshing its logins.
#[tokio::test]
async fn a_child_that_keeps_exiting_at_start_is_restarted_with_growing_delays_then_marked_failed_until_a_start()
 {
    let fake = Fake::new().with("FAKE_AGENT_EXIT_ON_START", "3");
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    let mut s = spec(&fake);
    s.restore = Some(fake.session_text());
    sup.start(&s).await.unwrap_err();
    exits.next().await;
    for (n, delay) in [1_u64, 2, 4, 8, 16, 32, 60].into_iter().enumerate() {
        assert!(
            logs.has(&format!("rpc: ProbeAgent exited 3, restarting in {delay}s")),
            "{:?}",
            logs.lines()
        );
        clock.advance(ms(delay * 1000 - 1));
        sup.tick().await;
        assert_eq!(argvs(&fake).len(), n + 1, "restarted before {delay}s");
        clock.advance(ms(1));
        sup.tick().await;
        exits.next().await;
        assert_eq!(argvs(&fake).len(), n + 2);
    }
    let why = format!("exited 3, {RESTART_CAP} times in a row, never ready for 60 s");
    assert!(
        logs.has(&format!("rpc: ProbeAgent failed: {why}; not restarted")),
        "{:?}",
        logs.lines()
    );
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert_eq!(status.failed.as_deref(), Some(why.as_str()));
    clock.advance(Duration::from_secs(3600));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 8);
    // A start (`session_restart`) is someone asking for it again: a fresh budget, the mark gone.
    sup.start(&s).await.unwrap_err();
    exits.next().await;
    assert_eq!(argvs(&fake).len(), 9);
    assert_eq!(
        sup.status(SESSION).await.unwrap().status.unwrap().failed,
        None
    );
    assert_eq!(
        logs.lines()
            .iter()
            .filter(|l| *l == "rpc: ProbeAgent exited 3, restarting in 1s")
            .count(),
        2
    );
}

/// A launch that fails has no uptime of its own: a session that ran a stable minute, then cannot even spawn, must not
/// read that minute again on every failed spawn and be restarted every second forever.
#[tokio::test]
async fn a_session_that_ran_a_stable_minute_then_cannot_spawn_still_stops_at_the_cap() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    let work = fake.root().join("work");
    std::fs::create_dir(&work).unwrap();
    let work_text = work.to_string_lossy().into_owned();
    sup.home(SESSION, &work_text, "probe").await.unwrap();
    let mut s = spec(&fake);
    s.cwd = Some(work_text);
    sup.start(&s).await.unwrap();
    clock.advance(Duration::from_secs(61));
    // Its directory gone, every spawn from here on fails before a child exists.
    std::fs::remove_dir(&work).unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    assert!(
        logs.lines()
            .iter()
            .any(|l| l.ends_with(", restarting in 1s")),
        "{:?}",
        logs.lines()
    );
    let refused =
        format!("omp could not start ({FAKE_OMP}): No such file or directory (os error 2)");
    for delay in [1_u64, 2, 4, 8, 16, 32] {
        clock.advance(Duration::from_secs(delay));
        sup.tick().await;
        let next = (delay * 2).min(60);
        assert!(
            logs.has(&format!("rpc: ProbeAgent {refused}, restarting in {next}s")),
            "{delay}s: {:?}",
            logs.lines()
        );
    }
    clock.advance(Duration::from_secs(60));
    sup.tick().await;
    let why = format!("{refused}, {RESTART_CAP} times in a row, never ready for 60 s");
    assert!(
        logs.has(&format!("rpc: ProbeAgent failed: {why}; not restarted")),
        "{:?}",
        logs.lines()
    );
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert_eq!(status.failed.as_deref(), Some(why.as_str()));
    assert_eq!(argvs(&fake).len(), 1, "only the first launch ever spawned");
}

#[tokio::test]
async fn a_start_with_nothing_to_restart_it_on_is_dropped_when_its_child_exits_before_ready() {
    let fake = Fake::new().with("FAKE_AGENT_EXIT_ON_START", "3");
    let (sup, logs, mut exits) = supervisor(&fake, &clock(), |_| {});
    let err = sup.start(&spec(&fake)).await.unwrap_err();
    assert!(err.message().contains("exited 3"), "{err}");
    exits.next().await;
    assert!(
        logs.has("rpc: ProbeAgent not restarted: nothing to start it on"),
        "{:?}",
        logs.lines()
    );
    assert!(!sup.status(SESSION).await.unwrap().known);
}

#[tokio::test]
async fn stop_kills_a_child_that_ignores_sigterm_once_the_stop_timeout_passes() {
    let fake = Fake::new().with("FAKE_AGENT_IGNORE_SIGNALS", "term");
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let before = clock.sleepers();
    let stopping = tokio::spawn({
        let sup = sup.clone();
        async move { sup.stop(SESSION).await }
    });
    sleepers_above(&clock, before).await;
    assert!(fake.processes.alive(pid));
    assert!(!stopping.is_finished());
    clock.advance(STOP_TIMEOUT);
    assert_eq!(stopping.await.unwrap().unwrap(), None);
    assert!(!fake.processes.alive(pid));
}

#[tokio::test]
async fn stop_names_a_child_that_outlives_sigterm_and_sigkill() {
    let fake = Fake::new().with("FAKE_AGENT_IGNORE_SIGNALS", "all");
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    let before = clock.sleepers();
    let stopping = tokio::spawn({
        let sup = sup.clone();
        async move { sup.stop(SESSION).await }
    });
    sleepers_above(&clock, before).await;
    clock.advance(STOP_TIMEOUT);
    sleepers_above(&clock, before).await;
    clock.advance(KILL_TIMEOUT);
    assert_eq!(
        stopping.await.unwrap().unwrap(),
        Some("ProbeAgent did not exit within 30s after SIGTERM".to_owned())
    );
    assert!(fake.processes.alive(pid));
    fake.processes.emit(pid, &json!({ "type": "marker" }));
}

#[tokio::test]
async fn the_last_stderr_lines_are_logged_when_the_child_exits_and_a_load_failure_at_once() {
    let fake = Fake::new();
    let (sup, logs, mut exits) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    fake.processes.emit_stderr(pid, "warming up");
    fake.processes.emit_stderr(pid, "   ");
    fake.processes
        .emit_stderr(pid, "Failed to load extension /x.ts: boom");
    logs.until("rpc: ProbeAgent Failed to load extension /x.ts: boom")
        .await;
    fake.kill(pid, Signal::KILL);
    exits.next().await;
    assert!(
        logs.has("rpc: ProbeAgent stderr: warming up | Failed to load extension /x.ts: boom"),
        "{:?}",
        logs.lines()
    );
}

#[tokio::test]
async fn a_crash_after_a_stable_minute_restarts_at_the_base_delay_not_a_doubled_one() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(1000));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 2);
    // Up for a minute: the next crash is a first one again, not the second in a row (2 s).
    clock.advance(Duration::from_secs(60));
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(ms(999));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 2);
    clock.advance(ms(1));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), 3);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn the_restart_delay_doubles_to_a_minute_then_the_next_fast_crash_stops_the_restarts() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, _, mut exits) = supervisor(&fake, &clock, |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    sup.start(&spec(&fake)).await.unwrap();
    let mut started = 1;
    for delay in [1, 2, 4, 8, 16, 32, 60] {
        fake.kill(pid_of(&sup).await, Signal::KILL);
        exits.next().await;
        clock.advance(Duration::from_secs(delay).saturating_sub(ms(1)));
        sup.tick().await;
        assert_eq!(argvs(&fake).len(), started, "{delay}s: started early");
        clock.advance(ms(1));
        sup.tick().await;
        started += 1;
        assert_eq!(argvs(&fake).len(), started, "{delay}s: not started on time");
    }
    assert_eq!(u32::try_from(started).unwrap(), RESTART_CAP);
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    clock.advance(Duration::from_secs(3600));
    sup.tick().await;
    assert_eq!(argvs(&fake).len(), started);
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert!(status.failed.is_some());
}

async fn logged_extensions(fake: &Fake, last: &str) -> Logs {
    let (sup, logs, _) = supervisor(fake, &clock(), |_| {});
    sup.start(&spec(fake)).await.unwrap();
    logs.until(last).await;
    sup.stop(SESSION).await.unwrap();
    logs
}

#[tokio::test]
async fn the_extensions_the_child_runs_are_logged_and_the_missing_ones_named_with_what_is_lost() {
    let all = Fake::new().with(
        "FAKE_AGENT_COMMANDS",
        "other-ext,overlord-merge-guard,skill:x,overlord-processes,overlord-ticket-card,overlord-peers,overlord-clean",
    );
    let logs = logged_extensions(
        &all,
        "rpc: ProbeAgent extensions loaded: overlord-merge-guard, overlord-processes, overlord-ticket-card, overlord-peers, overlord-clean",
    )
    .await;
    assert!(!logs.lines().iter().any(|l| l.contains("MISSING")));
    let some = Fake::new().with("FAKE_AGENT_COMMANDS", "overlord-peers,overlord-clean");
    let logs = logged_extensions(
        &some,
        "rpc: ProbeAgent extension MISSING overlord-ticket-card (no ticket cards)",
    )
    .await;
    for line in [
        "rpc: ProbeAgent extensions loaded: overlord-peers, overlord-clean",
        "rpc: ProbeAgent extension MISSING overlord-merge-guard (no merge guard)",
        "rpc: ProbeAgent extension MISSING overlord-processes (no processing queue)",
    ] {
        assert!(logs.has(line), "{line}: {:?}", logs.lines());
    }
    assert!(
        !logs
            .lines()
            .iter()
            .any(|l| l.contains("MISSING overlord-peers"))
    );
    let none = Fake::new();
    let logs = logged_extensions(
        &none,
        "rpc: ProbeAgent extension MISSING overlord-clean (no cleaning of handed-out credential values from tool results)",
    )
    .await;
    assert!(!logs.lines().iter().any(|l| l.contains("extensions loaded")));
}

#[tokio::test]
async fn a_child_that_never_lists_its_commands_is_logged_as_unknown_after_the_command_timeout() {
    let fake = Fake::new().with("FAKE_AGENT_HANG_COMMANDS", "1");
    let clock = clock();
    let (sup, logs, _) = supervisor(&fake, &clock, |_| {});
    let before = clock.sleepers();
    sup.start(&spec(&fake)).await.unwrap();
    sleepers_above(&clock, before).await;
    clock.advance(COMMAND_TIMEOUT);
    logs.until("rpc: ProbeAgent extensions unknown: rpc ProbeAgent get_available_commands: no answer within 30s")
        .await;
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn status_reports_the_context_usage_and_the_compaction_the_agent_states() {
    let fake = Fake::new()
        .with(
            "FAKE_AGENT_CONTEXT",
            r#"{"tokens":1200,"contextWindow":200000,"percent":0.6}"#,
        )
        .with("FAKE_AGENT_COMPACTING", "1");
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert_eq!(
        status.context,
        Some(ContextUsage {
            tokens: Some(1200),
            context_window: 200_000,
            percent: 0.6
        })
    );
    assert!(status.compacting);
    sup.stop(SESSION).await.unwrap();
    let unusable = Fake::new().with(
        "FAKE_AGENT_CONTEXT",
        r#"{"tokens":1,"contextWindow":0,"percent":3.0}"#,
    );
    let (sup, _, _) = supervisor(&unusable, &clock(), |_| {});
    sup.start(&spec(&unusable)).await.unwrap();
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert_eq!((status.context, status.compacting), (None, false));
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn status_says_composer_predictions_only_for_a_child_whose_ready_frame_does() {
    let stock = Fake::new();
    let (sup, _, _) = supervisor(&stock, &clock(), |_| {});
    sup.start(&spec(&stock)).await.unwrap();
    assert!(
        !sup.status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .composer_predictions
    );
    sup.stop(SESSION).await.unwrap();
    let fork = Fake::new().with("FAKE_AGENT_COMPOSER_PREDICTIONS", "1");
    let (sup, _, _) = supervisor(&fork, &clock(), |_| {});
    sup.start(&spec(&fork)).await.unwrap();
    assert!(
        sup.status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .composer_predictions
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_command_the_child_never_answers_fails_at_the_command_timeout_and_a_compact_goes_through()
{
    let fake = Fake::new().with("FAKE_AGENT_HANG_COMMANDS", "1");
    let clock = clock();
    let (sup, _, _) = supervisor(&fake, &clock, |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let compact = sup
        .command(
            SESSION,
            &AgentCommand::Compact {
                custom_instructions: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(compact, json!({ "summary": "s" }));
    let before = clock.sleepers();
    let asking = tokio::spawn({
        let sup = sup.clone();
        async move {
            sup.command(SESSION, &AgentCommand::GetAvailableCommands)
                .await
        }
    });
    sleepers_above(&clock, before).await;
    clock.advance(COMMAND_TIMEOUT);
    let err = asking.await.unwrap().unwrap_err();
    assert_eq!(
        err.message(),
        "rpc ProbeAgent get_available_commands: no answer within 30s"
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_restart_whose_cwd_is_gone_starts_in_the_home_the_host_remembers() {
    let fake = Fake::new();
    let clock = clock();
    let (sup, logs, mut exits) = supervisor(&fake, &clock, |_| {});
    let home = fake.root().to_string_lossy().into_owned();
    sup.home(SESSION, &home, "probe").await.unwrap();
    let worktree = fake.root().join("worktree");
    std::fs::create_dir(&worktree).unwrap();
    let worktree_text = worktree.to_string_lossy().into_owned();
    let mut s = spec(&fake);
    s.cwd = Some(worktree_text.clone());
    sup.start(&s).await.unwrap();
    assert_eq!(
        sup.status(SESSION).await.unwrap().status.unwrap().cwd,
        Some(worktree_text.clone())
    );
    fake.kill(pid_of(&sup).await, Signal::KILL);
    exits.next().await;
    std::fs::remove_dir(&worktree).unwrap();
    clock.advance(ms(1000));
    sup.tick().await;
    assert!(
        logs.has(&format!(
            "rpc: {SESSION}: {worktree_text} is gone; starting in its home {home}"
        )),
        "{:?}",
        logs.lines()
    );
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(status.running);
    assert_eq!(status.cwd, Some(home));
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_prompt_carries_its_pictures_and_its_streaming_behavior_to_the_agent() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let image = ImageContent {
        data: "aGk=".to_owned(),
        mime_type: "image/png".to_owned(),
    };
    sup.prompt(
        SESSION,
        "look",
        Some(StreamingBehavior::FollowUp),
        std::slice::from_ref(&image),
    )
    .await
    .unwrap();
    sup.prompt(SESSION, "plain", None, &[]).await.unwrap();
    sup.stop(SESSION).await.unwrap();
    let prompts: Vec<Value> = recorded(&fake)
        .into_iter()
        .filter(|e| e["type"] == "prompt")
        .collect();
    assert_eq!(prompts[0]["images"], json!([image.to_json()]));
    assert_eq!(prompts[0]["streamingBehavior"], "followUp");
    assert!(prompts[1].get("images").is_none());
    assert!(prompts[1].get("streamingBehavior").is_none());
}

#[tokio::test]
async fn protocol_v2_is_negotiated_only_with_a_child_that_offers_it_on_our_own_terms() {
    // A child that offers v2 on this host's own caps is asked for it once, and the version it agreed is logged.
    let fake = Fake::new().with("FAKE_AGENT_V2", "1");
    let (sup, logs, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    assert!(
        logs.has(&format!("rpc: {SESSION} protocol v2")),
        "{:?}",
        logs.lines()
    );
    let asked = negotiations(&fake);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["type"], json!("negotiate_protocol"));
    assert_eq!(asked[0]["protocolVersion"], json!(2));
    sup.stop(SESSION).await.unwrap();

    // A child that offers v2 but answers anything else: the start still succeeds, and the session keeps v1.
    let fake = Fake::new()
        .with("FAKE_AGENT_V2", "1")
        .with("FAKE_AGENT_V2_REFUSE", "1");
    let (sup, logs, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    assert_eq!(negotiations(&fake).len(), 1);
    assert!(
        logs.has(&format!(
            "rpc: {SESSION} offered protocol v2 but the negotiation failed \
             (rpc {SESSION} negotiate_protocol: Unsupported RPC protocol version: 2); staying on v1"
        )),
        "{:?}",
        logs.lines()
    );
    assert!(!logs.has(&format!("rpc: {SESSION} protocol v2")));
    sup.stop(SESSION).await.unwrap();

    // A v1-only child is never asked: v1 behaviour exactly, no command and no line about a version.
    let fake = Fake::new();
    let (sup, logs, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    assert_eq!(negotiations(&fake).len(), 0);
    assert!(
        !logs.lines().iter().any(|l| l.contains("protocol v2")),
        "{:?}",
        logs.lines()
    );
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn an_answer_past_the_line_cap_round_trips_when_v2_is_negotiated_and_not_before() {
    // v1: the same answer is the transport-limit error, unchanged.
    let fake = Fake::new().with("FAKE_AGENT_ENTRIES_BYTES", "1500000");
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let err = sup
        .command(SESSION, &AgentCommand::GetEntries { since: None })
        .await
        .unwrap_err();
    assert_eq!(
        err.message(),
        "rpc ProbeAgent get_entries: RPC response exceeded the transport limit"
    );
    sup.stop(SESSION).await.unwrap();

    // v2: the answer crosses the pipe as chunks and reaches the caller as the frame it was.
    let fake = Fake::new()
        .with("FAKE_AGENT_V2", "1")
        .with("FAKE_AGENT_ENTRIES_BYTES", "1500000");
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let data = sup
        .command(SESSION, &AgentCommand::GetEntries { since: None })
        .await
        .unwrap();
    assert_eq!(
        data["entries"][0]["text"].as_str().unwrap().len(),
        1_500_000
    );
    assert_eq!(data["leafId"], Value::Null);
    sup.stop(SESSION).await.unwrap();
}

/// A chunk line the child never finished stops it: a chunked stream cannot be resynchronized, so nothing after the
/// violation is decoded.
#[tokio::test]
async fn a_chunk_sequence_that_never_completes_stops_the_child() {
    let fake = Fake::new().with("FAKE_AGENT_V2", "1");
    let (sup, logs, mut exits) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    // The first of two chunks, then a frame the child could not have written mid-sequence.
    fake.processes
        .emit_raw(pid, &chunk_line("rpc-1", 0, 2, 1 << 20, &[b'x'; 1024]));
    fake.processes.emit_raw(pid, r#"{"type":"notice"}"#);
    logs.until(&format!(
        "rpc: {SESSION} protocol violation (rpc chunk sequence interrupted); stopping the child"
    ))
    .await;
    exits.next().await;
    assert!(!fake.processes.alive(pid));
}

/// A chunk past the reassembly ceiling is refused by its metadata: the decoder never allocates on it, and the child
/// that sent it is stopped.
#[tokio::test]
async fn a_chunk_past_the_reassembly_ceiling_stops_the_child() {
    let fake = Fake::new().with("FAKE_AGENT_V2", "1");
    let (sup, logs, mut exits) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    fake.processes.emit_raw(
        pid,
        &chunk_line("rpc-1", 0, 2, (64 * 1024 * 1024) + 1, &[b'x'; 1024]),
    );
    logs.until(&format!(
        "rpc: {SESSION} protocol violation (invalid rpc chunk metadata); stopping the child"
    ))
    .await;
    exits.next().await;
    assert!(!fake.processes.alive(pid));
}

/// A chunk from a child on v1 is the error omp's client raises, never a frame: this is what "a v1-only child keeps
/// v1 behaviour exactly" means on the wire.
#[tokio::test]
async fn a_chunk_before_protocol_negotiation_stops_the_child() {
    let fake = Fake::new();
    let (sup, logs, mut exits) = supervisor(&fake, &clock(), |_| {});
    sup.start(&spec(&fake)).await.unwrap();
    let pid = pid_of(&sup).await;
    fake.processes
        .emit_raw(pid, &chunk_line("rpc-1", 0, 2, 1 << 20, &[b'x'; 1024]));
    logs.until(&format!(
        "rpc: {SESSION} protocol violation (rpc chunk received before protocol negotiation); \
         stopping the child"
    ))
    .await;
    exits.next().await;
    assert!(!fake.processes.alive(pid));
}

#[tokio::test]
async fn stopping_a_home_that_never_started_drops_it() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &clock(), |_| {});
    sup.home(SESSION, &fake.root().to_string_lossy(), "probe")
        .await
        .unwrap();
    assert_eq!(sup.stop(SESSION).await.unwrap(), None);
    assert!(sup.homes().await.unwrap().is_empty());
    assert_eq!(sup.stop("Nobody").await.unwrap(), None);
}
