#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A node's sessions on the fake session host (`rpc::fake`, its children scripted in memory), the central's frames
//! handed in and the node's frames to the central read back in order.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::http::HttpRoute;
use overlord_node_proto::session::SpawnSpec;
use overlord_node_proto::{
    Body, EventBody, Frame, FrameId, NodeId, SendBody, SendMessage, SessionEvent, SpawnBody,
    StopBody, StopMode,
};
use serde_json::{Value, json};

use super::{NodeSessions, Outgoing};
use crate::node::uplink::OutboxFull;
use crate::profile::Profile;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::rpc::watch::WatchFrame;

/// The central's URL as the test node reaches it.
const CENTRAL: &str = "https://central.test";

/// What the node sent the central, in order.
#[derive(Debug, Default)]
struct Sent(Mutex<Vec<Body>>);

impl Outgoing for Sent {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        let mut sent = self.0.lock().unwrap();
        sent.push(body);
        Ok(u64::try_from(sent.len()).unwrap())
    }
}

impl Sent {
    /// The events sent: session, seq, and what kind.
    fn events(&self) -> Vec<(String, u64, &'static str)> {
        self.0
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
                    },
                )),
                _ => None,
            })
            .collect()
    }

    fn last_status(&self) -> overlord_node_proto::session::SessionStatus {
        self.0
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
    home: tempfile::TempDir,
}

fn node() -> Node {
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let sent = Arc::new(Sent::default());
    let clock = FakeClock::new(1_000.0);
    let home = tempfile::tempdir().unwrap();
    let sessions = NodeSessions::new(
        Arc::new(FakeHost::of(Arc::clone(&rpc))),
        home.path().to_owned(),
        &format!("{CENTRAL}/"),
        Arc::<Sent>::clone(&sent),
        Arc::new(clock.clone()),
    );
    Node {
        sessions,
        rpc,
        sent,
        clock,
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
