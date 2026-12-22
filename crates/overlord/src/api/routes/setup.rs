//! The onboarding as API operations: the host's preflight, connecting Mimic by its address and key, and `create` as
//! `overlord create` runs it. Creating and connecting are the user's session alone; the CLI keeps its own verb.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex};

use overlord_core::{Error, RealExec};

use crate::api::setup::{CatalogFn, Preflight, connect_mimic, preflight};
use axum::Extension;
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use crate::api::extract::{self, Json, Query};
use crate::api::gate::{audited, read};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::locks::lock;
use crate::session_files::session::SessionModel;
use crate::swarm::sessions_life::{CreateSpec, CreatedWorkspace, create_with_model_choice};

/// What this group may be handed instead of its production default: the model catalog's reader.
#[derive(Default, Clone)]
pub struct SetupSeams {
    pub fetch_catalog: Option<CatalogFn>,
}

impl fmt::Debug for SetupSeams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetupSeams")
            .field("fetch_catalog", &self.fetch_catalog.is_some())
            .finish()
    }
}

/// The workspace a create makes, by its key: an absolute path.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct NewProject {
    #[serde(deserialize_with = "extract::absolute")]
    #[param(pattern = r"^\/\S+$")]
    project: String,
}

/// Keys and names whose create is running: `create` checks both before its workspace row is written, with awaits in
/// between, so two requests for one key or one name would both pass its checks.
#[derive(Debug, Clone, Default)]
struct Creating(Arc<Mutex<HashSet<String>>>);

/// The claims a create holds while it runs, released however it ends.
struct Claims {
    held: Arc<Mutex<HashSet<String>>>,
    claims: [String; 2],
}

impl Drop for Claims {
    fn drop(&mut self) {
        let mut held = lock(&self.held);
        for claim in &self.claims {
            held.remove(claim);
        }
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(setup_preflight)))
        .routes(audited("setup.models", Target::Fixed("mimic")).on(routes!(setup_mimic)))
        .routes(
            audited("workspace.create", Target::Query("project"))
                .on(routes!(create_workspace).layer(Extension(Creating::default()))),
        )
}

#[utoipa::path(
    get,
    path = "/setup/preflight",
    tag = "setup",
    responses(
        (status = 200, description = "Each thing `create` needs on this host, ready or not, with its reason", body = Preflight),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn setup_preflight(call: Call) -> Result<Reply, ApiError> {
    let seam = call.deps.seams.setup.fetch_catalog.clone();
    ok(preflight(&call.deps, seam.as_ref()).await)
}

#[utoipa::path(
    post,
    path = "/setup/models/mimic",
    tag = "setup",
    request_body(content = schema::MimicBody),
    responses(
        (status = 200, description = "Mimic took the key and listed its models: mimic.url and the key are kept and models.yml written; the preflight read again", body = Preflight),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Refused: not an address or a key, Mimic refused the key, did not answer (`Mimic unreachable at <url>`) or serves no model", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn setup_mimic(call: Call, Json(body): Json<schema::MimicBody>) -> Result<Reply, ApiError> {
    call.user_only("only the user's session connects Mimic through the API")?;
    connect_mimic(&call.deps.env, &body.url, &body.key).await?;
    let seam = call.deps.seams.setup.fetch_catalog.clone();
    ok(preflight(&call.deps, seam.as_ref()).await)
}

#[utoipa::path(
    post,
    path = "/workspaces",
    tag = "setup",
    params(NewProject),
    request_body(content = schema::CreateWorkspaceBody),
    responses(
        (status = 200, description = "The main session and the sessions started, and which sessions joined within the wait", body = CreatedWorkspace),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "The session host did not answer", body = schema::Error)
    )
)]
async fn create_workspace(
    call: Call,
    Extension(Creating(creating)): Extension<Creating>,
    Query(NewProject { project }): Query<NewProject>,
    Json(body): Json<schema::CreateWorkspaceBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's session creates a workspace through the API")?;
    let name = body.name;
    let claims = {
        let mut held = lock(&creating);
        let claims = [format!("key:{project}"), format!("name:{name}")];
        if claims.iter().any(|claim| held.contains(claim)) {
            return Err(Error::refused(format!(
                "a workspace {project} or named {name} is already being created"
            ))
            .into());
        }
        held.extend(claims.iter().cloned());
        Claims {
            held: Arc::clone(&creating),
            claims,
        }
    };
    let exec = RealExec::new(call.deps.env.clone());
    let spec = CreateSpec {
        size: body.size.unwrap_or(0),
        model: &body.model,
        name: Some(&name),
        repo: body.repo.as_deref(),
    };
    let choice = body.model_effort.map(|thinking| SessionModel {
        model: body.model.clone(),
        thinking,
    });
    let created = create_with_model_choice(&call.deps.swarm, &exec, &project, &spec, choice).await;
    drop(claims);
    ok(created?)
}
