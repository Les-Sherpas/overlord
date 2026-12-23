//! Switching a live session's or special role's agent to another model in place
//! ([`set_model`]), the hung-session pass's relaunch on the same model (`keep`), and `session restart` ([`restart_session`]),
//! which starts a dead agent again on its recorded session.
//!
//! Light ticket model: a session has no dispatch role, so no role procedure is appended to a relaunch.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::json::{js_number, repr};
use overlord_core::state::{StateDir, open_lock_file};
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};

use super::Swarm;
use super::launch::{Starting, launch_for, start_session};
use super::models::{Catalog, fetch_picker, resolve_enabled};
use super::panes::session_dir;
use super::restore::restore_one;
use crate::future::BoxFuture;
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::profile::Profile;
use crate::role_models::RoleLaunch;
use crate::session_files::session::SessionModel;
use crate::session_host::{AgentProcess, Launch, PROGRAM, agent_pid, argv_model, argv_value};
use crate::store::overrides::drop_override;
use crate::store::sessions;
use crate::store::sessions::{
    RecordedModel, Session, is_member, main_session, read_session, session_load, standing_sessions,
};

/// Seconds a launch on a session file that is missing gets, before one fresh retry: the agent exits at once on it.
const FRESH_WINDOW: f64 = 5.0;

pub mod stop_agent;

/// Re-exported for importers that predate [`stop_agent`] (`cli/subject.rs`, tests).
pub use stop_agent::{StopFn, sigterm, stop_and_wait, stop_timeout};

/// A value the refusal messages quote: the quoted text, or `None` when absent. The format is the messages' established
/// wording, kept byte for byte.
fn quoted_or_none(value: Option<&str>) -> String {
    value.map_or_else(|| "None".to_owned(), repr)
}

/// A pid the refusal messages quote, or `None` when absent.
fn pid_or_none(value: Option<u32>) -> String {
    value.map_or_else(|| "None".to_owned(), |p| p.to_string())
}

/// Where the enabled `provider/id` catalog comes from: Overlord's providers in production.
pub trait CatalogSource: Send + Sync + std::fmt::Debug {
    fn catalog(&self) -> BoxFuture<'_, Catalog>;
}

/// The enabled models and the efforts offered in OMP's picker.
#[derive(Debug, Clone)]
pub struct LiveCatalog {
    pub env: Env,
}

impl CatalogSource for LiveCatalog {
    fn catalog(&self) -> BoxFuture<'_, Catalog> {
        Box::pin(fetch_picker(&self.env))
    }
}

/// `SetModelOptions`.
#[derive(Clone, Default)]
pub struct SetModelOptions {
    /// An already resolved effort for the exact `model` argument, never a selector suffix.
    pub exact_effort: Option<String>,
    /// Seconds to wait for an agent to stop and to come back; [`STOP_TIMEOUT`](crate::rpc::supervisor::STOP_TIMEOUT)
    /// when none.
    pub timeout: Option<f64>,
    /// The seam replacing `kill(2)`; [`sigterm`] when none.
    pub stop: Option<Arc<StopFn>>,
    /// A restart stops a running agent and relaunches it, instead of refusing.
    pub force: bool,
    /// Resolve a supplied selector from this enabled catalog before touching the pane.
    pub catalog: Option<Arc<dyn CatalogSource>>,
    /// Relaunch on the saved exact choice or the running agent's startup model, recording nothing.
    pub keep: bool,
    /// Switch the agent in place but record nothing on its row: the provider fallback's temporary override, which the
    /// session's own model outlives.
    pub temporary: bool,
}

impl std::fmt::Debug for SetModelOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetModelOptions")
            .field("timeout", &self.timeout)
            .field("force", &self.force)
            .field("catalog", &self.catalog)
            .field("keep", &self.keep)
            .field("temporary", &self.temporary)
            .finish_non_exhaustive()
    }
}

