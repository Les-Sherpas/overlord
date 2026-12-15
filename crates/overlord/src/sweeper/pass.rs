//! `sweeper.pass`, the job the `sweeper-pass` cron row fires: one workspace's tick. It tells the others what the sweeper
//! resolved, then hands the sweeper session the open notes it may check (those no check covers: never seen, changed, or
//! last seen a recheck time ago) and ends; the sweeper's run is its own turn. A tick that finds the sweeper in a turn
//! does nothing, or aborts it once past its time cap. A pass that does nothing says why in its record.

use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::jobs::{JobName, job_spec};
use overlord_db::Db;
use serde_json::{Map, Value};

use super::broadcast::flush;
use super::checks::{
    Outcome, Run, due, forget_closed, last_of, mark_checked, recent_runs, record_run,
};
use crate::config::stored::{
    FAILURE_PIN_EVERY_SECONDS, FAILURE_PIN_EVERY_SETTING, SWEEPER_ENABLED, SWEEPER_RECHECK_MINUTES,
    SWEEPER_RECHECK_SETTING, SWEEPER_TURN_MINUTES, SWEEPER_TURN_SETTING, stored_value,
};
use crate::cron::seed::CronSeed;
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler, payload_key};
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::pins::{PinInput, PinView, Store, sweepable};
use crate::profile::Profile;
use crate::rpc::Backend;
use crate::session_host::status_word;
use crate::store::sessions::standing_sessions;
use crate::store::stored::stored_int;
use overlord_core::levels::Level;

/// The most notes handed over in one run: a run stays short and cheap, the rest wait for the next tick.
pub const NOTES_PER_RUN: usize = 8;

/// The one pin the sweeper's own failure keeps.
const FAILURE_SOURCE: &str = "sweeper";

/// What a tick needs.
#[derive(Clone, Copy, Debug)]
pub struct PassDeps<'a> {
    pub db: &'a Mutex<Db>,
    pub key: &'a str,
    pub now: f64,
    pub notify: &'a dyn Notify,
    pub rpc: &'a dyn Backend,
}

