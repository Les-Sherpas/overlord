//! `/message-pins`: the chat messages the user pinned, per workspace, the same on every device. The panel's Pins button
//! lists them; a message's own pin button toggles one.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Params, Reply, Shared, Target, ok, param};
use crate::api::schema::{self, Project};
use crate::store::message_pins::{self, MessagePin, NewMessagePin};
use crate::store::workspaces::assert_workspace;

/// The body of `POST /message-pins`: the message to pin, as the panel read it.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PinBody {
    #[serde(deserialize_with = "extract::text::<_, 1, 200>")]
    #[schema(min_length = 1, max_length = 200)]
    pub session: String,
    /// The transcript's key of the message.
    #[serde(deserialize_with = "extract::text::<_, 1, 500>")]
    #[schema(min_length = 1, max_length = 500)]
    pub entry_key: String,
    /// `user` for the user's own message, else the session's name.
    #[serde(deserialize_with = "extract::text::<_, 1, 200>")]
    #[schema(min_length = 1, max_length = 200)]
    pub author: String,
    /// When it was said, epoch milliseconds.
    #[serde(default, deserialize_with = "extract::present::<_, f64>")]
    pub said_ts: Option<f64>,
    /// The message's text; the server keeps its first 4000 characters.
    #[serde(deserialize_with = "extract::text::<_, 0, ANY>")]
    pub text: String,
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, 200>")]
    #[schema(min_length = 1, max_length = 200)]
    pub lens_id: Option<String>,
}

/// A pin's path.
#[derive(Debug, Deserialize)]
struct PinId {
    #[serde(deserialize_with = "extract::text::<_, 1, 100>")]
    id: String,
}

/// What unpinning answers: whether the pin existed.
#[derive(Debug, Serialize, ToSchema)]
pub struct Unpinned {
    pub removed: bool,
}

fn pin_target(params: Params<'_>) -> String {
    format!("message pin {}", param(params, "id"))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(message_pins_list)))
        .routes(audited("message_pins.pin", Target::Fixed("message-pin")).on(routes!(message_pin)))
        .routes(
            audited("message_pins.unpin", Target::Params(pin_target)).on(routes!(message_unpin)),
        )
}

#[utoipa::path(
    get,
    path = "/message-pins",
    tag = "panel",
    params(Project),
    responses(
        (status = 200, description = "The workspace's pinned messages, newest pinned first", body = Vec<MessagePin>),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn message_pins_list(
    call: Call,
    Query(Project { project: key }): Query<Project>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    let pins = message_pins::all(&db, &key)?;
    drop(db);
    ok(pins)
}

#[utoipa::path(
    post,
    path = "/message-pins",
    tag = "panel",
    params(Project),
    request_body(content = PinBody),
    responses(
        (status = 200, description = "The pin; a message already pinned answers its existing pin", body = MessagePin),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn message_pin(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<PinBody>,
) -> Result<Reply, ApiError> {
    let new = NewMessagePin {
        session: body.session,
        entry_key: body.entry_key,
        author: body.author,
        said_ts: body.said_ts,
        text: body.text,
        lens_id: body.lens_id,
        pinned_ts: call.now(),
    };
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    let pin = message_pins::pin(&db, &key, &new)?;
    drop(db);
    ok(pin)
}

#[utoipa::path(
    post,
    path = "/message-pins/{id}/unpin",
    tag = "panel",
    params(("id" = String, Path, min_length = 1, max_length = 100), Project),
    responses(
        (status = 200, description = "Whether the pin existed", body = Unpinned),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn message_unpin(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(PinId { id }): Path<PinId>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    let removed = message_pins::unpin(&db, &key, &id)?;
    drop(db);
    ok(Unpinned { removed })
}
