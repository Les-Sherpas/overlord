//! `overlord node enroll|list|revoke`: the central's node registry ([`crate::node`]), for the main session and the
//! user; `overlord node join`: this machine enrolls as a node of a central.

use overlord_core::Error;
use overlord_core::state::StateDir;
use serde_json::json;

use super::{Ctx, Handler, Output, Registry, json};
use crate::node::identity::join;
use crate::node::{enroll, registry};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("node enroll", Handler::sync(|ctx| enroll_verb(&ctx)))?;
    registry.set("node list", Handler::sync(|ctx| list_verb(&ctx)))?;
    registry.set("node revoke", Handler::sync(|ctx| revoke_verb(&ctx)))?;
    registry.set("node join", Handler::async_fn(join_verb))
}

async fn join_verb(ctx: Ctx) -> Result<Output, Error> {
    let central = ctx.required("central")?;
    let code = ctx.required("code")?;
    let path = StateDir::resolve(&ctx.env)?.node_identity_file();
    let identity = join(&ctx.env, &path, central, code).await?;
    Ok(Output::Json(json!({
        "node": identity.node(),
        "central": identity.central(),
        "identity": path,
        "run": format!("overlord daemon --node {}", identity.central()),
    })))
}

fn enroll_verb(ctx: &Ctx) -> Result<Output, Error> {
    let name = ctx.required("name")?;
    let code = enroll::issue(ctx.db()?, name, ctx.args.str("mimic-instance"), ctx.now)?;
    Ok(Output::Json(json!({
        "node": name,
        "code": code.code,
        "expires_ts": code.expires,
    })))
}

fn list_verb(ctx: &Ctx) -> Result<Output, Error> {
    json(registry::list(ctx.db()?)?)
}

fn revoke_verb(ctx: &Ctx) -> Result<Output, Error> {
    let name = ctx.required("name")?;
    let id = registry::revoke(ctx.db()?, name, ctx.now)?;
    Ok(Output::Json(json!({ "revoked": name, "id": id })))
}
