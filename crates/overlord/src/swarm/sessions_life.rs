//! Growing and shrinking the swarm: `spawn`, `wait-joined`, `create`, `retire`.
//!
//! Light ticket model: a session has no dispatch role (`--role` is gone, and with it the role procedure and the
//! Coordinator/Researcher switches), and a ticket has no Coordinator, so `retire` has no attachment to check.

use std::time::Duration;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::placement::PlacementInputs;
use overlord_db::Db;
use serde::Serialize;
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use super::Swarm;
use super::launch::{Starting, launch_for, start_session};
use super::models::{check_launch_choice, check_launch_selector};
use super::names::pick_name;
use super::panes::{close_home, kebab};
use super::placement::{node_states, place_ticket_session};
use super::repo::{clone_of, workspace_cwd};
use super::spawn::{LaunchOptions, LaunchProfile, Named, NodePlace, name_and_launch, spawnable};
use crate::profile::Profile;
use crate::role_models::RoleModel;
use crate::session_files::session::SessionModel;
use crate::session_host::Home;
use crate::store::sessions::{
    ListOptions, NewSession, RecordedModel, Session, add_session, is_main_pane, list_sessions,
    main_session, refuse_retiring_main, retire_worker, session_load, set_session_node,
};
use crate::store::workspaces::{
    Workspace, WorkspaceFields, check_name, init_workspace_with_model, list_workspaces,
    workspace_label,
};

/// Seconds `wait-joined` waits by default.
pub const JOIN_TIMEOUT: i64 = 60;
const JOIN_POLL: Duration = Duration::from_secs(5);
const MAIN_LABEL: &str = "🧭 main";

/// The main session's home label: `🧭 main · <name>`, or `🧭 main` for a workspace with no name.
pub fn main_label(workspace_name: Option<&str>) -> String {
    match workspace_name.filter(|n| !n.is_empty()) {
        Some(name) => format!("{MAIN_LABEL} · {name}"),
        None => MAIN_LABEL.to_owned(),
    }
}

/// A ticket session's home label: `<its profile's icon> <workspace> · <kebab name>`.
pub fn session_label(profile: Profile, workspace: &Workspace, name: &str) -> String {
    format!(
        "{} {} · {}",
        profile.icon(),
        workspace_label(&workspace.key, workspace.name.as_deref()),
        kebab(name)
    )
}

/// One spawned session, in TS's key order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Spawned {
    pub brief: String,
    pub name: String,
    pub pane: String,
    pub home: String,
    /// The node it runs on, by name; null on the central.
    #[schema(required = true)]
    pub node: Option<String>,
}

/// What placement reads for a ticket's session.
#[derive(Debug, Clone, Copy)]
pub struct TicketPlacing<'a> {
    /// What the ticket asks.
    pub inputs: &'a PlacementInputs,
    /// Its directory when it runs on a node, relative to the node's home (`worktrees/<slug>`).
    pub replica: &'a str,
}

/// Name one worker session, open its home, write its brief, record it, start the agent on it. The model is
/// `model` when given, else the role's. When neither names a model, OMP uses its own default.
pub async fn spawn_session(s: &Swarm, key: &str, model: Option<&str>) -> Result<Spawned, Error> {
    spawn_ticket_session(
        s,
        key,
        model.map(RecordedModel::Legacy),
        Profile::Worker,
        None,
        None,
    )
    .await
}

