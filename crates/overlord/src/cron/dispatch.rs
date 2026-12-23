//! The `schedule.dispatch` job: one firing of a user schedule (`cron::user`) dispatched as a ticket through the normal
//! dispatch path (`swarm::dispatch::dispatch`), its guard, approvals and merge queue unchanged. The ticket is
//! `<name>-<YYYYMMDD>-<HHMM>` (Paris), suffixed `-2`, `-3`… when that slug is taken; opened by nobody (the schedule,
//! not a session). Each run is recorded (`schedule_runs`); a failed dispatch is recorded and answered `{error}`, never
//! retried by the queue.

use std::sync::{Arc, LazyLock};

use overlord_core::exec::{Exec, RealExec};
use overlord_core::{Error, placement::NO_PLACEMENT_INPUTS};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use super::row::{
    SCHEDULE_INCARNATION, SCHEDULE_INCARNATION_PATH, ensure_schedule_incarnation, find_row,
};
use super::trigger::format_paris_iso;
use super::user::{RunOutcome, SCHEDULE_ACTION, ScheduleArgs, record_run};
use crate::daemon::boot::OpenSwarm;
use crate::jobs::{JobHandler, JobPayload, handler, payload_key};
use crate::role_models::RoleLaunch;
use crate::store::tickets::TITLE_MAX;
use crate::swarm::Swarm;
use crate::swarm::dispatch::{Dispatch, dispatch_with_model};
use crate::swarm::models::{check_launch_choice, check_launch_selector};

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

/// The current schedule expression and the durable identity of the row that owns this firing.
fn firing_owner(
    db: &Db,
    key: &str,
    name: &str,
    payload: &JobPayload,
) -> Result<Option<(i64, String)>, Error> {
    let user_row = || -> Result<_, Error> {
        Ok(find_row(db, key, name)?.filter(|r| r.action == SCHEDULE_ACTION))
    };
    if let Some(given) = payload.get(SCHEDULE_INCARNATION) {
        let Some(id) = given.as_i64().filter(|id| *id > 0) else {
            return Ok(None);
        };
        return Ok(user_row()?
            .filter(|r| r.schedule_incarnation == Some(id))
            .map(|r| (id, r.schedule)));
    }

    // Before incarnation ids, only the row's exact "queued <job id>" status proves a firing's owner.
    // Also accept a legacy queue snapshot copied by a consumer before the persisted job was upgraded.
    let Some(job) = payload.get("job").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Ok(job_id) = job.parse::<i64>() else {
        return Ok(None);
    };
    db.tx(|conn| {
        let Some(row) = user_row()? else {
            return Ok(None);
        };
        if row.schedule_incarnation.is_none() && row.witnessed_job_id() != Some(job_id) {
            return Ok(None);
        }
        let owns_job = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=?1 AND type=?2
               AND CASE WHEN json_valid(payload) THEN json_extract(payload, '$.key')=?3
                   AND json_extract(payload, '$.cron')=?4
                   AND CASE WHEN ?6 IS NULL THEN json_type(payload, ?5) IS NULL
                            ELSE json_extract(payload, ?5)=?6 END END)",
            rusqlite::params![
                job_id,
                SCHEDULE_ACTION,
                key,
                name,
                SCHEDULE_INCARNATION_PATH,
                row.schedule_incarnation
            ],
            |r| r.get::<_, bool>(0),
        )?;
        if !owns_job {
            return Ok(None);
        }
        let id = ensure_schedule_incarnation(db, &row)?;
        Ok(Some((id, row.schedule)))
    })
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
        .ok_or_else(|| Error::refused("a schedule.dispatch job names no schedule (`cron`)"))?;
    let now = s.now();
    let one_at_a_time = SLUG_PICK.lock().await;
    // Give another test dispatch a chance to contend for the lock before this one starts.
    #[cfg(test)]
    tokio::task::yield_now().await;
    // A prior dispatch can hold the slug lock through launch. Revalidate only once this one may start.
    let Some((incarnation, schedule)) = firing_owner(&s.db(), &key, name, payload)? else {
        return Ok(
            json!({ "schedule": name, "error": "the schedule is gone or no longer owns this run" }),
        );
    };
    let args: ScheduleArgs = serde_json::from_value(Value::Object(payload.clone()))
        .map_err(|e| Error::refused(format!("schedule {name}: its args are no schedule: {e}")))?;
    let outcome = run(s, exec, &key, name, &schedule, &args, now).await;
    drop(one_at_a_time);
    record_run(&s.db(), &key, name, incarnation, now, &outcome)?;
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
        let slug = free_slug(s, key, &run_slug(name, now))?;
        let title = ticket_title(&args.title);
        let (role, default) = {
            let db = s.db();
            let role = crate::roles::ticket_role(&db, key, &args.profile)?;
            let inherits = args.model.is_none()
                && role
                    .custom
                    .as_ref()
                    .is_none_or(|custom| custom.model.is_none());
            let default = if inherits {
                Some(RoleLaunch::read(&db, key, role.profile)?)
            } else {
                None
            };
            (role, default)
        };
        let model = args.model.as_deref().or_else(|| {
            role.custom
                .as_ref()
                .and_then(|custom| custom.model.as_deref())
        });
        let resolved;
        let choice = if let Some(choice) = &args.model_choice {
            check_launch_choice(&s.env, choice).await?;
            Some(choice)
        } else {
            resolved = if let Some(selector) = model {
                Some(check_launch_selector(&s.env, selector).await?)
            } else if let Some(launch) = default {
                let (choice, exact) = launch.launch_with_provenance(&s.env).await?;
                // Legacy defaults still go through the ordinary role launch, not an exact override.
                choice.filter(|_| exact)
            } else {
                None
            };
            resolved.as_ref()
        };
        let body = format!(
            "{}\n\n---\nScheduled run of `{name}` (`{schedule}`), fired {}.",
            args.prompt.trim_end(),
            format_paris_iso(now)
        );
        let out = dispatch_with_model(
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
                model,
                placement: &NO_PLACEMENT_INPUTS,
            },
            choice,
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
