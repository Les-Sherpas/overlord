#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

//! `/api/approvals`: the verbs acting for the user that a token asked to run (`crate::approvals`), and the user's answer
//! to one through the API's router and gate. Only the user's web session answers; the session that asked is told.

use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, get, send, sign_in};
use crate::approvals::{Call, Hand, gate};
use crate::caller::Principal;
use crate::cli::Inputs;
use crate::store::tokens::{mint_session_token, mint_user_token};

/// The API over a workspace at `merge.admin` `ask-every-time` where session Ann's `merge admin ask` waits for approval
/// #1, and the user's web session.
fn with_waiting(f: &Fixture) -> (Router, As) {
    crate::store::stored::store_value(
        &f.open_db(),
        KEY,
        crate::config::stored::ADMIN_MERGE,
        "ask-every-time",
        T0,
    )
    .unwrap();
    let typed: Vec<String> = [
        "merge",
        "admin",
        "ask",
        "--repo",
        "o/r",
        "--pr",
        "7",
        "--session",
        "Bob",
    ]
    .map(str::to_owned)
    .to_vec();
    let principal = Principal::Session {
        name: "Ann".to_owned(),
        workspace: KEY.to_owned(),
    };
    let waiting = gate(
        &f.open_db(),
        &Call {
            path: "merge admin ask",
            setting: None,
            typed: &typed,
            inputs: Inputs::default().bytes(),
            principal: &principal,
            hand: Hand::Token,
            key: Some(KEY),
            now: T0,
        },
    );
    assert!(waiting.is_err(), "the call waits for the user");
    let mut deps = f.deps_at(T0);
    deps.web = Some(Fixture::web());
    let user = As::Session(sign_in(&f.open_db(), T0));
    (app(deps), user)
}

#[tokio::test]
async fn the_card_shows_the_exact_call_and_the_users_approval_tells_the_session_that_asked() {
    let f = Fixture::new();
    let (api, user) = with_waiting(&f);
    let listed = get(&api, "/api/approvals").await;
    assert_eq!(listed.status, StatusCode::OK);
    let card = &listed.json()["approvals"][0];
    assert_eq!(card["id"], 1);
    assert_eq!(card["requester"], "Ann");
    assert_eq!(card["requester_kind"], "session");
    assert_eq!(card["verb"], "merge admin ask");
    assert_eq!(card["argv"][5], "--pr");
    assert_eq!(card["state"], "pending");
    let approve = json!({ "decision": "approve" }).to_string();
    let approved = send(
        &api,
        Method::POST,
        "/api/approvals/1",
        &user,
        Some(&approve),
    )
    .await;
    assert_eq!(approved.status, StatusCode::OK, "{:?}", approved.json());
    assert_eq!(approved.json()["state"], "approved");
    let told = f
        .rpc
        .calls()
        .into_iter()
        .any(|c| c[1] == "Ann" && c.to_string().contains("#1 approved"));
    assert!(told, "{:?}", f.rpc.calls());
    let again = send(
        &api,
        Method::POST,
        "/api/approvals/1",
        &user,
        Some(&approve),
    )
    .await;
    assert_eq!(
        again.status,
        StatusCode::CONFLICT,
        "an answered approval is final"
    );
    let unknown = send(
        &api,
        Method::POST,
        "/api/approvals/9",
        &user,
        Some(&approve),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

/// The bearer and every client token sit in files a session can read: none of them approves.
#[tokio::test]
async fn neither_the_bearer_nor_a_client_token_nor_a_sessions_token_approves() {
    let f = Fixture::new();
    let (api, _) = with_waiting(&f);
    let approve = json!({ "decision": "approve" }).to_string();
    let user_token = mint_user_token(&f.open_db(), "laptop", T0).unwrap();
    let session_token = mint_session_token(&f.open_db(), KEY, "Lead", T0).unwrap();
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
        let answer = send(&api, Method::POST, "/api/approvals/1", &who, Some(&approve)).await;
        assert_eq!(answer.status, status, "{:?}", answer.json());
    }
    assert_eq!(
        get(&api, "/api/approvals").await.json()["approvals"][0]["state"],
        "pending"
    );
}
