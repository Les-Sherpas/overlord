//! `POST /api/github/token`: a session's token alone gets a GitHub token, as the account its workspace names for the
//! repository's owner; the audit row names the repository and never the token.

use crate::tests::api_support;

use std::sync::{Arc, Mutex};

use crate::github_broker::{GithubTokenSource, IssuedToken, TokenRequest, TokenSourceKind};
use crate::rpc::backend::BoxFuture;
use crate::store::stored::store_value;
use crate::store::tokens::{mint_session_token, mint_user_token};
use api_support::{As, Fixture, KEY, T0, app, send, sign_in};
use axum::http::{Method, StatusCode};
use serde_json::json;

const SECRET: &str = "ghs_fake_secret_token";

/// Answers every ask with [`SECRET`], recording the asks.
#[derive(Debug, Default)]
struct FakeSource {
    asked: Mutex<Vec<TokenRequest>>,
}

impl GithubTokenSource for FakeSource {
    fn issue(&self, req: &TokenRequest) -> BoxFuture<'_, IssuedToken> {
        self.asked.lock().unwrap().push(req.clone());
        Box::pin(async {
            Ok(IssuedToken {
                token: SECRET.to_owned(),
                expires_at: Some("2026-12-15T13:00:00Z".to_owned()),
                source: TokenSourceKind::App,
            })
        })
    }
}

struct Rig {
    fixture: Fixture,
    app: axum::Router,
    source: Arc<FakeSource>,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    store_value(
        &fixture.open_db(),
        KEY,
        "github.accounts",
        "acme=octocat",
        T0,
    )
    .unwrap();
    let source = Arc::new(FakeSource::default());
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    let shared: Arc<dyn GithubTokenSource> = source.clone();
    deps.github_tokens = shared;
    Rig {
        app: app(deps),
        fixture,
        source,
    }
}

fn session(rig: &Rig, name: &str) -> As {
    let token = mint_session_token(&rig.fixture.open_db(), KEY, name, T0).unwrap();
    As::Header(format!("Bearer {token}"))
}

async fn ask(rig: &Rig, who: &As, repo: &str) -> api_support::Answer {
    let body = json!({ "repo": repo, "workflows": true }).to_string();
    send(
        &rig.app,
        Method::POST,
        "/api/github/token",
        who,
        Some(&body),
    )
    .await
}

#[tokio::test]
async fn a_session_gets_a_token_as_its_owners_account_and_the_audit_names_the_repo_not_the_token() {
    let rig = rig();
    let answer = ask(&rig, &session(&rig, "Ann"), "acme/app").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let body = answer.json();
    assert_eq!(body["token"], SECRET);
    assert_eq!(body["account"], "octocat");
    assert_eq!(body["source"], "app");
    assert_eq!(body["expires_at"], "2026-12-15T13:00:00Z");
    let asked = rig.source.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        vec![TokenRequest {
            session: "Ann".to_owned(),
            repo: "acme/app".to_owned(),
            account: "octocat".to_owned(),
            workflows: true,
            main_session: false,
        }]
    );
    let audit = api_support::audit_rows(&rig.fixture.open_db());
    let row = audit
        .iter()
        .find(|(_, verb, _, _, _)| verb == "github.token")
        .unwrap_or_else(|| panic!("{audit:?}"));
    assert_eq!(row.0.as_deref(), Some("session:Ann"));
    assert_eq!(row.2.as_deref(), Some("acme/app"));
    assert_eq!(row.3, "ok");
    assert!(!format!("{audit:?}").contains(SECRET), "{audit:?}");
}

#[tokio::test]
async fn the_main_session_is_named_as_such_to_the_source() {
    let rig = rig();
    let answer = ask(&rig, &session(&rig, "Lead"), "acme/app").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert!(rig.source.asked.lock().unwrap()[0].main_session);
}

#[tokio::test]
async fn nobody_but_a_sessions_token_gets_a_token() {
    let rig = rig();
    let user = mint_user_token(&rig.fixture.open_db(), "laptop", T0).unwrap();
    for who in [
        As::Bearer,
        As::Header(format!("Bearer {user}")),
        As::Session(sign_in(&rig.fixture.open_db(), T0)),
    ] {
        let answer = ask(&rig, &who, "acme/app").await;
        assert_eq!(
            answer.status,
            StatusCode::FORBIDDEN,
            "{who:?}: {}",
            answer.text
        );
        assert!(!answer.text.contains(SECRET));
    }
    assert_eq!(
        ask(&rig, &As::Nobody, "acme/app").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(rig.source.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_repo_whose_owner_has_no_account_is_not_found_naming_github_accounts() {
    let rig = rig();
    let answer = ask(&rig, &session(&rig, "Ann"), "widgets/api").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(
        answer.error(),
        "no gh account for owner widgets: set github.accounts (owner=account, e.g. widgets=octocat)"
    );
    assert!(rig.source.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_repo_that_is_not_owner_slash_name_is_refused() {
    let rig = rig();
    for repo in ["acme", "acme/app/x", "acme/..", "-x/app", "acme/a b"] {
        let answer = ask(&rig, &session(&rig, "Ann"), repo).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{repo}");
    }
    assert!(rig.source.asked.lock().unwrap().is_empty());
}
