//! What the sweeper checked and when (`sweeper_checks`: one row per note) and each pass's record (`sweeper_runs`).

use overlord_core::Error;
use overlord_core::json::stringify;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;
use serde_json::{Value, json};

use crate::digest::sha256_hex;
use crate::pins::PinView;

/// The most run records kept per workspace.
pub const RUNS_KEPT: i64 = 200;

/// What a note's check depends on: its words, command, links, level, end and kind. A rewrite that changes any of them is a
/// new question for the sweeper; the clock moving is not.
pub fn fingerprint(pin: &PinView) -> String {
    let until = pin.until.as_ref().map_or_else(String::new, |u| {
        format!("{}:{}", u.kind.as_str(), u.reference)
    });
    let parts = json!([
        pin.title,
        pin.text,
        pin.cmd,
        pin.level.as_str(),
        pin.links,
        until,
        pin.keep_kind
    ]);
    sha256_hex(stringify(&parts).as_bytes())
}

/// Whether the sweeper should look at `pin` now: never checked, changed since, or last checked `recheck_seconds` ago or
/// more.
pub fn due(
    db: &Db,
    key: &str,
    pin: &PinView,
    now: f64,
    recheck_seconds: f64,
) -> Result<bool, Error> {
    let last: Option<(String, f64)> = db
        .conn()
        .query_row(
            "SELECT fingerprint, checked_ts FROM sweeper_checks WHERE workspace=? AND pin_id=?",
            [key, pin.id.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match last {
        None => true,
        Some((fingerprint_then, checked)) => {
            fingerprint_then != fingerprint(pin) || now - checked >= recheck_seconds
        }
    })
}

/// Record that `pin` was handed to the sweeper at `now`; the checks of notes no longer open are dropped.
pub fn mark_checked(db: &Db, key: &str, pin: &PinView, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO sweeper_checks (workspace, pin_id, fingerprint, checked_ts) VALUES (?, ?, ?, ?)
         ON CONFLICT (workspace, pin_id) DO UPDATE SET fingerprint=excluded.fingerprint, checked_ts=excluded.checked_ts",
        rusqlite::params![key, pin.id, fingerprint(pin), now],
    )?;
    Ok(())
}

/// Drop the checks of notes that are no longer open.
pub fn forget_closed(db: &Db, key: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM sweeper_checks WHERE workspace=?1
           AND pin_id NOT IN (SELECT id FROM pins WHERE workspace=?1 AND done_ts IS NULL)",
        [key],
    )?;
    Ok(())
}

/// One recorded pass as the status prints it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct PassView {
    #[schema(required = true)]
    pub at: Option<String>,
    pub outcome: Outcome,
    pub open: i64,
    /// The notes handed to the sweeper, by id.
    pub sent: Vec<String>,
    /// The notes resolved, by id.
    pub resolved: Vec<String>,
    pub detail: String,
}

/// How a pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Notes were handed to the sweeper.
    Sent,
    /// Nothing to do, and why.
    Skipped,
    /// A run past its time cap was aborted.
    Aborted,
    /// The pass failed.
    Error,
}

impl Outcome {
    /// The outcome a stored row names.
    fn parse(name: &str) -> Result<Outcome, Error> {
        [
            Outcome::Sent,
            Outcome::Skipped,
            Outcome::Aborted,
            Outcome::Error,
        ]
        .into_iter()
        .find(|o| o.name() == name)
        .ok_or_else(|| Error::internal(format!("no sweeper outcome named {name:?}")))
    }

    pub const fn name(self) -> &'static str {
        match self {
            Outcome::Sent => "sent",
            Outcome::Skipped => "skipped",
            Outcome::Aborted => "aborted",
            Outcome::Error => "error",
        }
    }
}

/// One pass's record: the open notes seen, the ones handed over, the ones resolved and told, and why it did what it did.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub outcome: Outcome,
    pub open: usize,
    pub sent: Vec<String>,
    pub resolved: Vec<String>,
    pub detail: String,
}

/// Record a pass. A skip identical to the one before it only moves that one's time: an idle sweeper writes one row, not
/// one per tick.
pub fn record_run(db: &Db, key: &str, now: f64, run: &Run) -> Result<(), Error> {
    let sent = stringify(&Value::from(run.sent.clone()));
    let resolved = stringify(&Value::from(run.resolved.clone()));
    let open = i64::try_from(run.open).unwrap_or(i64::MAX);
    if run.outcome == Outcome::Skipped {
        let same = db.conn().execute(
            "UPDATE sweeper_runs SET ts=?1 WHERE id=(SELECT id FROM sweeper_runs WHERE workspace=?2 ORDER BY id DESC LIMIT 1)
               AND outcome='skipped' AND open=?3 AND sent=?4 AND resolved=?5 AND detail=?6",
            rusqlite::params![now, key, open, sent, resolved, run.detail],
        )?;
        if same > 0 {
            return Ok(());
        }
    }
    db.conn().execute(
        "INSERT INTO sweeper_runs (workspace, ts, outcome, open, sent, resolved, detail) VALUES (?, ?, ?, ?, ?, ?, ?)",
        rusqlite::params![key, now, run.outcome.name(), open, sent, resolved, run.detail],
    )?;
    db.conn().execute(
        "DELETE FROM sweeper_runs WHERE workspace=?1
           AND id NOT IN (SELECT id FROM sweeper_runs WHERE workspace=?1 ORDER BY id DESC LIMIT ?2)",
        rusqlite::params![key, RUNS_KEPT],
    )?;
    Ok(())
}

/// When the last pass of `outcome` ran; none before the first.
pub fn last_of(db: &Db, key: &str, outcome: Outcome) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT ts FROM sweeper_runs WHERE workspace=? AND outcome=? ORDER BY id DESC LIMIT 1",
            rusqlite::params![key, outcome.name()],
            |r| r.get(0),
        )
        .optional()?)
}

/// The latest `limit` passes, newest first, as the status prints them.
pub fn recent_runs(db: &Db, key: &str, limit: usize) -> Result<Vec<PassView>, Error> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = db.conn().prepare(
        "SELECT ts, outcome, open, sent, resolved, detail FROM sweeper_runs WHERE workspace=? ORDER BY id DESC LIMIT ?",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![key, limit], |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(ts, outcome, open, sent, resolved, detail)| {
            Ok(PassView {
                at: iso(Some(ts)),
                outcome: Outcome::parse(&outcome)?,
                open,
                sent: serde_json::from_str(&sent)?,
                resolved: serde_json::from_str(&resolved)?,
                detail,
            })
        })
        .collect()
}
