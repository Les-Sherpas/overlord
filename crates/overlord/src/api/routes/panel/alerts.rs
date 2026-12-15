//! An alert's dismissal.

use std::collections::BTreeSet;

use super::{IdPath, state_dir};
use crate::api::dismissals::{dismiss, forget_cleared};
use crate::api::extract::{Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, Project};
use crate::store::workspaces::assert_workspace;
use crate::swarm::alerts::{PaneRead, alerts_now};

#[utoipa::path(
    post,
    path = "/alerts/{id}/dismiss",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The alert stays hidden until it clears", body = schema::Dismissed),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn alert_dismiss(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    // The panel writes its own dismissals: no CLI verb does.
    call.user_only("only the user's panel dismisses an alert: no CLI verb does")?;
    assert_workspace(&call.deps.db(), &key)?;
    let dir = state_dir(&call.deps)?;
    dismiss(&dir, &key, &id)?;
    let live: BTreeSet<String> = alerts_now(&call.deps.swarm, &key, call.now(), PaneRead::ReadOnly)
        .await?
        .into_iter()
        .map(|alert| alert.key)
        .collect();
    forget_cleared(&dir, &key, &live);
    ok(schema::Dismissed {
        id,
        dismissed: schema::True,
    })
}
