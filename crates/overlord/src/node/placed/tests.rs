#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_db::{Db, testdb};
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{EventBody, NodeId, SessionEvent};
use serde_json::{Map, Value, json};

use super::{AfterStop, PlacedSessions, ReviewPlacement};
use crate::node::offline::{OfflineChoice, ParkReason};
use crate::rpc::watch::{Queue, WatchFrame};
use crate::store::sessions::{add_node_session, node_sessions, set_session_node};
use crate::store::workspaces::{WorkspaceFields, init_workspace};

fn laptop() -> NodeId {
    NodeId("nd_laptop".to_owned())
}

/// Placements kept on a fresh test db.
fn fresh() -> PlacedSessions {
    PlacedSessions::load(Arc::new(Mutex::new(testdb()))).unwrap()
}

/// A second `PlacedSessions` on `db`: what a restarted central reads back.
fn reloaded(db: &Arc<Mutex<Db>>) -> PlacedSessions {
    PlacedSessions::load(Arc::clone(db)).unwrap()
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
        failed: None,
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
    let placed = fresh();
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
    let placed = fresh();
    assert!(
        placed
            .watch("A", |_| None)
            .unwrap_err()
            .message()
            .contains("not placed")
    );
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    assert!(
        placed
            .watch("A", |_| None)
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
    let mut watch = placed.watch("A", |_| None).unwrap();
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
                resumed: false,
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

#[tokio::test]
async fn closing_a_remote_watch_releases_its_registration_without_waiting_for_an_event() {
    let placed = fresh();
    let node = laptop();
    placed.place("A", &node, "laptop", "folders/a").unwrap();
    placed.event(
        &node,
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: status(7, true),
            },
        ),
    );
    let abandoned = placed.watch("A", |_| None).unwrap();
    let mut active = placed.watch("A", |_| None).unwrap();
    drop(abandoned);
    assert_eq!(placed.sessions().get("A").unwrap().watchers.len(), 1);
    assert!(matches!(
        active.next().await,
        Some(WatchFrame::Hello { pid: 7, .. })
    ));

    placed.event(
        &node,
        "laptop",
        event(
            2,
            SessionEvent::Status {
                status: status(8, true),
            },
        ),
    );
    let mut replacement = placed.watch("A", |_| None).unwrap();
    assert!(matches!(
        active.next().await,
        Some(WatchFrame::Reset { .. })
    ));
    assert!(active.next().await.is_none());
    drop(active);
    assert_eq!(placed.sessions().get("A").unwrap().watchers.len(), 1);
    assert!(matches!(
        replacement.next().await,
        Some(WatchFrame::Hello { pid: 8, .. })
    ));
    drop(replacement);
    assert!(placed.sessions().get("A").unwrap().watchers.is_empty());
}

