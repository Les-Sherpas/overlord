#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A node's sessions on the fake session host (`rpc::fake`, its children scripted in memory), the central's frames
//! handed in and the node's frames to the central read back in order.

use std::collections::BTreeMap;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Waker};
use std::time::Duration;

use overlord_core::clock::FakeClock;
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::http::HttpRoute;
use overlord_core::{Env, Error};
use overlord_node_proto::replica::{GeneratedEntry, GeneratedKind, Manifest};
use overlord_node_proto::session::SpawnSpec;
use overlord_node_proto::{
    Body, ErrorCode, EventBody, Frame, FrameId, NodeId, Op, OpBody, SendBody, SendMessage,
    SessionEvent, SpawnBody, StopBody, StopMode,
};
use serde_json::{Value, json};

use super::{NodeSessions, NodeSessionsConfig, Outgoing};
use crate::node::uplink::OutboxFull;
use crate::profile::Profile;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::rpc::watch::WatchFrame;

/// The central's URL as the test node reaches it.
const CENTRAL: &str = "https://central.test";

/// What the node sent the central, in order.
#[derive(Debug, Default)]
struct Sent {
    frames: Mutex<Vec<Body>>,
    blocked: Mutex<Blocked>,
    pause_agent: Mutex<Option<AgentGate>>,
}

#[derive(Debug, Default)]
struct Blocked {
    running: bool,
    terminal: bool,
    transcript: bool,
}

#[derive(Debug)]
struct AgentGate {
    entered: tokio::sync::oneshot::Sender<()>,
    release: mpsc::Receiver<()>,
}

impl Outgoing for Sent {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        if let Body::Event(EventBody { event, .. }) = &body {
            let refused = {
                let blocked = self.blocked.lock().unwrap();
                match event {
                    SessionEvent::Status { status } if status.running => blocked.running,
                    SessionEvent::Status { .. } => blocked.terminal,
                    SessionEvent::Transcript { .. } => blocked.transcript,
                    _ => false,
                }
            };
            if refused {
                return Err(OutboxFull {
                    bytes: 1,
                    frame_bytes: 1,
                    max_bytes: 1,
                });
            }
            if matches!(event, SessionEvent::Agent { .. })
                && let Some(gate) = self.pause_agent.lock().unwrap().take()
            {
                gate.entered.send(()).unwrap();
                // Release even when the status correctly waits behind this enqueue.
                match gate.release.recv_timeout(Duration::from_millis(250)) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => panic!("test abandoned its gate"),
                }
            }
        }
        let mut sent = self.frames.lock().unwrap();
        sent.push(body);
        Ok(u64::try_from(sent.len()).unwrap())
    }
}

impl Sent {
    /// The events sent: session, seq, and what kind.
    fn events(&self) -> Vec<(String, u64, &'static str)> {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .filter_map(|body| match body {
                Body::Event(EventBody {
                    session,
                    seq,
                    event,
                }) => Some((
                    session.clone(),
                    *seq,
                    match event {
                        SessionEvent::Status { .. } => "status",
                        SessionEvent::Agent { .. } => "agent",
                        SessionEvent::AskWithdrawn { .. } => "ask_withdrawn",
                        SessionEvent::Transcript { .. } => "transcript",
                    },
                )),
                _ => None,
            })
            .collect()
    }

    fn last_status(&self) -> overlord_node_proto::session::SessionStatus {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|body| match body {
                Body::Event(EventBody {
                    event: SessionEvent::Status { status },
                    ..
                }) => Some(status.clone()),
                _ => None,
            })
            .unwrap()
    }
}

struct Node {
    sessions: Arc<NodeSessions>,
    rpc: Arc<Mutex<FakeRpc>>,
    sent: Arc<Sent>,
    clock: FakeClock,
    exec: Arc<FakeExec>,
    home: tempfile::TempDir,
}

fn node() -> Node {
    node_with(FakeExec::new())
}

/// A node whose git answers from `exec`'s script.
fn node_with(exec: FakeExec) -> Node {
    node_with_host(exec, FakeHost::of)
}

fn node_with_host(exec: FakeExec, host: impl FnOnce(Arc<Mutex<FakeRpc>>) -> FakeHost) -> Node {
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let sent = Arc::new(Sent::default());
    let clock = FakeClock::new(1_000.0);
    let home = tempfile::tempdir().unwrap();
    let exec = Arc::new(exec);
    let sessions = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(host(Arc::clone(&rpc))),
            home: home.path().to_owned(),
            central: format!("{CENTRAL}/"),
            uplink: Arc::<Sent>::clone(&sent),
            clock: Arc::new(clock.clone()),
            exec: Arc::<FakeExec>::clone(&exec),
            snapshots: home.path().join(".snapshots"),
            sessions_root: home.path().join(".sessions"),
            local: crate::node::local_approval::NodeLocal::with(
                std::sync::Arc::new(crate::node::local_approval::NoConfirm),
                &std::env::temp_dir(),
            ),
            follow: None,
            mesh_relay: None,
        },
        &Env::empty(),
    );
    Node {
        sessions,
        rpc,
        sent,
        clock,
        exec,
        home,
    }
}

