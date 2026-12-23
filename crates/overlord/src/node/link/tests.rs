#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The central's end of an uplink, against a node the test plays (or a real [`Uplink`] over an in-process wire).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::Error;
use overlord_core::clock::FakeClock;
use overlord_db::{Db, testdb};
use overlord_node_proto::enroll::{ChallengeAccept, ChallengeAnswer, ChallengeOffer, Handshake};
use overlord_node_proto::session::{
    OwnerReviewMethod, OwnerReviewReceipt, OwnerReviewRequest, OwnerReviewVerdict,
};
use overlord_node_proto::{
    AckBody, Body, CAPABILITY_OWNER_REVIEW, ErrorBody, ErrorCode, Frame, FrameId, HelloBody,
    HostFacts, LoadBody, MAJOR, NodeCaps, NodeId, NodeUpgrade, NodeUpgradeState, OwnerReviewBody,
    SendBody, SendMessage, StopBody, StopMode, decode,
};

use super::{
    ANSWER_MAX_BYTES, CALL_WITHIN, HANDSHAKES_MAX, LIVE_CHECK, LOAD_STALE, Links, ParkReason,
    REVIEW_GAPS_MAX, REVIEW_RETRY_DELAY, REVIEW_RETRY_WITHIN, REVIEW_START_WITHIN, TAKEN_AHEAD_MAX,
};
use crate::node::channel::{Ephemeral, Side, sealed};
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::placed::{AfterStop, PlacementCall, PlacementId, ReviewPlacement, StopAttempt};
use crate::node::registry::{forget_mimic_instance, revoke};
use crate::node::uplink::{Dial, OWNER_REVIEW_FRAME_MAX_BYTES, Probe, Uplink, UplinkConfig};
use crate::node::wire::Wire;
use crate::rpc::backend::BoxFuture;
use crate::swarm::start::undelivered;

const LAPTOP: &str = "laptop-work-fpwffdbk";

fn hello(majors: Vec<u32>) -> HelloBody {
    HelloBody {
        version: None,
        majors,
        caps: NodeCaps {
            self_upgrade: 0,
            nodes: 1,
            session_layer: 1,
            ask_approval: 1,
            exec: 1,
            session_move: 2,
            transcript_tail: 0,
            mesh_bridge: 0,
            exec_mode: 0,
        },
        host: HostFacts {
            os: "linux".to_owned(),
            arch: "aarch64".to_owned(),
            cpus: 8,
            memory_total_bytes: 1,
            disk_free_bytes: 1,
            tools: vec!["brew".to_owned()],
        },
    }
}

fn load() -> LoadBody {
    LoadBody {
        upgrade: None,
        sessions: vec!["A".to_owned()],
        load_average: 1.5,
        memory_free_bytes: 2,
        disk_free_bytes: 3,
        queue_len: 0,
        capabilities: Vec::new(),
        grants: Vec::new(),
        windows: Vec::new(),
        peers: Vec::new(),
        exec_mode: None,
    }
}

#[tokio::test]
async fn a_legacy_unsealed_node_cannot_admit_an_owner_review_even_if_it_claims_support() {
    let (central, identity) = central();
    let (mut wire, _) = NodeEnd::answer(central.connect(), &identity).await;
    central
        .links
        .placed
        .place("A", identity.node(), LAPTOP, "folders/A")
        .unwrap();
    let (claim, _) = central.links.placed.claimed("A").unwrap();
    let mut caps = load();
    caps.capabilities.push(CAPABILITY_OWNER_REVIEW.to_owned());
    wire.send("load", 1, Body::Load(caps));
    assert_eq!(wire.ack().await, 1);
    let request = OwnerReviewRequest {
        workspace: "/project".to_owned(),
        repository: "owner/repo".to_owned(),
        pull_request: 5,
        method: OwnerReviewMethod::OmpReview,
        slot_no: 1,
        head: "a".repeat(40),
        merge_base: "b".repeat(40),
        incarnation: 2,
        epoch: 3,
    };
    assert!(matches!(
        central
            .links
            .owner_review(identity.node(), "A", claim, &request)
            .await,
        Err(Error::Unavailable(_))
    ));
}

async fn review_ready(
    central: &Central,
    identity: &NodeIdentity,
) -> (NodeEnd, PlacementId, OwnerReviewRequest) {
    let mut node = NodeEnd::answer_sealed(central.connect(), identity).await;
    assert_eq!(node.ack().await, 0);
    let mut caps = load();
    caps.capabilities.push(CAPABILITY_OWNER_REVIEW.to_owned());
    node.send("load", 1, Body::Load(caps));
    assert_eq!(node.ack().await, 1);
    central
        .links
        .placed
        .place("A", identity.node(), LAPTOP, "folders/A")
        .unwrap();
    let (claim, _) = central.links.placed.claimed("A").unwrap();

    let request = {
        let db = central.links.db.lock().unwrap();
        db.conn().execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
             INSERT INTO sessions (workspace, name, created_ts) VALUES ('/w', 'A', 0);
             INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/w', 'fix', 'A', 0);
             INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES ('/w', 1, 'o/r', 'main', 'fix', 'A', 2, lower(hex(zeroblob(20))), 'preparing', 0, 0);
             UPDATE merge_slot SET head_sha = replace(head_sha, '0', 'a');
             INSERT INTO merge_review_targets (workspace,slot_no,repo,pr,head,base,base_tip,merge_base)
             SELECT workspace,slot_no,repo,pr,head_sha,base,head_sha,replace(head_sha,'a','b')
               FROM merge_slot;
             CREATE TEMP TRIGGER fail_review_save BEFORE INSERT ON merge_owner_review_receipts
             BEGIN SELECT RAISE(ABORT, 'temporarily unavailable'); END;",
        ).unwrap();
        crate::store::sessions::set_session_node(&db, "/w", "A", Some(LAPTOP)).unwrap();
        let target = crate::merge::slots::owner_review_target(&db, "/w", "A", "o/r", 2).unwrap();
        OwnerReviewRequest {
            workspace: "/w".to_owned(),
            repository: "o/r".to_owned(),
            pull_request: 2,
            method: OwnerReviewMethod::OmpReview,
            slot_no: target.slot_no,
            head: target.head,
            merge_base: target.merge_base,
            incarnation: target.incarnation,
            epoch: target.epoch,
        }
    };
    (node, claim, request)
}

async fn start_review(
    central: &Central,
    node: &mut NodeEnd,
    claim: PlacementId,
    request: &OwnerReviewRequest,
) -> (
    FrameId,
    String,
    u64,
    tokio::task::JoinHandle<Result<String, Error>>,
) {
    start_review_for(central, node, "A", claim, request).await
}

async fn start_review_for(
    central: &Central,
    node: &mut NodeEnd,
    owner: &str,
    claim: PlacementId,
    request: &OwnerReviewRequest,
) -> (
    FrameId,
    String,
    u64,
    tokio::task::JoinHandle<Result<String, Error>>,
) {
    let (links, id, owner, request) = (
        central.links.clone(),
        node.node.clone(),
        owner.to_owned(),
        request.clone(),
    );
    let waiting =
        tokio::spawn(async move { links.owner_review(&id, &owner, claim, &request).await });
    let frame = node.frame().await;
    let Body::OwnerReview(OwnerReviewBody::Start {
        run_id,
        expires_at_ms,
        ..
    }) = frame.body
    else {
        panic!("no review start");
    };
    (frame.id, run_id, expires_at_ms, waiting)
}

fn completion(request: &OwnerReviewRequest, run_id: &str) -> Body {
    Body::OwnerReview(OwnerReviewBody::Completed {
        owner: "A".to_owned(),
        receipt: OwnerReviewReceipt {
            version: 1,
            run_id: run_id.to_owned(),
            session_id: "abcd0000-0000-4000-8000-000000000001".to_owned(),
            method: OwnerReviewMethod::OmpReview,
            repository: request.repository.clone(),
            pull_request: request.pull_request,
            head: request.head.clone(),
            merge_base: request.merge_base.clone(),
            started_at: "1970-01-01T00:16:41Z".to_owned(),
            completed_at: "1970-01-01T00:16:42Z".to_owned(),
            verdict: OwnerReviewVerdict::Findings,
            open_findings: 1,
            summary: "Native review found a regression".to_owned(),
        },
    })
}

fn recover_review_storage(central: &Central) {
    central
        .links
        .db
        .lock()
        .unwrap()
        .conn()
        .execute_batch("DROP TRIGGER fail_review_save;")
        .unwrap();
}