#[test]
fn only_the_central_places_a_session_and_a_node_s_event_of_another_is_dropped() {
    let placed = fresh();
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
    placed.event(
        &laptop(),
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: status(7, true),
            },
        ),
    );
    assert!(
        placed
            .place("A", &other, "box", "folders/a")
            .unwrap_err()
            .message()
            .contains("runs on node laptop already")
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

fn not_running(seq: u64) -> EventBody {
    event(
        seq,
        SessionEvent::Status {
            status: SessionStatus::not_running(Some(status(7, true))),
        },
    )
}

#[test]
fn a_retry_spawn_never_replaces_a_placement_whose_spawn_may_be_in_flight() {
    let placed = fresh();
    let other = NodeId("nd_box".to_owned());
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    // The laptop took the spawn (or may have): no status yet.
    let refused = placed.place("A", &other, "box", "folders/a").unwrap_err();
    assert!(
        refused.message().contains("has not reported it yet"),
        "{refused:?}"
    );
    assert_eq!(placed.get("A").unwrap().node, laptop());
    // The node refused the spawn frame: nothing runs, and the session may go elsewhere.
    placed.not_started("A");
    placed.place("A", &other, "box", "folders/a").unwrap();
    assert_eq!(placed.get("A").unwrap().node, other);

    // The node reports the child not running: replaced.
    placed.event(&other, "box", not_running(1));
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    assert_eq!(placed.get("A").unwrap().node, laptop());
}

#[test]
fn a_session_stopping_is_neither_placed_again_until_its_node_reports_it_stopped() {
    let placed = fresh();
    let other = NodeId("nd_box".to_owned());
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    placed.event(
        &laptop(),
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: status(7, true),
            },
        ),
    );
    assert!(placed.stopping("A", AfterStop::Forget));
    // The node acknowledged the stop but its child still runs (the quiet wait): no new placement anywhere.
    for node in [laptop(), other.clone()] {
        let refused = placed.place("A", &node, "n", "folders/a").unwrap_err();
        assert!(refused.message().contains("is stopping"), "{refused:?}");
    }
    placed.event(
        &laptop(),
        "laptop",
        event(
            2,
            SessionEvent::Status {
                status: status(7, false),
            },
        ),
    );
    assert!(placed.get("A").is_some(), "still running: still placed");
    placed.event(&laptop(), "laptop", not_running(3));
    assert_eq!(placed.get("A"), None, "a stop forgets once stopped");
    placed.place("A", &other, "box", "folders/a").unwrap();

    // A stop for a relaunch keeps the placement once stopped, ready for its next start.
    placed.event(
        &other,
        "box",
        event(
            1,
            SessionEvent::Status {
                status: status(8, true),
            },
        ),
    );
    placed.stopping("A", AfterStop::Keep);
    placed.event(&other, "box", not_running(2));
    let view = placed.get("A").unwrap();
    assert_eq!((view.node, view.stopping), (other, None));
    assert!(!view.status.unwrap().running);

    // A stop that never reached the node leaves the session as it was.
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    let mark = placed.stopping_if("A", AfterStop::Forget, None).unwrap();
    placed.stop_failed("A", mark);
    assert_eq!(placed.get("A").unwrap().stopping, None);
}