fn frame(seq: u64, body: Body) -> Frame {
    Frame::new(
        FrameId(format!("c{seq}")),
        seq,
        NodeId("nd_laptop".to_owned()),
        body,
    )
}

fn spawn(session: &str) -> Body {
    let mut spec = SpawnSpec::blank(session);
    spec.model = Some("m".to_owned());
    spec.label = Some("a home".to_owned());
    Body::Spawn(SpawnBody {
        replica: format!("folders/{}", session.to_lowercase()),
        ticket: None,
        spec,
    })
}

fn send(session: &str, message: SendMessage) -> Body {
    Body::Send(SendBody {
        session: session.to_owned(),
        message,
    })
}

async fn until(mut ready: impl FnMut() -> bool) {
    for _ in 0..1_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never ready");
}

#[tokio::test]
async fn a_spawn_starts_the_session_in_its_replica_reports_its_status_then_forwards_its_agent() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    let replica = node.home.path().join("folders/a");
    assert!(
        replica.is_dir(),
        "the replica is made under the node's home"
    );
    {
        let rpc = node.rpc.lock().unwrap();
        assert_eq!(rpc.calls, ["home A", "start A"]);
        assert_eq!(rpc.specs[0]["cwd"], replica.to_str().unwrap());
        assert_eq!(rpc.specs[0]["model"], "m");
        assert_eq!(rpc.sessions["A"].label, "a home");
    }
    assert_eq!(node.sent.events(), [("A".to_owned(), 1, "status")]);
    let status = node.sent.last_status();
    assert!(status.running);
    assert_eq!(status.pid, Some(501));
    assert_eq!(node.sessions.running(), ["A"]);
    // The agent's events follow the status, in order.
    let event = json!({ "type": "message_end" })
        .as_object()
        .unwrap()
        .clone();
    for watcher in &node.rpc.lock().unwrap().watchers["A"] {
        watcher
            .send(WatchFrame::Event {
                pid: 501,
                seq: 1,
                event: event.clone(),
            })
            .unwrap();
    }
    let sent = Arc::clone(&node.sent);
    until(|| sent.events().len() == 2).await;
    assert_eq!(node.sent.events()[1], ("A".to_owned(), 2, "agent"));
    // A spawn the session host refuses still reports what it knows.
    node.rpc.lock().unwrap().refuse_start = true;
    node.sessions.handle(frame(2, spawn("B"))).await;
    assert_eq!(node.sessions.running(), ["A"]);
}

