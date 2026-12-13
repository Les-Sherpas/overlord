#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Mutex;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::{Env, Error};
use overlord_db::{Db, testdb};
use overlord_node_proto::enroll::NodePublicKey;
use overlord_testkit::fake_anthropic::{API_KEY, FakeAnthropic};

use super::{enroll, revoke_key};
use crate::mimic::config::NODE_URL_SETTING;
use crate::mimic::hub::HubAdmin;
use crate::node::enroll::{issue, pending};
use crate::node::registry::{NodeState, list, revoke};

const LAPTOP: &str = "laptop-work-fpwffdbk";

/// A central whose Mimic is a fake hub taking its key for instance admin, with an empty registry.
struct Central {
    _dir: tempfile::TempDir,
    env: Env,
    hub: FakeAnthropic,
    db: Mutex<Db>,
}

impl Central {
    fn new() -> Central {
        let hub = FakeAnthropic::start(&Env::for_tests());
        let dir = tempfile::tempdir().unwrap();
        let env = hub.mimic_env(dir.path());
        hub.serve_hub_instances(API_KEY);
        Central {
            _dir: dir,
            env,
            hub,
            db: Mutex::new(testdb()),
        }
    }

    fn code(&self) -> String {
        issue(&self.db.lock().unwrap(), LAPTOP, 100.0).unwrap().code
    }

    fn instance_calls(&self) -> usize {
        self.hub
            .requests()
            .iter()
            .filter(|r| r.path.starts_with("/control/hub/instances"))
            .count()
    }
}

fn node_key() -> NodePublicKey {
    let pair = Ed25519KeyPair::generate().unwrap();
    NodePublicKey(URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()))
}

#[tokio::test]
async fn enrolling_mints_the_node_its_own_hub_key_and_the_central_keeps_only_the_instance_name() {
    let central = Central::new();
    let code = central.code();
    let reply = enroll(&central.db, &central.env, &code, &node_key(), 101.0)
        .await
        .unwrap();
    assert_eq!(reply.mimic.as_ref().unwrap().url, central.hub.url());
    let instances = central.hub.hub_instances();
    assert_eq!(
        instances.get(&reply.node.0),
        Some(&reply.mimic.as_ref().unwrap().key)
    );
    assert_ne!(reply.mimic.as_ref().unwrap().key, API_KEY);

    let nodes = list(&central.db.lock().unwrap()).unwrap();
    assert_eq!(nodes[0].state, NodeState::Enrolled);
    assert_eq!(
        nodes[0].mimic_instance.as_deref(),
        Some(reply.node.0.as_str())
    );
    let text: String = central
        .db
        .lock()
        .unwrap()
        .conn()
        .query_row(
            "SELECT group_concat(id || name || coalesce(code_sha256, '') || coalesce(mimic_instance, ''), '|') FROM nodes",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        !text.contains(&reply.mimic.as_ref().unwrap().key),
        "the central's db never holds a node's hub key: {text}"
    );
}

#[tokio::test]
async fn the_reply_names_the_hub_as_nodes_reach_it_when_mimic_node_url_is_set() {
    let central = Central::new();
    crate::config::daemon::DaemonFile::of(&central.env)
        .write(NODE_URL_SETTING, "https://mimic.example.ts.net/")
        .unwrap();
    let code = central.code();
    let reply = enroll(&central.db, &central.env, &code, &node_key(), 101.0)
        .await
        .unwrap();
    assert_eq!(
        reply.mimic.as_ref().unwrap().url,
        "https://mimic.example.ts.net"
    );
}

#[tokio::test]
async fn a_refused_code_never_reaches_the_hub() {
    let central = Central::new();
    central.code();
    let refused = enroll(
        &central.db,
        &central.env,
        "ovl_ne_guess",
        &node_key(),
        101.0,
    )
    .await
    .unwrap_err();
    assert!(refused.is_refusal(), "{refused:?}");
    assert_eq!(central.instance_calls(), 0);
}

#[tokio::test]
async fn a_hub_that_cannot_mint_leaves_the_code_redeemable() {
    let central = Central::new();
    let code = central.code();
    let key = node_key();
    central.hub.fail_hub_instances(Some(500));
    let failed = enroll(&central.db, &central.env, &code, &key, 101.0)
        .await
        .unwrap_err();
    assert!(matches!(failed, Error::Unavailable(_)), "{failed:?}");
    assert!(
        failed.message().contains("still redeems"),
        "{}",
        failed.message()
    );
    assert_eq!(
        list(&central.db.lock().unwrap()).unwrap()[0].state,
        NodeState::Pending
    );

    central.hub.fail_hub_instances(None);
    let reply = enroll(&central.db, &central.env, &code, &key, 102.0)
        .await
        .unwrap();
    assert_eq!(central.hub.hub_instances().len(), 1, "{:?}", reply.node);
}

