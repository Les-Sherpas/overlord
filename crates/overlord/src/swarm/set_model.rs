//! Switching a live session's or special role's agent to another model in place
//! ([`set_model`]), the hung-session pass's relaunch on the same model (`keep`), and `session restart` ([`restart_session`]),
//! which starts a dead agent again on its recorded session.
//!
//! Light ticket model: a session has no dispatch role, so no role procedure is appended to a relaunch.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::json::{js_number, repr};
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};

use super::Swarm;
use super::launch::{Starting, launch_for, start_session};
use super::models::{Catalog, enabled_models, fetch_catalog, resolve_enabled};
use super::panes::session_dir;
use super::restore::restore_one;
use crate::future::BoxFuture;
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::profile::Profile;
use crate::role_models::launch_choice;
use crate::session_files::session::SessionModel;
use crate::session_host::{AgentProcess, Launch, PROGRAM, agent_pid, argv_model, argv_value};
use crate::store::overrides::drop_override;
use crate::store::sessions;
use crate::store::sessions::{
    is_member, main_session, read_session, session_load, standing_sessions,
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

/// The enabled catalog Overlord's providers serve (`enabled_models(fetch_catalog(env))`).
#[derive(Debug, Clone)]
pub struct LiveCatalog {
    pub env: Env,
}

impl CatalogSource for LiveCatalog {
    fn catalog(&self) -> BoxFuture<'_, Catalog> {
        Box::pin(async move {
            let all = fetch_catalog(&self.env).await?;
            Ok(enabled_models(&all))
        })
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
    /// The enabled catalog `model` is validated against, before the pane is touched; none validates nothing.
    pub catalog: Option<Arc<dyn CatalogSource>>,
    /// Relaunch on the model the running agent was started with, recording nothing: the hung-session pass's restart.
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

/// Store `model` where `restore` and the spawn verbs read it back. An empty `model` stores none, so the row inherits the
/// workspace's again. A name with no row (the main session without an `sessions` row) stores nothing.
pub fn persist_model(db: &Db, key: &str, name: &str, model: &str) -> Result<(), Error> {
    let model = Some(model).filter(|m| !m.is_empty());
    sessions::set_model(db, key, name, model)
}

/// Store `record` on the row when the relaunch records a model: a relaunch that records nothing (`keep`, a temporary
/// override, a plain restart) leaves the row alone.
fn record_model(s: &Swarm, key: &str, name: &str, record: Option<&str>) -> Result<(), Error> {
    record.map_or(Ok(()), |model| persist_model(&s.db(), key, name, model))
}

/// Wait for the relaunched agent on `session` and `model`, `timeout` seconds from its start.
async fn await_relaunch(
    s: &Swarm,
    pane: &str,
    session: Option<&str>,
    model: &str,
    timeout: f64,
) -> Result<AgentProcess, Error> {
    let deadline = s.now() + timeout;
    loop {
        let back = agent_pid(s.host.as_ref(), pane).await?;
        let argv = back.as_ref().map_or_default(|b| b.argv.clone());
        if let Some(back) = back
            && session.is_none_or(|session| argv.iter().any(|a| a == session))
            && (model.is_empty() || argv.iter().any(|a| a == model))
        {
            return Ok(back);
        }
        if s.now() >= deadline {
            return Err(Error::refused(format!(
                "the agent did not come back in {pane} on {} within {}s (foreground argv {})",
                if model.is_empty() {
                    "the default model"
                } else {
                    model
                },
                js_number(timeout),
                serde_json::to_string(&argv).unwrap_or_default()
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

/// The session has no agent to stop: its home is gone or runs no child. Record the model (unless the move is
/// [`Recording::Temporary`] or [`Recording::Keep`]), then bring it back as a restore pass would (`restore_one`).
/// Refused when it still cannot start, with the model recorded all the same.
async fn bring_back(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    recording: Recording,
    why: &str,
) -> Result<Value, Error> {
    record_model(
        s,
        key,
        name,
        (recording == Recording::Model).then_some(model),
    )?;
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
        (Some(effort), _) => Some(SessionModel {
            model: model.to_owned(),
            thinking: Some(effort.clone()),
        }),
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
            bring_back(s, key, name, model, recording, &why).await?,
        ));
    };
    let Some(pane) = s.host.status(&pane_id).await? else {
        let why = format!("{name}'s pane {pane_id} is gone");
        return Ok(Live::Back(
            bring_back(s, key, name, model, recording, &why).await?,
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

/// Switch the running agent to `want` (`launched`, by its id) without stopping it, and record `model` on its row.
async fn switch_in_place(
    s: &Swarm,
    run: &Running<'_>,
    model: &str,
    launched: &str,
    want: &SessionModel,
    temporary: bool,
) -> Result<Value, Error> {
    s.host.switch_model(&run.pane_id, want).await?;
    if !temporary {
        persist_model(&s.db(), run.key, run.name, model)?;
    }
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

/// Stop the running agent and start it again on its session and `launched`, recording `record` on its row.
async fn stop_and_relaunch(
    s: &Swarm,
    run: &Running<'_>,
    launch: &SessionModel,
    want: Option<&SessionModel>,
    record: Option<&str>,
    timeout: f64,
    stop: &StopFn,
) -> Result<Value, Error> {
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
    };
    let (back, recorded) = relaunch(s, &seat, launch, timeout, want).await?;
    let launched = &launch.model;
    tracing::info!(
        "set-model {} in {} to {}, pid {}",
        run.name,
        run.pane_id,
        if launched.is_empty() {
            "default"
        } else {
            launched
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
    let running = agent_pid(s.host.as_ref(), &pane_id).await?;
    let pid = running.as_ref().map(|r| r.pid);
    if program.is_none() && pid.is_none() {
        let why = format!("no agent runs in {pane_id}");
        return bring_back(s, key, name, model, recording, &why).await;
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
    let launch = if keep {
        running
            .as_ref()
            .and_then(|r| argv_selection(&r.argv))
            .unwrap_or_else(|| legacy_selection(model.to_owned()))
    } else if model.is_empty() {
        // No model of its own: it runs on the one it inherits, not on the agent's default.
        inherited_model(&s.db(), key, name, &run.target)?
    } else {
        legacy_selection(model.to_owned())
    };
    let want = resolve_launch(s, &launch, named.filter(|_| launch.model == model)).await?;
    if !keep && let Some(want) = &want {
        return switch_in_place(s, &run, model, &launch.model, want, temporary).await;
    }
    let stop: Arc<StopFn> = options.stop.clone().unwrap_or_else(|| Arc::new(sigterm));
    stop_and_relaunch(
        s,
        &run,
        &launch,
        want.as_ref(),
        if keep || temporary { None } else { Some(model) },
        options.timeout.unwrap_or_else(stop_timeout),
        stop.as_ref(),
    )
    .await
}

/// Switch through OMP and clear a previously recorded temporary fallback on a manual switch.
pub async fn set_model(
    s: &Swarm,
    key: &str,
    name: &str,
    model: &str,
    options: &SetModelOptions,
) -> Result<Value, Error> {
    let out = relaunch_model(s, key, name, model, options).await?;
    // A model set by hand is permanent: the provider fallback's override is over, whatever it covered.
    if !options.temporary {
        drop_override(&s.db(), key, name)?;
    }
    Ok(out)
}

/// The model a row with none of its own runs on: its role's (`role_models::launch_model`). A plain session's role is
/// the one its row records, a worker's when it records none.
fn inherited_model(db: &Db, key: &str, name: &str, t: &Target) -> Result<SessionModel, Error> {
    let role = match t.profile {
        Some(profile) => profile,
        None => read_session(db, key, name)?
            .and_then(|a| a.profile)
            .unwrap_or(Profile::Worker),
    };
    Ok(launch_choice(db, key, role)?.unwrap_or_else(|| legacy_selection(String::new())))
}

/// A whole selector from a CLI argument or row written before model and effort were stored apart.
fn legacy_selection(model: String) -> SessionModel {
    SessionModel {
        model,
        thinking: None,
    }
}

fn argv_selection(argv: &[String]) -> Option<SessionModel> {
    Some(SessionModel {
        model: argv_model(argv)?,
        thinking: argv_value(argv, "--thinking").map(str::to_owned),
    })
}

/// The model `restore` would start `name` on: its own row's, else the one it inherits.
fn recorded_model(
    db: &Db,
    key: &str,
    name: &str,
    t: &Target,
    now: f64,
) -> Result<SessionModel, Error> {
    let mine = match t.profile {
        None => Some(session_load(db, key, name, now)?.session),
        Some(_) => read_session(db, key, name)?,
    };
    if let Some(row) = mine
        && let Some(model) = row.model
    {
        return Ok(SessionModel {
            model,
            thinking: row.model_effort,
        });
    }
    inherited_model(db, key, name, t)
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
    // A model of none starts it on the recorded one and records nothing: `keep`.
    let recording = if model.is_none() {
        Recording::Keep
    } else if options.temporary {
        Recording::Temporary
    } else {
        Recording::Model
    };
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
        // A model of none relaunches it on the one it runs now, recording nothing.
        let launch = match model {
            Some("") => inherited_model(&s.db(), key, name, &run.target)?,
            Some(m) => legacy_selection(m.to_owned()),
            None => {
                let recorded = recorded_model(&s.db(), key, name, &run.target, s.now())?;
                if recorded.thinking.is_some() {
                    recorded
                } else {
                    argv_selection(&running.argv).unwrap_or(recorded)
                }
            }
        };
        let want = resolve_launch(s, &launch, named).await?;
        let stop: Arc<StopFn> = options.stop.clone().unwrap_or_else(|| Arc::new(sigterm));
        return stop_and_relaunch(
            s,
            &run,
            &launch,
            want.as_ref(),
            model,
            options.timeout.unwrap_or_else(stop_timeout),
            stop.as_ref(),
        )
        .await;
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
    let launch = match model {
        Some("") => inherited_model(&s.db(), key, name, &target)?,
        Some(m) => legacy_selection(m.to_owned()),
        None => recorded_model(&s.db(), key, name, &target, s.now())?,
    };
    let want = resolve_launch(s, &launch, named).await?;
    record_model(s, key, name, model)?;
    let timeout = options.timeout.unwrap_or_else(stop_timeout);
    let seat = Seat {
        key,
        name,
        target: &target,
        pane: &pane_id,
        session: &session,
    };
    let (back, recorded) = relaunch(s, &seat, &launch, timeout, want.as_ref()).await?;
    let launched = &launch.model;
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

/// Reuse the validated name, otherwise resolve an inherited or recorded selector before anything stops.
async fn resolve_launch(
    s: &Swarm,
    launch: &SessionModel,
    named: Option<SessionModel>,
) -> Result<Option<SessionModel>, Error> {
    if named.is_some() || launch.model.is_empty() {
        return Ok(named);
    }
    if launch.thinking.is_some() {
        return Ok(Some(launch.clone()));
    }
    Ok(Some(s.models.resolve(&launch.model).await?))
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
}

/// Start the agent on the seat's session and `model` in its pane, no agent having the session open, and wait for it.
/// The session first records `want`, so a later resume of it without `--model` runs that model. One it cannot record
/// still gets its agent, then the call fails, naming that risk.
async fn relaunch(
    s: &Swarm,
    seat: &Seat<'_>,
    selection: &SessionModel,
    timeout: f64,
    want: Option<&SessionModel>,
) -> Result<(AgentProcess, Vec<String>), Error> {
    let Seat {
        key,
        name,
        target,
        pane,
        session,
    } = *seat;
    // The agent writes no session file before its first assistant message, so a session path can name a file that was
    // never there: nothing can resume from it, and it has no model to record.
    let missing = !Path::new(session).exists();
    let model = selection.model.as_str();
    let recorded = match want {
        Some(want) if !missing => s.models.record(Path::new(session), want, s.now()),
        _ => Ok(Vec::new()),
    };
    start_session(
        s,
        pane,
        &start_launch(s, key, name, target, selection, Some(session))?,
    )
    .await?;
    let window = if missing {
        timeout.min(FRESH_WINDOW)
    } else {
        timeout
    };
    let back = match await_relaunch(s, pane, Some(session), model, window).await {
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
                &start_launch(s, key, name, target, selection, None)?,
            )
            .await?;
            match await_relaunch(s, pane, None, model, timeout).await {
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
            if model.is_empty() {
                "the default model"
            } else {
                model
            },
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
    selection: &SessionModel,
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
            model: (!selection.model.is_empty()).then(|| selection.model.clone()),
            thinking: selection.thinking.clone(),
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
