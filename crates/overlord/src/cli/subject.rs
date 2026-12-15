//! `overlord subject add|note|close|set-title|
//! set-level|deallocate|rm|list|show|assign|reassign|aside|wait`. `close` is new: the main session or the ticket's holder
//! closes it for good and the close hooks run (`Swarm.tickets`).
//!
//! Not ported: `start`, `finish`, `set-state`, `ship`, `step`, `evidence`, `validate`, `waive`, `rewind`,
//! `deploy-check`, `allow-deploy`, `resume`, `set-coordinator` (no state, pipeline, role or coordinator), `add`'s
//! `--after` and `--status`, `list --state`, `assign`'s `--after` check (`--force` stays the main session's), the
//! coordinator's sub-lead gates and notices (`coordinatorWithin`, `told`, `recordAct`), and the cut `worktree-rm`.

use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::jobs::USER_SENDER;
use overlord_core::levels::parse_level;
use overlord_db::Db;
use serde_json::Value;

use super::{Ctx, Handler, Output, Registry, json};
use crate::caller::{Caller, Gate, proven_spawned, require_main, require_main_or_user, sender_of};
use crate::locks::lock;
use crate::merge::slots::{tell_moved_holders, tell_slots_moved};
use crate::rpc::supervisor::{LogFn, STOP_TIMEOUT};
use crate::store::notes::{add_note, notes_of};
use crate::store::sessions::main_name;
use crate::store::tickets::{self, NewTicket, record_of};
use crate::swarm::Swarm;
use crate::swarm::aside::AsideRequest;
use crate::swarm::reassign::{ReassignTo, reassign_ticket};
use crate::swarm::set_model::sigterm;
use crate::swarm::waits::waits_of;
use crate::swarm::waits::{
    clear_wait, declare_wait, parse_fact, require_main_question, sha_in_overlord,
};
use overlord_core::github::origin_repo_of;

/// The keyed verb's db moved into the swarm a hook needs.
fn swarm_of(ctx: &mut Ctx) -> Result<(Swarm, String), Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    Ok((Swarm::of(db, &ctx.env, ctx.clock.clone(), ctx.rpc()?)?, key))
}

fn add(ctx: &Ctx) -> Result<Output, Error> {
    let t = NewTicket {
        slug: ctx.required("slug")?,
        title: ctx.args.str("title").unwrap_or(""),
        session: ctx.args.str("session"),
        ..NewTicket::default()
    };
    json(tickets::add(ctx.db()?, ctx.key()?, &t, ctx.now)?)
}

/// The main session, the user, or the ticket's own session (the panel's rename aside asks it to): any other is refused.
fn set_title(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    if let Some(session) = ctx.caller().claimed_session()
        && session != main_name(db, key)?
        && record_of(db, key, slug)?.session.as_deref() != Some(session.as_str())
    {
        return Err(Error::refused(format!(
            "{slug} is not {session}'s ticket: only its session, the main session or the user retitles it"
        )));
    }
    json(tickets::set_title(
        db,
        key,
        slug,
        tickets::checked_title(ctx.required("title")?)?,
    )?)
}

fn set_level(ctx: &Ctx) -> Result<Output, Error> {
    let level = parse_level(ctx.required("level")?)?;
    json(tickets::set_level(
        ctx.db()?,
        ctx.key()?,
        ctx.required("slug")?,
        level,
    )?)
}

fn deallocate(ctx: &Ctx) -> Result<Output, Error> {
    json(tickets::unassign(
        ctx.db()?,
        ctx.key()?,
        ctx.required("slug")?,
        ctx.now,
    )?)
}

fn rm(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Json(tickets::remove(
        ctx.db()?,
        ctx.key()?,
        ctx.required("slug")?,
    )?))
}

fn list(ctx: &Ctx) -> Result<Output, Error> {
    json(tickets::list(ctx.db()?, ctx.key()?)?)
}

/// One ticket with its waits and its notes.
fn show(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let Value::Object(mut out) =
        serde_json::to_value(tickets::get(db, key, slug)?).map_err(Error::internal)?
    else {
        return Err(Error::internal("a ticket prints as an object"));
    };
    out.insert(
        "waits".to_owned(),
        serde_json::to_value(waits_of(db, key, slug)?).map_err(Error::internal)?,
    );
    out.insert(
        "notes".to_owned(),
        serde_json::to_value(notes_of(db, key, slug)?).map_err(Error::internal)?,
    );
    if let Some(watcher) = crate::watcher::store::view(db, key, slug, ctx.now)? {
        out.insert(
            "watcher".to_owned(),
            serde_json::to_value(watcher).map_err(Error::internal)?,
        );
    }
    Ok(Output::Json(Value::Object(out)))
}

