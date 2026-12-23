//! Bring every workspace's sessions back after overlordd starts, from the db.
//!
//! Every session, the main session included, is an rpc child of the session host: one whose home has no running child is started
//! there (its home opened when the host has none) on the session `snapshot` recorded, else on `spawn`'s brief; the
//! main session, who has no brief, on a fresh session. Sessions and the special roles first, the main session last, as `create` starts
//! them. Idempotent: a session already running is left alone. One pass at a time (`restore.lock`), the seed file
//! first, and a session host that does not answer fails the pass instead of reading as a workspace of skips.
//!
//! Light ticket model: sessions have no role procedure, so a launch appends only the brief (TS's `rolePromptFor`
//! answers nothing for a role-less session).

use std::fs::TryLockError;
use std::path::Path;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_core::state::open_lock_file;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;
use serde_json::{Map, Value};

use super::Swarm;
use super::launch::{Starting, launch_for, start_session};
use super::names::reserve;
use super::panes::session_dir;
use super::repo::workspace_cwd;
use super::restart::{AdoptProfile, AdoptTarget, adopt_pane};
use super::sessions_life::{main_label, session_label};
use crate::daemon::boot::{Restore, RestoreOutcome};
use crate::future::BoxFuture;
use crate::profile::{Profile, profile_mark};
use crate::role_models::RoleLaunch;
use crate::session_files::session::SessionModel;
use crate::session_host::{Launch, SessionPane};
use crate::store::sessions::{
    ListOptions, ListScope, main_session, node_sessions, sessions, set_session_file,
    standing_sessions,
};
use crate::store::workspaces::{is_stopped, read_workspace, workspace_keys, workspace_label};

/// The wait before a pass reads the session host, so its children settle after a start.
pub const RESTORE_SETTLE: Duration = Duration::from_secs(15);
/// The one-shot session map a human writes before the first start.
pub const SEED_FILE: &str = "restore-seed.json";
/// One pass at a time.
pub const RESTORE_LOCK: &str = "restore.lock";

/// One session's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionOutcome {
    pub name: String,
    pub pane: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The session host did not answer for it (`Unavailable`): a retry can fix it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend_error: Option<bool>,
}

impl SessionOutcome {
    fn new(name: &str, pane: Option<&str>, action: String) -> SessionOutcome {
        SessionOutcome {
            name: name.to_owned(),
            pane: pane.map(str::to_owned),
            home: None,
            action,
            why: None,
            backend_error: None,
        }
    }
}

/// One workspace's outcome: skipped whole, or every session's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkspaceOutcome {
    pub workspace: String,
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sessions: Option<Vec<SessionOutcome>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orchestrator: Option<SessionOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<SessionOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

impl WorkspaceOutcome {
    fn skipped(workspace: String, key: &str, why: String) -> WorkspaceOutcome {
        WorkspaceOutcome {
            workspace,
            key: key.to_owned(),
            skipped: Some(why),
            sessions: None,
            orchestrator: None,
            main: None,
            failed: None,
        }
    }
}

/// One entry of the seed file's report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct SeedEntry {
    /// `session`, or `main` for a workspace's main session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// What the seed file did: `retired` is its `.done` path, or false when it was left in place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeedOutcome {
    pub file: String,
    pub imported: Vec<SeedEntry>,
    pub ignored: Vec<SeedEntry>,
    pub retired: Value,
}

/// A whole pass: `busy` when another pass holds the lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Restored {
    pub seed: Option<SeedOutcome>,
    pub workspaces: Vec<WorkspaceOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
}

/// One session a restore brings back.
#[derive(Debug, Clone)]
struct Session {
    /// What it restores as: a worker (a bare session too), a standing profile, or the main session.
    role: Profile,
    /// The profile it launches with: none for a bare session, which reads the common prompt alone.
    profile: Option<Profile>,
    name: String,
    model: Option<SessionModel>,
    model_exact: bool,
    pane: Option<String>,
    home: Option<String>,
    brief: Option<String>,
    session: Option<String>,
}

fn seed_path(dir: &Path) -> std::path::PathBuf {
    dir.join(SEED_FILE)
}

