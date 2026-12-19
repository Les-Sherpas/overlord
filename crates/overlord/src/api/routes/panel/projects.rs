//! A project's own edit from the panel: its title (`store::projects::rename`). A ticket's project is set on the ticket
//! (`tickets::ticket_project`).

use serde::Deserialize;

use crate::api::extract::{Json, Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, Project};
use crate::store::projects::{ProjectView, rename};

/// A project's path: its key.
#[derive(Debug, Deserialize)]
pub(super) struct ProjectPath {
    key: String,
}

/// A project's new title.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct ProjectRenameBody {
    title: String,
}

#[utoipa::path(
    post,
    path = "/projects/{key}/rename",
    tag = "panel",
    params(("key" = String, Path, min_length = 1), Project),
    request_body(content = ProjectRenameBody),
    responses(
        (status = 200, description = "The project, retitled; its key stays", body = ProjectView),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: no such project, a title empty or too long", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn project_rename(
    call: Call,
    Query(Project { project: ws }): Query<Project>,
    Path(ProjectPath { key }): Path<ProjectPath>,
    Json(body): Json<ProjectRenameBody>,
) -> Result<Reply, ApiError> {
    ok(rename(&call.deps.db(), &ws, &key, &body.title)?)
}
