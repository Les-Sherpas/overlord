#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{EventBody, NodeId, SessionEvent};
use serde_json::{Map, Value, json};

use super::PlacedSessions;
use crate::rpc::watch::{Queue, WatchFrame};

fn laptop() -> NodeId {
    NodeId("nd_laptop".to_owned())
}

fn status(pid: u32, settled: bool) -> SessionStatus {
    SessionStatus {
        running: true,
        ready: true,
        session: Some("/s/A.jsonl".to_owned()),
        settled: Some(settled),
        pid: Some(pid),
        argv: vec!["omp".to_owned()],
        asking: false,
        cwd: Some("/home/ada/.overlord/home/folders/a".to_owned()),
        context: None,
        compacting: false,
        composer_predictions: false,
    }
}

fn event(seq: u64, event: SessionEvent) -> EventBody {
    EventBody {
        session: "A".to_owned(),
        seq,
        event,
    }
}

fn agent(n: i64) -> Map<String, Value> {
    json!({ "type": "message_update", "n": n })
        .as_object()
        .unwrap()
        .clone()
}

#[test]
fn a_status_comes_from_the_events_in_seq_order_and_an_event_1_starts_the_count_again() {
    let placed = PlacedSessions::default();
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    assert_eq!(placed.get("A").unwrap().status, None);
    let take = |seq, pid, settled| {
        placed.event(
            &laptop(),
            "laptop",
            event(
                seq,
                SessionEvent::Status {
                    status: status(pid, settled),
                },
            ),
        );
    };
    take(1, 7, true);
    take(3, 7, false);
    take(2, 7, true);
    take(3, 7, true);
    assert_eq!(
        placed.get("A").unwrap().status,
        Some(status(7, false)),
        "2 and the second 3 are dropped"
    );
    // The node restarted and reports the session again from 1.
    take(1, 9, true);
    assert_eq!(placed.get("A").unwrap().status, Some(status(9, true)));
}

#[tokio::test]
async fn a_watch_gets_a_hello_then_the_agent_s_events_then_a_reset_when_the_child_changes() {
    let placed = PlacedSessions::default();
    assert!(
        placed
            .watch("A")
            .unwrap_err()
            .message()
            .contains("not placed")
    );
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    assert!(
        placed
            .watch("A")
            .unwrap_err()
            .message()
            .contains("not running")
    );
    placed.event(
        &laptop(),
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: status(7, false),
            },
        ),
    );
    let mut watch = placed.watch("A").unwrap();
    for (seq, n) in [(2, 1), (3, 2)] {
        placed.event(
            &laptop(),
            "laptop",
            event(
                seq,
                SessionEvent::Agent {
                    pid: 7,
                    event: agent(n),
                },
            ),
        );
    }
    placed.event(
        &laptop(),
        "laptop",
        event(
            4,
            SessionEvent::Status {
                status: status(8, true),
            },
        ),
    );
    let mut frames = Vec::new();
    for _ in 0..4 {
        frames.push(watch.next().await.unwrap());
    }
    assert_eq!(watch.next().await, None, "the reset ends the watch");
    assert_eq!(
        frames,
        [
            WatchFrame::Hello {
                pid: 7,
                busy: true,
                queue: Queue::default(),
                session: Some("/s/A.jsonl".to_owned()),
                from: 0,
            },
            WatchFrame::Event {
                pid: 7,
                seq: 1,
                event: agent(1)
            },
            WatchFrame::Event {
                pid: 7,
                seq: 2,
                event: agent(2)
            },
            WatchFrame::Reset {
                reason: "the session's child stopped or changed".to_owned()
            },
        ]
    );
}

#[test]
fn only_the_central_places_a_session_and_a_node_s_event_of_another_is_dropped() {
    let placed = PlacedSessions::default();
    let other = NodeId("nd_box".to_owned());
    // A node names sessions it was never given: nothing is placed.
    for session in ["A", "FizzyMeitner"] {
        placed.event(
            &laptop(),
            "laptop",
            EventBody {
                session: session.to_owned(),
                seq: 1,
                event: SessionEvent::Status {
                    status: status(3, true),
                },
            },
        );
    }
    assert_eq!(placed.all(), []);
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    let view = placed.get("A").unwrap();
    assert_eq!(
        (view.node, view.node_name.as_str(), view.replica.as_str()),
        (laptop(), "laptop", "folders/a")
    );
    // Another node's event of A is dropped.
    placed.event(
        &other,
        "box",
        event(
            1,
            SessionEvent::Status {
                status: status(7, true),
            },
        ),
    );
    assert_eq!(placed.get("A").unwrap().status, None);
    assert!(
        placed
            .place("A", &other, "box", "folders/a")
            .unwrap_err()
            .message()
            .contains("on node laptop already")
    );
    assert!(placed.home("A", "/w", "a home"));
    assert!(placed.rename("A", "renamed"));
    assert!(!placed.home("C", "/w", "x"));
    assert!(!placed.rename("C", "x"));
    let view = placed.get("A").unwrap();
    assert_eq!(
        (view.cwd.as_deref(), view.label.as_str()),
        (Some("/w"), "renamed")
    );
    assert_eq!(placed.all().len(), 1);
    placed.forget("A");
    assert_eq!(placed.get("A"), None);
}