/// [`spawn_session`] for a ticket session of `profile` (the worker or the documentalist), placed first: on the central,
/// or on the node placement picks from what `ticket` asks, among the enrolled nodes. A session with no ticket asks
/// nothing, so it runs on the central.
/// `custom` is the custom role it runs (`crate::roles`), on `profile`, its placement's built-in: recorded before its
/// brief is written, which then is the role's prompt.
pub(crate) async fn spawn_ticket_session(
    s: &Swarm,
    key: &str,
    model: Option<RecordedModel<'_>>,
    profile: Profile,
    custom: Option<&crate::roles::CustomRole>,
    ticket: Option<TicketPlacing<'_>>,
) -> Result<Spawned, Error> {
    let exact = !matches!(model, Some(RecordedModel::Legacy(_)));
    let explicit = model.map(|model| {
        let (model, effort) = match model {
            RecordedModel::Exact { model, effort } => (model, effort),
            RecordedModel::Legacy(model) => (model, None),
        };
        SessionModel {
            model: model.to_owned(),
            thinking: effort.map(str::to_owned),
        }
    });
    let workspace = spawnable(s, key, profile, explicit).await?;
    // No node holds a replica yet (plan T8): replica locality has nothing to match.
    let on_node = match ticket {
        None => None,
        Some(t) => {
            let db = s.db();
            let nodes = node_states(&db, &s.host.nodes())?;
            place_ticket_session(&db, key, &t.inputs.request(None), &nodes, &[])?.map(|node| {
                NodePlace {
                    node,
                    replica: t.replica.to_owned(),
                }
            })
        }
    };
    let node = on_node.as_ref().map(|on| on.node.clone());
    let chosen = workspace.model;
    let Named { name, launched } = name_and_launch(
        s,
        |name| LaunchOptions {
            profile: LaunchProfile::Session(profile),
            role: custom.map(|c| c.name.clone()),
            key: key.to_owned(),
            name: name.to_owned(),
            label: custom.map_or_else(
                || session_label(profile, &workspace.workspace, name),
                |c| {
                    format!(
                        "{} {} · {}",
                        c.icon,
                        workspace_label(
                            &workspace.workspace.key,
                            workspace.workspace.name.as_deref()
                        ),
                        kebab(name)
                    )
                },
            ),
            model: chosen.clone(),
            cwd: None,
            workspace: Some(workspace.workspace.clone()),
            node: on_node,
        },
        |name, home, brief| {
            let db = s.db();
            add_session(
                &db,
                key,
                NewSession {
                    name,
                    profile: Some(profile),
                    pane: Some(&home.pane),
                    home: Some(&home.home),
                    brief: Some(brief),
                    model: chosen.as_ref().map(|m| m.model.as_str()),
                    model_effort: chosen.as_ref().and_then(|m| m.thinking.as_deref()),
                    model_exact: chosen.is_some() && exact,
                    ..NewSession::default()
                },
                s.now(),
            )?;
            match &node {
                Some(node) => set_session_node(&db, key, name, Some(node)),
                None => Ok(()),
            }
        },
    )
    .await?;
    tracing::info!(
        "spawned {name} in {} ({}) on {} for {key}",
        launched.home.pane,
        launched.home.home,
        node.as_deref().unwrap_or("the central")
    );
    Ok(Spawned {
        brief: launched.brief,
        name,
        pane: launched.home.pane,
        home: launched.home.home,
        node,
    })
}

/// A session that has not joined, with the pane the db records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NotJoined {
    pub name: String,
    #[schema(required = true)]
    pub pane: Option<String>,
}

/// `wait-joined`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Joined {
    pub joined: Vec<String>,
    pub not_joined: Vec<NotJoined>,
}

/// Wait until each named session has joined (its row is written as its child is started), or `timeout` seconds pass.
pub async fn wait_joined(
    s: &Swarm,
    key: &str,
    names: &[String],
    timeout: i64,
) -> Result<Joined, Error> {
    let deadline = s.now() + f64::from(i32::try_from(timeout).unwrap_or(i32::MAX));
    loop {
        let sessions = list_sessions(&s.db(), key, s.now(), ListOptions::default())?;
        let find = |n: &str| sessions.iter().find(|a| a.name == n);
        let missing: Vec<&String> = names
            .iter()
            .filter(|n| find(n).is_none_or(|a| a.joined_ts.is_none()))
            .collect();
        if missing.is_empty() || s.now() >= deadline {
            return Ok(Joined {
                joined: names
                    .iter()
                    .filter(|n| !missing.contains(n))
                    .cloned()
                    .collect(),
                not_joined: missing
                    .iter()
                    .map(|n| NotJoined {
                        name: (*n).clone(),
                        pane: find(n).and_then(|a| a.pane.clone()),
                    })
                    .collect(),
            });
        }
        s.clock.sleep(JOIN_POLL).await;
    }
}

