//! The placements' rows (the `node_placements` and `node_abandoned` tables): what [`super::PlacedSessions`] reloads
//! when the central starts again. A row is written whole each time its placement changes, but for its
//! `events_through`, which [`save_events_through`] writes in batches: a value older than the one in memory only lets a
//! restarted central take again the events a node replays after its last ack, never skip one.

use overlord_core::Error;
use overlord_db::Db;
use overlord_node_proto::NodeId;
use overlord_node_proto::session::SessionStatus;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{AfterStop, Placed, ReviewIncarnation};
use crate::node::offline::{OfflineChoice, ParkReason, Parked};

/// A placement as its row holds it.
pub(super) struct Row {
    pub session: String,
    pub placed: Placed,
}

fn stopping_text(after: AfterStop) -> &'static str {
    match after {
        AfterStop::Forget => "forget",
        AfterStop::Keep => "keep",
    }
}

fn stopping_of(text: &str) -> Result<AfterStop, Error> {
    match text {
        "forget" => Ok(AfterStop::Forget),
        "keep" => Ok(AfterStop::Keep),
        other => Err(Error::internal(format!(
            "node_placements.stopping {other:?}: one of forget or keep"
        ))),
    }
}

fn reason_of(text: &str) -> Result<ParkReason, Error> {
    match text {
        "silent" => Ok(ParkReason::Silent),
        "revoked" => Ok(ParkReason::Revoked),
        other => Err(Error::internal(format!(
            "node_placements.parked_reason {other:?}: one of silent or revoked"
        ))),
    }
}

fn seq_of(value: i64, column: &str) -> Result<u64, Error> {
    u64::try_from(value).map_err(|_| {
        Error::internal(format!(
            "node_placements.{column} {value}: a seq is never negative"
        ))
    })
}

fn seq_value(seq: u64) -> i64 {
    i64::try_from(seq).unwrap_or(i64::MAX)
}

/// Every placement `db` holds, by session.
pub(super) fn placements(db: &Db) -> Result<Vec<Row>, Error> {
    type Raw = (
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        i64,
        Option<f64>,
        Option<String>,
        Option<String>,
        Option<i64>,
    );
    let mut stmt = db.conn().prepare(
        "SELECT session, node, node_name, replica, cwd, label, status, stopping, events_through,
                parked_since, parked_reason, parked_choice, parked_events_through
           FROM node_placements ORDER BY session",
    )?;
    let read = stmt
        .query_map([], |r| {
            Ok::<Raw, rusqlite::Error>((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
                r.get(12)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut rows = Vec::with_capacity(read.len());
    for (
        session,
        node,
        node_name,
        replica,
        cwd,
        label,
        status,
        stopping,
        through,
        since,
        reason,
        choice,
        parked_through,
    ) in read
    {
        let status = status.and_then(|text| match serde_json::from_str::<SessionStatus>(&text) {
            Ok(status) => Some(status),
            Err(e) => {
                tracing::warn!(
                    "nodes: session {session}'s saved status is unreadable ({e}): unknown until its node reports it"
                );
                None
            }
        });
        let parked = match (since, reason, choice, parked_through) {
            (Some(since), Some(reason), Some(choice), Some(parked_through)) => Some(Parked {
                since,
                reason: reason_of(&reason)?,
                choice: OfflineChoice::parse(&choice)?,
                events_through: seq_of(parked_through, "parked_events_through")?,
            }),
            _ => None,
        };
        let events_through = seq_of(through, "events_through")?;
        let mut placed = Placed::new(NodeId(node), &node_name, &replica);
        placed.cwd = cwd;
        placed.label = label;
        placed.status = status;
        placed.stopping = stopping.as_deref().map(stopping_of).transpose()?;
        if placed.stopping.is_some() {
            // Recover routing from fresh status, not review authority or an in-flight ACK.
            placed.review = ReviewIncarnation::Fenced;
        }
        placed.parked = parked;
        placed.events_through = events_through;
        placed.saved_events_through = events_through;
        rows.push(Row { session, placed });
    }
    Ok(rows)
}

/// Write `session`'s row as `placed` stands.
pub(super) fn save(conn: &Connection, session: &str, placed: &Placed) -> Result<(), Error> {
    let status = placed
        .status
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| Error::internal(format!("session {session}'s status: {e}")))?;
    let park = placed.parked.as_ref();
    conn.execute(
        "INSERT OR REPLACE INTO node_placements
           (session, node, node_name, replica, cwd, label, status, stopping, events_through,
            parked_since, parked_reason, parked_choice, parked_events_through)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            session,
            placed.node.0,
            placed.node_name,
            placed.replica,
            placed.cwd,
            placed.label,
            status,
            placed.stopping.map(stopping_text),
            seq_value(placed.events_through),
            park.map(|p| p.since),
            park.map(|p| p.reason.as_str()),
            park.map(|p| p.choice.as_str()),
            park.map(|p| seq_value(p.events_through)),
        ],
    )?;
    Ok(())
}

/// `session` is no longer placed.
pub(super) fn delete(conn: &Connection, session: &str) -> Result<(), Error> {
    conn.execute("DELETE FROM node_placements WHERE session=?", [session])?;
    Ok(())
}

/// Each `(session, events_through)`, written on its row.
pub(super) fn save_events_through(db: &Db, through: &[(String, u64)]) -> Result<(), Error> {
    db.tx(|conn| -> Result<(), Error> {
        let mut stmt =
            conn.prepare("UPDATE node_placements SET events_through=? WHERE session=?")?;
        for (session, seq) in through {
            stmt.execute(params![seq_value(*seq), session])?;
        }
        Ok(())
    })
}

/// Whether `session` is placed and parked, as its row says: what a pass that read the placements earlier checks again
/// inside its own transaction, so a choice made since is not undone.
pub fn is_parked(conn: &Connection, session: &str) -> Result<bool, Error> {
    let parked = conn
        .query_row(
            "SELECT parked_reason IS NOT NULL FROM node_placements WHERE session=?",
            [session],
            |r| r.get::<_, bool>(0),
        )
        .optional()?;
    Ok(parked == Some(true))
}

/// Every session failed while its node slept, with that node.
pub(super) fn abandoned(db: &Db) -> Result<Vec<(String, NodeId)>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT session, node FROM node_abandoned ORDER BY session, node")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, NodeId(r.get(1)?))))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub(super) fn abandon(conn: &Connection, session: &str, node: &NodeId) -> Result<(), Error> {
    conn.execute(
        "INSERT OR IGNORE INTO node_abandoned (session, node) VALUES (?, ?)",
        params![session, node.0],
    )?;
    Ok(())
}

pub(super) fn unabandon(conn: &Connection, session: &str, node: &NodeId) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM node_abandoned WHERE session=? AND node=?",
        params![session, node.0],
    )?;
    Ok(())
}

/// No session failed on `node` is waited for any more: it was revoked.
pub(super) fn unabandon_node(conn: &Connection, node: &NodeId) -> Result<(), Error> {
    conn.execute("DELETE FROM node_abandoned WHERE node=?", [&node.0])?;
    Ok(())
}
