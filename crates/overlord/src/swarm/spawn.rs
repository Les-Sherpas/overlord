//! The role-agnostic launch sequence (open a home, write the brief, record the session's row, start the agent)
//! and `spawnSpecial`, the rest of a special role's spawn stacked on it once for the three roles.
//!
//! The row is written before the child starts: the child's first act is omp's MCP discovery, and `/api/mcp` lists a
//! token's tools only once its session is a member of its workspace (`store::tokens::token_owner`). A row written
//! after the start loses that race, and omp never asks again: the session runs with no overlord tools.
//!
//! Light ticket model: a session has no dispatch role, so no role procedure is appended at spawn (`writeRolePrompt`),
//! and the Coordinator role is off in every brief.

use overlord_core::Error;

use super::Swarm;
use super::brief::PromptFields;
use super::launch::{Starting, launch_for, start_session, write_brief};
use super::names::pick_name;
use super::panes::session_dir;
use super::repo::workspace_cwd;
use crate::profile::{Profile, profile_mark};
use crate::role_models::launch_model;
use crate::session_host::{Home, PROGRAM};
use crate::store::sessions::{NewSession, by_instance, main_name, main_session, record_standing};
use crate::store::workspaces::{Workspace, read_workspace, workspace_label};
use crate::vocab::vocabulary;

/// What a launch starts: a plain session, or a special role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchProfile {
    /// A ticket session of this profile (the worker or the documentalist): it runs in its own directory.
    Session(Profile),
    Special(Profile),
}

impl LaunchProfile {
    /// The profile its session runs.
    pub fn profile(self) -> Profile {
        match self {
            LaunchProfile::Session(profile) | LaunchProfile::Special(profile) => profile,
        }
    }
}

/// `LaunchOptions`.
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub profile: LaunchProfile,
    /// The custom role a ticket session runs (`crate::roles`), recorded before its brief is written.
    pub role: Option<String>,
    /// A reviewer's slot, which its brief reads; none for every other session.
    pub instance: Option<String>,
    pub key: String,
    pub name: String,
    pub label: String,
    pub model: Option<String>,
    /// The workspace's directory a special role starts in; a session starts in its own (`session_dir`).
    pub cwd: Option<String>,
    /// The workspace row; read when none.
    pub workspace: Option<Workspace>,
    /// The node it runs on, placed there before its home opens; none runs it on this machine.
    pub node: Option<NodePlace>,
}

/// Where on a node a session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodePlace {
    /// The node's name, as the registry holds it.
    pub node: String,
    /// Its directory, a path relative to the node's home (`worktrees/<slug>`, `folders/<name>`).
    pub replica: String,
}

/// What a launch did: the home, the brief path, and whether the agent was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launched {
    pub home: Home,
    pub brief: String,
    pub started: bool,
}