/// JS `String()` of a JSON value, `repr` for a string: what `not a session path` quotes.
fn not_path(session: &Value) -> String {
    match session {
        Value::String(s) => repr(s),
        Value::Array(items) => items
            .iter()
            .map(|v| match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => not_path(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_owned(),
        other => other.to_string(),
    }
}

/// The seed file read: an object of objects, else why not.
fn read_seed(path: &Path) -> Result<Map<String, Value>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let Value::Object(wanted) = value else {
        return Err("expected an object of session maps".to_owned());
    };
    if let Some((group, _)) = wanted.iter().find(|(_, v)| !v.is_object()) {
        return Err(format!("{group}: expected an object of session paths"));
    }
    Ok(wanted)
}

fn group<'a>(wanted: &'a Map<String, Value>, name: &str) -> Vec<(&'a String, &'a Value)> {
    wanted
        .get(name)
        .and_then(Value::as_object)
        .map_or_else(Vec::new, |m| m.iter().collect())
}

/// One-shot import of the session map a human writes before the first start on this code.
///
/// Until `snapshot` has run once, no session is recorded anywhere, so a restart would resume nobody. The file,
/// `{sessions: {name: path}, main: {workspace key: path}}` (other keys ignored), fills the empty columns only — one a
/// snapshot already wrote is never overwritten — and is then renamed `.done`, which the next start does not read.
/// Unreadable, it is logged and left in place: restore still runs, and the next start retries it.
pub fn seed(s: &Swarm, path: &Path) -> Result<Option<SeedOutcome>, Error> {
    if !path.exists() {
        return Ok(None);
    }
    let file = path.display().to_string();
    let wanted = match read_seed(path) {
        Ok(wanted) => wanted,
        Err(why) => {
            tracing::info!("seed: {file}: {why}");
            return Ok(Some(SeedOutcome {
                file,
                imported: Vec::new(),
                ignored: vec![SeedEntry {
                    why: Some(why),
                    ..SeedEntry::default()
                }],
                retired: Value::Bool(false),
            }));
        }
    };
    let db = s.db();
    let mut imported = Vec::new();
    let mut ignored = Vec::new();
    seed_sessions(&db, &wanted, &mut imported, &mut ignored)?;
    seed_main(&db, &wanted, &mut imported, &mut ignored)?;
    let done = format!("{file}.done");
    std::fs::rename(path, &done)?;
    tracing::info!(
        "seed: {} imported, {} ignored, {file} → {done}",
        imported.len(),
        ignored.len()
    );
    Ok(Some(SeedOutcome {
        file,
        imported,
        ignored,
        retired: Value::String(done),
    }))
}

impl SeedEntry {
    /// An entry of group `kind` the seed set: `name`'s row in `workspace` now resumes `session`.
    fn imported(kind: &str, workspace: &str, name: &str, session: &str) -> Self {
        Self {
            kind: Some(kind.to_owned()),
            workspace: Some(workspace.to_owned()),
            name: Some(name.to_owned()),
            session: Some(session.to_owned()),
            why: None,
        }
    }

    /// An entry of group `kind` the seed left alone, and why.
    fn ignored(kind: &str, name: &str, why: String) -> Self {
        Self {
            kind: Some(kind.to_owned()),
            name: Some(name.to_owned()),
            why: Some(why),
            ..Self::default()
        }
    }
}

