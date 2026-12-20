//! Roles as data: the ticket roles a workspace's main session creates at runtime with `role set` (on the user's
//! approval, `approvals::needs_approval`), beside the built-in profiles (`crate::profile::Profile`), which stay in code
//! and whose shape no verb changes.
//!
//! A custom role is a ticket role only (dispatch and schedules name it; it is never standing). It picks among shapes
//! overlord already enforces, never guard rules or verbs by name:
//! - its [`Placement`]: `scratch` (its own directory, no repository needed, no branch, worktree, slot or review; the
//!   session runs with the documentalist's standing, so the guard refuses it every commit, push, pull request and
//!   merge) or `worktree` (a worktree and branch and the whole delivery cycle, the worker's standing and rules);
//! - its [`ToolGroup`]s, a fixed catalogue of overlord tools on top of its ticket verbs;
//! - which vault providers its sessions use (`unlock_vault`, `search_credential`, `get_credential`,
//!   `with_credentials`), none to all of [`Provider::ALL`];
//! - its model (none: its placement's built-in's) and its prompt, read as its brief in place of the built-in's own part.
//!
//! The hard limits apply to every role whatever its row says: no session merges, a push or force push to a protected
//! branch follows the user's `guard.push` and `guard.push-force`, and every verb that acts for the user waits for the
//! user's click.
//!
//! `session_roles` names the custom role a ticket session runs, written before its brief so the brief is the role's
//! prompt; `sessions.profile` keeps the built-in its placement runs on.

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_core::template::{render, unknown_placeholders};
use overlord_db::Db;
use overlord_node_proto::vault::Provider;
use rusqlite::{OptionalExtension as _, Row, params};
use serde::Serialize;
use utoipa::ToSchema;

use crate::cron::user::SCHEDULE_ACTION;
use crate::profile::Profile;
use crate::swarm::brief::{PromptFields, prompt_values};

/// The longest role name.
pub const NAME_MAX: usize = 32;
/// The longest description: one line.
pub const DESCRIPTION_MAX: usize = 160;
/// The longest prompt, in bytes.
pub const PROMPT_MAX: usize = 20_000;
/// The icon a role gets when `role set` names none.
pub const DEFAULT_ICON: &str = "🧩";

/// Names no custom role takes: the built-in profiles, the tool roles, and the profiles of past releases a stored row
/// may still name.
const RESERVED: &[&str] = &[
    "lead",
    "worker",
    "documentalist",
    "reviewer",
    "orchestrator",
    "main",
    "builder",
    "bare",
    "user",
    "scout",
    "triager",
    "sweeper",
    "soul",
];

/// Where a custom role's tickets run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// Its session's own directory: no repository needed, nothing committed, pushed or merged.
    Scratch,
    /// A worktree and a branch, delivered through a pull request and a merge slot.
    Worktree,
}

impl Placement {
    pub const ALL: [Placement; 2] = [Placement::Scratch, Placement::Worktree];

    pub const fn name(self) -> &'static str {
        match self {
            Placement::Scratch => "scratch",
            Placement::Worktree => "worktree",
        }
    }

    pub fn parse(text: &str) -> Result<Placement, Error> {
        Placement::ALL
            .into_iter()
            .find(|p| p.name() == text)
            .ok_or_else(|| {
                Error::refused(format!(
                    "no placement {}: scratch (its own directory, no repository, no pull request) or worktree (a branch delivered through a pull request)",
                    repr(text)
                ))
            })
    }

    /// The built-in its sessions run as: its standing for the guard, its stack's shared parts, its settings.
    pub const fn base(self) -> Profile {
        match self {
            Placement::Scratch => Profile::Documentalist,
            Placement::Worktree => Profile::Worker,
        }
    }
}

/// A group of overlord tools a custom role may hold beyond its ticket verbs (note, title, block, depend, close), which
/// every ticket role holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToolGroup {
    /// `memory_recall`, `memory_retain`: the workspace's memory.
    Memory,
    /// `lens_set`, `lens_remove`: lenses on the dashboard or in its chat.
    Lens,
}

impl ToolGroup {
    pub const ALL: [ToolGroup; 2] = [ToolGroup::Memory, ToolGroup::Lens];

