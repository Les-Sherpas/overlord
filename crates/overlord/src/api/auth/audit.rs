//! Every web action, in one row (actor, verb, target, time, client IP, outcome), written
//! even when the action failed.

use overlord_db::Db;
use rusqlite::params;

/// One `web_audit` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub subject: Option<String>,
    pub verb: String,
    pub target: Option<String>,
    pub ip: Option<String>,
    /// `ok`, `refused` or `error`.
    pub outcome: &'static str,
    pub detail: Option<String>,
}

/// Write one row; never fails the request that caused it (a full disk loses a row, not the answer, and a warning).
pub fn audit(db: &Db, entry: &AuditEntry, now: f64) {
    let written = db.conn().execute(
        "INSERT INTO web_audit (ts, subject, verb, target, ip, outcome, detail) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![
            now,
            entry.subject,
            entry.verb,
            entry.target,
            entry.ip,
            entry.outcome,
            entry.detail
        ],
    );
    if let Err(e) = written {
        tracing::warn!(
            "web audit: {} {} row not written: {e}",
            entry.verb,
            entry.outcome
        );
    }
}
