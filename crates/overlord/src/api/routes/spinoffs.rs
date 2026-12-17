//! Spin-offs ([`crate::spinoff`]): a disposable fork of a session the user chats with beside it. `POST
//! /sessions/{id}/spinoff` opens one, `POST /spinoffs/{spinoff}/prompt`, `/abort` and `/ping` drive it, `GET
//! /spinoffs/{spinoff}/events` streams what its agent does (the engine of `GET /sessions/{id}/events`, from now) and
//! `DELETE /spinoffs/{spinoff}` ends it. All are the user's web session's alone, and a spin-off answers only the web
//! session that opened it.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::actions::rpc_session;
use crate::api::events::{EventsFrom, EventsOptions, open_events};
use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Principal, Reply, Shared, Target, ok};
use crate::api::routes::events::session_alive;
use crate::api::schema::{self, MaybeProject};

const USER_ONLY: &str = "only the user's web session opens a spin-off";

/// Nothing: opening a spin-off takes no parameter.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpinoffOpenBody {}

/// An open spin-off: its id, the one of every other route.
#[derive(Debug, Serialize, ToSchema)]
pub struct SpinoffOpened {
    pub id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SpinoffPromptBody {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SpinoffPrompted {
    #[schema(schema_with = only_true)]
    pub prompted: bool,
}

/// An answer with nothing in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct SpinoffEmpty {}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpinoffAbortBody {}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpinoffPingBody {}

fn only_true() -> utoipa::openapi::Object {
    utoipa::openapi::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::Type::Boolean)
        .enum_values(Some([true]))
        .build()
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("spinoff.open", Target::Param("id")).on(routes!(spinoff_open)))
        .routes(read().on(routes!(spinoff_prompt)))
        .routes(read().on(routes!(spinoff_abort)))
        .routes(read().on(routes!(spinoff_ping)))
        .routes(read().on(routes!(spinoff_events)))
        .routes(audited("spinoff.close", Target::Param("spinoff")).on(routes!(spinoff_close)))
}

/// The web session's user, whose spin-off it is; any other caller is refused (409).
fn owner(call: &Call) -> Result<String, ApiError> {
    call.user_only(USER_ONLY)?;
    match &call.principal {
        Some(Principal::Session { subject, .. }) => Ok(subject.clone()),
        _ => Err(overlord_core::Error::refused(USER_ONLY).into()),
    }
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/spinoff",
    tag = "spinoffs",
    params(("id" = String, Path), MaybeProject),
    request_body(content = SpinoffOpenBody),
    responses(
        (status = 200, description = "A fork of the session's transcript is running, read-only; the spin-off this web session had before is closed", body = SpinoffOpened),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "Not the user's web session, the session is not running, has no session file yet, or runs on a node", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn spinoff_open(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(id): Path<String>,
    Json(SpinoffOpenBody {}): Json<SpinoffOpenBody>,
) -> Result<Reply, ApiError> {
    let owner = owner(&call)?;
    let parent = rpc_session(&call.deps, &id, project.as_deref())?;
    let spinoff = call.deps.spinoffs.open(&owner, &parent).await?;
    ok(SpinoffOpened { id: spinoff })
}

#[utoipa::path(
    post,
    path = "/spinoffs/{spinoff}/prompt",
    tag = "spinoffs",
    params(("spinoff" = String, Path)),
    request_body(content = SpinoffPromptBody),
    responses(
        (status = 200, description = "The fork's agent admitted the prompt", body = SpinoffPrompted),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such spin-off of this web session: it was closed or ended", body = schema::Error),
        (status = 409, description = "Not the user's web session, or the session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn spinoff_prompt(
    call: Call,
    Path(spinoff): Path<String>,
    Json(body): Json<SpinoffPromptBody>,
) -> Result<Reply, ApiError> {
    let owner = owner(&call)?;
    call.deps
        .spinoffs
        .prompt(&owner, &spinoff, &body.message)
        .await?;
    ok(SpinoffPrompted { prompted: true })
}

#[utoipa::path(
    post,
    path = "/spinoffs/{spinoff}/abort",
    tag = "spinoffs",
    params(("spinoff" = String, Path)),
    request_body(content = SpinoffAbortBody),
    responses(
        (status = 200, description = "The fork's turn stopped; the fork keeps running", body = SpinoffEmpty),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such spin-off of this web session", body = schema::Error),
        (status = 409, description = "Not the user's web session, or the session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn spinoff_abort(
    call: Call,
    Path(spinoff): Path<String>,
    Json(SpinoffAbortBody {}): Json<SpinoffAbortBody>,
) -> Result<Reply, ApiError> {
    let owner = owner(&call)?;
    call.deps.spinoffs.abort(&owner, &spinoff).await?;
    ok(SpinoffEmpty {})
}

#[utoipa::path(
    post,
    path = "/spinoffs/{spinoff}/ping",
    tag = "spinoffs",
    params(("spinoff" = String, Path)),
    request_body(content = SpinoffPingBody),
    responses(
        (status = 200, description = "The spin-off lives on: one that hears no ping for 90 seconds is closed", body = SpinoffEmpty),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such spin-off of this web session: it was closed or ended", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn spinoff_ping(
    call: Call,
    Path(spinoff): Path<String>,
    Json(SpinoffPingBody {}): Json<SpinoffPingBody>,
) -> Result<Reply, ApiError> {
    let owner = owner(&call)?;
    call.deps.spinoffs.ping(&owner, &spinoff)?;
    ok(SpinoffEmpty {})
}

#[utoipa::path(
    get,
    path = "/spinoffs/{spinoff}/events",
    tag = "spinoffs",
    params(("spinoff" = String, Path)),
    responses(
        (status = 200, description = "The fork's live agent events from now: `overlord` frames (hello, reset) and `agent` frames carrying the agent's own events", body = schema::SessionEvent, content_type = "text/event-stream"),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such spin-off of this web session: it was closed or ended", body = schema::Error),
        (status = 409, description = "Not the user's web session, or the session host refused it", body = schema::Error),
        (status = 503, description = "The fork's child cannot be watched", body = schema::Error)
    )
)]
async fn spinoff_events(call: Call, Path(spinoff): Path<String>) -> Result<Reply, ApiError> {
    let owner = owner(&call)?;
    let session = call.deps.spinoffs.session_of(&owner, &spinoff)?;
    let options = EventsOptions {
        alive: session_alive(&call.deps, call.principal.as_ref()),
        ..EventsOptions::default()
    };
    let open = open_events(call.deps.rpc.as_ref(), &session, EventsFrom::Now, options).await?;
    Ok(Reply::raw(open.response().await))
}

#[utoipa::path(
    delete,
    path = "/spinoffs/{spinoff}",
    tag = "spinoffs",
    params(("spinoff" = String, Path)),
    responses(
        (status = 200, description = "The spin-off is gone for good, its files with it; closing one already gone answers the same", body = SpinoffEmpty),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The spin-off belongs to another web session", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn spinoff_close(call: Call, Path(spinoff): Path<String>) -> Result<Reply, ApiError> {
    let owner = owner(&call)?;
    call.deps.spinoffs.close(&owner, &spinoff).await?;
    ok(SpinoffEmpty {})
}
