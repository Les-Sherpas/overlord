//! The swarm's lifecycle verbs: `create`, `spawn`, `wait-joined`, `retire`, `dispatch`,
//! `restart`, `reinject`, `stop`; and `session set-model`, `session restart`.
//!
//! Light ticket model: no Coordinator, so the dispatch and relaunch gates are the main session's or the user's
//! (`require_main_or_user`), and `spawn`/`dispatch` take no `--role`.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::placement::{PlacementInputs, Target};

use super::{Ctx, Handler, Output, Registry, json};
use crate::caller::{Caller, Gate, require_main_or_user, require_main_or_user_at};
use crate::profile::Profile;
use crate::store::tickets::checked_title;
use crate::swarm::Swarm;
use crate::swarm::brief::refuse_unrendered;
use crate::swarm::dispatch::{Dispatch, dispatch};
use crate::swarm::rebrief::rebrief;
use crate::swarm::restart::{RestartSpec, Resume, main_session_file, restart_main, resume_main};
use crate::swarm::sessions_life::{
    CreateSpec, JOIN_TIMEOUT, create, retire, spawn_session, wait_joined,
};
use crate::swarm::set_model::{LiveCatalog, SetModelOptions, restart_session, set_model};
use crate::swarm::stop::stop;
use crate::vocab::vocabulary;

const INSTEAD: &str = "message the main session (`write` to its `agent://<pid>`)";

/// Staffing the workspace is the main session's.
const STAFF_GATE: Gate = Gate {
    does: "dispatches, spawns and retires sessions",
    instead: INSTEAD,
};

/// A dispatch is the main session's.
const DISPATCH_GATE: Gate = Gate {
    does: "dispatches tickets",
    instead: INSTEAD,
};

/// A workspace's life, its creation, its main session's restart, its stop: the main session's or the user's.
const WORKSPACE_GATE: Gate = Gate {
    does: "creates, restarts and stops workspaces",
    instead: INSTEAD,
};

const RESTART_GATE: Gate = Gate {
    does: "restarts a session's agent",
    instead: INSTEAD,
};

const MAIN_RESTART_GATE: Gate = Gate {
    does: "restarts the main session's agent",
    instead: INSTEAD,
};

const SET_MODEL_GATE: Gate = Gate {
    does: "switches a session's model",
    instead: INSTEAD,
};

/// A keyed verb's swarm, key and caller, moved out of its `Ctx`.
struct Keyed {
    swarm: Swarm,
    key: String,
    caller: Caller,
}

impl Keyed {
    fn of(ctx: &mut Ctx) -> Result<Keyed, Error> {
        let db = ctx.take_db()?;
        let key = ctx.key()?.to_owned();
        Ok(Keyed {
            swarm: Swarm::of(db, &ctx.env, Arc::clone(&ctx.clock), ctx.rpc()?)?,
            key,
            caller: ctx.caller(),
        })
    }
}

fn catalog(ctx: &Ctx) -> SetModelOptions {
    SetModelOptions {
        catalog: Some(Arc::new(LiveCatalog {
            env: ctx.env.clone(),
        })),
        ..SetModelOptions::default()
    }
}

async fn create_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user_at(&k.swarm.db, &k.key, &WORKSPACE_GATE, &k.caller)?;
    let repo = ctx.inputs.repo_arg(ctx.args.str("repo"))?;
    let spec = CreateSpec {
        size: ctx.required_int("size")?,
        model: ctx.required("model")?,
        name: ctx.args.str("name"),
        repo: repo.as_deref(),
    };
    json(create(&k.swarm, ctx.exec.as_ref(), &k.key, &spec).await?)
}

async fn spawn_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.swarm.db, &k.key, &STAFF_GATE, &k.caller)?;
    json(spawn_session(&k.swarm, &k.key, ctx.args.str("model")).await?)
}

async fn wait_joined_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let names = ctx.args.strs("names").unwrap_or_default().to_vec();
    let timeout = ctx.args.int("timeout").unwrap_or(JOIN_TIMEOUT);
    json(wait_joined(&k.swarm, &k.key, &names, timeout).await?)
}

async fn retire_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.swarm.db, &k.key, &STAFF_GATE, &k.caller)?;
    json(retire(&k.swarm, &k.key, ctx.required("name")?).await?)
}

