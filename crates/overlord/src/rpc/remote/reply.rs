//! The reply path of `overlord node send`: the node session's final assistant message of the turn the send started,
//! delivered to the session that sent it as one notice ([`crate::notice`], over omp's IRC) naming the node session.
//!
//! The turn is the one the prompt joins: a session idle starts a run with it, a session mid-run takes it as a
//! follow-up inside the run it is in (omp's agent loop picks follow-ups up before it ends the run). Either way the
//! first `agent_end` after the prompt went is the end of that turn, and the reply is the last assistant message the
//! agent wrote up to it.
//!
//! Pending replies live in a task per send, inside overlordd: a restart of overlordd drops them (the node session
//! still answers in its own chat, and the sender is told nothing), and so does a session whose child stops before
//! its turn ends: the sender then gets a notice saying the turn's end was never seen, never silence.

use std::sync::Arc;

use overlord_core::Error;
use overlord_node_proto::session::StreamingBehavior;
use serde_json::{Map, Value};

use crate::notice::{Notice, Notify, tell};
use crate::rpc::backend::{Backend, WatchStream};
use crate::rpc::watch::WatchFrame;

/// The most bytes of a node session's answer one reply carries: a message to a session stays a message, and a
/// transcript is read where it is. A longer answer is cut at a character boundary, with a note.
pub const REPLY_MAX_BYTES: usize = 16 * 1024;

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
/// delivered to that session through `notify` (once; see the module doc). The watch opens before the prompt goes, so
/// the turn's events cannot be missed; a refusal of either returns before anything is pending.
pub async fn send(
    host: &dyn Backend,
    notify: Arc<dyn Notify>,
    session: &str,
    text: &str,
    delivery: Delivery,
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
    let watch = host.watch(session, None).await?;
    host.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])
        .await?;
    let session = session.to_owned();
    tokio::spawn(async move {
        forward_reply(watch, notify.as_ref(), &session, &reply_to).await;
    });
    Ok(())
}

/// Read `watch` up to the first `agent_end`, then tell `reply_to` what `session` answered; when the stream ends
/// first, tell it the turn's end was not seen. Returns after one notice.
pub async fn forward_reply(
    mut watch: WatchStream,
    notify: &dyn Notify,
    session: &str,
    reply_to: &str,
) {
    let mut last_assistant: Option<String> = None;
    let ended: Result<Option<String>, String> = loop {
        match watch.next().await {
            Some(WatchFrame::Event { event, .. }) => match event_type(&event) {
                Some("message_end") => {
                    if let Some(text) = event.get("message").and_then(assistant_text) {
                        last_assistant = Some(text);
                    }
                }
                Some("agent_end") => {
                    let final_message = event
                        .get("messages")
                        .and_then(Value::as_array)
                        .and_then(|messages| messages.iter().rev().find_map(assistant_text));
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

/// The text of an assistant `message` (a string, or its `text` blocks joined by line breaks); `None` for another
/// role or a message with no text.
fn assistant_text(message: &Value) -> Option<String> {
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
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
