//! A pin's done and undone keys.

use overlord_core::Error;
use overlord_db::ids::require_pin_id;

use super::{IdPath, not_found};
use crate::api::ApiDeps;
use crate::api::extract::{Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, Project};
use crate::pins::{PinView, Store as Pins};
use crate::store::workspaces::assert_workspace;

/// Mark the pin `id` (or an old id of it) of workspace `key` done, or open it again when `undone`; an id it does not
/// hold is 404, a pin already in that state is the store's refusal.
pub(crate) fn pin_set_done(
    deps: &ApiDeps,
    key: &str,
    id: &str,
    now: f64,
    undone: bool,
) -> Result<PinView, Error> {
    let db = deps.db();
    assert_workspace(&db, key)?;
    let id = require_pin_id(&db, key, id).map_err(not_found)?;
    let pins = Pins::new(&db, key);
    if undone {
        pins.undone(&id, now)
    } else {
        pins.done(&id, now)
    }
}

#[utoipa::path(
    post,
    path = "/pins/{id}/done",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The pin, marked done", body = PinView),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or pin", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn pin_mark_done(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    // The main session marks its own done from the CLI; from the web, only the user's panel does.
    call.user_only("only the user's panel marks a pin done from the web")?;
    ok(pin_set_done(&call.deps, &key, &id, call.now(), false)?)
}

#[utoipa::path(
    post,
    path = "/pins/{id}/undone",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The pin, open again with its condition and expiry", body = PinView),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or pin", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn pin_mark_undone(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's panel brings a pin back from the web")?;
    ok(pin_set_done(&call.deps, &key, &id, call.now(), true)?)
}
