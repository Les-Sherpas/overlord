//! The fake Mimic's own contract: the control routes, the key check, and the `Env` helper the Mimic tests build on.

use std::os::unix::fs::PermissionsExt as _;

use overlord_core::Env;
use overlord_core::http::HttpClient;
use overlord_testkit::fake_anthropic::{API_KEY, FakeAnthropic};
use serde_json::json;

const T: Option<std::time::Duration> = Some(std::time::Duration::from_secs(5));

async fn get(env: &Env, fake: &FakeAnthropic, path: &str, auth: Option<&str>) -> (u16, String) {
    let http = HttpClient::new(env).unwrap();
    let url = format!("{}{path}", fake.url());
    let header = auth.map(|a| format!("Bearer {a}"));
    let headers: Vec<(&str, &str)> = header
        .iter()
        .map(|h| ("authorization", h.as_str()))
        .collect();
    let reply = http.send("GET", &url, &headers, None, T).await.unwrap();
    (reply.status, reply.body)
}

#[tokio::test]
async fn status_and_requests_are_served_when_set_and_404_when_not() {
    let env = Env::for_tests();
    let fake = FakeAnthropic::start(&env);
    assert_eq!(get(&env, &fake, "/status", None).await.0, 404);
    fake.set_status(Some(json!({"proxyRunning": true})));
    fake.set_requests(Some(json!({"requests": []})));
    let (status, body) = get(&env, &fake, "/status", None).await;
    assert_eq!((status, body.as_str()), (200, r#"{"proxyRunning":true}"#));
    assert_eq!(get(&env, &fake, "/requests?limit=200", None).await.0, 200);
    fake.set_status(None);
    assert_eq!(get(&env, &fake, "/status", None).await.0, 404);
}

#[tokio::test]
async fn a_required_key_is_refused_with_401_when_missing_or_wrong() {
    let env = Env::for_tests();
    let fake = FakeAnthropic::start(&env);
    fake.require_key(API_KEY);
    assert_eq!(get(&env, &fake, "/v1/models", None).await.0, 401);
    assert_eq!(get(&env, &fake, "/v1/models", Some("nope")).await.0, 401);
    assert_eq!(get(&env, &fake, "/v1/models", Some(API_KEY)).await.0, 200);
}

#[tokio::test]
async fn mimic_env_points_a_test_overlordd_at_the_fake_with_a_private_key_file() {
    let fake = FakeAnthropic::start(&Env::for_tests());
    let dir = tempfile::tempdir().unwrap();
    let env = fake.mimic_env(dir.path());
    let key = dir.path().join("state/mimic-key");
    assert_eq!(std::fs::read_to_string(&key).unwrap().trim(), API_KEY);
    assert_eq!(
        std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("overlordd.json")).unwrap())
            .unwrap();
    assert_eq!(written["OVERLORD_MIMIC_URL"], fake.url());
    assert_eq!(
        env.get("OVERLORD_AGENT_DIR"),
        Some(dir.path().join("agent").to_str().unwrap())
    );
    assert_eq!(
        env.get("OVERLORD_STATE_DIR"),
        Some(dir.path().join("state").to_str().unwrap())
    );
}

async fn post(
    env: &Env,
    fake: &FakeAnthropic,
    body: serde_json::Value,
) -> Result<overlord_core::http::Reply, String> {
    HttpClient::new(env)
        .unwrap()
        .send(
            "POST",
            &format!("{}/v1/messages", fake.url()),
            &[("content-type", "application/json")],
            Some(body.to_string()),
            Some(std::time::Duration::from_millis(200)),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tokio::test]
async fn scripted_messages_come_back_as_json_or_sse_errors_with_their_headers_and_are_recorded() {
    use overlord_testkit::fake_anthropic::{Reply, message, text};
    let env = Env::for_tests();
    let fake = FakeAnthropic::start(&env);
    fake.push(text("hello"));
    fake.push(Reply::Error {
        status: 429,
        kind: "rate_limit_error".to_owned(),
        message: "slow down".to_owned(),
        retry_after: Some("7".to_owned()),
    });
    fake.push(Reply::SseError {
        kind: "overloaded_error".to_owned(),
        message: "busy".to_owned(),
    });
    fake.push(Reply::SseError {
        kind: "overloaded_error".to_owned(),
        message: "busy".to_owned(),
    });

    let said = post(&env, &fake, json!({"model": "m"})).await.unwrap();
    assert_eq!(said.status, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&said.body).unwrap()["content"][0]["text"],
        "hello"
    );

    let limited = post(&env, &fake, json!({"model": "m"})).await.unwrap();
    assert_eq!(
        (limited.status, limited.retry_after.as_deref()),
        (429, Some("7"))
    );
    assert!(
        limited.body.contains("rate_limit_error"),
        "{}",
        limited.body
    );

    let streamed = post(&env, &fake, json!({"stream": true})).await.unwrap();
    assert!(
        streamed.body.starts_with("event: message_start") && streamed.body.contains("event: error"),
        "{}",
        streamed.body
    );
    let plain = post(&env, &fake, json!({})).await.unwrap();
    assert_eq!(plain.status, 500);

    let default = post(&env, &fake, json!({"stream": true})).await.unwrap();
    assert!(
        default.body.contains("event: message_stop"),
        "{}",
        default.body
    );
    fake.set_fallback(message(
        &[json!({"type": "text", "text": "from the fallback"})],
        "end_turn",
    ));
    let fallback = post(&env, &fake, json!({})).await.unwrap();
    assert!(
        fallback.body.contains("from the fallback"),
        "{}",
        fallback.body
    );
    fake.push(Reply::Cut(
        json!({"content": [{"type": "text", "text": "cut me"}]}),
    ));
    let cut = post(&env, &fake, json!({"stream": true})).await.unwrap();
    assert!(
        cut.body.contains("event: content_block_delta") && !cut.body.contains("message_stop"),
        "{}",
        cut.body
    );
    assert_eq!(fake.messages().len(), 7);
    assert_eq!(fake.messages()[0].body, json!({"model": "m"}));
}

#[tokio::test]
async fn a_stalled_message_never_answers_so_only_the_clients_timeout_ends_it() {
    let env = Env::for_tests();
    let fake = FakeAnthropic::start(&env);
    fake.push(overlord_testkit::fake_anthropic::Reply::Stall);
    let failed = post(&env, &fake, json!({})).await.unwrap_err();
    assert!(failed.contains("operation timed out"), "{failed}");
}
