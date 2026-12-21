//! `/lenses`: the lenses sessions set (`lens set`, [`crate::lenses::store`]) for their hosts: the dashboard, placing each
//! under the ref `lens:<id>`, and a chat. The user removes one from its host. `/lenses/{id}/read` is a lens frame's
//! `overlord.get`: one GET of the public API of the lens's workspace, made by overlordd on a condition token minted for
//! that call and revoked after it, the gate a refresh script meets (`api::session_reads::condition_read_allowed`).
//! `/lenses/{id}/fetch` is the lens's call to an external HTTPS API through the egress proxy (`crate::egress`), made
//! by its frame's `overlord.fetch` (the user's web session) or its refresh script (its own lens token).

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::actions::refuse_bearer_to_main;
use crate::api::extract::{Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::api::session_reads::condition_read_allowed;
use crate::bind::overlord_url;
use crate::egress::{EgressFetchAnswer, EgressFetchBody, Owner};
use crate::lenses::actions::answer_text;
use crate::lenses::store::{self, Filter, Lens, LensPlacement, Lenses};
use crate::store::sessions::{find_session, main_name};
use crate::store::tokens::{issue_condition_token, revoke_token};
use crate::store::workspaces::assert_workspace;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(lenses_read)))
        .routes(read().on(routes!(lens_read)))
        .routes(audited("lens.remove", Target::Param("id")).on(routes!(lens_remove)))
        .routes(audited("lens.act", Target::Param("id")).on(routes!(lens_act)))
        .routes(read().on(routes!(lens_api_read)))
        .routes(read().on(routes!(lens_fetch)))
}

/// Which lenses a read wants.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LensesQuery {
    /// The workspace's key.
    pub project: String,
    /// Only this placement's: `dashboard` or `chat`.
    pub placement: Option<String>,
    /// Only those shown in this session's chat.
    pub session: Option<String>,
}

#[utoipa::path(
    get,
    path = "/lenses",
    tag = "panel",
    params(LensesQuery),
    responses(
        (status = 200, description = "The lenses the query keeps, oldest first", body = Lenses),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace, or no such placement", body = schema::Error)
    )
)]
async fn lenses_read(call: Call, Query(q): Query<LensesQuery>) -> Result<Reply, ApiError> {
    let placement = q
        .placement
        .as_deref()
        .map(LensPlacement::parse)
        .transpose()?;
    let db = call.deps.db();
    assert_workspace(&db, &q.project)?;
    let shown = store::lenses(
        &db,
        &q.project,
        Filter {
            placement,
            session: q.session.as_deref(),
        },
    )?;
    drop(db);
    ok(shown)
}

#[derive(Debug, Deserialize)]
struct IdPath {
    id: String,
}

/// The lens of a query's workspace.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LensQuery {
    /// The workspace's key.
    pub project: String,
}

/// The lens `id` of workspace `key`, or a 404 naming it.
fn lens_of(call: &Call, key: &str, id: &str) -> Result<store::LensRow, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, key)?;
    store::get(&db, key, id)?
        .ok_or_else(|| overlord_core::Error::NotFound(format!("no lens `{id}`")).into())
}

#[utoipa::path(
    get,
    path = "/lenses/{id}",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), LensQuery),
    responses(
        (status = 200, description = "The lens", body = Lens),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such lens", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn lens_read(
    call: Call,
    Query(q): Query<LensQuery>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    let row = lens_of(&call, &q.project, &id)?;
    let shown = store::lens(&call.deps.db(), &q.project, row)?;
    ok(shown)
}

/// The lens a removal took away.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LensRemoved {
    pub removed: String,
}

#[utoipa::path(
    delete,
    path = "/lenses/{id}",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), LensQuery),
    responses(
        (status = 200, description = "The lens and its refresh script removed", body = LensRemoved),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such lens", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn lens_remove(
    call: Call,
    Query(q): Query<LensQuery>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    lens_of(&call, &q.project, &id)?;
    store::remove(&call.deps.db(), &q.project, &id, call.now())?;
    ok(LensRemoved { removed: id })
}

/// What the user pressed on a lens's controls.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct LensActBody {
    /// The id of the button pressed.
    pub action: String,
    /// The inputs' values by control id: an option id, a boolean or a number; an input left out sends its starting value.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub values: serde_json::Map<String, serde_json::Value>,
    /// What the user adds, at most 4000 characters.
    #[serde(default)]
    pub note: Option<String>,
}

/// Where a press went.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LensActed {
    /// The session that heard it: the chat's own for a chat lens, else the session that set the lens, else the main
    /// session.
    pub sent_to: String,
}

