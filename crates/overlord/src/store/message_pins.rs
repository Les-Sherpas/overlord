//! The chat messages the user pinned: one row per (session, entry key), the text kept as it was said so the pin reads
//! after the transcript scrolls away or the session ends.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{Row, params};
use serde::Serialize;
use utoipa::ToSchema;

use crate::digest::random_bytes;
use crate::lavish::store::base32;

/// The longest text a pin keeps, in characters.
pub const TEXT_CAP: usize = 4000;

/// A pinned message.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct MessagePin {
    pub id: String,
    pub session: String,
    /// The transcript's key of the message, the same live and persisted.
    pub entry_key: String,
    /// `user` for the user's own message, else the session's name.
    pub author: String,
    /// When it was said, epoch milliseconds, as the panel read it; null when the transcript gave none.
    #[schema(required = true)]
    pub said_ts: Option<f64>,
    /// The message's text, cut at 4000 characters.
    pub text: String,
    /// The lens the message carried, if any.
    #[schema(required = true)]
    pub lens_id: Option<String>,
    /// When it was pinned, epoch seconds.
    pub pinned_ts: f64,
}

/// What a pin is made of.
#[derive(Debug, Clone)]
pub struct NewMessagePin {
    pub session: String,
    pub entry_key: String,
    pub author: String,
    pub said_ts: Option<f64>,
    pub text: String,
    pub lens_id: Option<String>,
    pub pinned_ts: f64,
}

const COLUMNS: &str = "id, session, entry_key, author, said_ts, text, lens_id, pinned_ts";

fn read(row: &Row<'_>) -> rusqlite::Result<MessagePin> {
    Ok(MessagePin {
        id: row.get(0)?,
        session: row.get(1)?,
        entry_key: row.get(2)?,
        author: row.get(3)?,
        said_ts: row.get(4)?,
        text: row.get(5)?,
        lens_id: row.get(6)?,
        pinned_ts: row.get(7)?,
    })
}

fn capped(text: &str) -> &str {
    match text.char_indices().nth(TEXT_CAP) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

/// Pins the message; one already pinned under the same (session, entry key) is returned as it is.
pub fn pin(db: &Db, key: &str, new: &NewMessagePin) -> Result<MessagePin, Error> {
    let id = format!("mp-{}", base32(&random_bytes(5)?));
    let conn = db.conn();
    conn.execute(
        "INSERT INTO message_pins (workspace, id, session, entry_key, author, said_ts, text, lens_id, pinned_ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (workspace, session, entry_key) DO NOTHING",
        params![
            key,
            id,
            new.session,
            new.entry_key,
            new.author,
            new.said_ts,
            capped(&new.text),
            new.lens_id,
            new.pinned_ts
        ],
    )?;
    Ok(conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM message_pins WHERE workspace = ?1 AND session = ?2 AND entry_key = ?3"
        ),
        params![key, new.session, new.entry_key],
        read,
    )?)
}

/// Removes pin `id`; whether there was one.
pub fn unpin(db: &Db, key: &str, id: &str) -> Result<bool, Error> {
    let removed = db.conn().execute(
        "DELETE FROM message_pins WHERE workspace = ?1 AND id = ?2",
        [key, id],
    )?;
    Ok(removed > 0)
}

/// The workspace's pins, newest pinned first.
pub fn all(db: &Db, key: &str) -> Result<Vec<MessagePin>, Error> {
    let conn = db.conn();
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM message_pins WHERE workspace = ?1 ORDER BY pinned_ts DESC, id DESC"
    ))?;
    let rows = statement.query_map([key], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::capped;

    #[test]
    fn capped_cuts_at_a_character_boundary() {
        let long = "é".repeat(super::TEXT_CAP + 5);
        assert_eq!(capped(&long).chars().count(), super::TEXT_CAP);
        assert_eq!(capped("short"), "short");
    }
}
