//! The API's actions, each audited: prompt, steer or abort a session, answer a form. Speaking to a session as the user
//! (prompt, steer, deliver a queued message, answer its ask) is the user's signed-in panel's alone (`Call::user_only`):
//! the bearer and the client tokens sit in files every session reads, and the panel is these routes' only caller.

use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::actions::{
    abort_session, answer_ask, deliver_queued, images_of, prompt_session, remove_queued,
    steer_session,
};
use crate::api::extract::{self, INT_MAX, Json, Path};
use crate::api::gate::{BodyCap, audited};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok, param};
use crate::api::schema::{self, ImageContent, MaybeProject, Queue};
use crate::rpc::agent_commands::QueuedMessageQueue;
use overlord_node_proto::session::{AskReply, StreamingBehavior};

/// zod's `z.base64()`.
static BASE64: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^$|^(?:[0-9a-zA-Z+/]{4})*(?:(?:[0-9a-zA-Z+/]{2}==)|(?:[0-9a-zA-Z+/]{3}=))?$").ok()
});

const EMPTY_PROMPT: &str = "a prompt needs text or at least one image";

/// The refusal of a message to a session not from the user's signed-in panel.
const SPEAK_AS_USER: &str =
    "only the user's signed-in panel speaks to a session as the user: the session's chat";

/// What a prompt's or a steer's body must hold beyond its type: base64 images, then a text (trimmed) or an image.
/// The trimmed text on success.
fn prompt_text(
    text: &str,
    images: Option<&Vec<ImageContent>>,
    field: &str,
) -> Result<String, ApiError> {
    let bad: Vec<String> = images
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, image)| !BASE64.as_ref().is_some_and(|re| re.is_match(&image.data)))
        .map(|(i, _)| format!("images[{i}].data is not base64"))
        .collect();
    if !bad.is_empty() {
        return Err(ApiError::Invalid(bad.join("\n")));
    }
    let text = text
        .trim_matches(overlord_core::json::is_js_space)
        .to_owned();
    if text.is_empty() && images.is_none_or(Vec::is_empty) {
        return Err(ApiError::Invalid(format!("{field}: {EMPTY_PROMPT}")));
    }
    Ok(text)
}

/// The queue a queued-message body names.
fn queue_of(queue: &Queue) -> QueuedMessageQueue {
    match queue {
        Queue::Steering => QueuedMessageQueue::Steering,
        Queue::FollowUp => QueuedMessageQueue::FollowUp,
    }
}

fn ask_target(params: &[(String, String)]) -> String {
    match param(params, "id") {
        "" => "ask undefined".to_owned(),
        id => format!("ask {id}"),
    }
}