/// The holder's note on its ticket: the ticket's record, shown by `subject show`; nobody is told.
async fn note(ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.required("slug")?.to_owned();
    let text = ctx.required("text")?.to_owned();
    let session = sender_of(&ctx.caller())?.session;
    let (db, key) = (ctx.db()?, ctx.key()?);
    let note = {
        let holder = record_of(db, key, &slug)?.session;
        if holder.as_deref() != Some(session.as_str()) {
            return Err(Error::refused(format!(
                "{slug} is {}'s ticket, not {session}'s: only its session notes it",
                holder.as_deref().unwrap_or("nobody")
            )));
        }
        add_note(db, key, &slug, &session, &text, ctx.now)?
    };
    let Value::Object(mut out) = serde_json::to_value(&note).map_err(Error::internal)? else {
        return Err(Error::internal("a note prints as an object"));
    };
    out.insert("slug".to_owned(), slug.into());
    Ok(Output::Json(Value::Object(out)))
}

/// Who may close `slug`: the user's shell (no spawn-time name), the proven main session, or the proven holder. Their name, as the
/// close records it.
fn closer(db: &Mutex<Db>, key: &str, slug: &str, caller: &Caller) -> Result<String, Error> {
    let (main_session, holder) = {
        let db = lock(db);
        (main_name(&db, key)?, record_of(&db, key, slug)?.session)
    };
    if caller.claimed_session().is_none() {
        return Ok(USER_SENDER.to_owned());
    }
    let proven = proven_spawned(caller);
    match proven {
        Some(name) if name == main_session || holder.as_deref() == Some(name.as_str()) => Ok(name),
        other => Err(Error::refused(format!(
            "only {main_session}, this workspace's main session, or {}, its session, closes {slug}{}: message the main session (`write` to its `agent://<pid>`)",
            holder.as_deref().unwrap_or("nobody"),
            other.map_or_else(String::new, |a| format!(" (you are {a})"))
        ))),
    }
}

/// Close a ticket for good, with the closer's note when given, then run the close hooks (what the layers add; the
/// main session is told nothing).
async fn close(mut ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.required("slug")?.to_owned();
    let text = ctx.args.str("note").map(str::to_owned);
    let (swarm, key) = swarm_of(&mut ctx)?;
    let by = closer(&swarm.db, &key, &slug, &ctx.caller())?;
    let closed = {
        let db = swarm.db();
        let r = record_of(&db, &key, &slug)?;
        if !r.is_open() {
            return Err(Error::refused(format!(
                "{slug} is already closed: a closed ticket never reopens; dispatch a new one"
            )));
        }
        // The note and the close commit together: a failed close leaves no note behind.
        db.tx(|_| -> Result<_, Error> {
            if let Some(text) = &text {
                add_note(&db, &key, &slug, &by, text, ctx.now)?;
            }
            tickets::close(&db, &key, &slug, &by, &format!("closed by {by}"), ctx.now)
        })?
    };
    swarm.tickets.closed(&swarm, &key, &closed).await;
    json(&closed.ticket)
}

/// The session's wait: declared on every `--on` fact, or dropped with `--clear`. The session defaults to the caller's;
/// a session names another only as the main session.
async fn wait(ctx: Ctx) -> Result<Output, Error> {
    // Before the db is borrowed for the turn: the check below awaits the session host, and only a `main` fact reads
    // it.
    let asks_main = ctx
        .args
        .strs("on")
        .unwrap_or_default()
        .iter()
        .any(|on| on.trim() == "main");
    let rpc = ctx.rpc().ok();
    let live = if asks_main {
        live_files(rpc.as_deref()).await
    } else {
        std::collections::BTreeMap::new()
    };
    let asks_sha = ctx
        .args
        .strs("on")
        .unwrap_or_default()
        .iter()
        .any(|on| on.trim().starts_with("live:"));
    let app = if asks_sha {
        crate::github_app::daemon::DaemonGithub::shared(&ctx.env)
            .app_auth(overlord_core::version::RELEASE_REPO)
            .await?
    } else {
        None
    };
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let session = wait_session(db, key, ctx.args.str("session"), &ctx.caller())?;
    if ctx.args.flag("clear") {
        return Ok(Output::Json(
            serde_json::json!({ "cleared": clear_wait(db, key, slug, &session, ctx.now)? }),
        ));
    }
    declare(&ctx, db, key, slug, &session, &live, app.as_ref())
}

/// The session → session-file map the live panes hold, empty where the host cannot say
/// ([`crate::rpc::live::live_sessions`]): what tells a session's current file from the one its row recorded.
async fn live_files(
    rpc: Option<&dyn crate::rpc::backend::Backend>,
) -> std::collections::BTreeMap<String, String> {
    let Some(rpc) = rpc else {
        return std::collections::BTreeMap::new();
    };
    let say: LogFn = std::sync::Arc::new(|line: &str| tracing::info!("{line}"));
    crate::rpc::live::live_sessions(rpc, &say)
        .await
        .unwrap_or_default()
}

