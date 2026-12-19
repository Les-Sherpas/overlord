//! A ticket's lifecycle keys and menu: deallocate, delete, set aside, its project.

use overlord_core::Error;
use serde::Deserialize;

use super::not_found;
use crate::api::ApiDeps;
use crate::api::extract::{Json, Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, Project, wire_name};
use crate::store::projects::{ProjectPick, set_ticket_project};
use crate::store::tickets::{self, TicketRecord};
use crate::store::workspaces::assert_workspace;
use crate::swarm::aside::{AsideRequest, aside};

/// The ticket `slug` of workspace `key`; a slug it does not hold is 404.
fn subject_of(deps: &ApiDeps, key: &str, slug: &str) -> Result<TicketRecord, Error> {
    let db = deps.db();
    assert_workspace(&db, key)?;
    tickets::record_of(&db, key, slug).map_err(not_found)
}

/// A ticket's path.
#[derive(Debug, Deserialize)]
pub(super) struct SlugPath {
    slug: String,
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/deallocate",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The ticket is queued again, its session cleared", body = tickets::Ticket),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn ticket_deallocate(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    ok(tickets::unassign(
        &call.deps.db(),
        &key,
        &found.slug,
        call.deps.now(),
    )?)
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/delete",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The ticket and its state history are gone", body = tickets::TicketRemoved),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn ticket_delete(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    ok(tickets::remove_deallocating(
        &call.deps.db(),
        &key,
        &found.slug,
        call.deps.now(),
    )?)
}

/// A ticket's project as the panel sets it: a key, or null to take the ticket out of its project; `title` creates the
/// project when the workspace has none of that key (a suggestion's confirmation carries it).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(super) struct TicketProjectBody {
    #[schema(required = true)]
    project: Option<String>,
    #[serde(default)]
    #[schema(nullable = false)]
    title: Option<String>,
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/project",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    request_body(content = TicketProjectBody),
    responses(
        (status = 200, description = "The ticket, in its new project or in none", body = tickets::Ticket),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: a bad key, an unknown key with no title, a closed project", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn ticket_project(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
    Json(body): Json<TicketProjectBody>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    let pick = body.project.as_deref().map(|project| ProjectPick {
        key: project,
        title: body.title.as_deref(),
    });
    ok(set_ticket_project(
        &call.deps.db(),
        &key,
        &found.slug,
        pick,
        call.deps.now(),
    )?)
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/aside",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    request_body(content = schema::AsideBody),
    responses(
        (status = 200, description = "Steer went into the session as a steer; rename told the session by notice; close, pause and delete told the main session one `[panel]` line. A repeated click tells again", body = schema::AsideSent),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn ticket_aside(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
    Json(body): Json<schema::AsideBody>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    let action = wire_name(&body.action);
    let request = AsideRequest {
        key: &key,
        slug: &found.slug,
        action: &action,
        text: body.text.as_deref(),
    };
    let swarm = &call.deps.swarm;
    aside(
        &swarm.db,
        call.deps.rpc.as_ref(),
        swarm.notify.as_ref(),
        &request,
    )
    .await?;
    Ok(ok(schema::AsideSent { sent: schema::True })?.detail(action))
}
