//! Layer 06's verbs: `workspaces`, `init`, `rename`, `whoami`, `session add|retire|list|capacity` (the rest of
//! `session` is layer 12's), `pin add|list|edit|done`, `id` and `status`.

use std::sync::Arc;

use overlord_core::json::js_trim;
use overlord_core::levels::parse_level;
use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_db::ids::{IdTable, require_id};
use rusqlite::OptionalExtension as _;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry, json};
use crate::api::files::{image_roots, under};
use crate::caller::{
    Gate, Principal, profile_in, proven_spawned, require_main, require_main_or_user,
    require_session,
};
use crate::merge::slots::tell_trains_ended_by_rename;
use crate::notice::RpcNotify;
use crate::pins::{KeepKind, PinChange, PinInput, PinView, Store, Until, parse_span, parse_until};
use crate::profile::Profile;
use crate::store::sessions::{
    ListOptions, ListScope, NewSession, SessionLoad, add_session, list_sessions, retire_worker,
};
use crate::store::workspaces::{
    WorkspaceFields, assert_workspace, init_workspace, is_stopped, list_workspaces,
    rename_workspace, workspace_json,
};
use crate::swarm::Swarm;
use crate::swarm::brief::session_prompt_path;
use crate::swarm::names::reserve;
use crate::swarm::panes::brief_dir;
use crate::swarm::status::{Sections, status};
use crate::swarm::table::{render_table, table_json};
use crate::swarm::which_id::which_id;
use overlord_core::state::StateDir;

/// A workspace's life, its creation, its main session's restart, its stop: the main session's or the user's.
const WORKSPACE_GATE: Gate = Gate {
    does: "creates, restarts and stops workspaces",
    instead: "message the main session (`write` to its `agent://<pid>`)",
};

/// What the main session's gate of `pin` says to anyone else.
const PIN_GATE: Gate = Gate {
    does: "writes pins",
    instead: "message the main session what the user should keep at hand",
};

/// What the sweeper's gate of `pin resolve` says to anyone else.
const PIN_RESOLVE_GATE: Gate = Gate {
    does: "resolves a Keep in mind note on verified evidence",
    instead: "message the main session; the user or the main session marks a note done with `pin done`",
};

fn workspaces(ctx: &Ctx) -> Result<Output, Error> {
    json(list_workspaces(ctx.db()?)?)
}

async fn init(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    // A recorded workspace's main session is its own or the user's to rewrite; a new key records nobody's workspace.
    let recorded = list_workspaces(&k.db())?.iter().any(|w| w.key == k.key);
    if recorded {
        require_main_or_user(&k.db, &k.key, &WORKSPACE_GATE, &k.caller)?;
    }
    let fields = WorkspaceFields {
        pane: ctx.args.str("pane"),
        name: ctx.args.str("name"),
        ..WorkspaceFields::default()
    };
    let main = ctx.required("main")?;
    let ended = {
        let db = k.db();
        let was_stopped = is_stopped(&db, &k.key)?;
        let ended = init_workspace(&db, &k.key, main, ctx.now, &fields)?;
        if was_stopped {
            let home = crate::vigie::config::home(&db, &ctx.env)?;
            crate::vigie::outbox::home_paused(db.conn(), &home, &k.key, ctx.now, "stopped", false)?;
        }
        ended
    };
    if !ended.is_empty() {
        let notify = RpcNotify::new(ctx.rpc()?);
        tell_trains_ended_by_rename(&k.db, &notify, &k.key, main, &ended).await;
    }
    json(workspace_json(&k.db(), &k.key)?)
}

fn rename(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    rename_workspace(db, key, ctx.required("name")?, ctx.now)?;
    json(workspace_json(db, key)?)
}

async fn whoami(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let Some(session) = proven_spawned(&k.caller) else {
        return Err(Error::refused(
            "no caller: run from a workspace's session (OVERLORD_SESSION)",
        ));
    };
    let standing = profile_in(&k.db(), &k.key, &session)?;
    Ok(Output::Json(json!({
        "session": session,
        "key": k.key,
        "profile": standing.map(|(p, _)| p.name()),
        "main": standing.is_some_and(|(_, main)| main),
    })))
}

/// One non-main session of the workspace with its load, retired or not.
fn load_of(db: &Db, key: &str, name: &str, now: f64) -> Result<SessionLoad, Error> {
    let all = ListOptions {
        include_retired: true,
        scope: ListScope::Every,
        include_main: false,
    };
    list_sessions(db, key, now, all)?
        .into_iter()
        .find(|s| s.session.name == name)
        .ok_or_else(|| Error::internal(format!("session {name} is missing from its own listing")))
}