/// `session`'s wait on `slug`, declared on every `--on` fact; a PR named without its repo is the worktree's own repo's.
fn declare(
    ctx: &Ctx,
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    live: &std::collections::BTreeMap<String, String>,
    app: Option<&crate::github_app::daemon::GhAuth>,
) -> Result<Output, Error> {
    let worktree = record_of(db, key, slug)?.worktree;
    let own = worktree
        .as_deref()
        .and_then(|w| origin_repo_of(ctx.exec.as_ref(), std::path::Path::new(w)));
    let mut facts = ctx
        .args
        .strs("on")
        .unwrap_or_default()
        .iter()
        .map(|text| parse_fact(text, own.as_ref()))
        .collect::<Result<Vec<_>, _>>()?;
    // The main session or the user setting a session's wait on main owe it the answer themselves; a session's own
    // wait on main names the question it waits on.
    let own_wait = proven_spawned(&ctx.caller()).as_deref() == Some(session);
    if own_wait && facts.iter().any(|f| f.kind == "main") {
        let question = require_main_question(db, key, session, live)?;
        for f in facts.iter_mut().filter(|f| f.kind == "main") {
            f.target.clone_from(&question.target);
        }
    }
    let sha = |commit: &str| sha_in_overlord(ctx.exec.as_ref(), &ctx.env, app, commit);
    let waits = declare_wait(db, key, slug, session, &facts, ctx.now, &sha)?;
    Ok(Output::Json(
        serde_json::json!({ "waits": serde_json::to_value(waits).map_err(Error::internal)? }),
    ))
}

/// Whose wait `subject wait` sets: `--session`, else the caller's own. A spawned session names another only as the main
/// session.
fn wait_session(db: &Db, key: &str, given: Option<&str>, caller: &Caller) -> Result<String, Error> {
    let Some(given) = given else {
        return Ok(sender_of(caller)?.session);
    };
    if let Some(proven) = proven_spawned(caller)
        && given != proven
        && proven != main_name(db, key)?
    {
        return Err(Error::refused(format!(
            "{proven} sets only its own wait: only the main session or the user sets {given}'s"
        )));
    }
    Ok(given.to_owned())
}

/// Give a ticket to a session. `--force` is the main session's alone; the light ticket has no
/// `after` for it to override.
async fn assign(mut ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.required("slug")?.to_owned();
    let session = ctx.required("session")?.to_owned();
    let force = ctx.args.flag("force");
    let (swarm, key) = swarm_of(&mut ctx)?;
    if force {
        require_main(
            &swarm.db,
            &key,
            &Gate {
                does: "may assign a ticket whose after is not done",
                instead: "leave it queued until its after is done",
            },
            &ctx.caller(),
        )?;
    }
    let assigned = tickets::assign(&swarm.db(), &key, &slug, &session, ctx.now)?;
    tell_slots_moved(
        &swarm.db,
        swarm.notify.as_ref(),
        &assigned.moved_slots,
        None,
    )
    .await;
    tell_moved_holders(&swarm.db, swarm.notify.as_ref(), &assigned.moved_slots).await;
    json(assigned.ticket)
}

/// The manual replace of a stalled session: the holder's agent stopped, the ticket and its worktree given to `--to`, whose start prompt names it.
async fn reassign(mut ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.required("slug")?.to_owned();
    let to = ctx.required("to")?.to_owned();
    let reason = ctx.args.str("reason").map(str::to_owned);
    let (swarm, key) = swarm_of(&mut ctx)?;
    require_main_or_user(
        &swarm.db,
        &key,
        &Gate {
            does: "reassigns a ticket",
            instead: "message the main session (`write` to its `agent://<pid>`)",
        },
        &ctx.caller(),
    )?;
    Ok(Output::Json(
        reassign_ticket(
            &swarm,
            &key,
            &slug,
            ReassignTo {
                session: &to,
                reason: reason.as_deref(),
            },
            STOP_TIMEOUT,
            &sigterm,
        )
        .await?,
    ))
}

/// The panel's ticket menu: a steer, or one notice per choice.
async fn aside(mut ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.required("slug")?.to_owned();
    let action = ctx.required("action")?.to_owned();
    let text = ctx.args.str("text").map(str::to_owned);
    let rpc = ctx.rpc()?;
    let (swarm, key) = swarm_of(&mut ctx)?;
    json(
        crate::swarm::aside::aside(
            &swarm.db,
            rpc.as_ref(),
            swarm.notify.as_ref(),
            &AsideRequest {
                key: &key,
                slug: &slug,
                action: &action,
                text: text.as_deref(),
            },
        )
        .await?,
    )
}

/// Replace the stubs of the kept `subject` verbs layer 10 owns.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("subject add", Handler::sync(|ctx| add(&ctx)))?;
    registry.set("subject note", Handler::async_fn(note))?;
    registry.set("subject close", Handler::async_fn(close))?;
    registry.set("subject set-title", Handler::sync(|ctx| set_title(&ctx)))?;
    registry.set("subject set-level", Handler::sync(|ctx| set_level(&ctx)))?;
    registry.set("subject deallocate", Handler::sync(|ctx| deallocate(&ctx)))?;
    registry.set("subject rm", Handler::sync(|ctx| rm(&ctx)))?;
    registry.set("subject list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("subject show", Handler::sync(|ctx| show(&ctx)))?;
    registry.set("subject assign", Handler::async_fn(assign))?;
    registry.set("subject reassign", Handler::async_fn(reassign))?;
    registry.set("subject wait", Handler::async_fn(wait))?;
    registry.set("subject aside", Handler::async_fn(aside))?;
    Ok(())
}
