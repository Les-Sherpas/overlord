//! The reply path of `overlord node send`: the node session's final assistant message of the turn the send started,
//! delivered to the session that sent it as one notice ([`crate::notice`], over omp's IRC) naming the node session.
//!
//! The turn is the one the prompt joins: a session idle starts a run with it, a session mid-run takes it as a
//! follow-up inside the run it is in (omp's agent loop picks follow-ups up before it ends the run). A run that ends
//! before the prompt reaches the agent is an earlier turn's, so the reply waits for the user message carrying the
//! prompt's text; the first `agent_end` after it ends that turn, and the reply is the last assistant message the agent
//! wrote between the two.
//!
//! Pending replies live in a task per send on overlordd's runtime, not the verb's. Restarting overlordd drops them
//! (the node session still answers in its own chat). If the child stops before its turn ends, the sender gets a notice
//! saying the turn's end was never seen.

use std::sync::Arc;

use overlord_core::Error;
use overlord_node_proto::session::StreamingBehavior;
use serde_json::{Map, Value};
use tokio::runtime::Handle;

use crate::notice::{Notice, Notify, tell};
use crate::rpc::backend::{Backend, WatchStream};
use crate::rpc::watch::WatchFrame;

/// The most bytes of a node session's answer one reply carries: a message to a session stays a message, and a
/// transcript is read where it is. A longer answer is cut at a character boundary, with a note.
pub const REPLY_MAX_BYTES: usize = 16 * 1024;

/// How long a send waits for the turn its prompt starts to end: past it the sender is told the end was not seen,
/// so a reply never stays pending for good (a prompt the node never echoes, a turn that never ends).
pub const REPLY_WAIT: std::time::Duration = std::time::Duration::from_secs(3600);

/// The `tag` of a reply's notice.
pub const REPLY_TAG: &str = "node-reply";

/// How a message reaches a node session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// A prompt queued after the session's turn; `reply_to` is the session its turn's answer goes to, none for no reply.
    Prompt { reply_to: Option<String> },
    /// One of overlordd's notices: it starts no turn, so it has no reply.
    Notice,
}

/// The session a send's reply goes to: `explicit` (`--reply-to`), else the calling session `caller`; none when
/// neither exists (a human's shell). A blank `explicit` is refused.
pub fn reply_target(explicit: Option<&str>, caller: Option<&str>) -> Result<Option<String>, Error> {
    match explicit.map(str::trim) {
        Some("") => Err(Error::refused("--reply-to names no session")),
        Some(name) => Ok(Some(name.to_owned())),
        None => Ok(caller.map(str::to_owned)),
    }
}

/// Send `text` to `session` as `delivery` says; for a prompt with a `reply_to`, the answer of the turn it starts is
/// delivered to that session through `notify`, on `reply_runtime`. A send with no reply needs no runtime handle.
/// The watch opens before the prompt goes, so the turn's events cannot be missed; a refusal of either returns before
/// anything is pending.
pub async fn send(
    host: &dyn Backend,
    notify: Arc<dyn Notify>,
    session: &str,
    text: &str,
    delivery: Delivery,
    reply_runtime: Option<&Handle>,
) -> Result<(), Error> {
    send_waiting(
        host,
        notify,
        session,
        text,
        delivery,
        reply_runtime,
        REPLY_WAIT,
    )
    .await
}

/// [`send`], waiting at most `wait` for the turn's end.
pub async fn send_waiting(
    host: &dyn Backend,
    notify: Arc<dyn Notify>,
    session: &str,
    text: &str,
    delivery: Delivery,
    reply_runtime: Option<&Handle>,
    wait: std::time::Duration,
) -> Result<(), Error> {
    let reply_to = match delivery {
        Delivery::Notice => return host.notify(session, text).await,
        Delivery::Prompt { reply_to } => reply_to,
    };
    let Some(reply_to) = reply_to else {
        return host
            .prompt(session, text, Some(StreamingBehavior::FollowUp), &[])
            .await;
    };
    let runtime = reply_runtime.ok_or_else(|| {
        Error::Unavailable("node send needs overlordd's runtime to deliver a reply".to_owned())
    })?;
    let watch = host.watch(session, None).await?;
    host.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])
        .await?;
    let (session, prompt) = (session.to_owned(), text.to_owned());
    // Detach from the verb; the daemon runtime owns this watch until the turn ends or the wait expires.
    drop(runtime.spawn(async move {
        forward_reply(watch, notify.as_ref(), &session, &reply_to, &prompt, wait).await;
    }));
    Ok(())
}

