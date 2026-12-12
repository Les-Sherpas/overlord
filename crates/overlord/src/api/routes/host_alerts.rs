//! Host alerts as API operations: a process outside overlordd (a watcher in the container, a host script, a webhook
//! relay) raises an alert with `PUT /host-alerts/{key}` and clears it with `DELETE`; every workspace's Alerts band
//! shows it (`swarm::alerts`). Bearer and the user tokens may call them, a session's child may not (the gate).

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::state::iso;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path};
use crate::api::gate::audited;
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::store::host_alerts::{self, HostAlert};
use crate::swarm::alerts::{host_alert_id, host_episode};

const WHAT_MAX: usize = 200;
const WHY_MAX: usize = 1000;
const TTL_MAX: u32 = 86_400;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("host_alert.set", Target::Param("key")).on(routes!(host_alert_put)))
        .routes(audited("host_alert.clear", Target::Param("key")).on(routes!(host_alert_delete)))
}

/// A host alert's path: its caller's key.
#[derive(Debug, Deserialize)]
struct KeyPath {
    key: String,
}

fn checked(key: &str) -> Result<(), ApiError> {
    if host_alerts::valid_key(key) {
        Ok(())
    } else {
        Err(ApiError::Invalid(
            "a host alert key is 1 to 64 characters of letters, digits, dot, underscore and dash"
                .to_owned(),
        ))
    }
}

/// An alert as the API and the snapshot answer it.
pub(crate) fn view(h: &HostAlert) -> schema::HostAlert {
    schema::HostAlert {
        id: host_alert_id(&h.key, &host_episode(h.since)),
        key: h.key.clone(),
        what: h.what.clone(),
        why: h.why.clone(),
        since: iso(Some(h.since)).unwrap_or_default(),
        expires: iso(h.expires),
    }
}

#[utoipa::path(
    put,
    path = "/host-alerts/{key}",
    tag = "panel",
    params(("key" = String, Path, min_length = 1, max_length = 64)),
    request_body = schema::HostAlertBody,
    responses(
        (status = 200, description = "The alert is open on every workspace's panel; a second PUT of the key renews it and keeps its episode", body = schema::HostAlert),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 413, description = "The body is larger than 64 KiB", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn host_alert_put(
    call: Call,
    Path(KeyPath { key }): Path<KeyPath>,
    Json(body): Json<schema::HostAlertBody>,
) -> Result<Reply, ApiError> {
    checked(&key)?;
    let what = body.what.trim().to_owned();
    if what.is_empty() || what.chars().count() > WHAT_MAX {
        return Err(ApiError::Invalid(format!(
            "what is 1 to {WHAT_MAX} characters"
        )));
    }
    let why = body.why.unwrap_or_default().trim().to_owned();
    if why.chars().count() > WHY_MAX {
        return Err(ApiError::Invalid(format!(
            "why is at most {WHY_MAX} characters"
        )));
    }
    if let Some(ttl) = body.ttl_seconds
        && !(1..=TTL_MAX).contains(&ttl)
    {
        return Err(ApiError::Invalid(format!("ttl_seconds is 1 to {TTL_MAX}")));
    }
    let now = call.now();
    let deps = Arc::clone(&call.deps);
    let stored = key.clone();
    let ttl = body.ttl_seconds;
    let raised = tokio::task::spawn_blocking(move || {
        let db = deps.db();
        host_alerts::put(&db, &stored, &what, &why, ttl, now)
    })
    .await
    .map_err(Error::internal)??;
    // The audit row names the key and never the text: a caller's words are not the audit's to keep.
    ok(view(&raised))
}

#[utoipa::path(
    delete,
    path = "/host-alerts/{key}",
    tag = "panel",
    params(("key" = String, Path, min_length = 1, max_length = 64)),
    responses(
        (status = 200, description = "The alert is gone; clearing a key that is not raised answers cleared: false", body = schema::HostAlertCleared),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn host_alert_delete(
    call: Call,
    Path(KeyPath { key }): Path<KeyPath>,
) -> Result<Reply, ApiError> {
    checked(&key)?;
    let deps = call.deps.clone();
    let k = key.clone();
    let cleared = tokio::task::spawn_blocking(move || {
        let db = deps.db();
        host_alerts::clear(&db, &k)
    })
    .await
    .map_err(Error::internal)??;
    ok(schema::HostAlertCleared { key, cleared })
}