/// The seed's `sessions` group: each named worker or special session with an empty row in exactly one workspace gets
/// its session path.
fn seed_sessions(
    db: &Db,
    wanted: &Map<String, Value>,
    imported: &mut Vec<SeedEntry>,
    ignored: &mut Vec<SeedEntry>,
) -> Result<(), Error> {
    let mut stmt = db.conn().prepare(
        "SELECT workspace FROM sessions
          WHERE name=? AND main=0 AND retired_ts IS NULL AND session_file IS NULL",
    )?;
    for (name, session) in group(wanted, "sessions") {
        let Some(session) = session.as_str().filter(|s| !s.is_empty()) else {
            ignored.push(SeedEntry::ignored(
                "session",
                name,
                format!("not a session path: {}", not_path(session)),
            ));
            continue;
        };
        let keys = stmt
            .query_map([name.as_str()], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let [key] = keys.as_slice() else {
            let why = if keys.is_empty() {
                "no empty row of that name"
            } else {
                "several workspaces hold that name"
            };
            ignored.push(SeedEntry::ignored("session", name, why.to_owned()));
            continue;
        };
        set_session_file(db, key, name, Some(session))?;
        imported.push(SeedEntry::imported("session", key, name, session));
    }
    Ok(())
}

/// The seed's `main` group: each workspace key whose main session has an empty row gets its session path.
fn seed_main(
    db: &Db,
    wanted: &Map<String, Value>,
    imported: &mut Vec<SeedEntry>,
    ignored: &mut Vec<SeedEntry>,
) -> Result<(), Error> {
    for (key, session) in group(wanted, "main") {
        let main: Option<String> = db
            .conn()
            .query_row(
                "SELECT name FROM sessions WHERE workspace=? AND main=1 AND session_file IS NULL",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        let path_ok = session.as_str().filter(|s| !s.is_empty());
        let (Some(main), Some(session)) = (main.as_deref(), path_ok) else {
            let why = if main.is_some() {
                format!("not a session path: {}", not_path(session))
            } else {
                "no such workspace with an empty session".to_owned()
            };
            ignored.push(SeedEntry::ignored("main", key, why));
            continue;
        };
        set_session_file(db, key, main, Some(session))?;
        imported.push(SeedEntry::imported("main", key, main, session));
    }
    Ok(())
}

fn adopt_profile(role: Profile) -> AdoptProfile {
    match role {
        Profile::Lead => AdoptProfile::Main,
        Profile::Worker | Profile::Documentalist => AdoptProfile::Session,
        Profile::Orchestrator => AdoptProfile::Special(Profile::Orchestrator),
    }
}

/// The home label each spawn gives a session, so a restore reopens it under its own name.
fn home_label(db: &Db, key: &str, agent: &Session) -> Result<String, Error> {
    let workspace = read_workspace(db, key)?;
    let label = workspace_label(&workspace.key, workspace.name.as_deref());
    Ok(match agent.role {
        Profile::Lead => main_label(Some(&label)),
        Profile::Worker | Profile::Documentalist => {
            session_label(agent.role, &workspace, &agent.name)
        }
        Profile::Orchestrator => profile_mark(Profile::Orchestrator, &label),
    })
}

/// Start the agent in the home, and record it only once the session host accepted the start: a refused start (a child
/// running there since the check) leaves no row pointing at that home.
async fn launch(
    s: &Swarm,
    key: &str,
    agent: &Session,
    pane: &str,
    home: &str,
    spec: &Launch,
) -> Result<(), Error> {
    start_session(s, pane, spec).await?;
    adopt_pane(
        s,
        key,
        &AdoptTarget {
            profile: adopt_profile(agent.role),
            name: agent.name.clone(),
            pane: pane.to_owned(),
            home: home.to_owned(),
        },
    )?;
    Ok(())
}

/// Open a missing home under the label `spawn` gives it. A row still naming an old home is rewritten once the
/// session starts.
async fn open_home(s: &Swarm, key: &str, agent: &Session, cwd: &str) -> Result<SessionPane, Error> {
    let label = home_label(&s.db(), key, agent)?;
    let opened = s.host.open_home(cwd, &label, &agent.name).await?;
    s.host.status(&opened.pane).await?.ok_or_else(|| {
        Error::refused(format!(
            "the session host opened no home {} for {}",
            opened.pane, agent.name
        ))
    })
}

/// Keep the rows on the home the session host shows for a running session: a child left running is never launched
/// here, so `launch` never records it.
fn keep_running(
    s: &Swarm,
    key: &str,
    agent: &Session,
    p: &SessionPane,
    running: &str,
) -> Result<SessionOutcome, Error> {
    let home = p.home_id.clone().unwrap_or_else(|| p.pane_id.clone());
    if agent.pane.as_deref() != Some(p.pane_id.as_str())
        || agent.home.as_deref() != Some(home.as_str())
    {
        adopt_pane(
            s,
            key,
            &AdoptTarget {
                profile: adopt_profile(agent.role),
                name: agent.name.clone(),
                pane: p.pane_id.clone(),
                home,
            },
        )?;
    }
    Ok(SessionOutcome::new(
        &agent.name,
        Some(&p.pane_id),
        format!("left: {running} runs there"),
    ))
}

fn on_disk(path: Option<&str>) -> Option<String> {
    path.filter(|p| !p.is_empty() && Path::new(p).exists())
        .map(str::to_owned)
}

/// One session: leave it running, or start the agent in its home on its session (else fresh on its prompt file), and
/// record it.
async fn restore_session(
    s: &Swarm,
    key: &str,
    cwd: &str,
    agent: &Session,
) -> Result<SessionOutcome, Error> {
    let pane = s.host.status(&agent.name).await?;
    if let Some(p) = &pane
        && let Some(running) = p.session.as_deref()
    {
        return keep_running(s, key, agent, p, running);
    }
    let session = on_disk(agent.session.as_deref());
    let brief = on_disk(agent.brief.as_deref());
    // A ticket session starts in its own directory; the main session and the standing profiles in the workspace's.
    let home = if agent.role.is_ticket_session() {
        session_dir(&agent.name, s.state_dir()?.path())?
            .display()
            .to_string()
    } else {
        cwd.to_owned()
    };
    let source = if session.is_some() {
        "session"
    } else {
        "fresh session"
    };
    let (model, model_exact) = if let Some(model) = &agent.model {
        if agent.model_exact {
            s.models.validate_choice(model).await?;
        }
        (Some(model.clone()), agent.model_exact)
    } else {
        let launch = RoleLaunch::read(&s.db(), key, agent.role)?;
        launch.launch_with_provenance(&s.env).await?
    };
    let p = if let Some(p) = pane {
        p
    } else {
        let p = open_home(s, key, agent, &home).await?;
        if let Some(running) = p.session.as_deref() {
            return keep_running(s, key, agent, &p, running);
        }
        p
    };
    let (model, thinking) = model.map_or((None, None), |m| (Some(m.model), m.thinking));
    // Minted only for an agent restore starts: a new token revokes the session's earlier one, which a running agent
    // holds.
    let spec = launch_for(
        s,
        key,
        &Starting {
            name: &agent.name,
            profile: agent.profile,
            main: agent.role == Profile::Lead,
            brief: brief.as_deref(),
            model,
            thinking,
            model_exact,
            cwd: Some(home),
            restore: session,
        },
    )?;
    let target = p.pane_id.clone();
    let home_id = p.home_id.clone().unwrap_or_else(|| target.clone());
    // A restored session keeps its name for good: no later session is given it.
    reserve(&s.db(), &agent.name)?;
    launch(s, key, agent, &target, &home_id, &spec).await?;
    tracing::info!(
        "restore: {key} {} {} in {target} ({home_id}): started on its {source}",
        agent.role.name(),
        agent.name
    );
    Ok(SessionOutcome {
        home: Some(home_id),
        ..SessionOutcome::new(&agent.name, Some(&target), format!("started: {source}"))
    })
}

/// Sessions with their recorded settings, then each special role, then the main session: `create`'s
/// order. A session that runs on a node (`store::sessions::node_sessions`) is not one: its node runs it, and starting it
/// here too would run it twice and retire the token its node's child holds.
fn sessions_of(db: &Db, key: &str) -> Result<(Vec<Session>, Vec<Session>, Session), Error> {
    let on_nodes = node_sessions(db, key)?;
    let main = main_session(db, key)?;
    let plain = ListOptions {
        scope: ListScope::Every,
        ..ListOptions::default()
    };
    let sessions = sessions(db, key, plain)?
        .into_iter()
        .filter(|w| w.profile.is_none_or(Profile::is_ticket_session))
        .filter(|w| !on_nodes.contains_key(&w.name))
        .map(|w| {
            let role = w.profile.unwrap_or(Profile::Worker);
            Session {
                role,
                profile: w.profile,
                session: w.session_file,
                model_exact: w.model_exact || w.model_effort.is_some(),
                model: w.model.map(|model| SessionModel {
                    model,
                    thinking: w.model_effort,
                }),
                pane: w.pane,
                home: w.home,
                brief: w.brief,
                name: w.name,
            }
        })
        .collect();
    let special = standing_sessions(db, key)?
        .into_iter()
        .map(|a| {
            let role = a.profile.unwrap_or(Profile::Worker);
            Session {
                role,
                profile: Some(role),
                name: a.name,
                model_exact: a.model_exact || a.model_effort.is_some(),
                model: a.model.map(|model| SessionModel {
                    model,
                    thinking: a.model_effort,
                }),
                pane: a.pane,
                home: a.home,
                brief: a.brief,
                session: a.session_file,
            }
        })
        .collect();
    let main_session = Session {
        role: Profile::Lead,
        profile: Some(Profile::Lead),
        session: main.session_file,
        name: main.name,
        model_exact: main.model_exact || main.model_effort.is_some(),
        model: main.model.map(|model| SessionModel {
            model,
            thinking: main.model_effort,
        }),
        pane: main.pane,
        home: main.home,
        brief: None,
    };
    Ok((sessions, special, main_session))
}

/// TS's `e.name` for an error one session absorbs.
fn error_name(e: &Error) -> &'static str {
    match e {
        Error::Unavailable(_) => "Unavailable",
        _ => "Refused",
    }
}

/// One session under a pass: a refusal or an unreachable host is its own outcome, never the workspace's end. A bug
/// (`Internal`) stops the pass.
async fn run_session(
    s: &Swarm,
    key: &str,
    cwd: &str,
    agent: &Session,
) -> Result<SessionOutcome, Error> {
    match restore_session(s, key, cwd, agent).await {
        Ok(out) => Ok(out),
        Err(e) if e.is_refusal() => Ok(SessionOutcome {
            backend_error: Some(matches!(e, Error::Unavailable(_))),
            ..SessionOutcome::new(
                &agent.name,
                agent.pane.as_deref(),
                format!("skipped: {}: {}", error_name(&e), e.message()),
            )
        }),
        Err(e) => Err(e),
    }
}

/// One workspace's sessions, without the lock or the seed. A workspace `overlord stop` stopped is skipped whole:
/// restore never brings it back, nor rewrites a row of it.
pub async fn restore_workspace(s: &Swarm, key: &str) -> Result<WorkspaceOutcome, Error> {
    let (label, recorded, stopped) = {
        let db = s.db();
        let workspace = read_workspace(&db, key)?;
        (
            workspace_label(&workspace.key, workspace.name.as_deref()),
            workspace.cwd,
            is_stopped(&db, key)?,
        )
    };
    if stopped {
        return Ok(WorkspaceOutcome::skipped(
            label,
            key,
            "stopped by `overlord stop`: `overlord restart` brings its main session back"
                .to_owned(),
        ));
    }
    let cwd = match workspace_cwd(key, recorded.as_deref(), s.state_dir()?.path()) {
        Ok(cwd) => cwd,
        Err(e) if e.is_refusal() => {
            return Ok(WorkspaceOutcome::skipped(
                label,
                key,
                e.message().to_owned(),
            ));
        }
        Err(e) => return Err(e),
    };
    let (found, special, main_session) = sessions_of(&s.db(), key)?;
    let mut sessions = Vec::new();
    for a in &found {
        sessions.push(run_session(s, key, &cwd, a).await?);
    }
    let mut orchestrator = None;
    let mut outcomes = Vec::new();
    for a in &special {
        let out = run_session(s, key, &cwd, a).await?;
        outcomes.push(out.clone());
        match a.role {
            Profile::Orchestrator => orchestrator = Some(out),
            // A standing list never holds the others.
            Profile::Lead | Profile::Worker | Profile::Documentalist => {}
        }
    }
    let main_out = run_session(s, key, &cwd, &main_session).await?;
    let failed = sessions
        .iter()
        .chain(&outcomes)
        .chain(std::iter::once(&main_out))
        .all(|a| a.backend_error == Some(true))
        .then(|| "the session host did not answer for any session".to_owned());
    Ok(WorkspaceOutcome {
        workspace: label,
        key: key.to_owned(),
        skipped: None,
        sessions: Some(sessions),
        orchestrator,
        main: Some(main_out),
        failed,
    })
}

/// One pass over every workspace, in `created_ts, key` order: the seed file first, then each session. `settle` is the
/// wait before the session host is read ([`RESTORE_SETTLE`] from overlordd and `overlord restore`).
pub async fn restore(s: &Swarm, settle: Duration) -> Result<Restored, Error> {
    let dir = s.state_dir()?;
    // The session host's answers here are check-then-act, and both overlordd's boot loop and `overlord restore` run
    // this; without the lock two passes start one session twice.
    let lock = open_lock_file(&dir.path().join(RESTORE_LOCK))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Ok(Restored {
                seed: None,
                workspaces: Vec::new(),
                busy: Some("already running".to_owned()),
            });
        }
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    let out = restore_locked(s, dir.path(), settle).await;
    drop(lock);
    out
}

