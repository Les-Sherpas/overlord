//! `overlord prompt list|show|set|unset`: the default system prompts overlord ships and the user's overrides of them
//! (`crate::prompts`; Settings → Roles, Task prompts and Voice). `show` and `list` are open to every caller. `set` and
//! `unset` are the user's alone (their shell, or their settings page). The three prompts Vigie owns (`reply-draft`,
//! `scout-scan`,
//! `calendar-order`) are read, written and
//! reverted through `/v1/prompts/{id}`, and refused while Vigie is off.

use std::sync::Arc;

use overlord_core::Error;
use overlord_db::Db;
use serde_json::{Value, json};

use super::config::stdin_value;
use super::{Ctx, Handler, Output, Registry};
use crate::caller::{Gate, require_user};
use crate::prompts::{self, Reach};
use crate::swarm::Swarm;
use crate::swarm::rebrief::rebrief;
use crate::vigie::merge::PROMPTS;
use crate::vigie::verbs;

const USER_ONLY: Gate = Gate {
    does: "edits a default prompt",
    instead: "message the main session what should change",
};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("prompt list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("prompt show", Handler::async_fn(show))?;
    registry.set("prompt set", Handler::async_fn(set))?;
    registry.set("prompt unset", Handler::async_fn(unset))?;
    registry.set("voice", Handler::sync(|ctx| voice(&ctx)))
}

/// `overlord voice`: the rules for speaking on the user's behalf, then the user's voice text (their override, else the
/// shipped default), read from the database on every call.
fn voice(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Text(prompts::voice::read(ctx.db()?)?))
}

/// Every prompt without its text: its state and where a change reaches.
fn list(ctx: &Ctx) -> Result<Output, Error> {
    let rows: Vec<Value> = prompts::list(ctx.db()?, ctx.key()?)?
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "title": p.title,
                "state": p.state,
                "defaultChanged": p.default_changed,
                "reach": p.reach,
                "summary": p.summary,
                "rules": p.rules,
                "unreadable": p.unreadable,
            })
        })
        .collect();
    Ok(Output::Json(json!({ "prompts": rows })))
}

/// The text that runs for one prompt: the user's override, else the shipped default; `--default` the shipped default.
/// A template prints as written, placeholders kept: what `set` takes.
async fn show(ctx: Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?;
    if vigie_owns(id) {
        let caller = verbs::caller_in(&ctx)?;
        let prompt = verbs::prompt(&ctx.env, &caller, id).await?;
        let text = prompt
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let overridden = prompt.get("overridden").and_then(Value::as_bool);
        if ctx.args.flag("default") && overridden != Some(false) {
            return Err(Error::refused(format!(
                "{id} is overridden: Vigie prints the text that runs, and the shipped default again once the override is gone (`overlord prompt unset --id {id}`)"
            )));
        }
        return Ok(Output::Text(text.to_owned()));
    }
    let state = prompts::state_of(ctx.db()?, ctx.key()?, id)?;
    Ok(Output::Text(if ctx.args.flag("default") {
        state.default
    } else {
        state.text
    }))
}

/// The workspace's prompts, rewritten from the prompts that run now: what an edit of a part of its stack owes (the edit
/// is the workspace's alone), with what the rebrief did (its sessions told, those owing a re-read, its version), the
/// one entry of a list kept for its readers. A failure is named, never thrown: the prompt is stored either way.
async fn rewrite_briefs(s: &Swarm, key: &str) -> Result<Value, Error> {
    let done = match rebrief(s, key, false).await {
        Ok(done) => {
            let mut done = serde_json::to_value(done).map_err(Error::internal)?;
            if let Value::Object(fields) = &mut done {
                fields.insert("workspace".to_owned(), key.into());
            }
            done
        }
        Err(e) => json!({ "workspace": key, "error": e.message() }),
    };
    Ok(Value::Array(vec![done]))
}

/// Whether `id` is one of the prompts Vigie holds.
fn vigie_owns(id: &str) -> bool {
    PROMPTS.contains(&id)
}

fn gate(db: &Db, ctx: &Ctx) -> Result<(), Error> {
    require_user(db, ctx.key()?, &USER_ONLY, &ctx.caller())
}

async fn set(ctx: Ctx) -> Result<Output, Error> {
    let from_stdin = ctx.args.flag("stdin");
    let given = ctx.args.str("text").map(str::to_owned);
    if given.is_some() == from_stdin {
        return Err(Error::refused(
            "prompt set takes exactly one of --text and --stdin",
        ));
    }
    let text = if from_stdin {
        stdin_value(&ctx)?
    } else {
        given.unwrap_or_default()
    };
    let id = ctx.required("id")?.to_owned();
    gate(ctx.db()?, &ctx)?;
    if vigie_owns(&id) {
        let caller = verbs::caller_in(&ctx)?;
        return Ok(Output::Json(
            verbs::prompt_write(&ctx.env, &caller, &id, Some(&text)).await?,
        ));
    }
    let state = prompts::set(ctx.db()?, ctx.key()?, &id, &text, ctx.now)?;
    finish(ctx, state).await
}

async fn unset(ctx: Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?.to_owned();
    gate(ctx.db()?, &ctx)?;
    if vigie_owns(&id) {
        let caller = verbs::caller_in(&ctx)?;
        return Ok(Output::Json(
            verbs::prompt_write(&ctx.env, &caller, &id, None).await?,
        ));
    }
    prompts::unset(ctx.db()?, ctx.key()?, &id, ctx.now)?;
    let state = prompts::state_of(ctx.db()?, ctx.key()?, &id)?;
    finish(ctx, state).await
}

/// The prompt's state, and for a brief the rewrite of every workspace's briefs. The note of unreadable overrides is held
/// first, so a fix or a revert clears it at once.
async fn finish(mut ctx: Ctx, state: prompts::PromptState) -> Result<Output, Error> {
    prompts::unreadable_pin::keep_unreadable_pins(ctx.db()?, ctx.now)?;
    let rewritten = if prompts::def(&state.id)?.reach == Reach::Briefs {
        let key = ctx.key()?.to_owned();
        let swarm = Swarm::of(ctx.take_db()?, &ctx.env, Arc::clone(&ctx.clock), ctx.rpc()?)?;
        Some(rewrite_briefs(&swarm, &key).await?)
    } else {
        None
    };
    let mut out = serde_json::to_value(&state).map_err(Error::internal)?;
    if let (Some(rewritten), Value::Object(fields)) = (rewritten, &mut out) {
        fields.insert("briefs".to_owned(), rewritten);
    }
    Ok(Output::Json(out))
}
