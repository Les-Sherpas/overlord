//! Vigie's webhooks (`POST /vigie/events`, design spec §3.3). The route is outside the gate's principals
//! ([`crate::api::gate`]): the request's HMAC signature, checked by [`crate::vigie::events`], is its only credential.

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::gate::read;
use crate::api::http::answered;
use crate::api::{ApiError, Call, Reply, Shared, schema};
use crate::vigie::events::{Wire, receive};
use crate::vigie::sign::{EVENT_ID_HEADER, SIGNATURE_HEADER, TIMESTAMP_HEADER};

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(vigie_events)))
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// One webhook from Vigie: the signature (`Vigie-Signature: v1=<hex HMAC-SHA256(webhook key, "<timestamp>.<id>." + raw body)>`) and the timestamp (`Vigie-Timestamp`, within 300 s of now) are the only credential. While Vigie is on the types act: `scan.report` is told to the home workspace's main session, `todo.closed` ends the pins that wait on the to-do, `todos.changed` keeps the highest generation for the change stream. While it is off the route takes `ping` only: every other type is answered 503, which Vigie retries
#[utoipa::path(
    post,
    path = "/vigie/events",
    tag = "events",
    request_body(content = schema::VigieEvent),
    responses(
        (status = 200, description = "The effect is done, or the id was taken before (`duplicate`)", body = schema::VigieEventTaken),
        (status = 400, description = "A payload that cannot be parsed: permanent", body = schema::Error),
        (status = 401, description = "The signature or the timestamp: retried", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 503, description = "Transient, retried: Vigie is off and the type is not ping, the main session cannot be told now, or the database is busy", body = schema::Error)
    ),
    security(())
)]
async fn vigie_events(call: Call, headers: HeaderMap, body: Bytes) -> Result<Reply, ApiError> {
    let wire = Wire {
        event_id: header(&headers, EVENT_ID_HEADER),
        timestamp: header(&headers, TIMESTAMP_HEADER),
        signature: header(&headers, SIGNATURE_HEADER),
        body: &body,
    };
    let taken = receive(
        &call.deps.db,
        call.deps.swarm.notify.as_ref(),
        &call.deps.env,
        &call.deps.generation,
        call.now(),
        &wire,
    )
    .await;
    let status = StatusCode::from_u16(taken.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Ok(answered(status, taken.body)?.refused(!status.is_success()))
}