    pub const fn name(self) -> &'static str {
        match self {
            ToolGroup::Memory => "memory",
            ToolGroup::Lens => "lens",
        }
    }

    /// The verb paths the group holds.
    pub const fn paths(self) -> &'static [&'static str] {
        match self {
            ToolGroup::Memory => &["memory recall", "memory retain"],
            ToolGroup::Lens => &["lens set", "lens remove"],
        }
    }

    pub fn parse(text: &str) -> Result<ToolGroup, Error> {
        ToolGroup::ALL
            .into_iter()
            .find(|g| g.name() == text)
            .ok_or_else(|| {
                Error::refused(format!(
                    "no tool group {}: the groups are memory and lens (the ticket verbs are every role's)",
                    repr(text)
                ))
            })
    }
}

/// One custom role of a workspace.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct CustomRole {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub placement: Placement,
    pub tools: Vec<ToolGroup>,
    /// The vault providers its sessions use (`1password`, `bitwarden`), in [`Provider::ALL`]'s order; empty: none.
    #[schema(value_type = Vec<String>)]
    pub vault: Vec<Provider>,
    /// Its sessions' model; `null`: its placement's built-in's.
    #[schema(required = true)]
    pub model: Option<String>,
    /// Its brief's template, read in place of the built-in's own part.
    pub prompt: String,
    /// The session or `user` that created it.
    pub created_by: String,
    pub created_ts: f64,
    pub updated_ts: f64,
}

impl CustomRole {
    /// Whether its sessions hold the tool at verb `path`: a path in a group it lacks is withheld, every other is its
    /// placement's built-in's to give.
    pub fn allows_tool(&self, path: &str) -> bool {
        ToolGroup::ALL
            .into_iter()
            .filter(|g| g.paths().contains(&path))
            .all(|g| self.tools.contains(&g))
    }
}

const COLUMNS: &str = "name, description, icon, placement, tools, vault_providers, model, prompt, created_by, created_ts, updated_ts";

/// The vault providers a session of built-in `role` running custom role `custom` uses: the custom role's own, else
/// both for a builder and the main session, none for any other.
pub fn vault_providers(role: crate::profile::Role, custom: Option<&CustomRole>) -> Vec<Provider> {
    use crate::profile::Role;
    match custom {
        Some(c) => c.vault.clone(),
        None if matches!(role, Role::Builder | Role::Main) => Provider::ALL.to_vec(),
        None => Vec::new(),
    }
}

/// `providers` as a role keeps them: each once, in [`Provider::ALL`]'s order.
pub fn vault_set(providers: &[Provider]) -> Vec<Provider> {
    Provider::ALL
        .into_iter()
        .filter(|p| providers.contains(p))
        .collect()
}

/// The providers `role set --vault` names: each value `1password`, `bitwarden`, a comma-separated list of them, or
/// `none` alone.
pub fn parse_vault(values: &[String]) -> Result<Vec<Provider>, Error> {
    let names: Vec<&str> = values
        .iter()
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    if names == ["none"] {
        return Ok(Vec::new());
    }
    let providers = names
        .iter()
        .map(|name| {
            Provider::parse(name).ok_or_else(|| {
                Error::refused(format!(
                    "vault {}: the providers are 1password and bitwarden, or none alone",
                    repr(name)
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(vault_set(&providers))
}

fn role_row(r: &Row<'_>) -> rusqlite::Result<CustomRole> {
    let placement: String = r.get(3)?;
    let tools: String = r.get(4)?;
    let bad = |i, what: String| {
        rusqlite::Error::FromSqlConversionFailure(
            i,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::other(what)),
        )
    };
    let placement = Placement::parse(&placement).map_err(|e| bad(3, e.message().to_owned()))?;
    let names: Vec<String> = serde_json::from_str(&tools).map_err(|e| bad(4, e.to_string()))?;
    let tools = names
        .iter()
        .map(|n| ToolGroup::parse(n))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| bad(4, e.message().to_owned()))?;
    Ok(CustomRole {
        name: r.get(0)?,
        description: r.get(1)?,
        icon: r.get(2)?,
        placement,
        tools,
        vault: {
            let vault: String = r.get(5)?;
            let names: Vec<String> =
                serde_json::from_str(&vault).map_err(|e| bad(5, e.to_string()))?;
            names
                .iter()
                .map(|n| Provider::parse(n).ok_or_else(|| bad(5, format!("no vault provider {n}"))))
                .collect::<rusqlite::Result<Vec<_>>>()?
        },
        model: r.get(6)?,
        prompt: r.get(7)?,
        created_by: r.get(8)?,
        created_ts: r.get(9)?,
        updated_ts: r.get(10)?,
    })
}

/// Refuse `name` as a custom role's: lowercase ASCII letters, digits and `-`, a letter first, at most [`NAME_MAX`], and
/// no built-in's or reserved name.
pub fn check_name(name: &str) -> Result<(), Error> {
    let shaped = name.len() >= 2
        && name.len() <= NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !shaped {
        return Err(Error::refused(format!(
            "role name {}: 2 to {NAME_MAX} lowercase letters, digits and `-`, a letter first",
            repr(name)
        )));
    }
    if RESERVED.contains(&name) {
        return Err(Error::refused(format!(
            "role name {}: a built-in's or a reserved name; pick another",
            repr(name)
        )));
    }
    Ok(())
}

/// Workspace `key`'s custom roles, by name.
pub fn list(db: &Db, key: &str) -> Result<Vec<CustomRole>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM roles WHERE workspace=? ORDER BY name"
    ))?;
    let rows = stmt
        .query_map([key], role_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Custom role `name` of workspace `key`, if it has one.
pub fn get(db: &Db, key: &str, name: &str) -> Result<Option<CustomRole>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM roles WHERE workspace=? AND name=?"),
            [key, name],
            role_row,
        )
        .optional()?)
}