#[test]
fn an_unanswered_node_stop_can_be_retried_after_a_central_restart() {
    const WORKSPACE: &str = "/test/workspace";
    let db = Arc::new(Mutex::new(testdb()));
    {
        let conn = db.lock().unwrap();
        init_workspace(&conn, WORKSPACE, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
        add_node_session(&conn, WORKSPACE, "A", "laptop", None, 1.0).unwrap();
    }
    let node = laptop();
    let previous_central = reloaded(&db);
    previous_central
        .place("A", &node, "laptop", "folders/a")
        .unwrap();
    let (claim, _) = previous_central.claimed("A").unwrap();
    let before_crash = previous_central
        .begin_node_stop("A", claim, WORKSPACE)
        .unwrap();
    previous_central
        .with_stop("A", claim, None, || Ok(()))
        .unwrap();
    previous_central.event(&node, "laptop", not_running(1));

    // Reload before the old caller's guard can clean anything up.
    let placed = reloaded(&db);
    drop(before_crash);
    let (claim, _) = placed.claimed("A").unwrap();
    assert!(
        node_sessions(&db.lock().unwrap(), WORKSPACE)
            .unwrap()
            .contains_key("A")
    );
    let retry = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    placed.with_stop("A", claim, None, || Ok(())).unwrap();
    placed.event(&node, "laptop", not_running(2));

    // An ACK from the selected node is not permission to retire membership that now belongs elsewhere.
    set_session_node(&db.lock().unwrap(), WORKSPACE, "A", Some("box")).unwrap();
    assert!(retry.admitted(2.0).is_err());
    assert!(reloaded(&db).get("A").is_some());
    let members = node_sessions(&db.lock().unwrap(), WORKSPACE).unwrap();
    assert_eq!(members.get("A").map(String::as_str), Some("box"));

    set_session_node(&db.lock().unwrap(), WORKSPACE, "A", Some("laptop")).unwrap();
    let retry = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    placed.with_stop("A", claim, None, || Ok(())).unwrap();
    placed.event(&node, "laptop", not_running(3));
    retry.admitted(3.0).unwrap();
    assert!(reloaded(&db).get("A").is_none());
    assert_eq!(
        node_sessions(&db.lock().unwrap(), WORKSPACE)
            .unwrap()
            .get("A"),
        None
    );
}

#[test]
fn owner_review_replies_keep_their_claim_until_the_stop_is_admitted() -> Result<(), Error> {
    const WORKSPACE: &str = "/test/workspace";
    let db = Arc::new(Mutex::new(testdb()));
    {
        let conn = db.lock().unwrap();
        init_workspace(&conn, WORKSPACE, "Lead", 1.0, &WorkspaceFields::default())?;
        add_node_session(&conn, WORKSPACE, "A", "laptop", None, 1.0)?;
    }
    let node = laptop();
    let placed = reloaded(&db);
    placed.place("A", &node, "laptop", "folders/a")?;
    let (claim, _) = placed.claimed("A").unwrap();
    let stop = placed.begin_node_stop("A", claim, WORKSPACE)?;
    let start = || placed.with_owner_review("A", claim, &node, ReviewPlacement::Start, || Ok(()));
    let reply = || placed.with_owner_review("A", claim, &node, ReviewPlacement::Reply, || Ok(()));
    assert!(start().is_err());
    reply()?;
    placed.with_stop("A", claim, None, || Ok(()))?;
    assert!(start().is_err());
    reply()?;
    stop.admitted(2.0)?;
    assert!(reply().is_err());
    Ok(())
}

#[test]
fn explicit_stop_retries_either_legacy_marker_without_admitting_a_move_frame() {
    for mode in [AfterStop::Keep, AfterStop::Forget] {
        for status_before_ack in [false, true] {
            assert_legacy_stop_retry(mode, status_before_ack);
        }
    }
}

fn assert_legacy_stop_retry(mode: AfterStop, status_before_ack: bool) {
    const WORKSPACE: &str = "/test/workspace";
    let db = Arc::new(Mutex::new(testdb()));
    {
        let conn = db.lock().unwrap();
        init_workspace(&conn, WORKSPACE, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
        add_node_session(&conn, WORKSPACE, "A", "laptop", None, 1.0).unwrap();
    }
    let node = laptop();
    let before = reloaded(&db);
    before.place("A", &node, "laptop", "folders/a").unwrap();
    let (claim, _) = before.claimed("A").unwrap();
    let old = before.stopping_if("A", mode, Some(claim)).unwrap();

    let placed = reloaded(&db);
    let (claim, _) = placed.claimed("A").unwrap();
    placed.event(
        &node,
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: status(8, true),
            },
        ),
    );
    assert!(placed.unplace("A").is_err());

    let retry = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    assert!(placed.begin_node_stop("A", claim, WORKSPACE).is_err());
    let refused = placed.with_stop::<()>("A", claim, Some(old), || {
        panic!("move consumed member admission")
    });
    assert!(refused.is_err());
    if status_before_ack {
        // A previous stop's last status arrives between reservation and sending the explicit frame.
        placed.event(&node, "laptop", not_running(2));
        assert!(placed.has_claim("A", Some(claim)));
    }
    placed.with_stop("A", claim, None, || Ok(())).unwrap();
    if status_before_ack {
        placed.event(&node, "laptop", not_running(3));
        assert!(reloaded(&db).get("A").is_some());
        assert!(
            node_sessions(&db.lock().unwrap(), WORKSPACE)
                .unwrap()
                .contains_key("A")
        );
        retry.admitted(2.0).unwrap();
    } else {
        // Exercise the completion step itself while the reservation object is still alive.
        placed.finish_node_stop("A", claim, WORKSPACE, 2.0).unwrap();
        assert_eq!(
            reloaded(&db).get("A").unwrap().stopping,
            Some(AfterStop::Forget)
        );
        assert!(
            node_sessions(&db.lock().unwrap(), WORKSPACE)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            placed.begin_node_stop("A", claim, WORKSPACE).err(),
            Some(Error::refused("A: node membership changed before the stop")),
        );
        placed.stop_failed("A", old);
        placed.event(&node, "laptop", not_running(3));
        drop(retry);
    }
    assert!(reloaded(&db).get("A").is_none());
    assert_eq!(
        node_sessions(&db.lock().unwrap(), WORKSPACE)
            .unwrap()
            .get("A"),
        None
    );
}

