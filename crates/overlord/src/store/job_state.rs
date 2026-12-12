//! A scheduled job's state in one workspace: its `job_state` row (when its last run ended)
//! and the cron row that fires it.

use overlord_core::Error;
use overlord_core::jobs::{JobName, job_spec};
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Value, json};

/// When `job`'s last run in the workspace ended; `None` before its first.
pub fn last_end(db: &Db, key: &str, job: JobName) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT last_end_ts FROM job_state WHERE workspace=? AND job=?",
            [key, job.name()],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// Record the end of a run of `job` at `now`: the job writes its own row on its first run.
pub fn mark_end(db: &Db, key: &str, job: JobName, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO job_state (workspace, job, last_end_ts) VALUES (?, ?, ?)
         ON CONFLICT (workspace, job) DO UPDATE SET last_end_ts=excluded.last_end_ts",
        rusqlite::params![key, job.name(), now],
    )?;
    Ok(())
}

/// What a cron row did last, a skip included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fire {
    pub at: Option<String>,
    pub status: Option<String>,
}

impl Fire {
    /// `{at, status}`.
    pub fn json(&self) -> Value {
        json!({ "at": self.at, "status": self.status })
    }
}

/// What the workspace's cron row `name` did last; `None` when the workspace has no such row.
pub fn cron_fire(db: &Db, key: &str, name: &str) -> Result<Option<Fire>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT last_run_ts, last_status FROM crons WHERE workspace=? AND name=?",
            [key, name],
            |r| {
                Ok(Fire {
                    at: iso(r.get(0)?),
                    status: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// The command that gives a workspace `job`'s cron row: the one way a job is turned on by hand.
pub fn add_command(key: &str, job: JobName) -> String {
    let spec = job_spec(job);
    format!(
        "overlord cron add --project {key} --name {} --schedule '{}' --action {}",
        spec.cron, spec.schedule, spec.action
    )
}

/// [`cron_fire`] of `job`'s row, refused on a workspace that does not run it, naming the command that turns it on.
pub fn require_job_fire(db: &Db, key: &str, job: JobName) -> Result<Fire, Error> {
    let cron = job_spec(job).cron;
    cron_fire(db, key, cron)?.ok_or_else(|| {
        Error::refused(format!(
            "workspace {key} runs no {} job (no {cron} row): {}",
            job.name(),
            add_command(key, job)
        ))
    })
}
