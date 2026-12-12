//! The `crons` table's verbs ([`add`], [`set_enabled`], [`rm`], [`next_runs`], [`listing`],
//! [`run_now`]); `overlord cron` is `cli/cron.rs`.
//!
//! Every write ends in a `cron_changes` row, which overlordd's listener applies within
//! [`CHANGES_POLL_SECONDS`](super::scheduler::CHANGES_POLL_SECONDS), whichever process the verb ran in.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::compare::compare_strings;
use overlord_core::json::{repr, stringify};
use overlord_db::Db;
use serde_json::{Map, Value};

use super::row::{ScheduleRow, assert_cron, format_row, get_row, rows_of, schedule_row};
use super::scheduler::{FireDeps, fire, job_id};
use super::trigger::{format_paris_iso, trigger};
use crate::jobs::actions::JOB_ACTIONS;
use crate::store::workspaces::assert_workspace;
use crate::swarm::CronPause;

/// What `cron.add` writes: one row's name, schedule, action and args.
#[derive(Debug, Clone, Copy)]
pub struct CronRowInput<'a> {
    pub name: &'a str,
    pub schedule: &'a str,
    pub action: &'a str,
    pub args: &'a Value,
}

/// The declared actions, sorted, as the refusals list them.
pub(crate) fn known_actions() -> String {
    let mut known = JOB_ACTIONS.to_vec();
    known.sort_by(|a, b| compare_strings(a, b));
    known.join(", ")
}

/// Tell the scheduler a row changed: appended to `cron_changes`.
fn publish_change(db: &Db, key: &str, name: &str) -> Result<&'static str, Error> {
    db.conn().execute(
        "INSERT INTO cron_changes (job_id) VALUES (?)",
        [job_id(key, name)],
    )?;
    Ok("published")
}

/// The row as `format_row` prints it, with how the scheduler took the change.
fn with_scheduler(
    db: &Db,
    key: &str,
    name: &str,
    scheduler: &'static str,
) -> Result<Map<String, Value>, Error> {
    let mut out = format_row(&get_row(db, key, name)?)?;
    out.insert("scheduler".into(), Value::from(scheduler));
    Ok(out)
}

/// Create or replace a row, then publish its change. Refused in this order: unknown workspace, a name holding `#`
/// (it would split its job id `<key>#<name>` at the wrong place), bad schedule, unknown action, args that are not a
/// JSON object.
pub fn add(
    db: &Db,
    key: &str,
    row: &CronRowInput<'_>,
    now: f64,
) -> Result<Map<String, Value>, Error> {
    assert_workspace(db, key)?;
    if row.name.contains('#') {
        return Err(Error::refused(format!(
            "cron name {} must not contain '#'",
            repr(row.name)
        )));
    }
    trigger(row.schedule)?;
    if !JOB_ACTIONS.contains(&row.action) {
        return Err(Error::refused(format!(
            "unknown action {}: one of {}",
            repr(row.action),
            known_actions()
        )));
    }
    if !row.args.is_object() {
        return Err(Error::refused("args must be a JSON object"));
    }
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts)
             VALUES (?,?,?,?,?,1,?,?)
             ON CONFLICT(workspace, name) DO UPDATE SET schedule=excluded.schedule, action=excluded.action,
               args=excluded.args, enabled=1, updated_ts=excluded.updated_ts",
            rusqlite::params![
                key,
                row.name,
                row.schedule,
                row.action,
                stringify(row.args),
                now,
                now
            ],
        )
        .map(|_| ())
    })?;
    with_scheduler(db, key, row.name, publish_change(db, key, row.name)?)
}

/// Enable or disable a row, then publish its change.
pub fn set_enabled(
    db: &Db,
    key: &str,
    name: &str,
    enabled: bool,
    now: f64,
) -> Result<Map<String, Value>, Error> {
    assert_cron(db, key, name)?;
    db.tx(|conn| {
        conn.execute(
            "UPDATE crons SET enabled=?, updated_ts=? WHERE workspace=? AND name=?",
            rusqlite::params![i64::from(enabled), now, key, name],
        )
        .map(|_| ())
    })?;
    with_scheduler(db, key, name, publish_change(db, key, name)?)
}

/// Delete a row, then publish its change: `{removed, scheduler}`.
pub fn rm(db: &Db, key: &str, name: &str) -> Result<Value, Error> {
    assert_cron(db, key, name)?;
    db.tx(|conn| {
        conn.execute(
            "DELETE FROM crons WHERE workspace=? AND name=?",
            [key, name],
        )
        .map(|_| ())
    })?;
    let mut out = Map::new();
    out.insert("removed".into(), Value::from(name));
    out.insert(
        "scheduler".into(),
        Value::from(publish_change(db, key, name)?),
    );
    Ok(Value::Object(out))
}

/// `{name: ISO next run}` from the scheduler's stored fire times; a schedule that names no fire has none.
pub fn next_runs(db: &Db, key: &str) -> Result<BTreeMap<String, String>, Error> {
    let prefix = format!("{key}#");
    let mut stmt = db
        .conn()
        .prepare("SELECT job_id, next_run FROM cron_schedule WHERE next_run IS NOT NULL")?;
    let stored = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(stored
        .into_iter()
        .filter_map(|(id, next)| {
            id.strip_prefix(&prefix)
                .map(|name| (name.to_owned(), format_paris_iso(next)))
        })
        .collect())
}

/// The workspace's rows by name, each with its `next_run` (`null` for none).
pub fn listing(db: &Db, key: &str) -> Result<Vec<ScheduleRow>, Error> {
    let next = next_runs(db, key)?;
    rows_of(db, key)?
        .into_iter()
        .map(|r| {
            let next_run = next.get(&r.name).cloned();
            schedule_row(&r, next_run)
        })
        .collect()
}

fn lock(db: &Mutex<Db>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `cron run`: fire one row now through the scheduler's own path, refusing what `fire` would only log. The row and
/// the `job` it queued.
pub async fn run_now(
    db: &Arc<Mutex<Db>>,
    key: &str,
    name: &str,
    deps: &FireDeps,
) -> Result<Map<String, Value>, Error> {
    let row = get_row(&lock(db), key, name)?;
    if !JOB_ACTIONS.contains(&row.action.as_str()) {
        return Err(Error::refused(format!(
            "schedule {}: action {} has no handler: one of {}",
            repr(name),
            repr(&row.action),
            known_actions()
        )));
    }
    if !row.enabled {
        return Err(Error::refused(format!(
            "schedule {} is disabled: overlord cron enable --name {name}",
            repr(name)
        )));
    }
    let Some(job) = fire(db, key, name, deps).await? else {
        let last = get_row(&lock(db), key, name)?.last_status;
        return Err(Error::refused(format!(
            "schedule {} fired nothing{}",
            repr(name),
            last.filter(|l| !l.is_empty())
                .map_or_else(String::new, |l| format!(": {l}"))
        )));
    };
    let mut out = format_row(&get_row(&lock(db), key, name)?)?;
    out.insert("job".into(), Value::from(job));
    Ok(out)
}

/// `pauseCron` in production: the row off through [`set_enabled`], answering the
/// scheduler's word (`published`).
#[derive(Debug)]
pub struct SetEnabled;

impl CronPause for SetEnabled {
    fn pause(&self, db: &Db, key: &str, name: &str, now: f64) -> Result<String, Error> {
        let row = set_enabled(db, key, name, false, now)?;
        Ok(row
            .get("scheduler")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned())
    }
}
