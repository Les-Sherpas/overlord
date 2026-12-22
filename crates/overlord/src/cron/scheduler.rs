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
    fire_row(db, key, name, deps, Firing::Manual).await
}

enum Firing<'a> {
    Manual,
    Event,
    Timer(&'a Timer),
}

fn eligible_row(row: Option<CronDbRow>, timer: Option<&Timer>) -> Result<CronDbRow, &'static str> {
    match row {
        None => Err("gone"),
        Some(row) if !row.enabled => Err("disabled"),
        Some(row) if timer.is_some_and(|timer| !timer.matches(&row)) => Err("timer changed"),
        Some(row) => Ok(row),
    }
}

#[allow(clippy::unused_async)] // a firing stays async for its callers: the scheduler's tick and `cron run`
async fn fire_row(
    db: &Arc<Mutex<Db>>,
    key: &str,
    name: &str,
    deps: &FireDeps,
    firing: Firing<'_>,
) -> Result<Option<String>, Error> {
    let db = lock(db);
    // Consumers on other connections must never see a job before its cron row names it.
    let (job, status, now) = db.tx(|conn| -> Result<_, Error> {
        let now = deps.clock.now();
        let timer = match firing {
            Firing::Timer(timer) => Some(timer),
            Firing::Manual | Firing::Event => None,
        };
        let row = match eligible_row(find_row(&db, key, name)?, timer) {
            Ok(row) => row,
            Err(why) => return Ok((None, format!("skipped: {why}"), now)),
        };
        let incarnation = (row.action == SCHEDULE_ACTION)
            .then(|| ensure_schedule_incarnation(&db, &row))
            .transpose()?;
        if !matches!(firing, Firing::Manual)
            && let Some(id) = in_flight(&db, &row, incarnation)?
        {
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

/// A timer's registration: a due slot belongs to this expression and user schedule incarnation.
#[derive(Debug)]
struct Timer {
    key: String,
    name: String,
    schedule: String,
    incarnation: Option<i64>,
}

impl Timer {
    fn matches(&self, row: &CronDbRow) -> bool {
        self.schedule == row.schedule && self.incarnation == row.schedule_incarnation
    }
}

#[derive(Debug)]
struct Scheduled {
    timer: Arc<Timer>,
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

enum Registration {
    Keep { next_run: f64 },
    Replace(Scheduled),
}

impl Registration {
    fn install(self, jobs: &mut Jobs, id: String) {
        match self {
            Self::Keep { next_run } => {
                if let Some(held) = jobs.by_id.get_mut(&id) {
                    held.next_run = next_run;
                }
            }
            Self::Replace(job) => {
                jobs.by_id.insert(id, job);
            }
        }
    }
}

/// Keep the stored fire time for an unchanged schedule, without carrying a predecessor's in-memory time into its
/// replacement. Read and persist under the caller's write transaction; install only when that transaction commits.
fn register(
    db: &Db,
    jobs: &Jobs,
    id: &str,
    mut row: CronDbRow,
    now: f64,
) -> Result<Registration, Error> {
    let (key, name, schedule) = (&row.workspace, &row.name, &row.schedule);
    let trig = trigger(schedule)?;
    // Enroll legacy rows before remembering any timer. An absent incarnation cannot distinguish two legacy
    // rows with the same name and timestamps, nor may a stale timer enroll whichever row now owns that name.
    if row.action == SCHEDULE_ACTION && row.schedule_incarnation.is_none() {
        row.schedule_incarnation = Some(ensure_schedule_incarnation(db, &row)?);
    }
    let stored: Option<(String, Option<f64>)> = db
        .conn()
        .query_row(
            "SELECT schedule, next_run FROM cron_schedule WHERE workspace=? AND name=?",
            [key, name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // A schedule with no fire inside the matcher's window gets no fire time at all.
    let next_run = match stored {
        Some((stored_schedule, next)) if &stored_schedule == schedule => {
            next.unwrap_or(f64::INFINITY)
        }
        _ => trig.next_epoch(now, None).unwrap_or(f64::INFINITY),
    };
    if let Some(held) = jobs.by_id.get(id)
        && held.timer.matches(&row)
    {
        let next_run = next_run.max(held.next_run);
        store(db, key, name, schedule, next_run)?;
        return Ok(Registration::Keep { next_run });
    }

    store(db, key, name, schedule, next_run)?;
    Ok(Registration::Replace(Scheduled {
        timer: Arc::new(Timer {
            key: row.workspace,
            name: row.name,
            schedule: row.schedule,
            incarnation: row.schedule_incarnation,
        }),
        trigger: trig,
        next_run,
        running: false,
    }))
}

fn remove_stored(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM cron_schedule WHERE workspace=? AND name=?",
        [key, name],
    )?;
    Ok(())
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
        for (id, timer) in &due {
            // The row's `last_status` carries an enqueue failure; any other failure is only this log line.
            if let Err(e) = fire_row(
                &self.db,
                &timer.key,
                &timer.name,
                &self.fire_deps,
                Firing::Timer(timer),
            )
            .await
            {
                tracing::warn!("cron: {id} firing failed: {}", e.message());
            }
        }
        self.clear_running(&due);
    }

    /// Fire every live workspace's row named `name` now, as an event made it due (`daemon::loops::EventsLoop`),
    /// instead of waiting for the row's next slot. The row's next fire time is left alone: a firing at age zero cannot
    /// do the age-based work (a nudge, a recheck) its slot would, so the slot still fires; a job still in the queue
    /// then is skipped by the slot, so the two never run at once.
    ///
    /// A row that is disabled, gone, already firing, or whose last job is still queued is left to its own tick.
    /// Answers how many rows fired.
    pub async fn fire_now(&self, name: &str) -> usize {
        let due = {
            let mut jobs = lock(&self.state);
            let mut due = Vec::new();
            for (id, job) in &mut jobs.by_id {
                if job.timer.name == name && !job.running {
                    job.running = true;
                    due.push((id.clone(), Arc::clone(&job.timer)));
                }
            }
            due
        };
        let mut fired = 0;
        for (id, timer) in &due {
            match fire_row(&self.db, &timer.key, name, &self.fire_deps, Firing::Event).await {
                Ok(Some(_)) => fired += 1,
                Ok(None) => {}
                Err(e) => tracing::warn!("cron: {id} event firing failed: {}", e.message()),
            }
        }
        self.clear_running(&due);
        fired
    }

    fn clear_running(&self, due: &[(String, Arc<Timer>)]) {
        let mut jobs = lock(&self.state);
        for (id, timer) in due {
            if let Some(job) = jobs.by_id.get_mut(id)
                && Arc::ptr_eq(&job.timer, timer)
            {
                job.running = false;
            }
        }
    }

    /// The current jobs due at `now`, each advanced and marked running.
    fn take_due(&self, now: f64) -> Vec<(String, Arc<Timer>)> {
        let db = lock(&self.db);
        let mut jobs = lock(&self.state);
        let mut due = Vec::new();
        for (id, job) in &mut jobs.by_id {
            if job.running || now < job.next_run {
                continue;
            }
            let fire = now - job.next_run <= MISFIRE_GRACE;
            let next_run = job
                .trigger
                .next_epoch(now, Some(job.next_run))
                .unwrap_or(f64::INFINITY);
            let timer = &job.timer;
            // Do not advance a successor's persisted cursor, even when the name, expression and slot coincide.
            let skipped = db.tx(|_| -> Result<_, Error> {
                match find_row(&db, &timer.key, &timer.name)? {
                    Some(row) if timer.matches(&row) => {}
                    Some(row) => {
                        return Ok(Some(if row.enabled {
                            "timer changed"
                        } else {
                            "disabled"
                        }));
                    }
                    None => return Ok(Some("gone")),
                }
                store(&db, &timer.key, &timer.name, &timer.schedule, next_run)?;
                Ok(None)
            });
            match skipped {
                Ok(None) => {}
                Ok(Some(why)) => {
                    if fire {
                        tracing::info!(
                            at = self.fire_deps.clock.now(),
                            "cron: {id} skipped: {why}"
                        );
                    }
                    continue;
                }
                Err(e) => {
                    // The slot can fire all the same: memory holds the next one, and the next upsert or tick stores it.
                    tracing::info!("cron: {id} fire time not stored: {}", e.message());
                }
            }
            job.next_run = next_run;
            if fire {
                job.running = true;
                due.push((id.clone(), Arc::clone(timer)));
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
    let mut jobs = lock(&s.state);
    let id = job_id(key, name);
    let registration = db.tx(|_| -> Result<_, Error> {
        match find_row(db, key, name)? {
            Some(row) if row.enabled => register(db, &jobs, &id, row, now).map(Some),
            _ => {
                remove_stored(db, key, name)?;
                Ok(None)
            }
        }
    })?;
    if let Some(registration) = registration {
        registration.install(&mut jobs, id);
    } else {
        jobs.by_id.remove(&id);
    }
    Ok(())
}

/// Make the job store match the `crons` table: upsert every enabled row, drop every job and fire time without one.
/// The job ids in memory afterwards, sorted.
pub fn reconcile(db: &Db, s: &CronScheduler, now: f64) -> Result<Vec<String>, Error> {
    let mut jobs = lock(&s.state);
    let registrations = db.tx(|conn| -> Result<_, Error> {
        let enabled: BTreeMap<String, CronDbRow> = all_rows(db)?
            .into_iter()
            .filter(|row| row.enabled)
            .map(|row| (job_id(&row.workspace, &row.name), row))
            .collect();
        let mut stmt = conn.prepare("SELECT workspace, name FROM cron_schedule")?;
        let stored = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (key, name) in stored {
            if !enabled.contains_key(&job_id(&key, &name)) {
                remove_stored(db, &key, &name)?;
            }
        }
        enabled
            .into_iter()
            .map(|(id, row)| {
                let registration = register(db, &jobs, &id, row, now)?;
                Ok((id, registration))
            })
            .collect::<Result<BTreeMap<_, _>, Error>>()
    })?;
    // In particular, do not expose an enrollment id from a rolled-back transaction: SQLite may reuse it.
    jobs.by_id.retain(|id, _| registrations.contains_key(id));
    for (id, registration) in registrations {
        registration.install(&mut jobs, id);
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
