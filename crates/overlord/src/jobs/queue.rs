//! The job queue, a table of the db: [`enqueue`], the consumer's pass ([`work_once`]),
//! [`stats`], [`dead`] and [`requeue`]. The daemon's consumer loop is `daemon::loops::Consumer`.
//!
//! A row is queued until a consumer claims it (`claimed_by`, `claimed_ts`, one more `deliveries`), and pending from
//! then until its handler returns: done deletes it; a failure records its error and leaves it claimed, so another pass
//! takes it again once it has been idle [`CLAIM_IDLE`], and one claimed past [`MAX_DELIVERIES`] goes to `jobs_dead`.
//! Idle counts from the claim's last sign of life: its consumer renews `claimed_ts` as it starts each row and every
//! quarter of the idle time while the handler runs, and skips a row another consumer took since, so a slow job never
//! runs twice at once and only a consumer that died lets its rows go. A consumer that died with its overlordd lets them
//! go at once: the next boot on its host releases them before its own consumers start ([`release_claims`]).
//! Every claim is one `UPDATE … RETURNING` statement: SQLite runs one writer at a time, so two consumers never get the
//! same row.
//! A job a cron row queued writes what it came to on that row (`last_result`) as it ends, done or failed.

use std::collections::BTreeMap;
use std::time::Duration;

use super::poll::{POLL_INTERVAL, poll_until};
use overlord_core::Error;
use overlord_core::errors::{ERROR_TEXT_MAX, one_of};
use overlord_core::json::{js_number_of, repr, slice_utf16, stringify};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use rusqlite::types::Value as SqlValue;
use serde_json::{Map, Value, json};

use super::actions::sorted_job_actions;
use super::{JobDeps, JobPayload, JobTables};
use crate::cron::row::{SCHEDULE_INCARNATION, ensure_schedule_incarnation, find_row};
use crate::cron::user::SCHEDULE_ACTION;
use crate::locks::lock;
use crate::telemetry::attributes::{
    JOB_DELIVERIES, JOB_ID, JOB_OUTCOME, JOB_TYPE, JOB_WAIT_S, WORKSPACE,
};
use crate::telemetry::otel::{
    AttrValue, Attrs, Span, SpanKind, fail_span, record_job_duration, set_attrs, with_span,
};

/// `CLAIM_IDLE_MS`: how long a claimed job stays its consumer's before another pass takes it again.
pub const CLAIM_IDLE: Duration = Duration::from_secs(600);
pub const MAX_DELIVERIES: i64 = 5;
/// Jobs per claim.
pub const BATCH: i64 = 10;
/// `BLOCK_MS`: how long a pass waits for a new job.
pub const BLOCK: Duration = Duration::from_secs(5);
/// The most dead letters kept.
pub const DEAD_MAXLEN: i64 = 10_000;
/// A running job's claim is renewed this many times per idle time, so a live consumer never looks idle.
const BEATS_PER_IDLE: u32 = 4;
/// The shortest wait between two renewals of a running job's claim.
const MIN_BEAT: Duration = Duration::from_secs(1);

/// One claimed row.
#[derive(Debug)]
struct JobRow {
    id: i64,
    kind: String,
    payload: String,
    enqueued: f64,
    deliveries: i64,
    error: Option<String>,
}

/// Add a job of a declared action; returns its id. Refused for any other type: it would only ever go dead.
pub fn enqueue(db: &Db, kind: &str, payload: &JobPayload, now: f64) -> Result<String, Error> {
    one_of(
        kind,
        &sorted_job_actions(),
        "unknown job type",
        Some(&repr(kind)),
    )?;
    db.conn().execute(
        "INSERT INTO jobs (type, payload, enqueued) VALUES (?, ?, ?)",
        rusqlite::params![kind, stringify(&Value::Object(payload.clone())), now],
    )?;
    Ok(db.conn().last_insert_rowid().to_string())
}

