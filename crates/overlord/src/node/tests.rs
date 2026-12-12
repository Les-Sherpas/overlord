#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_db::{Db, testdb};

use super::enroll::{CODE_TTL_SECONDS, issue, redeem};
use super::registry::{NodeState, list, revoke, verify};
use overlord_node_proto::NodeId;
use overlord_node_proto::enroll::{Challenge, NodePublicKey, Signature};

const LAPTOP: &str = "laptop-work-fpwffdbk";

/// A node's key pair, as the node generates it on its own disk.
struct NodeKey(Ed25519KeyPair);

impl NodeKey {
    fn new() -> NodeKey {
        NodeKey(Ed25519KeyPair::generate().unwrap())
    }

    fn public(&self) -> NodePublicKey {
        NodePublicKey(URL_SAFE_NO_PAD.encode(self.0.public_key().as_ref()))
    }

    fn answer(&self, node: &NodeId, challenge: &Challenge) -> Signature {
        Signature(URL_SAFE_NO_PAD.encode(self.0.sign(&challenge.signed_bytes(node)).as_ref()))
    }
}

fn challenge(byte: u8) -> Challenge {
    Challenge(URL_SAFE_NO_PAD.encode([byte; 32]))
}

/// `name` enrolled at t=100 with a fresh key: its id and key.
fn enrolled(db: &Db, name: &str) -> (NodeId, NodeKey) {
    let code = issue(db, name, None, 100.0).unwrap();
    let key = NodeKey::new();
    let id = redeem(db, &code.code, &key.public(), 101.0).unwrap();
    (id, key)
}

fn refusal(result: Result<impl std::fmt::Debug, overlord_core::Error>) -> String {
    let error = result.unwrap_err();
    assert!(error.is_refusal(), "{error:?} is not a refusal");
    error.message().to_owned()
}

#[test]
fn a_code_redeems_once_and_a_second_redeem_is_refused() {
    let db = testdb();
    let code = issue(&db, LAPTOP, None, 100.0).unwrap();
    assert_eq!(code.expires, 100.0 + CODE_TTL_SECONDS);
    assert!(code.code.starts_with("ovl_ne_"));
    let id = redeem(&db, &code.code, &NodeKey::new().public(), 110.0).unwrap();
    assert!(id.0.starts_with("nd_") && id.0.len() == 35, "{}", id.0);
    let again = refusal(redeem(&db, &code.code, &NodeKey::new().public(), 111.0));
    assert!(again.contains("unknown or already used"), "{again}");
    let nodes = list(&db).unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].state, NodeState::Enrolled);
    assert_eq!(nodes[0].keys, 1);
}

#[test]
fn an_expired_code_is_refused_and_stays_refused() {
    let db = testdb();
    let code = issue(&db, LAPTOP, None, 100.0).unwrap();
    let expired = refusal(redeem(
        &db,
        &code.code,
        &NodeKey::new().public(),
        code.expires,
    ));
    assert!(expired.contains("expired"), "{expired}");
    assert_eq!(list(&db).unwrap()[0].state, NodeState::Pending);
    let just_before = redeem(
        &db,
        &code.code,
        &NodeKey::new().public(),
        code.expires - 0.001,
    );
    assert!(just_before.is_ok(), "{just_before:?}");
}

#[test]
fn an_unknown_code_is_refused() {
    let db = testdb();
    issue(&db, LAPTOP, None, 100.0).unwrap();
    let unknown = refusal(redeem(&db, "ovl_ne_guess", &NodeKey::new().public(), 101.0));
    assert!(unknown.contains("unknown or already used"), "{unknown}");
}

#[test]
fn the_node_s_signature_on_the_challenge_verifies_and_any_other_is_refused() {
    let db = testdb();
    let (id, key) = enrolled(&db, LAPTOP);
    let asked = challenge(7);
    assert!(verify(&db, &id, &asked, &key.answer(&id, &asked)).unwrap());

    let stranger = NodeKey::new();
    assert!(!verify(&db, &id, &asked, &stranger.answer(&id, &asked)).unwrap());
    assert!(!verify(&db, &id, &challenge(8), &key.answer(&id, &asked)).unwrap());
    let other = NodeId("nd_00000000000000000000000000000000".to_owned());
    assert!(!verify(&db, &other, &asked, &key.answer(&other, &asked)).unwrap());
    assert!(!verify(&db, &id, &asked, &Signature("not base64!".to_owned())).unwrap());
    assert!(!verify(&db, &id, &asked, &Signature(String::new())).unwrap());
}

