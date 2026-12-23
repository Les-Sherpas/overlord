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
use crate::store::sessions::{add_node_session, node_sessions, retire_node_session};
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
fn stop_ack_fences_review_before_either_routing_or_membership_is_committed() {
    for legacy in [Some(AfterStop::Keep), Some(AfterStop::Forget), None] {
        for early_status in [false, true] {
            let (db, placed) = stop_fixture();
            let node = laptop();
            let (claim, _) = placed.claimed("A").unwrap();
            let stop = match legacy {
                Some(after) => placed.begin_legacy_stop("A", claim, after).unwrap(),
                None => placed.begin_node_stop("A", claim, WORKSPACE).unwrap(),
            };
            let check = |phase| placed.with_owner_review("A", claim, &node, phase, || Ok(()));
            assert!(check(ReviewPlacement::Start).is_err());
            check(ReviewPlacement::Reply).unwrap();
            assert!(
                placed
                    .begin_legacy_stop("A", claim, AfterStop::Keep)
                    .is_err()
            );

            let attempt = stop.attempt();
            placed.with_stop("A", claim, attempt, || Ok(())).unwrap();
            if early_status {
                placed.event(&node, "laptop", not_running(2));
            }
            assert!(check(ReviewPlacement::Start).is_err());
            check(ReviewPlacement::Receipt).unwrap();
            assert!(member_live(&db));
            assert!(reloaded(&db).get("A").unwrap().stopping.is_none());
            assert!(placed.place("A", &node, "laptop", "folders/other").is_err());

            placed.acknowledge_stop("A", claim, attempt).unwrap();
            assert!(check(ReviewPlacement::Receipt).is_err());
            assert!(member_live(&db));
            assert!(reloaded(&db).get("A").unwrap().stopping.is_none());
            stop.admitted(2.0).unwrap();
            assert_eq!(member_live(&db), legacy.is_some());

            if !early_status {
                assert_eq!(
                    reloaded(&db).get("A").unwrap().stopping,
                    Some(legacy.unwrap_or(AfterStop::Forget))
                );
                placed.event(&node, "laptop", not_running(2));
            }
            if legacy == Some(AfterStop::Keep) {
                let kept = reloaded(&db).get("A").unwrap();
                assert!(kept.stopping.is_none());
                assert!(!kept.status.unwrap().running);
                assert!(check(ReviewPlacement::Reply).is_err());
            } else {
                assert!(placed.get("A").is_none());
                assert!(reloaded(&db).get("A").is_none());
            }
        }
    }
}

const WORKSPACE: &str = "/test/workspace";