/// Read `watch` past the user message whose text is `prompt` up to the next `agent_end`, then tell `reply_to` what
/// `session` answered; an `agent_end` before that message is an earlier turn's and is skipped. When the stream ends,
/// or `wait` passes, first, tell it the turn's end was not seen. Returns after one notice.
pub async fn forward_reply(
    mut watch: WatchStream,
    notify: &dyn Notify,
    session: &str,
    reply_to: &str,
    prompt: &str,
    wait: std::time::Duration,
) {
    let deadline = tokio::time::Instant::now() + wait;
    let prompt = prompt.trim();
    let carries_prompt =
        |message: &Value| message_text(message, "user").is_some_and(|text| text.trim() == prompt);
    let mut seen_prompt = false;
    let mut last_assistant: Option<String> = None;
    let ended: Result<Option<String>, String> = loop {
        let Ok(frame) = tokio::time::timeout_at(deadline, watch.next()).await else {
            break Err(format!(
                "no end of that turn within {} min",
                wait.as_secs() / 60
            ));
        };
        match frame {
            Some(WatchFrame::Event { event, .. }) => match event_type(&event) {
                Some("message_start" | "message_end") => {
                    let Some(message) = event.get("message") else {
                        continue;
                    };
                    if carries_prompt(message) {
                        seen_prompt = true;
                        last_assistant = None;
                    } else if let Some(text) = assistant_text(message).filter(|_| seen_prompt) {
                        last_assistant = Some(text);
                    }
                }
                Some("agent_end") => {
                    let messages = event
                        .get("messages")
                        .and_then(Value::as_array)
                        .map_or(&[][..], Vec::as_slice);
                    // The run's own messages, when it carries them: those after the prompt's.
                    let after_prompt = messages
                        .iter()
                        .rposition(&carries_prompt)
                        .and_then(|at| messages.get(at + 1..));
                    if !seen_prompt && after_prompt.is_none() {
                        continue;
                    }
                    let final_message =
                        after_prompt.and_then(|tail| tail.iter().rev().find_map(assistant_text));
                    break Ok(final_message.or(last_assistant));
                }
                _ => {}
            },
            Some(WatchFrame::Hello { .. }) => {}
            Some(WatchFrame::Reset { reason }) => break Err(reason),
            None => break Err("its watch closed".to_owned()),
        }
    };
    let (subject, body) = match ended {
        Ok(Some(text)) => (format!("{session} answered"), cut(&text, session)),
        Ok(None) => (
            format!("{session} ended its turn"),
            "It wrote no final message: read its chat.".to_owned(),
        ),
        Err(why) => (
            format!("{session}'s turn end was not seen"),
            format!(
                "{why}: the message you sent may still be answered in {session}'s own chat; no reply will come here."
            ),
        ),
    };
    let notice = Notice {
        tag: REPLY_TAG,
        subject: &subject,
        from: session,
        body: &body,
    };
    if let Err(e) = tell(notify, reply_to, &notice).await {
        tracing::warn!(
            "node send: {session}'s reply to {reply_to} not delivered: {}",
            e.message()
        );
    }
}

fn event_type(event: &Map<String, Value>) -> Option<&str> {
    event.get("type").and_then(Value::as_str)
}

/// The text of an assistant `message`; `None` for another role or a message with no text.
fn assistant_text(message: &Value) -> Option<String> {
    message_text(message, "assistant")
}

/// The text of a `message` of `role` (a string, or its `text` blocks joined by line breaks); `None` for another role
/// or a message with no text.
fn message_text(message: &Value, role: &str) -> Option<String> {
    if message.get("role").and_then(Value::as_str) != Some(role) {
        return None;
    }
    let text = match message.get("content")? {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

/// `text` within [`REPLY_MAX_BYTES`]; past it, its start and a note saying how much was cut and where the rest is.
fn cut(text: &str, session: &str) -> String {
    if text.len() <= REPLY_MAX_BYTES {
        return text.to_owned();
    }
    let mut end = REPLY_MAX_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n\n[cut: {} of {} bytes shown; read the rest in {session}'s transcript (its own chat)]",
        text.get(..end).unwrap_or_default(),
        end,
        text.len()
    )
}
