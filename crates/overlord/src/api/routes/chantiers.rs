//! `GET /chantiers`, `POST /chantiers/done` and `POST /chantiers/undone`: the steps still to do of the owner's chantiers
//! file for the dashboard's Chantiers card, the tick that moves one to the done file and its Undo ([`crate::chantiers`]). Only the user's web session ticks:
//! a session's token never edits the owner's files.

use overlord_core::Error;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema::{self, Project};
use crate::chantiers::{
    ChantiersView, add_step, default_section, files, finish_step, restore_step, today, view,
};
use crate::store::workspaces::assert_workspace;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChantierDoneBody {
    /// The chantier's title, as `GET /chantiers` answered it.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub chantier: String,
    /// The step's text, as `GET /chantiers` answered it.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub text: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChantierAddBody {
    /// The `## ` title the step goes under; the workspace's `chantiers.default-section` when absent. Added to the file when missing.
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[schema(min_length = 1, nullable = false)]
    pub chantier: Option<String>,
    /// The step's one line of text.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub text: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChantierUndoBody {
    /// The chantier's title.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub chantier: String,
    /// The step's text, as `GET /chantiers` answered it before the tick.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub text: String,
    /// The step's `line`, as `GET /chantiers` answered it before the tick.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub line: String,
    /// The step's `position`, as `GET /chantiers` answered it before the tick.
    pub position: u32,
}

#[utoipa::path(
    get,
    path = "/chantiers",
    tag = "chantiers",
    params(Project),
    responses(
        (status = 200, description = "The chantiers that still have a step to do or being done, in file order; `configured` is false while `chantiers.file` or `chantiers.done-file` is empty, and `error` says why the file could not be read", body = ChantiersView),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn chantiers_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    ok(view(&db, &project, &call.deps.env.home()))
}

#[utoipa::path(
    post,
    path = "/chantiers/done",
    tag = "chantiers",
    params(Project),
    request_body(content = ChantierDoneBody),
    responses(
        (status = 200, description = "The step's line moved from the chantiers file to the done file under the same title, ending ` · fait 17/12` (today); the chantiers left, as `GET /chantiers` answers", body = ChantiersView),
        (status = 400, description = "The query or the body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, no such workspace, the two files are not set, or the step is no longer in the file", body = schema::Error)
    )
)]
async fn chantier_done(
    call: Call,
    Query(Project { project }): Query<Project>,
    Json(body): Json<ChantierDoneBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user ticks a step of their chantiers")?;
    let home = call.deps.env.home();
    let files = {
        let db = call.deps.db();
        assert_workspace(&db, &project)?;
        files(&db, &project, &home)?
    }
    .ok_or_else(|| Error::refused("set chantiers.file and chantiers.done-file to tick a step"))?;
    finish_step(&files, &body.chantier, &body.text, today())?;
    ok(view(&call.deps.db(), &project, &home))
}

#[utoipa::path(
    post,
    path = "/chantiers/undone",
    tag = "chantiers",
    params(Project),
    request_body(content = ChantierUndoBody),
    responses(
        (status = 200, description = "The step's line back among the open steps of its chantier, its `- [x]` line gone from the done file; the chantiers as `GET /chantiers` answers", body = ChantiersView),
        (status = 400, description = "The query or the body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, no such workspace, the two files are not set, the line is not an open step line of that text, or the step is no longer in the done file", body = schema::Error)
    )
)]
async fn chantier_undone(
    call: Call,
    Query(Project { project }): Query<Project>,
    Json(body): Json<ChantierUndoBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user brings back a step of their chantiers")?;
    let home = call.deps.env.home();
    let files = {
        let db = call.deps.db();
        assert_workspace(&db, &project)?;
        files(&db, &project, &home)?
    }
    .ok_or_else(|| {
        Error::refused("set chantiers.file and chantiers.done-file to bring a step back")
    })?;
    let position = usize::try_from(body.position).map_err(Error::internal)?;
    restore_step(&files, &body.chantier, &body.text, &body.line, position)?;
    ok(view(&call.deps.db(), &project, &home))
}

#[utoipa::path(
    post,
    path = "/chantiers/add",
    tag = "chantiers",
    params(Project),
    request_body(content = ChantierAddBody),
    responses(
        (status = 200, description = "`- [ ] text (créé 17/12)`, dated today, added after the last step of the chantier (its heading added when missing); the chantiers as `GET /chantiers` answers", body = ChantiersView),
        (status = 400, description = "The query or the body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, no such workspace, the two files are not set, or the text or title is not one line", body = schema::Error)
    )
)]
async fn chantier_add(
    call: Call,
    Query(Project { project }): Query<Project>,
    Json(body): Json<ChantierAddBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user adds a step to their chantiers")?;
    let home = call.deps.env.home();
    let (files, section) = {
        let db = call.deps.db();
        assert_workspace(&db, &project)?;
        (files(&db, &project, &home)?, default_section(&db, &project))
    };
    let files = files.ok_or_else(|| {
        Error::refused("set chantiers.file and chantiers.done-file to add a step")
    })?;
    add_step(
        &files,
        body.chantier.as_deref().unwrap_or(&section),
        &body.text,
        today(),
    )?;
    ok(view(&call.deps.db(), &project, &home))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(chantiers_read)))
        .routes(audited("chantiers.done", Target::Query("project")).on(routes!(chantier_done)))
        .routes(audited("chantiers.add", Target::Query("project")).on(routes!(chantier_add)))
        .routes(audited("chantiers.undone", Target::Query("project")).on(routes!(chantier_undone)))
}
