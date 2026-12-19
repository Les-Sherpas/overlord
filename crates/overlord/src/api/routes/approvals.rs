//! The user's approvals of verbs that act for them (`crate::approvals`): the cards the panel shows
//! (`GET /approvals`) and the user's answer to one (`POST /approvals/{id}`). Only the user's web session answers
//! (`user_only`): the bearer and every client token sit in files a session can read, so none of them approves.
//! The session that asked is told the answer; its same call then runs once.

use overlord_core::state::iso;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::approvals::{Approval, decide, decided_notice, list};
use crate::notice::{Notice, OVERLORD, tell};

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(user_approvals)))
        .routes(audited("approval.decide", Target::Param("id")).on(routes!(user_approval_decide)))
}

fn view(approval: &Approval) -> schema::UserApproval {
    schema::UserApproval {
        id: approval.id,
        workspace: approval.workspace.clone(),
        requester: approval.requester.clone(),
        requester_kind: approval.requester_kind.clone(),
        verb: approval.verb.clone(),
        argv: approval.argv.clone(),
        why: approval.why.clone(),
        state: match approval.state.as_str() {
            "pending" => schema::UserApprovalState::Pending,
            "approved" => schema::UserApprovalState::Approved,
            "denied" => schema::UserApprovalState::Denied,
            "used" => schema::UserApprovalState::Used,
            _ => schema::UserApprovalState::Expired,
        },
        requested: iso(Some(approval.requested_ts)).unwrap_or_default(),
        decided: iso(approval.decided_ts),
    }
}

/// Every approval of the last day, newest first, as `GET /approvals` answers and the `approvals` topic prints.
pub(crate) fn approvals_view(
    deps: &crate::api::ApiDeps,
) -> Result<schema::UserApprovals, ApiError> {
    let approvals = list(&deps.db(), deps.now())?;
    Ok(schema::UserApprovals {
        approvals: approvals.iter().map(view).collect(),
    })
}

#[utoipa::path(
    get,
    path = "/approvals",
    tag = "approvals",
    responses(
        (status = 200, description = "The verbs acting for the user that a session, a client token or the bearer asked to run in the last day, newest first: each waits for the user's answer, or says what came of it", body = schema::UserApprovals),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn user_approvals(call: Call) -> Result<Reply, ApiError> {
    ok(approvals_view(&call.deps)?)
}

#[derive(Debug, Deserialize)]
struct ApprovalPath {
    id: i64,
}

#[utoipa::path(
    post,
    path = "/approvals/{id}",
    tag = "approvals",
    params(("id" = i64, Path, description = "The approval's number, as the refusal named it")),
    request_body = schema::UserApprovalDecisionBody,
    responses(
        (status = 200, description = "The approval as it now stands; the session that asked is told", body = schema::UserApproval),
        (status = 400, description = "The body or the path does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's token, or a web session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such approval", body = schema::Error),
        (status = 409, description = "Not the user's web session (the bearer, a client token), or the approval is no longer waiting", body = schema::Error)
    )
)]
async fn user_approval_decide(
    call: Call,
    Path(ApprovalPath { id }): Path<ApprovalPath>,
    Json(body): Json<schema::UserApprovalDecisionBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel answers an approval: the bearer and client tokens never do")?;
    let approve = body.decision == schema::UserApprovalDecision::Approve;
    let approval = {
        let db = call.deps.db();
        let approval = decide(&db, id, approve, call.now())?;
        // A lens's or a plugin's secret: its consent holds from this answer on, the approval used up at once.
        if matches!(approval.requester_kind.as_str(), "lens" | "plugin") {
            crate::egress::store::settle(&db, id, approve, call.now())?;
        }
        approval
    };
    if approval.requester_kind == "session" {
        let (subject, text) = decided_notice(&approval);
        let notice = Notice {
            tag: "approval",
            subject: &subject,
            from: OVERLORD,
            body: &text,
        };
        if let Err(e) = tell(
            call.deps.swarm.notify.as_ref(),
            &approval.requester,
            &notice,
        )
        .await
        {
            tracing::warn!(
                "approval #{id}: {} could not be told the answer: {}",
                approval.requester,
                e.message()
            );
        }
    }
    ok(view(&approval))
}