/// Whose agent is relaunched: a special role or a plain session.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    profile: Option<Profile>,
    pane: Option<String>,
}

impl Target {
    fn session_profile(&self) -> Profile {
        self.profile.unwrap_or(Profile::Worker)
    }
}

/// The session `name` is, refused when it is retired.
fn relaunch_target(db: &Db, key: &str, name: &str, now: f64) -> Result<Target, Error> {
    let Some((special, profile)) = standing_sessions(db, key)?
        .into_iter()
        .find(|a| a.name == name)
        .and_then(|a| a.profile.map(|p| (a, p)))
    else {
        let session = session_load(db, key, name, now)?.session;
        if session.retired_ts.is_some() {
            return Err(Error::refused(format!("{name} is retired")));
        }
        return Ok(Target {
            profile: None,
            pane: session.pane,
        });
    };
    Ok(Target {
        profile: Some(profile),
        pane: special.pane,
    })
}

/// A relaunch that records nothing (`keep`, a temporary override, a plain restart) leaves the row alone.
fn record_model(
    s: &Swarm,
    key: &str,
    name: &str,
    record: Option<RecordedModel<'_>>,
) -> Result<(), Error> {
    match record {
        Some(RecordedModel::Exact { model, effort }) => {
            sessions::write_model(&s.db(), key, name, Some(model), effort)
        }
        Some(RecordedModel::Legacy(model)) => {
            sessions::set_model(&s.db(), key, name, Some(model).filter(|m| !m.is_empty()))
        }
        None => Ok(()),
    }
}

/// Wait for the relaunched agent on `session` and `model`, `timeout` seconds from its start.
async fn await_relaunch(
    s: &Swarm,
    pane: &str,
    session: Option<&str>,
    model: Option<&SessionModel>,
    timeout: f64,
) -> Result<AgentProcess, Error> {
    let deadline = s.now() + timeout;
    loop {
        let back = match agent_pid(s.host.as_ref(), pane).await? {
            Some(back)
                if session.is_none_or(|session| back.argv.iter().any(|a| a == session))
                    && model.is_none_or(|m| {
                        argv_value(&back.argv, "--model") == Some(m.model.as_str())
                            && argv_value(&back.argv, "--thinking") == m.thinking.as_deref()
                    }) =>
            {
                return Ok(back);
            }
            back => back,
        };
        if s.now() >= deadline {
            return Err(Error::refused(format!(
                "the agent did not come back in {pane} on {} within {}s (foreground argv {})",
                model.map_or_else(|| "the default model".to_owned(), SessionModel::label),
                js_number(timeout),
                serde_json::to_string(back.as_ref().map_or(&[][..], |b| b.argv.as_slice()))
                    .unwrap_or_default()
            )));
        }
        s.clock.sleep(Duration::from_secs(1)).await;
    }
}

/// How a session's row takes the model a relaunch or a switch names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recording {
    /// A `set-model`: the row records it, and a restart keeps it.
    Model,
    /// The provider fallback's override: the row keeps its own model, and `store::overrides` holds the move.
    Temporary,
    /// The hung-session pass's `keep`: the row keeps its own model, and the session runs the model it was started on.
    Keep,
}

impl Recording {
    fn choice<'a>(
        self,
        requested: Option<&'a str>,
        resolved: Option<&'a SessionModel>,
    ) -> Option<RecordedModel<'a>> {
        if self != Self::Model {
            return None;
        }
        requested.map(|model| match resolved {
            Some(choice) if !model.is_empty() => RecordedModel::from(choice),
            _ => RecordedModel::Legacy(model),
        })
    }
}