/// The bytes of every `transcript` event sent, in order, joined.
fn transcript_sent(sent: &Sent) -> String {
    use base64::Engine as _;
    sent.frames
        .lock()
        .unwrap()
        .iter()
        .filter_map(|body| match body {
            Body::Event(EventBody {
                event: SessionEvent::Transcript { data, .. },
                ..
            }) => Some(
                String::from_utf8(
                    base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .unwrap(),
                )
                .unwrap(),
            ),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_tailed_session_file_reaches_the_central_with_the_agent_s_events_each_poll_and_before_its_last_status()
 {
    let node = node();
    let bucket = node.home.path().join(".sessions/-node-home-folders-a");
    std::fs::create_dir_all(&bucket).unwrap();
    let file = bucket.join("s.jsonl");
    std::fs::write(&file, "one\n").unwrap();
    // The central resumes its copy of the node's file: the node reads it under its own sessions root.
    let mut spec = SpawnSpec::blank("A");
    spec.restore = Some("-node-home-folders-a/s.jsonl".to_owned());
    node.sessions
        .handle(frame(
            1,
            Body::Spawn(SpawnBody {
                replica: "folders/a".to_owned(),
                ticket: None,
                spec,
            }),
        ))
        .await;
    assert_eq!(
        node.rpc.lock().unwrap().specs[0]["restore"],
        file.to_str().unwrap()
    );
    node.sessions
        .handle(frame(
            2,
            Body::Tail(overlord_node_proto::TailBody {
                session: "A".to_owned(),
                file: file.to_string_lossy().into_owned(),
                from: 0,
            }),
        ))
        .await;
    assert_eq!(transcript_sent(&node.sent), "one\n");

    std::fs::write(&file, "one\ntwo\n").unwrap();
    let event = json!({ "type": "message_end" })
        .as_object()
        .unwrap()
        .clone();
    for watcher in &node.rpc.lock().unwrap().watchers["A"] {
        watcher
            .send(WatchFrame::Event {
                pid: 501,
                seq: 1,
                event: event.clone(),
            })
            .unwrap();
    }
    let sent = Arc::clone(&node.sent);
    until(|| transcript_sent(&sent) == "one\ntwo\n").await;
    let kinds: Vec<&str> = node.sent.events().iter().map(|e| e.2).collect();
    assert_eq!(kinds, ["status", "transcript", "agent", "transcript"]);

    std::fs::write(&file, "one\ntwo\nthree\n").unwrap();
    node.sessions.poll().await;
    assert_eq!(transcript_sent(&node.sent), "one\ntwo\nthree\n");

    std::fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();
    node.sessions
        .stop(StopBody {
            session: "A".to_owned(),
            mode: StopMode::Kill,
            deadline_secs: 0,
        })
        .await
        .unwrap();
    assert_eq!(transcript_sent(&node.sent), "one\ntwo\nthree\nfour\n");
    let kinds: Vec<&str> = node.sent.events().iter().map(|e| e.2).collect();
    assert_eq!(kinds.last(), Some(&"status"), "{kinds:?}");
    assert_eq!(kinds.get(kinds.len() - 2), Some(&"transcript"), "{kinds:?}");
    // The tail ended with the session: what the file gains after is not sent.
    std::fs::write(&file, "one\ntwo\nthree\nfour\nfive\n").unwrap();
    node.sessions.poll().await;
    assert_eq!(transcript_sent(&node.sent), "one\ntwo\nthree\nfour\n");
}

#[tokio::test]
async fn a_tail_of_a_file_outside_the_node_s_sessions_root_sends_nothing() {
    let node = node();
    let outside = node.home.path().join("folders/secret.jsonl");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "secret\n").unwrap();
    node.sessions
        .handle(frame(
            1,
            Body::Tail(overlord_node_proto::TailBody {
                session: "A".to_owned(),
                file: outside.to_string_lossy().into_owned(),
                from: 0,
            }),
        ))
        .await;
    node.sessions.poll().await;
    assert_eq!(transcript_sent(&node.sent), "");
}

#[tokio::test]
async fn a_send_reaches_the_session_host_as_a_notice_a_prompt_or_an_abort() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    node.sessions
        .handle(frame(
            2,
            send(
                "A",
                SendMessage::Notice {
                    text: "a notice".to_owned(),
                },
            ),
        ))
        .await;
    node.sessions
        .handle(frame(
            3,
            send(
                "A",
                SendMessage::Prompt {
                    text: "hi".to_owned(),
                    behavior: None,
                    images: Vec::new(),
                },
            ),
        ))
        .await;
    node.sessions
        .handle(frame(4, send("A", SendMessage::Abort)))
        .await;
    assert_eq!(
        node.rpc.lock().unwrap().calls,
        [
            "home A",
            "start A",
            "prompt A a notice",
            "prompt A hi",
            "abort A"
        ]
    );
}

#[tokio::test]
async fn a_spawned_session_runs_with_its_layer_and_the_central_s_url_so_its_mcp_and_merge_guard_reach_the_central()
 {
    let node = node();
    let layer =
        crate::bind::session_layer("Ann", Some(Profile::Worker), false, "/test/w", "ovl_a_ann");
    let Body::Spawn(mut body) = spawn("Ann") else {
        unreachable!("spawn builds a spawn")
    };
    body.spec.env = layer.clone();
    node.sessions.handle(frame(1, Body::Spawn(body))).await;
    let env: BTreeMap<String, String> =
        serde_json::from_value(node.rpc.lock().unwrap().specs[0]["env"].clone()).unwrap();
    let mut want = layer;
    want.insert("OVERLORD_URL".to_owned(), CENTRAL.to_owned());
    assert_eq!(
        env, want,
        "the extensions' identity (OVERLORD_SESSION, OVERLORD_PROFILE, OVERLORD_KEY) and the central's URL and the session's token"
    );
    // The managed `overlord` entry of the node's mcp.json names only variables the session's environment binds.
    let entry = crate::omp::managed_entry().to_string();
    let named: Vec<&str> = entry
        .split("${")
        .skip(1)
        .filter_map(|rest| rest.split('}').next())
        .collect();
    assert_eq!(named, ["OVERLORD_URL", "OVERLORD_TOKEN"], "{entry}");
    for var in named {
        assert!(env.get(var).is_some_and(|v| !v.is_empty()), "{var} unbound");
    }

    // The session's merge guard asks the central with the session's token, and refuses a merge.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let route = {
        let asked = Arc::clone(&asked);
        HttpRoute::from_fn(move |request| {
            let body: Value = serde_json::from_slice(request.body()).unwrap();
            asked.lock().unwrap().push((
                request.uri().path().to_owned(),
                request.headers()["authorization"]
                    .to_str()
                    .unwrap()
                    .to_owned(),
                body["argv"].clone(),
            ));
            let facts = json!({"main": "Lead", "row_owner": null});
            let ran = json!({"code": 0, "stdout": facts.to_string(), "stderr": ""});
            overlord_testkit::json_reply(200, &[], ran.to_string().into_bytes())
        })
    };
    let guard_env = env.iter().fold(
        Env::for_tests()
            .with_http_route(CENTRAL, route)
            .with("HOME", "/nonexistent-home"),
        |e, (k, v)| e.with(k, v.clone()),
    );
    let request = json!({
        "tool": "bash",
        "input": {"command": "gh pr merge 5 --repo o/r --squash"},
        "cwd": "/",
        "state": null,
    });
    let exec = FakeExec::new()
        .on("bash -ic", Ran::ok(""))
        .otherwise(Ran::code(1));
    let reply = crate::guard::check::check(&request, &guard_env, &exec).unwrap();
    assert_eq!(reply["block"], json!(true), "{reply}");
    assert!(
        reply["reason"]
            .as_str()
            .unwrap()
            .starts_with("merge guard: refused before it ran (rule `gh-pr-merge`)"),
        "{reply}"
    );
    let asked = asked.lock().unwrap();
    assert!(!asked.is_empty(), "the guard never asked the central");
    for (path, authorization, argv) in asked.iter() {
        assert_eq!(path, "/api/verb");
        assert_eq!(authorization, "Bearer ovl_a_ann");
        let argv: Vec<&str> = argv
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(argv[..4], ["guard", "facts", "--project", "/test/w"]);
    }
}

