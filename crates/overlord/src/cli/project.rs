//! `overlord project list|rename|close`: the workspace's projects (`crate::store::projects`). A ticket's own project is
//! set by `dispatch --project-key` and `subject set-project`.

use overlord_core::Error;

use super::subject::require_main_here;
use super::{Ctx, Handler, Output, Registry, json};
use crate::store::projects;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("project list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("project rename", Handler::sync(|ctx| rename(&ctx)))?;
    registry.set("project close", Handler::sync(|ctx| close(&ctx)))
}

fn list(ctx: &Ctx) -> Result<Output, Error> {
    json(projects::list(ctx.db()?, ctx.key()?)?)
}

fn rename(ctx: &Ctx) -> Result<Output, Error> {
    require_main_here(ctx, "may not rename a project")?;
    json(projects::rename(
        ctx.db()?,
        ctx.key()?,
        ctx.required("projectKey")?,
        ctx.required("title")?,
    )?)
}

fn close(ctx: &Ctx) -> Result<Output, Error> {
    require_main_here(ctx, "may not close a project")?;
    json(projects::close(
        ctx.db()?,
        ctx.key()?,
        ctx.required("projectKey")?,
        ctx.now,
    )?)
}