/// Bring back a stopped session through restore, which uses its permanent row. A temporary switch requires a live agent.
async fn bring_back(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    recording: Recording,
    resolved: Option<&SessionModel>,
    why: &str,
) -> Result<Value, Error> {
    if recording == Recording::Temporary {
        return Err(Error::refused(format!(
            "{why}; cannot temporarily switch a stopped session"
        )));
    }
    record_model(s, key, name, recording.choice(Some(model), resolved))?;
    let out = match restore_one(s, key, name).await {
        Ok(out) => out,
        Err(Error::Refused { message, .. }) => {
            let kept = if recording == Recording::Model {
                String::new()
            } else {
                format!(
                    "{} is recorded, but ",
                    if model.is_empty() {
                        "the default model"
                    } else {
                        model
                    }
                )
            };
            return Err(Error::refused(format!("{why}; {kept}{message}")));
        }
        Err(e) => return Err(e),
    };
    tracing::info!(
        "set-model {name}: {why}; brought back in {} ({})",
        out.pane.as_deref().unwrap_or(""),
        out.action
    );
    Ok(json!({
        "name": name,
        "pane": out.pane,
        "model": model,
        "restored": out.action,
        "why": why,
    }))
}

/// What [`live_target`] found: a running pane of the session's own, or the session brought back already.
enum Live {
    Running {
        target: Target,
        pane_id: String,
        program: Option<String>,
        session: Option<String>,
        named: Option<SessionModel>,
    },
    Back(Value),
}

/// The guards a relaunch and a restart share: not the main session, not retired, `model` in
/// the catalog, a pane of its own that is not a main session pane, and a session of the workspace. A session with no pane,
/// or whose pane is gone, is brought back instead (recording `model` unless `keep`).
async fn live_target(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    recording: Recording,
    options: &SetModelOptions,
) -> Result<Live, Error> {
    let main = main_session(&s.db(), key)?;
    if name == main.name {
        return Err(Error::refused(format!(
            "no session {} in workspace {}",
            repr(name),
            repr(key)
        )));
    }
    let target = relaunch_target(&s.db(), key, name, s.now())?;
    let named = match (&options.exact_effort, &options.catalog) {
        (Some(effort), _) => {
            let choice = SessionModel {
                model: model.to_owned(),
                thinking: (effort != "inherit").then(|| effort.clone()),
            };
            s.models.validate_choice(&choice).await?;
            Some(choice)
        }
        (None, Some(catalog)) if !model.is_empty() => {
            Some(resolve_enabled(model, &catalog.catalog().await?)?)
        }
        _ => None,
    };
    let pane_id = target.pane.clone().filter(|p| !p.is_empty());
    if pane_id.is_some() && pane_id == main.pane {
        return Err(Error::refused(format!(
            "{name} has no pane of its own recorded ({})",
            quoted_or_none(pane_id.as_deref())
        )));
    }
    let Some(pane_id) = pane_id else {
        let why = format!("{name} has no pane recorded");
        return Ok(Live::Back(
            bring_back(s, key, name, model, recording, named.as_ref(), &why).await?,
        ));
    };
    let Some(pane) = s.host.status(&pane_id).await? else {
        let why = format!("{name}'s pane {pane_id} is gone");
        return Ok(Live::Back(
            bring_back(s, key, name, model, recording, named.as_ref(), &why).await?,
        ));
    };
    if s.host.is_main(&pane).await? {
        return Err(Error::refused(format!(
            "refused: {pane_id} is a main session pane"
        )));
    }
    assert_member(&s.db(), name, key)?;
    Ok(Live::Running {
        target,
        pane_id,
        program: pane.session,
        session: pane.env_session.and_then(|s| s.value),
        named,
    })
}

/// The live agent a relaunch switches or stops.
struct Running<'a> {
    key: &'a str,
    name: &'a str,
    target: Target,
    pane_id: String,
    session: String,
    pid: u32,
}