fn receipts(central: &Central) -> Vec<(String, String)> {
    let db = central.links.db.lock().unwrap();
    let mut stmt = db
        .conn()
        .prepare("SELECT run_id, summary FROM merge_owner_review_receipts ORDER BY run_id")
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn stop_on_wire(
    central: &Central,
    node: &NodeEnd,
    claim: PlacementId,
    attempt: StopAttempt,
) -> tokio::task::JoinHandle<Result<(), Error>> {
    let (links, node) = (central.links.clone(), node.node.clone());
    tokio::spawn(async move {
        links
            .call_placed(
                &node,
                "A",
                claim,
                PlacementCall::Stop(attempt),
                Body::Stop(StopBody {
                    session: "A".to_owned(),
                    mode: StopMode::Kill,
                    deadline_secs: 0,
                }),
            )
            .await
    })
}

async fn assert_ingestion_failed(node: &mut NodeEnd, id: &str, reason: &str) {
    let frame = node.frame().await;
    let Body::Error(error) = frame.body else {
        panic!("no ingestion failure: {frame:?}");
    };
    assert_eq!(error.code, ErrorCode::OpFailed);
    assert_eq!(error.of, Some(FrameId(id.to_owned())));
    assert!(error.detail.contains(reason), "{error:?}");
}

#[tokio::test]
async fn owner_review_replays_its_original_completion_after_disconnect_with_a_gap() {
    let (central, identity) = central();
    let (mut node, claim, request) = review_ready(&central, &identity).await;
    let (_, run_id, expires_at_ms, waiting) =
        start_review(&central, &mut node, claim, &request).await;
    assert!(
        expires_at_ms > 1_090_000,
        "a waking child gets longer than the old 90s"
    );
    let overlap = tokio::time::timeout(
        Duration::from_secs(2),
        central
            .links
            .owner_review(identity.node(), "A", claim, &request),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert!(matches!(overlap, Error::Refused { .. }));

    central.clock.advance(REVIEW_START_WITHIN);
    assert!(matches!(waiting.await.unwrap(), Err(Error::Unanswered(_))));
    let reservation = central
        .links
        .placed
        .begin_node_stop("A", claim, "/w")
        .unwrap();
    central
        .links
        .placed
        .with_stop("A", claim, reservation.attempt(), || Ok(()))
        .unwrap();
    node.send(
        "started",
        2,
        Body::OwnerReview(OwnerReviewBody::Started {
            owner: "A".to_owned(),
            run_id: run_id.clone(),
        }),
    );
    assert_eq!(
        node.ack().await,
        2,
        "an awaiting stop does not disconnect before its acknowledgement"
    );
    drop(reservation);

    assert_eq!(
        central
            .links
            .placed
            .park_node(identity.node(), ParkReason::Silent, 1_330.0),
        ["A"]
    );
    let parked = central
        .links
        .owner_review(identity.node(), "A", claim, &request)
        .await
        .unwrap_err();
    assert!(
        parked.message().contains("placement changed"),
        "new starts must remain parked"
    );

    let completion = completion(&request, &run_id);
    node.send("review", 3, completion.clone());
    assert_eq!(node.ack().await, 2, "the failed save leaves an open gap");
    drop(node);
    recover_review_storage(&central);

    let mut node = NodeEnd::answer_sealed(central.connect(), &identity).await;
    assert_eq!(
        node.ack().await,
        2,
        "the native completion was not consumed"
    );
    node.send("review", 3, completion.clone());
    assert_eq!(node.ack().await, 3, "the saved completion is acknowledged");
    node.send("review", 3, completion);
    assert_eq!(node.ack().await, 3);
    assert_eq!(
        receipts(&central),
        [(run_id, "Native review found a regression".to_owned())]
    );

    // Replayed completions do not need a fresh heartbeat, but new starts must not use the
    // old link's advertised capability after a restart or release rollback.
    for capabilities in [None, Some("owner-review:v2")] {
        if let Some(cap) = capabilities {
            let mut heartbeat = load();
            heartbeat.capabilities.push(cap.to_owned());
            node.send("old-capability", 4, Body::Load(heartbeat));
            assert_eq!(node.ack().await, 4);
        }
        let unsupported = tokio::time::timeout(
            Duration::from_secs(2),
            central
                .links
                .owner_review(identity.node(), "A", claim, &request),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert!(
            unsupported
                .message()
                .contains("does not support owner review receipts")
        );
    }
}

#[tokio::test]
async fn stop_ack_fences_a_db_failed_completion_before_its_retry() {
    for legacy in [None, Some(AfterStop::Keep), Some(AfterStop::Forget)] {
        let (central, identity) = central();
        let (mut node, claim, request) = review_ready(&central, &identity).await;
        let (_, run_id, _, started) = start_review(&central, &mut node, claim, &request).await;
        node.send(
            "started",
            2,
            Body::OwnerReview(OwnerReviewBody::Started {
                owner: "A".to_owned(),
                run_id: run_id.clone(),
            }),
        );
        assert_eq!(node.ack().await, 2);
        assert_eq!(started.await.unwrap().unwrap(), run_id);

        let placed = &central.links.placed;
        let stop = match legacy {
            None => placed.begin_node_stop("A", claim, "/w"),
            Some(after) => placed.begin_legacy_stop("A", claim, after),
        }
        .unwrap();
        let stopped = stop_on_wire(&central, &node, claim, stop.attempt());
        let frame = node.frame().await;
        assert!(matches!(frame.body, Body::Stop(_)));

        let completion = completion(&request, &run_id);
        node.send("review", 3, completion.clone());
        assert_eq!(node.ack().await, 2);
        node.send("stop-ack", 4, Body::Ack(AckBody { through: frame.seq }));
        assert_eq!(
            node.ack().await,
            2,
            "the stop ACK cannot advance the receipt cursor"
        );
        stopped.await.unwrap().unwrap();
        // Never call admitted(): the ACK itself, not the caller's subsequent write, must fence.
        drop(stop);
        recover_review_storage(&central);
        central.clock.advance(REVIEW_RETRY_DELAY);
        assert_eq!(node.ack().await, 4);
        node.send("late-review", 5, completion);
        assert_eq!(node.ack().await, 5);
        assert_eq!(receipts(&central), []);
    }
}

#[tokio::test]
async fn receipt_retry_uses_the_original_bytes_and_runs_without_more_input() {
    let (central, identity) = central();
    let (mut node, claim, request) = review_ready(&central, &identity).await;
    let (_, run_id, _, started) = start_review(&central, &mut node, claim, &request).await;
    let completion = completion(&request, &run_id);
    node.send("review", 2, completion.clone());
    assert_eq!(node.ack().await, 1);
    central.clock.advance(REVIEW_RETRY_DELAY / 2);
    let mut substitute = completion.clone();
    if let Body::OwnerReview(OwnerReviewBody::Completed { receipt, .. }) = &mut substitute {
        receipt.summary = "not the original receipt".to_owned();
    }
    node.send("review", 2, substitute.clone());
    assert_eq!(node.ack().await, 1);
    node.send("re-sequenced", 3, substitute);
    assert_eq!(node.ack().await, 1);
    recover_review_storage(&central);

    central.clock.advance(REVIEW_RETRY_DELAY / 2);
    assert_eq!(
        node.ack().await,
        3,
        "duplicates do not extend the original retry"
    );
    assert_eq!(started.await.unwrap().unwrap(), run_id);
    assert_eq!(
        receipts(&central),
        [(run_id, "Native review found a regression".to_owned())]
    );
}

#[tokio::test]
async fn a_failed_or_expired_retry_reports_loss_without_input_or_late_proof() {
    for (advance, reason) in [
        (REVIEW_RETRY_DELAY, "storage still unavailable"),
        (REVIEW_RETRY_WITHIN, "retry deadline elapsed"),
    ] {
        let (central, identity) = central();
        let (mut node, claim, request) = review_ready(&central, &identity).await;
        let (_, run_id, _, started) = start_review(&central, &mut node, claim, &request).await;
        let completion = completion(&request, &run_id);
        node.send("review", 2, completion.clone());
        assert_eq!(node.ack().await, 1);

        central.clock.advance(advance);
        assert_ingestion_failed(&mut node, "review", reason).await;
        assert_eq!(node.ack().await, 2);
        assert!(matches!(started.await.unwrap(), Err(Error::Internal(_))));

        recover_review_storage(&central);
        node.send("late-review", 3, completion);
        assert_eq!(node.ack().await, 3);
        assert_eq!(receipts(&central), []);
    }
}

#[tokio::test]
async fn only_the_oldest_receipt_within_the_global_and_frame_limits_can_wait() {
    for (out_of_order, full, oversize, reason) in [
        (true, false, false, "no retry gap available"),
        (false, true, false, "no retry gap available"),
        (false, false, true, "review frame too large"),
    ] {
        let (central, identity) = central();
        let (mut node, claim, request) = review_ready(&central, &identity).await;
        let (_, run_id, _, started) = start_review(&central, &mut node, claim, &request).await;
        let _full = full.then(|| {
            central
                .links
                .receipt_gaps
                .try_acquire_many(u32::try_from(REVIEW_GAPS_MAX).unwrap())
                .unwrap()
        });
        let mut reply = completion(&request, &run_id);
        if oversize
            && let Body::OwnerReview(OwnerReviewBody::Completed { receipt, .. }) = &mut reply
        {
            recover_review_storage(&central);
            receipt.summary = "x".repeat(OWNER_REVIEW_FRAME_MAX_BYTES);
        }
        let seq = if out_of_order { 3 } else { 2 };
        node.send("review", seq, reply);
        assert_ingestion_failed(&mut node, "review", reason).await;
        if out_of_order {
            assert_eq!(
                node.ack().await,
                1,
                "the unrelated missing sequence is not consumed"
            );
            node.send("missing", 2, Body::Ack(AckBody { through: 0 }));
        }
        assert_eq!(node.ack().await, seq);
        assert!(matches!(started.await.unwrap(), Err(Error::Internal(_))));
        assert_eq!(receipts(&central), []);
    }
}

#[tokio::test]
async fn a_second_failed_run_cannot_replace_the_receipt_waiting_in_this_links_gap() {
    let (central, identity) = central();
    let (mut node, claim, request) = review_ready(&central, &identity).await;
    central
        .links
        .placed
        .place("B", identity.node(), LAPTOP, "folders/B")
        .unwrap();
    let (other_claim, _) = central.links.placed.claimed("B").unwrap();
    let other_request = {
        let db = central.links.db.lock().unwrap();
        db.conn().execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/v', 0, 0);
             INSERT INTO sessions (workspace, name, created_ts) VALUES ('/v', 'B', 0);
             INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/v', 'fix', 'B', 0);
             INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
                                     state, ordered_ts, updated_ts)
             SELECT '/v', 1, 'o/s', base, slug, 'B', 3, head_sha, state, ordered_ts, updated_ts
               FROM merge_slot WHERE workspace = '/w';
             INSERT INTO merge_review_targets (workspace,slot_no,repo,pr,head,base,base_tip,merge_base)
             SELECT workspace,slot_no,repo,pr,head_sha,base,head_sha,replace(head_sha,'a','b')
               FROM merge_slot WHERE workspace = '/v';",
        ).unwrap();
        crate::store::sessions::set_session_node(&db, "/v", "B", Some(LAPTOP)).unwrap();
        let target = crate::merge::slots::owner_review_target(&db, "/v", "B", "o/s", 3).unwrap();
        OwnerReviewRequest {
            workspace: "/v".to_owned(),
            repository: "o/s".to_owned(),
            pull_request: 3,
            slot_no: target.slot_no,
            head: target.head,
            merge_base: target.merge_base,
            incarnation: target.incarnation,
            epoch: target.epoch,
            method: request.method,
        }
    };
    let (_, run, _, started) = start_review(&central, &mut node, claim, &request).await;
    let (_, other_run, _, other_started) =
        start_review_for(&central, &mut node, "B", other_claim, &other_request).await;
    let mut other_reply = completion(&other_request, &other_run);
    if let Body::OwnerReview(OwnerReviewBody::Completed { owner, .. }) = &mut other_reply {
        "B".clone_into(owner);
    }
    node.send("oldest", 2, completion(&request, &run));
    assert_eq!(node.ack().await, 1);
    node.send("second", 3, other_reply);
    assert_ingestion_failed(&mut node, "second", "no retry gap available").await;
    assert_eq!(node.ack().await, 1);
    assert!(matches!(
        other_started.await.unwrap(),
        Err(Error::Internal(_))
    ));

    recover_review_storage(&central);
    central.clock.advance(REVIEW_RETRY_DELAY);
    assert_eq!(node.ack().await, 3);
    assert_eq!(started.await.unwrap().unwrap(), run);
    assert_eq!(
        receipts(&central),
        [(run, "Native review found a regression".to_owned())]
    );
}

#[tokio::test]
async fn the_receipt_gap_settles_before_the_ahead_cap_can_drop_a_stop_ack() {
    let (central, identity) = central();
    let (mut node, claim, request) = review_ready(&central, &identity).await;
    let (_, run_id, _, started) = start_review(&central, &mut node, claim, &request).await;
    let stop = central
        .links
        .placed
        .begin_node_stop("A", claim, "/w")
        .unwrap();
    let stopped = stop_on_wire(&central, &node, claim, stop.attempt());
    let frame = node.frame().await;
    assert!(matches!(frame.body, Body::Stop(_)));

    node.send("review", 2, completion(&request, &run_id));
    assert_eq!(node.ack().await, 1);
    let last = 2 + u64::try_from(TAKEN_AHEAD_MAX).unwrap();
    for seq in 3..=last {
        node.send(
            &format!("ahead-{seq}"),
            seq,
            Body::Ack(AckBody { through: 0 }),
        );
        assert_eq!(node.ack().await, 1);
    }
    node.send(
        "stop-ack",
        last + 1,
        Body::Ack(AckBody { through: frame.seq }),
    );
    assert_ingestion_failed(&mut node, "review", "receive window exhausted").await;
    assert_eq!(node.ack().await, last + 1);
    stopped.await.unwrap().unwrap();
    assert!(matches!(started.await.unwrap(), Err(Error::Internal(_))));
    assert_eq!(receipts(&central), []);
}

#[tokio::test]
async fn a_late_ack_cannot_fence_a_replacement_stop_after_timeout_cancel_or_reconnect() {
    enum Exit {
        Timeout,
        Cancel,
        Reconnect,
    }
    for exit in [Exit::Timeout, Exit::Cancel, Exit::Reconnect] {
        let (central, identity) = central();
        let (mut node, claim, _) = review_ready(&central, &identity).await;
        let stop = central
            .links
            .placed
            .begin_node_stop("A", claim, "/w")
            .unwrap();
        let stopped = stop_on_wire(&central, &node, claim, stop.attempt());
        let old = node.frame().await;
        let first = match exit {
            Exit::Timeout => {
                central.clock.advance(CALL_WITHIN);
                assert!(matches!(stopped.await.unwrap(), Err(Error::Unanswered(_))));
                2
            }
            Exit::Cancel => {
                stopped.abort();
                assert!(stopped.await.unwrap_err().is_cancelled());
                2
            }
            Exit::Reconnect => {
                node = NodeEnd::answer_sealed(central.connect(), &identity).await;
                assert_eq!(node.ack().await, 1);
                assert!(matches!(stopped.await.unwrap(), Err(Error::Unanswered(_))));
                2
            }
        };
        drop(stop);

        let stop = central
            .links
            .placed
            .begin_node_stop("A", claim, "/w")
            .unwrap();
        let stopped = stop_on_wire(&central, &node, claim, stop.attempt());
        let current = node.frame().await;
        node.send("late-ack", first, Body::Ack(AckBody { through: old.seq }));
        assert_eq!(node.ack().await, first);
        central
            .links
            .placed
            .with_owner_review("A", claim, identity.node(), ReviewPlacement::Reply, || {
                Ok(())
            })
            .unwrap();

        node.send(
            "current-ack",
            first + 1,
            Body::Ack(AckBody {
                through: current.seq,
            }),
        );
        assert_eq!(node.ack().await, first + 1);
        stopped.await.unwrap().unwrap();
        assert!(
            central
                .links
                .placed
                .with_owner_review("A", claim, identity.node(), ReviewPlacement::Reply, || Ok(
                    ()
                ),)
                .is_err()
        );
    }
}

#[tokio::test]
async fn only_a_frame_correlated_pre_dispatch_refusal_releases_the_pending_start() {
    let (central, identity) = central();
    let (mut node, claim, request) = review_ready(&central, &identity).await;
    let (frame, _, _, started) = start_review(&central, &mut node, claim, &request).await;
    let refuse = |code, of| {
        Body::Error(ErrorBody {
            code,
            of: Some(of),
            detail: "review reply budget unavailable".to_owned(),
            majors: Vec::new(),
        })
    };
    node.send(
        "unknown",
        2,
        refuse(
            ErrorCode::NodeUnavailable,
            FrameId("another-start".to_owned()),
        ),
    );
    assert_eq!(node.ack().await, 2);
    node.send("not-proof", 3, refuse(ErrorCode::OpFailed, frame.clone()));
    assert_eq!(node.ack().await, 3);
    assert!(matches!(
        central
            .links
            .owner_review(identity.node(), "A", claim, &request)
            .await,
        Err(Error::Refused { .. })
    ));
    node.send(
        "not-dispatched",
        4,
        refuse(ErrorCode::NodeUnavailable, frame),
    );
    assert_eq!(node.ack().await, 4);
    assert!(matches!(started.await.unwrap(), Err(Error::Refused { .. })));

    let (_, new_run, _, started) = start_review(&central, &mut node, claim, &request).await;
    node.send(
        "started",
        5,
        Body::OwnerReview(OwnerReviewBody::Started {
            owner: "A".to_owned(),
            run_id: new_run.clone(),
        }),
    );
    assert_eq!(node.ack().await, 5);
    assert_eq!(started.await.unwrap().unwrap(), new_run);
}

/// `LAPTOP` enrolled with a fresh key: its identity, as `node join` writes it.
fn enrolled(db: &Db) -> NodeIdentity {
    let code = issue(db, LAPTOP, 100.0).unwrap();
    let pkcs8 = generate_key().unwrap();
    let node = redeem(
        db,
        &code.code,
        &public_key(&pkcs8).unwrap(),
        "hub-instance",
        101.0,
    )
    .unwrap();
    NodeIdentity::new("http://central.test", node, &pkcs8).unwrap()
}

struct Central {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
    clock: FakeClock,
}

fn central() -> (Central, NodeIdentity) {
    let db = testdb();
    let identity = enrolled(&db);
    let clock = FakeClock::new(1_000.0);
    let central = Central {
        links: Links::on_testdb(Arc::new(clock.clone())),
        db: Arc::new(Mutex::new(db)),
        clock,
    };
    (central, identity)
}

impl Central {
    /// A connection served by the central: the node's end.
    fn connect(&self) -> Wire {
        let (node, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        node
    }
}

/// The node's end of a connection, played by the test.
struct NodeEnd {
    wire: Wire,
    node: NodeId,
}

impl NodeEnd {
    /// Answer the central's challenge as `identity`: the frame the central answers with.
    async fn answer(mut wire: Wire, identity: &NodeIdentity) -> (NodeEnd, Frame) {
        let offer: ChallengeOffer = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
        assert_eq!(offer.v, MAJOR);
        wire.send(serde_json::to_string(&identity.answer(&offer.challenge)).unwrap());
        let first = decode(&wire.rx.recv().await.unwrap()).unwrap();
        let end = NodeEnd {
            wire,
            node: identity.node().clone(),
        };
        (end, first)
    }

    async fn answer_sealed(mut wire: Wire, identity: &NodeIdentity) -> NodeEnd {
        let offer: ChallengeOffer = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
        let ephemeral = Ephemeral::generate().unwrap();
        let handshake = Handshake {
            node: identity.node().clone(),
            challenge: offer.challenge,
            central_ephemeral: offer.ephemeral.unwrap(),
            node_ephemeral: ephemeral.public().clone(),
            central_key: offer.central_key.unwrap(),
        };
        let answer = ChallengeAnswer {
            v: MAJOR,
            node: identity.node().clone(),
            signature: identity.sign_handshake(&handshake),
            ephemeral: Some(ephemeral.public().clone()),
        };
        assert!(wire.send(serde_json::to_string(&answer).unwrap()));
        let accept: ChallengeAccept = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
        assert!(super::super::channel::verify_accept(
            &handshake.central_key,
            &handshake,
            &accept
        ));
        let keys = ephemeral
            .agree(&handshake.central_ephemeral, &handshake, Side::Node)
            .unwrap();
        NodeEnd {
            wire: sealed(wire, keys),
            node: identity.node().clone(),
        }
    }

    fn send(&self, id: &str, seq: u64, body: Body) {
        let frame = Frame::new(FrameId(id.to_owned()), seq, self.node.clone(), body);
        self.wire.send(serde_json::to_string(&frame).unwrap());
    }

    async fn frame(&mut self) -> Frame {
        decode(&self.wire.rx.recv().await.expect("the central answers")).unwrap()
    }

    async fn ack(&mut self) -> u64 {
        match self.frame().await.body {
            Body::Ack(AckBody { through }) => through,
            other => panic!("not an ack: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_node_that_signs_the_challenge_is_linked_and_its_hello_and_load_are_kept() {
    let (central, identity) = central();
    let (mut node, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert_eq!(first.body, Body::Ack(AckBody { through: 0 }));
    assert_eq!(first.node, *identity.node());
    node.send("n1", 1, Body::Hello(hello(vec![MAJOR])));
    assert_eq!(node.ack().await, 1);
    let before_load = central.links.live();
    assert_eq!(before_load.len(), 1);
    assert_eq!(before_load[0].name, LAPTOP);
    assert!(!before_load[0].online, "no load yet");
    node.send("n2", 2, Body::Load(load()));
    assert_eq!(node.ack().await, 2);
    let live = central.links.live();
    assert!(live[0].online);
    assert_eq!(live[0].hello, Some(hello(vec![MAJOR])));
    assert_eq!(live[0].load, Some(load()));
    assert_eq!(live[0].load_ts, Some(1_000.0));
    // Three heartbeats missed: offline, though connected.
    central.clock.advance(LOAD_STALE + Duration::from_secs(1));
    assert!(!central.links.live()[0].online);
    drop(node);
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert!(central.links.nodes()[identity.node()].conn.is_none());
}

#[tokio::test]
async fn another_key_or_a_revoked_node_is_refused_unauthenticated() {
    let (central, identity) = central();
    let stranger = NodeIdentity::new(
        "http://central.test",
        identity.node().clone(),
        &generate_key().unwrap(),
    )
    .unwrap();
    let (mut node, first) = NodeEnd::answer(central.connect(), &stranger).await;
    let Body::Error(error) = first.body else {
        panic!("another key is refused: {first:?}");
    };
    assert_eq!(error.code, ErrorCode::Unauthenticated);
    assert_eq!(node.wire.rx.recv().await, None, "the central closes");
    assert_eq!(central.links.live(), Vec::new());

    revoke(&central.db.lock().unwrap(), LAPTOP, 200.0).unwrap();
    let (_, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert!(
        matches!(&first.body, Body::Error(e) if e.code == ErrorCode::Unauthenticated),
        "{first:?}"
    );

    let mut wire = central.connect();
    wire.rx.recv().await.unwrap();
    wire.send("not an answer".to_owned());
    let first = decode(&wire.rx.recv().await.unwrap()).unwrap();
    assert!(
        matches!(&first.body, Body::Error(e) if e.code == ErrorCode::Malformed),
        "{first:?}"
    );
    let mut wire = central.connect();
    let offer: ChallengeOffer = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
    let mut answer: ChallengeAnswer = identity.answer(&offer.challenge);
    answer.v = 2;
    wire.send(serde_json::to_string(&answer).unwrap());
    let first = decode(&wire.rx.recv().await.unwrap()).unwrap();
    assert!(
        matches!(&first.body, Body::Error(e) if e.code == ErrorCode::VersionUnsupported && e.majors == [MAJOR]),
        "{first:?}"
    );
}

/// A registry the central cannot read is no verdict on the node: its answer is refused `node_unavailable`, which the
/// node retries, never `unauthenticated`, which stops it for good.
#[tokio::test]
async fn a_registry_the_central_cannot_read_refuses_the_node_for_now_not_for_good() {
    let (central, identity) = central();
    central
        .db
        .lock()
        .unwrap()
        .conn()
        .execute_batch("DROP TABLE node_keys")
        .unwrap();
    let (_, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert!(
        matches!(&first.body, Body::Error(e) if e.code == ErrorCode::NodeUnavailable),
        "{first:?}"
    );
}

/// `identity` linked, with its hello and a load: online.
async fn online(central: &Central, identity: &NodeIdentity) -> NodeEnd {
    let (mut node, _) = NodeEnd::answer(central.connect(), identity).await;
    node.send("n1", 1, Body::Hello(hello(vec![MAJOR])));
    assert_eq!(node.ack().await, 1);
    node.send("n2", 2, Body::Load(load()));
    assert_eq!(node.ack().await, 2);
    node
}

#[tokio::test]
async fn a_revoked_node_is_cut_its_sessions_parked_for_good_and_takes_no_more_work() {
    let (central, identity) = central();
    let mut node = online(&central, &identity).await;
    central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap();
    // Revoked in the registry by another process: the central reads it within LIVE_CHECK.
    revoke(&central.db.lock().unwrap(), LAPTOP, 200.0).unwrap();
    central.clock.advance(LIVE_CHECK);
    assert_eq!(node.wire.rx.recv().await, None, "the uplink is cut");
    assert_eq!(central.links.live(), Vec::new());
    assert_eq!(central.links.node_named(LAPTOP), None);
    let parked = central.links.placed.get("S").unwrap().parked.unwrap();
    assert_eq!(parked.reason, crate::node::offline::ParkReason::Revoked);
    let refused = central
        .links
        .call(
            identity.node(),
            Body::Send(SendBody {
                session: "S".to_owned(),
                message: SendMessage::Abort,
            }),
        )
        .await
        .unwrap_err();
    assert!(
        refused.message().contains("node_unavailable"),
        "{refused:?}"
    );
    let (_, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert!(
        matches!(&first.body, Body::Error(e) if e.code == ErrorCode::Unauthenticated),
        "its next connection is refused: {first:?}"
    );

    // `node revoke` on overlordd unlinks at once.
    let (second, identity) = self::central();
    let mut node = online(&second, &identity).await;
    second.links.unlink(identity.node());
    assert_eq!(node.wire.rx.recv().await, None, "the uplink is cut at once");
    assert_eq!(second.links.live(), Vec::new());
}

/// A `send` of an abort to session `S` on `node`, run as its own task.
fn abort_on(links: &Arc<Links>, node: &NodeId) -> tokio::task::JoinHandle<Result<(), Error>> {
    let (links, node) = (Arc::clone(links), node.clone());
    tokio::spawn(async move {
        links
            .call(
                &node,
                Body::Send(SendBody {
                    session: "S".to_owned(),
                    message: SendMessage::Abort,
                }),
            )
            .await
    })
}

#[tokio::test]
async fn a_frame_the_node_may_have_taken_without_answering_is_unanswered_and_never_retried() {
    let (central, identity) = central();
    let mut node = online(&central, &identity).await;

    let waiting = abort_on(&central.links, identity.node());
    assert!(matches!(node.frame().await.body, Body::Send(_)));
    central.clock.advance(CALL_WITHIN);
    let lost = waiting.await.unwrap().unwrap_err();
    assert!(matches!(lost, Error::Unanswered(_)), "{lost:?}");
    assert!(
        lost.message().contains("no answer to the send within"),
        "{lost:?}"
    );
    assert!(
        !undelivered(&lost),
        "a start whose answer was lost is never sent again"
    );

    let waiting = abort_on(&central.links, identity.node());
    assert!(matches!(node.frame().await.body, Body::Send(_)));
    drop(node);
    let dropped = waiting.await.unwrap().unwrap_err();
    assert!(matches!(dropped, Error::Unanswered(_)), "{dropped:?}");
    assert!(
        dropped
            .message()
            .contains("its connection dropped before it took the send"),
        "{dropped:?}"
    );
    assert!(!undelivered(&dropped));
}

#[tokio::test]
async fn a_node_enrolled_again_under_a_revoked_name_is_the_one_the_name_reaches() {
    let (central, revoked) = central();
    let mut old = online(&central, &revoked).await;
    let gone = revoke(&central.db.lock().unwrap(), LAPTOP, 200.0).unwrap();
    // As `node revoke` does once the hub removed the node's instance.
    forget_mimic_instance(&central.db.lock().unwrap(), &gone.id).unwrap();
    let again = enrolled(&central.db.lock().unwrap());
    assert_ne!(again.node(), revoked.node());
    let _new = online(&central, &again).await;
    assert_eq!(
        old.wire.rx.recv().await,
        None,
        "the revoked node's uplink is cut"
    );
    let named = central.links.node_named(LAPTOP).unwrap();
    assert_eq!(named.id, *again.node());
    assert!(named.online);
    assert_eq!(central.links.live().len(), 1);
}

#[tokio::test]
async fn each_frame_is_taken_once_by_seq_and_an_id_taken_with_another_seq_is_a_replay() {
    let (central, identity) = central();
    let (mut node, _) = NodeEnd::answer(central.connect(), &identity).await;
    node.send("n3", 3, Body::Hello(hello(vec![MAJOR])));
    assert_eq!(node.ack().await, 0, "3 is taken, ahead of 1 and 2");
    node.send("n1", 1, Body::Load(load()));
    assert_eq!(node.ack().await, 1);
    node.send("n2", 2, Body::Load(load()));
    assert_eq!(node.ack().await, 3);
    node.send("n2", 2, Body::Load(load()));
    assert_eq!(node.ack().await, 3, "taken already: acknowledged again");
    node.send("n2", 4, Body::Load(load()));
    let refused = node.frame().await;
    let Body::Error(error) = refused.body else {
        panic!("an id taken with another seq is a replay: {refused:?}");
    };
    assert_eq!(error.code, ErrorCode::Replay);
    assert_eq!(error.of, Some(FrameId("n2".to_owned())));
    // A frame of another node, a frame the central never takes, and one it cannot read are refused too.
    let mut other = Frame::new(
        FrameId("x".to_owned()),
        4,
        NodeId("nd_other".to_owned()),
        Body::Load(load()),
    );
    node.wire.send(serde_json::to_string(&other).unwrap());
    assert!(
        matches!(node.frame().await.body, Body::Error(e) if e.code == ErrorCode::Unauthenticated)
    );
    other.node = identity.node().clone();
    other.body = Body::Send(SendBody {
        session: "A".to_owned(),
        message: SendMessage::Abort,
    });
    node.wire.send(serde_json::to_string(&other).unwrap());
    assert!(matches!(node.frame().await.body, Body::Error(e) if e.code == ErrorCode::Malformed));
    assert_eq!(node.ack().await, 4);
    node.wire.send("{".to_owned());
    assert!(matches!(node.frame().await.body, Body::Error(e) if e.code == ErrorCode::Malformed));
    // A reconnect resumes from the last frame taken, and replaces the first connection.
    let (mut again, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert_eq!(first.body, Body::Ack(AckBody { through: 4 }));
    node.send("n5", 5, Body::Load(load()));
    assert_eq!(
        node.wire.rx.recv().await,
        None,
        "the replaced connection closes"
    );
    again.send("n5", 5, Body::Load(load()));
    assert_eq!(again.ack().await, 5);
}

/// A hello an earlier connection left ahead of frames that never came (the link dropped), then a node that restarted
/// and numbers again from the central's ack: its frame of that seq is taken, not dropped as taken already.
#[tokio::test]
async fn a_hello_left_ahead_by_a_dropped_connection_never_swallows_a_restarted_node_s_frame() {
    let (central, identity) = central();
    let (mut node, _) = NodeEnd::answer(central.connect(), &identity).await;
    for seq in 1..=9 {
        node.send(&format!("a{seq}"), seq, Body::Load(load()));
        assert_eq!(node.ack().await, seq);
    }
    // The node held 10 to 20 and sent its hello 21 first; the link drops before 10 arrives.
    node.send("a21", 21, Body::Hello(hello(vec![MAJOR])));
    assert_eq!(node.ack().await, 9);
    drop(node);
    let (mut node, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert_eq!(first.body, Body::Ack(AckBody { through: 9 }));
    let mut restarted = load();
    restarted.queue_len = 21;
    for seq in 10..=21 {
        let body = if seq == 21 {
            Body::Load(restarted.clone())
        } else {
            Body::Load(load())
        };
        node.send(&format!("b{seq}"), seq, body);
        assert_eq!(node.ack().await, seq);
    }
    assert_eq!(central.links.live()[0].load.as_ref().unwrap().queue_len, 21);
}

/// A node that fails the same move on every reconnection (each retry a new `at`) is told the main session once; a new
/// target release, a new failure detail, or the same failure after the node moved is told again.
#[tokio::test]
async fn a_failed_move_is_told_once_per_target_and_detail_not_per_reconnection() {
    fn hello_on(version: &str) -> HelloBody {
        HelloBody {
            version: Some(version.to_owned()),
            ..hello(vec![MAJOR])
        }
    }
    fn failed(version: &str, detail: &str, at: f64) -> LoadBody {
        LoadBody {
            upgrade: Some(NodeUpgrade {
                state: NodeUpgradeState::Failed,
                version: version.to_owned(),
                detail: Some(detail.to_owned()),
                at,
            }),
            ..load()
        }
    }
    async fn told(central: &Central, node: &mut NodeEnd, seq: u64, body: Body) -> Vec<String> {
        node.send(&format!("f{seq}"), seq, body);
        assert_eq!(node.ack().await, seq);
        central
            .links
            .take_upgrade_failures()
            .into_iter()
            .map(|f| {
                format!(
                    "{} {} -> {}: {}",
                    f.name,
                    f.running.unwrap_or_default(),
                    f.upgrade.version,
                    f.upgrade.detail.unwrap_or_default()
                )
            })
            .collect()
    }
    const NO_MAC: &str = "SHA256SUMS: 404";
    let (central, identity) = central();
    let mut seq = 0;
    let mut next = || {
        seq += 1;
        seq
    };

    let (mut node, _) = NodeEnd::answer(central.connect(), &identity).await;
    assert_eq!(
        told(&central, &mut node, next(), Body::Hello(hello_on("12.9.0"))).await,
        Vec::<String>::new()
    );
    assert_eq!(
        told(
            &central,
            &mut node,
            next(),
            Body::Load(failed("13.0.0", NO_MAC, 1.0))
        )
        .await,
        [format!("{LAPTOP} 12.9.0 -> 13.0.0: {NO_MAC}")]
    );
    // Two reconnections, each retrying and failing the same way at a new time: nothing more told.
    for at in [2.0, 3.0] {
        let (mut again, _) = NodeEnd::answer(central.connect(), &identity).await;
        told(
            &central,
            &mut again,
            next(),
            Body::Hello(hello_on("12.9.0")),
        )
        .await;
        assert_eq!(
            told(
                &central,
                &mut again,
                next(),
                Body::Load(failed("13.0.0", NO_MAC, at))
            )
            .await,
            Vec::<String>::new(),
            "the same failure after a reconnection is not told again"
        );
        node = again;
    }
    assert_eq!(
        told(
            &central,
            &mut node,
            next(),
            Body::Load(failed("13.0.1", NO_MAC, 4.0))
        )
        .await,
        [format!("{LAPTOP} 12.9.0 -> 13.0.1: {NO_MAC}")],
        "a new target release is told"
    );
    assert_eq!(
        told(
            &central,
            &mut node,
            next(),
            Body::Load(failed("13.0.1", "checksum mismatch", 5.0))
        )
        .await,
        [format!("{LAPTOP} 12.9.0 -> 13.0.1: checksum mismatch")],
        "a new failure detail is told"
    );
    let (mut moved, _) = NodeEnd::answer(central.connect(), &identity).await;
    told(
        &central,
        &mut moved,
        next(),
        Body::Hello(hello_on("13.0.0")),
    )
    .await;
    assert_eq!(
        told(
            &central,
            &mut moved,
            next(),
            Body::Load(failed("13.0.1", "checksum mismatch", 6.0))
        )
        .await,
        [format!("{LAPTOP} 13.0.0 -> 13.0.1: checksum mismatch")],
        "after the node moved, the same failure is told again"
    );
    let live = central.links.live();
    assert_eq!(
        live[0].upgrade().map(|u| u.at),
        Some(6.0),
        "the node list shows the live state"
    );
}

/// A node that skips a `seq` and keeps sending past it fills at most [`TAKEN_AHEAD_MAX`]: the next is refused, the
/// connection closed, and the node's next connection resumes from what the central took in order.
#[tokio::test]
async fn frames_held_past_a_missing_seq_are_capped_and_the_node_closed_past_the_cap() {
    let (central, identity) = central();
    let (mut node, _) = NodeEnd::answer(central.connect(), &identity).await;
    node.send("n1", 1, Body::Load(load()));
    assert_eq!(node.ack().await, 1);
    let cap = u64::try_from(TAKEN_AHEAD_MAX).unwrap();
    for seq in 3..3 + cap {
        node.send(&format!("n{seq}"), seq, Body::Load(load()));
        assert_eq!(node.ack().await, 1, "{seq} is held past the missing 2");
    }
    let past = 3 + cap;
    node.send(&format!("n{past}"), past, Body::Load(load()));
    let refused = node.frame().await;
    let Body::Error(error) = refused.body else {
        panic!("past the cap: {refused:?}");
    };
    assert_eq!(error.code, ErrorCode::Malformed);
    assert_eq!(error.of, Some(FrameId(format!("n{past}"))));
    assert!(error.detail.contains("send in seq order"), "{error:?}");
    assert_eq!(node.wire.rx.recv().await, None, "the connection is closed");

    let (mut again, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert_eq!(first.body, Body::Ack(AckBody { through: 1 }));
    again.send("m2", 2, Body::Load(load()));
    assert_eq!(
        again.ack().await,
        2,
        "the held frames were forgotten with the connection"
    );
}

#[tokio::test]
async fn an_answer_too_long_or_naming_no_issued_id_is_refused_without_echoing_it() {
    let (central, identity) = central();
    let mut wire = central.connect();
    let offer: ChallengeOffer = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
    let mut answer = identity.answer(&offer.challenge);
    answer.node = NodeId("x".repeat(ANSWER_MAX_BYTES));
    wire.send(serde_json::to_string(&answer).unwrap());
    let refused = decode(&wire.rx.recv().await.unwrap()).unwrap();
    assert!(
        matches!(&refused.body, Body::Error(e) if e.code == ErrorCode::Malformed),
        "{refused:?}"
    );
    assert_eq!(refused.node, NodeId(String::new()));
    let mut wire = central.connect();
    let offer: ChallengeOffer = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
    let mut answer = identity.answer(&offer.challenge);
    answer.node = NodeId("nd_<script>".to_owned());
    wire.send(serde_json::to_string(&answer).unwrap());
    let refused = decode(&wire.rx.recv().await.unwrap()).unwrap();
    assert!(
        matches!(&refused.body, Body::Error(e) if e.code == ErrorCode::Unauthenticated),
        "{refused:?}"
    );
    assert_eq!(refused.node, NodeId(String::new()), "the id is not echoed");
}

#[tokio::test]
async fn connections_past_the_handshake_cap_are_closed_before_anything_is_read() {
    let (central, identity) = central();
    let mut waiting = Vec::new();
    for _ in 0..HANDSHAKES_MAX {
        let mut wire = central.connect();
        wire.rx.recv().await.expect("a challenge");
        waiting.push(wire);
    }
    let mut refused = central.connect();
    assert_eq!(refused.rx.recv().await, None, "closed with no challenge");
    // One that leaves frees its place.
    let answered = waiting.pop().unwrap();
    drop(answered);
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    let (_, first) = NodeEnd::answer(central.connect(), &identity).await;
    assert_eq!(first.body, Body::Ack(AckBody { through: 0 }));
}

#[tokio::test]
async fn a_hello_without_this_major_is_refused_and_the_connection_closed() {
    let (central, identity) = central();
    let (mut node, _) = NodeEnd::answer(central.connect(), &identity).await;
    node.send("n1", 1, Body::Hello(hello(vec![MAJOR + 1])));
    let refused = node.frame().await;
    let Body::Error(error) = refused.body else {
        panic!("{refused:?}");
    };
    assert_eq!(error.code, ErrorCode::VersionUnsupported);
    assert_eq!(error.majors, [MAJOR]);
    assert_eq!(node.ack().await, 1);
    assert_eq!(node.wire.rx.recv().await, None);
    assert_eq!(central.links.live()[0].hello, None);
}

/// Each dial is served by the central in-process.
#[derive(Debug)]
struct ToCentral {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
}

impl Dial for ToCentral {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        Box::pin(async move { Ok::<_, Error>(node) })
    }
}

#[derive(Debug)]
struct FixedProbe;

impl Probe for FixedProbe {
    fn hello(&self) -> HelloBody {
        hello(vec![MAJOR])
    }

    fn load(&self) -> LoadBody {
        load()
    }
}

#[tokio::test]
async fn a_node_s_uplink_links_to_the_central_and_its_outbox_drains() {
    let (central, identity) = central();
    let node = identity.node().clone();
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(ToCentral {
            links: Arc::clone(&central.links),
            db: Arc::clone(&central.db),
        }),
        Arc::new(FixedProbe),
        Arc::new(central.clock.clone()),
    );
    for _ in 0..1_000 {
        let live = central.links.live();
        if live.first().is_some_and(|n| n.online) && uplink.pending() == 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let live = central.links.live();
    assert_eq!(live[0].id, node);
    assert!(live[0].online);
    assert_eq!(live[0].hello, Some(hello(vec![MAJOR])));
    assert_eq!(uplink.pending(), 0, "the central acknowledged everything");
}

// ── vault calls ──────────────────────────────────────────────────────────────────────────────────────────────────

mod vault {
    use std::sync::Arc;
    use std::time::Duration;

    use overlord_core::Error;
    use overlord_node_proto::vault::{
        ClosedWhy, Provider, VaultAnswer, VaultCall, VaultResultBody, Via, WindowInfo,
    };
    use overlord_node_proto::{AckBody, Body, MAJOR};

    use super::{Central, LAPTOP, Links, NodeEnd, central, hello, load};
    use crate::caller::{Caller, Principal};
    use crate::cli::Keyed;
    use crate::cli::credential::get_credential;
    use crate::rpc::backend::{Backend, SecretCommand};
    use crate::rpc::fake::{FakeChild, FakeHost, FakeRpc};
    use crate::vault::Registered;

    fn unlock_call() -> VaultCall {
        VaultCall::Unlock {
            provider: Provider::OnePassword,
            duration_s: 3600,
            reason: "deploy".to_owned(),
            session: "Ann".to_owned(),
        }
    }

    fn call_on(
        central: &Central,
        node: &overlord_node_proto::NodeId,
        call: VaultCall,
    ) -> tokio::task::JoinHandle<Result<VaultAnswer, Error>> {
        let (links, node) = (Arc::clone(&central.links), node.clone());
        tokio::spawn(async move {
            links
                .vault_call(&node, call, Duration::from_secs(180))
                .await
        })
    }

    /// The node takes the central's `vault` frame: its request id.
    async fn take_vault(node: &mut NodeEnd, seq: u64) -> String {
        let frame = node.frame().await;
        let Body::Vault(vault) = frame.body else {
            panic!("not a vault: {frame:?}");
        };
        node.send(
            &format!("n{seq}"),
            seq,
            Body::Ack(AckBody { through: frame.seq }),
        );
        assert_eq!(node.ack().await, seq);
        vault.request
    }

    #[tokio::test]
    async fn a_vault_call_is_answered_by_its_vault_result_and_the_window_is_kept() {
        let (central, identity) = central();
        let mut node = window_linked(&central, &identity, VAULT_NODE, Vec::new()).await;
        let waiting = call_on(&central, identity.node(), unlock_call());
        let request = take_vault(&mut node, 3).await;
        node.send(
            "n4",
            4,
            Body::VaultResult(VaultResultBody {
                request: Some(request),
                answer: VaultAnswer::Unlocked {
                    window: window(Provider::OnePassword, Via::Biometric),
                    reused: false,
                },
            }),
        );
        let answer = waiting.await.unwrap().unwrap();
        assert!(
            matches!(answer, VaultAnswer::Unlocked { reused: false, .. }),
            "{answer:?}"
        );
        let windows = central.links.vault_windows();
        assert_eq!(windows.len(), 1);
        assert_eq!(
            (windows[0].info.provider, windows[0].node_name.as_str()),
            (Provider::OnePassword, LAPTOP)
        );
    }

    #[tokio::test]
    async fn a_vault_call_with_no_answer_in_time_is_unanswered_naming_the_node_and_the_seconds() {
        let (central, identity) = central();
        let mut node = window_linked(&central, &identity, VAULT_NODE, Vec::new()).await;
        let waiting = call_on(&central, identity.node(), unlock_call());
        let request = take_vault(&mut node, 3).await;
        central.clock.advance(Duration::from_secs(180));
        let lost = waiting.await.unwrap().unwrap_err();
        assert!(matches!(lost, Error::Unanswered(_)), "{lost:?}");
        assert!(
            lost.message()
                .contains(&format!("no answer from node {LAPTOP}"))
                && lost.message().contains("within 180 s"),
            "{lost:?}"
        );
        node.send(
            "n4",
            4,
            Body::VaultResult(VaultResultBody {
                request: Some(request),
                answer: VaultAnswer::Locked {
                    provider: Provider::OnePassword,
                },
            }),
        );
        assert_eq!(node.ack().await, 4, "a late answer is taken and dropped");
    }

    #[tokio::test]
    async fn a_node_offline_or_without_the_capability_is_refused_before_anything_is_sent() {
        let (central, identity) = central();
        let refused = central
            .links
            .vault_call(identity.node(), unlock_call(), Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(matches!(refused, Error::Unavailable(_)), "{refused:?}");

        let mut node = window_linked(
            &central,
            &identity,
            &["vault:bitwarden", "vault-unlock", "authenticate:biometric"],
            Vec::new(),
        )
        .await;
        let refused = central
            .links
            .vault_call(identity.node(), unlock_call(), Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(
            refused
                .message()
                .contains("does not advertise vault:1password"),
            "{refused:?}"
        );
        let mixed = VaultCall::Read {
            refs: vec!["bw://bw-gh/password".to_owned(), "op://V/I/f".to_owned()],
            session: "Ann".to_owned(),
        };
        let refused = central
            .links
            .vault_call(identity.node(), mixed, Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(
            refused.message().contains("names refs of one provider"),
            "{refused:?}"
        );

        central
            .clock
            .advance(super::LOAD_STALE + Duration::from_secs(1));
        let refused = central
            .links
            .vault_call(identity.node(), unlock_call(), Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(refused.message().contains("is not online"), "{refused:?}");
        node.send("n3", 3, Body::Load(load()));
        assert_eq!(node.ack().await, 3, "nothing else was sent to the node");
    }

    // ── unlock windows ───────────────────────────────────────────────────────────────────────────────────────────

    const VAULT_NODE: &[&str] = &["vault:1password", "vault-unlock", "authenticate:biometric"];

    fn window(provider: Provider, via: Via) -> WindowInfo {
        WindowInfo {
            provider,
            via,
            opened_by: None,
            reason: None,
            opened_ts: 1_000.0,
            until_ts: 1_000.0 + 3600.0,
        }
    }

    /// The node linked with a hello and a load advertising `capabilities` and holding `windows` open.
    async fn window_linked(
        central: &Central,
        identity: &crate::node::identity::NodeIdentity,
        capabilities: &[&str],
        windows: Vec<WindowInfo>,
    ) -> NodeEnd {
        let (mut node, _) = NodeEnd::answer(central.connect(), identity).await;
        node.send("n1", 1, Body::Hello(hello(vec![MAJOR])));
        assert_eq!(node.ack().await, 1);
        let mut heartbeat = load();
        heartbeat.capabilities = capabilities.iter().map(|c| (*c).to_owned()).collect();
        heartbeat.windows = windows;
        node.send("n2", 2, Body::Load(heartbeat));
        assert_eq!(node.ack().await, 2);
        node
    }

    fn providers(central: &Central) -> Vec<Provider> {
        central
            .links
            .vault_windows()
            .into_iter()
            .map(|w| w.info.provider)
            .collect()
    }

    async fn yields() {
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_window_call_to_a_node_without_vault_unlock_is_refused_node_too_old() {
        let (central, identity) = central();
        let mut node = window_linked(&central, &identity, &["vault:1password"], Vec::new()).await;
        let refused = central
            .links
            .vault_call(identity.node(), unlock_call(), Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(
            refused
                .message()
                .starts_with(&format!("node_too_old: node {LAPTOP} ")),
            "{refused:?}"
        );
        assert!(
            refused.message().contains("restart its vault service"),
            "{refused:?}"
        );
        let read = VaultCall::Read {
            refs: vec!["op://V/I/f".to_owned()],
            session: "Ann".to_owned(),
        };
        let refused = central
            .links
            .vault_call(identity.node(), read, Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(
            refused.message().starts_with("node_too_old: "),
            "{refused:?}"
        );
        node.send("n3", 3, Body::Load(load()));
        assert_eq!(node.ack().await, 3, "nothing was sent to the node");
    }

    #[tokio::test]
    async fn an_unprompted_unlocked_is_kept_from_a_node_advertising_its_provider_and_dropped_otherwise()
     {
        let (central, identity) = central();
        let mut node = window_linked(&central, &identity, VAULT_NODE, Vec::new()).await;
        assert_eq!(providers(&central), []);
        for (seq, provider) in [(3, Provider::Bitwarden), (4, Provider::OnePassword)] {
            node.send(
                &format!("n{seq}"),
                seq,
                Body::VaultResult(VaultResultBody {
                    request: None,
                    answer: VaultAnswer::Unlocked {
                        window: window(provider, Via::Ssh),
                        reused: false,
                    },
                }),
            );
            assert_eq!(node.ack().await, seq);
        }
        assert_eq!(
            providers(&central),
            [Provider::OnePassword],
            "the node advertises no vault:bitwarden: that window is dropped"
        );
        let open = central.links.window_node(Provider::OnePassword).unwrap();
        assert_eq!((open.node_name.as_str(), open.info.via), (LAPTOP, Via::Ssh));
    }

    #[tokio::test]
    async fn a_closed_window_is_forgotten_and_what_it_gave_is_taken_back() {
        let (central, identity) = central();
        let rpc = Arc::new(std::sync::Mutex::new(FakeRpc::new()));
        rpc.lock().unwrap().sessions.insert(
            "Ann".to_owned(),
            FakeChild {
                running: true,
                ..FakeChild::default()
            },
        );
        let host: Arc<dyn Backend> = Arc::new(FakeHost::of(Arc::clone(&rpc)));
        central.links.vault.revoke_through(Arc::downgrade(&host));
        let mut node = window_linked(
            &central,
            &identity,
            VAULT_NODE,
            vec![window(Provider::OnePassword, Via::Biometric)],
        )
        .await;
        central.links.vault.hold(
            Registered {
                session: "Ann".to_owned(),
                secret: "vault-1password-1".to_owned(),
                node: identity.node().clone(),
                provider: Provider::OnePassword,
            },
            1_000.0,
        );
        node.send(
            "n3",
            3,
            Body::VaultResult(VaultResultBody {
                request: None,
                answer: VaultAnswer::WindowClosed {
                    provider: Provider::OnePassword,
                    why: ClosedWhy::Expired,
                },
            }),
        );
        assert_eq!(node.ack().await, 3);
        assert_eq!(providers(&central), []);
        yields().await;
        assert_eq!(
            rpc.lock().unwrap().calls,
            ["secret Ann revoke_secret vault-1password-1"]
        );
    }

    #[tokio::test]
    async fn a_central_restarted_learns_the_open_windows_again_from_the_next_load() {
        let (central, identity) = central();
        let node = window_linked(
            &central,
            &identity,
            VAULT_NODE,
            vec![window(Provider::OnePassword, Via::Biometric)],
        )
        .await;
        drop(node);
        let restarted = Central {
            links: Links::on_testdb(Arc::new(central.clock.clone())),
            db: Arc::clone(&central.db),
            clock: central.clock.clone(),
        };
        assert_eq!(providers(&restarted), []);
        let _node = window_linked(
            &restarted,
            &identity,
            VAULT_NODE,
            vec![window(Provider::OnePassword, Via::Biometric)],
        )
        .await;
        assert_eq!(providers(&restarted), [Provider::OnePassword]);
    }

    #[tokio::test]
    async fn a_window_of_a_node_whose_link_dropped_serves_no_read() {
        let (central, identity) = central();
        let node = window_linked(
            &central,
            &identity,
            VAULT_NODE,
            vec![window(Provider::OnePassword, Via::Biometric)],
        )
        .await;
        assert!(central.links.window_node(Provider::OnePassword).is_some());
        drop(node);
        for _ in 0..50 {
            if central.links.window_node(Provider::OnePassword).is_none() {
                break;
            }
            yields().await;
        }
        assert!(
            central.links.window_node(Provider::OnePassword).is_none(),
            "the dropped link's window is closed for reads"
        );
    }

    #[tokio::test]
    async fn get_credential_registers_the_value_in_the_calling_session_and_never_prints_it() {
        const VALUE: &str = "ghp_s3cr3t-value";
        let (central, identity) = central();
        crate::store::workspaces::init_workspace(
            &central.db.lock().unwrap(),
            "/w",
            "Lead",
            1.0,
            &crate::store::workspaces::WorkspaceFields::default(),
        )
        .unwrap();
        let rpc = Arc::new(std::sync::Mutex::new(FakeRpc::new()));
        rpc.lock().unwrap().sessions.insert(
            "Lead".to_owned(),
            FakeChild {
                running: true,
                ..FakeChild::default()
            },
        );
        let mut node = window_linked(
            &central,
            &identity,
            VAULT_NODE,
            vec![window(Provider::OnePassword, Via::Biometric)],
        )
        .await;
        let (links, db) = (Arc::clone(&central.links), Arc::clone(&central.db));
        let host = FakeHost::of(Arc::clone(&rpc));
        let got = tokio::spawn(async move {
            let k = Keyed {
                db,
                key: "/w".to_owned(),
                caller: Caller::new(overlord_core::Env::empty()).with_principal(Some(
                    Principal::Session {
                        name: "Lead".to_owned(),
                        workspace: "/w".to_owned(),
                    },
                )),
            };
            get_credential(&links, &host, &k, "op://Private/GitHub/token", 1_000.0).await
        });
        let request = take_vault(&mut node, 3).await;
        node.send(
            "n4",
            4,
            Body::VaultResult(VaultResultBody {
                request: Some(request),
                answer: VaultAnswer::Resolved {
                    values: vec![crate::vault::resolved_of(
                        "op://Private/GitHub/token".to_owned(),
                        VALUE.as_bytes().to_vec(),
                    )],
                },
            }),
        );
        let (answer, node_name) = got.await.unwrap().unwrap();
        assert_eq!(node_name, LAPTOP);
        assert_eq!(
            answer,
            serde_json::json!({
                "ref": "op://Private/GitHub/token",
                "placeholder": "$$SEC1$$",
                "until_ts": 1_000.0 + 3600.0,
            })
        );
        assert!(!answer.to_string().contains(VALUE));
        assert_eq!(
            rpc.lock().unwrap().calls,
            ["secret Lead register_secret vault-1password-1"]
        );
        assert!(central.links.vault.cleaner.holds_value(VALUE));
    }

    #[test]
    fn a_register_secret_frame_carries_the_value_and_its_debug_never_does() {
        let command = SecretCommand::Register {
            secret: "vault-1password-1".to_owned(),
            value: "hunter2".to_owned(),
            expires_at_ms: 4_600_000,
        };
        assert_eq!(
            command.to_json(),
            serde_json::json!({
                "type": "register_secret",
                "secret": "vault-1password-1",
                "value": "hunter2",
                "expiresAt": 4_600_000,
                "tools": ["bash"],
            })
        );
        assert!(!format!("{command:?}").contains("hunter2"));
    }
}

// ── sealed handshake ─────────────────────────────────────────────────────────────────────────────────────────────

mod sealed {
    use std::sync::{Arc, Mutex};

    use overlord_core::Error;
    use overlord_node_proto::enroll::{
        ChallengeAccept, ChallengeAnswer, ChallengeOffer, Handshake,
    };
    use overlord_node_proto::{AckBody, Body, ErrorCode, Frame, FrameId, MAJOR, decode};

    use super::{FixedProbe, LAPTOP, central, hello};
    use crate::node::channel::{Ephemeral, Side, sealed, verify_accept};
    use crate::node::uplink::{Dial, Uplink, UplinkConfig};
    use crate::node::wire::Wire;
    use crate::rpc::backend::BoxFuture;

    async fn yields() {
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
    }

    /// Each dial is served by the central in-process, every raw message both ways recorded in order.
    #[derive(Debug)]
    struct TapDial {
        links: Arc<super::Links>,
        db: Arc<Mutex<overlord_db::Db>>,
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl Dial for TapDial {
        fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
            let (node, mut near) = Wire::pair();
            let (mut far, central) = Wire::pair();
            let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
            tokio::spawn(async move { links.serve(&db, central).await });
            let seen = Arc::clone(&self.seen);
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        text = near.rx.recv() => {
                            let Some(text) = text else { return };
                            seen.lock().unwrap().push(text.clone());
                            if !far.send(text) { return }
                        }
                        text = far.rx.recv() => {
                            let Some(text) = text else { return };
                            seen.lock().unwrap().push(text.clone());
                            if !near.send(text) { return }
                        }
                    }
                }
            });
            Box::pin(async move { Ok::<_, Error>(node) })
        }
    }

    #[tokio::test]
    async fn a_node_s_uplink_links_over_a_sealed_channel_and_pins_the_central_s_key() {
        let (central, identity) = central();
        let identity = Arc::new(identity);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let uplink = Uplink::connect(
            UplinkConfig::new("ws://central.test/node/v1/uplink"),
            Arc::clone(&identity),
            Arc::new(TapDial {
                links: Arc::clone(&central.links),
                db: Arc::clone(&central.db),
                seen: Arc::clone(&seen),
            }),
            Arc::new(FixedProbe),
            Arc::new(central.clock.clone()),
        );
        for _ in 0..1_000 {
            let live = central.links.live();
            if live.first().is_some_and(|n| n.online) && uplink.pending() == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        let live = central.links.live();
        assert!(live[0].online, "linked");
        assert_eq!(live[0].hello, Some(hello(vec![MAJOR])));
        assert_eq!(uplink.pending(), 0, "the central acknowledged everything");
        assert_eq!(
            identity.central_key().as_ref(),
            Some(central.links.central_key()),
            "the node pinned the key the central presented"
        );
        let seen = seen.lock().unwrap().clone();
        let offer: ChallengeOffer = serde_json::from_str(&seen[0]).unwrap();
        assert_eq!(
            offer.central_key.as_ref(),
            Some(central.links.central_key())
        );
        let answer: ChallengeAnswer = serde_json::from_str(&seen[1]).unwrap();
        assert!(answer.ephemeral.is_some());
        let _: ChallengeAccept = serde_json::from_str(&seen[2]).unwrap();
        assert!(seen.len() > 5, "{seen:?}");
        for text in &seen[3..] {
            assert!(
                serde_json::from_str::<serde_json::Value>(text).is_err(),
                "a message after the accept crossed in clear: {text}"
            );
        }
    }

    /// The node's end of a sealed connection, played by hand: `plain` seals what it sends onto `tap`, and opens what
    /// the test hands it on `tap`; `raw` is the connection to the central.
    struct SealedNode {
        raw: Wire,
        plain: Wire,
        tap: Wire,
    }

    impl SealedNode {
        /// Send `frame` sealed: the sealed text, which went to the central.
        async fn send(&mut self, frame: &Frame) -> String {
            self.plain.send(serde_json::to_string(frame).unwrap());
            let sealed = self.tap.rx.recv().await.unwrap();
            self.raw.send(sealed.clone());
            sealed
        }

        /// The central's next frame, opened.
        async fn frame(&mut self) -> Frame {
            let sealed = self.raw.rx.recv().await.expect("the central answers");
            assert!(decode(&sealed).is_err(), "sealed, not in clear: {sealed}");
            self.tap.send(sealed);
            decode(&self.plain.rx.recv().await.unwrap()).unwrap()
        }
    }

    #[tokio::test]
    async fn a_sealed_node_is_linked_and_a_replayed_or_unsealed_message_closes_its_connection() {
        let (central, identity) = central();
        let mut raw = central.connect();
        let offer: ChallengeOffer = serde_json::from_str(&raw.rx.recv().await.unwrap()).unwrap();
        let central_key = offer.central_key.clone().unwrap();
        assert_eq!(&central_key, central.links.central_key());
        let ephemeral = Ephemeral::generate().unwrap();
        let handshake = Handshake {
            node: identity.node().clone(),
            challenge: offer.challenge.clone(),
            central_ephemeral: offer.ephemeral.clone().unwrap(),
            node_ephemeral: ephemeral.public().clone(),
            central_key: central_key.clone(),
        };
        raw.send(
            serde_json::to_string(&ChallengeAnswer {
                v: MAJOR,
                node: identity.node().clone(),
                signature: identity.sign_handshake(&handshake),
                ephemeral: Some(ephemeral.public().clone()),
            })
            .unwrap(),
        );
        let accept: ChallengeAccept = serde_json::from_str(&raw.rx.recv().await.unwrap()).unwrap();
        assert!(verify_accept(&central_key, &handshake, &accept));
        let keys = ephemeral
            .agree(&handshake.central_ephemeral, &handshake, Side::Node)
            .unwrap();
        let (inner, tap) = Wire::pair();
        let mut node = SealedNode {
            raw,
            plain: sealed(inner, keys),
            tap,
        };
        assert_eq!(node.frame().await.body, Body::Ack(AckBody { through: 0 }));
        let hello_frame = Frame::new(
            FrameId("n1".to_owned()),
            1,
            identity.node().clone(),
            Body::Hello(hello(vec![MAJOR])),
        );
        let sealed_hello = node.send(&hello_frame).await;
        assert_eq!(node.frame().await.body, Body::Ack(AckBody { through: 1 }));
        assert_eq!(central.links.live()[0].name, LAPTOP);

        node.raw.send(sealed_hello);
        assert_eq!(
            node.raw.rx.recv().await,
            None,
            "a replay closes the connection"
        );
        yields().await;
        assert!(central.links.nodes()[identity.node()].conn.is_none());

        // Linked again, a frame in clear on the sealed channel closes it too.
        let mut raw = central.connect();
        let offer: ChallengeOffer = serde_json::from_str(&raw.rx.recv().await.unwrap()).unwrap();
        let ephemeral = Ephemeral::generate().unwrap();
        let handshake = Handshake {
            node: identity.node().clone(),
            challenge: offer.challenge.clone(),
            central_ephemeral: offer.ephemeral.clone().unwrap(),
            node_ephemeral: ephemeral.public().clone(),
            central_key,
        };
        raw.send(
            serde_json::to_string(&ChallengeAnswer {
                v: MAJOR,
                node: identity.node().clone(),
                signature: identity.sign_handshake(&handshake),
                ephemeral: Some(ephemeral.public().clone()),
            })
            .unwrap(),
        );
        let _: ChallengeAccept = serde_json::from_str(&raw.rx.recv().await.unwrap()).unwrap();
        let _sealed_ack = raw.rx.recv().await.unwrap();
        raw.send(serde_json::to_string(&hello_frame).unwrap());
        assert_eq!(
            raw.rx.recv().await,
            None,
            "a frame in clear closes the connection"
        );
    }

    /// A node of an earlier release answers with no ephemeral key: the central links it unsealed (the migration
    /// window), so it can take the `upgrade` frame.
    #[tokio::test]
    async fn a_legacy_node_without_an_ephemeral_key_is_still_linked_unsealed() {
        let (central, identity) = central();
        let (mut node, first) = super::NodeEnd::answer(central.connect(), &identity).await;
        assert_eq!(first.body, Body::Ack(AckBody { through: 0 }));
        node.send("n1", 1, Body::Hello(hello(vec![MAJOR])));
        assert_eq!(node.ack().await, 1, "frames go in clear both ways");
        assert_eq!(central.links.live()[0].name, LAPTOP);
    }

    /// A sealed answer stripped of its ephemeral key does not pass as a legacy one: the node signed the handshake's
    /// transcript, not the bare challenge, so no one between can downgrade a sealed node.
    #[tokio::test]
    async fn a_sealed_answer_stripped_of_its_ephemeral_key_is_refused() {
        let (central, identity) = central();
        let mut raw = central.connect();
        let offer: ChallengeOffer = serde_json::from_str(&raw.rx.recv().await.unwrap()).unwrap();
        let ephemeral = Ephemeral::generate().unwrap();
        let handshake = Handshake {
            node: identity.node().clone(),
            challenge: offer.challenge.clone(),
            central_ephemeral: offer.ephemeral.clone().unwrap(),
            node_ephemeral: ephemeral.public().clone(),
            central_key: offer.central_key.clone().unwrap(),
        };
        raw.send(
            serde_json::to_string(&ChallengeAnswer {
                v: MAJOR,
                node: identity.node().clone(),
                signature: identity.sign_handshake(&handshake),
                ephemeral: None,
            })
            .unwrap(),
        );
        let refused = decode(&raw.rx.recv().await.unwrap()).unwrap();
        assert!(
            matches!(&refused.body, Body::Error(e) if e.code == ErrorCode::Unauthenticated),
            "{refused:?}"
        );
        assert_eq!(central.links.live(), Vec::new());
    }
}

// ── commands on a vault node's Mac (host_exec) ───────────────────────────────────────────────────────────────────

mod host_exec {
    use std::sync::Arc;
    use std::time::Duration;

    use overlord_core::Error;
    use overlord_node_proto::host_exec::{
        HostExecAnswer, HostExecCall, HostExecMode, HostExecRefusal, HostExecResultBody,
    };
    use overlord_node_proto::{AckBody, Body, MAJOR};

    use super::{Central, LAPTOP, NodeEnd, central, hello, load};

    fn sw_vers() -> HostExecCall {
        HostExecCall::Run {
            argv: vec!["sw_vers".to_owned()],
            cwd: None,
            timeout_s: 30,
            mode: HostExecMode::Ask,
            who: "session:Lead".to_owned(),
        }
    }

    /// The node linked with a hello and a load advertising `capabilities`.
    async fn linked(
        central: &Central,
        identity: &crate::node::identity::NodeIdentity,
        capabilities: &[&str],
    ) -> NodeEnd {
        let (mut node, _) = NodeEnd::answer(central.connect(), identity).await;
        node.send("n1", 1, Body::Hello(hello(vec![MAJOR])));
        assert_eq!(node.ack().await, 1);
        let mut heartbeat = load();
        heartbeat.capabilities = capabilities.iter().map(|c| (*c).to_owned()).collect();
        node.send("n2", 2, Body::Load(heartbeat));
        assert_eq!(node.ack().await, 2);
        node
    }

    fn call_on(
        central: &Central,
        call: HostExecCall,
    ) -> tokio::task::JoinHandle<Result<HostExecAnswer, Error>> {
        let links = Arc::clone(&central.links);
        tokio::spawn(async move { links.host_exec(LAPTOP, call).await })
    }

    #[tokio::test]
    async fn a_host_exec_goes_to_the_vault_node_that_advertises_it_and_its_answer_comes_back() {
        let (central, identity) = central();
        let mut node = linked(&central, &identity, &["host-exec"]).await;
        let waiting = call_on(&central, sw_vers());
        let frame = node.frame().await;
        let Body::HostExec(sent) = frame.body else {
            panic!("not a host_exec: {frame:?}");
        };
        assert_eq!(sent.call, sw_vers());
        node.send("n3", 3, Body::Ack(AckBody { through: frame.seq }));
        assert_eq!(node.ack().await, 3);
        node.send(
            "n4",
            4,
            Body::HostExecResult(HostExecResultBody {
                request: sent.request,
                answer: HostExecAnswer::Ran {
                    mode: HostExecMode::Ask,
                    window_until_ts: None,
                    exit_code: 0,
                    timed_out: false,
                    stdout: "ProductName: macOS\n".to_owned(),
                    stdout_truncated: false,
                    stderr: String::new(),
                    stderr_truncated: false,
                    duration_ms: 12,
                },
            }),
        );
        let answer = waiting.await.unwrap().unwrap();
        assert!(
            matches!(&answer, HostExecAnswer::Ran { exit_code: 0, stdout, .. } if stdout == "ProductName: macOS\n"),
            "{answer:?}"
        );
    }

    #[tokio::test]
    async fn a_node_that_does_not_advertise_host_exec_is_refused_before_anything_is_sent() {
        let (central, identity) = central();
        // A node that runs sessions advertises vault capabilities at most, never host-exec.
        let _node = linked(&central, &identity, &["vault:1password", "vault-unlock"]).await;
        let refused = central
            .links
            .host_exec(LAPTOP, sw_vers())
            .await
            .unwrap_err();
        assert!(refused.is_refusal(), "{refused:?}");
        assert!(
            refused.message().contains("does not advertise host-exec"),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn a_command_the_mac_could_not_run_is_refused_before_anything_is_sent() {
        let (central, identity) = central();
        let _node = linked(&central, &identity, &["host-exec"]).await;
        for (argv, cwd, timeout_s, says) in [
            (Vec::new(), None, 30, "1 to 256"),
            (vec!["a\0b".to_owned()], None, 30, "NUL"),
            (
                vec!["ls".to_owned()],
                Some("relative".to_owned()),
                30,
                "absolute",
            ),
            (vec!["ls".to_owned()], None, 601, "1 to 600"),
        ] {
            let call = HostExecCall::Run {
                argv,
                cwd,
                timeout_s,
                mode: HostExecMode::Ask,
                who: "user".to_owned(),
            };
            let refused = central.links.host_exec(LAPTOP, call).await.unwrap_err();
            assert!(refused.message().contains(says), "{says}: {refused:?}");
        }
    }

    #[tokio::test]
    async fn no_answer_within_the_confirm_and_the_timeout_is_unanswered_and_a_late_one_is_dropped()
    {
        let (central, identity) = central();
        let mut node = linked(&central, &identity, &["host-exec"]).await;
        let waiting = call_on(&central, sw_vers());
        let frame = node.frame().await;
        let Body::HostExec(sent) = frame.body else {
            panic!("not a host_exec: {frame:?}");
        };
        node.send("n3", 3, Body::Ack(AckBody { through: frame.seq }));
        assert_eq!(node.ack().await, 3);
        // 120 s of confirm, 30 s of command, then the grace.
        central
            .clock
            .advance(Duration::from_secs(120 + 30) + crate::node::node_exec::EXEC_ANSWER_GRACE);
        let lost = waiting.await.unwrap().unwrap_err();
        assert!(matches!(lost, Error::Unanswered(_)), "{lost:?}");
        assert!(lost.message().contains("may have run"), "{lost:?}");
        node.send(
            "n4",
            4,
            Body::HostExecResult(HostExecResultBody {
                request: sent.request,
                answer: HostExecAnswer::Refused {
                    code: HostExecRefusal::TimedOut,
                    mode: Some(HostExecMode::Ask),
                    detail: "late".to_owned(),
                },
            }),
        );
        assert_eq!(node.ack().await, 4, "a late answer is taken and dropped");
    }
}