/// `session add`: a session of `--profile`, else a bare one that reads the common prompt alone.
fn session_add(ctx: &Ctx) -> Result<Output, Error> {
    let profile = ctx
        .args
        .str("profile")
        .map(|p| Profile::parse(p).ok_or_else(|| Error::refused(format!("no profile {p}"))))
        .transpose()?;
    let name = ctx.required("name")?;
    let fields = NewSession {
        name,
        profile,
        pane: ctx.args.str("pane"),
        home: ctx.args.str("home"),
        brief: ctx.args.str("brief"),
        ..NewSession::default()
    };
    let (db, key) = (ctx.db()?, ctx.key()?);
    assert_workspace(db, key)?;
    // Session names are unique across every workspace, compared without case: every omp shares one IRC mesh, where a
    // name is a session's only address. The same name in this workspace is the row `add_session` updates.
    let taken: Option<String> = db
        .conn()
        .query_row(
            "SELECT workspace FROM sessions WHERE name = ? COLLATE NOCASE AND NOT (workspace = ? AND name = ?)",
            rusqlite::params![name, key, name],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(other) = taken {
        return Err(Error::refused(format!("{name} is a session of {other}")));
    }
    add_session(db, key, fields, ctx.now)?;
    reserve(db, name)?;
    json(load_of(db, key, name, ctx.now)?)
}

fn session_retire(ctx: &Ctx) -> Result<Output, Error> {
    json(retire_worker(
        ctx.db()?,
        ctx.key()?,
        ctx.required("name")?,
        ctx.now,
        false,
    )?)
}

fn links(ctx: &Ctx) -> Option<Vec<String>> {
    ctx.args.strs("link").map(<[String]>::to_vec)
}

/// `--until` read and resolved: a ticket by its slug, a todo by its id (both refused when unknown), a pull request as
/// given. The store resolves them again inside its transaction.
fn until_of(ctx: &Ctx) -> Result<Option<Until>, Error> {
    ctx.args.str("until").map(parse_until).transpose()
}

/// `until` with a `todo:<id>` condition checked with Vigie (`GET /v1/todos/{id}`) and resolved to the id Vigie holds it
/// under: an unknown id is refused, and so is any to-do condition while Vigie is off. Any other condition as it is.
async fn checked_until(
    env: &Env,
    principal: Option<&Principal>,
    k: &Keyed,
    until: Option<Until>,
) -> Result<Option<Until>, Error> {
    let Some(Until::Todo(id)) = &until else {
        return Ok(until);
    };
    let caller = crate::vigie::verbs::caller_of(env, &k.db(), principal)?;
    let todo = crate::vigie::verbs::todo(env, &caller, &k.key, id)
        .await
        .map_err(|e| match e {
            Error::NotFound(message) => Error::refused(message),
            other => other,
        })?;
    let found = todo
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::internal("Vigie's to-do carries no id"))?;
    Ok(Some(Until::Todo(found.to_owned())))
}

/// `--doc`'s file: an absolute path as given, a relative one joined to the caller's directory (refused when the client
/// sent none), links resolved, and under a root the user's file panel
/// opens. One refusal for a missing file and a file outside the roots, so it never tells whether a path outside them
/// exists on overlordd's host.
fn doc_path(db: &Db, ctx: &Ctx, given: &str) -> Result<String, Error> {
    let joined = std::path::PathBuf::from(ctx.inputs.client_path(given)?);
    let roots: Vec<String> = image_roots(db, &ctx.env)?
        .iter()
        .map(|root| root.to_string_lossy().into_owned())
        .collect();
    std::fs::canonicalize(&joined)
        .ok()
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|path| roots.iter().any(|root| under(path, root)))
        .ok_or_else(|| {
            Error::refused(format!(
                "no file at {} under the directories the user's panel opens ({}): write the document there",
                joined.display(),
                roots.join(", ")
            ))
        })
}

/// Why a second pin of the same document is refused: which pin shows it, and who pinned it.
fn already_pinned(pinned: &PinView) -> String {
    let by = pinned.links.first().map_or_else(
        || "pinned by hand".to_owned(),
        |pr| format!("pinned by overlord when {pr} merged"),
    );
    format!(
        "this document is already pinned: {} \"{}\" ({by}); rename it with the `pin_edit` tool (`id`, `title`)",
        pinned.id, pinned.title
    )
}