/// Switch the running agent without stopping it, and record a permanent selection as separate fields.
async fn switch_in_place(
    s: &Swarm,
    run: &Running<'_>,
    want: &SessionModel,
    requested: &str,
    recording: Recording,
) -> Result<Value, Error> {
    let applied = s.host.switch_model(&run.pane_id, want).await?;
    let record = recording.choice(Some(requested), Some(&applied));
    record_model(s, run.key, run.name, record)?;
    let launched = applied.label();
    tracing::info!(
        "set-model {} in {} switched to {launched} in place, pid {}",
        run.name,
        run.pane_id,
        run.pid
    );
    Ok(json!({
        "name": run.name,
        "pane": run.pane_id,
        "session": run.session,
        "model": launched,
        "pid": run.pid,
        "switched": true,
    }))
}

/// Stop the running agent and start it again on its session, recording a permanent selection on its row.
async fn stop_and_relaunch(
    s: &Swarm,
    run: &Running<'_>,
    launch: Option<&SessionModel>,
    model_exact: bool,
    record: Option<RecordedModel<'_>>,
    options: &SetModelOptions,
) -> Result<Value, Error> {
    let timeout = options.timeout.unwrap_or_else(stop_timeout);
    let stop = options.stop.as_deref().unwrap_or(&sigterm);
    if !stop_and_wait(s, &run.pane_id, run.pid, timeout, stop).await? {
        return Err(Error::refused(format!(
            "the agent pid {} in {} did not exit within {}s after SIGTERM; nothing relaunched, and it may still be running",
            run.pid,
            run.pane_id,
            js_number(timeout)
        )));
    }
    assert_member(&s.db(), run.name, run.key)?;
    record_model(s, run.key, run.name, record)?;
    let seat = Seat {
        key: run.key,
        name: run.name,
        target: &run.target,
        pane: &run.pane_id,
        session: &run.session,
        model_exact,
    };
    let (back, recorded) = relaunch(s, &seat, launch, timeout).await?;
    let launched = launch.map_or_else(String::new, SessionModel::label);
    tracing::info!(
        "set-model {} in {} to {}, pid {}",
        run.name,
        run.pane_id,
        if launched.is_empty() {
            "default"
        } else {
            &launched
        },
        back.pid
    );
    Ok(json!({
        "name": run.name,
        "pane": run.pane_id,
        "session": run.session,
        "model": launched,
        "pid": back.pid,
        "recorded": recorded,
    }))
}

/// Switch a live session's or special role's agent to `model` in place (`SessionHost::switch_model`), recording it on
/// its own row; a session whose home is gone or runs no child is brought back on it. `keep` relaunches instead (a hung
/// agent needs a new process): SIGTERM, then started again on its session.
async fn relaunch_model(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    options: &SetModelOptions,
) -> Result<Value, Error> {
    let keep = options.keep;
    let temporary = options.temporary;
    let recording = if keep {
        Recording::Keep
    } else if temporary {
        Recording::Temporary
    } else {
        Recording::Model
    };
    let (target, pane_id, program, session, named) =
        match live_target(s, key, name, model, recording, options).await? {
            Live::Back(result) => return Ok(result),
            Live::Running {
                target,
                pane_id,
                program,
                session,
                named,
            } => (target, pane_id, program, session, named),
        };
    // Asking for the foreground can wake a hibernated child.
    let saved = if keep {
        recorded_choice(s, key, name, &target).await?
    } else {
        None
    };
    let running = agent_pid(s.host.as_ref(), &pane_id).await?;
    let pid = running.as_ref().map(|r| r.pid);
    if program.is_none() && pid.is_none() {
        let why = format!("no agent runs in {pane_id}");
        return bring_back(s, key, name, model, recording, named.as_ref(), &why).await;
    }
    let (Some(session), Some(pid), true) = (
        session.clone().filter(|s| !s.is_empty()),
        pid,
        program.as_deref() == Some(PROGRAM),
    ) else {
        return Err(Error::refused(format!(
            "no session to keep in {pane_id} (agent {}, session {}, pid {})",
            quoted_or_none(program.as_deref()),
            quoted_or_none(session.as_deref()),
            pid_or_none(pid)
        )));
    };
    let run = Running {
        key,
        name,
        target,
        pane_id,
        session,
        pid,
    };
    let (launch, model_exact) = if keep {
        match saved {
            Some((choice, true)) => (Some(choice), true),
            _ => match running.as_ref().and_then(|r| argv_selection(&r.argv)) {
                Some(choice) => (Some(resolve_argv_model(s, choice).await?), false),
                None if model.is_empty() => (None, false),
                None => requested_model(s, key, name, &run.target, model, named).await?,
            },
        }
    } else {
        requested_model(s, key, name, &run.target, model, named).await?
    };
    if !keep && let Some(want) = &launch {
        return switch_in_place(s, &run, want, model, recording).await;
    }
    let record = recording.choice(Some(model), launch.as_ref());
    stop_and_relaunch(s, &run, launch.as_ref(), model_exact, record, options).await
}

