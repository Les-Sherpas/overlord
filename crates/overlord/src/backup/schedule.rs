//! The daemon's backup part: `BACKUP_CRON`, `BACKUP_SCHEDULE` and
//! `ensureBackupSchedule`. overlordd's start adds the hourly `backup` row to `backup.workspace` once; an existing
//! row, edited or disabled, is left as it is.

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::Map;

use crate::config::daemon::backup_workspace;
use crate::cron::seed::{CronSeed, ensure_host_cron};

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