async fn restore_locked(s: &Swarm, dir: &Path, settle: Duration) -> Result<Restored, Error> {
    let seeded = seed(s, &seed_path(dir))?;
    if !settle.is_zero() {
        s.clock.sleep(settle).await;
    }
    if let Err(e) = s.host.homes().await {
        if e.is_refusal() {
            return Err(Error::refused(format!(
                "session host unreachable: {}",
                e.message()
            )));
        }
        return Err(e);
    }
    let keys = workspace_keys(&s.db())?;
    let mut workspaces = Vec::new();
    for key in keys {
        workspaces.push(restore_workspace(s, &key).await?);
    }
    Ok(Restored {
        seed: seeded,
        workspaces,
        busy: None,
    })
}

/// Bring one session back as a restore pass would: in the session host's home of its name, opened when there is none;
/// started on its session, else its brief, on the model its row now records. What `set-model` and `restart` fall
/// back to when the session's pane is gone. Under the restore lock, so it never races a pass; refused when one runs,
/// when the session is unknown or the main session, and when restore would not start it (a child already runs there, nothing
/// to start it on).
pub async fn restore_one(s: &Swarm, key: &str, name: &str) -> Result<SessionOutcome, Error> {
    let dir = s.state_dir()?;
    let lock = open_lock_file(&dir.path().join(RESTORE_LOCK))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(Error::refused(format!(
                "a restore pass is running; {name} is brought back by it"
            )));
        }
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    let out = restore_one_locked(s, key, name, dir.path()).await;
    drop(lock);
    out
}

