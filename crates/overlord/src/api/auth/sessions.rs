//! Server-side sessions, a row per login, 12 h, extended on use, the id rotated once half
//! old, revocable singly and all at once. The cookie carries the id's preimage; the row keeps only its hash.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{base64url, same_bytes};
use crate::digest::{random_bytes, sha256_hex};

/// A login's server-side record.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub subject: String,
    pub csrf: String,
    pub created_ts: f64,
    pub expires_ts: f64,
    /// The id was minted at this time; a cookie is reissued once the id is half its life old.
    pub minted_ts: f64,
}

/// 12 h: a session's life, extended on use.
pub const SESSION_SECONDS: f64 = 12.0 * 60.0 * 60.0;
/// No session outlives this, however often it is used.
pub const ABSOLUTE_SECONDS: f64 = 7.0 * 24.0 * 60.0 * 60.0;
/// After a rotation the previous id keeps working this long.
const GRACE_SECONDS: f64 = 60.0;

fn hash(cookie: &str) -> String {
    sha256_hex(cookie.as_bytes())
}

fn fresh_secret() -> Result<String, Error> {
    Ok(base64url(&random_bytes(32)?))
}

/// A fresh login: the cookie value the browser gets, and the row behind it.
pub fn create_session(db: &Db, subject: &str, now: f64) -> Result<(String, Session), Error> {
    let cookie = fresh_secret()?;
    let id = hash(&cookie);
    let csrf = fresh_secret()?;
    db.conn().execute(
        "INSERT INTO web_sessions (id, subject, csrf, created_ts, expires_ts, minted_ts, prev_id, prev_until) VALUES (?, ?, ?, ?, ?, ?, NULL, NULL)",
        params![id, subject, csrf, now, now + SESSION_SECONDS, now],
    )?;
    Ok((
        cookie,
        Session {
            id,
            subject: subject.to_owned(),
            csrf,
            created_ts: now,
            expires_ts: now + SESSION_SECONDS,
            minted_ts: now,
        },
    ))
}

/// A session found behind a cookie, and the rotated cookie when the id turned.
#[derive(Debug, Clone, PartialEq)]
pub struct Used {
    pub session: Session,
    pub rotated: Option<String>,
}

/// The session behind a cookie, or `None` when unknown, expired or revoked; rotated (the row updated) once half old.
pub fn session_for(db: &Db, cookie: &str, now: f64) -> Result<Option<Used>, Error> {
    let id = hash(cookie);
    let found = db
        .conn()
        .query_row(
            "SELECT id, subject, csrf, created_ts, expires_ts, minted_ts FROM web_sessions WHERE id = ? OR (prev_id = ? AND prev_until >= ?)",
            params![id, id, now],
            |r| {
                Ok(Session {
                    id: r.get(0)?,
                    subject: r.get(1)?,
                    csrf: r.get(2)?,
                    created_ts: r.get(3)?,
                    expires_ts: r.get(4)?,
                    minted_ts: r.get(5)?,
                })
            },
        )
        .optional()?;
    let Some(session) = found else {
        return Ok(None);
    };
    let current = session.id.clone();
    if session.expires_ts <= now || now - session.created_ts > ABSOLUTE_SECONDS {
        db.conn()
            .execute("DELETE FROM web_sessions WHERE id = ?", params![current])?;
        return Ok(None);
    }
    if now - session.minted_ts < SESSION_SECONDS / 2.0 {
        db.conn().execute(
            "UPDATE web_sessions SET expires_ts = ? WHERE id = ?",
            params![now + SESSION_SECONDS, current],
        )?;
        return Ok(Some(Used {
            session: Session {
                expires_ts: now + SESSION_SECONDS,
                ..session
            },
            rotated: None,
        }));
    }
    let next = fresh_secret()?;
    let next_id = hash(&next);
    db.conn().execute(
        "UPDATE web_sessions SET prev_id = ?, prev_until = ?, id = ?, expires_ts = ?, minted_ts = ? WHERE id = ?",
        params![current, now + GRACE_SECONDS, next_id, now + SESSION_SECONDS, now, current],
    )?;
    Ok(Some(Used {
        session: Session {
            expires_ts: now + SESSION_SECONDS,
            id: next_id,
            minted_ts: now,
            ..session
        },
        rotated: Some(next),
    }))
}

/// Drop rows past their life, and a grace older than its deadline; called on a login.
pub fn sweep_sessions(db: &Db, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM web_sessions WHERE expires_ts <= ? OR created_ts < ?",
        params![now, now - ABSOLUTE_SECONDS],
    )?;
    db.conn().execute(
        "UPDATE web_sessions SET prev_id = NULL, prev_until = NULL WHERE prev_until < ?",
        params![now],
    )?;
    Ok(())
}

/// Drop every session of a subject, answering how many.
pub fn revoke_all(db: &Db, subject: &str) -> Result<usize, Error> {
    Ok(db.conn().execute(
        "DELETE FROM web_sessions WHERE subject = ?",
        params![subject],
    )?)
}

/// How many session rows stand.
pub fn session_count(db: &Db) -> Result<i64, Error> {
    Ok(db
        .conn()
        .query_row("SELECT count(*) FROM web_sessions", [], |r| r.get(0))?)
}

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

/// Two secrets equal, compared in constant time over their UTF-8 bytes.
pub fn same_token(given: &str, want: &str) -> bool {
    same_bytes(given.as_bytes(), want.as_bytes())
}

/// The CSRF header the request carries is the session's.
pub fn csrf_ok(session: &Session, header: Option<&str>) -> bool {
    header.is_some_and(|h| same_token(h, &session.csrf))
}
