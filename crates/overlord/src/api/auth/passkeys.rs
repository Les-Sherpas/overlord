//! The registered passkeys, one `web_passkeys` row per credential, keyed by its id and owned by a subject: the
//! webauthn-rs `Passkey` as JSON, the user handle it was registered under, and the last signature counter a login
//! showed.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};
use webauthn_rs::prelude::{Passkey, Uuid};

use super::passkey::{credential_key, subject_user_handle};

/// One stored credential.
#[derive(Debug, Clone)]
pub struct Credential {
    pub id: String,
    pub passkey: Passkey,
    pub sign_count: u32,
    pub created_ts: f64,
}

fn credential(r: &Row<'_>) -> rusqlite::Result<Credential> {
    let column = r.as_ref().column_index("passkey")?;
    let text: String = r.get(column)?;
    let passkey = serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Credential {
        id: r.get("id")?,
        passkey,
        sign_count: r.get("sign_count")?,
        created_ts: r.get("created_ts")?,
    })
}

fn passkey_text(passkey: &Passkey) -> Result<String, Error> {
    serde_json::to_string(passkey).map_err(|e| Error::internal(format!("passkey: {e}")))
}

/// Every passkey, whoever owns it; fails when the table cannot be read.
pub fn passkey_count(db: &Db) -> Result<i64, Error> {
    Ok(db
        .conn()
        .query_row("SELECT count(*) AS n FROM web_passkeys", [], |r| r.get(0))?)
}

/// Whether a credential id is registered already, to any subject.
pub fn credential_taken(db: &Db, id: &str) -> Result<bool, Error> {
    let n: i64 = db.conn().query_row(
        "SELECT count(*) AS n FROM web_passkeys WHERE id = ?",
        params![id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// The credentials a login of `subject` may use, oldest first.
pub fn passkeys_of(db: &Db, subject: &str) -> Result<Vec<Credential>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT * FROM web_passkeys WHERE subject = ? ORDER BY created_ts, id")?;
    let rows = stmt.query_map(params![subject], credential)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn credential_of(db: &Db, id: &str, subject: &str) -> Result<Option<Credential>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT * FROM web_passkeys WHERE id = ? AND subject = ?",
            params![id, subject],
            credential,
        )
        .optional()?)
}

/// The user handle a new passkey of `subject` is registered under: the one its passkeys already carry, so the
/// authenticator sees one account, else the subject's own. A row stored before schema step 86 that kept its subject
/// carries none: its handle is its subject's.
pub fn user_handle_of(db: &Db, subject: &str) -> Result<Uuid, Error> {
    let stored: Option<String> = db
        .conn()
        .query_row(
            "SELECT user_handle FROM web_passkeys WHERE subject = ? AND user_handle IS NOT NULL
              ORDER BY created_ts, id LIMIT 1",
            params![subject],
            |r| r.get(0),
        )
        .optional()?;
    match stored {
        Some(text) => Uuid::parse_str(&text).map_err(|e| {
            Error::internal(format!(
                "web_passkeys.user_handle {text:?} of {subject} is not a UUID: {e}"
            ))
        }),
        None => Ok(subject_user_handle(subject)),
    }
}

/// Store a passkey just registered under `user_handle`; its id is its credential id.
pub fn add_passkey(
    db: &Db,
    subject: &str,
    user_handle: Uuid,
    passkey: &Passkey,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO web_passkeys (id, subject, user_handle, passkey, sign_count, created_ts) VALUES (?, ?, ?, ?, 0, ?)",
        params![
            credential_key(passkey),
            subject,
            user_handle.to_string(),
            passkey_text(passkey)?,
            now
        ],
    )?;
    Ok(())
}

/// Write back a passkey a login updated, and the counter it showed.
pub fn update_passkey(db: &Db, id: &str, passkey: &Passkey, sign_count: u32) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE web_passkeys SET passkey = ?, sign_count = ? WHERE id = ?",
        params![passkey_text(passkey)?, sign_count, id],
    )?;
    Ok(())
}

/// Delete one of `subject`'s credentials, answering how many rows went.
pub fn remove_passkey(db: &Db, id: &str, subject: &str) -> Result<usize, Error> {
    Ok(db.conn().execute(
        "DELETE FROM web_passkeys WHERE id = ? AND subject = ?",
        params![id, subject],
    )?)
}
