//! Where a scheduled run stands, from its cron row (`last_status`), what the queued job did
//! (`last_result`, written by the job runner: `jobs::queue`) and the end of its last run ([`scan_run`],
//! [`job_run`]). TS's janitor `RUN_OUTPUT` is gone (plan Deviation 1): no job keeps a count.

use overlord_core::Error;
use overlord_core::jobs::{JobName, job_spec};
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::trigger::trigger;
use crate::store::job_state::last_end;

/// A job result that starts this way woke the agent: its run is not done until the session's end-of-run column moves.
const WOKE: &str = "woke";

/// Where a scheduled run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum RunPhase {
    Never,
    Queued,
    Running,
    Done,
    Error,
    Stale,
}

impl RunPhase {
    pub const fn name(self) -> &'static str {
        match self {
            RunPhase::Never => "never",
            RunPhase::Queued => "queued",
            RunPhase::Running => "running",
            RunPhase::Done => "done",
            RunPhase::Error => "error",
            RunPhase::Stale => "stale",
        }
    }
}

const ERROR: &str = "error";

/// The three records of one cron row a run is read from.
struct CronFacts {
    schedule: String,
    last_run_ts: Option<f64>,
    last_status: Option<String>,
    last_result: Option<String>,
    last_result_ts: Option<f64>,
}

/// What the caller knows of a run at `now`: its last end and whether a turn is mid-run.
#[derive(Clone, Copy)]
struct RunFacts {
    now: f64,
    done: Option<f64>,
    working: bool,
}

/// Where one run stands: when it ended (or began, while under way), what it said, its phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RunView {
    #[schema(required = true)]
    pub at: Option<String>,
    #[schema(required = true)]
    pub detail: Option<String>,
    pub phase: RunPhase,
}

/// `{at, detail, phase}`.
fn answer(at: Option<f64>, detail: Option<&str>, phase: RunPhase) -> RunView {
    RunView {
        at: iso(at),
        detail: detail.map(str::to_owned),
        phase,
    }
}

/// Seconds between two firings of `schedule` from `now`; `None` when it never fires twice.
fn period(schedule: &str, now: f64) -> Result<Option<f64>, Error> {
    let t = trigger(schedule)?;
    let Some(first) = t.next_epoch(now, None) else {
        return Ok(None);
    };
    Ok(t.next_epoch(first + 1.0, None).map(|second| second - first))
}

/// Where one job's run stands: no session, so never mid-turn; its end is its `job_state` row.
pub fn job_run(db: &Db, key: &str, job: JobName, now: f64) -> Result<RunView, Error> {
    scheduled_run(
        db,
        key,
        job_spec(job).cron,
        &RunFacts {
            now,
            done: last_end(db, key, job)?,
            working: false,
        },
    )
}

/// Where the run of cron row `name` stands, its last end at `done`. A run is stale once its last end is older than
/// two of its schedule's periods: it should have run twice since and has not.
fn scheduled_run(db: &Db, key: &str, name: &str, facts: &RunFacts) -> Result<RunView, Error> {
    run_view(cron_facts(db, key, name)?.as_ref(), facts)
}

/// Cron row `name`'s schedule and what its last firing and its last result said; none without the row.
fn cron_facts(db: &Db, key: &str, name: &str) -> Result<Option<CronFacts>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT schedule, last_run_ts, last_status, last_result, last_result_ts FROM crons
             WHERE workspace=? AND name=?",
            [key, name],
            |r| {
                Ok(CronFacts {
                    schedule: r.get(0)?,
                    last_run_ts: r.get(1)?,
                    last_status: r.get(2)?,
                    last_result: r.get(3)?,
                    last_result_ts: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Where a run stands from its cron row (`row`, none without one) and `facts`: the phase decision, no read.
fn run_view(row: Option<&CronFacts>, facts: &RunFacts) -> Result<RunView, Error> {
    let RunFacts { now, done, working } = *facts;
    let fired = row.and_then(|r| r.last_run_ts);
    let status = row.and_then(|r| r.last_status.as_deref()).unwrap_or("");
    let result = row.and_then(|r| r.last_result.as_deref());
    let result_ts = row.and_then(|r| r.last_result_ts);
    let woke = result.is_some_and(|r| r.starts_with(WOKE));
    let result_after_end = done.is_none_or(|d| d < result_ts.unwrap_or(0.0));
    if status.starts_with("enqueue failed") {
        return Ok(answer(fired, Some(status), RunPhase::Error));
    }
    let pending =
        status.starts_with("queued ") && result_ts.is_none_or(|t| t < fired.unwrap_or(0.0));
    if pending && !working {
        return Ok(answer(fired, None, RunPhase::Queued));
    }
    if !pending
        && let Some(result) = result.filter(|r| r.starts_with(ERROR))
        && result_after_end
    {
        let rest = result.get(ERROR.len()..).unwrap_or("");
        let detail = rest.strip_prefix(':').map_or(rest, |after| {
            after.trim_start_matches(overlord_core::json::is_js_space)
        });
        return Ok(answer(result_ts, Some(detail), RunPhase::Error));
    }
    let woken = !pending && woke && result_after_end;
    if working || woken {
        let at = if working {
            result_ts.or(fired)
        } else {
            result_ts
        };
        return Ok(answer(at, result, RunPhase::Running));
    }
    let end = done
        .unwrap_or(0.0)
        .max(if woke { 0.0 } else { result_ts.unwrap_or(0.0) });
    if end == 0.0 {
        return Ok(answer(None, None, RunPhase::Never));
    }
    let every = match row {
        Some(r) => period(&r.schedule, now)?,
        None => None,
    };
    let detail = if woke { None } else { result };
    let phase = if every.is_some_and(|every| now - end > 2.0 * every) {
        RunPhase::Stale
    } else {
        RunPhase::Done
    };
    Ok(answer(Some(end), detail, phase))
}
