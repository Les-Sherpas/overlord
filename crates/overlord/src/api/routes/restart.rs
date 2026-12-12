//! the user's restart of overlordd from the web app: `GET /restart` says when this run started and whether a restart is
//! refused now; `POST /restart` (their session alone, audited, refusals included) asks overlordd to stop as on SIGTERM and
//! exit, so its supervisor (the core `LaunchAgent`'s `supervise.sh`, the container's restart policy) starts it again
//! ([`crate::rpc::hosting::Hosting::restart_requested`]). It answers 202 before overlordd goes down; the web app polls
//! `GET /restart` until a later `started_ts` answers.

use axum::http::StatusCode;
use overlord_core::Error;

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::gate::{audited, read};
use crate::api::http::answered;
use crate::api::routes::upgrade::upgrade_now_status;
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::upgrade::panel::{UpgradeState, UpgradeStatus};

const USER_ONLY: &str = "only the user's session restarts overlord from the web app";

/// Why a restart is refused while `upgrade` stands: an upgrade the job took restarts overlord itself, and a restart
/// now would cut its health check and roll it back.
fn restart_refusal(upgrade: &UpgradeStatus) -> Option<String> {
    (upgrade.state == UpgradeState::Running).then(|| match &upgrade.target {
        Some(target) => format!(
            "an upgrade to {target} is running and restarts overlord itself; restart once it is done"
        ),
        None => "an upgrade is running and restarts overlord itself; restart once it is done".to_owned(),
    })
}

async fn restart_status(call: &Call) -> Result<schema::RestartStatus, Error> {
    let upgrade = upgrade_now_status(&call.deps).await?;
    Ok(schema::RestartStatus {
        started_ts: call.deps.started_ts,
        refusal: restart_refusal(&upgrade),
    })
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(restart_get)))
        .routes(audited("overlord.restart", Target::Fixed("overlord")).on(routes!(restart_post)))
}

#[utoipa::path(
    get,
    path = "/restart",
    tag = "restart",
    responses(
        (status = 200, description = "When this overlordd started, and why a restart is refused now (null: it may run)", body = schema::RestartStatus),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn restart_get(call: Call) -> Result<Reply, ApiError> {
    ok(restart_status(&call).await?)
}

#[utoipa::path(
    post,
    path = "/restart",
    tag = "restart",
    responses(
        (status = 202, description = "overlordd stops every session at once, keeping each for its next start, and exits; its supervisor starts it again and the sessions resume. Answers this run's started_ts, which the restarted overlordd's GET /restart no longer answers", body = schema::RestartStatus),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's session, or an upgrade's own restart runs", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn restart_post(call: Call) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let status = restart_status(&call).await?;
    if let Some(refusal) = status.refusal {
        return Err(Error::refused(refusal).into());
    }
    call.deps.rpc.restart().await?;
    answered(StatusCode::ACCEPTED, status)
}
