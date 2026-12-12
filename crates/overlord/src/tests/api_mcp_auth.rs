//! `/api/mcp-auth/*` where omp is not needed: a login to a server `mcp.json` does not list as an HTTP one is 404, one to a
//! server with an Authorization of its own is 409, Overlord serves no redirect, and the other routes need a caller.

use crate::tests::api_support;

use api_support::{As, Fixture, app, get, post, send};
use axum::http::{Method, StatusCode};
use serde_json::json;

const API_PORT: &str = "17999";

#[tokio::test]
async fn a_login_to_no_login_server_is_refused_and_the_other_routes_need_a_caller() {
    let mut f = Fixture::new();
    let agent = f.world.root().join("agent");
    f.env = f
        .env
        .clone()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy())
        .with("OVERLORD_API_PORT", API_PORT);
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": {
            "docs": {"type": "http", "url": "http://127.0.0.1:1/mcp"},
            "local": {"command": "true"},
            "mine": {"type": "http", "url": "http://127.0.0.1:1/mine", "headers": {"Authorization": "Bearer mine"}},
        }})
        .to_string(),
    )
    .unwrap();
    let app = app(f.deps());
    let missing = post(&app, "/api/mcp-auth/login", &json!({"server": "nope"})).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(missing.error().contains("nope"), "{}", missing.text);
    // A stdio server is no HTTP server to log in to.
    let local = post(&app, "/api/mcp-auth/login", &json!({"server": "local"})).await;
    assert_eq!(local.status, StatusCode::NOT_FOUND);
    // A server sending an Authorization of its own has no login to do: omp would not use one.
    let mine = post(&app, "/api/mcp-auth/login", &json!({"server": "mine"})).await;
    assert_eq!(mine.status, StatusCode::CONFLICT);
    // Overlord keeps no redirect of its own: omp's listener takes it.
    let callback = send(
        &app,
        Method::GET,
        "/api/mcp-auth/callback",
        &As::Nobody,
        None,
    )
    .await;
    assert_eq!(callback.status, StatusCode::UNAUTHORIZED);
    // The other routes still need a caller.
    let anonymous = send(&app, Method::GET, "/api/mcp-servers", &As::Nobody, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_login_omp_refuses_shows_on_its_row_and_a_pasted_address_needs_a_waiting_login() {
    let mut f = Fixture::new();
    let agent = f.world.root().join("agent");
    f.env = f
        .env
        .clone()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy());
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": {"docs": {"type": "http", "url": "http://127.0.0.1:1/mcp"}}})
            .to_string(),
    )
    .unwrap();
    let app = app(f.deps());
    let refused = post(&app, "/api/mcp-auth/login", &json!({"server": "docs"})).await;
    assert_eq!(refused.status, StatusCode::BAD_GATEWAY, "{}", refused.text);
    assert_eq!(refused.error(), "docs: no omp in this test");
    let list = get(&app, "/api/mcp-servers").await.json();
    let docs = list["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "docs")
        .unwrap()
        .clone();
    assert_eq!(docs["login"]["state"], "failed", "{docs}");
    assert_eq!(docs["login"]["error"], "docs: no omp in this test");

    let pasted = post(
        &app,
        "/api/mcp-auth/redirect",
        &json!({"server": "docs", "address": "http://localhost:3334/callback?code=a&state=s"}),
    )
    .await;
    assert_eq!(pasted.status, StatusCode::CONFLICT, "{}", pasted.text);
    assert!(
        pasted.error().contains("No login to docs is waiting"),
        "{}",
        pasted.text
    );
}