async fn pin_add(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main(&k.db, &k.key, &PIN_GATE, &k.caller)?;
    let links = links(&ctx).unwrap_or_default();
    let cmd = ctx.args.str("cmd").map(str::to_owned);
    let until = checked_until(&ctx.env, ctx.principal.as_ref(), &k, until_of(&ctx)?).await?;
    let expires_in = ctx.args.str("expires").map(parse_span).transpose()?;
    let db = k.db();
    let doc = match ctx.args.str("doc") {
        None => None,
        Some(_) if cmd.is_some() || !links.is_empty() => {
            return Err(Error::refused("a document pin has no command or links"));
        }
        Some(given) => {
            let path = doc_path(&db, &ctx, given)?;
            if let Some(pinned) = Store::new(&db, &k.key).same_document(&path)? {
                return Err(Error::refused(already_pinned(&pinned)));
            }
            Some(path)
        }
    };
    let keep_kind = ctx.args.str("keepKind").map(KeepKind::parse).transpose()?;
    let input = PinInput {
        title: ctx.required("title")?.to_owned(),
        text: ctx.args.str("text").unwrap_or_default().to_owned(),
        links,
        cmd,
        level: parse_level(ctx.required("level")?)?,
        until,
        expires_in,
        doc,
    };
    json(Store::new(&db, &k.key).add_kept(ctx.now, &input, keep_kind)?)
}

fn pin_list(ctx: &Ctx) -> Result<Output, Error> {
    let pins = Store::new(ctx.db()?, ctx.key()?);
    json(if ctx.args.flag("all") {
        pins.list(true)?
    } else {
        pins.open_now(ctx.now)?
    })
}

async fn pin_edit(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main(&k.db, &k.key, &PIN_GATE, &k.caller)?;
    let until = ctx
        .args
        .str("until")
        .map(|until| {
            (!js_trim(until).is_empty())
                .then(|| parse_until(until))
                .transpose()
        })
        .transpose()?;
    let until = match until {
        Some(Some(until)) => {
            Some(checked_until(&ctx.env, ctx.principal.as_ref(), &k, Some(until)).await?)
        }
        other => other,
    };
    let db = k.db();
    let id = require_id(&db, IdTable::Pins, &k.key, ctx.required("id")?, "pin")?;
    if let Some(kind) = ctx.args.str("keepKind").map(KeepKind::parse).transpose()? {
        Store::new(&db, &k.key).set_keep_kind(&id, ctx.now, kind)?;
    }
    let change = PinChange {
        title: ctx.args.str("title").map(str::to_owned),
        text: ctx.args.str("text").map(str::to_owned),
        links: links(&ctx),
        cmd: ctx
            .args
            .str("cmd")
            .map(|cmd| (!js_trim(cmd).is_empty()).then(|| cmd.to_owned())),
        level: ctx.args.str("level").map(parse_level).transpose()?,
        until,
        expires_in: ctx.args.str("expires").map(parse_span).transpose()?,
    };
    json(Store::new(&db, &k.key).edit(&id, ctx.now, &change)?)
}

/// `pin resolve`: the sweeper alone closes a note whose end condition it verified, recording its evidence on the note.
async fn pin_resolve(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &PIN_RESOLVE_GATE, &k.caller)?;
    let is_sweeper = profile_in(&k.db(), &k.key, &session)?
        .is_some_and(|(profile, main)| profile == Profile::Sweeper && !main);
    if !is_sweeper {
        return Err(Error::refused(format!(
            "only the sweeper {} (you are {session}): {}",
            PIN_RESOLVE_GATE.does, PIN_RESOLVE_GATE.instead
        )));
    }
    let db = k.db();
    let id = require_id(&db, IdTable::Pins, &k.key, ctx.required("id")?, "pin")?;
    json(Store::new(&db, &k.key).resolve(&id, ctx.now, &session, ctx.required("evidence")?)?)
}

async fn pin_done(ctx: Ctx) -> Result<Output, Error> {
    pin_set_done(ctx, false)
}

async fn pin_undone(ctx: Ctx) -> Result<Output, Error> {
    pin_set_done(ctx, true)
}

/// `pin done`, or `pin undone` bringing a done pin back.
fn pin_set_done(mut ctx: Ctx, undone: bool) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    // The panel's `d`: the user's own hand on a row. The trust boundary is the keypress, as for `todo add --source
    // panel`: a session forging the flag is out of this check's reach.
    if !ctx.args.flag("panel") {
        require_main(&k.db, &k.key, &PIN_GATE, &k.caller)?;
    }
    let db = k.db();
    let id = require_id(&db, IdTable::Pins, &k.key, ctx.required("id")?, "pin")?;
    let pins = Store::new(&db, &k.key);
    json(if undone {
        pins.undone(&id, ctx.now)?
    } else {
        pins.done(&id, ctx.now)?
    })
}

