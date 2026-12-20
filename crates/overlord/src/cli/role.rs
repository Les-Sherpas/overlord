//! `overlord role list|show|set|remove`: the workspace's roles (`crate::roles`). `set` and `remove` are the main
//! session's on the user's approval (`approvals::needs_approval`), or the user's; every session running the role is
//! rebriefed after a write.

use std::sync::Arc;

use overlord_core::Error;
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::caller::{Gate, proven_spawned, require_main_or_user};
use crate::profile::Profile;
use crate::roles::{self, Placement, RoleSet, ToolGroup};
use crate::swarm::Swarm;
use crate::swarm::rebrief::rebrief_after;

const MAIN_ONLY: Gate = Gate {
    does: "makes, changes or removes a role",
    instead: "message the main session the role you need",
};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("role list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("role show", Handler::sync(|ctx| show(&ctx)))?;
    registry.set("role set", Handler::async_fn(set))?;
    registry.set("role remove", Handler::async_fn(remove))
}

fn list(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    Ok(Output::Json(json!({
        "builtin": roles::builtins(),
        "custom": roles::list(db, key)?,
    })))
}

fn show(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, name) = (ctx.db()?, ctx.key()?, ctx.required("name")?);
    if let Some(builtin) = roles::builtins().into_iter().find(|b| b.name == name) {
        return Ok(Output::Json(json!({ "builtin": builtin })));
    }
    let custom = roles::get(db, key, name)?.ok_or_else(|| {
        Error::refused(format!("no role {name:?}: the `role_list` tool shows them"))
    })?;
    Ok(Output::Json(json!({ "custom": custom })))
}

/// The keyed verb's db, proven to be run by the main session or the user, moved into the swarm a rebrief runs on.
fn main_swarm(ctx: &mut Ctx) -> Result<(Swarm, String), Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    let s = Swarm::of(db, &ctx.env, Arc::clone(&ctx.clock), ctx.rpc()?)?;
    require_main_or_user(&s.db, &key, &MAIN_ONLY, &ctx.caller())?;
    Ok((s, key))
}

/// What a write prints: the role, then the rebrief's fields.
fn written(role: Value, out: crate::swarm::rebrief::RebriefOut) -> Result<Output, Error> {
    let mut map = serde_json::Map::new();
    map.insert("role".to_owned(), role);
    if let Value::Object(rest) = serde_json::to_value(out).map_err(Error::internal)? {
        map.extend(rest);
    }
    Ok(Output::Json(Value::Object(map)))
}

async fn set(mut ctx: Ctx) -> Result<Output, Error> {
    let (s, key) = main_swarm(&mut ctx)?;
    let tools = ctx
        .args
        .strs("tools")
        .unwrap_or_default()
        .iter()
        .map(|t| ToolGroup::parse(t))
        .collect::<Result<Vec<_>, _>>()?;
    let placement = Placement::parse(ctx.required("placement")?)?;
    let vault = roles::parse_vault(ctx.args.strs("vault").unwrap_or_default())?;
    let by = proven_spawned(&ctx.caller()).unwrap_or_else(|| "user".to_owned());
    let set = RoleSet {
        name: ctx.required("name")?,
        description: ctx.required("description")?,
        icon: ctx.args.str("icon"),
        placement,
        tools: &tools,
        vault: &vault,
        model: ctx.args.str("model"),
        prompt: ctx.required("prompt")?,
        by: &by,
        now: ctx.now,
    };
    let (role, out) = rebrief_after(&s, &key, |db| roles::set(db, &key, &set)).await?;
    written(serde_json::to_value(role).map_err(Error::internal)?, out)
}

async fn remove(mut ctx: Ctx) -> Result<Output, Error> {
    let (s, key) = main_swarm(&mut ctx)?;
    let name = ctx.required("name")?;
    if Profile::parse(name).is_some() {
        return Err(Error::refused(format!(
            "{name} is a built-in profile: a built-in is never removed"
        )));
    }
    let (role, out) = rebrief_after(&s, &key, |db| roles::remove(db, &key, name)).await?;
    written(serde_json::to_value(role).map_err(Error::internal)?, out)
}