#[tokio::test]
async fn a_leftover_instance_of_the_node_is_replaced_by_a_fresh_key() {
    let central = Central::new();
    let code = central.code();
    let key = node_key();
    let id = pending(&central.db.lock().unwrap(), &code, &key, 101.0)
        .unwrap()
        .id;
    let leftover = HubAdmin::of(&central.env)
        .unwrap()
        .add(&id.0)
        .await
        .unwrap();
    let reply = enroll(&central.db, &central.env, &code, &key, 101.0)
        .await
        .unwrap();
    assert_eq!(reply.node, id);
    assert_ne!(reply.mimic.as_ref().unwrap().key, leftover);
    assert_eq!(
        central.hub.hub_instances().get(&id.0),
        Some(&reply.mimic.as_ref().unwrap().key)
    );
}

#[tokio::test]
async fn a_central_without_mimic_refuses_to_enroll_naming_mimic_url() {
    let central = Central::new();
    let empty = tempfile::tempdir().unwrap();
    let env = central.env.clone().with(
        "OVERLORD_DAEMON_CONFIG",
        empty.path().join("overlordd.json").to_str().unwrap(),
    );
    let code = central.code();
    let failed = enroll(&central.db, &env, &code, &node_key(), 101.0)
        .await
        .unwrap_err();
    assert!(matches!(failed, Error::Unavailable(_)), "{failed:?}");
    assert!(
        failed.message().contains("mimic.url"),
        "{}",
        failed.message()
    );
}

#[tokio::test]
async fn revoking_removes_the_hub_instance_and_a_failed_removal_is_retried_by_revoking_again() {
    let central = Central::new();
    let code = central.code();
    let reply = enroll(&central.db, &central.env, &code, &node_key(), 101.0)
        .await
        .unwrap();

    central.hub.fail_hub_instances(Some(500));
    let revoked = revoke(&central.db.lock().unwrap(), LAPTOP, 200.0).unwrap();
    let failed = revoke_key(&central.db, &central.env, LAPTOP, &revoked)
        .await
        .unwrap_err();
    assert!(matches!(failed, Error::Unavailable(_)), "{failed:?}");
    assert!(
        failed.message().contains("still works")
            && failed.message().contains("overlord node revoke"),
        "{}",
        failed.message()
    );
    let nodes = list(&central.db.lock().unwrap()).unwrap();
    assert_eq!(nodes[0].state, NodeState::Revoked);
    assert_eq!(
        nodes[0].mimic_instance.as_deref(),
        Some(reply.node.0.as_str())
    );
    assert!(central.hub.hub_instances().contains_key(&reply.node.0));

    central.hub.fail_hub_instances(None);
    let retried = revoke(&central.db.lock().unwrap(), LAPTOP, 300.0).unwrap();
    assert!(retried.already);
    let removed = revoke_key(&central.db, &central.env, LAPTOP, &retried)
        .await
        .unwrap();
    assert_eq!(removed.as_deref(), Some(reply.node.0.as_str()));
    assert!(central.hub.hub_instances().is_empty());
    assert_eq!(
        list(&central.db.lock().unwrap()).unwrap()[0].mimic_instance,
        None
    );
    assert!(revoke(&central.db.lock().unwrap(), LAPTOP, 301.0).is_err());
}

#[tokio::test]
async fn revoking_a_node_whose_instance_the_hub_lost_forgets_it_and_a_pending_one_touches_nothing()
{
    let central = Central::new();
    let code = central.code();
    let reply = enroll(&central.db, &central.env, &code, &node_key(), 101.0)
        .await
        .unwrap();
    HubAdmin::of(&central.env)
        .unwrap()
        .remove(&reply.node.0)
        .await
        .unwrap();
    let revoked = revoke(&central.db.lock().unwrap(), LAPTOP, 200.0).unwrap();
    let removed = revoke_key(&central.db, &central.env, LAPTOP, &revoked)
        .await
        .unwrap();
    assert_eq!(removed.as_deref(), Some(reply.node.0.as_str()));
    assert_eq!(
        list(&central.db.lock().unwrap()).unwrap()[0].mimic_instance,
        None
    );

    central.code();
    let calls = central.instance_calls();
    let pending = revoke(&central.db.lock().unwrap(), LAPTOP, 300.0).unwrap();
    assert_eq!(
        revoke_key(&central.db, &central.env, LAPTOP, &pending)
            .await
            .unwrap(),
        None
    );
    assert_eq!(central.instance_calls(), calls);
}

