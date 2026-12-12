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

mod identity {
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::{Arc, Mutex};

    use overlord_core::Env;
    use overlord_core::http::HttpRoute;
    use overlord_db::testdb;
    use overlord_node_proto::enroll::{EnrollReply, EnrollRequest};

    use super::super::enroll::{issue, redeem};
    use super::super::identity::{NodeIdentity, generate_key, join, uplink_url};
    use super::super::run::{identity_for, node_home};
    use super::LAPTOP;

    const CENTRAL: &str = "https://central.test";

    /// The central's `/node/v1/enroll`, in process: the registry redeems the code as the route does.
    fn central_route(env: &Env, db: &Arc<Mutex<overlord_db::Db>>) {
        let db = Arc::clone(db);
        env.http_routes().serve(
            CENTRAL,
            HttpRoute::from_fn(move |request| {
                assert_eq!(request.uri().path(), "/node/v1/enroll");
                let body: EnrollRequest = serde_json::from_slice(request.body()).unwrap();
                let redeemed = redeem(&db.lock().unwrap(), &body.code, &body.public_key, 200.0);
                let (status, body) = match redeemed {
                    Ok(node) => (200, serde_json::to_vec(&EnrollReply { node }).unwrap()),
                    Err(e) => (403, e.message().as_bytes().to_vec()),
                };
                http::Response::builder().status(status).body(body).unwrap()
            }),
        );
    }

    #[tokio::test]
    async fn join_enrolls_with_a_fresh_key_and_writes_a_private_identity_the_central_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node-identity.json");
        let env = Env::for_tests().with("OVERLORD_STATE_DIR", dir.path().to_str().unwrap());
        let db = Arc::new(Mutex::new(testdb()));
        central_route(&env, &db);
        let code = issue(&db.lock().unwrap(), LAPTOP, None, 100.0).unwrap();

        let refused = join(&env, &path, CENTRAL, "ovl_ne_wrong")
            .await
            .unwrap_err();
        assert!(
            refused.message().contains("refused the enrollment (403)"),
            "{}",
            refused.message()
        );
        assert!(!path.exists());

        let identity = join(&env, &path, &format!("{CENTRAL}/"), &code.code)
            .await
            .unwrap();
        assert_eq!(identity.central(), CENTRAL);
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let loaded = NodeIdentity::load(&path).unwrap();
        assert_eq!(loaded.node(), identity.node());
        let challenge = overlord_node_proto::enroll::Challenge("c".repeat(43));
        let answer = loaded.answer(&challenge);
        assert!(
            super::super::registry::verify(
                &db.lock().unwrap(),
                identity.node(),
                &challenge,
                &answer.signature
            )
            .unwrap()
        );
        assert_eq!(identity_for(&env, CENTRAL).unwrap().node(), identity.node());
        let elsewhere = identity_for(&env, "https://other.test").unwrap_err();
        assert!(
            elsewhere.message().contains("not https://other.test"),
            "{}",
            elsewhere.message()
        );

        let again = join(&env, &path, CENTRAL, &code.code).await.unwrap_err();
        assert!(
            again.message().contains("already holds"),
            "{}",
            again.message()
        );
    }

    #[test]
    fn the_uplink_url_is_the_centrals_with_a_websocket_scheme_and_a_missing_identity_names_join() {
        assert_eq!(
            uplink_url("https://c.ts.net/").unwrap(),
            "wss://c.ts.net/node/v1/uplink"
        );
        assert_eq!(
            uplink_url("http://127.0.0.1:7380").unwrap(),
            "ws://127.0.0.1:7380/node/v1/uplink"
        );
        assert!(uplink_url("c.ts.net").is_err());
        let identity = NodeIdentity::new(
            "http://localhost:1",
            overlord_node_proto::NodeId("nd_1".into()),
            &generate_key().unwrap(),
        )
        .unwrap();
        assert_eq!(
            identity.uplink_url().unwrap(),
            "ws://localhost:1/node/v1/uplink"
        );
        let dir = tempfile::tempdir().unwrap();
        let missing = NodeIdentity::load(&dir.path().join("none.json")).unwrap_err();
        assert!(
            missing.message().contains("overlord node join"),
            "{}",
            missing.message()
        );
        std::fs::write(dir.path().join("bad.json"), "{}").unwrap();
        assert!(NodeIdentity::load(&dir.path().join("bad.json")).is_err());
        assert!(
            NodeIdentity::new(
                "http://c",
                overlord_node_proto::NodeId("n".into()),
                b"not a key"
            )
            .is_err()
        );
    }

    #[test]
    fn a_plain_http_central_is_refused_unless_it_is_on_the_loopback() {
        for loopback in [
            "http://127.0.0.1:7380",
            "http://127.8.9.10",
            "http://[::1]:7380/",
            "http://LOCALHOST:7380",
        ] {
            assert!(
                uplink_url(loopback).unwrap().starts_with("ws://"),
                "{loopback}"
            );
        }
        for remote in [
            "http://c.ts.net",
            "http://100.64.0.7:7380",
            "http://[fd7a:115c:a1e0::1]:7380",
            "http://localhost.c.ts.net",
            "http://127.0.0.1.c.ts.net",
            "http://127.0.0.1@c.ts.net",
        ] {
            let refused = uplink_url(remote).unwrap_err();
            assert!(
                refused.message().contains("https://"),
                "{remote}: {}",
                refused.message()
            );
        }
        let identity = NodeIdentity::new(
            "http://c.ts.net",
            overlord_node_proto::NodeId("nd_1".into()),
            &generate_key().unwrap(),
        )
        .unwrap();
        assert!(
            identity.uplink_url().is_err(),
            "an identity enrolled over plain http elsewhere does not link"
        );
    }

    #[test]
    fn a_node_s_home_is_overlord_node_home_else_under_home() {
        let env = Env::empty().with("HOME", "/Users/ada");
        assert_eq!(
            node_home(&env).unwrap(),
            std::path::Path::new("/Users/ada/.overlord/home")
        );
        let env = env.with("OVERLORD_NODE_HOME", "/srv/node");
        assert_eq!(node_home(&env).unwrap(), std::path::Path::new("/srv/node"));
        assert!(node_home(&Env::empty()).is_err());
    }
}
