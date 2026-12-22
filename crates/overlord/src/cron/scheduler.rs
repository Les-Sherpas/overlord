//! The scheduler's stored fire times (`cron_schedule`), [`fire`] (a row's job queued, or the
//! reason it was not), [`CronScheduler`] (TS's `upsertJob`, `removeJob` and `tick`), and the change feed's
//! [`apply_change`], [`reconcile`] and [`apply_changes`]. The loops that call them are the daemon's (`daemon::loops`).
//!
//! Locks: the db guard is taken before the job state's, never the reverse, and [`apply_change`] and the others that
//! take a caller's `&Db` lock the state only. No guard is held across an await.

use overlord_core::json::slice_utf16;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use overlord_core::Clock;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Map, Value};

use super::row::{
    CronDbRow, SCHEDULE_INCARNATION, SCHEDULE_INCARNATION_PATH, all_rows,
    ensure_schedule_incarnation, find_row,
};
use super::trigger::{CronTrigger, trigger};
use super::user::SCHEDULE_ACTION;
use crate::jobs::queue::enqueue;
use crate::locks::lock;

/// How far behind its fire time a slot may be and still fire (TS `MISFIRE_GRACE`, 12 h).
pub const MISFIRE_GRACE: f64 = 43_200.0;
pub const RECONCILE_SECONDS: u64 = 300;
/// How often overlordd reads `cron_changes` for what a verb changed.
pub const CHANGES_POLL_SECONDS: u64 = 1;
/// `status` a fire writes is cut to this many UTF-16 units.
const STATUS_MAX: usize = 500;

pub fn job_id(key: &str, name: &str) -> String {
    format!("{key}#{name}")
}

/// What a firing may be given from outside: the clock the firing's `last_run_ts` reads.
#[derive(Clone, Debug)]
pub struct FireDeps {
    pub clock: Arc<dyn Clock>,
}

/// What a cron firing does: queue the row's job and say which job it queued. A row gone or disabled since is skipped,
/// not fired.
pub async fn fire(
    db: &Arc<Mutex<Db>>,
    key: &str,
    name: &str,
    deps: &FireDeps,
) -> Result<Option<String>, Error> {
    fire_row(db, key, name, deps, false).await
}

#[allow(clippy::unused_async)] // a firing stays async for its callers: the scheduler's tick and `cron run`
async fn fire_row(
    db: &Arc<Mutex<Db>>,
    key: &str,
    name: &str,
    deps: &FireDeps,
    only_if_idle: bool,
) -> Result<Option<String>, Error> {
    let db = lock(db);
    // Consumers on other connections must never see a job before its cron row names it.
    let (job, status, now) = db.tx(|conn| -> Result<_, Error> {
        let now = deps.clock.now();
        let row = match find_row(&db, key, name)? {
            Some(row) if row.enabled => row,
            other => {
                let why = if other.is_some() { "disabled" } else { "gone" };
                return Ok((None, format!("skipped: {why}"), now));
            }
        };
        let incarnation = (row.action == SCHEDULE_ACTION)
            .then(|| ensure_schedule_incarnation(&db, &row))
            .transpose()?;
        if only_if_idle && let Some(id) = in_flight(&db, &row, incarnation)? {
            return Ok((None, format!("skipped: job {id} still queued"), now));
        }
        let (job, status) = match queue_row(&db, &row, incarnation, now) {
            Ok(id) => {
                let status = format!("queued {id}");
                (Some(id), status)
            }
            Err(e) => (None, format!("enqueue failed: {}", e.message())),
        };
        conn.execute(
            "UPDATE crons SET last_run_ts=?, last_status=?, last_result=NULL, last_result_ts=NULL
             WHERE workspace=? AND name=?",
            rusqlite::params![now, slice_utf16(&status, STATUS_MAX), key, name],
        )?;
        Ok((job, status, now))
    })?;
    tracing::info!(
        at = now,
        "cron: {key}#{name} {}",
        slice_utf16(&status, STATUS_MAX)
    );
    Ok(job)
}