#[tokio::test]
async fn a_quiet_stop_waits_for_the_turn_to_end_and_a_kill_does_not() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    node.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut("A")
        .unwrap()
        .settled = Some(false);
    node.sessions
        .handle(frame(
            2,
            Body::Stop(StopBody {
                session: "A".to_owned(),
                mode: StopMode::Quiet,
                deadline_secs: 30,
            }),
        ))
        .await;
    let clock = node.clock.clone();
    until(|| clock.sleepers() > 0).await;
    // A spawn of A while its stop is under way is refused: the child the stop ends must not be the new one.
    node.sessions.handle(frame(3, spawn("A"))).await;
    assert_eq!(node.rpc.lock().unwrap().calls, ["home A", "start A"]);
    node.clock.advance(Duration::from_secs(1));
    let clock = node.clock.clone();
    until(|| clock.sleepers() > 0).await;
    assert!(
        !node
            .rpc
            .lock()
            .unwrap()
            .calls
            .contains(&"stop A".to_owned()),
        "mid-turn: not stopped yet"
    );
    assert!(node.sent.last_status().running, "no last status yet");
    node.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut("A")
        .unwrap()
        .settled = Some(true);
    node.clock.advance(Duration::from_secs(1));
    let sent = Arc::clone(&node.sent);
    until(|| !sent.last_status().running).await;
    assert_eq!(node.rpc.lock().unwrap().calls.last().unwrap(), "stop A");
    assert_eq!(node.sessions.running(), Vec::<String>::new());
    // Once stopped, A spawns again.
    node.sessions.handle(frame(4, spawn("A"))).await;
    assert_eq!(node.rpc.lock().unwrap().calls.last().unwrap(), "start A");

    // Past its deadline, a turn that never ends is stopped anyway; a kill stops at once.
    node.sessions.handle(frame(3, spawn("B"))).await;
    node.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut("B")
        .unwrap()
        .settled = Some(false);
    let stopping = tokio::spawn({
        let sessions = Arc::clone(&node.sessions);
        async move {
            sessions
                .stop(StopBody {
                    session: "B".to_owned(),
                    mode: StopMode::Quiet,
                    deadline_secs: 2,
                })
                .await
        }
    });
    for _ in 0..2 {
        let clock = node.clock.clone();
        until(|| clock.sleepers() > 0).await;
        node.clock.advance(Duration::from_secs(1));
    }
    stopping.await.unwrap().unwrap();
    assert_eq!(node.rpc.lock().unwrap().calls.last().unwrap(), "stop B");
    node.sessions.handle(frame(4, spawn("C"))).await;
    node.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut("C")
        .unwrap()
        .settled = Some(false);
    node.sessions
        .stop(StopBody {
            session: "C".to_owned(),
            mode: StopMode::Kill,
            deadline_secs: 60,
        })
        .await
        .unwrap();
    assert_eq!(node.rpc.lock().unwrap().calls.last().unwrap(), "stop C");
}

