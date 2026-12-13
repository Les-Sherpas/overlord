//! The central's `/node/v1/enroll` through its real router, served in process: `overlord node join`'s enrollment
//! reaches it as it reaches a central, and a body that is no enroll request of this major is refused. The central's
//! Mimic is a fake hub: the node gets its own hub key, its omp's `models.yml` names that hub alone, and the key stops
//! working once the central revokes the node.

use std::sync::{Arc, Mutex};

use overlord_core::Env;
use overlord_core::http::HttpClient;
use overlord_testkit::fake_anthropic::{API_KEY, FakeAnthropic};
use overlord_testkit::fake_origin;
use yaml_rust2::YamlLoader;

use crate::mimic::config::MimicConfig;
use crate::mimic::gateway::Gateway;
use crate::mimic::node_keys::revoke_key;
use crate::mimic::sync::{Outcome, sync_with};
use crate::node::enroll::issue;
use crate::node::identity::join;
use crate::node::registry::{NodeState, list, revoke};
use crate::node::run::mimic_config;
use crate::tests::api_support::{Fixture, T0};
use crate::tests::in_process::InProcessServer;

const LAPTOP: &str = "laptop-work-fpwffdbk";

/// A central whose Mimic is a fake hub that takes the central's key [`API_KEY`] for instance admin and as a gateway
/// key, and every key it minted while it holds it.
fn central() -> (Fixture, FakeAnthropic) {
    let fixture = Fixture::new();
    let hub = FakeAnthropic::start(&fixture.env);
    hub.serve_hub_instances(API_KEY);
    hub.require_key(API_KEY);
    hub.set_models(&["claude-opus-5-5", "claude-haiku-5-5"], 10);
    crate::config::daemon::DaemonFile::of(&fixture.env)
        .write(crate::mimic::config::URL_SETTING, &hub.url())
        .unwrap();
    crate::mimic::config::write_key(&fixture.env, API_KEY).unwrap();
    (fixture, hub)
}

/// The node's machine: its own state dir, agent dir and `overlordd.json`, on the central's network.
fn node_env(central: &Env, dir: &std::path::Path) -> Env {
    let root = dir.to_str().unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    central
        .clone()
        .with("OVERLORD_STATE_DIR", format!("{root}/state"))
        .with("OVERLORD_AGENT_DIR", format!("{root}/agent"))
        .with("OVERLORD_DAEMON_CONFIG", format!("{root}/overlordd.json"))
}

#[tokio::test]
async fn a_node_joins_through_the_centrals_enroll_route_and_a_bad_request_is_refused() {
    let (fixture, _hub) = central();
    let origin = fake_origin();
    let _server = InProcessServer::serve(
        &fixture.env,
        &origin,
        crate::node::http::router(Arc::new(fixture.deps())),
    );
    let code = issue(&fixture.open_db(), LAPTOP, T0).unwrap();
    let node_dir = tempfile::tempdir().unwrap();
    let node = node_env(&fixture.env, node_dir.path());
    let path = node_dir.path().join("node-identity.json");

    let wrong = join(&node, &path, &origin, "ovl_ne_unknown")
        .await
        .unwrap_err();
    assert!(
        wrong.message().contains("refused the enrollment (403)"),
        "{}",
        wrong.message()
    );
    let identity = join(&node, &path, &origin, &code.code).await.unwrap();
    let nodes = list(&fixture.open_db()).unwrap();
    assert_eq!(nodes[0].id, *identity.node());
    assert_eq!(nodes[0].state, NodeState::Enrolled);

    let client = HttpClient::new(&fixture.env).unwrap();
    let url = format!("{origin}/node/v1/enroll");
    for body in [
        "not json".to_owned(),
        format!(
            r#"{{"v":2,"code":"{}","public_key":"{}"}}"#,
            code.code,
            "A".repeat(43)
        ),
    ] {
        let reply = client
            .raw(
                "POST",
                &url,
                &[("content-type", "application/json")],
                Some(body),
                None,
            )
            .await
            .unwrap();
        assert_eq!(reply.status, 400, "{}", reply.body);
        assert!(reply.body.contains("\"error\""), "{}", reply.body);
    }
}

