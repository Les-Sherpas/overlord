//! `overlord schedule list|add|edit|pause|resume|rm|run|explain`: the user's schedules (`cron::user`) as CLI verbs, the
//! main session's MCP tools too. The caller's claimed session is the author: an agent's add or edit is paused until the
//! user enables it.

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::cron::explain::explain;
use crate::cron::scheduler::FireDeps;
use crate::cron::user::{self, Author, DEFAULT_PROFILE, RepoLookup, ScheduleChange, ScheduleDraft};
use crate::model::Omp;

fn author(ctx: &Ctx) -> Author {
    Author::of(ctx.caller().claimed_session())
}

fn profile(ctx: &Ctx) -> Option<String> {
    ctx.args.str("profile").map(str::to_owned)
}

fn prompt(ctx: &Ctx) -> Result<Option<String>, Error> {
    ctx.args
        .str("promptFile")
        .map(|path| ctx.inputs.text(path))
        .transpose()
}

fn repos(ctx: &Ctx) -> RepoLookup<'_> {
    RepoLookup {
        exec: ctx.exec.as_ref(),
        env: &ctx.env,
    }
}

fn answer<T: serde::Serialize>(value: &T) -> Result<Output, Error> {
    Ok(Output::Json(serde_json::to_value(value)?))
}

fn list_verb(ctx: &Ctx) -> Result<Output, Error> {
    answer(&user::list(ctx.db()?, ctx.key()?)?)
}

async fn add_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let draft = ScheduleDraft {
        title: ctx.required("title")?.to_owned(),
        name: ctx.args.str("name").map(str::to_owned),
        schedule: ctx.required("schedule")?.to_owned(),
        profile: profile(&ctx).unwrap_or_else(|| DEFAULT_PROFILE.to_owned()),
        model: ctx.args.str("model").map(str::to_owned),
        prompt: prompt(&ctx)?.unwrap_or_default(),
        repo: ctx.inputs.repo_arg(
            ctx.args
                .str("repo")
                .map(str::trim)
                .filter(|r| !r.is_empty()),
        )?,
        enabled: !ctx.args.flag("paused"),
    };
    let db = Mutex::new(ctx.take_db()?);
    answer(&user::add(&db, repos(&ctx), ctx.key()?, &draft, &author(&ctx), ctx.now).await?)
}

async fn edit_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let change = ScheduleChange {
        title: ctx.args.str("title").map(str::to_owned),
        schedule: ctx.args.str("schedule").map(str::to_owned),
        profile: profile(&ctx),
        model: ctx.args.str("model").map(|m| Some(m.to_owned())),
        prompt: prompt(&ctx)?,
        repo: match ctx.args.str("repo").map(str::trim) {
            None => None,
            Some("") => Some(None),
            Some(given) => Some(ctx.inputs.repo_arg(Some(given))?),
        },
        enabled: None,
    };
    let db = Mutex::new(ctx.take_db()?);
    answer(
        &user::edit(
            &db,
            repos(&ctx),
            ctx.key()?,
            ctx.required("name")?,
            &change,
            &author(&ctx),
            ctx.now,
        )
        .await?,
    )
}

fn pause_verb(ctx: &Ctx) -> Result<Output, Error> {
    answer(&user::pause(
        ctx.db()?,
        ctx.key()?,
        ctx.required("name")?,
        ctx.now,
    )?)
}

fn resume_verb(ctx: &Ctx) -> Result<Output, Error> {
    answer(&user::resume(
        ctx.db()?,
        ctx.key()?,
        ctx.required("name")?,
        &author(ctx),
        ctx.now,
    )?)
}

fn rm_verb(ctx: &Ctx) -> Result<Output, Error> {
    let removed = user::remove(ctx.db()?, ctx.key()?, ctx.required("name")?)?;
    Ok(Output::Json(json!({ "removed": removed })))
}

async fn run_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let who = author(&ctx);
    let db = Arc::new(Mutex::new(ctx.take_db()?));
    let key = ctx.key()?.to_owned();
    let name = ctx.required("name")?.to_owned();
    let deps = FireDeps {
        clock: Arc::clone(&ctx.clock),
    };
    let (schedule, job) = user::run_now(&db, &key, &name, &who, &deps).await?;
    Ok(Output::Json(json!({
        "schedule": serde_json::to_value(schedule)?,
        "job": Value::from(job),
    })))
}

async fn explain_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let db = Mutex::new(ctx.take_db()?);
    let key = ctx.key()?.to_owned();
    let text = ctx.required("text")?.to_owned();
    answer(&explain(&db, &key, &text, &Omp, &ctx.env, ctx.now).await?)
}

/// Replace the stubs of the `schedule` verbs.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("schedule list", Handler::sync(|ctx| list_verb(&ctx)))?;
    registry.set("schedule add", Handler::async_fn(add_verb))?;
    registry.set("schedule edit", Handler::async_fn(edit_verb))?;
    registry.set("schedule pause", Handler::sync(|ctx| pause_verb(&ctx)))?;
    registry.set("schedule resume", Handler::sync(|ctx| resume_verb(&ctx)))?;
    registry.set("schedule rm", Handler::sync(|ctx| rm_verb(&ctx)))?;
    registry.set("schedule run", Handler::async_fn(run_verb))?;
    registry.set("schedule explain", Handler::async_fn(explain_verb))?;
    Ok(())
}
