//! When `models.yml` is written: at the first round, after `mimic.url` or the key changes, once a TTL has passed, never for
//! nothing; a Mimic that cannot be asked keeps the last file.

use crate::daemon::boot::Pass as _;
use crate::mimic::models_yml;
use crate::mimic::sync::{MimicPass, Outcome, SYNC_EVERY, sync};
use overlord_core::Env;
use overlord_testkit::fake_anthropic::{FakeAnthropic, refused_origin};
use tempfile::TempDir;

use crate::tests::api_support::{Fixture, T0};

fn listed(env: &overlord_core::Env) -> Vec<String> {
    models_yml::read_listed(env)
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.id)
        .collect()
}

#[tokio::test]
async fn sync_writes_what_mimic_lists_and_keeps_the_last_file_when_it_cannot() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["auto", "claude-sonnet-5-5"], 10);
    let env = fake.mimic_env(dir.path());
    assert_eq!(sync(&env).await, Outcome::Written(2));
    assert_eq!(sync(&env).await, Outcome::Unchanged(2));
    fake.fail_models(Some(503));
    assert!(matches!(sync(&env).await, Outcome::Kept(why) if why.contains("503")));
    assert_eq!(listed(&env), ["auto", "claude-sonnet-5-5"]);
    fake.serve_no_account();
    assert!(
        matches!(sync(&env).await, Outcome::Kept(why) if why.ends_with("has no Claude account connected: connect one in Settings › Models (or `overlord-stack mimic-login` on a server's compose stack)"))
    );
    fake.fail_models(None);
    fake.set_models(&[], 10);
    assert!(matches!(sync(&env).await, Outcome::Kept(why) if why.contains("lists no model")));
    assert_eq!(listed(&env), ["auto", "claude-sonnet-5-5"]);
}

#[tokio::test]
async fn delayed_catalogs_do_not_overwrite_new_mimic_settings() {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::{Json, Router, http::HeaderMap, routing::get};
    use serde_json::json;
    use tokio::sync::Notify;

    use crate::api::setup::connect_mimic;
    use crate::tests::in_process::InProcessServer;

    for change_url in [false, true] {
        let root = TempDir::new().unwrap();
        let other = FakeAnthropic::start(&Env::for_tests());
        other.set_models(&["current"], 10);
        let env = other.mimic_env(root.path());
        let old_url = overlord_testkit::fake_origin();
        let accepted = Arc::new(Notify::new());
        let give_reply = Arc::new(Notify::new());
        let gated = {
            let accepted = Arc::clone(&accepted);
            let give_reply = Arc::clone(&give_reply);
            move |headers: HeaderMap| {
                let accepted = Arc::clone(&accepted);
                let give_reply = Arc::clone(&give_reply);
                async move {
                    let current = headers
                        .get("authorization")
                        .is_some_and(|h| h == "Bearer new-test-key");
                    let id = if current {
                        "current"
                    } else {
                        accepted.notify_one();
                        give_reply.notified().await;
                        "old"
                    };
                    Json(json!({ "data": [{"id": id, "display_name": id}], "has_more": false }))
                }
            }
        };
        let _old = InProcessServer::serve(
            &env,
            &old_url,
            Router::new().route("/v1/models", get(gated)),
        );
        std::fs::write(
            root.path().join("overlordd.json"),
            json!({"OVERLORD_MIMIC_URL": old_url}).to_string(),
        )
        .unwrap();

        let old_env = env.clone();
        let pending = tokio::spawn(async move { sync(&old_env).await });
        tokio::time::timeout(Duration::from_secs(2), accepted.notified())
            .await
            .expect("old catalog request");
        let (new_url, new_key) = if change_url {
            (other.url(), overlord_testkit::fake_anthropic::API_KEY)
        } else {
            (old_url, "new-test-key")
        };
        connect_mimic(&env, &new_url, new_key).await.unwrap();
        give_reply.notify_one();

        assert!(
            matches!(pending.await.unwrap(), Outcome::Kept(why) if why.contains("configuration changed"))
        );
        assert_eq!(listed(&env), ["current"]);
        assert!(
            std::fs::read_to_string(models_yml::file(&env))
                .unwrap()
                .contains(&new_url)
        );
    }
}

#[tokio::test]
async fn an_unreachable_mimic_keeps_the_last_file_and_says_so() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["a"], 10);
    let env = fake.mimic_env(dir.path());
    assert_eq!(sync(&env).await, Outcome::Written(1));
    let url = refused_origin(&env);
    std::fs::write(
        dir.path().join("overlordd.json"),
        format!(r#"{{"OVERLORD_MIMIC_URL": "{url}"}}"#),
    )
    .unwrap();
    assert!(
        matches!(sync(&env).await, Outcome::Kept(why) if why.starts_with(&format!("Mimic unreachable at {url}")))
    );
    assert_eq!(listed(&env), ["a"]);
}

#[tokio::test]
async fn the_pass_writes_at_its_first_round_and_again_when_the_url_or_key_changes_or_the_ttl_passes()
 {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["a"], 10);
    let f = Fixture::new();
    let env = fake.mimic_env(dir.path());
    let mut swarm = f.swarm(T0);
    swarm.env = env.clone();
    let mut pass = MimicPass::default();
    pass.run(&swarm).await.unwrap();
    assert_eq!(listed(&env), ["a"]);
    fake.set_models(&["a", "b"], 10);
    pass.run(&swarm).await.unwrap();
    assert_eq!(
        listed(&env),
        ["a"],
        "same URL and key, inside the TTL: not asked"
    );
    let mut later = f.swarm(T0 + SYNC_EVERY.as_secs_f64() + 1.0);
    later.env = env.clone();
    pass.run(&later).await.unwrap();
    assert_eq!(listed(&env), ["a", "b"], "a TTL later");
    let other = FakeAnthropic::start(&env);
    other.set_models(&["c"], 10);
    std::fs::write(
        dir.path().join("overlordd.json"),
        format!(r#"{{"OVERLORD_MIMIC_URL": "{}"}}"#, other.url()),
    )
    .unwrap();
    pass.run(&later).await.unwrap();
    assert_eq!(listed(&env), ["c"], "another address");
    assert!(
        std::fs::read_to_string(models_yml::file(&env))
            .unwrap()
            .contains(&other.url())
    );
}

#[tokio::test]
async fn a_broken_configuration_leaves_the_file_and_the_pass_writes_once_it_is_mended() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["a"], 10);
    let f = Fixture::new();
    let env = fake.mimic_env(dir.path());
    let key = dir.path().join("state/mimic-key");
    let good = std::fs::read_to_string(&key).unwrap();
    std::fs::write(&key, "two words\n").unwrap();
    assert!(
        matches!(sync(&env).await, Outcome::Kept(why) if why.contains("does not hold a Mimic key"))
    );
    let mut swarm = f.swarm(T0);
    swarm.env = env.clone();
    let mut pass = MimicPass::default();
    pass.run(&swarm).await.unwrap();
    pass.run(&swarm).await.unwrap();
    assert!(
        !models_yml::file(&env).exists(),
        "nothing written from a broken key"
    );
    std::fs::write(&key, good).unwrap();
    pass.run(&swarm).await.unwrap();
    assert_eq!(listed(&env), ["a"]);
}
