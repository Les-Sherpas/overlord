//! `overlord cron add|list|enable|disable|rm|run`, the `crons` table's verbs
//! (`cron::index`) as CLI commands. The schedules Vigie owns (`scout-scan:<source>`, `notify-sync`) are listed from
//! `GET /v1/schedules` while Vigie is on, run, enabled and disabled through its routes, and refused by `add` and `rm`
//! (§4.3). The user's schedules (action `schedule.dispatch`) are `overlord schedule`'s: `add` refuses that action and
//! the other verbs refuse such a row, so no path skips its authorship rule.

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use serde_json::Value;

use super::{Ctx, Handler, Output, Registry};
use crate::cron::index::{CronRowInput, add, listing, rm, run_now, set_enabled};
use crate::cron::scheduler::FireDeps;
use crate::cron::user::{SCHEDULE_ACTION, is_user_row};
use crate::vigie::merge::merge_crons;
use crate::vigie::{config, verbs};

/// `--args` as JSON; not JSON is `--args is not JSON: <serde_json's message>` (plan Decision 15).
fn parse_json_args(raw: &str) -> Result<Value, Error> {
    serde_json::from_str(raw).map_err(|e| Error::refused(format!("--args is not JSON: {e}")))
}

/// Refused when `name` is a schedule Vigie owns: it is added and removed there.
fn not_vigie_s(name: &str) -> Result<(), Error> {
    if verbs::owns_schedule(name) {
        return Err(Error::refused(format!("{name} belongs to Vigie")));
    }
    Ok(())
}

/// Refused when the workspace's row `name` is a user schedule, pointing to the `schedule` verb that changes it.
fn not_user_schedule(ctx: &Ctx, name: &str, instead: &str) -> Result<(), Error> {
    if is_user_row(ctx.db()?, ctx.key()?, name)? {
        return Err(Error::refused(format!(
            "{name} is a user schedule: overlord schedule {instead} --name {name}"
        )));
    }
    Ok(())
}

/// Whether `cron <enable|disable|run> --name <name>` goes to Vigie.
fn vigie_s(name: &str) -> bool {
    verbs::owns_schedule(name)
}

fn add_verb(ctx: &Ctx) -> Result<Output, Error> {
    not_vigie_s(ctx.required("name")?)?;
    if ctx.required("action")? == SCHEDULE_ACTION {
        return Err(Error::refused(
            "a schedule that dispatches a ticket is added with overlord schedule add",
        ));
    }
    not_user_schedule(ctx, ctx.required("name")?, "edit")?;
    let args = parse_json_args(ctx.args.str("args").unwrap_or("{}"))?;
    let row = add(
        ctx.db()?,
        ctx.key()?,
        &CronRowInput {
            name: ctx.required("name")?,
            schedule: ctx.required("schedule")?,
            action: ctx.required("action")?,
            args: &args,
        },
        ctx.now,
    )?;
    Ok(Output::Json(Value::Object(row)))
}

/// The workspace's rows, and while Vigie is on its schedules.
async fn list_verb(ctx: Ctx) -> Result<Output, Error> {
    let mut rows = listing(ctx.db()?, ctx.key()?)?;
    if config::enabled(&ctx.env)? {
        let caller = verbs::caller_in(&ctx)?;
        let vigie = verbs::schedules(&ctx.env, &caller).await?;
        rows = merge_crons(rows, vigie);
    }
    Ok(Output::Json(serde_json::to_value(rows)?))
}

async fn enable_verb(ctx: Ctx, enabled: bool) -> Result<Output, Error> {
    let name = ctx.required("name")?;
    if vigie_s(name) {
        let action = if enabled { "enable" } else { "disable" };
        let caller = verbs::caller_in(&ctx)?;
        return Ok(Output::Json(
            verbs::schedule_action(&ctx.env, &caller, name, action).await?,
        ));
    }
    not_user_schedule(&ctx, name, if enabled { "resume" } else { "pause" })?;
    let row = set_enabled(
        ctx.db()?,
        ctx.key()?,
        ctx.required("name")?,
        enabled,
        ctx.now,
    )?;
    Ok(Output::Json(Value::Object(row)))
}

fn rm_verb(ctx: &Ctx) -> Result<Output, Error> {
    not_vigie_s(ctx.required("name")?)?;
    not_user_schedule(ctx, ctx.required("name")?, "rm")?;
    Ok(Output::Json(rm(
        ctx.db()?,
        ctx.key()?,
        ctx.required("name")?,
    )?))
}

/// `cron run`: queue the row's job now.
async fn run_verb(mut ctx: Ctx) -> Result<Output, Error> {
    if vigie_s(ctx.required("name")?) {
        let name = ctx.required("name")?;
        let caller = verbs::caller_in(&ctx)?;
        return Ok(Output::Json(
            verbs::schedule_action(&ctx.env, &caller, name, "run").await?,
        ));
    }
    not_user_schedule(&ctx, ctx.required("name")?, "run")?;
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    let name = ctx.required("name")?.to_owned();
    let deps = FireDeps {
        clock: Arc::clone(&ctx.clock),
    };
    let row = run_now(&Arc::new(Mutex::new(db)), &key, &name, &deps).await?;
    Ok(Output::Json(Value::Object(row)))
}

/// Replace the stubs of the `cron` verbs.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("cron add", Handler::sync(|ctx| add_verb(&ctx)))?;
    registry.set("cron list", Handler::async_fn(list_verb))?;
    registry.set(
        "cron enable",
        Handler::async_fn(|ctx| enable_verb(ctx, true)),
    )?;
    registry.set(
        "cron disable",
        Handler::async_fn(|ctx| enable_verb(ctx, false)),
    )?;
    registry.set("cron rm", Handler::sync(|ctx| rm_verb(&ctx)))?;
    registry.set("cron run", Handler::async_fn(run_verb))?;
    Ok(())
}
