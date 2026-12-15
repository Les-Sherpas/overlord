//! Whether a web session still stands, for what outlives one request and is not an HTTP concern: a capability URL
//! (`crate::capability`) and an event stream hold a session's id and ask again later. The rows and their ceremonies are
//! `crate::api::auth::sessions`'.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

/// No session outlives this, however often it is used.
pub const ABSOLUTE_SECONDS: f64 = 7.0 * 24.0 * 60.0 * 60.0;

/// The session a long-lived request opened with, followed through its rotations: its current id, or `None` once
/// revoked or expired. Reads only.
pub fn live_session(db: &Db, id: &str, now: f64) -> Result<Option<String>, Error> {
    let found: Option<(String, f64, f64)> = db
        .conn()
        .query_row(
            "SELECT id, expires_ts, created_ts FROM web_sessions WHERE id = ? OR prev_id = ?",
            params![id, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(found.and_then(|(id, expires, created)| {
        (expires > now && now - created <= ABSOLUTE_SECONDS).then_some(id)
    }))
}
