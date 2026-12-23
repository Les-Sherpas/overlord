//! The main session restarted on a fresh session ([`restart_main`]) or on its own conversation ([`resume_main`]), and a
//! session adopted into a new home ([`adopt_pane`], what `restore` writes once it started a session in a new home).

use std::path::Path;
use std::time::Duration;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Map, Value, json};

use super::Swarm;
use super::models::check_launch_selector;
use super::names::{SESSION_NAME_PATTERN, is_session_name, reserve};
use super::rebrief::rebrief;
use super::repo::workspace_cwd;
use super::sessions_life::{MainLaunch, launch_main};
use super::table::render_table;
use crate::config::stored::{
    RESUME_SETTLE_POLL_MS, RESUME_SETTLE_POLL_SETTING, RESUME_SETTLE_SECONDS, RESUME_SETTLE_SETTING,
};
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::profile::Profile;
use crate::role_models::RoleLaunch;
use crate::session_host::PROGRAM;
use crate::store::sessions::{self, assert_session, main_session, read_session};
use crate::store::stored::stored_int;
use crate::store::workspaces::read_workspace;

/// The main session to start: `--main`, else the workspace's.
fn pick_main(s: &Swarm, key: &str, main_session: Option<&str>) -> Result<String, Error> {
    if let Some(main_session) = main_session.filter(|l| !l.is_empty()) {
        check_main(s, key, main_session)?;
        return Ok(main_session.to_owned());
    }
    sessions::recorded_main_name(&s.db(), key)?
        .ok_or_else(|| Error::needs_human("choose the main session: pass --main", Map::new()))
}

/// `--main <name>`: a valid name no session of another workspace, and no other session of this one, carries (names
/// are unique across every workspace).
fn check_main(s: &Swarm, key: &str, name: &str) -> Result<(), Error> {
    if !is_session_name(name) {
        return Err(Error::refused(format!(
            "session name must match {SESSION_NAME_PATTERN}: {name}"
        )));
    }
    let holder: Option<(String, bool)> = s
        .db()
        .conn()
        .query_row(
            "SELECT workspace, main FROM sessions WHERE name = ? COLLATE NOCASE
              ORDER BY (workspace = ? AND main = 1) LIMIT 1",
            rusqlite::params![name, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match holder {
        Some((workspace, main)) if workspace != key || !main => Err(Error::refused(format!(
            "{name} is a session of {workspace}"
        ))),
        _ => Ok(()),
    }
}

/// What `restart` asks for.
#[derive(Debug, Clone, Copy)]
pub struct RestartSpec<'a> {
    pub model: &'a str,
    pub main: Option<&'a str>,
    pub force: bool,
}

async fn runs(s: &Swarm, session: &str) -> Result<bool, Error> {
    Ok(s.host
        .status(session)
        .await?
        .is_some_and(|p| p.session.as_deref() == Some(PROGRAM)))
}

fn main_detail(main_session: &str) -> Map<String, Value> {
    let mut detail = Map::new();
    detail.insert("main".to_owned(), main_session.into());
    detail
}

/// Start the main session of a running workspace on a fresh session, as an rpc child in the workspace's directory:
/// its home is the one its row names, sessions are re-briefed. A child of its still running is two sessions under one
/// name: refused unless `force`, which stops it first. Another main session than the recorded one, while that one's
/// child runs, is two main sessions: refused the same way, and `force` stops the recorded one's child first.
pub async fn restart_main(s: &Swarm, key: &str, spec: &RestartSpec<'_>) -> Result<Value, Error> {
    let state = s.state_dir()?;
    let known: Option<Option<String>> = s
        .db()
        .conn()
        .query_row("SELECT name FROM workspaces WHERE key=?", [key], |r| {
            r.get(0)
        })
        .optional()?;
    // Before any side effect: a recorded directory that is gone refuses here.
    let recorded_cwd = match known {
        None => None,
        Some(_) => read_workspace(&s.db(), key)?.cwd,
    };
    let cwd = workspace_cwd(key, recorded_cwd.as_deref(), state.path())?;
    let main_session = pick_main(s, key, spec.main)?;
    let running = runs(s, &main_session).await?;
    let recorded = sessions::recorded_main_name(&s.db(), key)?;
    let replaced = match recorded {
        Some(recorded) if recorded != main_session && runs(s, &recorded).await? => Some(recorded),
        _ => None,
    };
    if running && !spec.force {
        return Err(Error::needs_human(
            format!(
                "{main_session} still runs as an rpc child; two sessions under one name collide. Pass --force to stop it and start it on a fresh session. Nothing was changed."
            ),
            main_detail(&main_session),
        ));
    }
    if let Some(replaced) = &replaced
        && !spec.force
    {
        return Err(Error::needs_human(
            format!(
                "{replaced}, this workspace's main session, still runs as an rpc child; starting {main_session} beside it makes two main sessions. Pass --force to stop {replaced} and start {main_session}. Nothing was changed."
            ),
            main_detail(replaced),
        ));
    }
    let model = if spec.model.is_empty() {
        None
    } else {
        Some(check_launch_selector(&s.env, spec.model).await?)
    };
    reserve(&s.db(), &main_session)?;
    if let Some(replaced) = &replaced
        && let Some(refused) = s.host.stop(replaced).await?
    {
        return Err(Error::refused(format!(
            "{replaced}'s running child could not be stopped: {refused}"
        )));
    }
    if running && let Some(refused) = s.host.stop(&main_session).await? {
        return Err(Error::refused(format!(
            "{main_session}'s running child could not be stopped: {refused}"
        )));
    }
    let workspace_name = known.flatten();
    let home = launch_main(
        s,
        key,
        MainLaunch {
            cwd: &cwd,
            session: &main_session,
            model: model.as_ref(),
            model_exact: model.is_some(),
            label: workspace_name.as_deref(),
            name: None,
            restore: None,
        },
    )
    .await?;
    // A fresh start takes its explicit model, not an earlier live override of the same session row.
    sessions::set_model(&s.db(), key, &main_session, None)?;
    let briefed = rebrief(s, key, true).await?;
    tracing::info!(
        "restart {key}: {main_session} started in {} on {}, a fresh session",
        home.pane,
        spec.model
    );
    let mut out = Map::new();
    out.insert("main".to_owned(), main_session.into());
    if let Value::Object(briefed) = serde_json::to_value(briefed)? {
        out.extend(briefed);
    }
    out.insert(
        "table".to_owned(),
        render_table(&s.db(), key, false, s.now())?.into(),
    );
    Ok(Value::Object(out))
}

/// The two clocks of a resume (`supervisor.resume-settle-poll-ms`, `supervisor.resume-settle-seconds`), read from a
/// workspace once per call. The poll is milliseconds, the limit seconds.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Settle {
    /// How often [`resume_main`] looks whether the main session's turn has ended.
    pub(crate) poll: Duration,
    /// The longest [`resume_main`] waits for the turn to end: a main session that never settles keeps its process.
    pub(crate) limit: Duration,
}

