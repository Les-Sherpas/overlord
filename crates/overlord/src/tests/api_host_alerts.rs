#![allow(clippy::unwrap_used)]

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, audit_rows, get, send, sign_in};
use crate::store::tokens::mint_session_token;

fn put_body(what: &str) -> String {
    json!({ "what": what, "why": "memory at 82%", "ttl_seconds": 120 }).to_string()
}

fn snapshot_path() -> String {
    format!("/api/snapshot?project={}", KEY.replace('/', "%2F"))
}

#[tokio::test]
async fn a_bearer_caller_raises_renews_and_clears_an_alert() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let raised = send(
        &api,
        Method::PUT,
        "/api/host-alerts/memory-pressure",
        &As::Bearer,
        Some(&put_body("builds paused")),
    )
    .await;
    assert_eq!(raised.status, StatusCode::OK);
    let body = raised.json();
    assert_eq!(body["key"], "memory-pressure");
    assert_eq!(body["what"], "builds paused");
    assert_eq!(
        body["id"],
        format!("host:memory-pressure:{T0:.3}"),
        "the id is the key and the episode's epoch seconds"
    );
    assert!(body["expires"].is_string());

    let snap = get(&api, &snapshot_path()).await.json();
    assert_eq!(snap["host_alerts"].as_array().unwrap().len(), 1);
    assert_eq!(snap["host_alerts"][0]["id"], body["id"]);

    let cleared = send(
        &api,
        Method::DELETE,
        "/api/host-alerts/memory-pressure",
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(cleared.status, StatusCode::OK);
    assert_eq!(
        cleared.json(),
        json!({ "key": "memory-pressure", "cleared": true })
    );
    let again = send(
        &api,
        Method::DELETE,
        "/api/host-alerts/memory-pressure",
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(
        again.json(),
        json!({ "key": "memory-pressure", "cleared": false }),
        "clearing twice is not an error"
    );
    let snap = get(&api, &snapshot_path()).await.json();
    assert_eq!(snap["host_alerts"], json!([]));
}

#[tokio::test]
async fn a_renewal_keeps_the_episode_id() {
    let f = Fixture::new();
    let first = send(
        &app(f.deps_at(T0)),
        Method::PUT,
        "/api/host-alerts/k",
        &As::Bearer,
        Some(&put_body("w")),
    )
    .await
    .json();
    let renewed = send(
        &app(f.deps_at(T0 + 30.0)),
        Method::PUT,
        "/api/host-alerts/k",
        &As::Bearer,
        Some(&put_body("w")),
    )
    .await
    .json();
    assert_eq!(first["id"], renewed["id"]);
    assert_ne!(first["expires"], renewed["expires"]);
}

#[tokio::test]
async fn bad_input_is_a_400_and_nobody_is_a_401() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    for (path, body) in [
        ("/api/host-alerts/has%20space", Some(put_body("w"))),
        (
            "/api/host-alerts/ok",
            Some(json!({ "what": "" }).to_string()),
        ),
        (
            "/api/host-alerts/ok",
            Some(json!({ "what": "x".repeat(201) }).to_string()),
        ),
        (
            "/api/host-alerts/ok",
            Some(json!({ "what": "w", "why": "x".repeat(1001) }).to_string()),
        ),
        (
            "/api/host-alerts/ok",
            Some(json!({ "what": "w", "ttl_seconds": 0 }).to_string()),
        ),
        (
            "/api/host-alerts/ok",
            Some(json!({ "what": "w", "ttl_seconds": 86401 }).to_string()),
        ),
        ("/api/host-alerts/ok", Some("{}".to_owned())),
    ] {
        let r = send(&api, Method::PUT, path, &As::Bearer, body.as_deref()).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{path}");
    }
    let r = send(
        &api,
        Method::DELETE,
        "/api/host-alerts/has%20space",
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = send(
        &api,
        Method::PUT,
        "/api/host-alerts/ok",
        &As::Nobody,
        Some(&put_body("w")),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_lapsed_alert_leaves_the_snapshot_and_a_new_raise_is_a_new_episode() {
    let f = Fixture::new();
    let early = app(f.deps_at(T0));
    let first = send(
        &early,
        Method::PUT,
        "/api/host-alerts/k",
        &As::Bearer,
        Some(&put_body("w")),
    )
    .await
    .json();
    let late = app(f.deps_at(T0 + 121.0));
    let snap = get(&late, &snapshot_path()).await.json();
    assert_eq!(snap["host_alerts"], json!([]));
    let second = send(
        &late,
        Method::PUT,
        "/api/host-alerts/k",
        &As::Bearer,
        Some(&put_body("w")),
    )
    .await
    .json();
    assert_ne!(first["id"], second["id"]);
}

#[tokio::test]
async fn the_audit_names_the_verb_and_the_key_and_never_the_text() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    send(
        &api,
        Method::PUT,
        "/api/host-alerts/memory-pressure",
        &As::Bearer,
        Some(&put_body("builds paused")),
    )
    .await;
    send(
        &api,
        Method::DELETE,
        "/api/host-alerts/memory-pressure",
        &As::Bearer,
        None,
    )
    .await;
    let rows = audit_rows(&f.open_db());
    let (subject, verb, target, outcome, detail) = rows[1].clone();
    assert_eq!(
        (subject.as_deref(), verb.as_str(), outcome.as_str()),
        (Some("api"), "host_alert.set", "ok")
    );
    assert_eq!(target.as_deref(), Some("memory-pressure"));
    assert!(
        detail.is_none_or(|d| !d.contains("builds paused")),
        "the caller's words are not the audit's to keep"
    );
    let (_, verb, target, outcome, _) = rows[0].clone();
    assert_eq!(
        (verb.as_str(), target.as_deref(), outcome.as_str()),
        ("host_alert.clear", Some("memory-pressure"), "ok")
    );
}

#[tokio::test]
async fn a_web_session_needs_its_csrf_header() {
    let f = Fixture::new();
    let mut deps = f.deps_at(T0);
    deps.web = Some(Fixture::web(true));
    let session = sign_in(&f.open_db(), T0);
    let api = app(deps);
    let mut bare = session.clone();
    bare.csrf = String::new();
    let refused = send(
        &api,
        Method::PUT,
        "/api/host-alerts/k",
        &As::Session(bare),
        Some(&put_body("w")),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let allowed = send(
        &api,
        Method::PUT,
        "/api/host-alerts/k",
        &As::Session(session),
        Some(&put_body("w")),
    )
    .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text);
}

#[tokio::test]
async fn a_childs_token_is_refused() {
    let f = Fixture::new();
    let mut deps = f.deps_at(T0);
    deps.token = "full-t0k".into();
    let api = app(deps);
    let token = mint_session_token(&f.open_db(), KEY, "Ann", 1.0).unwrap();
    let child = As::Header(format!("Bearer {token}"));
    let put = send(
        &api,
        Method::PUT,
        &format!("/api/host-alerts/k?project={}", KEY.replace('/', "%2F")),
        &child,
        Some(&put_body("w")),
    )
    .await;
    assert_eq!(put.status, StatusCode::FORBIDDEN);
    let delete = send(
        &api,
        Method::DELETE,
        &format!("/api/host-alerts/k?project={}", KEY.replace('/', "%2F")),
        &child,
        None,
    )
    .await;
    assert_eq!(delete.status, StatusCode::FORBIDDEN);
}
