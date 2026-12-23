//! The gateway client: Bearer GETs, `/v1/models` paged, and the words for each way Mimic can fail.

use std::time::Duration;

use crate::mimic::gateway::explain_failure;
use crate::mimic::{Gateway, MimicError};
use overlord_core::Env;
use overlord_testkit::fake_anthropic::{API_KEY, FakeAnthropic, refused_origin};
use tempfile::TempDir;

/// A budget with room for the look at Mimic.
const BUDGET: Duration = Duration::from_secs(5);

/// `fake.mimic_env(dir)` with `mimic.url` pointed at `url`.
fn env_at(fake: &FakeAnthropic, dir: &TempDir, url: &str) -> Env {
    let env = fake.mimic_env(dir.path());
    std::fs::write(
        dir.path().join("overlordd.json"),
        format!(r#"{{"OVERLORD_MIMIC_URL": "{url}"}}"#),
    )
    .unwrap();
    env
}

#[tokio::test]
async fn models_lists_every_page_with_the_bearer_key_and_the_limits_mimic_gives() {
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["auto", "claude-sonnet-5-5", "claude-opus-5-5"], 2);
    fake.set_model_limits("claude-opus-5-5", 1_000_000, 64_000);
    fake.require_key(API_KEY);
    let dir = TempDir::new().unwrap();
    let listed = Gateway::of(&fake.mimic_env(dir.path()))
        .unwrap()
        .models()
        .await
        .unwrap();
    assert_eq!(
        listed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["auto", "claude-sonnet-5-5", "claude-opus-5-5"]
    );
    assert_eq!(
        (listed[2].max_input_tokens, listed[2].max_tokens),
        (Some(1_000_000), Some(64_000))
    );
    assert_eq!(listed[0].max_tokens, None);
    let asked = fake.requests();
    assert_eq!(asked.len(), 2, "two pages");
    assert!(
        asked
            .iter()
            .all(|r| r.headers["authorization"] == format!("Bearer {API_KEY}"))
    );
}

#[tokio::test]
async fn chat_and_embedding_catalogs_select_disjoint_rows_across_pages() {
    use crate::mimic::config::MimicConfig;
    use overlord_core::http::HttpRoute;
    use serde_json::json;

    const MIMIC: &str = "https://mimic.test";
    let env = Env::for_tests();
    env.http_routes().serve(
        MIMIC,
        HttpRoute::from_fn(|request| {
            let page = match request.uri().query() {
                Some("limit=1000") => json!({
                    "data": [{"id":"chat"}, {"id":"vendor/raw:v1", "dimensions":256}],
                    "has_more":true, "last_id":"vendor/raw:v1",
                }),
                Some("limit=1000&after_id=vendor%2Fraw%3Av1") => json!({
                    "data": [{"id":"zero", "dimensions":0}, {"id":"embed-2", "dimensions":512}],
                }),
                query => panic!("unexpected catalog query: {query:?}"),
            };
            http::Response::new(page.to_string().into_bytes())
        }),
    );
    let gateway = Gateway::with(
        MimicConfig {
            url: MIMIC.to_owned(),
            key: API_KEY.to_owned(),
        },
        &env,
    )
    .unwrap();
    let chat = gateway.models().await.unwrap();
    assert_eq!(
        chat.iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        ["chat", "zero"]
    );
    assert_eq!(
        gateway.embedding_models().await.unwrap(),
        ["vendor/raw:v1", "embed-2"]
    );
}

#[tokio::test]
async fn a_refused_key_a_missing_route_and_a_closed_port_each_have_their_words() {
    let fake = FakeAnthropic::start(&Env::for_tests());
    let dir = TempDir::new().unwrap();
    let env = fake.mimic_env(dir.path());
    let gateway = Gateway::of(&env).unwrap();

    fake.require_key("the-right-key-1");
    let refused = gateway.models().await.unwrap_err();
    assert_eq!(refused.status(), Some(401));
    assert_eq!(
        refused.report(),
        format!("Mimic at {} refused its key: set the key again", fake.url())
    );

    let missing = gateway
        .get_json("/status", std::time::Duration::from_secs(2))
        .await
        .unwrap_err();
    assert!(
        matches!(missing, MimicError::Status { status: 401, .. }),
        "{missing:?}"
    );

    let open = FakeAnthropic::start(&Env::for_tests());
    let dir2 = TempDir::new().unwrap();
    let env2 = open.mimic_env(dir2.path());
    let missing = Gateway::of(&env2)
        .unwrap()
        .get_json("/status", std::time::Duration::from_secs(2))
        .await
        .unwrap_err();
    assert_eq!(missing.status(), Some(404));
    assert!(
        missing
            .report()
            .starts_with(&format!("Mimic at {} answered 404", open.url())),
        "{}",
        missing.report()
    );

    let url = refused_origin(&env);
    let down = Gateway::of(&env_at(&fake, &dir, &url))
        .unwrap()
        .models()
        .await
        .unwrap_err();
    assert!(
        down.report()
            .starts_with(&format!("Mimic unreachable at {url}: ")),
        "{}",
        down.report()
    );
}

#[tokio::test]
async fn a_server_that_is_not_mimic_is_unreachable_not_a_catalog() {
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.fail_models(Some(500));
    let dir = TempDir::new().unwrap();
    let said = Gateway::of(&fake.mimic_env(dir.path()))
        .unwrap()
        .models()
        .await
        .unwrap_err();
    assert_eq!(said.status(), Some(500));
    assert!(
        said.report().contains("500 api_error: models unavailable"),
        "{}",
        said.report()
    );
}

#[tokio::test]
async fn a_failed_oneshot_names_mimic_only_when_mimic_does_not_answer() {
    let fake = FakeAnthropic::start(&Env::for_tests());
    let dir = TempDir::new().unwrap();
    let up = fake.mimic_env(dir.path());
    assert_eq!(
        explain_failure(&up, "omp exited 1".to_owned(), BUDGET).await,
        "omp exited 1"
    );
    let url = refused_origin(&up);
    let down = explain_failure(
        &env_at(&fake, &dir, &url),
        "omp exited 1".to_owned(),
        BUDGET,
    )
    .await;
    assert!(
        down.starts_with(&format!("Mimic unreachable at {url}: ")),
        "{down}"
    );
    assert_eq!(
        explain_failure(
            &env_at(&fake, &dir, &url),
            "omp exited 1".to_owned(),
            Duration::ZERO
        )
        .await,
        "omp exited 1",
        "no budget left: omp's own words, no look at Mimic"
    );
    let bare = Env::empty()
        .with("OVERLORD_UNDER_TEST", "1")
        .with("HOME", dir.path().join("none").to_string_lossy());
    assert_eq!(
        explain_failure(&bare, "omp exited 1".to_owned(), BUDGET).await,
        "omp exited 1",
        "not configured: omp's own words"
    );
}