#[tokio::test]
async fn a_poll_reports_what_changed_and_the_sessions_the_host_resumed() {
    let node = node();
    // Resumed by the node's session host at its start: reported from 1, the central starts its count again.
    node.rpc.lock().unwrap().child("R");
    node.sessions.poll().await;
    assert_eq!(node.sent.events(), [("R".to_owned(), 1, "status")]);
    node.sessions.poll().await;
    assert_eq!(node.sent.events().len(), 1, "nothing changed: nothing sent");
    node.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut("R")
        .unwrap()
        .settled = Some(false);
    node.sessions.poll().await;
    assert_eq!(node.sent.events()[1], ("R".to_owned(), 2, "status"));
    assert_eq!(node.sent.last_status().settled, Some(false));
    // A session the host no longer knows leaves the load, and the central hears it not running, once.
    node.rpc.lock().unwrap().sessions.remove("R");
    node.sessions.poll().await;
    assert_eq!(node.sessions.running(), Vec::<String>::new());
    assert_eq!(node.sent.events()[2], ("R".to_owned(), 3, "status"));
    assert!(!node.sent.last_status().running);
    node.sessions.poll().await;
    assert_eq!(node.sent.events().len(), 3);
    // A frame a node does not run is refused, not run.
    node.sessions
        .handle(frame(
            9,
            Body::Ack(overlord_node_proto::AckBody { through: 1 }),
        ))
        .await;
    assert_eq!(node.rpc.lock().unwrap().calls, Vec::<String>::new());
}

#[tokio::test]
async fn a_spawn_outside_the_node_s_home_is_refused_and_reported_not_running() {
    let node = node();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), node.home.path().join("out")).unwrap();
    for replica in ["../x", "/etc", "", "folders/../../x", "out/x"] {
        let mut spec = SpawnSpec::blank("A");
        spec.label = Some("a home".to_owned());
        node.sessions
            .handle(frame(
                1,
                Body::Spawn(SpawnBody {
                    replica: replica.to_owned(),
                    ticket: None,
                    spec,
                }),
            ))
            .await;
        assert_eq!(
            node.rpc.lock().unwrap().calls,
            Vec::<String>::new(),
            "{replica:?} is not run"
        );
        assert!(!node.sent.last_status().running, "{replica:?}");
    }
    assert!(!outside.path().join("x").exists());
}

#[tokio::test]
async fn a_stop_of_a_session_the_node_does_not_run_still_tells_the_central_it_is_not_running() {
    let node = node();
    let _ = node
        .sessions
        .stop(StopBody {
            session: "Z".to_owned(),
            mode: StopMode::Quiet,
            deadline_secs: 60,
        })
        .await;
    assert_eq!(node.sent.events(), [("Z".to_owned(), 1, "status")]);
    assert!(!node.sent.last_status().running);
}

fn kill(session: &str) -> StopBody {
    StopBody {
        session: session.to_owned(),
        mode: StopMode::Kill,
        deadline_secs: 0,
    }
}

fn quiet(session: &str) -> StopBody {
    StopBody {
        session: session.to_owned(),
        mode: StopMode::Quiet,
        deadline_secs: 60,
    }
}

fn assert_pending<T>(future: Pin<&mut impl Future<Output = T>>) {
    assert!(
        future
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
}

#[tokio::test]
async fn kill_expedites_a_quiet_stop_without_stopping_a_reopened_child() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    let old_child = node.sent.last_status().pid;
    node.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut("A")
        .unwrap()
        .settled = Some(false);
    let mut waiting = pin!(node.sessions.stop(quiet("A")));
    // Reservation happens at call time, before the stop future is polled.
    node.sessions.handle(frame(2, spawn("A"))).await;
    assert_eq!(node.rpc.lock().unwrap().calls, ["home A", "start A"]);
    assert_pending(waiting.as_mut());
    until(|| node.clock.sleepers() > 0).await;

    let mut killed = pin!(node.sessions.stop(kill("A")));
    let mut duplicate = pin!(node.sessions.stop(kill("A")));
    assert_pending(killed.as_mut());
    assert_pending(duplicate.as_mut());
    node.sessions.handle(frame(3, spawn("A"))).await;
    assert_eq!(node.rpc.lock().unwrap().calls, ["home A", "start A"]);

    // No clock advance: Kill must wake the existing stop, not wait for Quiet's next poll.
    until(|| !node.sent.last_status().running).await;
    killed.await.unwrap();
    duplicate.await.unwrap();
    assert_eq!(
        node.rpc.lock().unwrap().calls,
        ["home A", "start A", "stop A"]
    );

    node.sessions.handle(frame(4, spawn("A"))).await;
    assert_ne!(node.sent.last_status().pid, old_child);
    node.clock.advance(Duration::from_secs(60));
    waiting.await.unwrap();
    node.sessions.poll().await;
    assert!(node.sent.last_status().running);
    assert_eq!(
        node.rpc.lock().unwrap().calls,
        ["home A", "start A", "stop A", "home A", "start A"]
    );
}

