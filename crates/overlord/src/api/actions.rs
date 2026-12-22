//! What overlordd's API does: prompt, steer or abort an rpc child, answer a child's `ask` form. Each takes its
//! validated input and returns the answer with the audit row's detail; the row itself is the dispatch's (`api::http`).

use axum::http::StatusCode;
use overlord_core::Error;
use overlord_core::jobs::USER_SENDER;
use overlord_core::json::{repr, stringify};
use serde_json::Value;

use super::ApiDeps;
use super::http::{ApiError, Caller};
use super::schema::{
    self, Aborted, Answered, AnsweredState, Delivered, Prompted, Removed, Steered, wire_name,
};
use crate::notice::{Notice, OVERLORD, tell};
use crate::rpc::agent_commands::{AgentCommand, QueuedMessageQueue};
use crate::store::asks::{
    AskKind, AskState, HandoffWake, ask_of, claim_user_answer, finish_handoff_dispatch,
    handoff_answer_sent, handoff_holder, reopen_ask, tool_answer_text, undelivered_ask,
};
use crate::store::sessions::find_session;
use crate::store::sessions::workspace_of_main;
use crate::vocab::{Say, TermId, vocabulary, word};
use overlord_node_proto::session::{AskReply, ImageContent, StreamingBehavior};

/// A main session takes its prompts, steers, aborts and form answers from the user's web session alone: the bearer token
/// is in a file any session on this host could read. 403 otherwise.
pub fn refuse_bearer_to_main(
    deps: &ApiDeps,
    session: &str,
    caller: &Caller,
) -> Result<(), ApiError> {
    if caller.from_web_session {
        return Ok(());
    }
    let db = deps.db();
    if let Some(key) = workspace_of_main(&db, session)? {
        let main = word(&vocabulary(&db, &key)?, TermId::MainSession, Say::ONE);
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            format!("the {main} takes prompts from the user's web session only"),
        ));
    }
    Ok(())
}

/// The session `name`, by its recorded name: an unknown one is 404.
pub fn rpc_session(deps: &ApiDeps, name: &str, project: Option<&str>) -> Result<String, ApiError> {
    match find_session(&deps.db(), name, project)? {
        Some(rec) => Ok(rec.name),
        None => Err(Error::NotFound(format!("no session {}", repr(name))).into()),
    }
}

