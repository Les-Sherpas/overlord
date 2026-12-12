//! Seeding default cron rows: one row per live workspace ([`ensure_cron_rows`],
//! [`ensure_live_cron`]) or one row per host ([`ensure_host_cron`]). A row of that name that already stands is left as
//! it is, edited or disabled.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Map, Value};

use super::index::{CronRowInput, add};
use super::row::find_row;

/// The row `cron add` writes: what to run, when, under which name.
#[derive(Debug, Clone, PartialEq)]
pub struct CronSeed {
    pub name: String,
    pub schedule: String,
    pub action: String,
    pub args: Map<String, Value>,
}

impl CronSeed {
    fn add(&self, db: &Db, workspace: &str, now: f64) -> Result<(), Error> {
        add(
            db,
            workspace,
            &CronRowInput {
                name: &self.name,
                schedule: &self.schedule,
                action: &self.action,
                args: &Value::Object(self.args.clone()),
            },
            now,
        )
        .map(|_| ())
    }
}

/// Seed one row per workspace, once: `present` where a row of that name already stands, `added` where [`add`] ran.
pub fn ensure_cron_rows(
    db: &Db,
    workspaces: &[String],
    row: &CronSeed,
    now: f64,
) -> Result<BTreeMap<String, &'static str>, Error> {
    let mut out = BTreeMap::new();
    for workspace in workspaces {
        let state = if find_row(db, workspace, &row.name)?.is_some() {
            "present"
        } else {
            row.add(db, workspace, now)?;
            "added"
        };
        out.insert(workspace.clone(), state);
    }
    Ok(out)
}

/// [`ensure_cron_rows`] over every live workspace (`stopped_ts` unset: `overlord stop` sets it), so a workspace created
/// since the last pass gets its row too.
pub fn ensure_live_cron(
    db: &Db,
    row: &CronSeed,
    now: f64,
) -> Result<BTreeMap<String, &'static str>, Error> {
    let workspaces = live_workspaces(db)?;
    ensure_cron_rows(db, &workspaces, row, now)
}

fn live_workspaces(db: &Db) -> Result<Vec<String>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT key FROM workspaces WHERE stopped_ts IS NULL ORDER BY key")?;
    let keys = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(keys)
}

/// Add a host-wide row to `workspace` once per host: a row of that name in any workspace is left as it is, so a
/// workspace created later never gets a second one. Answers `present`, `added`, or `not added: no workspace <w> in
/// the db`.
pub fn ensure_host_cron(
    db: &Db,
    workspace: &str,
    row: &CronSeed,
    now: f64,
) -> Result<String, Error> {
    let named: Option<i64> = db
        .conn()
        .query_row("SELECT 1 FROM crons WHERE name=?", [&row.name], |r| {
            r.get(0)
        })
        .optional()?;
    if named.is_some() {
        return Ok("present".to_owned());
    }
    let known: Option<i64> = db
        .conn()
        .query_row("SELECT 1 FROM workspaces WHERE key=?", [workspace], |r| {
            r.get(0)
        })
        .optional()?;
    if known.is_none() {
        return Ok(format!("not added: no workspace {workspace} in the db"));
    }
    row.add(db, workspace, now)?;
    Ok("added".to_owned())
}
