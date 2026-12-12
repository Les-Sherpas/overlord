//! The watcher's model call to Mimic: the request it sends (URL, key, strict tool) and every way an answer can fail to
//! carry the `ticket_state` call, each named in the failure; plus the real HTTP transport against a loopback Mimic.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::http::{HttpClient, HttpRoute, Reply};
use overlord_core::{Env, Error};
use overlord_testkit::World;
use serde_json::{Value, json};

use crate::rpc::BoxFuture;
use crate::watcher::call::{MAX_TOKENS, STATE_TOOL, Target, Transport, call, target};

const URL: &str = "http://mimic.test:8787";

/// A request the Mimic saw: method, url, headers, body.
type Seen = (String, String, Vec<(String, String)>, Value);

/// A Mimic that answers what the test scripts: a reply, or no reply at all.
struct Scripted {
    answer: Mutex<Option<Result<Reply, Error>>>,
    seen: Mutex<Vec<Seen>>,
}

impl Scripted {
    fn replying(status: u16, body: &str) -> Arc<Scripted> {
        Scripted::with(Ok(Reply {
            status,
            retry_after: None,
            body: body.to_owned(),
        }))
    }

    fn with(answer: Result<Reply, Error>) -> Arc<Scripted> {
        Arc::new(Scripted {
            answer: Mutex::new(Some(answer)),
            seen: Mutex::default(),
        })
    }
}

impl Transport for Scripted {
    fn send<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
        body: Option<String>,
        _timeout: Duration,
    ) -> BoxFuture<'a, Reply> {
        self.seen.lock().unwrap().push((
            method.to_owned(),
            url.to_owned(),
            headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            serde_json::from_str(&body.unwrap()).unwrap(),
        ));
        let answer = self.answer.lock().unwrap().take().unwrap();
        Box::pin(std::future::ready(answer))
    }
}

/// A world whose Mimic is `url` with the key `sk-test`.
fn world(url: &str) -> (World, Env) {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    std::fs::write(
        world.root().join("overlordd.json"),
        json!({"OVERLORD_MIMIC_URL": url}).to_string(),
    )
    .unwrap();
    std::fs::write(world.state_dir().join("mimic-key"), "sk-test\n").unwrap();
    let env = world.env.clone();
    (world, env)
}

fn sonnet() -> Target {
    target("mimic/claude-sonnet-5-5:low").unwrap()
}

async fn ask(env: &Env, http: Arc<dyn Transport>) -> Result<Value, Error> {
    call(
        &sonnet(),
        "the turns",
        &json!({"type": "object"}),
        &http,
        env,
        Duration::from_secs(5),
    )
    .await
}

#[tokio::test]
async fn the_call_posts_the_strict_tool_with_the_key_and_returns_the_tools_input() {
    let (_world, env) = world(URL);
    let http = Scripted::replying(
        200,
        &json!({
            "content": [
                {"type": "thinking", "thinking": "hm"},
                {"type": "tool_use", "name": "other", "input": {"no": 1}},
                {"type": "tool_use", "name": STATE_TOOL, "input": {"summary": "done"}},
            ],
            "stop_reason": "tool_use",
        })
        .to_string(),
    );
    let out = ask(&env, http.clone()).await.unwrap();
    assert_eq!(out, json!({"summary": "done"}));
    let seen = http.seen.lock().unwrap();
    let (method, url, headers, body) = &seen[0];
    assert_eq!(
        (method.as_str(), url.as_str()),
        ("POST", "http://mimic.test:8787/v1/messages")
    );
    assert!(
        headers.contains(&("authorization".to_owned(), "Bearer sk-test".to_owned())),
        "{headers:?}"
    );
    assert!(headers.iter().any(|(k, _)| k == "anthropic-version"));
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["tools"][0]["strict"], true);
    assert_eq!(body["output_config"]["effort"], "low");
}