#[utoipa::path(
    post,
    path = "/lenses/{id}/act",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), LensQuery),
    request_body = LensActBody,
    responses(
        (status = 200, description = "The press, checked against the lens's controls, sent to its session as `[lens <id>] …`", body = LensActed),
        (status = 400, description = "The press does not fit the lens: no such button or control, a value of the wrong kind or out of range", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A bearer token pressing a button that speaks to the main session; a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such lens", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn lens_act(
    call: Call,
    Query(q): Query<LensQuery>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<LensActBody>,
) -> Result<Reply, ApiError> {
    let row = lens_of(&call, &q.project, &id)?;
    let text = answer_text(
        &row.id,
        &row.title,
        &row.actions,
        &body.action,
        &body.values,
        body.note.as_deref(),
    )?;
    let target = {
        let db = call.deps.db();
        match &row.session {
            Some(chat) => chat.clone(),
            None if find_session(&db, &row.set_by, Some(&q.project))?.is_some() => {
                row.set_by.clone()
            }
            None => main_name(&db, &q.project)?,
        }
    };
    refuse_bearer_to_main(&call.deps, &target, &call.caller())?;
    call.deps.rpc.steer(&target, &text, &[]).await?;
    ok(LensActed { sent_to: target })
}

#[utoipa::path(
    post,
    path = "/lenses/{id}/fetch",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), LensQuery),
    request_body = EgressFetchBody,
    responses(
        (status = 200, description = "The external API's answer, its status inside; a secret's value masked", body = EgressFetchAnswer),
        (status = 400, description = "The request does not fit: no https URL, a private host, a refused header, a secret with no placement", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The user revoked the host for this lens, denied the secret, or has yet to approve it (the approval's number in the message); a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such lens", body = schema::Error),
        (status = 409, description = "No such workspace; the secret is not set, or the vault could not give it", body = schema::Error),
        (status = 429, description = "The lens made 60 calls in the last minute", body = schema::Error),
        (status = 502, description = "The host did not answer within 30 s, or answered over 2 MiB", body = schema::Error)
    )
)]
async fn lens_fetch(
    call: Call,
    Query(q): Query<LensQuery>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<EgressFetchBody>,
) -> Result<Reply, ApiError> {
    lens_of(&call, &q.project, &id)?;
    let answer = crate::egress::fetch(&call.deps, &q.project, &Owner::Lens(id), body).await?;
    ok(answer)
}

/// A lens frame's read: which public API path.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LensApiQuery {
    /// The workspace's key.
    pub project: String,
    /// The API path the frame reads, `/api/...` with its own query; `project` is the lens's workspace.
    pub path: String,
}

/// What the read answered, for the frame.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LensApiAnswer {
    /// The HTTP status the public API answered: 403 for a path a condition token may not read.
    pub status: u16,
    /// Its body as text.
    pub body: String,
}

#[utoipa::path(
    get,
    path = "/lenses/{id}/read",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), LensApiQuery),
    responses(
        (status = 200, description = "The public API's answer to the frame's GET, its status inside", body = LensApiAnswer),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such lens", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn lens_api_read(
    call: Call,
    Query(q): Query<LensApiQuery>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    lens_of(&call, &q.project, &id)?;
    let (path, query) = q.path.split_once('?').unwrap_or((&q.path, ""));
    let api_path = path.strip_prefix("/api").unwrap_or("");
    if !path.starts_with("/api/") || !condition_read_allowed("GET", api_path) {
        return ok(LensApiAnswer {
            status: StatusCode::FORBIDDEN.as_u16(),
            body: format!("a lens reads only the public API (GET), and {path} is not part of it"),
        });
    }
    let mut url = url::Url::parse(&format!("{}{path}", overlord_url(&call.deps.env)))
        .map_err(|e| overlord_core::Error::refused(format!("`path` is no API path: {e}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            if k != "project" {
                pairs.append_pair(&k, &v);
            }
        }
        pairs.append_pair("project", &q.project);
    }
    let token = issue_condition_token(&call.deps.db(), &q.project, call.now())?;
    let answered = reqwest::Client::new()
        .get(url)
        .bearer_auth(&token)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await;
    let revoked = revoke_token(&call.deps.db(), &token, call.now());
    let answer = match answered {
        Ok(response) => {
            let status = response.status().as_u16();
            LensApiAnswer {
                status,
                body: response.text().await.unwrap_or_default(),
            }
        }
        Err(e) => LensApiAnswer {
            status: StatusCode::BAD_GATEWAY.as_u16(),
            body: format!("the read did not reach the API: {e}"),
        },
    };
    revoked?;
    ok(answer)
}