async fn id(ctx: Ctx) -> Result<Output, Error> {
    if crate::vigie::config::enabled(&ctx.env)? {
        return crate::vigie::ids::which(ctx).await;
    }
    json(which_id(ctx.db()?, ctx.key()?, ctx.required("id")?)?)
}

async fn status_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    let swarm = Swarm::of(db, &ctx.env, Arc::clone(&ctx.clock), ctx.rpc()?)?;
    json(status(&swarm, &key, &Sections).await?)
}

/// `session list`: the live workers and bare sessions with their idleness. Each row is the session's own fields.
fn session_list(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    let opts = ListOptions {
        include_retired: ctx.args.flag("all"),
        scope: ListScope::Every,
        include_main: false,
    };
    let mut rows = Vec::new();
    for session in list_sessions(db, key, ctx.now, opts)? {
        if !matches!(session.profile, Some(Profile::Worker) | None)
            || (ctx.args.flag("idle") && !session.idle)
            || (ctx.args.flag("scaleIn") && !session.scale_in)
        {
            continue;
        }
        rows.push(serde_json::to_value(&session).map_err(Error::internal)?);
    }
    Ok(Output::Json(Value::Array(rows)))
}

/// `table`: the subject table the main session shows, markdown; `--json` prints the workspace, its tickets and its
/// sessions.
fn table_verb(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let key = ctx.key()?;
    let all = ctx.args.flag("all");
    if ctx.args.flag("json") {
        return json(table_json(db, key, all, ctx.now)?);
    }
    Ok(Output::Text(render_table(db, key, all, ctx.now)?))
}

/// `brief`: the caller's own prompt file as overlordd last wrote it (the common prompt, the merge procedure when it reads
/// it, then its brief: what its agent appended at start), so a session off overlordd's host re-reads it without the file.
/// A session reads its own alone (its token's workspace); the user names the session with `--session`.
fn brief(ctx: &Ctx) -> Result<Output, Error> {
    let named = ctx.args.str("session");
    let (key, session) =
        if let Some(Principal::Session { name, workspace }) = ctx.caller().principal {
            if let Some(other) = named.filter(|n| *n != name) {
                return Err(Error::refused(format!(
                    "a brief is its own session's: you are {name}, not {other}"
                )));
            }
            (workspace, name)
        } else {
            let Some(session) = named else {
                return Err(Error::refused(
                    "name the session whose brief to print: --session <name>",
                ));
            };
            if !session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(Error::refused(format!("not a session name: {session}")));
            }
            (ctx.key()?.to_owned(), session.to_owned())
        };
    let path = session_prompt_path(
        &brief_dir(&key, StateDir::resolve(&ctx.env)?.path()),
        &session,
    );
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Output::Text(text.trim_end_matches('\n').to_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(Error::refused(format!("{session} has no brief in {key}")))
        }
        Err(e) => Err(e.into()),
    }
}

/// Replace the stubs of layer 06's verbs.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("workspaces", Handler::sync(|ctx| workspaces(&ctx)))?;
    registry.set("init", Handler::async_fn(init))?;
    registry.set("rename", Handler::sync(|ctx| rename(&ctx)))?;
    registry.set("whoami", Handler::async_fn(whoami))?;
    registry.set("session add", Handler::sync(|ctx| session_add(&ctx)))?;
    registry.set("session retire", Handler::sync(|ctx| session_retire(&ctx)))?;
    registry.set("pin add", Handler::async_fn(pin_add))?;
    registry.set("pin list", Handler::sync(|ctx| pin_list(&ctx)))?;
    registry.set("pin edit", Handler::async_fn(pin_edit))?;
    registry.set("pin resolve", Handler::async_fn(pin_resolve))?;
    registry.set("pin done", Handler::async_fn(pin_done))?;
    registry.set("pin undone", Handler::async_fn(pin_undone))?;
    registry.set("id", Handler::async_fn(id))?;
    registry.set("session list", Handler::sync(|ctx| session_list(&ctx)))?;
    registry.set("table", Handler::sync(|ctx| table_verb(&ctx)))?;
    registry.set("status", Handler::async_fn(status_verb))?;
    registry.set("brief", Handler::sync(|ctx| brief(&ctx)))?;
    Ok(())
}