/// What `create` asks for.
#[derive(Debug, Clone, Copy)]
pub struct CreateSpec<'a> {
    pub size: i64,
    pub model: &'a str,
    pub name: Option<&'a str>,
    pub repo: Option<&'a str>,
}

/// A main session [`launch_main`] starts.
#[derive(Debug, Clone, Copy)]
pub(super) struct MainLaunch<'a> {
    /// The directory its home opens in.
    pub cwd: &'a str,
    /// The main session's name.
    pub session: &'a str,
    pub model: Option<&'a SessionModel>,
    /// The workspace name its home's label shows.
    pub label: Option<&'a str>,
    /// The workspace's name to record; `None` keeps the recorded one.
    pub name: Option<&'a str>,
    /// The session file its conversation resumes.
    pub restore: Option<&'a str>,
}

/// Open the main session's home in `m.cwd`, labelled for the workspace `m.label` names, record it as `key`'s main
/// session on `m.model`, and start its child as the lead: how `create` and `restart` both launch a main session.
pub(super) async fn launch_main(s: &Swarm, key: &str, m: MainLaunch<'_>) -> Result<Home, Error> {
    let MainLaunch {
        cwd,
        session: main_session,
        model,
        label,
        name,
        restore,
    } = m;
    let setting = if restore.is_none() {
        model.map(|model| RoleModel {
            model: Some(model.model.clone()),
            effort: model.thinking.clone(),
        })
    } else {
        None
    };
    let home = s
        .host
        .open_home(cwd, &main_label(label), main_session)
        .await?;
    // No train can end here: a rename ends one only when the new main name already declares a train, and `check_main`
    // refuses a name another session holds.
    let _ = init_workspace_with_model(
        &s.db(),
        key,
        main_session,
        s.now(),
        &WorkspaceFields {
            pane: Some(&home.pane),
            home: Some(&home.home),
            cwd: Some(cwd),
            name,
            ..WorkspaceFields::default()
        },
        setting.as_ref(),
    )?;
    let launch = launch_for(
        s,
        key,
        &Starting {
            name: main_session,
            profile: Some(Profile::Lead),
            main: true,
            model: model.map(|m| m.model.clone()),
            thinking: model.and_then(|m| m.thinking.clone()),
            cwd: Some(cwd.to_owned()),
            restore: restore.map(str::to_owned),
            ..Starting::default()
        },
    )?;
    start_session(s, &home.pane, &launch).await?;
    Ok(home)
}

/// What `create` made: the main session, the sessions started, and which of them joined within the wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CreatedWorkspace {
    pub main: String,
    pub sessions: Vec<Spawned>,
    pub joined: Vec<String>,
    pub not_joined: Vec<NotJoined>,
}

/// Bootstrap a workspace: the main session's name, her rpc home in its directory (the clone `repo` names, else its
/// own directory under the state dir), the db, her child started (no session, no brief), then SIZE sessions and their
/// joins (none for 0: the main session starts the ones it wants).
pub async fn create(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    spec: &CreateSpec<'_>,
) -> Result<CreatedWorkspace, Error> {
    create_with_model_choice(s, exec, key, spec, None).await
}

/// As [`create`], but a supplied exact choice replaces the legacy selector in `spec.model`.
pub(crate) async fn create_with_model_choice(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    spec: &CreateSpec<'_>,
    choice: Option<SessionModel>,
) -> Result<CreatedWorkspace, Error> {
    if spec.size < 0 {
        return Err(Error::refused("size must be an integer ≥ 0"));
    }
    let state = s.state_dir()?;
    {
        let db = s.db();
        if let Some(existing) = list_workspaces(&db)?.into_iter().find(|r| r.key == key) {
            let named = existing
                .name
                .filter(|n| !n.is_empty())
                .map_or_else(String::new, |n| format!(" ({n})"));
            return Err(Error::refused(format!(
                "workspace {key} already exists{named}: `overlord restart` starts its main session again"
            )));
        }
        check_name(&db, key, spec.name)?;
    }
    let model = match choice {
        Some(choice) => {
            check_launch_choice(&s.env, &choice).await?;
            Some(choice)
        }
        None if spec.model.is_empty() => None,
        None => Some(check_launch_selector(&s.env, spec.model).await?),
    };
    let cwd = match spec.repo {
        None => workspace_cwd(key, None, state.path())?,
        Some(repo) => clone_of(exec, &s.env, repo)?,
    };
    let main_session = pick_name(&s.db(), &*s.random)?;
    launch_main(
        s,
        key,
        MainLaunch {
            cwd: &cwd,
            session: &main_session,
            model: model.as_ref(),
            label: spec.name,
            name: spec.name,
            restore: None,
        },
    )
    .await?;
    s.hooks.on_create(key).await?;
    let mut sessions = Vec::new();
    for _ in 0..spec.size {
        sessions.push(spawn_session(s, key, None).await?);
    }
    let names: Vec<String> = sessions.iter().map(|a| a.name.clone()).collect();
    let joined = wait_joined(s, key, &names, JOIN_TIMEOUT).await?;
    Ok(CreatedWorkspace {
        main: main_session,
        sessions,
        joined: joined.joined,
        not_joined: joined.not_joined,
    })
}