#[test]
fn a_refused_move_does_not_leave_a_stop_marker_when_member_admission_also_fails() {
    const WORKSPACE: &str = "/test/workspace";
    let db = Arc::new(Mutex::new(testdb()));
    {
        let conn = db.lock().unwrap();
        init_workspace(&conn, WORKSPACE, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
        add_node_session(&conn, WORKSPACE, "A", "laptop", None, 1.0).unwrap();
    }
    let placed = reloaded(&db);
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    let (claim, _) = placed.claimed("A").unwrap();
    let old = placed
        .stopping_if("A", AfterStop::Keep, Some(claim))
        .unwrap();

    let member_stop = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    assert!(
        placed
            .with_stop::<()>("A", claim, Some(old), || panic!("move sent"))
            .is_err()
    );
    placed.stop_failed("A", old);
    assert!(
        placed
            .with_stop::<()>("A", claim, None, || Err(Error::refused("link closed")))
            .is_err()
    );
    drop(member_stop);
    assert!(reloaded(&db).get("A").unwrap().stopping.is_none());
    placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
}

#[test]
fn an_old_move_timeout_cannot_erase_a_new_stop_on_the_same_claim() {
    let placed = fresh();
    let node = laptop();
    placed.place("A", &node, "laptop", "folders/a").unwrap();
    let (claim, _) = placed.claimed("A").unwrap();
    let old = placed
        .stopping_if("A", AfterStop::Keep, Some(claim))
        .unwrap();
    let new = placed
        .stopping_if("A", AfterStop::Keep, Some(claim))
        .unwrap();

    placed.stop_failed("A", old);
    assert!(
        placed
            .with_stop::<()>("A", claim, Some(old), || panic!("old stop sent"))
            .is_err()
    );
    placed.with_stop("A", claim, Some(new), || Ok(())).unwrap();
    assert_eq!(placed.get("A").unwrap().stopping, Some(AfterStop::Keep));
    placed.stop_failed("A", new);
    assert_eq!(placed.get("A").unwrap().stopping, None);
}

#[test]
fn a_move_stop_cannot_enqueue_for_a_replacement_on_the_same_node() {
    let placed = fresh();
    let node = laptop();
    placed.place("A", &node, "laptop", "folders/a").unwrap();
    let (old, _) = placed.claimed("A").unwrap();
    let mark = placed.stopping_if("A", AfterStop::Keep, Some(old)).unwrap();
    placed.forget("A");
    placed
        .place("A", &node, "laptop", "folders/replacement")
        .unwrap();
    let (replacement, _) = placed.claimed("A").unwrap();
    placed
        .stopping_if("A", AfterStop::Keep, Some(replacement))
        .unwrap();
    let error = placed
        .with_stop::<()>("A", old, Some(mark), || {
            panic!("stop sent to the replacement")
        })
        .unwrap_err();
    assert_eq!(
        error,
        Error::refused("A: placement changed before the node stop was sent")
    );
}

#[test]
fn a_restarted_nodes_spawn_failure_replaces_the_old_stopped_status() {
    let placed = fresh();
    let node = laptop();
    placed.place("A", &node, "laptop", "folders/a").unwrap();
    placed.event(&node, "laptop", not_running(9));
    let (claim, stopped) = placed.claimed("A").unwrap();
    assert!(
        placed
            .with_spawn::<()>("A", claim, || Err(Error::Unavailable(
                "not queued".to_owned()
            )))
            .is_err()
    );
    assert_eq!(placed.get("A").unwrap().status, stopped.status);
    placed.with_spawn("A", claim, || Ok(())).unwrap();

    let other = NodeId("other".to_owned());
    assert!(placed.place("A", &other, "box", "folders/a").is_err());

    let mut failed = SessionStatus::not_running(None);
    failed.failed = Some("model not available".to_owned());
    placed.event(
        &node,
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: failed.clone(),
            },
        ),
    );
    assert_eq!(placed.get("A").unwrap().status, Some(failed));
    placed.place("A", &other, "box", "folders/a").unwrap();
}

