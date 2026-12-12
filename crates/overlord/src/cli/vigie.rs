//! The `todo`, `scout` and `notify` verbs: Vigie holds the to-dos, so each leaf runs on Vigie (`vigie::verbs::forward`,
//! `POST /v1/verb`) after the gates of Overlord's side, and refuses while Vigie is off. The five that need Overlord's
//! own knowledge run here and call Vigie's routes: `todo state` (the main session closes a to-do it recorded), `todo
//! link|unlink` (the ticket is Overlord's), `todo hand-off` (the notice to the main session is Overlord's).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::api::auth::audit::{AuditEntry, audit};
use crate::caller::{Caller, Gate, require_main, require_main_or_user, require_user};
use crate::notice::RpcNotify;
use crate::store::tickets::record_of;
use crate::vigie::client::Caller as VigieCaller;
use crate::vigie::{handoff, verbs};

/// What every to-do gate tells a session it refuses: a finding goes to the main session, never onto the list.
const TO_MAIN: &str =
    "a finding worth a todo goes to the main session, which adds it with its `todo_add` tool";

const ADD: Gate = Gate {
    does: "creates todos",
    instead: TO_MAIN,
};

const LEVEL: Gate = Gate {
    does: "sets todo levels",
    instead: TO_MAIN,
};

const PANEL: Gate = Gate {
    does: "records a todo with no message (source panel)",
    instead: "a session's todo cites the messages it rests on: --from channel=slack;id=C0123ABCD:1765012345.123456;permalink=https://acme.slack.com/archives/C0123ABCD/p1765012345123456",
};

const CLOSE: Gate = Gate {
    does: "closes the todos it recorded (`todo_state`)",
    instead: "any other change of a todo's state is the user's, on their panel",
};

const ADD_SOURCE: Gate = Gate {
    does: "adds scout sources",
    instead: "message the main session the source to add",
};

const REMOVE_SOURCE: Gate = Gate {
    does: "removes scout sources",
    instead: "message the main session the source to remove",
};

/// A keyed verb's parts, moved out of its `Ctx`: the db behind the lock the gates take.
struct Keyed {
    db: Arc<Mutex<Db>>,
    key: String,
    caller: Caller,
}

