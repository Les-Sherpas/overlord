//! Every audited overlord action, in one row (actor, verb, target, time, client IP, outcome), written even when the
//! action failed: the web's actions, and the CLI verbs and daemon ends that stand for one (a `config set`, a to-do
//! closed, a terminal ended). The table keeps its first name, `web_audit`.

use overlord_core::Error;
use overlord_core::clock::DAY_SECONDS;
use overlord_db::Db;
use rusqlite::params;

/// How many days of web actions are kept. Long enough to answer "who did what" for a season, and the table grows
/// ~1 700 rows a day, so this bounds it at ~150 000 rows (~11 MB) instead of growing with the daemon's uptime.
pub const AUDIT_DAYS: f64 = 90.0;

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

/// Drop the audit rows older than [`AUDIT_DAYS`], returning how many went. The `web_audit_ts` index makes this a
/// range delete; nothing reads the table by anything but `id` (the panel reads the newest rows), so no other index is
/// needed.
pub fn prune(db: &Db, now: f64) -> Result<usize, Error> {
    Ok(db.conn().execute(
        "DELETE FROM web_audit WHERE ts < ?",
        [now - AUDIT_DAYS * DAY_SECONDS],
    )?)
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