#[tokio::test]
async fn a_redeem_refused_after_the_mint_removes_the_instance_it_minted() {
    let central = Central::new();
    let db = std::sync::Arc::new(Mutex::new(testdb()));
    let code = issue(&db.lock().unwrap(), LAPTOP, 100.0).unwrap().code;
    let removed: std::sync::Arc<Mutex<Vec<String>>> = std::sync::Arc::default();
    // A hub whose mint lands while the node is revoked: the redeem that follows it is refused.
    let hub = overlord_testkit::fake_origin();
    {
        let db = std::sync::Arc::clone(&db);
        let removed = std::sync::Arc::clone(&removed);
        central.env.http_routes().serve(
            &hub,
            overlord_core::http::HttpRoute::from_fn(move |request| {
                let path = request.uri().path().to_owned();
                let (status, body) = if request.method() == http::Method::POST {
                    revoke(&db.lock().unwrap(), LAPTOP, 150.0).unwrap();
                    let name: serde_json::Value = serde_json::from_slice(request.body()).unwrap();
                    let body = serde_json::json!({"name": name["name"], "key": "sk-hub-minted"});
                    (201, body.to_string())
                } else {
                    let name = path.rsplit('/').next().unwrap().to_owned();
                    let present = removed.lock().unwrap().len() == 1;
                    removed.lock().unwrap().push(name);
                    if present {
                        (204, String::new())
                    } else {
                        (404, serde_json::json!({"error": "no instance"}).to_string())
                    }
                };
                http::Response::builder()
                    .status(status)
                    .body(body.into_bytes())
                    .unwrap()
            }),
        );
    }
    crate::config::daemon::DaemonFile::of(&central.env)
        .write(crate::mimic::config::URL_SETTING, &hub)
        .unwrap();
    let refused = enroll(&db, &central.env, &code, &node_key(), 101.0)
        .await
        .unwrap_err();
    assert!(
        refused.message().contains("unknown or already used"),
        "{}",
        refused.message()
    );
    let removed = removed.lock().unwrap().clone();
    assert_eq!(
        removed.len(),
        2,
        "the leftover check, then the minted instance: {removed:?}"
    );
    assert_eq!(removed[0], removed[1]);
}

#[tokio::test]
async fn a_user_named_instance_of_an_older_node_is_forgotten_never_removed_from_the_hub() {
    let central = Central::new();
    let code = central.code();
    let shared = HubAdmin::of(&central.env)
        .unwrap()
        .add("laptop-01")
        .await
        .unwrap();
    crate::node::enroll::redeem(
        &central.db.lock().unwrap(),
        &code,
        &node_key(),
        "laptop-01",
        101.0,
    )
    .unwrap();
    let revoked = revoke(&central.db.lock().unwrap(), LAPTOP, 200.0).unwrap();
    let calls = central.instance_calls();
    assert_eq!(
        revoke_key(&central.db, &central.env, LAPTOP, &revoked)
            .await
            .unwrap(),
        None
    );
    assert_eq!(central.instance_calls(), calls);
    assert_eq!(central.hub.hub_instances().get("laptop-01"), Some(&shared));
    assert_eq!(
        list(&central.db.lock().unwrap()).unwrap()[0].mimic_instance,
        None
    );
    central.code();
}

#[tokio::test]
async fn a_malformed_mimic_node_url_is_unavailable_and_named() {
    let central = Central::new();
    crate::config::daemon::DaemonFile::of(&central.env)
        .write(NODE_URL_SETTING, "mimic.example.ts.net")
        .unwrap();
    let code = central.code();
    let failed = enroll(&central.db, &central.env, &code, &node_key(), 101.0)
        .await
        .unwrap_err();
    assert!(matches!(failed, Error::Unavailable(_)), "{failed:?}");
    assert!(
        failed.message().contains("mimic.node_url"),
        "{}",
        failed.message()
    );
    assert_eq!(central.instance_calls(), 0);
}