/// Complete a delivery only if this consumer still holds it.
fn delete_claim(
    conn: &rusqlite::Connection,
    job: &JobRow,
    consumer: &str,
) -> rusqlite::Result<bool> {
    conn.execute(
        "DELETE FROM jobs WHERE id=? AND claimed_by=? AND deliveries=?",
        rusqlite::params![job.id, consumer, job.deliveries],
    )
    .map(|rows| rows != 0)
}

/// Move a delivery still held by `consumer` to the dead letters, keeping the newest [`DEAD_MAXLEN`].
fn bury(db: &Db, job: &JobRow, consumer: &str, error: &str, now: f64) -> Result<bool, Error> {
    let buried = db.tx(|conn| {
        // Enrollment may have tagged a schedule job since claim copied its payload.
        let moved = conn.execute(
            "INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error)
             SELECT id, type, payload, enqueued, ?1, ?2 FROM jobs
             WHERE id=?3 AND claimed_by=?4 AND deliveries=?5",
            rusqlite::params![
                now,
                slice_utf16(error, ERROR_TEXT_MAX),
                job.id,
                consumer,
                job.deliveries
            ],
        )?;
        if moved == 0 {
            return Ok(false);
        }
        conn.execute("DELETE FROM jobs WHERE id=?", [job.id])?;
        conn.execute(
            "DELETE FROM jobs_dead WHERE id <= (SELECT MAX(id) FROM jobs_dead) - ?",
            [DEAD_MAXLEN],
        )?;
        Ok::<bool, Error>(true)
    })?;
    if buried {
        let kind = if job.kind.is_empty() {
            "None"
        } else {
            &job.kind
        };
        tracing::info!("jobs: {kind} {} dead: {}", job.id, slice_utf16(error, 200));
    }
    Ok(buried)
}

/// What one job's run came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    Dead,
}

impl Outcome {
    pub const fn name(self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Failed => "failed",
            Outcome::Dead => "dead",
        }
    }
}

/// The type word a failed job's stored error starts with: the error's kind, as the stored rows have always named it.
fn type_word(e: &Error) -> &'static str {
    match e {
        Error::Refused { .. } | Error::NeedsHuman { .. } => "Refused",
        Error::Skipped(_) => "Skipped",
        Error::NotFound(_) => "NotFound",
        Error::Unavailable(_) => "Unavailable",
        Error::Unanswered(_) => "Unanswered",
        Error::Internal(_) => "Error",
    }
}

/// The workspace a job's payload names (`key`); none for the host's own.
fn workspace_of(payload: &str) -> Option<String> {
    let text = if payload.is_empty() { "{}" } else { payload };
    match serde_json::from_str::<Value>(text).ok()?.get("key")? {
        Value::String(key) if !key.is_empty() => Some(key.clone()),
        _ => None,
    }
}

/// One job run in its span (named after its type), timed into `overlord.job.duration` by accepted outcome.
async fn run_job(
    deps: &JobDeps,
    tables: &JobTables,
    job: &JobRow,
    consumer: &str,
) -> Result<Option<Outcome>, Error> {
    let mut attrs: Attrs = vec![
        (JOB_DELIVERIES, AttrValue::Int(job.deliveries)),
        (JOB_ID, AttrValue::Str(job.id.to_string())),
        (JOB_TYPE, AttrValue::Str(job.kind.clone())),
        (
            JOB_WAIT_S,
            AttrValue::Float((deps.clock.now() - job.enqueued).max(0.0)),
        ),
    ];
    if let Some(workspace) = workspace_of(&job.payload) {
        attrs.push((WORKSPACE, AttrValue::Str(workspace)));
    }
    with_span(&job.kind, attrs, SpanKind::Internal, |span| async move {
        let start = deps.clock.monotonic();
        let Some(outcome) = run_handler(deps, tables, job, consumer, &span).await? else {
            return Ok(None);
        };
        set_attrs(
            &span,
            vec![(JOB_OUTCOME, AttrValue::Str(outcome.name().to_owned()))],
        );
        record_job_duration(
            deps.clock.monotonic().saturating_sub(start).as_secs_f64(),
            vec![
                (JOB_OUTCOME, AttrValue::Str(outcome.name().to_owned())),
                (JOB_TYPE, AttrValue::Str(job.kind.clone())),
            ],
        );
        Ok(Some(outcome))
    })
    .await
}