#[tokio::test]
async fn a_mimic_that_is_not_set_up_fails_the_call_before_any_request() {
    let world = World::new();
    let http = Scripted::replying(200, "{}");
    let err = ask(&world.env, http.clone()).await.unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.message().starts_with("Mimic is not set up"), "{err}");
    assert!(http.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_request_that_got_no_reply_names_the_mimic_it_could_not_reach() {
    let (_world, env) = world(URL);
    let http = Scripted::with(Err(Error::refused_with("connection reset", 2)));
    let err = ask(&env, http).await.unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert_eq!(
        err.message(),
        "Mimic unreachable at http://mimic.test:8787: connection reset"
    );
}

#[tokio::test]
async fn an_answer_that_is_an_error_or_no_message_fails_with_what_mimic_said() {
    let (_world, env) = world(URL);
    let err = ask(
        &env,
        Scripted::replying(
            529,
            &json!({"error": {"type": "overloaded_error", "message": "Overloaded"}}).to_string(),
        ),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.message(),
        "Mimic at http://mimic.test:8787 answered 529 overloaded_error: Overloaded"
    );
    let err = ask(&env, Scripted::replying(401, "{}")).await.unwrap_err();
    assert_eq!(
        err.message(),
        "Mimic at http://mimic.test:8787 refused its key: set the key again"
    );
    let err = ask(&env, Scripted::replying(200, "<html>"))
        .await
        .unwrap_err();
    assert!(
        err.message()
            .starts_with("Mimic at http://mimic.test:8787 answered a body that is not JSON: "),
        "{err}"
    );
    let err = ask(&env, Scripted::replying(200, "[1]")).await.unwrap_err();
    assert_eq!(
        err.message(),
        "Mimic at http://mimic.test:8787 answered no message"
    );
}

#[tokio::test]
async fn an_answer_without_the_tool_call_names_its_stop_reason() {
    let (_world, env) = world(URL);
    let cases = [
        (
            json!({"content": [], "stop_reason": "max_tokens"}),
            format!(
                "Mimic's model ran out of tokens (max_tokens {MAX_TOKENS}) before calling ticket_state"
            ),
        ),
        (
            json!({"content": [], "stop_reason": "refusal"}),
            "Mimic's model refused to answer (stop_reason refusal)".to_owned(),
        ),
        (
            json!({"content": [{"type": "text", "text": "done"}], "stop_reason": "end_turn"}),
            "Mimic's model answered without calling ticket_state (stop_reason end_turn)".to_owned(),
        ),
        (
            json!({"content": [{"type": "tool_use", "name": STATE_TOOL}]}),
            "Mimic's model answered without calling ticket_state (stop_reason none)".to_owned(),
        ),
    ];
    for (answer, said) in cases {
        let err = ask(&env, Scripted::replying(200, &answer.to_string()))
            .await
            .unwrap_err();
        assert_eq!(err.message(), said);
        assert_eq!(err.exit_code(), 2);
    }
}

#[tokio::test]
async fn the_http_transport_reaches_a_loopback_mimic_and_names_one_that_is_down() {
    let origin = overlord_testkit::fake_origin();
    let (_world, env) = world(&origin);
    env.http_routes().serve(
        &origin,
        HttpRoute::from_fn(|request| {
            if request.headers()["authorization"] != "Bearer sk-test" {
                return overlord_testkit::json_reply(401, &[], b"{}".to_vec());
            }
            let answer = json!({
                "content": [{"type": "tool_use", "name": "ticket_state", "input": {"progress": 0.5}}],
                "stop_reason": "tool_use",
            });
            overlord_testkit::json_reply(200, &[], answer.to_string().into_bytes())
        }),
    );
    let http: Arc<dyn Transport> = Arc::new(HttpClient::new(&env).unwrap());
    assert_eq!(
        ask(&env, Arc::clone(&http)).await.unwrap(),
        json!({"progress": 0.5})
    );

    let closed = overlord_testkit::fake_origin();
    env.http_routes().serve(&closed, HttpRoute::Refused);
    let (_down_world, down_env) = world(&closed);
    let err = ask(&down_env, http).await.unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(
        err.message()
            .starts_with(&format!("Mimic unreachable at {closed}: ")),
        "{err}"
    );
}