impl Keyed {
    fn of(ctx: &mut Ctx) -> Result<Keyed, Error> {
        let db = ctx.take_db()?;
        let key = ctx.key()?.to_owned();
        Ok(Keyed {
            db: Arc::new(Mutex::new(db)),
            key,
            caller: ctx.caller(),
        })
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The gates a verb Vigie runs passes on Overlord's side first, so a refusal names the session that may: creating a
/// to-do, changing a to-do's level, adding or removing a scout source.
pub(super) fn gate_forwarded(ctx: &mut Ctx, path: &str) -> Result<(), Error> {
    match path {
        "todo add" => {
            let panel = ctx.args.str("source") == Some("panel");
            let k = Keyed::of(ctx)?;
            if panel {
                require_user(&k.db(), &k.key, &PANEL, &k.caller)
            } else {
                require_main(&k.db, &k.key, &ADD, &k.caller).map(drop)
            }
        }
        "todo set-level" => {
            let k = Keyed::of(ctx)?;
            require_main(&k.db, &k.key, &LEVEL, &k.caller).map(drop)
        }
        "scout add" | "scout remove" => {
            let gate = if path == "scout add" {
                &ADD_SOURCE
            } else {
                &REMOVE_SOURCE
            };
            let k = Keyed::of(ctx)?;
            require_main_or_user(&k.db, &k.key, gate, &k.caller).map(drop)
        }
        _ => Ok(()),
    }
}

/// The refusal of a to-do another caller recorded.
fn not_yours(id: &str, recorded_by: Option<&str>, main: &str) -> Error {
    Error::refused(format!(
        "todo {id} was recorded by {}, not by you ({main}): {}",
        recorded_by.unwrap_or("the user or a scout"),
        CLOSE.instead
    ))
}

/// The main session closes a to-do it recorded: its `recorded_by` checked, then `POST /v1/todos/{id}/state`; audited
/// as `todo.state`.
async fn state(mut ctx: Ctx) -> Result<Output, Error> {
    let caller = verbs::caller_in(&ctx)?;
    let k = Keyed::of(&mut ctx)?;
    let id = ctx.required("id")?;
    let state = ctx.required("state")?;
    let note = ctx.required("note")?;
    let closed = close_recorded(&ctx.env, &k, &caller, id, state, note).await;
    let (outcome, detail) = match &closed {
        Ok(_) => ("ok", state.to_owned()),
        Err(e) if e.is_refusal() => ("refused", e.to_string()),
        Err(e) => ("error", e.to_string()),
    };
    audit(
        &k.db(),
        &AuditEntry {
            subject: Some(
                k.caller
                    .claimed_session()
                    .map_or_else(|| USER_PRINCIPAL.to_owned(), |s| format!("session:{s}")),
            ),
            verb: "todo.state".to_owned(),
            target: Some(format!("todo {id}")),
            ip: None,
            outcome,
            detail: Some(detail),
        },
        ctx.now,
    );
    Ok(Output::Json(closed?))
}

async fn close_recorded(
    env: &Env,
    k: &Keyed,
    caller: &VigieCaller,
    id: &str,
    state: &str,
    note: &str,
) -> Result<Value, Error> {
    let main = require_main(&k.db, &k.key, &CLOSE, &k.caller)?;
    let found = verbs::todo(env, caller, &k.key, id).await?;
    let found_id = found.get("id").and_then(Value::as_str).unwrap_or(id);
    let recorded_by = found.get("recorded_by").and_then(Value::as_str);
    if recorded_by != Some(main.as_str()) {
        return Err(not_yours(found_id, recorded_by, &main));
    }
    let body = json!({ "state": state, "note": note });
    verbs::todo_action(env, caller, &k.key, found_id, "/state", &body).await
}

/// `todo link`: the ticket is checked here, the link written to `POST /v1/todos/{id}/link`, the to-do after it printed.
async fn link(ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.required("slug")?;
    let closed_ts = record_of(ctx.db()?, ctx.key()?, slug)?.closed_ts;
    let body = json!({ "workspace": ctx.key()?, "slug": slug, "closed_ts": closed_ts });
    let caller = verbs::caller_in(&ctx)?;
    let todo = verbs::todo_action(
        &ctx.env,
        &caller,
        ctx.key()?,
        ctx.required("id")?,
        "/link",
        &body,
    )
    .await?;
    Ok(Output::Json(todo))
}

async fn unlink(ctx: Ctx) -> Result<Output, Error> {
    let body = json!({ "workspace": ctx.key()?, "slug": ctx.required("slug")? });
    let caller = verbs::caller_in(&ctx)?;
    let todo = verbs::todo_action(
        &ctx.env,
        &caller,
        ctx.key()?,
        ctx.required("id")?,
        "/unlink",
        &body,
    )
    .await?;
    Ok(Output::Json(todo))
}

/// `todo hand-off`: the notice to the main session, then the to-do in progress in Vigie.
async fn hand_off(mut ctx: Ctx) -> Result<Output, Error> {
    let caller = verbs::caller_in(&ctx)?;
    let id = ctx.required("id")?.to_owned();
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let out = handoff::hand_off(&ctx.env, &caller, &k.db, &notify, &k.key, &id, ctx.now).await?;
    Ok(Output::Json(serde_json::to_value(out)?))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    for path in verbs::FORWARDED {
        registry.set(
            path,
            Handler::async_fn(move |ctx| verbs::forward(ctx, path)),
        )?;
    }
    registry.set("todo state", Handler::async_fn(state))?;
    registry.set("todo link", Handler::async_fn(link))?;
    registry.set("todo unlink", Handler::async_fn(unlink))?;
    registry.set("todo hand-off", Handler::async_fn(hand_off))?;
    Ok(())
}