/// Renew the same delivery, not a later claim even if it uses the same consumer name.
fn renew(db: &Db, job: &JobRow, consumer: &str, now: f64) -> Result<bool, Error> {
    let renewed = db.conn().execute(
        "UPDATE jobs SET claimed_ts=? WHERE id=? AND claimed_by=? AND deliveries=?",
        rusqlite::params![now, job.id, consumer, job.deliveries],
    )?;
    Ok(renewed > 0)
}

/// [`run_job`] on a row `consumer` still holds, its claim renewed every `beat` while the handler runs; `None` when
/// the row is no longer its own.
async fn run_claimed(
    deps: &JobDeps,
    tables: &JobTables,
    job: &JobRow,
    consumer: &str,
    beat: Duration,
) -> Result<Option<Outcome>, Error> {
    if !renew(&lock(&deps.db), job, consumer, deps.clock.now())? {
        return Ok(None);
    }
    let run = run_job(deps, tables, job, consumer);
    tokio::pin!(run);
    loop {
        tokio::select! {
            outcome = &mut run => return outcome,
            () = deps.clock.sleep(beat) => {
                if !renew(&lock(&deps.db), job, consumer, deps.clock.now())? {
                    tracing::info!("jobs: {consumer} lost its claim on job {}", job.id);
                    return Ok(None);
                }
            }
        }
    }
}

/// `JSON.parse(payload || "{}")`: an object, or an error.
fn parse_payload(payload: &str) -> Result<JobPayload, Error> {
    let text = if payload.is_empty() { "{}" } else { payload };
    match serde_json::from_str::<Value>(text)? {
        Value::Object(map) => Ok(map),
        _ => Err(Error::internal("the job's payload is not a JSON object")),
    }
}

async fn run_handler(
    deps: &JobDeps,
    tables: &JobTables,
    job: &JobRow,
    consumer: &str,
    span: &Span,
) -> Result<Option<Outcome>, Error> {
    let msg_id = job.id.to_string();
    let Some(handler) = tables.get(&job.kind) else {
        let error = format!("no handler for type {}", repr(&job.kind));
        return Ok(
            bury(&lock(&deps.db), job, consumer, &error, deps.clock.now())?
                .then_some(Outcome::Dead),
        );
    };
    let mut payload = JobPayload::new();
    let ran = async {
        payload = parse_payload(&job.payload)?;
        let mut given = payload.clone();
        given.insert("job".to_owned(), Value::from(msg_id.as_str()));
        handler(given, deps.clone()).await
    }
    .await;
    let db = lock(&deps.db);
    db.tx(|conn| match ran {
        Ok(result) => {
            if !delete_claim(conn, job, consumer)? {
                return Ok(None);
            }
            record_result(
                conn,
                &payload,
                &msg_id,
                &result_text(&result),
                deps.clock.now(),
            );
            Ok(Some(Outcome::Done))
        }
        Err(e) => {
            let kind = type_word(&e);
            let message = e.message();
            let stored = format!("{kind}: {message}");
            let updated = conn.execute(
                "UPDATE jobs SET error=? WHERE id=? AND claimed_by=? AND deliveries=?",
                rusqlite::params![
                    slice_utf16(&stored, ERROR_TEXT_MAX),
                    job.id,
                    consumer,
                    job.deliveries,
                ],
            )?;
            if updated == 0 {
                return Ok(None);
            }
            fail_span(span, kind);
            record_result(
                conn,
                &payload,
                &msg_id,
                &format!("error: {message}"),
                deps.clock.now(),
            );
            tracing::info!(
                "jobs: {} {msg_id} failed, stays pending: {message}",
                job.kind
            );
            Ok(Some(Outcome::Failed))
        }
    })
}

/// The longest `last_result` a cron row keeps (UTF-16 units).
const RESULT_MAX: usize = 300;

