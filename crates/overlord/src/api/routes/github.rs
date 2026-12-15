//! `POST /github/token`: a session's GitHub token for one repository, as the account its workspace's `github.accounts`
//! names for the repository's owner, from overlordd's [`crate::github_broker::GithubTokenSource`]. Open to a session's
//! token alone ([`child_may`]); every other caller is refused. The audit row names the repository, never the token.

use axum::http::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::audited;
use crate::api::http::{ApiError, Call, Principal, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::github_broker::{TokenRequest, valid_repo};
use crate::merge::policy::{GITHUB_ACCOUNTS, gh_account};

/// Whether a session's token may call `method path` here: the token ask. Paths as sent, `/api` included.
pub fn child_may(method: &Method, path: &str) -> bool {
    *method == Method::POST && path == "/api/github/token"
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TokenBody {
    /// `owner/name`.
    pub repo: String,
    /// Whether the token must be able to change `.github/workflows`.
    #[serde(default)]
    pub workflows: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GithubTokenView {
    pub token: String,
    /// The `gh` account the token acts as.
    pub account: String,
    /// When the token stops working (ISO 8601); null for one that lasts until revoked.
    pub expires_at: Option<String>,
    /// Where it came from: `account` (the account's own token) or `app`.
    pub source: String,
}

/// The body's `repo`, for the audit row (empty when the body does not name one).
fn repo_of(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|body| body.get("repo")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[utoipa::path(
    post,
    path = "/github/token",
    tag = "github",
    request_body(content = TokenBody),
    responses(
        (status = 200, description = "A token to the repository, as the account its owner maps to in the session's workspace", body = GithubTokenView),
        (status = 400, description = "The body does not fit, or `repo` is not owner/name", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The caller is not a session's token", body = schema::Error),
        (status = 404, description = "The workspace's github.accounts names no account for the repository's owner", body = schema::Error),
        (status = 409, description = "The token source refused", body = schema::Error)
    )
)]
async fn github_token(call: Call, Json(body): Json<TokenBody>) -> Result<Reply, ApiError> {
    let Some(Principal::Child { session, workspace }) = call.principal.clone() else {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            "only a session's token asks for a GitHub token",
        ));
    };
    if !valid_repo(&body.repo) {
        return Err(ApiError::Invalid(format!(
            "repo {:?} is not owner/name",
            body.repo
        )));
    }
    let (account, main_session) = {
        let db = call.deps.db();
        let account = gh_account(&db, &workspace, &body.repo)?;
        let main_session = crate::store::sessions::read_session(&db, &workspace, &session)?
            .is_some_and(|s| s.main);
        (account, main_session)
    };
    let Some(account) = account else {
        let owner = body.repo.split('/').next().unwrap_or_default();
        return Err(ApiError::http(
            StatusCode::NOT_FOUND,
            format!(
                "no gh account for owner {owner}: set {GITHUB_ACCOUNTS} (owner=account, e.g. {owner}=octocat)"
            ),
        ));
    };
    let request = TokenRequest {
        session,
        repo: body.repo,
        account,
        workflows: body.workflows,
        main_session,
    };
    let issued = call.deps.github_tokens.issue(&request).await?;
    tracing::info!(
        "github token: session {} repo {} account {} source {}",
        request.session,
        request.repo,
        request.account,
        issued.source
    );
    let detail = format!("account {} source {}", request.account, issued.source);
    Ok(ok(GithubTokenView {
        token: issued.token,
        account: request.account,
        expires_at: issued.expires_at,
        source: issued.source.as_str().to_owned(),
    })?
    .detail(detail))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("github.token", Target::Body(repo_of)).on(routes!(github_token)))
}

#[cfg(test)]
mod tests {
    use axum::http::Method;

    use super::child_may;

    #[test]
    fn a_sessions_token_may_ask_for_a_github_token_and_nothing_else_here() {
        assert!(child_may(&Method::POST, "/api/github/token"));
        assert!(!child_may(&Method::GET, "/api/github/token"));
        assert!(!child_may(&Method::POST, "/api/github/token/x"));
        assert!(!child_may(&Method::POST, "/api/github"));
    }
}
