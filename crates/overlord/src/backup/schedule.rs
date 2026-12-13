//! The daemon's backup part: `BACKUP_CRON`, `BACKUP_SCHEDULE`, `ensureBackupSchedule` and
//! [`backup_schedule_problem`]. overlordd's start adds the hourly `backup` row to `backup.workspace` once; an existing
//! row, edited or disabled, is left as it is — so the start cannot be the only reader: [`backup_schedule_problem`]
//! reads the schedule back and the alert pass tells the main session when it cannot run.

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::Map;

use crate::config::daemon::{backup_workspace, configured_backup_target};
use crate::cron::row::{CronDbRow, find_host_row};
use crate::cron::seed::{CronSeed, ensure_host_cron};
use crate::store::workspaces::workspace_keys;

pub const BACKUP_CRON: &str = "backup";
pub const BACKUP_SCHEDULE: &str = "7 * * * *";

/// `ensureBackupSchedule`: the row's `present`/`added`/`not added: …` answer.
pub fn ensure_backup_schedule(db: &Db, env: &Env, now: f64) -> Result<String, Error> {
    let row = CronSeed {
        name: BACKUP_CRON.to_owned(),
        schedule: BACKUP_SCHEDULE.to_owned(),
        action: "backup.run".to_owned(),
        args: Map::new(),
    };
    // Never a fallback workspace: a second host writing the same archive names to the same target would have the
    // pruning delete the other's backups.
    let Some(workspace) = backup_workspace(env)? else {
        return Ok("not added: backup.workspace is unset (overlord config set backup.workspace <workspace key>)".to_owned());
    };
    ensure_host_cron(db, &workspace, &row, now)
}

/// Why the hourly `backup` schedule fires nothing, once a `backup.target` is configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupScheduleCause {
    /// `backup.workspace` is unset: the start seeds no row, so an enabled one can only come from an earlier setup.
    WorkspaceUnset,
    /// `backup.workspace` names a workspace and no `backup` row stands: the next start seeds one.
    NoRow,
    /// The row stands, switched off.
    Off,
}

impl BackupScheduleCause {
    /// The episode's token: the alerts key one episode per cause, so a new cause is told again.
    pub const fn as_str(self) -> &'static str {
        match self {
            BackupScheduleCause::WorkspaceUnset => "workspace-unset",
            BackupScheduleCause::NoRow => "no-row",
            BackupScheduleCause::Off => "off",
        }
    }
}

/// A `backup` schedule that fires nothing: why, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupScheduleProblem {
    pub cause: BackupScheduleCause,
    /// The breakage and its fix, as the alert's `why` says them.
    pub why: String,
}

/// What to do about `cause`, as the alert's `why` says it. Each fix is the command that ends it, or the restart that
/// seeds the row back.
fn fix(cause: BackupScheduleCause, named: Option<&str>, row: Option<&str>) -> String {
    match cause {
        BackupScheduleCause::WorkspaceUnset => {
            "backup.workspace is unset, so overlordd seeds no hourly backup schedule: \
             overlord config set backup.workspace <workspace key>"
                .to_owned()
        }
        // The row is seeded at start for the workspace `backup.workspace` names, so the fix is both halves: a name the
        // db knows, then the restart that seeds it.
        BackupScheduleCause::NoRow => format!(
            "backup.workspace names {}, which holds no hourly backup schedule: restart overlordd to seed it \
             (the workspace must exist in the db)",
            named.unwrap_or("a workspace")
        ),
        BackupScheduleCause::Off => format!(
            "the hourly backup schedule is switched off: overlord cron enable --project {} --name {BACKUP_CRON}",
            row.unwrap_or("<workspace>")
        ),
    }
}

/// The workspace whose alerts carry a broken `backup` schedule: the one holding the row (it fires there), else the one
/// `backup.workspace` names and the db knows, else the first the db lists — with no row and no name there is nothing
/// to schedule at all, a host-wide fault told once.
fn schedule_owner(db: &Db, env: &Env, row: Option<&CronDbRow>) -> Result<Option<String>, Error> {
    if let Some(row) = row {
        return Ok(Some(row.workspace.clone()));
    }
    let keys = workspace_keys(db)?;
    match backup_workspace(env)? {
        Some(named) if keys.contains(&named) => Ok(Some(named)),
        _ => Ok(keys.into_iter().next()),
    }
}

/// What stops the hourly `backup` schedule for the workspace `key`, as the alert pass reads it: `None` while it can
/// fire, for a workspace the schedule is not about, and while no `backup.target` is configured — a host that backs
/// nothing up is its own choice, not a breakage. An unset `backup.workspace` is only a breakage without an enabled
/// row: with one, the hourly run still happens and only a restart would fail to re-seed it.
pub fn backup_schedule_problem(
    db: &Db,
    env: &Env,
    key: &str,
) -> Result<Option<BackupScheduleProblem>, Error> {
    if configured_backup_target(env)?.is_none() {
        return Ok(None);
    }
    let row = find_host_row(db, BACKUP_CRON)?;
    if row.as_ref().is_some_and(|row| row.enabled) {
        return Ok(None);
    }
    if schedule_owner(db, env, row.as_ref())?.as_deref() != Some(key) {
        return Ok(None);
    }
    let named = backup_workspace(env)?;
    let cause = match (&row, &named) {
        (Some(row), _) if !row.enabled => BackupScheduleCause::Off,
        (Some(_), _) => return Ok(None),
        (None, Some(_)) => BackupScheduleCause::NoRow,
        (None, None) => BackupScheduleCause::WorkspaceUnset,
    };
    let why = match &row {
        Some(row) => format!(
            "the hourly backup schedule is switched off: \
             overlord cron enable --project {} --name {BACKUP_CRON}",
            row.workspace
        ),
        None => "backup.workspace is unset, so overlordd seeds no hourly backup schedule: \
                 overlord config set backup.workspace <workspace key>"
            .to_owned(),
    };
    Ok(Some(BackupScheduleProblem { cause, why }))
}