/// Model mutations also run in CLI child processes with separate DB connections. Lock just this session
/// across processes, until the child switch/relaunch and its DB record are both done.
pub(crate) async fn lock_model(env: &Env, key: &str, name: &str) -> Result<File, Error> {
    let path = StateDir::resolve(env)?
        .path()
        .join("model-locks")
        .join(crate::digest::sha256_hex(key.as_bytes()))
        .join(crate::digest::sha256_hex(name.as_bytes()));
    tokio::task::spawn_blocking(move || {
        let file = open_lock_file(&path)?;
        file.lock().map_err(|e| Error::io(&path, &e))?;
        Ok(file)
    })
    .await
    .map_err(Error::internal)?
}

/// Switch through OMP and clear a previously recorded temporary fallback on a manual switch.
pub async fn set_model(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    options: &SetModelOptions,
) -> Result<Value, Error> {
    let _guard = lock_model(&s.env, key, name).await?;
    set_model_held(s, key, name, model, options).await
}

/// As `set_model`, when the caller already holds this session's model lock.
pub(crate) async fn set_model_held(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    options: &SetModelOptions,
) -> Result<Value, Error> {
    let out = relaunch_model(s, key, name, model, options).await?;
    // A model set by hand is permanent: the provider fallback's override is over, whatever it covered.
    if !options.keep && !options.temporary {
        drop_override(&s.db(), key, name)?;
    }
    Ok(out)
}

/// The model a row with none of its own runs on. A plain session's role is the one its row records, a worker's when
/// it records none.
async fn inherited_model(
    s: &Swarm,
    key: &str,
    name: &str,
    t: &Target,
) -> Result<(Option<SessionModel>, bool), Error> {
    let launch = {
        let db = s.db();
        let role = match t.profile {
            Some(profile) => profile,
            None => read_session(&db, key, name)?
                .and_then(|a| a.profile)
                .unwrap_or(Profile::Worker),
        };
        RoleLaunch::read(&db, key, role)?
    };
    launch.launch_with_provenance(&s.env).await
}

async fn requested_model(
    s: &Swarm,
    key: &str,
    name: &str,
    target: &Target,
    model: &str,
    named: Option<SessionModel>,
) -> Result<(Option<SessionModel>, bool), Error> {
    match named {
        Some(choice) => Ok((Some(choice), true)),
        None if model.is_empty() => inherited_model(s, key, name, target).await,
        None => {
            let choice = s.models.resolve(model).await?;
            let exact = choice.model.contains('/');
            Ok((Some(choice), exact))
        }
    }
}

fn argv_selection(argv: &[String]) -> Option<SessionModel> {
    Some(SessionModel {
        model: argv_model(argv)?,
        thinking: argv_value(argv, "--thinking").map(str::to_owned),
    })
}

