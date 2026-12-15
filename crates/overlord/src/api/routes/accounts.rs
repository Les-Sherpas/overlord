//! Mimic's accounts, changed from the Usage panel through Mimic's own account routes ([`crate::mimic::accounts`]): a
//! sign-in started and finished with the code Anthropic's page shows, an account switched on or off or renamed, an
//! account removed with its credential, the accounts put in a new order. Each change answers the usage status read
//! afresh, so the panel shows it at once. Names and order stay Mimic's: overlordd keeps no copy.

use axum::http::StatusCode;
use overlord_core::clock::to_ms;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path};
use crate::api::gate::audited;
use crate::api::routes::reads::status_reader;
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::mimic::MimicError;
use crate::mimic::accounts::{AccountChange, Accounts, AccountsError};
use crate::usage::status::UsageStatus;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("mimic-account.sign-in", Target::Fixed("mimic")).on(routes!(sign_in)))
        .routes(
            audited("mimic-account.sign-in-finish", Target::Fixed("mimic"))
                .on(routes!(sign_in_finish)),
        )
        .routes(audited("mimic-account.order", Target::Fixed("mimic")).on(routes!(account_order)))
        .routes(audited("mimic-account.change", Target::Param("id")).on(routes!(account_change)))
        .routes(audited("mimic-account.remove", Target::Param("id")).on(routes!(account_remove)))
}

#[derive(Debug, Deserialize)]
struct AccountId {
    id: String,
}

/// An account change that did not happen, as the API answers it.
impl From<AccountsError> for ApiError {
    fn from(e: AccountsError) -> ApiError {
        let status = match &e {
            AccountsError::Mimic(MimicError::NotConfigured { .. }) => StatusCode::CONFLICT,
            AccountsError::Refused { status: 404, .. } => StatusCode::NOT_FOUND,
            AccountsError::Refused { status, .. } if *status < 500 => StatusCode::BAD_REQUEST,
            _ => StatusCode::BAD_GATEWAY,
        };
        ApiError::http(status, e.to_string())
    }
}

fn accounts(call: &Call) -> Result<Accounts, ApiError> {
    Ok(Accounts::of(&call.deps.env)?)
}

/// The usage status after a change: Mimic read under one lock, so the answer cannot predate the change.
async fn fresh_usage(call: &Call) -> Result<UsageStatus, ApiError> {
    let reader = status_reader(&call.deps);
    Ok(reader.read_fresh(to_ms(call.deps.now())).await)
}

/// Start adding an account to Mimic: Anthropic's authorization page to open in a browser, which ends on a page showing a code to paste back (`POST /mimic/accounts/sign-in/finish`). A new start replaces a sign-in Mimic still waits on
#[utoipa::path(
    post,
    path = "/mimic/accounts/sign-in",
    tag = "usage",
    responses(
        (status = 200, description = "The page to open", body = schema::MimicSignIn),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or Mimic is not set up", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "Mimic did not answer, refused overlord's key, or serves no account routes", body = schema::Error)
    )
)]
async fn sign_in(call: Call) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session adds an account to Mimic")?;
    let url = accounts(&call)?.start_sign_in().await?;
    ok(schema::MimicSignIn { url })
}

/// Finish adding an account: Mimic exchanges the code Anthropic's page showed for the account's credential and adds it to the pool. A mistyped code leaves the sign-in waiting, so the right one can be pasted without signing in again
#[utoipa::path(
    post,
    path = "/mimic/accounts/sign-in/finish",
    tag = "usage",
    request_body(content = schema::MimicSignInFinish),
    responses(
        (status = 200, description = "The account is added: the usage status read again", body = UsageStatus),
        (status = 400, description = "The body does not fit, no sign-in is waiting, or Mimic refused the code", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or Mimic is not set up", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "Mimic did not answer, refused overlord's key, or serves no account routes", body = schema::Error)
    )
)]
async fn sign_in_finish(
    call: Call,
    Json(body): Json<schema::MimicSignInFinish>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session adds an account to Mimic")?;
    accounts(&call)?
        .finish_sign_in(body.code.trim(), body.label.as_deref().map(str::trim))
        .await?;
    // A first account makes the hub serve models: write models.yml now, not at the boot loop's next round.
    if let crate::mimic::sync::Outcome::Kept(why) = crate::mimic::sync::sync(&call.deps.env).await {
        tracing::info!("overlordd: models.yml kept after a sign-in: {why}");
    }
    ok(fresh_usage(&call).await?)
}

/// Switch a Mimic account on or off, or rename it. Off, it stays in Mimic with its credential, but Mimic routes nothing to it and reads no usage of it
#[utoipa::path(
    patch,
    path = "/mimic/accounts/{id}",
    tag = "usage",
    params(("id" = String, Path, description = "The account's id in Mimic (`status.accounts[].id`)")),
    request_body(content = schema::MimicAccountChange),
    responses(
        (status = 200, description = "Changed: the usage status read again", body = UsageStatus),
        (status = 400, description = "The body does not fit, or Mimic refused the change (a blank name)", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "Mimic has no such account", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or Mimic is not set up", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "Mimic did not answer, refused overlord's key, or serves no account routes", body = schema::Error)
    )
)]
async fn account_change(
    call: Call,
    Path(AccountId { id }): Path<AccountId>,
    Json(body): Json<schema::MimicAccountChange>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session changes a Mimic account")?;
    let change = AccountChange {
        enabled: body.enabled,
        label: body.label.map(|label| label.trim().to_owned()),
    };
    accounts(&call)?.change(&id, &change).await?;
    ok(fresh_usage(&call).await?)
}

/// Put Mimic's accounts in a new order, every account once: the order the panel lists them in and Mimic's round-robin rotates in (its planner ignores it)
#[utoipa::path(
    put,
    path = "/mimic/accounts/order",
    tag = "usage",
    request_body(content = schema::MimicAccountOrder),
    responses(
        (status = 200, description = "Reordered: the usage status read again", body = UsageStatus),
        (status = 400, description = "The body does not fit, or the list does not name every account once", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or Mimic is not set up", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "Mimic did not answer, refused overlord's key, or serves no account routes", body = schema::Error)
    )
)]
async fn account_order(
    call: Call,
    Json(body): Json<schema::MimicAccountOrder>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session reorders Mimic's accounts")?;
    accounts(&call)?.reorder(&body.ids).await?;
    ok(fresh_usage(&call).await?)
}

/// Remove an account from Mimic, with its credential: Mimic forgets the sign-in, and adding the account back takes a new one
#[utoipa::path(
    delete,
    path = "/mimic/accounts/{id}",
    tag = "usage",
    params(("id" = String, Path, description = "The account's id in Mimic (`status.accounts[].id`)")),
    responses(
        (status = 200, description = "Removed: the usage status read again", body = UsageStatus),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "Mimic has no such account", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or Mimic is not set up", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "Mimic did not answer, refused overlord's key, or serves no account routes", body = schema::Error)
    )
)]
async fn account_remove(
    call: Call,
    Path(AccountId { id }): Path<AccountId>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session removes a Mimic account")?;
    accounts(&call)?.remove(&id).await?;
    ok(fresh_usage(&call).await?)
}
