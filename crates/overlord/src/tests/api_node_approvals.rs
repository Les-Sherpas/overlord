#![allow(clippy::unwrap_used)]

//! `/api/node-approvals`: the cards of the nodes' machine-change requests and the user's answer to one, through the
//! API's router and gate. Only the user's passkey session answers. The node's side of an approval is
//! `node::approval`'s.

use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_node_proto::{ApprovalBody, NodeId};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, get, send, sign_in};
use crate::node::approval::command_sha256;
use crate::store::tokens::{mint_session_token, mint_user_token};

const LAPTOP: &str = "laptop-work-fpwffdbk";
const INSTALL: &str = "/bin/bash -c \"$(curl -fsSL https://brew.example/install.sh)\"";
const PATH: &str = "/api/node-approvals/nd_laptop/ap_1";

/// The API over a central holding request `ap_1` of session `S`, placed on the laptop (not connected), and the user's
/// passkey session.
fn with_request(f: &Fixture) -> (Router, As) {
    let mut deps = f.deps_at(T0);
    deps.web = Some(Fixture::web(true));
    let node = NodeId("nd_laptop".to_owned());
    deps.nodes
        .placed
        .place("S", &node, LAPTOP, "folders/setup")
        .unwrap();
    deps.nodes
        .approvals
        .requested(
            &node,
            LAPTOP,
            ApprovalBody {
                request: "ap_1".to_owned(),
                session: "S".to_owned(),
                command: INSTALL.to_owned(),
                script_sha256: None,
                why: "Homebrew is not installed".to_owned(),
            },
            T0,
        )
        .unwrap();
    let user = As::Session(sign_in(&f.open_db(), T0));
    (app(deps), user)
}

async fn state_of(api: &Router) -> serde_json::Value {
    get(api, "/api/node-approvals").await.json()["approvals"][0]["state"].clone()
}

#[tokio::test]
async fn the_cards_list_each_request_and_the_user_s_denial_settles_it() {
    let f = Fixture::new();
    let (api, user) = with_request(&f);
    let listed = get(&api, "/api/node-approvals").await;
    assert_eq!(listed.status, StatusCode::OK);
    let card = &listed.json()["approvals"][0];
    assert_eq!(card["node"], "nd_laptop");
    assert_eq!(card["node_name"], LAPTOP);
    assert_eq!(card["session"], "S");
    assert_eq!(card["command"], INSTALL);
    assert_eq!(card["command_sha256"], command_sha256(INSTALL).as_str());
    assert_eq!(card["script_sha256"], json!(null));
    assert_eq!(card["state"], "pending");
    assert_eq!(card["decided"], json!(null));
    assert_eq!(card["run_sent"], false);

    let deny = json!({ "decision": "deny" }).to_string();
    let denied = send(&api, Method::POST, PATH, &user, Some(&deny)).await;
    assert_eq!(denied.status, StatusCode::OK, "{:?}", denied.json());
    assert_eq!(denied.json()["state"], "denied");
    assert!(denied.json()["decided"].is_string());
    let again = send(&api, Method::POST, PATH, &user, Some(&deny)).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(state_of(&api).await, "denied");
}

#[tokio::test]
async fn an_approval_names_the_card_s_digest_and_an_unreachable_node_leaves_it_pending() {
    let f = Fixture::new();
    let (api, user) = with_request(&f);
    let digest = command_sha256(INSTALL);
    for (body, status) in [
        (json!({ "decision": "approve" }), StatusCode::BAD_REQUEST),
        (
            json!({ "decision": "approve", "command_sha256": "ABC" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "decision": "maybe", "command_sha256": digest.as_str() }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "decision": "approve", "command_sha256": command_sha256("brew --version").as_str() }),
            StatusCode::CONFLICT,
        ),
        (
            json!({ "decision": "approve", "command_sha256": digest.as_str() }),
            StatusCode::SERVICE_UNAVAILABLE,
        ),
    ] {
        let answer = send(&api, Method::POST, PATH, &user, Some(&body.to_string())).await;
        assert_eq!(answer.status, status, "{body}: {:?}", answer.json());
    }
    let unknown = send(
        &api,
        Method::POST,
        "/api/node-approvals/nd_laptop/ap_9",
        &user,
        Some(&json!({ "decision": "deny" }).to_string()),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(state_of(&api).await, "pending");
}

/// An agent can hold the bearer (`overlord omp` passes it) or a client token: neither answers, and neither does a
/// session's own token.
#[tokio::test]
async fn neither_the_bearer_nor_a_client_token_nor_a_session_s_token_answers_a_request() {
    let f = Fixture::new();
    let (api, _) = with_request(&f);
    let approve =
        json!({ "decision": "approve", "command_sha256": command_sha256(INSTALL).as_str() })
            .to_string();
    let deny = json!({ "decision": "deny" }).to_string();
    let user_token = mint_user_token(&f.open_db(), "laptop", T0).unwrap();
    let session_token = mint_session_token(&f.open_db(), KEY, "Ann", T0).unwrap();
    for (who, status) in [
        (As::Bearer, StatusCode::CONFLICT),
        (
            As::Header(format!("Bearer {user_token}")),
            StatusCode::CONFLICT,
        ),
        (
            As::Header(format!("Bearer {session_token}")),
            StatusCode::FORBIDDEN,
        ),
    ] {
        for body in [&approve, &deny] {
            let refused = send(&api, Method::POST, PATH, &who, Some(body)).await;
            assert_eq!(refused.status, status, "{body}: {:?}", refused.json());
        }
    }
    assert_eq!(state_of(&api).await, "pending");
}