async fn resolve_argv_model(s: &Swarm, choice: SessionModel) -> Result<SessionModel, Error> {
    // Older launches encoded effort in the selector. A separately supplied effort makes the ID opaque.
    // Unqualified legacy selectors go to OMP as-is.
    if choice.thinking.is_none()
        && choice.model.contains('/')
        && choice
            .model
            .rsplit_once(':')
            .is_some_and(|(_, tail)| !tail.contains('/'))
    {
        s.models.resolve(&choice.model).await
    } else {
        Ok(choice)
    }
}

/// Read the saved choice, refusing an exact pair that no longer exists before the caller can stop or start a child.
async fn recorded_choice(
    s: &Swarm,
    key: &str,
    name: &str,
    target: &Target,
) -> Result<Option<(SessionModel, bool)>, Error> {
    let row = {
        let db = s.db();
        match target.profile {
            None => Some(session_load(&db, key, name, s.now())?.session),
            Some(_) => read_session(&db, key, name)?,
        }
    };
    let choice = row.and_then(
        |Session {
             model,
             model_effort,
             model_exact,
             ..
         }| {
            let exact = model_exact || model_effort.is_some();
            model.map(|model| {
                (
                    SessionModel {
                        model,
                        thinking: model_effort,
                    },
                    exact,
                )
            })
        },
    );
    if let Some((choice, true)) = &choice {
        s.models.validate_choice(choice).await?;
    }
    Ok(choice)
}

/// A saved exact choice tracks live switches that do not rewrite the running process's argv. A legacy row still
/// yields to the running agent's arguments when they name a model, and a row without a model inherits its role.
async fn restart_model(
    s: &Swarm,
    key: &str,
    name: &str,
    target: &Target,
    saved: Option<(SessionModel, bool)>,
    running: Option<&AgentProcess>,
) -> Result<(Option<SessionModel>, bool), Error> {
    match saved {
        Some((choice, true)) => Ok((Some(choice), true)),
        Some((choice, false)) => match running.and_then(|r| argv_selection(&r.argv)) {
            Some(choice) => Ok((Some(resolve_argv_model(s, choice).await?), false)),
            None if choice.model.contains('/') => {
                let choice = s.models.resolve(&choice.model).await?;
                let exact = choice.model.contains('/');
                Ok((Some(choice), exact))
            }
            None => Ok((Some(choice), false)),
        },
        // Clearing the override switches the running model without touching the old process's argv.
        None => inherited_model(s, key, name, target).await,
    }
}

/// `overlord session restart`: relaunch a session whose agent is gone on the recorded session. A pane where a session
/// still runs is refused (that is `set-model`'s job) unless `force`, which stops that agent and starts it again on its
/// session. `model` none starts it on the model it ran on (or `restore` would) and leaves its row alone; a given model is
/// validated first and recorded on the row.
pub async fn restart_session(
    s: &Swarm,
    key: &str,
    name: &str,
    model: Option<&str>,
    options: &SetModelOptions,
) -> Result<Value, Error> {
    let _guard = lock_model(&s.env, key, name).await?;
    // A model of none starts it on the recorded one and records nothing: `keep`.
    let recording = if model.is_none() {
        Recording::Keep
    } else if options.temporary {
        Recording::Temporary
    } else {
        Recording::Model
    };
    let out = restart(s, key, name, model, options, recording).await?;
    if recording == Recording::Model {
        drop_override(&s.db(), key, name)?;
    }
    Ok(out)
}

