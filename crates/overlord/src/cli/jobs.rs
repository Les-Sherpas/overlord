//! `overlord job stats|dead|requeue|enqueue`, the job queue's verbs. `enqueue --type`'s
//! choices are the declared actions (`tree.rs` reads [`JOB_ACTIONS`](crate::jobs::actions::JOB_ACTIONS)).

use overlord_core::Error;
use overlord_core::clock::to_ms;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::json::js_trim;
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::cron::row::{SCHEDULE_INCARNATION, ensure_schedule_incarnation};
use crate::cron::user::{SCHEDULE_ACTION, user_row};
use crate::guard::session::state_dir;
use crate::jobs::JobPayload;
use crate::jobs::queue::{dead, enqueue, requeue, stats};
use crate::processes::files::{Untrack, processes_dir, valid_id, write_untrack};

/// Stdin's JSON object; empty stdin is `{}`. Not JSON is `serde_json`'s error (plan deviation 3).
fn read_stdin_json(ctx: &Ctx) -> Result<JobPayload, Error> {
    let raw = ctx.inputs.stdin_text()?;
    let raw = js_trim(&raw);
    if raw.is_empty() {
        return Ok(JobPayload::new());
    }
    match serde_json::from_str::<Value>(raw)? {
        Value::Object(map) => Ok(map),
        _ => Err(Error::refused("stdin payload must be a JSON object")),
    }
}

fn stats_verb(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Json(stats(ctx.db()?)?))
}

fn dead_verb(ctx: &Ctx) -> Result<Output, Error> {
    let limit = ctx.args.int("limit").unwrap_or(20);
    Ok(Output::Json(Value::Array(dead(ctx.db()?, limit)?)))
}

fn requeue_verb(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Json(requeue(
        ctx.db()?,
        ctx.required("id")?,
        ctx.now,
    )?))
}

fn enqueue_verb(ctx: &Ctx) -> Result<Output, Error> {
    let key = ctx.key()?;
    let kind = ctx.required("type")?;
    let mut payload = read_stdin_json(ctx)?;
    payload.insert("key".to_owned(), Value::from(key));
    let db = ctx.db()?;
    let id = if kind == SCHEDULE_ACTION {
        if payload.contains_key(SCHEDULE_INCARNATION) {
            return Err(Error::refused(format!(
                "{SCHEDULE_INCARNATION} is reserved for the schedule queue"
            )));
        }
        db.tx(|_| {
            let name = payload.get("cron").and_then(Value::as_str).ok_or_else(|| {
                Error::refused("a schedule.dispatch job names no schedule (`cron`)")
            })?;
            let row = user_row(db, key, name)?;
            let id = ensure_schedule_incarnation(db, &row)?;
            payload.insert(SCHEDULE_INCARNATION.to_owned(), Value::from(id));
            enqueue(db, kind, &payload, ctx.now)
        })?
    } else {
        enqueue(db, kind, &payload, ctx.now)?
    };
    Ok(Output::Json(json!({ "id": id })))
}

/// Stop a queued or running process being counted against the processing queue, without killing it: the slot frees, the
/// next queued job starts, and the process moves to the untracked group. The same backend as the panel's button.
fn untrack_verb(ctx: &Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?.to_owned();
    if !valid_id(&id) {
        return Err(Error::refused("job untrack --id names a valid process id"));
    }
    write_untrack(
        &processes_dir(&state_dir(&ctx.env)),
        &id,
        &Untrack {
            at: to_ms(ctx.now),
            by: USER_PRINCIPAL.to_owned(),
        },
    )
    .map_err(Error::internal)?;
    Ok(Output::Json(json!({ "untracked": id })))
}

/// Replace the stubs of the `job` verbs.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("job stats", Handler::sync(|ctx| stats_verb(&ctx)))?;
    registry.set("job dead", Handler::sync(|ctx| dead_verb(&ctx)))?;
    registry.set("job requeue", Handler::sync(|ctx| requeue_verb(&ctx)))?;
    registry.set("job untrack", Handler::sync(|ctx| untrack_verb(&ctx)))?;
    registry.set("job enqueue", Handler::sync(|ctx| enqueue_verb(&ctx)))?;
    Ok(())
}