#[tokio::test]
async fn a_node_s_models_name_the_central_s_mimic_hub_alone_and_its_key_is_refused_after_revocation()
 {
    let (fixture, hub) = central();
    let origin = fake_origin();
    let _server = InProcessServer::serve(
        &fixture.env,
        &origin,
        crate::node::http::router(Arc::new(fixture.deps())),
    );
    let code = issue(&fixture.open_db(), LAPTOP, T0).unwrap();
    let node_dir = tempfile::tempdir().unwrap();
    let node = node_env(&fixture.env, node_dir.path());
    // Whatever this machine's own Mimic setting says, the node's models come from the central's hub.
    crate::config::daemon::DaemonFile::of(&node)
        .write(
            crate::mimic::config::URL_SETTING,
            "https://api.anthropic.com",
        )
        .unwrap();
    std::fs::create_dir_all(node_dir.path().join("agent")).unwrap();
    std::fs::write(
        node_dir.path().join("agent/models.yml"),
        "providers:\n  anthropic:\n    baseUrl: https://api.anthropic.com\n    api: anthropic-messages\n    models: []\n",
    )
    .unwrap();
    let path = node_dir.path().join("node-identity.json");

    let identity = join(&node, &path, &origin, &code.code).await.unwrap();
    let node_key = hub.hub_instances()[&identity.node().0].clone();
    let mimic = mimic_config(&node, &identity).unwrap();
    assert_eq!(
        mimic,
        MimicConfig {
            url: hub.url(),
            key: node_key.clone()
        }
    );
    assert_eq!(sync_with(&node, mimic.clone()).await, Outcome::Written(2));

    let text = std::fs::read_to_string(node_dir.path().join("agent/models.yml")).unwrap();
    let doc = &YamlLoader::load_from_str(&text).unwrap()[0];
    let providers = doc["providers"].as_hash().unwrap();
    assert_eq!(providers.len(), 1, "{text}");
    let mimic_provider = &doc["providers"]["mimic"];
    assert_eq!(mimic_provider["baseUrl"].as_str(), Some(hub.url().as_str()));
    let key_file = node_dir.path().join("state/mimic-key");
    assert_eq!(
        mimic_provider["apiKey"].as_str(),
        Some(format!("!cat {}", crate::shell::quote(key_file.to_str().unwrap())).as_str())
    );
    assert!(
        !text.contains("api.anthropic.com"),
        "no provider URL: {text}"
    );
    let models_call = hub
        .requests()
        .into_iter()
        .rfind(|r| r.path.starts_with("/v1/models"))
        .unwrap();
    assert_eq!(
        models_call.headers.get("authorization"),
        Some(&format!("Bearer {node_key}")),
        "the node calls the hub with its own key"
    );

    let db = Mutex::new(fixture.open_db());
    let revoked = revoke(&db.lock().unwrap(), LAPTOP, T0 + 10.0).unwrap();
    assert_eq!(
        revoke_key(&db, &fixture.env, LAPTOP, &revoked)
            .await
            .unwrap()
            .as_deref(),
        Some(identity.node().0.as_str())
    );
    let refused = Gateway::with(mimic, &node)
        .unwrap()
        .models()
        .await
        .unwrap_err();
    assert_eq!(refused.status(), Some(401), "{refused}");
}

#[tokio::test]
async fn while_the_central_s_mimic_cannot_mint_a_key_the_route_answers_503_and_the_node_stays_unenrolled()
 {
    let (fixture, hub) = central();
    hub.fail_hub_instances(Some(500));
    let origin = fake_origin();
    let _server = InProcessServer::serve(
        &fixture.env,
        &origin,
        crate::node::http::router(Arc::new(fixture.deps())),
    );
    let code = issue(&fixture.open_db(), LAPTOP, T0).unwrap();
    let node_dir = tempfile::tempdir().unwrap();
    let node = node_env(&fixture.env, node_dir.path());
    let path = node_dir.path().join("node-identity.json");
    let refused = join(&node, &path, &origin, &code.code).await.unwrap_err();
    assert!(
        refused.message().contains("(503)") && refused.message().contains("still redeems"),
        "{}",
        refused.message()
    );
    assert!(!path.exists());
    assert_eq!(
        list(&fixture.open_db()).unwrap()[0].state,
        NodeState::Pending
    );

    hub.fail_hub_instances(None);
    join(&node, &path, &origin, &code.code).await.unwrap();
}
