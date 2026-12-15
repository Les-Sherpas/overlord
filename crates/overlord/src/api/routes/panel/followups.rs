//! A follow-up's actions, each forwarded to Vigie as its `overlord todo` verb.

use overlord_core::http::encode_uri_component;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::IdPath;
use crate::api::extract::{Json, Path, Query};
use crate::api::http::{ApiError, Call, Reply};
use crate::api::schema::{self, Project, wire_name};
use crate::vigie::client::{Request, Timeout};
use crate::vigie::forward;

/// What a follow-up's action passes its `overlord todo` verb besides the follow-up.
#[derive(Default)]
struct FollowupArgs {
    answer: Option<String>,
    body: Option<String>,
    comment: Option<String>,
    notify: bool,
}

/// A follow-up's action, as the user.
async fn followup<T: DeserializeOwned + crate::api::http::Answer>(
    call: &Call,
    key: &str,
    id: String,
    verb: &str,
    extra: FollowupArgs,
) -> Result<Reply, ApiError> {
    // Only the user answers in their name or changes their calendar, and only from their panel.
    call.user_only("only the user's panel carries out a todo's follow-up")?;
    followup_forwarded::<T>(call, key, id, verb, extra).await
}

/// A follow-up's action forwarded to `POST /v1/followups/<id>/<action>` (the verb without its `followup-`), its
/// answer, body, comment and notify flag as Vigie's body; drafting, sending and accepting wait on the model.
async fn followup_forwarded<T: DeserializeOwned + crate::api::http::Answer>(
    call: &Call,
    key: &str,
    id: String,
    verb: &str,
    extra: FollowupArgs,
) -> Result<Reply, ApiError> {
    forward::workspace(call, key)?;
    let action = verb.strip_prefix("followup-").unwrap_or(verb);
    let mut body = serde_json::Map::new();
    if let Some(answer) = extra.answer {
        body.insert("answer".into(), json!(answer));
    }
    if let Some(text) = extra.body {
        body.insert("body".into(), json!(text));
    }
    if let Some(comment) = extra.comment {
        body.insert("comment".into(), json!(comment));
    }
    if extra.notify {
        body.insert("notify".into(), json!(true));
    }
    // A draft, and the acknowledgement an accept sends, are written in the user's voice: Overlord pushes it, so Vigie
    // needs no access to Overlord's settings.
    if matches!(action, "draft" | "accept") {
        body.insert(
            "voice".into(),
            json!(crate::prompts::voice::text(&call.deps.db())?),
        );
    }
    let timeout = if matches!(action, "draft" | "send" | "accept") {
        Timeout::Model
    } else {
        Timeout::Mutation
    };
    let path = format!("/followups/{}/{action}", encode_uri_component(&id));
    let request = Request {
        body: matches!(action, "draft" | "send" | "apply" | "accept")
            .then(|| Value::Object(body).to_string()),
        ..Request::new("POST", &path, timeout)
    };
    let forwarded = forward::send_as(call, request, true).await?;
    Ok(forwarded.reply::<T>()?.detail(id))
}

#[utoipa::path(
    post,
    path = "/followups/{id}/draft",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    request_body(content = schema::FollowupAnswerBody),
    responses(
        (status = 200, description = "The follow-up holding the user's drafted answer, in the user's voice; nothing is sent", body = schema::FollowupDraft),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Mimic, a channel or an MCP server does not answer; or Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn followup_draft(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::FollowupAnswerBody>,
) -> Result<Reply, ApiError> {
    let args = FollowupArgs {
        answer: Some(wire_name(&body.answer)),
        comment: body.comment,
        ..FollowupArgs::default()
    };
    followup::<schema::FollowupDraft>(&call, &key, id, "followup-draft", args).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/send",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    request_body(content = schema::FollowupSendBody),
    responses(
        (status = 200, description = "The answer sent on the message's channel (or copied, with why), and the todo closed: done, or cancelled for a refused commitment", body = schema::FollowupAnswered),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Mimic, a channel or an MCP server does not answer; or Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn followup_send(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::FollowupSendBody>,
) -> Result<Reply, ApiError> {
    let args = FollowupArgs {
        answer: Some(wire_name(&body.answer)),
        body: Some(body.body),
        ..FollowupArgs::default()
    };
    followup::<schema::FollowupAnswered>(&call, &key, id, "followup-send", args).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/accept",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    responses(
        (status = 200, description = "the user's short acknowledgement sent on the message's channel (or copied, with why), the todo in progress and flagged committed", body = schema::FollowupAnswered),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Mimic, a channel or an MCP server does not answer; or Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn followup_accept(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    followup::<schema::FollowupAnswered>(
        &call,
        &key,
        id,
        "followup-accept",
        FollowupArgs::default(),
    )
    .await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/lookup",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    responses(
        (status = 200, description = "The follow-up, its order to find the event queued", body = schema::Followup),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn followup_lookup(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    followup::<schema::Followup>(&call, &key, id, "followup-lookup", FollowupArgs::default()).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/apply",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    request_body(content = schema::FollowupApplyBody),
    responses(
        (status = 200, description = "The follow-up, its order to make the change the user confirmed queued", body = schema::Followup),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn followup_apply(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::FollowupApplyBody>,
) -> Result<Reply, ApiError> {
    let args = FollowupArgs {
        notify: body.notify == Some(true),
        ..FollowupArgs::default()
    };
    followup::<schema::Followup>(&call, &key, id, "followup-apply", args).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/dismiss",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    responses(
        (status = 200, description = "The follow-up, set aside", body = schema::Followup),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn followup_dismiss(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    followup::<schema::Followup>(&call, &key, id, "followup-dismiss", FollowupArgs::default()).await
}
