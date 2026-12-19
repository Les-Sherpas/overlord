//! `overlord review condition`: the main session's verdict on a proposed custom condition or lens refresh script. It accepts or rejects the
//! stored probe; the idleness engine then runs the cards on an accepted one and ends those on a rejected one
//! (`conditions::review` holds the ask the main session is sent).

use overlord_core::Error;
use overlord_core::json::{js_trim, repr};
use overlord_db::Db;

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::caller::{Gate, require_main};
use crate::store::blockers::{ProbeState, probe, review_probe};

/// `review condition`: accept or reject the pending custom condition `name`, as the main session.
async fn condition(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let name = ctx.required("name")?.to_owned();
    let gate = Gate {
        does: "records a verdict on a condition",
        instead: "only the main session reviews a proposed condition or lens script: it is told each one",
    };
    let caller = require_main(&k.db, &k.key, &gate, &k.caller)?;
    let verdict = ConditionVerdict {
        caller: &caller,
        name: &name,
        accept: ctx.args.flag("accept"),
        reject: ctx.args.flag("reject"),
        reasons: ctx.args.str("reasons").unwrap_or(""),
    };
    Ok(Output::Json(record_condition(
        &k.db(),
        &k.key,
        &verdict,
        ctx.now,
    )?))
}

/// What `review condition` was asked, with who asks.
struct ConditionVerdict<'a> {
    caller: &'a str,
    name: &'a str,
    accept: bool,
    reject: bool,
    reasons: &'a str,
}

/// Record the verdict on a pending custom condition. Refused unless exactly one of accept and reject is given, reasons
/// come with a reject, and the condition exists and is still pending.
fn record_condition(
    db: &Db,
    key: &str,
    v: &ConditionVerdict<'_>,
    now: f64,
) -> Result<serde_json::Value, Error> {
    if v.accept == v.reject {
        return Err(Error::refused("one of --accept or --reject"));
    }
    let reasons = js_trim(v.reasons);
    if v.reject && reasons.is_empty() {
        return Err(Error::refused(
            "--reject needs --reasons: say in plain words what to change, naming the line and the fix",
        ));
    }
    let Some(row) = probe(db, key, v.name)? else {
        return Err(Error::refused(format!(
            "no custom condition or lens script named {}",
            repr(v.name)
        )));
    };
    if row.state != ProbeState::Pending {
        return Err(Error::refused(format!(
            "{} is already {}",
            v.name,
            row.state.as_str()
        )));
    }
    let recorded = review_probe(
        db,
        key,
        v.name,
        v.accept,
        v.reject.then_some(reasons),
        v.caller,
        now,
    )?;
    if !recorded {
        return Err(Error::refused(format!("{} is no longer pending", v.name)));
    }
    let state = if v.accept { "accepted" } else { "rejected" };
    Ok(serde_json::json!({ "name": v.name, "state": state }))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("review condition", Handler::async_fn(condition))
}