#[test]
fn a_signature_answers_one_node_s_challenge_only() {
    let db = testdb();
    let (laptop, laptop_key) = enrolled(&db, LAPTOP);
    let (build, build_key) = enrolled(&db, "build-box");
    let asked = challenge(1);
    assert!(!verify(&db, &build, &asked, &laptop_key.answer(&laptop, &asked)).unwrap());
    assert!(!verify(&db, &laptop, &asked, &build_key.answer(&build, &asked)).unwrap());
    assert!(verify(&db, &build, &asked, &build_key.answer(&build, &asked)).unwrap());
}

#[test]
fn deleting_a_key_makes_the_next_verify_fail() {
    let db = testdb();
    let (id, key) = enrolled(&db, LAPTOP);
    let asked = challenge(3);
    let answer = key.answer(&id, &asked);
    assert!(verify(&db, &id, &asked, &answer).unwrap());
    db.conn()
        .execute("DELETE FROM node_keys WHERE node=?1", [&id.0])
        .unwrap();
    assert!(!verify(&db, &id, &asked, &answer).unwrap());
}

#[test]
fn a_revoked_node_never_verifies_and_its_name_enrolls_again_under_a_new_id() {
    let db = testdb();
    let (id, key) = enrolled(&db, LAPTOP);
    assert_eq!(revoke(&db, LAPTOP, 200.0).unwrap(), id);
    let asked = challenge(4);
    assert!(!verify(&db, &id, &asked, &key.answer(&id, &asked)).unwrap());
    let nodes = list(&db).unwrap();
    assert_eq!(nodes[0].state, NodeState::Revoked);
    assert_eq!(nodes[0].keys, 0);
    assert_eq!(nodes[0].revoked_ts, Some(200.0));

    let again = refusal(revoke(&db, LAPTOP, 201.0));
    assert!(again.contains("no live node named"), "{again}");
    let (new_id, new_key) = enrolled(&db, LAPTOP);
    assert_ne!(new_id, id);
    assert!(verify(&db, &new_id, &asked, &new_key.answer(&new_id, &asked)).unwrap());
    assert!(!verify(&db, &id, &asked, &new_key.answer(&id, &asked)).unwrap());
}

#[test]
fn revoking_a_pending_node_stops_its_code() {
    let db = testdb();
    let code = issue(&db, LAPTOP, None, 100.0).unwrap();
    revoke(&db, LAPTOP, 101.0).unwrap();
    let refused = refusal(redeem(&db, &code.code, &NodeKey::new().public(), 102.0));
    assert!(refused.contains("unknown or already used"), "{refused}");
}

#[test]
fn a_new_code_for_a_pending_name_replaces_the_earlier_one() {
    let db = testdb();
    let first = issue(&db, LAPTOP, None, 100.0).unwrap();
    let second = issue(&db, LAPTOP, Some("laptop"), 200.0).unwrap();
    assert_ne!(first.code, second.code);
    let stale = refusal(redeem(&db, &first.code, &NodeKey::new().public(), 201.0));
    assert!(stale.contains("unknown or already used"), "{stale}");
    redeem(&db, &second.code, &NodeKey::new().public(), 201.0).unwrap();
    let nodes = list(&db).unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].mimic_instance.as_deref(), Some("laptop"));
    assert_eq!(nodes[0].issued_ts, 200.0);
}

#[test]
fn an_enrolled_name_gets_no_new_code_until_revoked() {
    let db = testdb();
    enrolled(&db, LAPTOP);
    let refused = refusal(issue(&db, LAPTOP, None, 300.0));
    assert!(refused.contains("already enrolled"), "{refused}");
}

#[test]
fn a_key_that_is_not_ed25519_or_already_enrolled_is_refused_and_the_code_still_redeems() {
    let db = testdb();
    let (_, key) = enrolled(&db, "build-box");
    let code = issue(&db, LAPTOP, None, 100.0).unwrap();
    let short = refusal(redeem(
        &db,
        &code.code,
        &NodePublicKey(URL_SAFE_NO_PAD.encode([1_u8; 31])),
        101.0,
    ));
    assert!(short.contains("32 bytes"), "{short}");
    let taken = refusal(redeem(&db, &code.code, &key.public(), 101.0));
    assert!(taken.contains("already belongs to node"), "{taken}");
    redeem(&db, &code.code, &NodeKey::new().public(), 102.0).unwrap();
}

#[test]
fn a_name_must_be_a_host_name_and_a_mimic_instance_one_word() {
    let db = testdb();
    for bad in [
        "",
        "Laptop",
        "-laptop",
        "laptop-",
        "my laptop",
        "a.b",
        &"a".repeat(64),
    ] {
        let refused = refusal(issue(&db, bad, None, 1.0));
        assert!(refused.contains("node name"), "{bad:?}: {refused}");
    }
    for bad in ["", "two words", "tab\t"] {
        let refused = refusal(issue(&db, LAPTOP, Some(bad), 1.0));
        assert!(refused.contains("Mimic hub instance"), "{bad:?}: {refused}");
    }
    assert_eq!(list(&db).unwrap(), []);
}
