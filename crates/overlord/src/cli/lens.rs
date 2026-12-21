//! `lens set|remove|list`: lenses ([`crate::lenses::store`]), HTML drawn by the dashboard or by one session's chat. The
//! main session and the user set any; a worker or documentalist session sets a dashboard lens while its role's switch is
//! on, and any session a lens in its own chat; any session reads them. A new or changed refresh script awaits the main
//! session's review, exactly as a custom condition does (`conditions::review`). A lens may carry `actions`: controls
//! the host draws for visual interaction ([`crate::lenses::actions`]); a question to decide is `question`.

use overlord_core::Error;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::caller::{Gate, require_session};
use crate::lenses::actions::parse_controls;
use crate::lenses::store::{
    self, EVERY_DEFAULT_S, Filter, LensPlacement, NewLens, NewScript, check_writer, parse_every,
};

const GATE: Gate = Gate {
    does: "sets lenses",
    instead: "only a session of the workspace, or the user, sets them",
};

/// Who writes a lens of `placement` shown to `target`: the proven session allowed to, else the user (a caller with no
/// session, who may name any chat).
fn writer(k: &Keyed, placement: LensPlacement, target: Option<&str>) -> Result<String, Error> {
    if k.caller.claimed_session().is_none() {
        return Ok("user".to_owned());
    }
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    check_writer(&k.db(), &k.key, &session, placement, target)?;
    Ok(session)
}

/// The chat a call names, else the caller's own: a chat lens always has one.
fn chat_of(k: &Keyed, named: Option<&str>) -> Result<String, Error> {
    match (named, k.caller.claimed_session()) {
        (Some(session), _) => Ok(session.to_owned()),
        (None, Some(own)) => Ok(own),
        (None, None) => Err(Error::refused("a chat lens names its chat: give `session`")),
    }
}

async fn lens_set(mut ctx: Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?.to_owned();
    let title = ctx.required("title")?.to_owned();
    let placement = LensPlacement::parse(ctx.args.str("placement").unwrap_or("dashboard"))?;
    let named = ctx.args.str("session").map(str::to_owned);
    if placement == LensPlacement::Dashboard && named.is_some() {
        return Err(Error::refused(
            "`session` names the chat of a chat lens: drop it, or set `placement` chat",
        ));
    }
    let body = ctx.args.str("body").map(str::to_owned);
    let template = ctx.args.str("template").map(str::to_owned);
    let fields: Option<Value> = match ctx.args.str("fields") {
        None => None,
        Some(text) => Some(serde_json::from_str(text).map_err(|e| {
            Error::refused(format!(
                "`fields` is a JSON object of the template's fields: {e}"
            ))
        })?),
    };
    let fields = match &fields {
        None => None,
        Some(Value::Object(map)) => Some(map),
        Some(_) => {
            return Err(Error::refused(
                "`fields` is a JSON object of the template's fields",
            ));
        }
    };
    let actions = match ctx.args.str("actions") {
        None => Vec::new(),
        Some(text) => parse_controls(text)?,
    };
    let script = ctx
        .args
        .str("script")
        .map(|s| store::with_interpreter_line(s).into_owned());
    let description = ctx.args.str("description").unwrap_or("").to_owned();
    let every_s = match ctx
        .args
        .str("every")
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        None => EVERY_DEFAULT_S,
        Some(every) => parse_every(every)?,
    };
    if script.is_none() && (ctx.args.str("every").is_some() || !description.is_empty()) {
        return Err(Error::refused(
            "`every` and `description` go with a `script`: drop them, or give the script",
        ));
    }
    let ctx_shell = ctx.args.flag("shell");
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let session = match placement {
        LensPlacement::Chat => Some(chat_of(&k, named.as_deref())?),
        LensPlacement::Dashboard => None,
    };
    let by = writer(&k, placement, session.as_deref())?;
    let lens = NewLens {
        actions: &actions,
        id: &id,
        title: &title,
        placement,
        session: session.as_deref(),
        body: body.as_deref(),
        template: template.as_deref(),
        fields,
        script: script.as_deref().map(|script| NewScript {
            script,
            description: &description,
            every_s,
            shell: ctx_shell,
        }),
    };
    let pending = store::set(&k.db(), &k.key, &lens, &by, now)?;
    let shown = {
        let db = k.db();
        let row = store::get(&db, &k.key, &id)?
            .ok_or_else(|| Error::internal(format!("lens {id} vanished after it was set")))?;
        store::lens(&db, &k.key, row)?
    };
    let notes = shown
        .html
        .as_deref()
        .map_or_else(Vec::new, store::lint_notes);
    // The panel draws every chat lens in its chat (anchored at its `lens_set` call, else at its first set time) and
    // every dashboard lens on the Dashboard: the note names where.
    let place = match &shown.session {
        Some(chat) => format!("in the chat of {chat}"),
        None => "on the Dashboard".to_owned(),
    };
    let note = if pending {
        format!(
            "the lens shows {place} with its body until the main session accepts its script; `lens_list` shows the verdict"
        )
    } else {
        format!("the lens is shown {place}")
    };
    let note = if shown.actions.is_empty() {
        note
    } else {
        format!(
            "{note}; the user's press of a button reaches you as `[lens {id}] the user pressed …` with the inputs"
        )
    };
    Ok(Output::Json(
        json!({ "lens": shown, "note": note, "style_notes": notes }),
    ))
}

async fn lens_remove(mut ctx: Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?.to_owned();
    let k = Keyed::of(&mut ctx)?;
    let Some(row) = store::get(&k.db(), &k.key, &id)? else {
        return Err(Error::refused(format!(
            "no lens `{id}`: `lens_list` lists them"
        )));
    };
    writer(&k, row.placement, row.session.as_deref())?;
    store::remove(&k.db(), &k.key, &id, ctx.now)?;
    Ok(Output::Json(json!({ "removed": id })))
}

fn lens_list(ctx: &Ctx) -> Result<Output, Error> {
    let placement = ctx
        .args
        .str("placement")
        .map(LensPlacement::parse)
        .transpose()?;
    let shown = store::lenses(
        ctx.db()?,
        ctx.key()?,
        Filter {
            placement,
            session: ctx.args.str("session"),
        },
    )?;
    let templates: Vec<Value> = crate::lenses::templates::TEMPLATES
        .iter()
        .map(|t| json!({ "name": t.name, "about": t.about, "fields": t.fields }))
        .collect();
    Ok(Output::Json(
        json!({ "lenses": shown.lenses, "templates": templates }),
    ))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("lens set", Handler::async_fn(lens_set))?;
    registry.set("lens remove", Handler::async_fn(lens_remove))?;
    registry.set("lens list", Handler::sync(|ctx| lens_list(&ctx)))?;
    Ok(())
}