/// A built-in profile as `role list` shows it: what it is for, whether a dispatch or a schedule can name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BuiltinRole {
    pub name: &'static str,
    pub description: &'static str,
    pub icon: &'static str,
    /// A dispatch or a schedule names it: the worker and the documentalist.
    pub ticket: bool,
}

/// What a built-in profile is for, as `role list`, the dispatch help and the schedules picker say it.
pub const fn builtin_description(p: Profile) -> &'static str {
    match p {
        Profile::Lead => "the main session: dispatches tickets, never codes",
        Profile::Worker => {
            "changes code: a worktree, a branch and a pull request through the merge queue"
        }
        Profile::Documentalist => "reports, research, documents: no pull request",
        Profile::Orchestrator => "the merge orchestrator, kept by overlord",
    }
}

/// Every built-in profile, in panel order.
pub fn builtins() -> Vec<BuiltinRole> {
    Profile::ALL
        .into_iter()
        .map(|p| BuiltinRole {
            name: p.name(),
            description: builtin_description(p),
            icon: p.icon(),
            ticket: p.is_ticket_session(),
        })
        .collect()
}

/// The role a ticket is dispatched to: a built-in ticket profile, or a custom role, which runs on its placement's
/// built-in.
#[derive(Debug, Clone, PartialEq)]
pub struct TicketRole {
    /// The built-in its session runs as.
    pub profile: Profile,
    pub custom: Option<CustomRole>,
}

impl TicketRole {
    /// A built-in ticket profile's role.
    pub const fn builtin(profile: Profile) -> TicketRole {
        TicketRole {
            profile,
            custom: None,
        }
    }

    /// The name a dispatch, a schedule and the session's records give it.
    pub fn name(&self) -> &str {
        self.custom
            .as_ref()
            .map_or_else(|| self.profile.name(), |c| c.name.as_str())
    }

    /// The custom role's name; none for a built-in.
    pub fn custom_name(&self) -> Option<&str> {
        self.custom.as_ref().map(|c| c.name.as_str())
    }

    /// Whether its tickets run the delivery cycle (worktree, branch, pull request, slot): its built-in's.
    pub const fn delivers(&self) -> bool {
        self.profile.delivers()
    }

    /// The model its sessions start on when the dispatch names none: the custom role's own, if any.
    pub fn model(&self) -> Option<&str> {
        self.custom.as_ref().and_then(|c| c.model.as_deref())
    }
}

/// The names a dispatch or a schedule takes in workspace `key`: the built-in ticket profiles, then its custom roles.
pub fn ticket_role_names(db: &Db, key: &str) -> Result<Vec<String>, Error> {
    let mut names: Vec<String> = Profile::ALL
        .into_iter()
        .filter(|p| p.is_ticket_session())
        .map(|p| p.name().to_owned())
        .collect();
    names.extend(list(db, key)?.into_iter().map(|r| r.name));
    Ok(names)
}