/// Open a home, write the role's brief, `record` the session's row (its home and brief path), and start the agent
/// unless the pane already runs PROGRAM. A session runs in its own directory, an old pane included; a special role in
/// the workspace's directory.
pub async fn launch_session(
    s: &Swarm,
    o: LaunchOptions,
    record: impl FnOnce(&Home, &str) -> Result<(), Error> + Send,
) -> Result<Launched, Error> {
    let state = s.state_dir()?;
    let workspace = match o.workspace {
        Some(w) => w,
        None => read_workspace(&s.db(), &o.key)?,
    };
    let main = main_name(&s.db(), &o.key)?;
    let is_session = matches!(o.profile, LaunchProfile::Session(_));
    let dir = if is_session {
        session_dir(&o.name, state.path())?
            .to_string_lossy()
            .into_owned()
    } else {
        o.cwd
            .clone()
            .or_else(|| workspace.cwd.clone())
            .unwrap_or_default()
    };
    if let Some(on) = &o.node {
        s.host.place(&o.name, &on.node, &on.replica).await?;
    }
    let prepared = async {
        let home = s.host.open_home(&dir, &o.label, &o.name).await?;
        let brief = {
            let db = s.db();
            if let Some(role) = &o.role {
                crate::roles::record_session_role(&db, &o.key, &o.name, role)?;
            }
            let vocab = vocabulary(&db, &o.key)?;
            let profile = o.profile.profile();
            let label = workspace_label(&workspace.key, workspace.name.as_deref());
            let path = write_brief(
                &db,
                state.path(),
                &o.key,
                profile,
                &PromptFields {
                    key: &o.key,
                    name: &o.name,
                    main: &main,
                    workspace_label: Some(&label),
                    vocab: &vocab,
                    profile,
                    instance: o.instance.as_deref(),
                },
            )?;
            path.to_string_lossy().into_owned()
        };
        record(&home, &brief)?;
        Ok::<_, Error>((home, brief))
    }
    .await;
    let (home, brief) = match prepared {
        Ok(prepared) => prepared,
        Err(e) => {
            // No child started and no row names the session: its placement goes, so no restart reads it back.
            if o.node.is_some()
                && let Err(left) = s.host.unplace(&o.name).await
            {
                tracing::warn!("{}: its placement kept: {}", o.name, left.message());
            }
            return Err(e);
        }
    };
    let status = s.host.status(&home.pane).await?;
    let started = status.is_none_or(|p| p.session.as_deref() != Some(PROGRAM));
    if started {
        let launch = launch_for(
            s,
            &o.key,
            &Starting {
                name: &o.name,
                profile: Some(o.profile.profile()),
                main: false,
                brief: Some(&brief),
                model: o.model.clone(),
                cwd: is_session.then(|| dir.clone()),
                restore: None,
            },
        )?;
        start_session(s, &home.pane, &launch).await?;
    }
    Ok(Launched {
        home,
        brief,
        started,
    })
}

/// A workspace that can spawn a session of a role: its row, its directory (checked before anything spawns), and the
/// model a new session of the role starts on (`role_models::launch_model`).
#[derive(Debug, Clone)]
pub struct Spawnable {
    pub workspace: Workspace,
    /// The main session's name: the one every spawn serves.
    pub main: String,
    pub cwd: String,
    pub model: String,
}

/// The workspace row, its cwd (`workspace_cwd`) checked before anything spawns, and `profile`'s model: the special roles
/// start there, while a session starts in its own directory, never in a checkout.
pub fn spawnable(s: &Swarm, key: &str, profile: Profile) -> Result<Spawnable, Error> {
    let state = s.state_dir()?;
    let db = s.db();
    let r = read_workspace(&db, key)?;
    let main = main_session(&db, key)?;
    let model = launch_model(&db, key, profile)?;
    let (Some(model), Some(_)) = (model, main.home.as_deref().filter(|h| !h.is_empty())) else {
        return Err(Error::refused(format!(
            "workspace {key} has no model/home recorded: run `overlord create` or `overlord restart`"
        )));
    };
    let cwd = workspace_cwd(key, r.cwd.as_deref(), state.path())?;
    Ok(Spawnable {
        workspace: r,
        main: main.name,
        cwd,
        model,
    })
}

/// What [`name_and_launch`] did: the new session's name and its launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub launched: Launched,
}

/// Pick and reserve a fresh name (`names::pick_name`), then launch the session with the options its name decides,
/// `record`ing its row (name, home, brief path) before its child starts.
pub async fn name_and_launch(
    s: &Swarm,
    options: impl FnOnce(&str) -> LaunchOptions + Send,
    record: impl FnOnce(&str, &Home, &str) -> Result<(), Error> + Send,
) -> Result<Named, Error> {
    let name = pick_name(&s.db(), &*s.random)?;
    let launched =
        launch_session(s, options(&name), |home, brief| record(&name, home, brief)).await?;
    Ok(Named { name, launched })
}

/// What `spawn_special` started, in TS's key order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SpawnedSpecial {
    pub brief: String,
    pub model: String,
    pub name: String,
    pub pane: String,
    pub home: String,
}

