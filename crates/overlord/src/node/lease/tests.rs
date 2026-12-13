#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The lease rules on the central's `replica_leases` (in-memory SQLite), and the node's epoch floor.

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_db::{Db, testdb};
use overlord_node_proto::enroll::NodePublicKey;
use overlord_node_proto::replica::{GeneratedEntry, GeneratedKind};
use overlord_node_proto::{ErrorCode, FrameId, NodeId, Op, OpBody, Sha256};

use super::{
    Epoch, EpochFloor, Holder, Lease, LeaseError, LeaseRefusal, acquire, admits, check, check_op,
    current, granted, release,
};
use crate::node::enroll::{issue, redeem};
use crate::node::registry::revoke;

const REPLICA: &str = "worktrees/brew";

fn enrolled(db: &Db, name: &str) -> NodeId {
    let code = issue(db, name, 100.0).unwrap();
    let key = Ed25519KeyPair::generate().unwrap();
    let public = NodePublicKey(URL_SAFE_NO_PAD.encode(key.public_key().as_ref()));
    redeem(db, &code.code, &public, &format!("hub-{name}"), 101.0).unwrap()
}

fn refused(result: Result<impl std::fmt::Debug, LeaseError>) -> LeaseRefusal {
    match result {
        Err(LeaseError::Refused(refusal)) => refusal,
        other => panic!("{other:?} is not a lease refusal"),
    }
}

/// Every op, at `epoch` on [`REPLICA`].
fn every_op(epoch: u64) -> Vec<OpBody> {
    let digest = Sha256::parse(&"ab".repeat(32)).unwrap();
    [
        Op::Snapshot {
            generated: vec![GeneratedEntry {
                glob: "target/".to_owned(),
                kind: GeneratedKind::BuildOutput,
            }],
        },
        Op::Restore { artifact: digest },
        Op::Fetch {
            refs: vec!["refs/heads/feat/brew".to_owned()],
        },
        Op::Run {
            request: "rq_1".to_owned(),
            command: "brew --version".to_owned(),
        },
    ]
    .into_iter()
    .map(|op| OpBody {
        replica: REPLICA.to_owned(),
        epoch,
        op,
    })
    .collect()
}

#[test]
fn a_first_acquire_gets_epoch_1_and_a_second_acquire_without_release_is_refused() {
    let db = testdb();
    let laptop = enrolled(&db, "laptop");
    let build = enrolled(&db, "build-box");
    assert_eq!(acquire(&db, REPLICA, &laptop, 200.0).unwrap(), Epoch(1));
    for node in [&laptop, &build] {
        assert_eq!(
            refused(acquire(&db, REPLICA, node, 201.0)),
            LeaseRefusal::Held {
                replica: REPLICA.to_owned(),
                holder: laptop.clone(),
                epoch: Epoch(1),
            },
            "a second acquire by {} is refused",
            node.0
        );
    }
    assert_eq!(
        current(&db, REPLICA).unwrap(),
        Some(Lease {
            replica: REPLICA.to_owned(),
            holder: Holder::Node(laptop.clone()),
            epoch: Epoch(1),
        }),
        "the refused acquires changed nothing"
    );
    assert_eq!(
        release(&db, REPLICA, &laptop, Epoch(1), 202.0).unwrap(),
        Epoch(2)
    );
    assert_eq!(acquire(&db, REPLICA, &build, 203.0).unwrap(), Epoch(3));
}

#[test]
fn a_stale_epoch_is_refused_on_every_op() {
    let db = testdb();
    let laptop = enrolled(&db, "laptop");
    let build = enrolled(&db, "build-box");
    acquire(&db, REPLICA, &laptop, 200.0).unwrap();
    release(&db, REPLICA, &laptop, Epoch(1), 201.0).unwrap();
    acquire(&db, REPLICA, &build, 202.0).unwrap();
    for op in every_op(1) {
        let error = check_op(&db, &laptop, &op).unwrap_err();
        let refusal = error.to_refusal(Some(FrameId("c9".to_owned()))).unwrap();
        assert_eq!(refusal.code, ErrorCode::StaleEpoch, "{:?}", op.op);
        assert_eq!(refusal.of, Some(FrameId("c9".to_owned())));
        assert!(
            refusal
                .detail
                .contains(&format!("node {} holds it at epoch 3", build.0)),
            "{}",
            refusal.detail
        );
    }
    for op in every_op(3) {
        check_op(&db, &build, &op).unwrap();
        assert!(
            matches!(
                refused(check_op(&db, &laptop, &op)),
                LeaseRefusal::StaleEpoch { .. }
            ),
            "the holder's current epoch presented by another node is stale: {:?}",
            op.op
        );
    }
}

