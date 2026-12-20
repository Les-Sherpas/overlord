//! The `schedule.dispatch` job: one firing of a user schedule (`cron::user`) dispatched as a ticket through the normal
//! dispatch path (`swarm::dispatch::dispatch`), its guard, approvals and merge queue unchanged. The ticket is
//! `<name>-<YYYYMMDD>-<HHMM>` (Paris), suffixed `-2`, `-3`… when that slug is taken; opened by nobody (the schedule,
//! not a session). Each run is recorded (`schedule_runs`); a failed dispatch is recorded and answered `{error}`, never
//! retried by the queue.

use std::sync::{Arc, LazyLock};

use overlord_core::exec::{Exec, RealExec};
use overlord_core::{Error, placement::NO_PLACEMENT_INPUTS};
use rusqlite::OptionalExtension as _;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use super::trigger::format_paris_iso;
use super::user::{RunOutcome, SCHEDULE_ACTION, ScheduleArgs, record_run};
use crate::daemon::boot::OpenSwarm;
use crate::jobs::{JobHandler, JobPayload, handler, payload_key};
use crate::store::tickets::TITLE_MAX;
use crate::swarm::Swarm;
use crate::swarm::dispatch::{Dispatch, dispatch};

/// Held from picking a run's free slug until its ticket exists: two runs of one minute (a Run now beside the slot, or
/// a job retried) pick their slugs one after the other, so the second gets `-2` instead of failing on the first's.
static SLUG_PICK: LazyLock<AsyncMutex<()>> = LazyLock::new(|| AsyncMutex::new(()));

/// `name-YYYYMMDD-HHMM` from the Paris wall clock at `now`.
pub fn run_slug(name: &str, now: f64) -> String {
    let iso = format_paris_iso(now);
    let digits = |range: std::ops::Range<usize>| -> String {
        iso.get(range)
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_digit)
            .collect()
    };
    format!("{name}-{}-{}", digits(0..10), digits(11..16))
}

/// `base`, else `base-2`, `base-3`…: the first slug no ticket of the workspace holds.
fn free_slug(s: &Swarm, key: &str, base: &str) -> Result<String, Error> {
    let db = s.db();
    let taken = |slug: &str| -> Result<bool, Error> {
        Ok(db
            .conn()
            .query_row(
                "SELECT 1 FROM subjects WHERE workspace=? AND slug=?",
                [key, slug],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some())
    };
    if !taken(base)? {
        return Ok(base.to_owned());
    }
    let mut n = 2;
    loop {
        let slug = format!("{base}-{n}");
        if !taken(&slug)? {
            return Ok(slug);
        }
        n += 1;
    }
}

/// The title cut to a ticket's limit.
fn ticket_title(title: &str) -> String {
    title.chars().take(TITLE_MAX).collect()
}

/// One run of the schedule `payload` names (its args, `cron` and `key`): the ticket dispatched, the run recorded.
/// Answers `{schedule, ticket, session}`, or `{schedule, error}` for a failed dispatch.
pub async fn dispatch_schedule(
    s: &Swarm,
    exec: &dyn Exec,
    payload: &JobPayload,
) -> Result<Value, Error> {
    let key = payload_key(payload);
    let name = payload
        .get("cron")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::refused("a schedule.dispatch job names no schedule (`cron`)"))?
        .to_owned();
    let args: ScheduleArgs = serde_json::from_value(Value::Object(payload.clone()))
        .map_err(|e| Error::refused(format!("schedule {name}: its args are no schedule: {e}")))?;
    let schedule = {
        let db = s.db();
        super::row::find_row(&db, &key, &name)?
            .filter(|r| r.action == SCHEDULE_ACTION)
            .map(|r| r.schedule)
    };
    let Some(schedule) = schedule else {
        return Ok(json!({ "schedule": name, "error": "the schedule is gone" }));
    };
    let now = s.now();
    let outcome = run(s, exec, &key, &name, &schedule, &args, now).await;
    record_run(&s.db(), &key, &name, now, &outcome)?;
    Ok(match outcome {
        RunOutcome::Dispatched { ticket, session } => {
            json!({ "schedule": name, "ticket": ticket, "session": session })
        }
        RunOutcome::Failed { error } => json!({ "schedule": name, "error": error }),
    })
}

async fn run(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    name: &str,
    schedule: &str,
    args: &ScheduleArgs,
    now: f64,
) -> RunOutcome {
    let attempt = async {
        let _one_at_a_time = SLUG_PICK.lock().await;
        let slug = free_slug(s, key, &run_slug(name, now))?;
        // Tests poll two runs on one thread: let the other one run here, between the pick and the ticket's record, as
        // a multi-threaded daemon can, so a run that skips `SLUG_PICK` collides deterministically.
        #[cfg(test)]
        tokio::task::yield_now().await;
        let title = ticket_title(&args.title);
        let role = crate::roles::ticket_role(&s.db(), key, &args.profile)?;
        let body = format!(
            "{}\n\n---\nScheduled run of `{name}` (`{schedule}`), fired {}.",
            args.prompt.trim_end(),
            format_paris_iso(now)
        );
        let out = dispatch(
            s,
            exec,
            key,
            &Dispatch {
                to: None,
                slug: &slug,
                title: &title,
                body: &body,
                repo: args.repo.as_deref(),
                todos: &[],
                opened_by: None,
                follows: None,
                project: None,
                profile: role.profile,
                custom: role.custom.as_ref(),
                model: args.model.as_deref(),
                placement: &NO_PLACEMENT_INPUTS,
            },
        )
        .await?;
        let session = out
            .get("session")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        Ok::<_, Error>(RunOutcome::Dispatched {
            ticket: slug,
            session,
        })
    };
    attempt.await.unwrap_or_else(|e| {
        tracing::info!("schedule {key}#{name}: dispatch failed: {}", e.message());
        RunOutcome::Failed {
            error: e.message().to_owned(),
        }
    })
}

/// The job table this layer adds: `schedule.dispatch` on a swarm `open_swarm` opens for each run.
pub fn schedule_handlers(open_swarm: OpenSwarm) -> Vec<(&'static str, JobHandler)> {
    vec![(
        SCHEDULE_ACTION,
        handler(move |payload, deps| {
            let open_swarm = Arc::clone(&open_swarm);
            async move {
                let swarm = open_swarm()?;
                let exec = RealExec::new(deps.env.clone());
                dispatch_schedule(&swarm, &exec, &payload).await
            }
        }),
    )]
}