/// The ticket role `name` names in workspace `key`; refused, listing the names it takes, when it names none.
pub fn ticket_role(db: &Db, key: &str, name: &str) -> Result<TicketRole, Error> {
    if let Some(p) = Profile::parse(name).filter(|p| p.is_ticket_session()) {
        return Ok(TicketRole::builtin(p));
    }
    if let Some(custom) = get(db, key, name)? {
        return Ok(TicketRole {
            profile: custom.placement.base(),
            custom: Some(custom),
        });
    }
    Err(Error::refused(format!(
        "no ticket role {}: {} (worker changes code through a pull request, documentalist writes reports and research; `role_list` describes each)",
        repr(name),
        ticket_role_names(db, key)?.join(", ")
    )))
}

/// What `role set` writes: every field of the role, a whole replace of one that exists.
#[derive(Debug, Clone)]
pub struct RoleSet<'a> {
    pub name: &'a str,
    pub description: &'a str,
    /// None: the stored one's, else [`DEFAULT_ICON`].
    pub icon: Option<&'a str>,
    pub placement: Placement,
    pub tools: &'a [ToolGroup],
    pub vault: &'a [Provider],
    pub model: Option<&'a str>,
    pub prompt: &'a str,
    /// The session or `user` writing it.
    pub by: &'a str,
    pub now: f64,
}

/// The values a role's prompt renders with: the one value set, its session and main session stood in for.
fn check_values(
    db: &Db,
    key: &str,
    base: Profile,
) -> Result<overlord_core::template::Values, Error> {
    let vocab = crate::vocab::vocabulary(db, key)?;
    Ok(prompt_values(&PromptFields {
        key,
        name: "Session",
        main: "Main",
        workspace_label: None,
        vocab: &vocab,
        profile: base,
    }))
}

/// Create or replace custom role `s.name` of workspace `key`; refused for a bad name, description, icon or prompt, and
/// for a placement change while a live session runs the role (its directory and standing were set at its spawn).
pub fn set(db: &Db, key: &str, s: &RoleSet<'_>) -> Result<CustomRole, Error> {
    crate::store::workspaces::assert_workspace(db, key)?;
    check_name(s.name)?;
    let description = s.description.trim();
    if description.is_empty()
        || description.contains('\n')
        || description.chars().count() > DESCRIPTION_MAX
    {
        return Err(Error::refused(format!(
            "role {}: its description is one line of 1 to {DESCRIPTION_MAX} characters",
            s.name
        )));
    }
    let prompt = s.prompt.trim();
    if prompt.is_empty() || prompt.len() > PROMPT_MAX {
        return Err(Error::refused(format!(
            "role {}: its prompt is 1 to {PROMPT_MAX} bytes of template",
            s.name
        )));
    }
    if prompt.contains("<rule") {
        return Err(Error::refused(format!(
            "role {}: its prompt carries no <rule> tags: write it as prose",
            s.name
        )));
    }
    let values = check_values(db, key, s.placement.base())?;
    let names: BTreeSet<String> = values.keys().cloned().collect();
    let unknown = unknown_placeholders(prompt, &names);
    if !unknown.is_empty() {
        return Err(Error::refused(format!(
            "role {}: its prompt reads {}, which no session's values fill",
            s.name,
            unknown.join(", ")
        )));
    }
    render(prompt, &values, &format!("the {} role's prompt", s.name))?;
    let old = get(db, key, s.name)?;
    if let Some(old) = &old
        && old.placement != s.placement
        && !live_sessions(db, key, s.name)?.is_empty()
    {
        return Err(Error::refused(format!(
            "role {}: its placement stays {} while {} run it; change it once they ended",
            s.name,
            old.placement.name(),
            live_sessions(db, key, s.name)?.join(", ")
        )));
    }
    let icon = s
        .icon
        .map(str::trim)
        .filter(|i| !i.is_empty())
        .map(str::to_owned)
        .or_else(|| old.as_ref().map(|o| o.icon.clone()))
        .unwrap_or_else(|| DEFAULT_ICON.to_owned());
    if icon.chars().count() > 4 {
        return Err(Error::refused(format!(
            "role {}: its icon is one emoji",
            s.name
        )));
    }
    let mut tools: Vec<ToolGroup> = s.tools.to_vec();
    tools.sort();
    tools.dedup();
    let tools_json = serde_json::to_string(&tools.iter().map(|g| g.name()).collect::<Vec<_>>())
        .map_err(Error::internal)?;
    let vault_json = serde_json::to_string(
        &vault_set(s.vault)
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>(),
    )
    .map_err(Error::internal)?;
    let model = s.model.map(str::trim).filter(|m| !m.is_empty());
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO roles (workspace, name, description, icon, placement, tools, vault_providers, model, prompt, created_by, created_ts, updated_ts)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?11)
             ON CONFLICT(workspace, name) DO UPDATE SET description=excluded.description, icon=excluded.icon,
               placement=excluded.placement, tools=excluded.tools, vault_providers=excluded.vault_providers, model=excluded.model,
               prompt=excluded.prompt, updated_ts=excluded.updated_ts",
            params![
                key,
                s.name,
                description,
                icon,
                s.placement.name(),
                tools_json,
                vault_json,
                model,
                prompt,
                s.by,
                s.now
            ],
        )
        .map(|_| ())
    })?;
    get(db, key, s.name)?.ok_or_else(|| Error::internal(format!("role {} not written", s.name)))
}

