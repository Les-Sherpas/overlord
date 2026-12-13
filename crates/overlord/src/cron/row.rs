//! The `crons` table's row, its output shape and its lookups.

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// The columns [`CronDbRow`] reads (`last_result` and `last_result_ts` belong to [`super::run`]).
pub(crate) const COLUMNS: &str = "workspace, name, schedule, action, args, enabled, created_ts, updated_ts, last_run_ts, last_status";

/// One `crons` row.
#[derive(Debug, Clone, PartialEq)]
pub struct CronDbRow {
    pub workspace: String,
    pub name: String,
    pub schedule: String,
    pub action: String,
    /// The JSON object text.
    pub args: String,
    pub enabled: bool,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub last_run_ts: Option<f64>,
    pub last_status: Option<String>,
}

impl CronDbRow {
    pub(crate) fn from_sql(r: &rusqlite::Row<'_>) -> rusqlite::Result<CronDbRow> {
        Ok(CronDbRow {
            workspace: r.get(0)?,
            name: r.get(1)?,
            schedule: r.get(2)?,
            action: r.get(3)?,
            args: r.get(4)?,
            enabled: r.get::<_, i64>(5)? != 0,
            created_ts: r.get(6)?,
            updated_ts: r.get(7)?,
            last_run_ts: r.get(8)?,
            last_status: r.get(9)?,
        })
    }
}

/// A schedule as the panel and `cron list` print it: its stored row and its next run. Vigie's schedules (`GET
/// /v1/schedules`) have this same shape, in the same order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRow {
    pub name: String,
    pub schedule: String,
    pub action: String,
    /// The action's arguments, as the row stores them. Each action's handler reads its own shape (`{source}` for
    /// `scout.scan`, `{}` for most), so the row carries it as JSON.
    pub args: Value,
    pub enabled: bool,
    #[serde(default)]
    #[schema(required = true)]
    pub created: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub updated: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub last_run: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub last_status: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub next_run: Option<String>,
}

/// The row as [`ScheduleRow`], with its `next_run`.
pub fn schedule_row(r: &CronDbRow, next_run: Option<String>) -> Result<ScheduleRow, Error> {
    Ok(ScheduleRow {
        name: r.name.clone(),
        schedule: r.schedule.clone(),
        action: r.action.clone(),
        args: serde_json::from_str(&r.args)?,
        enabled: r.enabled,
        created: iso(Some(r.created_ts)),
        updated: iso(Some(r.updated_ts)),
        last_run: iso(r.last_run_ts),
        last_status: r.last_status.clone(),
        next_run,
    })
}

/// `formatRow`: keys `name, schedule, action, args (parsed), enabled, created, updated, last_run, last_status`.
pub fn format_row(r: &CronDbRow) -> Result<Map<String, Value>, Error> {
    let iso_of = |ts: Option<f64>| iso(ts).map_or(Value::Null, Value::from);
    let mut out = Map::new();
    out.insert("name".into(), Value::from(r.name.as_str()));
    out.insert("schedule".into(), Value::from(r.schedule.as_str()));
    out.insert("action".into(), Value::from(r.action.as_str()));
    out.insert("args".into(), serde_json::from_str(&r.args)?);
    out.insert("enabled".into(), Value::Bool(r.enabled));
    out.insert("created".into(), iso_of(Some(r.created_ts)));
    out.insert("updated".into(), iso_of(Some(r.updated_ts)));
    out.insert("last_run".into(), iso_of(r.last_run_ts));
    out.insert(
        "last_status".into(),
        r.last_status.as_deref().map_or(Value::Null, Value::from),
    );
    Ok(out)
}

/// The workspace's row `name`; `None` when it has none.
pub fn find_row(db: &Db, key: &str, name: &str) -> Result<Option<CronDbRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM crons WHERE workspace=? AND name=?"),
            [key, name],
            CronDbRow::from_sql,
        )
        .optional()?)
}

/// The host's row `name`, wherever it stands; `None` when no workspace holds one. `ensure_host_cron` seeds one per host
/// and answers `present` for a row of that name in any workspace, so a second left by an older setup is not an error: an
/// enabled one is read first, the alphabetically first among equals, so a stray disabled row never hides a live one.
pub fn find_host_row(db: &Db, name: &str) -> Result<Option<CronDbRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM crons WHERE name=? ORDER BY enabled DESC, workspace LIMIT 1"
            ),
            [name],
            CronDbRow::from_sql,
        )
        .optional()?)
}

/// The workspace's row `name`, refused when it has none.
pub fn get_row(db: &Db, key: &str, name: &str) -> Result<CronDbRow, Error> {
    find_row(db, key, name)?
        .ok_or_else(|| Error::refused(format!("no cron {} in workspace {}", repr(name), repr(key))))
}

/// Refused unless the cron exists: [`get_row`]'s guard, for a caller that needs no row.
pub fn assert_cron(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    get_row(db, key, name).map(|_| ())
}

/// Every row of the workspace, by name.
pub(crate) fn rows_of(db: &Db, key: &str) -> Result<Vec<CronDbRow>, Error> {
    query(
        db,
        &format!("SELECT {COLUMNS} FROM crons WHERE workspace=? ORDER BY name"),
        &[&key],
    )
}

/// Every row of every workspace.
pub(crate) fn all_rows(db: &Db) -> Result<Vec<CronDbRow>, Error> {
    query(db, &format!("SELECT {COLUMNS} FROM crons"), &[])
}

fn query(db: &Db, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Vec<CronDbRow>, Error> {
    let mut stmt = db.conn().prepare(sql)?;
    let rows = stmt
        .query_map(params, CronDbRow::from_sql)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