/// A job this row queued that no consumer finished yet: queued, running, or waiting out a retry.
/// A previous user schedule of that name does not delay a newly created one.
fn in_flight(db: &Db, row: &CronDbRow, incarnation: Option<i64>) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT id FROM jobs
              WHERE json_extract(payload, '$.cron') = ?1 AND json_extract(payload, '$.key') = ?2
                AND (?3 IS NULL OR (type=?4 AND json_extract(payload, ?5)=?3))
              ORDER BY id LIMIT 1",
            rusqlite::params![
                row.name,
                row.workspace,
                incarnation,
                SCHEDULE_ACTION,
                SCHEDULE_INCARNATION_PATH
            ],
            |r| r.get(0),
        )
        .optional()?)
}

/// A firing the scheduler made (its tick, or an event through [`CronScheduler::fire_now`]): [`fire`], unless the
/// row's last job is still in the queue. Two jobs of one row never run at once: overlordd runs several consumers, and
/// a pass that tells first and records after (the supervisor's pushes) would tell twice.
async fn fire_scheduled(
    db: &Arc<Mutex<Db>>,
    key: &str,
    name: &str,
    deps: &FireDeps,
) -> Result<Option<String>, Error> {
    fire_row(db, key, name, deps, true).await
}

/// Queue a snapshot of the row's args and, for a user schedule, the incarnation that owns them.
fn queue_row(
    db: &Db,
    row: &CronDbRow,
    incarnation: Option<i64>,
    now: f64,
) -> Result<String, Error> {
    let mut payload: Map<String, Value> = serde_json::from_str(&row.args)?;
    if let Some(id) = incarnation {
        payload.insert(SCHEDULE_INCARNATION.to_owned(), Value::from(id));
    }
    payload.insert("cron".to_owned(), Value::from(row.name.as_str()));
    payload.insert("key".to_owned(), Value::from(row.workspace.as_str()));
    enqueue(db, &row.action, &payload, now)
}

#[derive(Debug)]
struct Scheduled {
    key: String,
    name: String,
    schedule: String,
    trigger: CronTrigger,
    next_run: f64,
    running: bool,
}

#[derive(Debug, Default)]
struct Jobs {
    by_id: BTreeMap<String, Scheduled>,
}

/// The scheduler: the jobs in memory and their stored fire times. Clones share both.
#[derive(Clone, Debug)]
pub struct CronScheduler {
    db: Arc<Mutex<Db>>,
    state: Arc<Mutex<Jobs>>,
    fire_deps: FireDeps,
}

fn store(db: &Db, key: &str, name: &str, schedule: &str, next_run: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO cron_schedule (workspace, name, schedule, next_run) VALUES (?, ?, ?, ?)
         ON CONFLICT (workspace, name) DO UPDATE SET schedule=excluded.schedule, next_run=excluded.next_run",
        rusqlite::params![key, name, schedule, next_run.is_finite().then_some(next_run)],
    )?;
    Ok(())
}