/// What a special spawn wrote, for the role's `record` hook.
#[derive(Debug, Clone, Copy)]
pub struct SpawnedRows<'a> {
    pub key: &'a str,
    pub now: f64,
}

/// The rows only one profile keeps, written in the same transaction as its `sessions` row.
pub type RecordFn =
    dyn Fn(&rusqlite::Connection, &SpawnedRows<'_>) -> rusqlite::Result<()> + Send + Sync;

/// What the role's own spawn adds to the shared sequence.
pub struct SpecialSpawn<'a> {
    pub profile: Profile,
    /// The instance this spawn fills, for an instanced role; none otherwise.
    pub instance: Option<&'a str>,
    /// The rows only this profile keeps (a reviewer's idle mark).
    pub record: Option<&'a RecordFn>,
    /// `--model`: overrides the role's model.
    pub model: Option<&'a str>,
}

impl std::fmt::Debug for SpecialSpawn<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpecialSpawn")
            .field("role", &self.profile)
            .field("instance", &self.instance)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// The reviewer pool's and the orchestrator's spawn, once: the role's model, a fresh name, a home and its
/// brief and the role's row. A session whose recorded pane still runs is
/// refused. The replaced row's session is cleared: a restore would resume the old agent under the new name.
pub async fn spawn_special(
    s: &Swarm,
    key: &str,
    spec: &SpecialSpawn<'_>,
) -> Result<SpawnedSpecial, Error> {
    let profile = spec.profile;
    let column = profile.instance();
    let instance = spec.instance;
    if column.is_none() != instance.is_none() {
        return Err(Error::internal(format!(
            "{profile} spawn: instance {} for a role keyed by {}",
            overlord_core::json::repr(instance.unwrap_or("none")),
            column.unwrap_or("workspace")
        )));
    }
    let r = spawnable(s, key, profile)?;
    let old = by_instance(&s.db(), key, profile, instance)?;
    let who = instance.map_or_else(
        || profile.name().to_owned(),
        |i| format!("{profile} for {i}"),
    );
    if let Some(old) = &old
        && let Some(pane) = old.pane.as_deref().filter(|p| !p.is_empty())
        && s.host.status(pane).await?.is_some()
    {
        return Err(Error::refused(format!(
            "workspace {key} already has a live {who} {} in {pane}",
            old.name
        )));
    }
    let model = spec.model.map_or_else(|| r.model.clone(), str::to_owned);
    let label = profile_mark(
        profile,
        &workspace_label(&r.workspace.key, r.workspace.name.as_deref()),
        instance,
    );
    let Named { name, launched } = name_and_launch(
        s,
        |name| LaunchOptions {
            profile: LaunchProfile::Special(profile),
            role: None,
            instance: instance.map(str::to_owned),
            key: key.to_owned(),
            name: name.to_owned(),
            label,
            model: Some(model.clone()),
            cwd: Some(r.cwd.clone()),
            workspace: Some(r.workspace.clone()),
            node: None,
        },
        |name, home, brief| {
            let now = s.now();
            s.db().tx(|conn| {
                record_standing(
                    conn,
                    key,
                    profile,
                    instance,
                    &NewSession {
                        name,
                        profile: Some(profile),
                        main: false,
                        instance,
                        pane: Some(&home.pane),
                        home: Some(&home.home),
                        brief: Some(brief),
                        model: Some(&model),
                    },
                    now,
                )?;
                if let Some(record) = spec.record {
                    record(conn, &SpawnedRows { key, now })?;
                }
                Ok::<(), rusqlite::Error>(())
            })?;
            Ok(())
        },
    )
    .await?;
    tracing::info!(
        "spawned {who} {name} in {} ({}) for {key}",
        launched.home.pane,
        launched.home.home
    );
    Ok(SpawnedSpecial {
        brief: launched.brief,
        model,
        name,
        pane: launched.home.pane,
        home: launched.home.home,
    })
}
