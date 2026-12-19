//! `/egress`: what a lens or a plugin reached out to through the egress proxy (`crate::egress`) and the secrets it holds,
//! as its Network list shows them (`GET /egress`), and the user's revocations: a host (`PUT /egress/hosts`), a secret
//! for a host (`DELETE /egress/secrets`, its next use asks again). Only the user's web session revokes.

use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::egress::Owner;
use crate::egress::store::{self, EgressAccess};
use crate::store::workspaces::assert_workspace;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(egress_read)))
        .routes(audited("egress.host", Target::Query("host")).on(routes!(egress_host)))
        .routes(
            audited("egress.secret.remove", Target::Query("ref")).on(routes!(egress_secret_remove)),
        )
}

/// Whose list.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EgressQuery {
    /// The workspace's key.
    pub project: String,
    /// `lens:<id>` or `plugin:<id>`.
    pub owner: String,
}

/// Which host.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EgressHostQuery {
    pub project: String,
    pub owner: String,
    pub host: String,
}

/// Which secret, for which host.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EgressSecretQuery {
    pub project: String,
    pub owner: String,
    /// The secret's ref, as the list shows it.
    #[serde(rename = "ref")]
    #[param(rename = "ref")]
    pub reference: String,
    pub host: String,
}

/// Revoke a host, or allow it again.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EgressHostBody {
    pub revoked: bool,
}

fn owner_in(call: &Call, project: &str, owner: &str) -> Result<Owner, ApiError> {
    assert_workspace(&call.deps.db(), project)?;
    Ok(Owner::parse(owner)?)
}

#[utoipa::path(
    get,
    path = "/egress",
    tag = "panel",
    params(EgressQuery),
    responses(
        (status = 200, description = "The hosts the owner called, latest first, and the secrets it holds or asked for", body = EgressAccess),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace, or the owner is neither `lens:<id>` nor `plugin:<id>`", body = schema::Error)
    )
)]
async fn egress_read(call: Call, Query(q): Query<EgressQuery>) -> Result<Reply, ApiError> {
    let owner = owner_in(&call, &q.project, &q.owner)?;
    ok(store::access(
        &call.deps.db(),
        &q.project,
        &owner,
        call.now(),
    )?)
}

#[utoipa::path(
    put,
    path = "/egress/hosts",
    tag = "panel",
    params(EgressHostQuery),
    request_body = EgressHostBody,
    responses(
        (status = 200, description = "The owner's list as it now stands", body = EgressAccess),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's web session; no such workspace, or no such owner", body = schema::Error)
    )
)]
async fn egress_host(
    call: Call,
    Query(q): Query<EgressHostQuery>,
    Json(body): Json<EgressHostBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel revokes a host")?;
    let owner = owner_in(&call, &q.project, &q.owner)?;
    let db = call.deps.db();
    store::set_revoked(&db, &q.project, &owner, &q.host, body.revoked, call.now())?;
    ok(store::access(&db, &q.project, &owner, call.now())?)
}

#[utoipa::path(
    delete,
    path = "/egress/secrets",
    tag = "panel",
    params(EgressSecretQuery),
    responses(
        (status = 200, description = "The owner's list as it now stands: the secret's next use for the host asks the user again", body = EgressAccess),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The owner holds no such secret for the host", body = schema::Error),
        (status = 409, description = "Not the user's web session; no such workspace, or no such owner", body = schema::Error)
    )
)]
async fn egress_secret_remove(
    call: Call,
    Query(q): Query<EgressSecretQuery>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel removes a secret")?;
    let owner = owner_in(&call, &q.project, &q.owner)?;
    let db = call.deps.db();
    if !store::forget_secret(&db, &q.project, &owner, &q.reference, &q.host)? {
        return Err(overlord_core::Error::NotFound(format!(
            "{} holds no {} for {}",
            owner.key(),
            q.reference,
            q.host
        ))
        .into());
    }
    ok(store::access(&db, &q.project, &owner, call.now())?)
}