#[test]
fn a_revoked_node_s_sessions_are_parked_for_good_and_never_placed_again_until_failed() {
    let placed = fresh();
    let other = NodeId("nd_box".to_owned());
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    placed.place("B", &other, "box", "folders/b").unwrap();
    assert_eq!(placed.park_node(&laptop(), ParkReason::Silent, 5.0), ["A"]);
    // A revocation turns the silent park into a revoked one; the session keeps its first park time.
    assert_eq!(placed.park_node(&laptop(), ParkReason::Revoked, 9.0), ["A"]);
    let parked = placed.get("A").unwrap().parked.unwrap();
    assert_eq!((parked.reason, parked.since), (ParkReason::Revoked, 5.0));
    assert_eq!(placed.get("B").unwrap().parked, None);
    assert_eq!(placed.resume_node(&laptop()), Vec::<String>::new());
    let refused = placed.place("A", &other, "box", "folders/a").unwrap_err();
    assert!(refused.message().contains("parked"), "{refused:?}");
    placed.choose("A", OfflineChoice::Fail).unwrap();
    placed.place("A", &other, "box", "folders/a").unwrap();
    let refused = placed.choose("B", OfflineChoice::Wait).unwrap_err();
    assert!(refused.message().contains("not parked"), "{refused:?}");
}

#[test]
fn a_session_failed_on_two_sleeping_nodes_in_turn_is_stopped_on_both() {
    let placed = fresh();
    let other = NodeId("nd_box".to_owned());
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    placed.park_node(&laptop(), ParkReason::Silent, 5.0);
    placed.choose("A", OfflineChoice::Fail).unwrap();
    placed.place("A", &other, "box", "folders/a").unwrap();
    placed.park_node(&other, ParkReason::Silent, 6.0);
    placed.choose("A", OfflineChoice::Fail).unwrap();
    assert_eq!(
        placed.abandoned(),
        [("A".to_owned(), other.clone()), ("A".to_owned(), laptop())]
    );
    placed.stopped_abandoned("A", &other);
    assert_eq!(placed.abandoned(), [("A".to_owned(), laptop())]);
}

/// The central restarts: a new `PlacedSessions` on the same db holds every placement as it stood (home, status, park),
/// the sessions failed while their node slept, and takes a session's events after the last `seq` saved.
#[test]
fn a_restarted_central_reads_back_every_placement_its_park_and_the_sessions_failed_while_asleep() {
    let db = Arc::new(Mutex::new(testdb()));
    let other = NodeId("nd_box".to_owned());
    let desk = NodeId("nd_desk".to_owned());
    let placed = reloaded(&db);
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    placed.home("A", "/w/a", "Ada");
    placed.event(
        &laptop(),
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: status(7, true),
            },
        ),
    );
    placed.event(
        &laptop(),
        "laptop",
        event(
            2,
            SessionEvent::Agent {
                pid: 7,
                event: agent(1),
            },
        ),
    );
    placed.place("B", &other, "box", "folders/b").unwrap();
    placed.park_node(&other, ParkReason::Silent, 5.0);
    placed.place("C", &desk, "desk", "folders/c").unwrap();
    placed.park_node(&desk, ParkReason::Silent, 6.0);
    placed.choose("C", OfflineChoice::Fail).unwrap();
    placed.flush_events_through();
    let before = placed.all();
    drop(placed);

    let again = reloaded(&db);
    assert_eq!(again.all(), before);
    let parked = again.get("B").unwrap().parked.unwrap();
    assert_eq!(
        (parked.since, parked.reason, parked.choice),
        (5.0, ParkReason::Silent, OfflineChoice::Wait)
    );
    assert_eq!(again.abandoned(), [("C".to_owned(), desk.clone())]);
    let refused = again.place("C", &desk, "desk", "folders/c").unwrap_err();
    assert!(refused.message().contains("stopped once"), "{refused:?}");
    let pid = |p: &PlacedSessions| p.get("A").unwrap().status.unwrap().pid;
    // The node replays event 2, taken before the restart: dropped. Event 3 is new.
    for seq in [2, 3] {
        again.event(
            &laptop(),
            "laptop",
            event(
                seq,
                SessionEvent::Status {
                    status: status(9, true),
                },
            ),
        );
        assert_eq!(pid(&again), Some(if seq == 2 { 7 } else { 9 }));
    }
    // What changes after the restart is kept too.
    assert_eq!(again.resume_node(&other), ["B"]);
    again.stopped_abandoned("C", &desk);
    again.forget("A");
    let third = reloaded(&db);
    assert_eq!(third.get("A"), None);
    assert_eq!(third.get("B").unwrap().parked, None);
    assert_eq!(third.abandoned(), []);
}

