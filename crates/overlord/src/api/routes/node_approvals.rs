//! The machine changes the nodes' sessions ask for (docs/design/distributed-overlord, README section 9.1): the cards a
//! chat shows (`GET /node-approvals`) and the user's answer to one (`POST /node-approvals/{node}/{request}`). Only the
//! user's passkey session answers (`user_only`): not the bearer, which an agent can hold (`overlord omp` passes it),
//! not a client token, not a session's token. No agent approves a machine change.

use overlord_core::state::iso;
use overlord_node_proto::{NodeId, Sha256};
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::node::approval::{ApprovalCard, CardState, Decision, decide};

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(node_approvals)))
        .routes(
            audited("node_approval.decide", Target::Param("request"))
                .on(routes!(node_approval_decide)),
        )
}

/// A card as the API answers it.
pub(crate) fn view(card: &ApprovalCard) -> schema::NodeApproval {
    schema::NodeApproval {
        node: card.approval.node.0.clone(),
        node_name: card.node_name.clone(),
        request: card.request.clone(),
        session: card.session.clone(),
        command: card.approval.command.clone(),
        command_sha256: card.command_sha256.as_str().to_owned(),
        script_sha256: card
            .approval
            .script_sha256
            .as_ref()
            .map(|digest| digest.as_str().to_owned()),
        why: card.approval.why.clone(),
        requested: iso(Some(card.requested_ts)).unwrap_or_default(),
        decided: iso(card.decided_ts),
        run_sent: card.run_sent,
        state: match card.state {
            CardState::Pending => schema::NodeApprovalState::Pending,
            CardState::Approving => schema::NodeApprovalState::Approving,
            CardState::Approved => schema::NodeApprovalState::Approved,
            CardState::Denied => schema::NodeApprovalState::Denied,
            CardState::Refused => schema::NodeApprovalState::Refused,
            CardState::Cancelled => schema::NodeApprovalState::Cancelled,
        },
    }
}

/// Every card, as `GET /node-approvals` answers and the change stream's `node-approvals` topic prints.
pub(crate) fn approvals_view(deps: &crate::api::ApiDeps) -> schema::NodeApprovals {
    schema::NodeApprovals {
        approvals: deps.nodes.approvals.list().iter().map(view).collect(),
    }
}

#[utoipa::path(
    get,
    path = "/node-approvals",
    tag = "nodes",
    responses(
        (status = 200, description = "Every machine-change request the nodes' sessions made since overlordd started, oldest first", body = schema::NodeApprovals),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn node_approvals(call: Call) -> Result<Reply, ApiError> {
    ok(approvals_view(&call.deps))
}

/// A request's path: its node and the node's id for it.
#[derive(Debug, Deserialize)]
struct RequestPath {
    node: String,
    request: String,
}

#[utoipa::path(
    post,
    path = "/node-approvals/{node}/{request}",
    tag = "nodes",
    params(
        ("node" = String, Path, min_length = 1, description = "The node's id"),
        ("request" = String, Path, min_length = 1, description = "The node's id for the request")
    ),
    request_body = schema::NodeApprovalDecisionBody,
    responses(
        (status = 200, description = "The request as it now stands: an approval was sent to the node, which runs the command once its digest matches; a denial holds whether or not the node is reached", body = schema::NodeApproval),
        (status = 400, description = "The body or the path does not fit, or an approval names no command digest", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's token, or a passkey session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such request of that node", body = schema::Error),
        (status = 409, description = "Not the user's passkey session (the bearer, a client token), the request is decided already, the digest is not its command's, or its session is no longer on the node", body = schema::Error),
        (status = 503, description = "The node is not connected, or did not take the approval in time: the request stays pending", body = schema::Error)
    )
)]
async fn node_approval_decide(
    call: Call,
    Path(RequestPath { node, request }): Path<RequestPath>,
    Json(body): Json<schema::NodeApprovalDecisionBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session decides a machine change on a node")?;
    let decision = match body.decision {
        schema::NodeApprovalDecision::Deny => Decision::Deny,
        schema::NodeApprovalDecision::Approve => {
            let digest = body.command_sha256.ok_or_else(|| {
                ApiError::Invalid(
                    "an approval names command_sha256, the digest of the command the card shows"
                        .to_owned(),
                )
            })?;
            Decision::Approve {
                command_sha256: Sha256::parse(&digest).map_err(ApiError::Invalid)?,
            }
        }
    };
    let card = decide(
        &call.deps.nodes,
        &NodeId(node),
        &request,
        decision,
        call.now(),
    )
    .await?;
    ok(view(&card))
}