async fn dispatch_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let by = require_main_or_user(&k.swarm.db, &k.key, &DISPATCH_GATE, &k.caller)?;
    let body = ctx.inputs.text(ctx.required("bodyFile")?)?;
    {
        let vocab = vocabulary(&k.swarm.db(), &k.key)?;
        refuse_unrendered(&body, &k.key, &vocab, "the dispatch body")?;
    }
    let todos = ctx.args.strs("todo").unwrap_or_default().to_vec();
    let repo = ctx.inputs.repo_arg(ctx.args.str("repo"))?;
    let role = match ctx.args.str("profile") {
        None => crate::roles::TicketRole::builtin(Profile::Worker),
        Some(name) => crate::roles::ticket_role(&k.swarm.db(), &k.key, name)?,
    };
    let placement = PlacementInputs {
        target: ctx.args.str("on").map(Target::named),
        estimate_minutes: ctx
            .args
            .int("estimateMinutes")
            .map(|minutes| {
                u32::try_from(minutes).map_err(|_| {
                    Error::refused(format!(
                        "--estimate-minutes {minutes}: a whole number of minutes, 0 or more"
                    ))
                })
            })
            .transpose()?,
        durable: ctx.args.flag("durable"),
        needs: ctx.args.strs("needs").unwrap_or_default().to_vec(),
    };
    let d = Dispatch {
        to: ctx.args.str("to"),
        slug: ctx.required("slug")?,
        title: checked_title(ctx.required("title")?)?,
        body: &body,
        repo: repo.as_deref(),
        todos: &todos,
        opened_by: by.as_deref(),
        follows: ctx.args.str("follows"),
        project: project_pick(&ctx)?,
        profile: role.profile,
        custom: role.custom.as_ref(),
        model: None,
        placement: &placement,
    };
    json(dispatch(&k.swarm, ctx.exec.as_ref(), &k.key, &d).await?)
}

/// The project `projectKey` and `projectTitle` name; none without a key, and a title alone is refused.
pub(super) fn project_pick(
    ctx: &Ctx,
) -> Result<Option<crate::store::projects::ProjectPick<'_>>, Error> {
    let title = ctx.args.str("projectTitle");
    match ctx.args.str("projectKey") {
        Some(key) => Ok(Some(crate::store::projects::ProjectPick { key, title })),
        None if title.is_some() => Err(Error::refused(
            "--project-title names the project --project-key creates: give the key too",
        )),
        None => Ok(None),
    }
}

async fn restart_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user_at(&k.swarm.db, &k.key, &WORKSPACE_GATE, &k.caller)?;
    let spec = RestartSpec {
        model: ctx.required("model")?,
        main: ctx.args.str("main"),
        force: ctx.args.flag("force"),
    };
    json(restart_main(&k.swarm, &k.key, &spec).await?)
}

async fn reinject_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    json(rebrief(&k.swarm, &k.key, true).await?)
}

async fn stop_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.swarm.db, &k.key, &WORKSPACE_GATE, &k.caller)?;
    json(stop(&k.swarm, &k.key, ctx.args.flag("closeWorking")).await?)
}

async fn session_set_model(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.swarm.db, &k.key, &SET_MODEL_GATE, &k.caller)?;
    let options = catalog(&ctx);
    json(
        set_model(
            &k.swarm,
            &k.key,
            ctx.required("name")?,
            ctx.required("model")?,
            &options,
        )
        .await?,
    )
}

async fn session_restart(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.swarm.db, &k.key, &RESTART_GATE, &k.caller)?;
    let options = SetModelOptions {
        force: ctx.args.flag("force"),
        ..catalog(&ctx)
    };
    json(
        restart_session(
            &k.swarm,
            &k.key,
            ctx.required("name")?,
            ctx.args.str("model"),
            &options,
        )
        .await?,
    )
}

/// `main restart`: the restart is checked now (a session file to resume) and runs in the background once the main
/// session's turn ends, so the call returns while the turn it was made in is still going.
async fn main_restart(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.swarm.db, &k.key, &MAIN_RESTART_GATE, &k.caller)?;
    let (main, session) = main_session_file(&k.swarm, &k.key).await?;
    let how = if ctx.args.flag("mcpOnly") {
        Resume::McpReload
    } else {
        Resume::Restart
    };
    let (swarm, key) = (k.swarm, k.key);
    tokio::spawn(async move {
        if let Err(e) = resume_main(&swarm, &key, how).await {
            tracing::error!("main restart of {key} failed: {}", e.message());
        }
    });
    json(serde_json::json!({
        "main": main,
        "session": session,
        "runs": match how {
            Resume::Restart => "restart, once its current turn ends, on this same session file",
            Resume::McpReload => "/mcp reload, once its current turn ends",
        },
    }))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("create", Handler::async_fn(create_verb))?;
    registry.set("spawn", Handler::async_fn(spawn_verb))?;
    registry.set("wait-joined", Handler::async_fn(wait_joined_verb))?;
    registry.set("retire", Handler::async_fn(retire_verb))?;
    registry.set("dispatch", Handler::async_fn(dispatch_verb))?;
    registry.set("restart", Handler::async_fn(restart_verb))?;
    registry.set("reinject", Handler::async_fn(reinject_verb))?;
    registry.set("stop", Handler::async_fn(stop_verb))?;
    registry.set("session set-model", Handler::async_fn(session_set_model))?;
    registry.set("session restart", Handler::async_fn(session_restart))?;
    registry.set("main restart", Handler::async_fn(main_restart))?;
    Ok(())
}