async fn restore_one_locked(
    s: &Swarm,
    key: &str,
    name: &str,
    dir: &Path,
) -> Result<SessionOutcome, Error> {
    if is_stopped(&s.db(), key)? {
        return Err(Error::refused(format!(
            "workspace {} is stopped: restart it before bringing {name} back",
            repr(key)
        )));
    }
    if let Some(node) = node_sessions(&s.db(), key)?.remove(name) {
        return Err(Error::refused(format!(
            "{name} runs on node {node}: it is not brought back on this machine; `overlord node stop {name}` then `overlord node spawn {node} {name}` starts it again there"
        )));
    }
    let (sessions, special, _) = sessions_of(&s.db(), key)?;
    let Some(a) = sessions.iter().chain(&special).find(|a| a.name == name) else {
        return Err(Error::refused(format!(
            "no live session {} in workspace {}",
            repr(name),
            repr(key)
        )));
    };
    let recorded = read_workspace(&s.db(), key)?.cwd;
    let cwd = workspace_cwd(key, recorded.as_deref(), dir)?;
    let out = restore_session(s, key, &cwd, a).await?;
    if !out.action.starts_with("started:") {
        return Err(Error::refused(format!(
            "{name} was not started: {}",
            out.action
        )));
    }
    Ok(out)
}

/// What `overlord restore` and overlordd's boot both run (`restoreNow`): one pass, settled first.
pub async fn restore_now(s: &Swarm) -> Result<Restored, Error> {
    restore(s, RESTORE_SETTLE).await
}

/// The boot loop's restore: [`restore_now`], its outcome as the loop logs it.
#[derive(Debug, Default, Clone, Copy)]
pub struct BootRestore;

impl Restore for BootRestore {
    fn restore<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, RestoreOutcome> {
        Box::pin(async move {
            let out = restore_now(s).await?;
            Ok(RestoreOutcome {
                busy: out.busy,
                seed: out.seed.map(serde_json::to_value).transpose()?,
                workspaces: out
                    .workspaces
                    .iter()
                    .map(serde_json::to_value)
                    .collect::<Result<_, _>>()?,
            })
        })
    }
}