/// The live sessions running custom role `name`.
fn live_sessions(db: &Db, key: &str, name: &str) -> Result<Vec<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT r.session FROM session_roles r JOIN sessions s ON s.workspace = r.workspace AND s.name = r.session
          WHERE r.workspace=? AND r.role=? AND s.retired_ts IS NULL ORDER BY r.session",
    )?;
    let rows = stmt
        .query_map([key, name], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

/// The user schedules that dispatch to role `name`.
fn schedules_of(db: &Db, key: &str, name: &str) -> Result<Vec<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT name FROM crons WHERE workspace=? AND action=? AND json_extract(args, '$.profile')=? ORDER BY name",
    )?;
    let rows = stmt
        .query_map([key, SCHEDULE_ACTION, name], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

/// Remove custom role `name` of workspace `key`; refused while a live session runs it (its ticket is open) or a
/// schedule dispatches to it.
pub fn remove(db: &Db, key: &str, name: &str) -> Result<CustomRole, Error> {
    let Some(role) = get(db, key, name)? else {
        return Err(Error::refused(format!(
            "no custom role {} in {key}: `role_list` shows them; a built-in is never removed",
            repr(name)
        )));
    };
    let sessions = live_sessions(db, key, name)?;
    if !sessions.is_empty() {
        return Err(Error::refused(format!(
            "role {name} runs {}: remove it once they ended",
            sessions.join(", ")
        )));
    }
    let schedules = schedules_of(db, key, name)?;
    if !schedules.is_empty() {
        return Err(Error::refused(format!(
            "schedules {} dispatch to role {name}: move them to another role or remove them first",
            schedules.join(", ")
        )));
    }
    db.tx(|conn| {
        conn.execute(
            "DELETE FROM roles WHERE workspace=? AND name=?",
            [key, name],
        )
        .map(|_| ())
    })?;
    Ok(role)
}

/// Record that session `session` of `key` runs custom role `role`: before its brief is written, which reads it.
pub fn record_session_role(db: &Db, key: &str, session: &str, role: &str) -> Result<(), Error> {
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO session_roles (workspace, session, role) VALUES (?,?,?)
             ON CONFLICT(workspace, session) DO UPDATE SET role=excluded.role",
            [key, session, role],
        )
        .map(|_| ())
    })?;
    Ok(())
}

/// The name of the custom role session `session` of `key` runs; none for a built-in's session.
pub fn session_role_name(db: &Db, key: &str, session: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT role FROM session_roles WHERE workspace=? AND session=?",
            [key, session],
            |r| r.get(0),
        )
        .optional()?)
}

/// The custom role session `session` of `key` runs, while the workspace still has it.
pub fn session_role(db: &Db, key: &str, session: &str) -> Result<Option<CustomRole>, Error> {
    match session_role_name(db, key, session)? {
        None => Ok(None),
        Some(name) => get(db, key, &name),
    }
}