/// Scale in one agent: close its home, delete its brief. Only a session whose tickets are
/// all closed; the main session closes or reassigns each first, explicitly.
pub async fn retire(s: &Swarm, key: &str, name: &str) -> Result<Value, Error> {
    let (session, main_home) = {
        let db = s.db();
        let session = retirable_worker(&db, key, name, s.now())?;
        let main_home = checked_main_home(&db, key, session.pane.as_deref())?;
        (session, main_home)
    };
    let pane = session.pane.as_deref();
    let home_close = close_home(s.host.as_ref(), pane, main_home.as_deref()).await?;

    let db = s.db();
    let now = s.now();
    let current = retirable_worker(&db, key, name, now)?;
    if current.created_ts.to_bits() != session.created_ts.to_bits()
        || current.pane != session.pane
        || current.home != session.home
        || current.brief != session.brief
    {
        return Err(Error::refused(format!(
            "{name}: session changed during retirement"
        )));
    }
    checked_main_home(&db, key, pane)?;
    let steps = retirement_steps(home_close, session.brief.as_deref())?;
    retire_worker(&db, key, name, now, false)?;
    Ok(json!({ "name": name, "steps": steps }))
}

fn retirable_worker(db: &Db, key: &str, name: &str, now: f64) -> Result<Session, Error> {
    refuse_retiring_main(db, key, name)?;
    let session = session_load(db, key, name, now)?;
    if session.session.retired_ts.is_some() {
        return Err(Error::refused(format!("{name} is already retired")));
    }
    if !session.idle {
        return Err(Error::refused(format!(
            "{name} still holds {}: close or reassign each one first. On the user's word to retire it, ask them per \
             open ticket: close it or `subject_reassign` it",
            session.open_subjects
        )));
    }
    Ok(session.session)
}

fn checked_main_home(db: &Db, key: &str, pane: Option<&str>) -> Result<Option<String>, Error> {
    let home = main_session(db, key)?.home;
    if let Some(pane) = pane.filter(|pane| !pane.is_empty())
        && (home.as_deref() == Some(pane) || is_main_pane(db, pane)?)
    {
        return Err(Error::refused("refused: main session home"));
    }
    Ok(home)
}

/// The session-side half of a retirement, for a session or a special role. Delete its brief only after confirming
/// the home is closed or absent. The caller checks it may go and updates its own rows after success.
pub async fn retire_home(
    s: &Swarm,
    key: &str,
    pane: Option<&str>,
    brief: Option<&str>,
) -> Result<Map<String, Value>, Error> {
    let main_home = checked_main_home(&s.db(), key, pane)?;
    let home_close = close_home(s.host.as_ref(), pane, main_home.as_deref()).await?;
    checked_main_home(&s.db(), key, pane)?;
    retirement_steps(home_close, brief)
}

fn retirement_steps(home_close: String, brief: Option<&str>) -> Result<Map<String, Value>, Error> {
    if let Some(brief) = brief.filter(|b| !b.is_empty()) {
        match std::fs::remove_file(brief) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(Map::from_iter([
        ("home_close".to_owned(), home_close.into()),
        ("brief".to_owned(), "deleted".into()),
    ]))
}
