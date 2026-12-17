//! A session's asks to the user:
//! - `overlord ask raise`, the hidden verb its `ask` tool calls: stdin one JSON request `{"call": <tool call id>,
//!   "html": <form>, "urgent": <reason, optional>}`, stdout `{"id": <ask id>}`. The ask is kept until the user answers it
//!   (`store::asks::raise_tool_ask`), under that tool call id; the workspace's main session, or a session holding an open
//!   ticket, proven, may raise one. `urgent` is one sentence saying why the user must act now.
//! - `overlord ask card`, the hidden verb the `card` tool calls: stdin `{"call": <tool call id>, "args": <the call's
//!   arguments>}`, stdout `{"id": <ask id, null for a display-only card>, "card": <the card as kept>}`
//!   (`store::asks::raise_card`). Any session, proven, may show a card; only the main session's may carry buttons.
//! - `ask show --id <id>` and `ask list`: an ask read back by that id, the one its `[ask <id>]` message names, so the
//!   main session knows which question an answer or a dismissal settles without guessing. The workspace's main session,
//!   the session that asked and the user read them; any other session is refused.

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, LeafKind, Output, Registry};
use crate::caller::{Caller, Gate, require_session};
use crate::store::asks::{
    AskLine, AskRecord, AskRow, CARD_GATE, asks_by_request, asks_of_session, raise_card,
    raise_tool_ask,
};
use crate::store::sessions::{find_session, main_name};

/// What the ask gate says to a caller that is no session.
const ASK_GATE: Gate = Gate {
    does: "asks the user",
    instead: "only a ticket's session or the main session asks the user",
};

async fn ask_raise(mut ctx: Ctx) -> Result<Output, Error> {
    let text = ctx.inputs.stdin_text()?;
    let request: Value = serde_json::from_str(&text)
        .map_err(|e| Error::refused(format!("ask raise: stdin is no JSON: {e}")))?;
    let field = |name: &str| request.get(name).and_then(Value::as_str).unwrap_or("");
    let (call, html) = (field("call").to_owned(), field("html").to_owned());
    let urgent = match request.get("urgent") {
        None | Some(Value::Null) => None,
        Some(Value::String(reason)) => Some(reason.clone()),
        Some(_) => {
            return Err(Error::refused(
                "ask raise: urgent is a reason string, or absent",
            ));
        }
    };
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &ASK_GATE, &k.caller)?;
    let id = raise_tool_ask(
        &k.db(),
        &k.key,
        &session,
        &call,
        &html,
        urgent.as_deref(),
        ctx.clock.now(),
    )?;
    Ok(Output::Json(json!({ "id": id })))
}

/// What the card gate says to a caller that is no session.
const SHOW_CARD_GATE: Gate = Gate {
    does: "shows cards in the chat",
    instead: CARD_GATE,
};

async fn ask_card(mut ctx: Ctx) -> Result<Output, Error> {
    let text = ctx.inputs.stdin_text()?;
    let request: Value = serde_json::from_str(&text)
        .map_err(|e| Error::refused(format!("ask card: stdin is no JSON: {e}")))?;
    let call = request.get("call").and_then(Value::as_str).unwrap_or("");
    let args = request
        .get("args")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::refused("ask card: stdin names no args object"))?;
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &SHOW_CARD_GATE, &k.caller)?;
    let raised = raise_card(&k.db(), &session, call, args, ctx.clock.now())?;
    Ok(Output::Json(
        json!({ "id": raised.id, "card": raised.card }),
    ))
}

/// Whose asks a caller reads: every ask of the workspace (the user, overlordd, the main session), or its own alone.
enum Reader {
    Workspace,
    Own(String),
}

fn reader(db: &Db, key: &str, caller: &Caller) -> Result<Reader, Error> {
    match caller.claimed_session() {
        None => Ok(Reader::Workspace),
        Some(session) if session == main_name(db, key)? => Ok(Reader::Workspace),
        Some(session) => Ok(Reader::Own(session)),
    }
}

impl Reader {
    fn reads(&self, db: &Db, key: &str, session: &str) -> Result<bool, Error> {
        Ok(match self {
            Reader::Own(own) => own == session,
            Reader::Workspace => find_session(db, session, Some(key))?.is_some(),
        })
    }

    fn name(&self) -> &str {
        match self {
            Reader::Own(own) => own,
            Reader::Workspace => "the user",
        }
    }
}

const READERS: &str = "only the main session, the session that asked and the user read an ask";

fn ask_show(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, id) = (ctx.db()?, ctx.key()?, ctx.required("id")?);
    let reader = reader(db, key, &ctx.caller())?;
    let rows = asks_by_request(db, id)?;
    let Some(owner) = rows.first().map(|row| row.session.clone()) else {
        return Err(Error::NotFound(format!(
            "no ask {}: an ask's id is its `ask` tool call's, as [ask <id>] names it",
            repr(id)
        )));
    };
    let mut readable = None;
    for row in rows {
        if reader.reads(db, key, &row.session)? {
            readable = Some(row);
            break;
        }
    }
    let row: AskRow = readable.ok_or_else(|| {
        Error::refused(format!(
            "{} is {owner}'s ask, not {}'s: {READERS}",
            repr(id),
            reader.name()
        ))
    })?;
    let record = AskRecord::from(row);
    Ok(Output::Json(
        serde_json::to_value(record).map_err(Error::internal)?,
    ))
}

fn ask_list(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let reader = reader(db, key, &ctx.caller())?;
    let session = match (ctx.args.str("session"), &reader) {
        (Some(session), _) => session.to_owned(),
        (None, Reader::Own(own)) => own.clone(),
        (None, Reader::Workspace) => ctx
            .caller()
            .claimed_session()
            .map_or_else(|| main_name(db, key), Ok)?,
    };
    if !reader.reads(db, key, &session)? {
        return Err(Error::refused(format!(
            "{session}'s asks are not {}'s to read: {READERS}",
            reader.name()
        )));
    }
    let limit = ctx.args.int("limit").unwrap_or(20).max(0);
    let lines: Vec<AskLine> = asks_of_session(db, &session, limit)?
        .iter()
        .map(AskLine::from)
        .collect();
    Ok(Output::Json(
        serde_json::to_value(lines).map_err(Error::internal)?,
    ))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("ask show", Handler::sync(|ctx| ask_show(&ctx)))?;
    registry.set("ask list", Handler::sync(|ctx| ask_list(&ctx)))?;
    registry.add_hidden(
        "ask raise",
        LeafKind::Keyed,
        "a session's ask, kept for the user until they answer it (stdin: {\"call\": …, \"html\": …, \"urgent\": <reason, optional>}; stdout: {\"id\": …})",
        Vec::new(),
        Handler::async_fn(ask_raise),
    )?;
    registry.add_hidden(
        "ask card",
        LeafKind::Keyed,
        "a session's action card, shown in the chat; the main session's with buttons kept until the user clicks one (stdin: {\"call\": …, \"args\": …}; stdout: {\"id\": …, \"card\": …})",
        Vec::new(),
        Handler::async_fn(ask_card),
    )
}
