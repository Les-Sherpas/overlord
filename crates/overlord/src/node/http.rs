//! The central's two node routes, outside `/api` and its bearer gate: a node holds no token of the user's, it proves
//! itself by the one-time code (`POST /node/v1/enroll`, answered with its id, its own Mimic hub key and the central's
//! key it pins) and then by its key on every connection (`GET /node/v1/uplink`, a WebSocket that carries the whole
//! sealed handshake). These two are all the public front lets through to the central.

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::WebSocketUpgrade;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use overlord_core::Error;
use overlord_node_proto::MAJOR;
use overlord_node_proto::enroll::EnrollRequest;
use serde_json::json;

use super::link::MESSAGE_MAX_BYTES;
use super::wire::axum_wire;
use crate::api::Shared;
use crate::mimic::node_keys;

/// The node routes over `deps`: its db, its clock and its [`super::link::Links`].
pub fn router(deps: Shared) -> Router {
    Router::new()
        .route("/node/v1/enroll", post(enroll_node))
        .route("/node/v1/uplink", get(uplink))
        .with_state(deps)
}

fn answer(status: StatusCode, body: &serde_json::Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

/// Redeem a one-time code with the node's public key: `200 {node, mimic, central_key}` ([`node_keys::enroll`], with
/// the central's long-term key the uplinks sign with, [`super::link::Links::central_key`]), `400` for a body
/// that is no enroll request of this major, `403` for a code or key the registry refuses, `503` while the central's
/// Mimic cannot mint the node's hub key.
async fn enroll_node(State(deps): State<Shared>, body: Bytes) -> Response {
    let request: EnrollRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(e) => {
            return answer(
                StatusCode::BAD_REQUEST,
                &json!({ "error": format!("not an overlord-node/{MAJOR} enroll request: {e}") }),
            );
        }
    };
    if request.v != MAJOR {
        return answer(
            StatusCode::BAD_REQUEST,
            &json!({ "error": format!("major {}; the central speaks {MAJOR}", request.v) }),
        );
    }
    let enrolled = node_keys::enroll(
        &deps.db,
        &deps.env,
        &request.code,
        &request.public_key,
        deps.now(),
    )
    .await;
    match enrolled {
        Ok(mut reply) => {
            reply.central_key = Some(deps.nodes.central_key().clone());
            tracing::info!("node {} enrolled", reply.node.0);
            answer(
                StatusCode::OK,
                &serde_json::to_value(reply).unwrap_or_default(),
            )
        }
        Err(e) => {
            let status = match &e {
                Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
                e if e.is_refusal() => StatusCode::FORBIDDEN,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            answer(status, &json!({ "error": e.message() }))
        }
    }
}

/// A node's uplink: the challenge, then its frames ([`super::link::Links::serve`]); a message or frame past
/// [`MESSAGE_MAX_BYTES`] ends the connection before it is buffered.
async fn uplink(State(deps): State<Shared>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(MESSAGE_MAX_BYTES)
        .max_frame_size(MESSAGE_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            deps.nodes.serve(&deps.db, axum_wire(socket)).await;
        })
}
