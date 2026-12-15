//! `overlord rule list|show|set|clear`, the session rules a workspace renders and the main session's (or the user's)
//! amendments to them. Under the light ticket model the rules are the brief's alone (`swarm::rule_store`); the API
//! edits the same layer, of any part, through `/api/parts/{id}/rules` (`api::routes::prompts`).

use std::sync::Arc;

use overlord_core::Error;
use serde_json::{Map, Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::caller::{Gate, proven_spawned, require_main_or_user};
use crate::swarm::Swarm;
use crate::swarm::brief_notice::brief_version;
use crate::swarm::rebrief::{RebriefOut, rebrief_after};
use crate::swarm::rule_store::{
    RuleState, SetRule, clear_rule, rule_states, rule_values, set_rule,
};

const MAIN_ONLY: Gate = Gate {
    does: "sets a session rule",
    instead: "message the main session the rule you need",
};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("rule list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("rule show", Handler::sync(|ctx| show(&ctx)))?;
    registry.set("rule set", Handler::async_fn(set))?;
    registry.set("rule clear", Handler::async_fn(clear))
}

/// One rule as `list` prints it: whether this workspace amended or added it, whether the repo moved under it, and an
/// amendment's text. Keys in their printed order.
fn rule_row(r: &RuleState) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("added".to_owned(), r.added().into());
    row.insert("amended".to_owned(), r.amended().into());
    row.insert("base_moved".to_owned(), r.base_moved.into());
    row.insert("file".to_owned(), r.file.clone().into());
    row.insert("id".to_owned(), r.id.clone().into());
    if let Some(text) = &r.amendment {
        row.insert("text".to_owned(), text.clone().into());
    }
    row
}

fn list(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let rules: Vec<Map<String, Value>> = rule_states(db, key)?.iter().map(rule_row).collect();
    Ok(Output::Json(json!({
        "rules": rules,
        "version": brief_version(db, key)?,
    })))
}

/// The text a session reads for `id`: this workspace's amendment, else the repo's rule, rendered with this workspace's
/// values (the session a stand-in named `Session`). With `--raw`, the template as written: what `set` takes.
fn show(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, id) = (ctx.db()?, ctx.key()?, ctx.required("id")?);
    let raw = ctx.args.flag("raw");
    let rule = rule_states(db, key)?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| {
            Error::refused(format!(
                "`{id}` is no rule; the `rule_list` tool shows them"
            ))
        })?;
    let text = if raw {
        rule.template().to_owned()
    } else {
        rule.rendered(&rule_values(db, key)?)?
    };
    let mut row = rule_row(&rule);
    row.insert("raw".to_owned(), raw.into());
    row.insert("text".to_owned(), text.into());
    Ok(Output::Json(Value::Object(row)))
}

/// The keyed verb's db, proven to be run by the main session or the user, moved into the swarm a rebrief runs on.
fn main_swarm(ctx: &mut Ctx) -> Result<(Swarm, String), Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    let s = Swarm::of(db, &ctx.env, Arc::clone(&ctx.clock), ctx.rpc()?)?;
    require_main_or_user(&s.db, &key, &MAIN_ONLY, &ctx.caller())?;
    Ok((s, key))
}

/// Who a rule write is by, as the worker part's revision records it: the main session's name, else the user.
fn writer(ctx: &Ctx) -> String {
    proven_spawned(&ctx.caller()).unwrap_or_else(|| "user".to_owned())
}

/// What a write prints: `written`, then the rebrief's fields.
fn written(written: Value, out: RebriefOut) -> Result<Output, Error> {
    let mut map = Map::new();
    map.insert("written".to_owned(), written);
    if let Value::Object(rest) = serde_json::to_value(out).map_err(Error::internal)? {
        map.extend(rest);
    }
    Ok(Output::Json(Value::Object(map)))
}

async fn set(mut ctx: Ctx) -> Result<Output, Error> {
    let (s, key) = main_swarm(&mut ctx)?;
    let (id, text) = (ctx.required("id")?, ctx.required("text")?);
    let added = ctx.args.flag("new");
    let now = ctx.now;
    let by = writer(&ctx);
    let (a, out) = rebrief_after(&s, &key, |db| {
        set_rule(
            db,
            &key,
            &SetRule {
                id,
                text,
                added,
                now,
                by: &by,
            },
        )
    })
    .await?;
    written(serde_json::to_value(a).map_err(Error::internal)?, out)
}

async fn clear(mut ctx: Ctx) -> Result<Output, Error> {
    let (s, key) = main_swarm(&mut ctx)?;
    let id = ctx.required("id")?;
    let by = writer(&ctx);
    let now = ctx.now;
    let (cleared, out) = rebrief_after(&s, &key, |db| clear_rule(db, &key, id, &by, now)).await?;
    written(json!({ "cleared": cleared }), out)
}
