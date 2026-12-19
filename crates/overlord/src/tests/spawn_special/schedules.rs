//! A user schedule's run (`cron::dispatch`): `schedule run` queues the `schedule.dispatch` job through the scheduler's
//! own firing, and the job dispatches the ticket through the normal dispatch path, onto a fresh session of the
//! schedule's role and model, recording the run; a dispatch that fails is recorded too and never retried.

use super::*;
use crate::cron::dispatch::dispatch_schedule;
use crate::cron::scheduler::FireDeps;
use crate::cron::user::{self, Author, SCHEDULE_ACTION, ScheduleDraft, ScheduleRunStatus};
use crate::jobs::JobPayload;
use overlord_core::FakeClock;
use overlord_core::exec::FakeExec;

const SCHEDULE_MODEL: &str = "openrouter/other/schedule-model";

fn add(fx: &Fx, name: &str, profile: &str) {
    user::add(
        &fx.db(),
        KEY,
        &ScheduleDraft {
            title: "Summarise yesterday's merged PRs".to_owned(),
            name: Some(name.to_owned()),
            schedule: "0 9 * * 1-5".to_owned(),
            profile: profile.to_owned(),
            model: Some(SCHEDULE_MODEL.to_owned()),
            prompt: "Read yesterday's merged pull requests and write a one-page summary."
                .to_owned(),
            enabled: true,
        },
        &Author::User,
        T,
    )
    .unwrap();
}

/// Run `name` now: the payload of the job it queued.
async fn run_now(fx: &Fx, name: &str) -> JobPayload {
    let deps = FireDeps {
        clock: Arc::new(FakeClock::new(T)),
    };
    let (_, job) = user::run_now(&fx.swarm.db, KEY, name, &Author::User, &deps)
        .await
        .unwrap();
    let (kind, payload): (String, String) = fx
        .db()
        .conn()
        .query_row(
            "SELECT type, payload FROM jobs WHERE id = ?",
            [job.parse::<i64>().unwrap()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, SCHEDULE_ACTION);
    serde_json::from_str(&payload).unwrap()
}

#[tokio::test]
async fn a_run_dispatches_its_ticket_on_the_schedule_s_role_and_model_and_records_it() {
    let fx = Fx::new();
    add(&fx, "digest", "documentalist");
    let payload = run_now(&fx, "digest").await;
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let session = out["session"].as_str().unwrap().to_owned();
    assert_eq!(out["ticket"], json!("digest-20270115-0900"));

    let ticket = crate::store::tickets::record_of(&fx.db(), KEY, "digest-20270115-0900").unwrap();
    assert_eq!(ticket.title, "Summarise yesterday's merged PRs");
    assert_eq!(ticket.session.as_deref(), Some(session.as_str()));
    let row = crate::store::sessions::read_session(&fx.db(), KEY, &session)
        .unwrap()
        .unwrap();
    assert_eq!(row.profile, Some(Profile::Documentalist));
    assert_eq!(row.model.as_deref(), Some(SCHEDULE_MODEL));

    let runs = user::runs(&fx.db(), KEY, "digest", 20).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (
            runs[0].status,
            runs[0].ticket.as_deref(),
            runs[0].session.as_deref(),
            runs[0].error.as_deref()
        ),
        (
            ScheduleRunStatus::Dispatched,
            Some("digest-20270115-0900"),
            Some(session.as_str()),
            None
        )
    );

    let again = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    assert_eq!(
        again["ticket"],
        json!("digest-20270115-0900-2"),
        "a taken slug gets a suffix"
    );
}

#[tokio::test]
async fn two_runs_of_one_minute_running_at_once_get_two_tickets_not_a_failure() {
    let fx = Fx::new();
    add(&fx, "digest", ScheduleProfile::Documentalist);
    let payload = run_now(&fx, "digest").await;
    let exec = FakeExec::new();
    let (a, b) = tokio::join!(
        dispatch_schedule(&fx.swarm, &exec, &payload),
        dispatch_schedule(&fx.swarm, &exec, &payload)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!(
        a.get("error").is_none() && b.get("error").is_none(),
        "{a} {b}"
    );
    let mut tickets = [a["ticket"].as_str().unwrap(), b["ticket"].as_str().unwrap()];
    tickets.sort_unstable();
    assert_eq!(tickets, ["digest-20270115-0900", "digest-20270115-0900-2"]);
}

#[tokio::test]
async fn a_dispatch_that_fails_is_recorded_and_answered_without_an_error_for_the_queue() {
    let fx = Fx::new();
    add(&fx, "fixes", "worker");
    let payload = run_now(&fx, "fixes").await;
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let error = out["error"].as_str().unwrap();
    assert!(error.contains("names no repository"), "{out}");
    let runs = user::runs(&fx.db(), KEY, "fixes", 20).unwrap();
    assert_eq!(
        (
            runs[0].status,
            runs[0].ticket.as_deref(),
            runs[0].error.as_deref()
        ),
        (ScheduleRunStatus::Failed, None, Some(error))
    );
}

#[tokio::test]
async fn a_generic_schedule_runs_with_no_repository_and_an_unknown_role_is_refused() {
    let fx = Fx::new();
    let refused = user::add(
        &fx.db(),
        KEY,
        &ScheduleDraft {
            title: "Free disk space".to_owned(),
            name: Some("free-disk".to_owned()),
            schedule: "0 3 * * *".to_owned(),
            profile: "generic".to_owned(),
            model: None,
            prompt: "Free disk space.".to_owned(),
            enabled: true,
        },
        &Author::User,
        T,
    )
    .unwrap_err();
    assert!(
        refused.message().contains("no ticket role") && refused.message().contains("generic"),
        "{refused}"
    );
    make_generic(&fx);
    add(&fx, "free-disk", "generic");
    let roles = user::roles(&fx.db(), KEY).unwrap();
    let generic = roles.iter().find(|r| r.id == "generic").unwrap();
    assert_eq!(generic.about, "runs a task: no repository, no pull request");
    let payload = run_now(&fx, "free-disk").await;
    let out = dispatch_schedule(&fx.swarm, &FakeExec::new(), &payload)
        .await
        .unwrap();
    let session = out["session"].as_str().unwrap();
    assert_eq!(
        crate::roles::session_role_name(&fx.db(), KEY, session)
            .unwrap()
            .as_deref(),
        Some("generic"),
        "{out}"
    );
    let row = crate::store::sessions::read_session(&fx.db(), KEY, session)
        .unwrap()
        .unwrap();
    assert_eq!(row.model.as_deref(), Some(SCHEDULE_MODEL));
    let removed = crate::roles::remove(&fx.db(), KEY, "generic").unwrap_err();
    assert!(removed.message().contains(session), "{removed}");
}

#[test]
fn a_schedule_keeps_its_newest_fifty_runs() {
    let fx = Fx::new();
    add(&fx, "digest", "documentalist");
    for i in 0..55_u32 {
        user::record_run(
            &fx.db(),
            KEY,
            "digest",
            T + f64::from(i),
            &user::RunOutcome::Failed {
                error: format!("run {i}"),
            },
        )
        .unwrap();
    }
    let kept = user::runs(&fx.db(), KEY, "digest", 100).unwrap();
    assert_eq!(kept.len(), 50);
    assert_eq!(kept[0].error.as_deref(), Some("run 54"));
    assert_eq!(kept[49].error.as_deref(), Some("run 5"));
}