/// What the audit row says of a prompt: its words, then how many pictures, never their bytes.
fn audit_detail(words: &[&str], images: usize) -> String {
    let note = match images {
        0 => String::new(),
        1 => "(+1 image)".to_owned(),
        n => format!("(+{n} images)"),
    };
    words
        .iter()
        .copied()
        .chain(std::iter::once(note.as_str()))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The body's images, as the agent takes them.
pub fn images_of(images: Option<Vec<schema::ImageContent>>) -> Vec<ImageContent> {
    images
        .into_iter()
        .flatten()
        .map(|i| ImageContent {
            mime_type: wire_name(&i.mime_type),
            data: i.data,
        })
        .collect()
}

/// `POST /sessions/:id/prompt`: the agent's `prompt`, answered once the agent admitted it; `streamingBehavior` queues
/// it into a running turn.
pub async fn prompt_session(
    deps: &ApiDeps,
    name: &str,
    message: &str,
    behavior: Option<StreamingBehavior>,
    images: &[ImageContent],
    caller: &Caller,
) -> Result<(Prompted, String), ApiError> {
    let session = rpc_session(deps, name, caller.project.as_deref())?;
    refuse_bearer_to_main(deps, &session, caller)?;
    deps.rpc.prompt(&session, message, behavior, images).await?;
    let tag = behavior.map(|b| format!("{}:", b.as_str()));
    let words: Vec<&str> = tag.as_deref().into_iter().chain([message]).collect();
    Ok((
        Prompted {
            session,
            prompted: true,
        },
        audit_detail(&words, images.len()),
    ))
}

/// `POST /sessions/:id/steer`: an idle child starts a turn on the text, a busy one takes it at its next step.
pub async fn steer_session(
    deps: &ApiDeps,
    name: &str,
    text: &str,
    images: &[ImageContent],
    caller: &Caller,
) -> Result<(Steered, String), ApiError> {
    let session = rpc_session(deps, name, caller.project.as_deref())?;
    refuse_bearer_to_main(deps, &session, caller)?;
    deps.rpc.steer(&session, text, images).await?;
    Ok((
        Steered {
            session,
            steered: true,
        },
        audit_detail(&[text], images.len()),
    ))
}

/// `POST /sessions/:id/abort`: the child's turn stops; the child itself keeps running.
pub async fn abort_session(
    deps: &ApiDeps,
    name: &str,
    caller: &Caller,
) -> Result<(Aborted, String), ApiError> {
    let session = rpc_session(deps, name, caller.project.as_deref())?;
    refuse_bearer_to_main(deps, &session, caller)?;
    deps.rpc.abort(&session).await?;
    Ok((
        Aborted {
            session,
            aborted: true,
        },
        String::new(),
    ))
}

/// `POST /sessions/:id/queued/deliver`: take one queued message out of its queue, then abort the running turn and send
/// it as the next prompt. The rest of the queue keeps its order behind it; `abort_and_prompt` leaves the queues alone,
/// so the clicked message cannot be delivered twice.
pub async fn deliver_queued(
    deps: &ApiDeps,
    name: &str,
    message: &str,
    queue: QueuedMessageQueue,
    caller: &Caller,
) -> Result<(Delivered, String), ApiError> {
    let session = rpc_session(deps, name, caller.project.as_deref())?;
    refuse_bearer_to_main(deps, &session, caller)?;
    let removed = deps
        .rpc
        .command(
            &session,
            &AgentCommand::RemoveQueuedMessage {
                message: message.to_owned(),
                queue,
            },
        )
        .await?;
    if removed.get("removed").and_then(Value::as_bool) != Some(true) {
        return Err(Error::refused(format!(
            "no queued {} message reads {}: the turn already took it",
            queue.as_str(),
            repr(message)
        ))
        .into());
    }
    // The agent hands a removed message's pictures back so its client can restore them with its text; they belong to
    // the prompt this now sends.
    let images: Vec<ImageContent> = removed
        .get("images")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|image| ImageContent::parse(image.clone()).ok())
        .collect();
    if let Err(error) = deps
        .rpc
        .command(
            &session,
            &AgentCommand::AbortAndPrompt {
                message: message.to_owned(),
                images: images.clone(),
            },
        )
        .await
    {
        // The message is out of the queue and the abort did not take (an agent without the command, a host that went
        // away): put it back where it was rather than lose what the user clicked.
        let _ = match queue {
            QueuedMessageQueue::Steering => deps.rpc.steer(&session, message, &images).await,
            QueuedMessageQueue::FollowUp => deps
                .rpc
                .command(
                    &session,
                    &AgentCommand::FollowUp {
                        message: message.to_owned(),
                        images,
                    },
                )
                .await
                .map(|_| ()),
        };
        return Err(error.into());
    }
    Ok((
        Delivered {
            session,
            delivered: true,
        },
        audit_detail(&[message], 0),
    ))
}

/// `POST /sessions/:id/queued/remove`: take one queued message out of its queue, without touching the turn. A message
/// the turn already took is `removed: false`, not a failure: its queue chip is gone either way.
pub async fn remove_queued(
    deps: &ApiDeps,
    name: &str,
    message: &str,
    queue: QueuedMessageQueue,
    caller: &Caller,
) -> Result<(Removed, String), ApiError> {
    let session = rpc_session(deps, name, caller.project.as_deref())?;
    refuse_bearer_to_main(deps, &session, caller)?;
    let answer = deps
        .rpc
        .command(
            &session,
            &AgentCommand::RemoveQueuedMessage {
                message: message.to_owned(),
                queue,
            },
        )
        .await?;
    let removed = answer.get("removed").and_then(Value::as_bool) == Some(true);
    Ok((Removed { session, removed }, audit_detail(&[message], 0)))
}