#[tokio::test]
async fn kill_and_quiet_return_the_same_backend_stop_error() {
    let node = node_with_host(FakeExec::new(), |_| FakeHost::down());
    let mut waiting = pin!(node.sessions.stop(quiet("A")));
    assert_pending(waiting.as_mut());
    until(|| node.clock.sleepers() > 0).await;

    let mut killed = pin!(node.sessions.stop(kill("A")));
    assert_pending(killed.as_mut());
    until(|| node.clock.sleepers() == 0).await;
    let failure = Err(Error::Unavailable(
        "no session host is running: stop".to_owned(),
    ));
    assert_eq!(killed.await, failure);
    assert_eq!(waiting.await, failure);
    assert_eq!(node.sent.events(), Vec::<(String, u64, &str)>::new());
}

#[tokio::test]
async fn a_full_outbox_retries_a_terminal_status_even_after_the_home_is_gone() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    node.sent.blocked.lock().unwrap().terminal = true;

    node.sessions.stop(kill("A")).await.unwrap();
    assert!(!node.rpc.lock().unwrap().sessions.contains_key("A"));
    assert_eq!(node.sessions.running(), Vec::<String>::new());
    assert!(node.sent.last_status().running);

    node.sessions.poll().await;
    assert_eq!(node.sent.events(), [("A".to_owned(), 1, "status")]);
    node.sent.blocked.lock().unwrap().terminal = false;
    node.sessions.poll().await;
    node.sessions.poll().await;
    assert_eq!(
        node.sent.events(),
        [("A".to_owned(), 1, "status"), ("A".to_owned(), 2, "status")]
    );
    let stopped = node.sent.last_status();
    assert!(!stopped.running);
    assert_eq!(stopped.session.as_deref(), Some("/s/A.jsonl"));
}

#[tokio::test]
async fn a_terminal_status_waits_for_the_last_transcript_piece_to_be_queued() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    let bucket = node.home.path().join(".sessions/bucket");
    std::fs::create_dir_all(&bucket).unwrap();
    let file = bucket.join("a.jsonl");
    std::fs::write(&file, "first\n").unwrap();
    node.sessions
        .handle(frame(
            2,
            Body::Tail(overlord_node_proto::TailBody {
                session: "A".to_owned(),
                file: file.to_string_lossy().into_owned(),
                from: 0,
            }),
        ))
        .await;
    assert_eq!(transcript_sent(&node.sent), "first\n");

    std::fs::write(&file, "first\nlast\n").unwrap();
    node.sent.blocked.lock().unwrap().transcript = true;
    node.sessions.stop(kill("A")).await.unwrap();
    assert_eq!(transcript_sent(&node.sent), "first\n");
    assert!(node.sent.last_status().running);

    node.sent.blocked.lock().unwrap().transcript = false;
    node.sessions.poll().await;
    assert_eq!(transcript_sent(&node.sent), "first\nlast\n");
    assert!(!node.sent.last_status().running);
    assert_eq!(
        node.sent.events(),
        [
            ("A".to_owned(), 1, "status"),
            ("A".to_owned(), 2, "transcript"),
            ("A".to_owned(), 3, "transcript"),
            ("A".to_owned(), 4, "status"),
        ]
    );
}

#[tokio::test]
async fn an_unreadable_terminal_tail_does_not_hold_back_the_stopped_status() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    let bucket = node.home.path().join(".sessions/bucket");
    std::fs::create_dir_all(&bucket).unwrap();
    let file = bucket.join("a.jsonl");
    std::fs::write(&file, "first\n").unwrap();
    node.sessions
        .handle(frame(
            2,
            Body::Tail(overlord_node_proto::TailBody {
                session: "A".to_owned(),
                file: file.to_string_lossy().into_owned(),
                from: 0,
            }),
        ))
        .await;

    std::fs::write(&file, "first\nmissing\n").unwrap();
    let moved_bucket = bucket.with_extension("moved");
    std::fs::rename(&bucket, &moved_bucket).unwrap();
    // A non-directory ancestor makes transcript I/O fail even for a privileged test runner.
    std::fs::write(&bucket, "").unwrap();

    node.sessions.stop(kill("A")).await.unwrap();
    assert!(!node.sent.last_status().running);
    assert_eq!(transcript_sent(&node.sent), "first\n");

    std::fs::remove_file(&bucket).unwrap();
    std::fs::rename(&moved_bucket, &bucket).unwrap();
    node.sessions.poll().await;
    assert_eq!(
        node.sent.events(),
        [
            ("A".to_owned(), 1, "status"),
            ("A".to_owned(), 2, "transcript"),
            ("A".to_owned(), 3, "status"),
        ]
    );
}