/// One line for what a job's handler returned: its `summary`, a skip, else `done`.
fn result_text(value: &Value) -> String {
    if let Some(summary) = value.get("summary").and_then(Value::as_str) {
        return summary.to_owned();
    }
    if let Some(skipped) = value.get("skipped").and_then(Value::as_str) {
        return format!("skipped: {skipped}");
    }
    "done".to_owned()
}

/// Write what job `job` did on the cron row that queued it, only while that row's last firing is still this job: a
/// slow job never overwrites a later firing. A job not queued by a cron row (no `cron` in its payload) writes nothing.
/// Never fails: the job's own outcome stands whatever the db says (logged `cron: <key>#<cron> result of <job> not
/// recorded: …`).
fn record_result(
    conn: &rusqlite::Connection,
    payload: &JobPayload,
    job: &str,
    text: &str,
    now: f64,
) {
    let (Some(Value::String(key)), Some(Value::String(cron))) =
        (payload.get("key"), payload.get("cron"))
    else {
        return;
    };
    if let Err(e) = conn.execute(
        "UPDATE crons SET last_result=?, last_result_ts=? WHERE workspace=? AND name=? AND last_status=?",
        rusqlite::params![
            slice_utf16(text, RESULT_MAX),
            now,
            key,
            cron,
            format!("queued {job}")
        ],
    ) {
        tracing::info!("cron: {key}#{cron} result of {job} not recorded: {e}");
    }
}

/// Which jobs a consumer takes: `only` these types, or every type but those in `except`, `batch` per claim.
#[derive(Clone, Debug, Default)]
pub struct ClaimFilter {
    pub only: Option<Vec<String>>,
    pub except: Option<Vec<String>>,
    pub batch: Option<i64>,
}