async fn restart(
    s: &Swarm,
    key: &str,
    name: &str,
    model: Option<&str>,
    options: &SetModelOptions,
    recording: Recording,
) -> Result<Value, Error> {
    let (target, pane_id, program, session, named) =
        match live_target(s, key, name, model.unwrap_or(""), recording, options).await? {
            Live::Back(result) => return Ok(result),
            Live::Running {
                target,
                pane_id,
                program,
                session,
                named,
            } => (target, pane_id, program, session, named),
        };
    // Asking for the foreground can wake a hibernated child.
    let saved = if model.is_none() {
        recorded_choice(s, key, name, &target).await?
    } else {
        None
    };
    let running = agent_pid(s.host.as_ref(), &pane_id).await?;
    let pid = running.as_ref().map(|r| r.pid);
    if pid.is_some() || program.is_some() {
        if !options.force {
            return Err(Error::refused(format!(
                "{name}'s pane {pane_id} still runs an agent ({}, pid {}); use set-model, or pass --force to stop \
                 and relaunch it",
                quoted_or_none(program.as_deref()),
                pid_or_none(pid)
            )));
        }
        let (Some(session), Some(running)) = (session.filter(|s| !s.is_empty()), running) else {
            return Err(Error::refused(format!(
                "no session to keep in {pane_id} (agent {}, pid {})",
                quoted_or_none(program.as_deref()),
                pid_or_none(pid)
            )));
        };
        let run = Running {
            key,
            name,
            target,
            pane_id,
            session,
            pid: running.pid,
        };
        let (launch, model_exact) = match model {
            Some(model) => requested_model(s, key, name, &run.target, model, named).await?,
            None => restart_model(s, key, name, &run.target, saved, Some(&running)).await?,
        };
        let record = recording.choice(model, launch.as_ref());
        return stop_and_relaunch(s, &run, launch.as_ref(), model_exact, record, options).await;
    }
    let session = match session {
        Some(session) => Some(session),
        None => sessions::session_file_of(&s.db(), key, name)?,
    };
    let Some(session) = session.filter(|s| !s.is_empty()) else {
        return Err(Error::refused(format!(
            "no session recorded for {name}; nothing to restore"
        )));
    };
    let (launch, model_exact) = match model {
        Some(model) => requested_model(s, key, name, &target, model, named).await?,
        None => restart_model(s, key, name, &target, saved, None).await?,
    };
    let launch = launch.as_ref();
    record_model(s, key, name, recording.choice(model, launch))?;
    let timeout = options.timeout.unwrap_or_else(stop_timeout);
    let seat = Seat {
        key,
        name,
        target: &target,
        pane: &pane_id,
        session: &session,
        model_exact,
    };
    let (back, recorded) = relaunch(s, &seat, launch, timeout).await?;
    let launched = launch.map_or_else(String::new, SessionModel::label);
    tracing::info!(
        "restart {name} in {pane_id} on {}, pid {}",
        if launched.is_empty() {
            "default"
        } else {
            &launched
        },
        back.pid
    );
    Ok(json!({
        "name": name,
        "pane": pane_id,
        "session": session,
        "model": launched,
        "pid": back.pid,
        "recorded": recorded,
    }))
}

/// Tell the main session when a launch went wrong where the panel cannot see it: each failed launch is one call, told
/// once from inside it, best effort.
async fn alert_launch(s: &Swarm, key: &str, name: &str, pane: &str, why: &str) {
    let subject = format!("{name}'s launch in {pane} went wrong");
    let body = format!(
        "**{name}** was launched in `{pane}`, but {why}.\n\nCheck its transcript, then restart it with your tool `session_restart`."
    );
    let notice = Notice {
        tag: "session-liveness",
        subject: &subject,
        from: OVERLORD,
        body: &body,
    };
    if let Err(e) = tell_main(s.notify.as_ref(), &s.db, key, &notice).await {
        tracing::warn!(
            "set-model {name}: the launch alert was not told: {}",
            e.message()
        );
    }
}

/// The session a [`relaunch`] starts again: named fields, since all but `target` are text a swap would not catch.
struct Seat<'a> {
    key: &'a str,
    name: &'a str,
    target: &'a Target,
    pane: &'a str,
    /// The agent's session file.
    session: &'a str,
    model_exact: bool,
}