#[tokio::test]
async fn a_new_start_supersedes_a_pending_stop_even_if_its_running_status_must_retry() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    let old_child = node.sent.last_status().pid;
    node.sent.blocked.lock().unwrap().terminal = true;
    node.sessions.stop(kill("A")).await.unwrap();

    node.sent.blocked.lock().unwrap().running = true;
    node.sessions.handle(frame(2, spawn("A"))).await;
    node.sent.blocked.lock().unwrap().terminal = false;
    node.sessions.poll().await;
    assert_eq!(node.sent.events(), [("A".to_owned(), 1, "status")]);

    node.sent.blocked.lock().unwrap().running = false;
    node.sessions.poll().await;
    node.sessions.poll().await;
    let running = node.sent.last_status();
    assert!(running.running);
    assert_ne!(running.pid, old_child);
    assert_eq!(
        node.sent.events(),
        [("A".to_owned(), 1, "status"), ("A".to_owned(), 2, "status")]
    );
}

#[tokio::test]
async fn an_unavailable_status_probe_does_not_confirm_a_stop() {
    let node = node_with_host(FakeExec::new(), |_| FakeHost::down());
    assert_eq!(
        node.sessions.stop(kill("A")).await,
        Err(Error::Unavailable(
            "no session host is running: stop".to_owned()
        ))
    );
    node.sessions.poll().await;
    assert_eq!(node.sent.events(), Vec::<(String, u64, &str)>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_watch_and_status_frames_are_queued_in_session_sequence_order() {
    let node = node();
    node.sessions.handle(frame(1, spawn("A"))).await;
    let (entered, agent_is_in_send) = tokio::sync::oneshot::channel();
    let (release, wait_for_status) = mpsc::channel();
    *node.sent.pause_agent.lock().unwrap() = Some(AgentGate {
        entered,
        release: wait_for_status,
    });
    let event = json!({ "type": "message_end" })
        .as_object()
        .unwrap()
        .clone();
    {
        let mut rpc = node.rpc.lock().unwrap();
        rpc.sessions.get_mut("A").unwrap().settled = Some(false);
        rpc.watchers["A"][0]
            .send(WatchFrame::Event {
                pid: 501,
                seq: 1,
                event,
            })
            .unwrap();
    }
    agent_is_in_send.await.unwrap();

    node.sessions.poll().await;
    // The test sink waits for this status, or times out when the status is properly serialized behind it.
    match release.send(()) {
        Ok(()) | Err(mpsc::SendError(())) => {}
    }
    until(|| node.sent.events().len() == 3).await;
    assert_eq!(
        node.sent.events(),
        [
            ("A".to_owned(), 1, "status"),
            ("A".to_owned(), 2, "agent"),
            ("A".to_owned(), 3, "status"),
        ]
    );
    assert_eq!(node.sent.last_status().settled, Some(false));
}

fn op(replica: &str, epoch: u64, op: Op) -> Body {
    Body::Op(OpBody {
        replica: replica.to_owned(),
        epoch,
        op,
    })
}

impl Sent {
    fn last(&self) -> Body {
        self.frames.lock().unwrap().last().cloned().unwrap()
    }

    /// The manifest the node's `artifact` frames carry, rebuilt from its pieces.
    fn manifest(&self) -> Manifest {
        use base64::Engine as _;
        let mut bytes = Vec::new();
        for body in self.frames.lock().unwrap().iter() {
            if let Body::Artifact(piece) = body {
                assert_eq!(piece.offset, u64::try_from(bytes.len()).unwrap());
                bytes.extend(
                    base64::engine::general_purpose::STANDARD
                        .decode(&piece.data)
                        .unwrap(),
                );
            }
        }
        serde_json::from_slice(&bytes).unwrap()
    }

    fn has_artifact(&self) -> bool {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .any(|b| matches!(b, Body::Artifact(_)))
    }
}

/// Wait, up to 5 s of real time, until `done` holds: a snapshot runs in a task of its own, on a blocking thread.
async fn until_snapshot_sent(done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not done within 5 s");
}

#[tokio::test]
async fn an_op_at_an_epoch_older_than_one_taken_is_refused_with_stale_epoch_whatever_the_op() {
    let node = node();
    std::fs::create_dir_all(node.home.path().join("folders/a")).unwrap();
    let snapshot = || Op::Snapshot {
        generated: Vec::new(),
    };
    node.sessions
        .handle(frame(1, op("folders/a", 3, snapshot())))
        .await;
    until_snapshot_sent(|| node.sent.has_artifact()).await;
    let every_op = [
        snapshot(),
        Op::Restore {
            artifact: overlord_node_proto::Sha256::parse(&"cd".repeat(32)).unwrap(),
        },
        Op::Fetch {
            refs: vec!["refs/heads/feat/a".to_owned()],
        },
        Op::Run {
            request: "rq_1".to_owned(),
            command: "brew --version".to_owned(),
        },
    ];
    for (seq, stale) in (2..).zip(every_op) {
        node.sessions
            .handle(frame(seq, op("folders/a", 2, stale.clone())))
            .await;
        let Body::Error(error) = node.sent.last() else {
            panic!("{stale:?} at a stale epoch is answered with an error");
        };
        assert_eq!(error.code, ErrorCode::StaleEpoch, "{stale:?}");
        assert_eq!(error.of, Some(FrameId(format!("c{seq}"))));
    }
    assert!(
        node.exec.calls().is_empty(),
        "a folder without git runs no git"
    );
}

#[tokio::test]
async fn a_snapshot_answers_the_replica_s_manifest_without_its_generated_content() {
    let node = node_with(
        FakeExec::new()
            .on("ls-files", Ran::ok("target/\0.env.local\0"))
            .on("check-ignore", Ran::ok("target\0"))
            .on("rev-parse", Ran::code(1)),
    );
    let replica = node.home.path().join("worktrees/brew");
    std::fs::create_dir_all(replica.join(".git")).unwrap();
    std::fs::create_dir_all(replica.join("target/debug")).unwrap();
    std::fs::create_dir_all(replica.join("src")).unwrap();
    std::fs::write(replica.join("target/debug/brew"), "binary").unwrap();
    std::fs::write(replica.join("src/main.rs"), "fn main() {}").unwrap();
    std::fs::write(replica.join(".env.local"), "TOKEN=x").unwrap();
    let generated = vec![GeneratedEntry {
        glob: "target/".to_owned(),
        kind: GeneratedKind::BuildOutput,
    }];
    node.sessions
        .handle(frame(
            1,
            op("worktrees/brew", 1, Op::Snapshot { generated }),
        ))
        .await;
    until_snapshot_sent(|| node.sent.has_artifact()).await;
    let manifest = node.sent.manifest();
    let paths: Vec<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, [".env.local", "src/main.rs"]);
    assert_eq!(
        manifest.bundle, None,
        "a repository with no commit has no bundle"
    );
}

#[tokio::test]
async fn a_failed_snapshot_answers_its_op_with_op_failed_and_makes_nothing() {
    let node = node();
    node.sessions
        .handle(frame(
            1,
            op(
                "folders/none",
                1,
                Op::Snapshot {
                    generated: Vec::new(),
                },
            ),
        ))
        .await;
    until_snapshot_sent(|| !node.sent.frames.lock().unwrap().is_empty()).await;
    let sent = node.sent.frames.lock().unwrap().clone();
    let [Body::Error(error)] = sent.as_slice() else {
        panic!("{sent:?} is not one error frame");
    };
    assert_eq!(error.code, ErrorCode::OpFailed);
    assert_eq!(error.of, Some(FrameId("c1".to_owned())));
    assert!(error.detail.contains("folders/none"), "{}", error.detail);
    assert!(!node.home.path().join("folders").exists());
}

#[tokio::test]
async fn a_snapshot_under_way_holds_no_other_frame_of_the_node() {
    let node = node();
    std::fs::create_dir_all(node.home.path().join("folders/a")).unwrap();
    let held = node.sessions.snapshotting.lock().await;
    node.sessions
        .handle(frame(
            1,
            op(
                "folders/a",
                1,
                Op::Snapshot {
                    generated: Vec::new(),
                },
            ),
        ))
        .await;
    node.sessions.handle(frame(2, spawn("B"))).await;
    assert_eq!(
        node.rpc.lock().unwrap().calls,
        ["home B", "start B"],
        "the spawn ran while the snapshot waits"
    );
    assert!(!node.sent.has_artifact());
    drop(held);
    until_snapshot_sent(|| node.sent.has_artifact()).await;
}