/// Claim up to the filter's batch: rows claimed at or before `stale_before` when given, else the ones never claimed.
fn claim(
    db: &Db,
    consumer: &str,
    stale_before: Option<f64>,
    filter: &ClaimFilter,
    now: f64,
) -> Result<Vec<JobRow>, Error> {
    let which = if stale_before.is_some() {
        "claimed_ts IS NOT NULL AND claimed_ts <= ?"
    } else {
        "claimed_ts IS NULL"
    };
    let types: &[String] = filter
        .only
        .as_deref()
        .or(filter.except.as_deref())
        .unwrap_or_default();
    let type_clause = if types.is_empty() {
        String::new()
    } else {
        let marks = vec!["?"; types.len()].join(",");
        let op = if filter.only.is_some() {
            "IN"
        } else {
            "NOT IN"
        };
        format!(" AND type {op} ({marks})")
    };
    let batch = filter.batch.unwrap_or(BATCH).max(1);
    let mut params = vec![SqlValue::Text(consumer.to_owned()), SqlValue::Real(now)];
    params.extend(stale_before.map(SqlValue::Real));
    params.extend(types.iter().map(|t| SqlValue::Text(t.clone())));
    let mut stmt = db.conn().prepare(&format!(
        "UPDATE jobs SET claimed_by=?, claimed_ts=?, deliveries=deliveries+1
          WHERE id IN (SELECT id FROM jobs WHERE {which}{type_clause} ORDER BY id LIMIT {batch})
          RETURNING id, type, payload, enqueued, deliveries, error"
    ))?;
    let mut rows = stmt
        .query_map(rusqlite::params_from_iter(params), |r| {
            Ok(JobRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                payload: r.get(2)?,
                enqueued: r.get(3)?,
                deliveries: r.get(4)?,
                error: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.sort_by_key(|r| r.id);
    Ok(rows)
}

/// A row a boot took back from the overlordd that ran before it ([`release_claims`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Released {
    pub id: i64,
    pub kind: String,
    pub payload: String,
}

/// At boot, before any consumer runs: every claim `host`'s consumers hold (`<host>-<index>`, [`consumer_name`]) is the
/// previous overlordd's, whose handlers died with it, so it is made stale at once (`claimed_ts` 0): the next pass's
/// stale claim runs it again, or buries it once out of deliveries, instead of waiting out [`CLAIM_IDLE`]. A failed
/// row waiting out its idle time is retried then too. Another host's consumers' claims are theirs and left alone.
///
/// [`consumer_name`]: crate::daemon::loops::consumer_name
pub fn release_claims(db: &Db, host: &str) -> Result<Vec<Released>, Error> {
    let prefix = format!("{host}-");
    let mut stmt = db.conn().prepare(
        "UPDATE jobs SET claimed_ts=0
          WHERE claimed_ts > 0
            AND substr(claimed_by, 1, length(?1))=?1
            AND length(claimed_by) > length(?1)
            AND substr(claimed_by, length(?1) + 1) NOT GLOB '*[^0-9]*'
          RETURNING id, type, payload",
    )?;
    let mut rows = stmt
        .query_map([&prefix], |r| {
            Ok(Released {
                id: r.get(0)?,
                kind: r.get(1)?,
                payload: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.sort_by_key(|r| r.id);
    Ok(rows)
}

/// How a pass claims: `block` waits for a new job (`None`: one try), `claim_idle` before a claimed one is taken again.
#[derive(Clone, Debug)]
pub struct WorkOpts {
    pub block: Option<Duration>,
    pub claim_idle: Duration,
    pub filter: ClaimFilter,
}

impl Default for WorkOpts {
    fn default() -> WorkOpts {
        WorkOpts {
            block: Some(BLOCK),
            claim_idle: CLAIM_IDLE,
            filter: ClaimFilter::default(),
        }
    }
}

/// Retry stale pending jobs (burying those out of deliveries), then claim new ones, waiting up to `opts.block` for
/// one or until `stopped()`. Each kind has its own batch, so a backlog that keeps failing never holds up a job behind
/// it. Returns `{id: outcome}`.
pub async fn work_once(
    deps: &JobDeps,
    tables: &JobTables,
    consumer: &str,
    opts: &WorkOpts,
    stopped: &(dyn Fn() -> bool + Send + Sync),
) -> Result<BTreeMap<i64, Outcome>, Error> {
    let mut out = BTreeMap::new();
    let beat = (opts.claim_idle / BEATS_PER_IDLE).max(MIN_BEAT);
    let now = deps.clock.now();
    let stale = claim(
        &lock(&deps.db),
        consumer,
        Some(now - opts.claim_idle.as_secs_f64()),
        &opts.filter,
        now,
    )?;
    for job in stale {
        if job.deliveries > MAX_DELIVERIES {
            let error = job
                .error
                .as_deref()
                .filter(|e| !e.is_empty())
                .unwrap_or("out of deliveries");
            if bury(&lock(&deps.db), &job, consumer, error, deps.clock.now())? {
                out.insert(job.id, Outcome::Dead);
            }
        } else if let Some(outcome) = run_claimed(deps, tables, &job, consumer, beat).await? {
            out.insert(job.id, outcome);
        }
    }
    let fresh = poll_until(
        deps.clock.as_ref(),
        || match claim(
            &lock(&deps.db),
            consumer,
            None,
            &opts.filter,
            deps.clock.now(),
        ) {
            Ok(rows) if rows.is_empty() => None,
            claimed => Some(claimed),
        },
        opts.block.unwrap_or(Duration::ZERO),
        POLL_INTERVAL,
        stopped,
    )
    .await
    .transpose()?
    .unwrap_or_default();
    for job in fresh {
        if let Some(outcome) = run_claimed(deps, tables, &job, consumer, beat).await? {
            out.insert(job.id, outcome);
        }
    }
    Ok(out)
}

fn count(db: &Db, sql: &str) -> Result<i64, Error> {
    Ok(db.conn().query_row(sql, [], |r| r.get(0))?)
}

/// `{queued, pending, dead, errors: {id: error}}`.
pub fn stats(db: &Db) -> Result<Value, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT id, error FROM jobs WHERE error IS NOT NULL ORDER BY id")?;
    let errors = stmt
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?.to_string(), Value::String(r.get(1)?)))
        })?
        .collect::<rusqlite::Result<Map<String, Value>>>()?;
    Ok(json!({
        "queued": count(db, "SELECT COUNT(*) FROM jobs")?,
        "pending": count(db, "SELECT COUNT(*) FROM jobs WHERE claimed_ts IS NOT NULL")?,
        "dead": count(db, "SELECT COUNT(*) FROM jobs_dead")?,
        "errors": errors,
    }))
}

/// One dead letter.
#[derive(Debug)]
struct DeadRow {
    id: i64,
    /// The id the job had when it died; `NULL` for a dead letter whose id no longer reads as one (a row the migration
    /// found, a `jobs_dead.job_id` the type change repaired).
    job_id: Option<i64>,
    kind: String,
    payload: String,
    enqueued: f64,
    dead: f64,
    error: String,
}

const DEAD_COLUMNS: &str = "id, job_id, type, payload, enqueued, dead, error";

fn dead_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DeadRow> {
    Ok(DeadRow {
        id: r.get(0)?,
        job_id: r.get(1)?,
        kind: r.get(2)?,
        payload: r.get(3)?,
        enqueued: r.get(4)?,
        dead: r.get(5)?,
        error: r.get(6)?,
    })
}

/// `String(n)` of a number.
fn number_text(n: f64) -> String {
    stringify(&Value::from(n))
}

/// Dead jobs, newest first, every field as text.
pub fn dead(db: &Db, limit: i64) -> Result<Vec<Value>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {DEAD_COLUMNS} FROM jobs_dead ORDER BY id DESC LIMIT ?"
    ))?;
    let rows = stmt
        .query_map([limit], dead_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.id.to_string(),
                "job_id": r.job_id.map(|id| id.to_string()),
                "type": r.kind,
                "payload": r.payload,
                "enqueued": number_text(r.enqueued),
                "dead": number_text(r.dead),
                "error": r.error,
            })
        })
        .collect())
}

