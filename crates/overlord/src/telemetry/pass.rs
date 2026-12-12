//! Spans from overlord's own records. Merge slots are mostly changed by `overlord` CLI processes, which run no SDK, and a
//! slot outlives any one process; but each change is a `merge_event` row with an id and a timestamp. overlordd reads the
//! rows written since its last pass and emits one span per ended slot, timed at its records. The cursor starts at the
//! table's current end: a restart never replays history.
//!
//! TS also spans `subject_events` (transitions) and `pipeline_log` (steps); the light ticket model dropped both
//! tables, so only the merge slots remain.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::otel::{AttrValue, Attrs, RecordedEvent, record_merge_slot_duration, record_span};
use crate::daemon::boot::Pass;
use crate::swarm::Swarm;

/// Where the next pass starts reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TelemetryCursor {
    pub merges: i64,
}

/// The kinds that end a merge slot: merged under its call or outside one, closed outside, cancelled, or merged in the
/// train that carried it.
const TERMINAL: [&str; 5] = [
    "merged",
    "merged-outside",
    "merged-in-train",
    "closed-outside",
    "cancelled",
];
/// The kind that starts one: its order, since the slot last ended.
const START: &str = "ordered";

fn table_end(db: &Db, table: &str) -> Result<i64, Error> {
    Ok(db
        .conn()
        .query_row(&format!("SELECT MAX(id) FROM {table}"), [], |r| {
            r.get::<_, Option<i64>>(0)
        })?
        .unwrap_or(0))
}

/// Where a first pass starts: the end of the table now.
pub fn cursor_now(db: &Db) -> Result<TelemetryCursor, Error> {
    Ok(TelemetryCursor {
        merges: table_end(db, "merge_event")?,
    })
}

/// A terminal `merge_event` row.
#[derive(Debug)]
struct EndRow {
    id: i64,
    workspace: String,
    slot_no: i64,
    ts: f64,
    kind: String,
}

/// One `merge.slot` span for a slot's terminal event: from its order since it last ended, every event between as a span
/// event.
fn merge_slot_span(db: &Db, end: &EndRow) -> Result<(), Error> {
    let conn = db.conn();
    let ended_before: i64 = conn.query_row(
        &format!(
            "SELECT COALESCE(MAX(id), 0) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND id<?3
             AND kind IN ({})",
            TERMINAL.map(|k| format!("'{k}'")).join(",")
        ),
        rusqlite::params![end.workspace, end.slot_no, end.id],
        |r| r.get(0),
    )?;
    let start = conn
        .query_row(
            "SELECT id, ts FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND id>?3 AND id<?4 AND kind=?5
             ORDER BY id LIMIT 1",
            rusqlite::params![end.workspace, end.slot_no, ended_before, end.id, START],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
        )
        .optional()?;
    // Ordered before merge_event recorded it.
    let Some((start_id, start_ts)) = start else {
        return Ok(());
    };
    let mut stmt = conn.prepare(
        "SELECT kind, ts FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND id>?3 AND id<?4 ORDER BY id",
    )?;
    let between = stmt
        .query_map(
            rusqlite::params![end.workspace, end.slot_no, start_id, end.id],
            |r| {
                Ok(RecordedEvent {
                    name: r.get(0)?,
                    ts: r.get(1)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let row: Option<(String, String, Option<i64>)> = conn
        .query_row(
            "SELECT slug, repo, pr FROM merge_slot WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![end.workspace, end.slot_no],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let mut attrs: Attrs = vec![
        ("overlord.merge.outcome", AttrValue::Str(end.kind.clone())),
        ("overlord.merge.slot", AttrValue::Int(end.slot_no)),
        ("overlord.workspace", AttrValue::Str(end.workspace.clone())),
    ];
    if let Some((slug, repo, pr)) = row {
        attrs.push(("overlord.ticket.slug", AttrValue::Str(slug)));
        attrs.push(("overlord.merge.repo", AttrValue::Str(repo)));
        if let Some(pr) = pr {
            attrs.push(("overlord.merge.pr", AttrValue::Int(pr)));
        }
    }
    record_span("merge.slot", attrs, start_ts, end.ts, &between);
    record_merge_slot_duration(
        (end.ts - start_ts).max(0.0),
        vec![("overlord.merge.outcome", AttrValue::Str(end.kind.clone()))],
    );
    Ok(())
}

fn merge_slots(db: &Db, after: i64) -> Result<i64, Error> {
    // The end read first, and nothing past it: a row written meanwhile is the next pass's.
    let up_to = table_end(db, "merge_event")?;
    let ends = {
        let mut stmt = db.conn().prepare(
            "SELECT id, workspace, slot_no, ts, kind FROM merge_event
             WHERE id>?1 AND id<=?2 AND kind IN (?3, ?4, ?5, ?6, ?7) ORDER BY id",
        )?;
        stmt.query_map(
            rusqlite::params![
                after,
                up_to,
                TERMINAL[0],
                TERMINAL[1],
                TERMINAL[2],
                TERMINAL[3],
                TERMINAL[4]
            ],
            |r| {
                Ok(EndRow {
                    id: r.get(0)?,
                    workspace: r.get(1)?,
                    slot_no: r.get(2)?,
                    ts: r.get(3)?,
                    kind: r.get(4)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for end in &ends {
        merge_slot_span(db, end)?;
    }
    Ok(after.max(up_to))
}

/// Emit the spans of every row written since `cursor`; returns the cursor for the next pass.
pub fn telemetry_pass(db: &Db, cursor: TelemetryCursor) -> Result<TelemetryCursor, Error> {
    Ok(TelemetryCursor {
        merges: merge_slots(db, cursor.merges)?,
    })
}

/// The boot loop's `telemetry` pass (`telemetryRecords`), set only while telemetry runs: its cursor kept between
/// rounds, the first one starting at the table's end.
#[derive(Debug, Default)]
pub struct TelemetryPass {
    cursor: Option<TelemetryCursor>,
}

impl Pass for TelemetryPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> crate::rpc::backend::BoxFuture<'a, ()> {
        Box::pin(async move {
            let db =
                s.db.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            let from = match self.cursor {
                Some(c) => c,
                None => cursor_now(&db)?,
            };
            self.cursor = Some(telemetry_pass(&db, from)?);
            Ok(())
        })
    }
}