impl Settle {
    pub(crate) fn read(db: &Db, key: &str) -> Result<Settle, Error> {
        Ok(Settle {
            poll: Duration::from_millis(millis(
                db,
                key,
                RESUME_SETTLE_POLL_SETTING,
                RESUME_SETTLE_POLL_MS,
            )?),
            limit: Duration::from_secs(secs(
                db,
                key,
                RESUME_SETTLE_SETTING,
                RESUME_SETTLE_SECONDS,
            )?),
        })
    }
}

/// A whole number of milliseconds setting, clamped to a `u64` a `Duration` takes: a stored 0 would spin.
#[allow(
    clippy::as_conversions,
    clippy::cast_sign_loss,
    reason = "a whole number of milliseconds, clamped to 1 or more first"
)]
fn millis(db: &Db, key: &str, id: &str, fallback: i64) -> Result<u64, Error> {
    Ok(stored_int(db, key, id, fallback)?.max(1) as u64)
}

/// A whole number of seconds setting, clamped to a `u64` a `Duration` takes.
#[allow(
    clippy::as_conversions,
    clippy::cast_sign_loss,
    reason = "a whole number of seconds, clamped to 1 or more first"
)]
fn secs(db: &Db, key: &str, id: &str, fallback: i64) -> Result<u64, Error> {
    Ok(stored_int(db, key, id, fallback)?.max(1) as u64)
}

/// The session file the main session runs on now (what the host reports), else the one recorded for it; refused when
/// there is none or its file is not on disk, since nothing can resume from it.
pub async fn main_session_file(s: &Swarm, key: &str) -> Result<(String, String), Error> {
    let main = main_session(&s.db(), key)?.name;
    let live = s.host.status(&main).await?;
    let file = match s.host.session_path(live.as_ref()) {
        Some(file) => Some(file),
        None => sessions::session_file_of(&s.db(), key, &main)?,
    };
    match file.filter(|f| !f.is_empty() && Path::new(f).exists()) {
        Some(file) => Ok((main, file)),
        None => Err(Error::refused(format!(
            "{main} has no session file on disk yet (the agent writes one with its first answer): nothing to resume, so nothing was restarted"
        ))),
    }
}

/// What [`resume_main`] does once the main session's turn has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    /// Stop the agent and start it again on its own session file: every file it reads at start is read again.
    Restart,
    /// Keep the agent running and send it `/mcp reload`: its `mcp.json` is read again and its tools rebound, nothing
    /// else is.
    McpReload,
}