/// `Number(text)` when it is an integer (`Number.isInteger`); `None` otherwise. Kept as a float: SQLite matches `7.0`
/// to the integer id 7.
fn js_integer(text: &str) -> Option<f64> {
    let n = js_number_of(text);
    (n.is_finite() && n.fract() == 0.0).then_some(n)
}

/// Put a dead job back on the queue under a new id; its dead letter goes in the same transaction.
pub fn requeue(db: &Db, dead_id: &str, now: f64) -> Result<Value, Error> {
    let missing = || Error::refused(format!("no dead job {dead_id}"));
    let id = js_integer(dead_id).ok_or_else(missing)?;
    let id = db.tx(|conn| {
        let row = conn
            .query_row(
                &format!("SELECT {DEAD_COLUMNS} FROM jobs_dead WHERE id=?"),
                [id],
                dead_row,
            )
            .optional()?
            .ok_or_else(missing)?;
        let mut payload = parse_payload(&row.payload)?;
        // An early requeue must consume the legacy witness before replacing the original job id.
        // Never rebind an already tagged retry, even if a different schedule now has the same name.
        if row.kind == SCHEDULE_ACTION
            && !payload.contains_key(SCHEDULE_INCARNATION)
            && let Some(original) = row.job_id
            && let (Some(Value::String(key)), Some(Value::String(name))) =
                (payload.get("key"), payload.get("cron"))
            && let Some(owner) = find_row(db, key, name)?
            && owner.action == SCHEDULE_ACTION
            && owner.witnessed_job_id() == Some(original)
        {
            let id = ensure_schedule_incarnation(db, &owner)?;
            payload.insert(SCHEDULE_INCARNATION.to_owned(), Value::from(id));
        }
        // `enqueue` refuses a type no handler runs, naming the ones that exist.
        let queued = enqueue(db, &row.kind, &payload, now)?;
        conn.execute("DELETE FROM jobs_dead WHERE id=?", [row.id])?;
        Ok::<String, Error>(queued)
    })?;
    Ok(json!({ "requeued": dead_id, "id": id }))
}
