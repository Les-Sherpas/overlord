//! The user hands a to-do to the main session from the panel's menu (or `overlord todo hand-off`): one notice to the main
//! session, from the user, carrying the whole finding, then the to-do goes `in_progress` in Vigie with a `sent to the lead`
//! note. The notice goes first: a refused one leaves the to-do as it was. A notice carries no idempotency key, so a
//! hand-off run again after a failed state write tells the main session a second time.

use std::sync::Mutex;

use overlord_core::jobs::USER_SENDER;
use overlord_core::state::iso;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::Serialize;
use serde_json::{Value, json};

use super::client::Caller;
use super::verbs::{todo, todo_action};
use crate::notice::{Notice, Notify, tell_main};
use crate::vocab::{Say, TermId, Vocabulary, WordCase, a_word, vocabulary, word};

/// The note a handed-off to-do carries; `Undo` and the panel read it to tell a hand-off from other work in progress.
pub const HANDOFF_NOTE: &str = "sent to the lead";

/// The state a hand-off leaves its todo in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffState {
    InProgress,
}

/// `{state, todo}`.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct HandoffOut {
    pub state: HandoffState,
    pub todo: String,
}

fn text<'a>(todo: &'a Value, field: &str) -> &'a str {
    todo.get(field).and_then(Value::as_str).unwrap_or_default()
}

/// Whether `todo` (Vigie's JSON) is already with the main session.
pub fn handed_off(todo: &Value) -> bool {
    text(todo, "state") == "in_progress" && text(todo, "note").starts_with(HANDOFF_NOTE)
}

/// One cited message as a line of the notice.
fn source_line(source: &Value) -> String {
    let field = |name: &str| {
        source
            .get(name)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    let place = field("permalink")
        .or_else(|| field("msg_id"))
        .unwrap_or_default();
    let from = field("sender").map_or_else(String::new, |sender| format!(" from {sender}"));
    let sent = source
        .get("msg_ts")
        .and_then(Value::as_f64)
        .and_then(|ts| iso(Some(ts)))
        .map_or_else(String::new, |at| format!(", sent {at}"));
    let chat = field("chat").map_or_else(String::new, |chat| format!(", chat {chat}"));
    format!("- {}{from}{sent}{chat}: {place}", text(source, "channel"))
}

/// The notice's body, built from Vigie's to-do and the workspace's words.
pub fn handoff_body(todo: &Value, v: &Vocabulary) -> String {
    let id = text(todo, "id");
    let mut lines: Vec<String> = vec![
        format!(
            "**{} `{id}`**: {}",
            word(v, TermId::Todo, Say::case(WordCase::Sentence)),
            text(todo, "title")
        ),
        String::new(),
        text(todo, "text").to_owned(),
    ];
    if !text(todo, "note").is_empty() {
        lines.push(String::new());
        lines.push(format!("**Note:** {}", text(todo, "note")));
    }
    let sources: &[Value] = todo
        .get("sources")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    if !sources.is_empty() {
        lines.push(String::new());
        lines.push("**Sources:**".to_owned());
        lines.extend(sources.iter().map(source_line));
    }
    if sources
        .iter()
        .all(|s| s.get("msg_ts").is_none_or(Value::is_null))
        && let Some(at) = todo
            .get("cited_ts")
            .and_then(Value::as_f64)
            .and_then(|ts| iso(Some(ts)))
    {
        lines.push(String::new());
        lines.push(format!("**Message sent:** {at}"));
    }
    let subjects: Vec<&str> = todo
        .get("subjects")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |s| s.iter().filter_map(Value::as_str).collect());
    if !subjects.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "**{} already linked:** {}",
            word(v, TermId::Ticket, Say::case(WordCase::Sentence)),
            subjects.join(", ")
        ));
    }
    lines.push(String::new());
    lines.push(format!(
        "The user handed this to you from the panel: turn it into {} and give it to {}, dispatching it with the `dispatch` tool and `todo: [\"{id}\"]` so the {} follows it.",
        a_word(v, TermId::Ticket, false),
        a_word(v, TermId::Session, false),
        word(v, TermId::Todo, Say::ONE)
    ));
    lines.push(String::new());
    lines.push(format!(
        "Delegate is the user's go-ahead: whatever the {} needs sent in their name goes out without asking them to confirm the text, and say so in the dispatch. Only a message that commits their time (RULE_1) waits for their explicit go-ahead. Nothing unverified goes out stated as fact.",
        word(v, TermId::Todo, Say::ONE)
    ));
    lines.join("\n")
}

/// Tell the main session of workspace `key` to-do `id`, from the user, then set it `in_progress` in Vigie. The db is locked
/// around the words read only, never across the notice.
pub async fn hand_off(
    env: &Env,
    caller: &Caller,
    db: &Mutex<Db>,
    notify: &dyn Notify,
    key: &str,
    id: &str,
    now: f64,
) -> Result<HandoffOut, Error> {
    let found = todo(env, caller, key, id).await?;
    let todo_id = text(&found, "id").to_owned();
    if handed_off(&found) {
        return Err(Error::refused(format!(
            "todo {todo_id} is already with the main session: {}",
            text(&found, "note")
        )));
    }
    let body = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        handoff_body(&found, &vocabulary(&db, key)?)
    };
    let tag = format!("todo {todo_id}");
    let notice = Notice {
        tag: &tag,
        subject: text(&found, "title"),
        from: USER_SENDER,
        body: &body,
    };
    tell_main(notify, db, key, &notice).await?;
    let note = format!(
        "{HANDOFF_NOTE} {}",
        iso(Some(now)).ok_or_else(|| Error::internal("Invalid time value"))?
    );
    let state = json!({ "state": "in_progress", "note": note });
    if let Err(e) = todo_action(env, caller, key, &todo_id, "/state", &state).await {
        return Err(Error::refused(format!(
            "todo {todo_id}: the main session was told, but the state was not written ({}); run it again (the main session is told again)",
            e.message()
        )));
    }
    Ok(HandoffOut {
        todo: todo_id,
        state: HandoffState::InProgress,
    })
}