/// The brief of a session running `role`: its prompt, filled with `f`'s values.
pub fn render_prompt(role: &CustomRole, f: &PromptFields<'_>) -> Result<String, Error> {
    let text = render(
        &role.prompt,
        &prompt_values(f),
        &format!("the {} role's prompt", role.name),
    )?;
    Ok(format!("{}\n", text.trim_end()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const KEY: &str = "/w";

    fn db() -> Db {
        let db = overlord_db::testdb();
        crate::store::workspaces::init_workspace(
            &db,
            KEY,
            "Lead",
            0.0,
            &crate::store::workspaces::WorkspaceFields::default(),
        )
        .unwrap();
        db
    }

    fn generic(prompt: &str) -> RoleSet<'_> {
        RoleSet {
            name: "generic",
            description: "runs a task: no repository, no pull request",
            icon: None,
            placement: Placement::Scratch,
            tools: &[ToolGroup::Memory],
            vault: &[],
            model: None,
            prompt,
            by: "Main",
            now: 1.0,
        }
    }

    #[test]
    fn a_custom_role_is_a_ticket_role_running_on_its_placements_builtin() {
        let db = db();
        set(&db, KEY, &generic("Do the task, {{ W }}.")).unwrap();
        let role = ticket_role(&db, KEY, "generic").unwrap();
        assert_eq!(role.profile, Profile::Documentalist);
        assert!(!role.delivers());
        assert_eq!(role.name(), "generic");
        assert_eq!(
            ticket_role_names(&db, KEY).unwrap(),
            ["worker", "documentalist", "generic"]
        );
        assert_eq!(
            ticket_role(&db, KEY, "worker").unwrap(),
            TicketRole::builtin(Profile::Worker)
        );
        let refused = ticket_role(&db, KEY, "reviewer").unwrap_err();
        assert!(
            refused.message().contains("worker, documentalist, generic"),
            "{}",
            refused.message()
        );
    }

    #[test]
    fn a_name_of_a_builtin_or_out_of_shape_is_refused() {
        for bad in [
            "worker",
            "documentalist",
            "reviewer",
            "main",
            "Generic",
            "-x",
            "x",
            "a b",
            "ops-",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        check_name("ops-2").unwrap();
    }

    #[test]
    fn a_prompt_naming_an_unfilled_placeholder_is_refused() {
        let db = db();
        let e = set(&db, KEY, &generic("Hi {{ NOPE }}")).unwrap_err();
        assert!(e.message().contains("NOPE"), "{}", e.message());
        assert!(get(&db, KEY, "generic").unwrap().is_none());
    }

    #[test]
    fn a_set_replaces_the_role_and_keeps_its_author_and_icon() {
        let db = db();
        set(
            &db,
            KEY,
            &RoleSet {
                icon: Some("🧹"),
                ..generic("one")
            },
        )
        .unwrap();
        let again = set(
            &db,
            KEY,
            &RoleSet {
                by: "user",
                now: 2.0,
                tools: &[ToolGroup::Lens, ToolGroup::Memory, ToolGroup::Lens],
                ..generic("two")
            },
        )
        .unwrap();
        assert_eq!(again.prompt, "two");
        assert_eq!(again.icon, "🧹");
        assert_eq!(again.created_by, "Main");
        assert_eq!(again.tools, [ToolGroup::Memory, ToolGroup::Lens]);
        assert!((again.updated_ts - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn tool_groups_withhold_only_their_own_tools() {
        let db = db();
        let role = set(&db, KEY, &generic("p")).unwrap();
        assert!(role.allows_tool("memory retain"));
        assert!(!role.allows_tool("lens set"));
        assert!(role.allows_tool("subject close"));
    }

    #[test]
    fn a_role_a_live_session_or_a_schedule_uses_is_not_removed() {
        let db = db();
        set(&db, KEY, &generic("p")).unwrap();
        db.conn()
            .execute_batch(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Gen', 'documentalist', 0);",
            )
            .unwrap();
        record_session_role(&db, KEY, "Gen", "generic").unwrap();
        let e = remove(&db, KEY, "generic").unwrap_err();
        assert!(e.message().contains("Gen"), "{}", e.message());
        let moved = set(
            &db,
            KEY,
            &RoleSet {
                placement: Placement::Worktree,
                ..generic("p")
            },
        )
        .unwrap_err();
        assert!(moved.message().contains("placement"), "{}", moved.message());
        db.conn()
            .execute_batch("UPDATE sessions SET retired_ts = 1 WHERE name = 'Gen';")
            .unwrap();
        assert_eq!(
            session_role(&db, KEY, "Gen").unwrap().unwrap().name,
            "generic"
        );
        remove(&db, KEY, "generic").unwrap();
        assert!(session_role(&db, KEY, "Gen").unwrap().is_none());
        assert!(remove(&db, KEY, "generic").is_err());
    }
}
