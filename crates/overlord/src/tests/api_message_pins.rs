#![allow(clippy::unwrap_used)]

//! `/api/message-pins`: a pin persists and lists newest first, pinning a message twice keeps one pin, unpinning
//! removes it once, and a workspace that does not exist is refused.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::api_support::{As, Fixture, KEY, T0, app, send};

fn path(route: &str) -> String {
    format!(
        "/api/message-pins{route}?project={}",
        KEY.replace('/', "%2F")
    )
}

fn body(entry_key: &str, text: &str) -> String {
    json!({ "session": "work", "entry_key": entry_key, "author": "user", "said_ts": 1_000.0, "text": text })
        .to_string()
}

#[tokio::test]
async fn a_pin_persists_and_lists_newest_first() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let first = send(
        &api,
        Method::POST,
        &path(""),
        &As::Bearer,
        Some(&body("k1", "one")),
    )
    .await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.json()["text"], "one");
    assert_eq!(first.json()["lens_id"], Value::Null);
    let second = json!({ "session": "work", "entry_key": "k2", "author": "work", "text": "two", "lens_id": "v1" });
    let api = app(f.deps_at(T0 + 5.0));
    send(
        &api,
        Method::POST,
        &path(""),
        &As::Bearer,
        Some(&second.to_string()),
    )
    .await;

    let list = send(&api, Method::GET, &path(""), &As::Bearer, None)
        .await
        .json();
    let keys: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["entry_key"].clone())
        .collect();
    assert_eq!(keys, [json!("k2"), json!("k1")]);
    assert_eq!(list[0]["lens_id"], "v1");
    assert_eq!(list[0]["said_ts"], Value::Null);
    assert_eq!(list[1]["said_ts"], 1_000.0);
}

#[tokio::test]
async fn pinning_the_same_message_twice_returns_one_pin() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let a = send(
        &api,
        Method::POST,
        &path(""),
        &As::Bearer,
        Some(&body("k1", "one")),
    )
    .await
    .json();
    let b = send(
        &api,
        Method::POST,
        &path(""),
        &As::Bearer,
        Some(&body("k1", "changed")),
    )
    .await
    .json();
    assert_eq!(a, b);
    let list = send(&api, Method::GET, &path(""), &As::Bearer, None)
        .await
        .json();
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn unpinning_removes_the_pin_and_a_second_unpin_says_nothing_was_there() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let pin = send(
        &api,
        Method::POST,
        &path(""),
        &As::Bearer,
        Some(&body("k1", "one")),
    )
    .await
    .json();
    let unpin = path(&format!("/{}/unpin", pin["id"].as_str().unwrap()));
    let first = send(&api, Method::POST, &unpin, &As::Bearer, None).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.json(), json!({ "removed": true }));
    let second = send(&api, Method::POST, &unpin, &As::Bearer, None).await;
    assert_eq!(second.json(), json!({ "removed": false }));
    let list = send(&api, Method::GET, &path(""), &As::Bearer, None)
        .await
        .json();
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn an_unknown_workspace_is_refused() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let other = "/api/message-pins?project=nowhere%2Fnone";
    let list = send(&api, Method::GET, other, &As::Bearer, None).await;
    assert_eq!(list.status, StatusCode::CONFLICT);
    let pin = send(
        &api,
        Method::POST,
        other,
        &As::Bearer,
        Some(&body("k1", "one")),
    )
    .await;
    assert_eq!(pin.status, StatusCode::CONFLICT);
}
