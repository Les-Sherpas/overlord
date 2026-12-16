//! The upgrade as API operations: its status for anyone authorized, and the user's two buttons, upgrade now and check
//! now, for their session alone. Each button is one audit row, refusals included.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::version::RELEASE_REPO;
use serde_json::Value;

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::{audited, read};
use crate::api::{ApiDeps, ApiError, Call, Principal, Reply, Shared, Target, ok, schema};
use crate::upgrade::panel::{
    PanelDeps, UpgradeRequested, UpgradeStatus, check_now, read_status, upgrade_now,
};

const USER_ONLY: &str =
    "only the user's session upgrades from the web app: `overlord upgrade --ref` is the CLI's";
const USER_ONLY_CHECK: &str =
    "only the user's session asks GitHub from the web app: `overlord upgrade --check` is the CLI's";

/// What this group may be handed instead of its production default: the upgrade (the checkout, the pin, the
/// upgrade job); absent, overlordd's own ([`PanelDeps::of`]).
#[derive(Debug, Default, Clone)]
pub struct UpgradeSeams {
    pub panel: Option<PanelDeps>,
}

/// The panel's deps: the seam, else overlordd's own over the API's env and clock.
fn panel(deps: &ApiDeps) -> Result<PanelDeps, Error> {
    match &deps.seams.upgrade.panel {
        Some(panel) => Ok(panel.clone()),
        None => PanelDeps::of(&deps.env, Arc::clone(&deps.clock)),
    }
}

/// Who pressed it, as the `upgrades` row records it.
fn pressed_by(call: &Call) -> String {
    match &call.principal {
        Some(Principal::Session { subject, .. }) => format!("web:{subject}"),
        _ => "api".to_owned(),
    }
}

/// The upgrade status, read off the async workers: it reads the release check's and the upgrade job's files.
async fn status(deps: &Shared, panel: &PanelDeps) -> Result<UpgradeStatus, Error> {
    let (deps, panel) = (Arc::clone(deps), panel.clone());
    tokio::task::spawn_blocking(move || read_status(&deps.db(), &panel))
        .await
        .map_err(Error::internal)?
}

/// `GET /upgrade`'s answer, which the change stream's `upgrade` topic fingerprints.
pub(crate) async fn upgrade_json(deps: &Shared) -> Result<Value, ApiError> {
    Ok(serde_json::to_value(upgrade_now_status(deps).await?)?)
}

/// The upgrade status now, over the group's panel deps (the seam, else overlordd's own).
pub(crate) async fn upgrade_now_status(deps: &Shared) -> Result<UpgradeStatus, Error> {
    let panel = panel(deps)?;
    status(deps, &panel).await
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(upgrade_status)))
        .routes(audited("upgrade.request", Target::Fixed("upgrade")).on(routes!(upgrade_request)))
        .routes(audited("upgrade.check", Target::Fixed("upgrade")).on(routes!(upgrade_check)))
}

#[utoipa::path(
    get,
    path = "/upgrade",
    tag = "upgrade",
    responses(
        (status = 200, description = "What is installed, what the newest GitHub release offers, and the upgrade in flight", body = UpgradeStatus),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn upgrade_status(call: Call) -> Result<Reply, ApiError> {
    ok(upgrade_now_status(&call.deps).await?)
}

#[utoipa::path(
    post,
    path = "/upgrade",
    tag = "upgrade",
    request_body(content = schema::UpgradeBody),
    responses(
        (status = 200, description = "The upgrade job took the target", body = UpgradeRequested),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's session, no upgrade job installs releases on this host (the container image, a host's own install), nothing to install, the target moved, or the upgrade job did not take it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn upgrade_request(
    call: Call,
    Json(body): Json<schema::UpgradeBody>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let panel = panel(&call.deps)?;
    let now = status(&call.deps, &panel).await?;
    let answer = upgrade_now(&call.deps.db, now, &body.target, &pressed_by(&call), &panel).await?;
    Ok(ok(answer)?.detail(body.target))
}

#[utoipa::path(
    post,
    path = "/upgrade/check",
    tag = "upgrade",
    responses(
        (status = 200, description = "GitHub was asked for the newest release now, as the advise pass asks it; the status after that check, its failure in check_error. Nothing is installed", body = UpgradeStatus),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's session", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn upgrade_check(call: Call) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY_CHECK)?;
    let panel = panel(&call.deps)?;
    // The App token is read first: the check blocks on `gh`, never while holding the db.
    let app = call.deps.swarm.github.app_auth(RELEASE_REPO).await?;
    let checking = panel.clone();
    tokio::task::spawn_blocking(move || check_now(&checking, app.as_ref()))
        .await
        .map_err(Error::internal)?;
    ok(status(&call.deps, &panel).await?)
}