/// `POST /asks/:id/answer`: the form's values (or a cancellation) to the session that asked. Settled before the session
/// hears it, so a racing second answer is refused. A native form's answer goes to the child that raised it, and one
/// that never reached it reads `gone`; a `tool` ask's goes to the session that asked as a message (`lines`, the answers as the user
/// read them, above the data), and one that never reached it is pending again.
pub async fn answer_ask(
    deps: &ApiDeps,
    id: i64,
    reply: &AskReply,
    lines: &str,
    caller: &Caller,
) -> Result<(Answered, String), ApiError> {
    let Some(ask) = ask_of(&deps.db(), id)? else {
        return Err(Error::NotFound(format!("no ask {}", repr(&id.to_string()))).into());
    };
    refuse_bearer_to_main(deps, &ask.session, caller)?;
    if ask.state != AskState::Pending {
        return Err(Error::refused(format!("ask {} is {}", ask.id, ask.state.as_str())).into());
    }
    // A question's answer is checked before it settles: one that does not fit it (an unknown option, a missing decision,
    // a value of the wrong kind, a long note) leaves it open.
    let question_text = ask
        .question()
        .map(|q| {
            let data = match reply {
                AskReply::Data(data) => Some(data),
                AskReply::Cancelled => None,
            };
            crate::lenses::questions::answer_text(&q, data)
        })
        .transpose()?;
    let (state, answered, answer) = match reply {
        AskReply::Data(data) => (
            AskState::Answered,
            AnsweredState::Answered,
            Some(stringify(&Value::Object(data.clone()))),
        ),
        AskReply::Cancelled => (AskState::Cancelled, AnsweredState::Cancelled, None),
    };
    let by = if caller.from_web_session {
        USER_SENDER
    } else {
        "api token"
    };
    let claimed = claim_user_answer(&deps.db(), &ask, state, answer.as_deref(), by, deps.now())?;
    let Some(handoff) = claimed else {
        return Err(Error::refused(format!(
            "ask {} changed or is no longer pending; refresh it before answering",
            ask.id
        ))
        .into());
    };
    let mut dispatch = handoff.then(|| HandoffDispatch {
        deps,
        id: ask.id,
        active: true,
    });
    if ask.kind != AskKind::Form {
        let data = match reply {
            AskReply::Data(data) => Some(Value::Object(data.clone())),
            AskReply::Cancelled => None,
        };
        let text =
            question_text.unwrap_or_else(|| tool_answer_text(&ask.request, data.as_ref(), lines));
        if let Err(e) = deps.rpc.steer(&ask.session, &text, &[]).await {
            reopen_ask(&deps.db(), ask.id, deps.now())?;
            if let Some(dispatch) = dispatch.as_mut() {
                dispatch.active = false;
            }
            return Err(e.into());
        }
        if let Some(dispatch) = dispatch.as_mut() {
            let holder = {
                let db = deps.db();
                db.atomically(|| -> Result<_, Error> {
                    if !handoff_answer_sent(&db, ask.id, deps.now())? {
                        return Err(Error::refused(format!(
                            "Main's transport accepted the answer to Q{}, but it was not recorded because the handoff ended during delivery",
                            ask.id
                        )));
                    }
                    handoff_holder(&db, ask.id)
                })?
            };
            let wake = if let Some((slug, holder)) = holder {
                match wake_handoff_holder(deps, ask.id, state, &slug, &holder).await {
                    Ok(()) => HandoffWake::Accepted,
                    Err(e) => {
                        tracing::warn!(ask = ask.id, error = %e.message(), "could not wake question's ticket holder");
                        HandoffWake::Unconfirmed
                    }
                }
            } else {
                HandoffWake::Unconfirmed
            };
            finish_handoff_dispatch(&deps.db(), ask.id, wake, deps.now())?;
            dispatch.active = false;
        }
        return Ok((
            Answered {
                id: ask.id,
                state: answered,
            },
            state.as_str().to_owned(),
        ));
    }
    let pid = u32::try_from(ask.pid).unwrap_or(0);
    if let Err(e) = deps
        .rpc
        .answer(&ask.session, pid, &ask.request, reply)
        .await
    {
        undelivered_ask(&deps.db(), ask.id, deps.now())?;
        return Err(e.into());
    }
    Ok((
        Answered {
            id: ask.id,
            state: answered,
        },
        state.as_str().to_owned(),
    ))
}

/// Drop the hold if the request is cancelled while waiting on transport. Daemon restart also retires these claims.
struct HandoffDispatch<'a> {
    deps: &'a ApiDeps,
    id: i64,
    active: bool,
}

impl Drop for HandoffDispatch<'_> {
    fn drop(&mut self) {
        if self.active
            && let Err(e) = finish_handoff_dispatch(
                &self.deps.db(),
                self.id,
                HandoffWake::Unconfirmed,
                self.deps.now(),
            )
        {
            tracing::warn!(ask = self.id, error = %e.message(), "could not abandon interrupted handoff dispatch");
        }
    }
}

async fn wake_handoff_holder(
    deps: &ApiDeps,
    id: i64,
    state: AskState,
    slug: &str,
    holder: &str,
) -> Result<(), Error> {
    let action = if state == AskState::Answered {
        "answered"
    } else {
        "dismissed"
    };
    // Only the main session receives the user's words or authorization.
    tell(
        deps.swarm.notify.as_ref(),
        holder,
        &Notice {
            tag: slug,
            subject: &format!("Main session's question Q{id} {action}"),
            from: OVERLORD,
            body: "The linked wait ended. The main session received the result and will relay any details you need. When the ticket is done, close it with `subject_close`; it won't close automatically.",
        },
    )
    .await
}
