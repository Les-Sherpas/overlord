//! `reviewer show`, the pool by slot and the requests waiting for a reviewer. A
//! reviewer's model is `session set-model`'s, like every session's.

use overlord_core::Error;

use super::{Ctx, Handler, Output, Registry};
use crate::reviewer::show::pool_view;

fn show(mut ctx: Ctx) -> Result<Output, Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    Ok(Output::Json(serde_json::to_value(pool_view(
        &db, &key, ctx.now,
    )?)?))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("reviewer show", Handler::sync(show))?;
    Ok(())
}
