//! One row per project key, with an optional human name; its main session is a `sessions` row.

use overlord_core::json::{js_trim, repr};
use overlord_core::state::iso;
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::sessions::{main_session, write_main};
use crate::hindsight::bank::bank_id;
use crate::merge::slots::Slot;
use crate::merge::train::Train;
use crate::profile::Profile;
use crate::role_models::{RoleCatalog, RoleModel, lead_selector, write_role_model};

/// A workspace as the CLI prints it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Workspace {
    pub key: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
}

/// The admin listing's row: a workspace's key and name, never its rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct WorkspaceListing {
    pub key: String,
    #[schema(required = true)]
    pub name: Option<String>,
}

/// What `init_workspace` records; an omitted field keeps its stored value. `pane` and `home` are the main session's,
/// `model` the main session's model selector (`provider/id:effort`, stored apart in `role_models`).
#[derive(Debug, Clone, Copy, Default)]
pub struct WorkspaceFields<'a> {
    pub pane: Option<&'a str>,
    pub model: Option<&'a str>,
    pub home: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub name: Option<&'a str>,
}

fn no_workspace(key: &str) -> Error {
    Error::refused(format!(
        "no workspace {} in the db: run `overlord init` first",
        repr(key)
    ))
}

fn key_where(db: &Db, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(sql, params, |row| row.get(0))
        .optional()?)
}

/// Refused unless the workspace exists: `read_workspace`'s guard, for a caller that needs no row.
pub fn assert_workspace(db: &Db, key: &str) -> Result<(), Error> {
    match key_where(db, "SELECT key FROM workspaces WHERE key=?", &[&key])? {
        Some(_) => Ok(()),
        None => Err(no_workspace(key)),
    }
}

/// The workspace's row; `model` is the main session's own setting as a selector (`role_models::lead_selector`).
pub fn read_workspace(db: &Db, key: &str) -> Result<Workspace, Error> {
    let mut workspace = db
        .conn()
        .query_row(
            "SELECT key, name, cwd, created_ts, updated_ts FROM workspaces WHERE key=?",
            [key],
            |r| {
                Ok(Workspace {
                    key: r.get(0)?,
                    name: r.get(1)?,
                    model: None,
                    cwd: r.get(2)?,
                    created: iso(Some(r.get(3)?)),
                    updated: iso(Some(r.get(4)?)),
                })
            },
        )
        .optional()?
        .ok_or_else(|| no_workspace(key))?;
    workspace.model = lead_selector(db, key)?;
    Ok(workspace)
}

/// Every workspace key, in the boot loop's order (`created_ts`, then key).
pub fn workspace_keys(db: &Db) -> Result<Vec<String>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT key FROM workspaces ORDER BY created_ts, key")?;
    let keys = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(keys)
}

/// How a workspace is shown to people: its name, else its key (an empty name counts as none).
pub fn workspace_label(key: &str, name: Option<&str>) -> String {
    name.filter(|n| !n.is_empty()).unwrap_or(key).to_owned()
}

/// Refused unless `name` is usable for `key`: non-empty, not key-like, not another workspace's.
pub fn check_name(db: &Db, key: &str, name: Option<&str>) -> Result<(), Error> {
    let Some(name) = name else {
        return Ok(());
    };
    if js_trim(name).is_empty() || name.starts_with('/') {
        return Err(Error::refused(
            "a workspace name is non-empty and does not start with '/' (that is a key)",
        ));
    }
    if let Some(other) = key_where(
        db,
        "SELECT key FROM workspaces WHERE name=? AND key!=?",
        &[&name, &key],
    )? {
        return Err(Error::refused(format!(
            "workspace name {} is taken by {other}",
            repr(name)
        )));
    }
    Ok(())
}

/// Refused when `key` is new and its memory bank is another workspace's: `/a-b/c` and `/a/b-c` name one bank, and
/// one workspace's sessions would recall the other's memory.
fn check_bank(db: &Db, key: &str) -> Result<(), Error> {
    let keys = db
        .conn()
        .prepare("SELECT key FROM workspaces")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if keys.iter().any(|k| k == key) {
        return Ok(());
    }
    let bank = bank_id(key);
    match keys.iter().find(|k| bank_id(k) == bank) {
        Some(other) => Err(Error::refused(format!(
            "workspace {key} would share the memory bank {bank} of {other}"
        ))),
        None => Ok(()),
    }
}

