//! Layer 06's verbs: `workspaces`, `init`, `rename`, `whoami`, `session add|retire|list|capacity` (the rest of
//! `session` is layer 12's), `id` and `status`.

use std::sync::Arc;

use overlord_core::Error;
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry, json};
use crate::caller::{Gate, Principal, profile_in, proven_spawned, require_main_or_user};
use crate::merge::slots::tell_trains_ended_by_rename;
use crate::notice::RpcNotify;
use crate::profile::Profile;
use crate::store::sessions::{
    ListOptions, ListScope, NewSession, SessionLoad, add_session, list_sessions,
    name_held_elsewhere, retire_worker,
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
    // The same name in this workspace is the row `add_session` updates.
    if let Some(other) = name_held_elsewhere(db.conn(), key, name)? {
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
    registry.set("id", Handler::async_fn(id))?;
    registry.set("session list", Handler::sync(|ctx| session_list(&ctx)))?;
    registry.set("table", Handler::sync(|ctx| table_verb(&ctx)))?;
    registry.set("status", Handler::async_fn(status_verb))?;
    registry.set("brief", Handler::sync(|ctx| brief(&ctx)))?;
    Ok(())
}