#[test]
fn an_epoch_never_turns_current_again_once_the_lease_moved() {
    let db = testdb();
    let laptop = enrolled(&db, "laptop");
    acquire(&db, REPLICA, &laptop, 200.0).unwrap();
    release(&db, REPLICA, &laptop, Epoch(1), 201.0).unwrap();
    assert_eq!(acquire(&db, REPLICA, &laptop, 202.0).unwrap(), Epoch(3));
    assert!(matches!(
        refused(check(&db, REPLICA, &laptop, Epoch(1))),
        LeaseRefusal::StaleEpoch {
            presented: Epoch(1),
            ..
        }
    ));
    check(&db, REPLICA, &laptop, Epoch(3)).unwrap();
}

#[test]
fn a_release_at_a_stale_epoch_is_refused_and_changes_nothing() {
    let db = testdb();
    let laptop = enrolled(&db, "laptop");
    acquire(&db, REPLICA, &laptop, 200.0).unwrap();
    let refusal = refused(release(&db, REPLICA, &laptop, Epoch(7), 201.0));
    assert_eq!(refusal.code(), Some(ErrorCode::StaleEpoch));
    assert_eq!(current(&db, REPLICA).unwrap().unwrap().epoch, Epoch(1));
    let never = refused(release(&db, "folders/never", &laptop, Epoch(1), 201.0));
    assert!(never.to_string().contains("it was never leased"), "{never}");
}

#[test]
fn a_revoked_or_unknown_node_takes_no_lease() {
    let db = testdb();
    enrolled(&db, "laptop");
    let laptop = enrolled(&db, "old-laptop");
    revoke(&db, "old-laptop", 150.0).unwrap();
    for node in [laptop, NodeId("nd_never".to_owned())] {
        assert_eq!(
            refused(acquire(&db, REPLICA, &node, 200.0)),
            LeaseRefusal::NotLive { node: node.clone() }
        );
    }
    assert_eq!(current(&db, REPLICA).unwrap(), None);
}

#[test]
fn a_revoked_node_still_named_as_holder_passes_no_op() {
    let db = testdb();
    let laptop = enrolled(&db, "laptop");
    acquire(&db, REPLICA, &laptop, 200.0).unwrap();
    check(&db, REPLICA, &laptop, Epoch(1)).unwrap();
    revoke(&db, "laptop", 201.0).unwrap();
    for op in every_op(1) {
        let error = check_op(&db, &laptop, &op).unwrap_err();
        assert_eq!(
            error.to_refusal(None).unwrap().code,
            ErrorCode::Unauthenticated,
            "{:?}",
            op.op
        );
    }
}

#[test]
fn a_replica_the_central_holds_again_is_granted_at_the_next_epoch() {
    let laptop = NodeId("nd_laptop".to_owned());
    let central = Lease {
        replica: REPLICA.to_owned(),
        holder: Holder::Central,
        epoch: Epoch(4),
    };
    assert_eq!(
        granted(Some(&central), REPLICA, &laptop).unwrap().epoch,
        Epoch(5)
    );
    assert_eq!(granted(None, REPLICA, &laptop).unwrap().epoch, Epoch(1));
    let refusal = admits(Some(&central), REPLICA, &laptop, Epoch(4)).unwrap_err();
    assert!(
        refusal
            .to_string()
            .contains("the central holds it at epoch 4"),
        "{refusal}"
    );
}

#[test]
fn the_node_refuses_an_op_older_than_one_it_took_whatever_the_op() {
    let mut floor = EpochFloor::default();
    floor.admit(&every_op(3)[0], None).unwrap();
    for op in every_op(2) {
        let refusal = floor
            .admit(&op, Some(FrameId("c4".to_owned())))
            .unwrap_err();
        assert_eq!(refusal.code, ErrorCode::StaleEpoch, "{:?}", op.op);
        assert_eq!(refusal.of, Some(FrameId("c4".to_owned())));
    }
    for op in every_op(3).iter().chain(&every_op(4)) {
        floor.admit(op, None).unwrap();
    }
    floor.admit(&every_op(3)[0], None).unwrap_err();
    let other = OpBody {
        replica: "folders/notes".to_owned(),
        ..every_op(1).remove(0)
    };
    floor.admit(&other, None).unwrap();
}

#[test]
fn an_op_that_carries_no_lease_passes_the_node_s_floor_and_leaves_it_as_it_was() {
    let mut floor = EpochFloor::default();
    floor.admit(&every_op(3)[0], None).unwrap();
    for op in every_op(0) {
        floor.admit(&op, None).unwrap();
    }
    floor.admit(&every_op(2)[0], None).unwrap_err();
    floor.admit(&every_op(3)[0], None).unwrap();
}
