//! `overlord supervisor show|tickets`, overlordd's minute pass as a scheduled job.
//! `supervisor pass-now` is cut (`cron run --name supervisor-pass` fires the row now).

use std::sync::Mutex;

use overlord_core::Error;

use super::{Ctx, Handler, Output, Registry};
use crate::supervisor::show::show;
use crate::supervisor::tickets::{observe, tickets};

fn show_verb(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Json(show(ctx.db()?, ctx.key()?, ctx.now)?))
}

/// `supervisor tickets`: overlordd's session host is asked for the sessions and live states.
async fn tickets_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let db = Mutex::new(ctx.take_db()?);
    let key = ctx.key()?.to_owned();
    let rpc = ctx.rpc()?;
    let observed = observe(&db, &key, rpc.as_ref()).await?;
    let db = db
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let out = tickets(&db, &key, ctx.now, &observed)?;
    Ok(Output::Json(
        serde_json::to_value(out).map_err(Error::internal)?,
    ))
}

/// Replace the stubs of the `supervisor` verbs.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("supervisor show", Handler::sync(|ctx| show_verb(&ctx)))?;
    registry.set("supervisor tickets", Handler::async_fn(tickets_verb))?;
    Ok(())
}
