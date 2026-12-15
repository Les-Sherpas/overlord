//! The observable gauges, read from the database once per metric export: subjects by state,
//! jobs by status, sessions by workspace. Registered only while telemetry runs.
//!
//! TS reads all three in one batch callback; the Rust SDK has none, so each gauge reads its own rows, on its own
//! [`DbReader`] call.

use std::sync::Arc;

use opentelemetry::KeyValue;
use opentelemetry::metrics::AsyncInstrument;
use overlord_core::Error;
use overlord_core::clock::Clock;
use overlord_db::Db;

use super::attributes::{JOB_STATUS, SUBJECT_STATE, WORKSPACE};
use super::otel::{DIAG, with_meter};
use crate::jobs::queue::stats;
use crate::store::sessions::{ListOptions, list_sessions};
use crate::store::workspaces::list_workspaces;

/// Runs `fn` on a connection: overlordd opens one per read, a test hands its fixture.
pub type DbReader =
    Arc<dyn Fn(&mut dyn FnMut(&Db) -> Result<(), Error>) -> Result<(), Error> + Send + Sync>;

type Observe<'a> = &'a dyn AsyncInstrument<i64>;

fn observe_all(
    read: &DbReader,
    what: &str,
    f: impl Fn(&Db, Observe<'_>) -> Result<(), Error>,
    o: Observe<'_>,
) {
    if let Err(e) = read(&mut |db| f(db, o)) {
        tracing::warn!(target: DIAG, "otel warn: overlord gauges: {what}: {}", e.message());
    }
}

fn subjects(db: &Db, o: Observe<'_>) -> Result<(), Error> {
    // The light ticket model has no `state` column: a ticket is open until its `closed_ts` (`swarm::table`'s words).
    let mut stmt = db.conn().prepare(
        "SELECT workspace, CASE WHEN closed_ts IS NULL THEN 'open' ELSE 'closed' END AS state, COUNT(*) AS n
         FROM subjects GROUP BY workspace, state",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (workspace, state, n) in rows {
        o.observe(
            n,
            &[
                KeyValue::new(WORKSPACE, workspace),
                KeyValue::new(SUBJECT_STATE, state),
            ],
        );
    }
    Ok(())
}

fn jobs(db: &Db, o: Observe<'_>) -> Result<(), Error> {
    let s = stats(db)?;
    let n = |k: &str| s.get(k).and_then(serde_json::Value::as_i64).unwrap_or(0);
    let status = |v: &'static str| [KeyValue::new(JOB_STATUS, v)];
    o.observe(n("queued") - n("pending"), &status("queued"));
    o.observe(n("pending"), &status("pending"));
    o.observe(n("dead"), &status("dead"));
    Ok(())
}

fn sessions(db: &Db, now: f64, o: Observe<'_>) -> Result<(), Error> {
    for workspace in list_workspaces(db)? {
        let n = list_sessions(db, &workspace.key, now, ListOptions::default())?.len();
        o.observe(
            i64::try_from(n).unwrap_or(i64::MAX),
            &[KeyValue::new(WORKSPACE, workspace.key)],
        );
    }
    Ok(())
}

/// `registerGauges`: the three gauges on the running SDK's meter; nothing while telemetry is off. The sessions gauge
/// counts the sessions live at `clock`'s now.
pub fn register_gauges(read: &DbReader, clock: &Arc<dyn Clock>) {
    with_meter(|meter| {
        let (r1, r2, r3) = (Arc::clone(read), Arc::clone(read), Arc::clone(read));
        let clock = Arc::clone(clock);
        let by_state = meter
            .i64_observable_gauge("overlord.subjects")
            .with_description("Subjects by workspace and state.")
            .with_unit("{subject}")
            .with_callback(move |o| observe_all(&r1, "subjects", subjects, o))
            .build();
        let queue = meter
            .i64_observable_gauge("overlord.jobs.queued")
            .with_description(
                "overlordd's job queue: queued (unclaimed), pending (claimed, running or retrying), dead.",
            )
            .with_unit("{job}")
            .with_callback(move |o| observe_all(&r2, "jobs", jobs, o))
            .build();
        let live = meter
            .i64_observable_gauge("overlord.sessions")
            .with_description("Live sessions by workspace.")
            .with_unit("{session}")
            .with_callback(move |o| {
                observe_all(&r3, "sessions", |db, o| sessions(db, clock.now(), o), o);
            })
            .build();
        vec![Box::new(by_state), Box::new(queue), Box::new(live)]
    });
}