/// Record a workspace and its main session `main` (idempotent). Omitted fields keep their stored value; a stopped
/// workspace is live again. On a recorded workspace whose main session has another name, the main row is renamed in
/// place (`store::sessions::write_main`). Returns the merge trains the rename ended, each with the slots it carried:
/// the caller tells the orchestrator.
pub fn init_workspace(
    db: &Db,
    key: &str,
    main: &str,
    now: f64,
    fields: &WorkspaceFields<'_>,
) -> Result<Vec<(Train, Vec<Slot>)>, Error> {
    let model = fields
        .model
        .filter(|model| !js_trim(model).is_empty())
        .map(|model| RoleCatalog::default().legacy_setting(model));
    init_workspace_with_model(db, key, main, now, fields, model.as_ref())
}

pub(crate) fn init_workspace_with_model(
    db: &Db,
    key: &str,
    main: &str,
    now: f64,
    fields: &WorkspaceFields<'_>,
    model: Option<&RoleModel>,
) -> Result<Vec<(Train, Vec<Slot>)>, Error> {
    check_name(db, key, fields.name)?;
    check_bank(db, key)?;
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO workspaces (key, cwd, name, created_ts, updated_ts)
               VALUES (?,?,?,?,?)
             ON CONFLICT(key) DO UPDATE SET
               cwd=COALESCE(excluded.cwd, cwd), name=COALESCE(excluded.name, name),
               updated_ts=excluded.updated_ts, stopped_ts=NULL",
            rusqlite::params![key, fields.cwd, fields.name, now, now],
        )?;
        if let Some(model) = model {
            write_role_model(db, key, Profile::Lead, model, now)?;
        }
        write_main(db, key, main, fields.pane, fields.home, now)
    })
}

pub fn rename_workspace(db: &Db, key: &str, name: &str, now: f64) -> Result<Workspace, Error> {
    assert_workspace(db, key)?;
    check_name(db, key, Some(name))?;
    db.tx(|conn| {
        conn.execute(
            "UPDATE workspaces SET name=?, updated_ts=? WHERE key=?",
            rusqlite::params![name, now, key],
        )
    })?;
    read_workspace(db, key)
}

/// Whether `overlord stop` has stopped the workspace (`workspaces.stopped_ts`); `init_workspace` clears it.
pub fn is_stopped(db: &Db, key: &str) -> Result<bool, Error> {
    let stopped: Option<Option<f64>> = db
        .conn()
        .query_row(
            "SELECT stopped_ts FROM workspaces WHERE key=?",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(matches!(stopped, Some(Some(_))))
}

/// Admin listing: each workspace's key and name, never its rows.
pub fn list_workspaces(db: &Db) -> Result<Vec<WorkspaceListing>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT key, name FROM workspaces ORDER BY key")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(WorkspaceListing {
                key: r.get(0)?,
                name: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The workspace a host-wide cron runs in (the upgrade advisor, the notify collector) and whose main session gets its mail: the
/// environment variable `name` when set; else the host's oldest workspace; empty when the host has none, which names
/// no workspace: the cron is seeded nowhere until one exists.
pub fn host_workspace(db: &Db, env: &Env, name: &str) -> Result<String, Error> {
    if let Some(named) = env.get(name) {
        return Ok(named.to_owned());
    }
    Ok(key_where(
        db,
        "SELECT key FROM workspaces ORDER BY created_ts, key LIMIT 1",
        &[],
    )?
    .unwrap_or_default())
}

/// A workspace as `init`, `rename` and `table --json` print it: its row, with its main session's name, pane and home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct WorkspaceView {
    pub key: String,
    #[schema(required = true)]
    pub name: Option<String>,
    pub main: String,
    #[schema(required = true)]
    pub main_pane: Option<String>,
    #[schema(required = true)]
    pub model: Option<String>,
    #[schema(required = true)]
    pub home: Option<String>,
    #[schema(required = true)]
    pub cwd: Option<String>,
    #[schema(required = true)]
    pub created: Option<String>,
    #[schema(required = true)]
    pub updated: Option<String>,
}

/// `key` as [`WorkspaceView`] prints it.
pub fn workspace_json(db: &Db, key: &str) -> Result<WorkspaceView, Error> {
    let w = read_workspace(db, key)?;
    let main = main_session(db, key)?;
    Ok(WorkspaceView {
        key: w.key,
        name: w.name,
        main: main.name,
        main_pane: main.pane,
        model: w.model,
        home: main.home,
        cwd: w.cwd,
        created: w.created,
        updated: w.updated,
    })
}