/// TS `upsertJob` on an open db and the job map: keeps the stored fire time for an unchanged schedule, and never
/// moves a job's fire time back.
fn upsert_in(
    db: &Db,
    jobs: &mut Jobs,
    key: &str,
    name: &str,
    schedule: &str,
    now: f64,
) -> Result<(), Error> {
    let id = job_id(key, name);
    let trig = trigger(schedule)?;
    let stored: Option<(String, Option<f64>)> = db
        .conn()
        .query_row(
            "SELECT schedule, next_run FROM cron_schedule WHERE workspace=? AND name=?",
            [key, name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // A schedule with no fire inside the matcher's window gets no fire time at all.
    let mut next_run = match stored {
        Some((stored_schedule, next)) if stored_schedule == schedule => {
            next.unwrap_or(f64::INFINITY)
        }
        _ => trig.next_epoch(now, None).unwrap_or(f64::INFINITY),
    };
    match jobs.by_id.get_mut(&id) {
        Some(held) => {
            if held.schedule == schedule {
                next_run = next_run.max(held.next_run);
            }
            schedule.clone_into(&mut held.schedule);
            held.trigger = trig;
            held.next_run = next_run;
        }
        None => {
            jobs.by_id.insert(
                id.clone(),
                Scheduled {
                    key: key.to_owned(),
                    name: name.to_owned(),
                    schedule: schedule.to_owned(),
                    trigger: trig,
                    next_run,
                    running: false,
                },
            );
        }
    }
    store(db, key, name, schedule, next_run)
}

/// Drop a cron's job, its stored fire time and its id in the map. The id is the in-memory
/// [`job_id`]; the stored row is keyed by the cron's own `(workspace, name)`.
fn remove_in(db: &Db, jobs: &mut Jobs, key: &str, name: &str) -> Result<(), Error> {
    jobs.by_id.remove(&job_id(key, name));
    db.conn().execute(
        "DELETE FROM cron_schedule WHERE workspace=? AND name=?",
        [key, name],
    )?;
    Ok(())
}

/// Make one job match its row: upserted when enabled, removed otherwise.
fn upsert_row(db: &Db, jobs: &mut Jobs, row: &CronDbRow, now: f64) -> Result<(), Error> {
    if row.enabled {
        upsert_in(db, jobs, &row.workspace, &row.name, &row.schedule, now)
    } else {
        remove_in(db, jobs, &row.workspace, &row.name)
    }
}

impl CronScheduler {
    pub fn new(db: Arc<Mutex<Db>>, fire: FireDeps) -> Self {
        CronScheduler {
            db,
            state: Arc::new(Mutex::new(Jobs::default())),
            fire_deps: fire,
        }
    }

    /// The ids of the jobs in memory, sorted.
    #[cfg(test)]
    pub fn job_ids(&self) -> Vec<String> {
        lock(&self.state).by_id.keys().cloned().collect()
    }

    /// One pass over the jobs (TS `tick`): the due ones advance their fire time, then fire one after another, and
    /// clear their `running` flag after the pass. A job whose slot is past [`MISFIRE_GRACE`] advances without firing.
    pub async fn tick(&self, now: f64) {
        let due = self.take_due(now);
        for (id, key, name) in &due {
            // The row's `last_status` carries an enqueue failure; any other failure is only this log line.
            if let Err(e) = fire_scheduled(&self.db, key, name, &self.fire_deps).await {
                tracing::warn!("cron: {id} firing failed: {}", e.message());
            }
        }
        let mut jobs = lock(&self.state);
        for (id, _, _) in &due {
            if let Some(job) = jobs.by_id.get_mut(id) {
                job.running = false;
            }
        }
    }

    /// Fire every live workspace's row named `name` now, as an event made it due (`daemon::loops::EventsLoop`),
    /// instead of waiting for the row's next slot. The row's next fire time is left alone: a firing at age zero cannot
    /// do the age-based work (a nudge, a recheck) its slot would, so the slot still fires; a job still in the queue
    /// then is skipped by the slot ([`fire_scheduled`]), so the two never run at once.
    ///
    /// A row that is disabled, gone, already firing, or whose last job is still queued is left to its own tick.
    /// Answers how many rows fired.
    pub async fn fire_now(&self, name: &str) -> usize {
        let due: Vec<(String, String)> = {
            let mut jobs = lock(&self.state);
            let ids: Vec<String> = jobs
                .by_id
                .iter()
                .filter(|(_, job)| job.name == name && !job.running)
                .map(|(id, _)| id.clone())
                .collect();
            let mut due = Vec::new();
            for id in ids {
                let Some(job) = jobs.by_id.get_mut(&id) else {
                    continue;
                };
                job.running = true;
                due.push((id, job.key.clone()));
            }
            due
        };
        let mut fired = 0;
        for (id, key) in &due {
            match fire_scheduled(&self.db, key, name, &self.fire_deps).await {
                Ok(Some(_)) => fired += 1,
                Ok(None) => {}
                Err(e) => tracing::warn!("cron: {id} event firing failed: {}", e.message()),
            }
        }
        let mut jobs = lock(&self.state);
        for (id, _) in &due {
            if let Some(job) = jobs.by_id.get_mut(id) {
                job.running = false;
            }
        }
        fired
    }

    /// The jobs due at `now`, each advanced and marked running; `(id, key, name)`.
    fn take_due(&self, now: f64) -> Vec<(String, String, String)> {
        let db = lock(&self.db);
        let mut jobs = lock(&self.state);
        let mut due = Vec::new();
        for (id, job) in &mut jobs.by_id {
            if job.running || now < job.next_run {
                continue;
            }
            let lateness = now - job.next_run;
            job.next_run = job
                .trigger
                .next_epoch(now, Some(job.next_run))
                .unwrap_or(f64::INFINITY);
            if let Err(e) = store(&db, &job.key, &job.name, &job.schedule, job.next_run) {
                // The slot fires all the same: memory holds the next one, and the next upsert or tick stores it.
                tracing::info!("cron: {id} fire time not stored: {}", e.message());
            }
            if lateness <= MISFIRE_GRACE {
                job.running = true;
                due.push((id.clone(), job.key.clone(), job.name.clone()));
            }
        }
        due
    }
}

/// Make one job match its row, whatever the change was (overlordd's listener): the cron's own
/// `(workspace, name)`, never a concatenated id.
pub fn apply_change(
    db: &Db,
    s: &CronScheduler,
    key: &str,
    name: &str,
    now: f64,
) -> Result<(), Error> {
    let row = find_row(db, key, name)?;
    let mut jobs = lock(&s.state);
    match row {
        Some(row) => upsert_row(db, &mut jobs, &row, now),
        None => remove_in(db, &mut jobs, key, name),
    }
}

/// Make the job store match the `crons` table: upsert every enabled row, drop every job and fire time without one.
/// The job ids in memory afterwards, sorted.
pub fn reconcile(db: &Db, s: &CronScheduler, now: f64) -> Result<Vec<String>, Error> {
    let enabled: BTreeMap<String, CronDbRow> = all_rows(db)?
        .into_iter()
        .filter(|r| r.enabled)
        .map(|r| (job_id(&r.workspace, &r.name), r))
        .collect();
    let mut jobs = lock(&s.state);
    let orphans: Vec<(String, String)> = jobs
        .by_id
        .iter()
        .filter(|(id, _)| !enabled.contains_key(*id))
        .map(|(_, job)| (job.key.clone(), job.name.clone()))
        .collect();
    for (key, name) in &orphans {
        remove_in(db, &mut jobs, key, name)?;
    }
    let mut stmt = db
        .conn()
        .prepare("SELECT workspace, name FROM cron_schedule")?;
    let stored = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for (key, name) in &stored {
        if !enabled.contains_key(&job_id(key, name)) {
            db.conn().execute(
                "DELETE FROM cron_schedule WHERE workspace=? AND name=?",
                [key, name],
            )?;
        }
    }
    for row in enabled.values() {
        upsert_row(db, &mut jobs, row, now)?;
    }
    Ok(jobs.by_id.keys().cloned().collect())
}

/// One read of the change feed: apply every change a verb appended, then drop them. Applying is idempotent. Answers
/// how many changes there were.
pub fn apply_changes(db: &Db, s: &CronScheduler, now: f64) -> Result<usize, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT id, workspace, name FROM cron_changes ORDER BY id")?;
    let changes = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for (_, key, name) in &changes {
        apply_change(db, s, key, name, now)?;
    }
    if let Some((last, _, _)) = changes.last() {
        db.conn()
            .execute("DELETE FROM cron_changes WHERE id <= ?", [last])?;
    }
    Ok(changes.len())
}
