//! `/dashboard/layout`: where the dock's dashboard puts each card, per workspace, so every device shows the same grid.
//! A cell is a column (0 or 1), a row, and a width (1 or 2 columns) and height in whole cells; the web app repairs a
//! layout whose cards overlap, so the server checks each cell's range and nothing more.

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema::{self, Project};
use crate::store::dashboard;
use crate::store::workspaces::assert_workspace;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(layout_read)))
        .routes(audited("dashboard.layout", Target::Fixed("layout")).on(routes!(layout_write)))
}

#[utoipa::path(
    get,
    path = "/dashboard/layout",
    tag = "panel",
    params(Project),
    responses(
        (status = 200, description = "The cards the user placed; none before the first move", body = schema::DashboardLayout),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn layout_read(
    call: Call,
    Query(Project { project: key }): Query<Project>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    let layout = match dashboard::read(&db, &key)? {
        Some(json) => serde_json::from_str(&json).map_err(overlord_core::Error::internal)?,
        None => schema::DashboardLayout { cards: Vec::new() },
    };
    drop(db);
    ok(layout)
}

#[utoipa::path(
    put,
    path = "/dashboard/layout",
    tag = "panel",
    params(Project),
    request_body(content = schema::DashboardLayout),
    responses(
        (status = 200, description = "The layout stored in place of any before it", body = schema::DashboardLayout),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn layout_write(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::DashboardLayout>,
) -> Result<Reply, ApiError> {
    let json = serde_json::to_string(&body).map_err(overlord_core::Error::internal)?;
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    dashboard::write(&db, &key, &json, call.now())?;
    drop(db);
    Ok(ok(body)?.unaudited(true))
}