/// Start the agent on the seat's session and `model` in its pane, no agent having the session open, and wait for it.
/// The session first records the selection, so a later resume of it without `--model` runs that model. One it cannot record
/// still gets its agent, then the call fails, naming that risk.
async fn relaunch(
    s: &Swarm,
    seat: &Seat<'_>,
    selection: Option<&SessionModel>,
    timeout: f64,
) -> Result<(AgentProcess, Vec<String>), Error> {
    let Seat {
        key,
        name,
        target,
        pane,
        session,
        model_exact,
    } = *seat;
    // The agent writes no session file before its first assistant message, so a session path can name a file that was
    // never there: nothing can resume from it, and it has no model to record.
    let missing = !Path::new(session).exists();
    let recorded = match selection {
        Some(want) if !missing => s.models.record(Path::new(session), want, s.now()),
        _ => Ok(Vec::new()),
    };
    start_session(
        s,
        pane,
        &start_launch(s, key, name, target, selection, model_exact, Some(session))?,
    )
    .await?;
    let window = if missing {
        timeout.min(FRESH_WINDOW)
    } else {
        timeout
    };
    let back = match await_relaunch(s, pane, Some(session), selection, window).await {
        Ok(back) => back,
        Err(e) if !missing => {
            alert_launch(s, key, name, pane, e.message()).await;
            return Err(e);
        }
        Err(_) => {
            tracing::info!(
                "set-model {name}: {session} is gone, starting a fresh session in {pane}"
            );
            start_session(
                s,
                pane,
                &start_launch(s, key, name, target, selection, model_exact, None)?,
            )
            .await?;
            match await_relaunch(s, pane, None, selection, timeout).await {
                Ok(back) => back,
                Err(again) => {
                    alert_launch(s, key, name, pane, again.message()).await;
                    return Err(again);
                }
            }
        }
    };
    match recorded {
        Ok(recorded) => Ok((back, recorded)),
        Err(e) => Err(Error::refused(format!(
            "{name} runs {} again (pid {}), but {session} does not record it ({}): its next resume runs the model the session last recorded",
            selection.map_or_else(|| "the default model".to_owned(), SessionModel::label),
            back.pid,
            e.message()
        ))),
    }
}

/// Refuse unless `name` is a session of `key` that is not retired. Membership, never liveness: a relaunch checks it
/// after stopping the child.
fn assert_member(db: &Db, name: &str, key: &str) -> Result<(), Error> {
    if is_member(db, key, name)? {
        return Ok(());
    }
    Err(Error::refused(format!(
        "{name} is not a session of {key}: relaunch refused"
    )))
}

/// The `host.start` arguments a relaunch shares: the brief as system prompt, env, model, restore, and a session's own
/// cwd (a role runs where its pane is).
fn start_launch(
    s: &Swarm,
    key: &str,
    name: &str,
    target: &Target,
    selection: Option<&SessionModel>,
    model_exact: bool,
    session: Option<&str>,
) -> Result<Launch, Error> {
    let state = s.state_dir()?;
    let cwd = match target.profile {
        None => Some(
            session_dir(name, state.path())?
                .to_string_lossy()
                .into_owned(),
        ),
        Some(_) => None,
    };
    let brief = {
        let db = s.db();
        match target.profile {
            None => session_load(&db, key, name, s.now())?.session.brief,
            Some(_) => read_session(&db, key, name)?.and_then(|a| a.brief),
        }
    };
    launch_for(
        s,
        key,
        &Starting {
            name,
            profile: Some(target.session_profile()),
            main: false,
            brief: brief.as_deref(),
            model: selection.map(|selection| selection.model.clone()),
            thinking: selection.and_then(|selection| selection.thinking.clone()),
            model_exact,
            cwd,
            restore: session.map(str::to_owned),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{pid_or_none, quoted_or_none};

    #[test]
    fn refusal_messages_quote_a_value_and_spell_an_absent_one_none() {
        assert_eq!(quoted_or_none(Some("omp")), "'omp'");
        assert_eq!(quoted_or_none(None), "None");
        assert_eq!(pid_or_none(Some(4242)), "4242");
        assert_eq!(pid_or_none(None), "None");
    }
}