/// The notes' notice text: one numbered block per note.
fn notes_text(notes: &[PinView]) -> String {
    notes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut lines = vec![format!(
                "{}. id {} · {} · {} · \"{}\"",
                i + 1,
                p.id,
                p.keep_kind.as_deref().unwrap_or("kind not set"),
                p.level.as_str(),
                p.title
            )];
            if let Some(u) = &p.until {
                lines.push(format!("   ends on: {}:{}", u.kind.as_str(), u.reference));
            }
            if let Some(cmd) = &p.cmd {
                lines.push(format!("   cmd: `{cmd}`"));
            }
            if !p.links.is_empty() {
                lines.push(format!("   links: {}", p.links.join(" ")));
            }
            if !p.text.is_empty() {
                lines.push(
                    p.text
                        .lines()
                        .map(|l| format!("   > {l}"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            lines.join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// A run that sent nothing and resolved nothing.
fn bare(outcome: Outcome, open: usize, detail: impl Into<String>) -> Run {
    Run {
        outcome,
        open,
        sent: Vec::new(),
        resolved: Vec::new(),
        detail: detail.into(),
    }
}

fn skip(open: usize, detail: impl Into<String>) -> Run {
    bare(Outcome::Skipped, open, detail)
}

/// One workspace's tick; the record it wrote.
pub async fn sweeper_pass(d: &PassDeps<'_>) -> Result<Run, Error> {
    let (enabled, recheck, turn, session) = {
        let db = lock(d.db);
        (
            stored_value(&db, d.key, SWEEPER_ENABLED)? == "on",
            stored_int(&db, d.key, SWEEPER_RECHECK_SETTING, SWEEPER_RECHECK_MINUTES)?,
            stored_int(&db, d.key, SWEEPER_TURN_SETTING, SWEEPER_TURN_MINUTES)?,
            standing_sessions(&db, d.key)?
                .into_iter()
                .find(|s| s.profile == Some(Profile::Sweeper)),
        )
    };
    if !enabled {
        return Ok(skip(0, "off"));
    }
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "minutes of a setting: exact in an f64"
    )]
    let recheck_seconds = recheck as f64 * 60.0;

    let running = match &session {
        None => false,
        Some(row) => match previous_run(d, &row.name, turn).await? {
            Previous::Ended { running } => running,
            Previous::Going(run) => return Ok(run),
        },
    };
    let name = session.as_ref().map_or("sweeper", |s| s.name.as_str());
    let told = flush(d.db, d.key, d.now, d.notify, name).await?;
    let (open, due_notes) = due_notes(d, recheck_seconds)?;
    let finish = |mut run: Run| -> Result<Run, Error> {
        run.resolved.clone_from(&told.pins);
        if run.outcome != Outcome::Skipped || !told.pins.is_empty() || run.detail != "off" {
            record_run(&lock(d.db), d.key, d.now, &run)?;
        }
        Ok(run)
    };
    if open == 0 {
        return finish(skip(0, "no open notes"));
    }
    if due_notes.is_empty() {
        return finish(skip(open, "no note changed and none is due for a recheck"));
    }
    let Some(row) = session.filter(|_| running) else {
        return finish(skip(open, "the sweeper session is not running"));
    };
    let handed: Vec<PinView> = due_notes.into_iter().take(NOTES_PER_RUN).collect();
    let subject = format!(
        "{} note{} to check",
        handed.len(),
        if handed.len() == 1 { "" } else { "s" }
    );
    let notice = Notice {
        tag: "sweeper",
        subject: &subject,
        from: OVERLORD,
        body: &notes_text(&handed),
    };
    if let Err(e) = tell(d.notify, &row.name, &notice).await {
        let run = Run {
            resolved: told.pins.clone(),
            ..bare(Outcome::Error, open, e.message())
        };
        raise_failure(d, &run)?;
        return Ok(run);
    }
    {
        let db = lock(d.db);
        for pin in &handed {
            mark_checked(&db, d.key, pin, d.now)?;
        }
        Store::new(&db, d.key).keep_source_pin(FAILURE_SOURCE, d.now, None)?;
    }
    finish(Run {
        sent: handed.iter().map(|p| p.id.clone()).collect(),
        ..bare(Outcome::Sent, open, "")
    })
}

/// Where the sweeper session's previous run stands.
enum Previous {
    /// No run of it is going; whether the session runs at all.
    Ended { running: bool },
    /// A run is still going: this tick's record, the abort of a run past the turn cap or a skip.
    Going(Run),
}

/// The sweeper session `name`'s previous run: a turn still going past `turn` minutes (counted from the last hand-over)
/// is aborted and recorded; one within its time is left to finish.
async fn previous_run(d: &PassDeps<'_>, name: &str, turn: i64) -> Result<Previous, Error> {
    let reply = d.rpc.status(name).await?;
    let running = reply.status.as_ref().is_some_and(|s| s.running);
    if !running || status_word(reply.status.as_ref()) != Some("working") {
        return Ok(Previous::Ended { running });
    }
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "minutes of a setting: exact in an f64"
    )]
    let turn_seconds = turn as f64 * 60.0;
    let started = last_of(&lock(d.db), d.key, Outcome::Sent)?.unwrap_or(d.now);
    if d.now - started < turn_seconds {
        return Ok(Previous::Going(skip(0, "the previous run is still going")));
    }
    d.rpc.abort(name).await?;
    let run = bare(
        Outcome::Aborted,
        0,
        format!("a run past {turn} min was aborted"),
    );
    record_run(&lock(d.db), d.key, d.now, &run)?;
    Ok(Previous::Going(run))
}

/// After the closed tickets' checks are forgotten: how many notes are open to the sweeper, and those due a check.
fn due_notes(d: &PassDeps<'_>, recheck_seconds: f64) -> Result<(usize, Vec<PinView>), Error> {
    let db = lock(d.db);
    forget_closed(&db, d.key)?;
    let open: Vec<PinView> = Store::new(&db, d.key)
        .list(false)?
        .into_iter()
        .filter(sweepable)
        .collect();
    let mut due_notes = Vec::new();
    for pin in &open {
        if due(&db, d.key, pin, d.now, recheck_seconds)? {
            due_notes.push(pin.clone());
        }
    }
    Ok((open.len(), due_notes))
}

/// Record a failed pass, and pin it for the user unless a failure already was in the window
/// (`sweeper.failure-pin-seconds`).
fn raise_failure(d: &PassDeps<'_>, run: &Run) -> Result<(), Error> {
    let db = lock(d.db);
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of seconds, far below f64's exact range"
    )]
    let window = stored_int(
        &db,
        d.key,
        FAILURE_PIN_EVERY_SETTING,
        FAILURE_PIN_EVERY_SECONDS,
    )? as f64;
    let recent = last_of(&db, d.key, Outcome::Error)?.is_some_and(|ts| d.now - ts < window);
    record_run(&db, d.key, d.now, run)?;
    if recent {
        return Ok(());
    }
    Store::new(&db, d.key).keep_source_pin(
        FAILURE_SOURCE,
        d.now,
        Some(&PinInput {
            title: "The sweeper could not check your notes".to_owned(),
            text: format!("- {}\n- it tries again at its next run", run.detail),
            links: Vec::new(),
            cmd: None,
            level: Level::Medium,
            until: None,
            expires_in: None,
            doc: None,
        }),
    )?;
    Ok(())
}

/// The one line a run reads as on the Roles page.
pub fn summary(run: &Run) -> String {
    match run.outcome {
        Outcome::Sent => format!(
            "{} open, {} handed to the sweeper{}",
            run.open,
            run.sent.len(),
            told_clause(run)
        ),
        Outcome::Skipped => format!("skipped: {}{}", run.detail, told_clause(run)),
        Outcome::Aborted => format!("aborted: {}", run.detail),
        Outcome::Error => format!("error: {}", run.detail),
    }
}

fn told_clause(run: &Run) -> String {
    if run.resolved.is_empty() {
        String::new()
    } else {
        format!(", {} resolved and told", run.resolved.len())
    }
}

/// `sweeper.pass`: payload `{key}`; the run's one-line summary.
pub async fn sweeper_job(p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let key = payload_key(&p);
    let now = deps.clock.now();
    let run = sweeper_pass(&PassDeps {
        db: &deps.db,
        key: &key,
        now,
        notify: deps.notify.as_ref(),
        rpc: deps.rpc.as_ref(),
    })
    .await?;
    crate::store::job_state::mark_end(&lock(&deps.db), &key, JobName::Sweeper, now)?;
    let mut out = Map::new();
    out.insert("summary".to_owned(), Value::from(summary(&run)));
    out.insert(
        "runs".to_owned(),
        serde_json::to_value(recent_runs(&lock(&deps.db), &key, 5)?)?,
    );
    Ok(Value::Object(out))
}

/// The job table of the sweeper: its action, handled by [`sweeper_job`].
pub fn sweeper_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![(job_spec(JobName::Sweeper).action, handler(sweeper_job))]
}

/// The sweeper's cron row: `sweeper-pass`, every five minutes, queuing `sweeper.pass`.
pub fn sweeper_seed() -> CronSeed {
    let spec = job_spec(JobName::Sweeper);
    CronSeed {
        name: spec.cron.to_owned(),
        schedule: spec.schedule.to_owned(),
        action: spec.action.to_owned(),
        args: Map::new(),
    }
}