/// A fail lists the session as abandoned before it lets the placements go: a placement on that node made meanwhile
/// waits for it, and is refused, instead of slipping in between the two and running the session there twice.
#[test]
fn a_session_failed_while_asleep_is_abandoned_before_a_placement_on_its_node_can_slip_in() {
    let db = Arc::new(Mutex::new(testdb()));
    let placed = reloaded(&db);
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    placed.park_node(&laptop(), ParkReason::Silent, 5.0);
    let row_gone = || {
        db.lock()
            .unwrap()
            .conn()
            .query_row(
                "SELECT count(*) FROM node_placements WHERE session='A'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
            == 0
    };
    std::thread::scope(|scope| {
        // Held by the test: the fail stops on it, its row deleted, before it lists the session in memory.
        let abandoned = placed.abandoned.lock().unwrap();
        let failing = scope.spawn(|| placed.choose("A", OfflineChoice::Fail));
        let mut waited = 0;
        while !row_gone() {
            assert!(waited < 5_000, "the fail never wrote its row");
            std::thread::sleep(std::time::Duration::from_millis(1));
            waited += 1;
        }
        assert!(
            placed.sessions.try_lock().is_err(),
            "the fail holds the placements until the session is listed as abandoned"
        );
        let placing = scope.spawn(|| placed.place("A", &laptop(), "laptop", "folders/a"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        drop(abandoned);
        failing.join().unwrap().unwrap();
        let refused = placing.join().unwrap().unwrap_err();
        assert!(refused.message().contains("stopped once"), "{refused:?}");
    });
    assert_eq!(placed.get("A"), None);
    assert_eq!(placed.abandoned(), [("A".to_owned(), laptop())]);
}

/// A spawn that never reached a child (its home or its `spawn` refused) takes its placement back, row included; one
/// whose child may run on the node keeps it.
#[test]
fn a_placement_whose_spawn_never_reached_a_child_is_taken_back_and_one_that_may_run_is_kept() {
    let db = Arc::new(Mutex::new(testdb()));
    let placed = reloaded(&db);
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    placed.not_started("A");
    placed.unplace("A").unwrap();
    assert_eq!(placed.get("A"), None);
    assert_eq!(reloaded(&db).get("A"), None, "its row went with it");
    placed.unplace("A").unwrap();

    placed.place("B", &laptop(), "laptop", "folders/b").unwrap();
    placed.event(
        &laptop(),
        "laptop",
        EventBody {
            session: "B".to_owned(),
            seq: 1,
            event: SessionEvent::Status {
                status: status(7, true),
            },
        },
    );
    let refused = placed.unplace("B").unwrap_err();
    assert!(refused.message().contains("may run"), "{refused:?}");
    placed.place("C", &laptop(), "laptop", "folders/c").unwrap();
    placed.park_node(&laptop(), ParkReason::Silent, 5.0);
    assert!(placed.unplace("C").is_err(), "parked: its child may run");
    assert!(placed.get("B").is_some() && placed.get("C").is_some());
}
