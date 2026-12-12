//! The one walk overlordd's boot runs too (`restore_now`).

use super::{Ctx, Handler, Output, Registry};
use crate::swarm::Swarm;
use crate::swarm::restore::restore_now;
use overlord_core::Error;

fn swarm(ctx: &mut Ctx) -> Result<Swarm, Error> {
    let db = ctx.take_db()?;
    Swarm::of(db, &ctx.env, ctx.clock.clone(), ctx.rpc()?)
}

/// `overlord restore`: bring every workspace's sessions back.
async fn restore(mut ctx: Ctx) -> Result<Output, Error> {
    let s = swarm(&mut ctx)?;
    Ok(Output::Json(serde_json::to_value(restore_now(&s).await?)?))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("restore", Handler::async_fn(restore))?;
    Ok(())
}