/// Restart the main session's agent on the conversation it runs now (or only reload its MCP servers, [`Resume`]). It
/// waits until the turn in flight ends (`idle`: not `working`, not `blocked` on an ask), then stops the child and
/// starts it again on the same session file, same model and directory, and tells it so. A child that is not running
/// starts at once. Refused before any wait when no session file can resume.
pub async fn resume_main(s: &Swarm, key: &str, how: Resume) -> Result<Value, Error> {
    let settle = Settle::read(&s.db(), key)?;
    let (main, _) = main_session_file(s, key).await?;
    let waited = std::time::Instant::now();
    loop {
        let status = s.host.status(&main).await?;
        let state = status.as_ref().filter(|p| p.session.is_some());
        if state.is_none_or(|p| p.status.as_deref() == Some("idle")) {
            break;
        }
        if waited.elapsed() >= settle.limit {
            return Err(Error::refused(format!(
                "{main} did not end its turn within {}s: it was left running, nothing was restarted",
                settle.limit.as_secs()
            )));
        }
        tokio::time::sleep(settle.poll).await;
    }
    // The file is read again after the wait: the turn that just ended may have written the first one.
    let (_, file) = main_session_file(s, key).await?;
    if how == Resume::McpReload {
        s.host.prompt(&main, "/mcp reload").await?;
        tracing::info!("reload {key}: {main} was told /mcp reload");
        return Ok(json!({ "main": main, "session": file, "reloaded": "mcp" }));
    }
    let (workspace, recorded) = {
        let db = s.db();
        (read_workspace(&db, key)?, sessions::main_model(&db, key)?)
    };
    let (model, model_exact) = if let Some((model, exact)) = recorded {
        if exact {
            s.models.validate_choice(&model).await?;
        }
        (Some(model), exact)
    } else {
        let launch = RoleLaunch::read(&s.db(), key, Profile::Lead)?;
        launch.launch_with_provenance(&s.env).await?
    };
    let cwd = workspace_cwd(key, workspace.cwd.as_deref(), s.state_dir()?.path())?;
    if let Some(refused) = s.host.stop_for_relaunch(&main).await? {
        return Err(Error::refused(format!(
            "{main}'s running child could not be stopped: {refused}"
        )));
    }
    let home = launch_main(
        s,
        key,
        MainLaunch {
            cwd: &cwd,
            session: &main,
            model: model.as_ref(),
            model_exact,
            label: None,
            name: None,
            restore: Some(&file),
        },
    )
    .await?;
    tracing::info!("restart {key}: {main} resumed {file} in {}", home.pane);
    let told = tell_main(
        s.notify.as_ref(),
        &s.db,
        key,
        &Notice {
            tag: "main-restart",
            subject: "your agent restarted on this same conversation",
            from: OVERLORD,
            body: "Its start files (mcp.json, prompts) were read again, so a new MCP server's tools are there now. Carry on where you left off.",
        },
    )
    .await;
    if let Err(e) = told {
        tracing::warn!("restart {key}: {main} was not told: {}", e.message());
    }
    Ok(json!({ "main": main, "session": file, "pane": home.pane }))
}

/// What an adopted session runs as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdoptProfile {
    Main,
    Special(Profile),
    Session,
}

impl AdoptProfile {
    pub fn name(self) -> &'static str {
        match self {
            AdoptProfile::Main => "main",
            AdoptProfile::Special(profile) => profile.name(),
            AdoptProfile::Session => "session",
        }
    }
}

/// Who moved into which home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptTarget {
    pub profile: AdoptProfile,
    pub name: String,
    pub pane: String,
    pub home: String,
}

/// Record that a session of the workspace now runs in `pane` (in its own home). Its conversation and name are its own;
/// only the home is new.
pub fn adopt_pane(s: &Swarm, key: &str, a: &AdoptTarget) -> Result<Value, Error> {
    let profile = adopt_home(s, key, a)?;
    Ok(json!({
        "role": profile.name(),
        "name": a.name,
        "pane": a.pane,
        "home": a.home,
    }))
}

/// The db half of [`adopt_pane`]: the row of the role the session holds now names its new home; the role it moved as.
fn adopt_home(s: &Swarm, key: &str, a: &AdoptTarget) -> Result<AdoptProfile, Error> {
    let db = s.db();
    let row = read_session(&db, key, &a.name)?;
    let profile = a.profile;
    match profile {
        AdoptProfile::Main => {
            let main = main_session(&db, key)?;
            if a.name != main.name {
                return Err(Error::refused(format!(
                    "{} is not the main session of {key} ({} is)",
                    a.name, main.name
                )));
            }
        }
        AdoptProfile::Session => assert_session(&db, key, &a.name)?,
        AdoptProfile::Special(special) => {
            if !row.is_some_and(|r| r.profile == Some(special) && !r.main) {
                return Err(Error::refused(format!(
                    "{} is not the {special} of {key}",
                    a.name
                )));
            }
        }
    }
    db.tx(|_| sessions::move_home(&db, key, &a.name, &a.pane, &a.home))?;
    Ok(profile)
}