/// An ask's id: a positive integer.
#[derive(Debug, Deserialize)]
struct AskId {
    #[serde(deserialize_with = "extract::int::<_, 1, INT_MAX>")]
    id: i64,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(
            audited("session.prompt", Target::Param("id"))
                .cap(BodyCap::prompt())
                .on(routes!(session_prompt)),
        )
        .routes(
            audited("session.steer", Target::Param("id"))
                .cap(BodyCap::prompt())
                .on(routes!(session_steer)),
        )
        .routes(audited("session.abort", Target::Param("id")).on(routes!(session_abort)))
        .routes(audited("session.queued.deliver", Target::Param("id")).on(routes!(queued_deliver)))
        .routes(audited("session.queued.remove", Target::Param("id")).on(routes!(queued_remove)))
        .routes(audited("ask.answer", Target::Params(ask_target)).on(routes!(ask_answer)))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/prompt",
    tag = "actions",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::PromptBody),
    responses(
        (status = 200, description = "The agent admitted the prompt", body = schema::Prompted),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or the session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn session_prompt(
    call: Call,
    _: extract::Query<MaybeProject>,
    Path(id): Path<String>,
    Json(body): Json<schema::PromptBody>,
) -> Result<Reply, ApiError> {
    call.user_only(SPEAK_AS_USER)?;
    let message = prompt_text(&body.message, body.images.as_ref(), "message")?;
    let behavior = body.streaming_behavior.map(|b| match b {
        schema::StreamingBehavior::Steer => StreamingBehavior::Steer,
        schema::StreamingBehavior::FollowUp => StreamingBehavior::FollowUp,
    });
    let images = images_of(body.images);
    let (out, detail) =
        prompt_session(&call.deps, &id, &message, behavior, &images, &call.caller()).await?;
    Ok(ok(out)?.detail(detail))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/steer",
    tag = "actions",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::SteerBody),
    responses(
        (status = 200, description = "The child took the text", body = schema::Steered),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or the session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn session_steer(
    call: Call,
    _: extract::Query<MaybeProject>,
    Path(id): Path<String>,
    Json(body): Json<schema::SteerBody>,
) -> Result<Reply, ApiError> {
    call.user_only(SPEAK_AS_USER)?;
    let text = prompt_text(&body.text, body.images.as_ref(), "text")?;
    let images = images_of(body.images);
    let (out, detail) = steer_session(&call.deps, &id, &text, &images, &call.caller()).await?;
    Ok(ok(out)?.detail(detail))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/abort",
    tag = "actions",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::AbortBody),
    responses(
        (status = 200, description = "The child's turn stopped", body = schema::Aborted),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The bearer token aimed it at a workspace's main session: the main session's come from the user's web session only", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn session_abort(
    call: Call,
    _: extract::Query<MaybeProject>,
    Path(id): Path<String>,
    Json(schema::AbortBody {}): Json<schema::AbortBody>,
) -> Result<Reply, ApiError> {
    let (out, detail) = abort_session(&call.deps, &id, &call.caller()).await?;
    Ok(ok(out)?.detail(detail))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/queued/deliver",
    tag = "actions",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::QueuedMessageBody),
    responses(
        (status = 200, description = "The turn stopped and the message was sent", body = schema::Delivered),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), the message is no longer queued, or the session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn queued_deliver(
    call: Call,
    _: extract::Query<MaybeProject>,
    Path(id): Path<String>,
    Json(body): Json<schema::QueuedMessageBody>,
) -> Result<Reply, ApiError> {
    call.user_only(SPEAK_AS_USER)?;
    let (out, detail) = deliver_queued(
        &call.deps,
        &id,
        &body.message,
        queue_of(&body.queue),
        &call.caller(),
    )
    .await?;
    Ok(ok(out)?.detail(detail))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/queued/remove",
    tag = "actions",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::QueuedMessageBody),
    responses(
        (status = 200, description = "The message left the queue", body = schema::Removed),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The bearer token aimed it at a workspace's main session: the main session's come from the user's web session only", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session host refused it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn queued_remove(
    call: Call,
    _: extract::Query<MaybeProject>,
    Path(id): Path<String>,
    Json(body): Json<schema::QueuedMessageBody>,
) -> Result<Reply, ApiError> {
    let (out, detail) = remove_queued(
        &call.deps,
        &id,
        &body.message,
        queue_of(&body.queue),
        &call.caller(),
    )
    .await?;
    Ok(ok(out)?.detail(detail))
}

#[utoipa::path(
    post,
    path = "/asks/{id}/answer",
    tag = "actions",
    params(("id" = i64, Path, exclusive_minimum = 0)),
    request_body(content = schema::AnswerBody),
    responses(
        (status = 200, description = "The form's answer reached its child", body = schema::Answered),
        (status = 400, description = "The body or the ask id does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ask", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), the ask is already settled, or its child is gone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn ask_answer(
    call: Call,
    Path(AskId { id }): Path<AskId>,
    Json(body): Json<schema::FormAnswer>,
) -> Result<Reply, ApiError> {
    call.user_only(
        "only the user's signed-in panel answers a session's ask: its card in the chat or on Home",
    )?;
    let lines = match &body {
        schema::FormAnswer::V0 { lines, .. } => lines.clone().unwrap_or_default(),
        schema::FormAnswer::V1 { .. } => String::new(),
    };
    let reply = AskReply::try_from(&serde_json::to_value(&body)?).map_err(ApiError::Invalid)?;
    let (out, detail) = answer_ask(&call.deps, id, &reply, &lines, &call.caller()).await?;
    Ok(ok(out)?.detail(detail))
}