fn stop_fixture() -> (Arc<Mutex<Db>>, PlacedSessions) {
    let db = Arc::new(Mutex::new(testdb()));
    {
        let conn = db.lock().unwrap();
        init_workspace(&conn, WORKSPACE, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
        add_node_session(&conn, WORKSPACE, "A", "laptop", None, 1.0).unwrap();
    }
    let placed = reloaded(&db);
    placed.place("A", &laptop(), "laptop", "folders/a").unwrap();
    running_on(&placed, 1, 7);
    (db, placed)
}

fn running_on(placed: &PlacedSessions, seq: u64, pid: u32) {
    placed.event(
        &laptop(),
        "laptop",
        event(
            seq,
            SessionEvent::Status {
                status: status(pid, true),
            },
        ),
    );
}

fn member_live(db: &Arc<Mutex<Db>>) -> bool {
    node_sessions(&db.lock().unwrap(), WORKSPACE)
        .unwrap()
        .contains_key("A")
}

#[test]
fn before_ack_a_failed_enqueue_or_dropped_stop_leaves_reviews_and_membership_unchanged() {
    for legacy in [Some(AfterStop::Keep), Some(AfterStop::Forget), None] {
        for enqueued in [false, true] {
            let (db, placed) = stop_fixture();
            let node = laptop();
            let (claim, _) = placed.claimed("A").unwrap();
            let stop = match legacy {
                Some(after) => placed.begin_legacy_stop("A", claim, after).unwrap(),
                None => placed.begin_node_stop("A", claim, WORKSPACE).unwrap(),
            };
            let attempt = stop.attempt();
            let sent = placed.with_stop("A", claim, attempt, || {
                if enqueued {
                    Ok(())
                } else {
                    Err(Error::Unavailable("not queued".to_owned()))
                }
            });
            assert_eq!(sent.is_ok(), enqueued);
            placed.event(&node, "laptop", not_running(2));
            assert!(stop.admitted(2.0).is_err());
            assert!(placed.acknowledge_stop("A", claim, attempt).is_err());
            placed
                .with_owner_review("A", claim, &node, ReviewPlacement::Reply, || Ok(()))
                .unwrap();
            assert!(member_live(&db));
            assert!(reloaded(&db).get("A").unwrap().stopping.is_none());
        }
    }
}

#[test]
fn an_unanswered_node_stop_can_be_retried_after_a_central_restart() {
    let (db, previous_central) = stop_fixture();
    let node = laptop();
    let (claim, _) = previous_central.claimed("A").unwrap();
    let before_crash = previous_central
        .begin_node_stop("A", claim, WORKSPACE)
        .unwrap();
    previous_central
        .with_stop("A", claim, before_crash.attempt(), || Ok(()))
        .unwrap();
    previous_central.event(&node, "laptop", not_running(2));

    let placed = reloaded(&db);
    drop(before_crash);
    let (claim, _) = placed.claimed("A").unwrap();
    assert!(member_live(&db));
    let retry = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    placed
        .with_stop("A", claim, retry.attempt(), || Ok(()))
        .unwrap();
    placed
        .acknowledge_stop("A", claim, retry.attempt())
        .unwrap();
    retry.admitted(2.0).unwrap();
    assert_eq!(
        reloaded(&db).get("A").unwrap().stopping,
        Some(AfterStop::Forget),
        "cached stopped status does not settle a new attempt"
    );
    assert!(!member_live(&db));
    placed.event(&node, "laptop", not_running(3));
    assert!(reloaded(&db).get("A").is_none());
}

#[test]
fn explicit_stop_can_retry_either_reloaded_legacy_disposition() {
    for mode in [AfterStop::Keep, AfterStop::Forget] {
        let (db, before_restart) = stop_fixture();
        let node = laptop();
        let (claim, _) = before_restart.claimed("A").unwrap();
        let old_stop = before_restart.begin_legacy_stop("A", claim, mode).unwrap();
        before_restart
            .with_stop("A", claim, old_stop.attempt(), || Ok(()))
            .unwrap();
        before_restart
            .acknowledge_stop("A", claim, old_stop.attempt())
            .unwrap();
        old_stop.admitted(2.0).unwrap();

        let placed = reloaded(&db);
        let (claim, _) = placed.claimed("A").unwrap();
        assert!(placed.unplace("A").is_err());
        assert_eq!(placed.get("A").unwrap().stopping, Some(mode));
        let retry = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
        placed.event(&node, "laptop", not_running(2));
        assert!(
            placed.has_claim("A", Some(claim)),
            "reserved stop cannot finalize an old marker"
        );
        placed
            .with_stop("A", claim, retry.attempt(), || Ok(()))
            .unwrap();
        placed
            .acknowledge_stop("A", claim, retry.attempt())
            .unwrap();
        retry.admitted(3.0).unwrap();

        assert!(!member_live(&db));
        assert_eq!(placed.get("A").unwrap().stopping, Some(AfterStop::Forget));
        placed.event(&node, "laptop", not_running(3));
        assert!(reloaded(&db).get("A").is_none());
    }
}

#[test]
fn failed_writes_or_a_dropped_caller_after_ack_cannot_reopen_review_authority() {
    for legacy in [Some(AfterStop::Keep), Some(AfterStop::Forget), None] {
        let (db, placed) = stop_fixture();
        let node = laptop();
        let (claim, _) = placed.claimed("A").unwrap();
        let begin = || match legacy {
            Some(after) => placed.begin_legacy_stop("A", claim, after),
            None => placed.begin_node_stop("A", claim, WORKSPACE),
        };

        let first = begin().unwrap();
        placed
            .with_stop("A", claim, first.attempt(), || Ok(()))
            .unwrap();
        placed
            .acknowledge_stop("A", claim, first.attempt())
            .unwrap();
        drop(first);

        db.lock()
            .unwrap()
            .conn()
            .execute_batch(
                "CREATE TEMP TRIGGER fail_stop_delete BEFORE DELETE ON node_placements
                BEGIN SELECT RAISE(ABORT, 'placement unavailable'); END;
             CREATE TEMP TRIGGER fail_stop_save BEFORE INSERT ON node_placements
                BEGIN SELECT RAISE(ABORT, 'placement unavailable'); END;",
            )
            .unwrap();

        for seq in [2, 3] {
            let retry = begin().unwrap();
            placed
                .with_stop("A", claim, retry.attempt(), || Ok(()))
                .unwrap();
            placed.event(&node, "laptop", not_running(seq));
            placed
                .acknowledge_stop("A", claim, retry.attempt())
                .unwrap();
            assert!(retry.admitted(2.0).is_err());
            assert!(
                member_live(&db),
                "retirement rolled back with the placement write"
            );
            assert!(reloaded(&db).get("A").unwrap().stopping.is_none());
            assert!(placed.place("A", &node, "laptop", "folders/other").is_err());
            assert!(
                placed
                    .with_owner_review("A", claim, &node, ReviewPlacement::Receipt, || Ok(()))
                    .is_err()
            );
        }

        db.lock()
            .unwrap()
            .conn()
            .execute_batch("DROP TRIGGER fail_stop_delete; DROP TRIGGER fail_stop_save;")
            .unwrap();
        let retry = begin().unwrap();
        placed
            .with_stop("A", claim, retry.attempt(), || Ok(()))
            .unwrap();
        placed.event(&node, "laptop", not_running(4));
        placed
            .acknowledge_stop("A", claim, retry.attempt())
            .unwrap();
        retry.admitted(3.0).unwrap();
        assert_eq!(member_live(&db), legacy.is_some());
        assert_eq!(
            reloaded(&db).get("A").is_some(),
            legacy == Some(AfterStop::Keep)
        );
    }
}

#[test]
fn an_old_ack_cannot_admit_a_retry_or_a_replacement_stop() {
    for replace_claim in [false, true] {
        let (db, placed) = stop_fixture();
        let node = laptop();
        let (old_claim, _) = placed.claimed("A").unwrap();
        let old = placed
            .begin_legacy_stop("A", old_claim, AfterStop::Keep)
            .unwrap();
        let old_attempt = old.attempt();
        placed
            .with_stop("A", old_claim, old_attempt, || Ok(()))
            .unwrap();
        if replace_claim {
            placed.forget("A");
            placed
                .place("A", &node, "laptop", "folders/replacement")
                .unwrap();
        } else {
            drop(old);
        }
        let (current, _) = placed.claimed("A").unwrap();
        let retry = placed.begin_node_stop("A", current, WORKSPACE).unwrap();
        placed
            .with_stop("A", current, retry.attempt(), || Ok(()))
            .unwrap();
        assert!(
            placed
                .acknowledge_stop("A", old_claim, old_attempt)
                .is_err()
        );
        assert!(placed.acknowledge_stop("A", current, old_attempt).is_err());
        assert!(
            placed
                .with_stop::<()>("A", old_claim, old_attempt, || panic!("stale stop sent"))
                .is_err()
        );
        placed
            .with_owner_review("A", current, &node, ReviewPlacement::Reply, || Ok(()))
            .unwrap();
        assert!(member_live(&db));
        placed
            .acknowledge_stop("A", current, retry.attempt())
            .unwrap();
        retry.admitted(3.0).unwrap();
        assert!(!member_live(&db));
    }
}

#[test]
fn a_member_stop_cannot_retire_a_same_name_same_node_rejoin() {
    let (db, placed) = stop_fixture();
    let node = laptop();
    let (claim, _) = placed.claimed("A").unwrap();
    let stop = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    placed
        .with_stop("A", claim, stop.attempt(), || Ok(()))
        .unwrap();
    {
        let db = db.lock().unwrap();
        retire_node_session(&db, WORKSPACE, "A", 2.0).unwrap();
        add_node_session(&db, WORKSPACE, "A", "laptop", None, 2.0).unwrap();
    }
    placed.event(&node, "laptop", not_running(2));
    placed.acknowledge_stop("A", claim, stop.attempt()).unwrap();
    assert!(matches!(stop.admitted(3.0), Err(Error::Refused { .. })));
    assert!(member_live(&db));
    assert!(reloaded(&db).get("A").is_some());
    assert!(
        placed
            .with_owner_review("A", claim, &node, ReviewPlacement::Receipt, || Ok(()))
            .is_err()
    );
}

#[test]
fn a_stopped_report_without_the_target_child_identity_cannot_clear_routing() {
    let (db, placed) = stop_fixture();
    let node = laptop();
    let (claim, _) = placed.claimed("A").unwrap();
    let stop = placed.begin_node_stop("A", claim, WORKSPACE).unwrap();
    placed
        .with_stop("A", claim, stop.attempt(), || Ok(()))
        .unwrap();
    placed.event(
        &node,
        "laptop",
        event(
            2,
            SessionEvent::Status {
                status: SessionStatus::not_running(None),
            },
        ),
    );
    placed.acknowledge_stop("A", claim, stop.attempt()).unwrap();
    stop.admitted(2.0).unwrap();

    assert!(
        !member_live(&db),
        "membership retirement is independent of observed exit"
    );
    let row = reloaded(&db).get("A").unwrap();
    assert_eq!(row.stopping, Some(AfterStop::Forget));
    assert_eq!(row.status.unwrap().pid, Some(7));
    assert!(placed.relocate("A", Some(claim), None).is_err());
}

#[test]
fn a_lone_terminal_report_cannot_establish_its_own_child_identity() {
    let placed = fresh();
    let node = laptop();
    placed.place("A", &node, "laptop", "folders/a").unwrap();
    let (claim, _) = placed.claimed("A").unwrap();
    let stop = placed
        .begin_legacy_stop("A", claim, AfterStop::Forget)
        .unwrap();
    placed
        .with_stop("A", claim, stop.attempt(), || Ok(()))
        .unwrap();
    placed.event(
        &node,
        "laptop",
        event(
            1,
            SessionEvent::Status {
                status: SessionStatus::not_running(None),
            },
        ),
    );
    placed.acknowledge_stop("A", claim, stop.attempt()).unwrap();
    stop.admitted(2.0).unwrap();
    placed.event(&node, "laptop", not_running(2));

    let unresolved = placed.get("A").unwrap();
    assert_eq!(unresolved.stopping, Some(AfterStop::Forget));
    assert!(unresolved.status.is_none());

    running_on(&placed, 3, 7);
    placed.event(&node, "laptop", not_running(4));
    assert!(placed.get("A").is_none());
}

#[test]
fn a_kept_or_restored_route_does_not_revive_its_old_review_incarnation() {
    for rollback in [false, true] {
        let (_db, placed) = stop_fixture();
        let node = laptop();
        let (claim, _) = placed.claimed("A").unwrap();
        let stop = placed
            .begin_legacy_stop("A", claim, AfterStop::Keep)
            .unwrap();
        placed
            .with_stop("A", claim, stop.attempt(), || Ok(()))
            .unwrap();
        placed.acknowledge_stop("A", claim, stop.attempt()).unwrap();
        stop.admitted(2.0).unwrap();
        placed.event(&node, "laptop", not_running(2));
        if rollback {
            let moving = placed.relocate("A", Some(claim), None).unwrap();
            assert!(placed.undo_relocation("A", moving).unwrap());
        }
        assert!(placed.has_claim("A", Some(claim)));
        assert!(placed.claimed_owner_review("A").is_err());
        placed.with_spawn("A", claim, || Ok(())).unwrap();
        assert!(
            placed.claimed_owner_review("A").is_err(),
            "enqueue does not prove a new child"
        );
        running_on(&placed, 3, 8);
        let (fresh_review, _) = placed.claimed_owner_review("A").unwrap();
        placed
            .with_owner_review("A", fresh_review, &node, ReviewPlacement::Start, || Ok(()))
            .unwrap();
        assert!(
            placed
                .with_owner_review("A", claim, &node, ReviewPlacement::Reply, || Ok(()))
                .is_err()
        );
    }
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
