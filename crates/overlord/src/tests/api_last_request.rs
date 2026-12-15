//! `GET /sessions/{id}/last-request`: the request Mimic logged last for a session's omp conversation, asked by the
//! conversation id the session's agent reports, against the fake session host and the fake Mimic.

use crate::tests::api_support;

use api_support::{Fixture, KEY, T0, app, get, running};
use axum::http::StatusCode;
use overlord_testkit::fake_anthropic::{CONTROL_TOKEN, FakeAnthropic};
use serde_json::{Value, json};

use crate::store::sessions::{NewSession, add_worker};

const WORKER: &str = "Cid";
const CONVERSATION: &str = "01a2703b-0000-7000-8000-00000000c1d0";

/// The fixture with `WORKER` running on `file`, its agent answering `get_state` with [`CONVERSATION`].
fn world(file: &str) -> Fixture {
    let f = Fixture::new();
    add_worker(
        &f.open_db(),
        KEY,
        NewSession {
            name: WORKER,
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let mut s = f.rpc.0.lock().unwrap();
    s.children.insert(WORKER.to_owned(), Some(running(file)));
    s.commands.insert(
        "get_state".to_owned(),
        json!({ "sessionId": CONVERSATION, "model": { "provider": "mimic", "id": "auto" } }),
    );
    drop(s);
    f
}

fn get_states(f: &Fixture) -> usize {
    f.rpc
        .calls()
        .into_iter()
        .filter(|c| c[0] == "command" && c[2]["type"] == "get_state")
        .count()
}

#[tokio::test]
async fn the_last_request_is_mimics_for_the_agents_conversation_and_get_state_is_asked_once_per_session_file()
 {
    let f = world("/s/cid-1.jsonl");
    let fake = FakeAnthropic::start(&overlord_core::Env::for_tests());
    fake.set_requests(Some(json!({ "requests": [{
        "seq": 9,
        "at": "2026-12-13T16:40:00.000Z",
        "sessionId": CONVERSATION,
        "callerModel": "auto",
        "targetModel": "claude-opus-5-5",
        "targetEffort": "high",
        "provider": "Anthropic",
        "status": 200,
        "autoRoute": { "cohort": "routed", "arm": "opus-high", "model": "claude-opus-5-5" }
    }] })));
    let dir = tempfile::tempdir().unwrap();
    let mut deps = f.deps_at(T0 + 1.0);
    deps.env = fake.mimic_env(dir.path());
    let api = app(deps);
    let path = format!("/api/sessions/{WORKER}/last-request?project={KEY}");
    let first = get(&api, &path).await;
    assert_eq!(
        first.json(),
        json!({ "request": {
            "at": "2026-12-13T16:40:00.000Z",
            "callerModel": "auto",
            "targetModel": "claude-opus-5-5",
            "targetEffort": "high",
            "provider": "Anthropic",
            "cohort": "routed"
        } })
    );
    let asked: Vec<(String, String)> = fake
        .requests()
        .into_iter()
        .map(|r| (r.path, r.headers["authorization"].clone()))
        .collect();
    assert_eq!(
        asked,
        [(
            format!("/requests?session={CONVERSATION}&limit=1"),
            format!("Bearer {CONTROL_TOKEN}")
        )]
    );
    // A fallback provider, with no effort and no router decision, passes through as Mimic logged it.
    fake.set_requests(Some(json!({ "requests": [{
        "at": "2026-12-13T16:41:00.000Z",
        "callerModel": "auto",
        "targetModel": "deepseek/deepseek-v4.1-flash",
        "targetEffort": null,
        "provider": "OpenRouter"
    }] })));
    let fallback = get(&api, &path).await.json();
    assert_eq!(
        (
            &fallback["request"]["provider"],
            &fallback["request"]["targetEffort"],
            &fallback["request"]["cohort"]
        ),
        (&json!("OpenRouter"), &Value::Null, &Value::Null)
    );
    assert_eq!(
        get_states(&f),
        1,
        "the same session file reuses its conversation id"
    );
    // A new conversation (another session file) is asked again.
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert(WORKER.to_owned(), Some(running("/s/cid-2.jsonl")));
    fake.set_requests(Some(json!({ "requests": [] })));
    assert_eq!(get(&api, &path).await.json(), json!({ "request": null }));
    assert_eq!(get_states(&f), 2);
    // A child that stopped drops its conversation: the same session file run again is asked again.
    let mut stopped = running("/s/cid-2.jsonl");
    stopped.running = false;
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert(WORKER.to_owned(), Some(stopped));
    assert_eq!(get(&api, &path).await.status, StatusCode::CONFLICT);
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert(WORKER.to_owned(), Some(running("/s/cid-2.jsonl")));
    assert_eq!(get(&api, &path).await.json(), json!({ "request": null }));
    assert_eq!(get_states(&f), 3);
}

#[tokio::test]
async fn no_mimic_or_a_mimic_without_requests_answers_no_request_and_a_stopped_session_is_refused()
{
    let f = world("/s/cid.jsonl");
    let path = format!("/api/sessions/{WORKER}/last-request?project={KEY}");
    // The fixture's environment sets no mimic.url and has no control.json.
    let unset = get(&app(f.deps_at(T0 + 1.0)), &path).await;
    assert_eq!(
        (unset.status, unset.json()),
        (StatusCode::OK, json!({ "request": null }))
    );
    // A Mimic that serves no /requests (a gateway before 1.7.0 answers 404).
    let fake = FakeAnthropic::start(&overlord_core::Env::for_tests());
    let dir = tempfile::tempdir().unwrap();
    let mut deps = f.deps_at(T0 + 1.0);
    deps.env = fake.mimic_env(dir.path());
    assert_eq!(
        get(&app(deps), &path).await.json(),
        json!({ "request": null })
    );
    // An answer that is not Mimic's /requests is a failure, said as one.
    fake.set_requests(Some(json!({ "entries": [] })));
    let mut deps = f.deps_at(T0 + 1.0);
    deps.env = fake.mimic_env(dir.path());
    let bad = get(&app(deps), &path).await;
    assert_eq!(bad.status, StatusCode::CONFLICT);
    assert!(
        bad.text.contains("its /requests answer does not fit"),
        "{}",
        bad.text
    );
    // A session whose child does not run has no conversation to ask about.
    let mut stopped = running("/s/cid.jsonl");
    stopped.running = false;
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert(WORKER.to_owned(), Some(stopped));
    let refused = get(&app(f.deps_at(T0 + 1.0)), &path).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(refused.text.contains("is not running"), "{}", refused.text);
}
