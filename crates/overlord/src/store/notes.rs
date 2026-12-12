//! A session's notes on its ticket (`overlord subject note`, `subject close --note`): what it checked
//! and what it did not, in its own words. Shown on the ticket, mailed to nobody; never parsed, so no word in one
//! changes a ticket.

use overlord_core::Error;
use overlord_core::json::js_trim;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

/// One note, as `subject show` prints it (key order: session, at, text).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub session: String,
    pub at: Option<String>,
    pub text: String,
}

/// Record one note, trimmed; an empty one is refused.
pub fn add_note(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    text: &str,
    now: f64,
) -> Result<Note, Error> {
    let text = js_trim(text);
    if text.is_empty() {
        return Err(Error::refused("the note is empty"));
    }
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES (?, ?, ?, ?, ?)",
            rusqlite::params![key, slug, session, text, now],
        )?;
        let id = db.conn().last_insert_rowid();
        crate::store::history::append(
            db.conn(),
            key,
            slug,
            &overlord_core::ticket_history::note_entry(now, session, text, format!("note:{id}")),
        )
    })?;
    Ok(Note {
        session: session.to_owned(),
        text: text.to_owned(),
        at: iso(Some(now)),
    })
}

/// A ticket's notes, oldest first.
pub fn notes_of(db: &Db, key: &str, slug: &str) -> Result<Vec<Note>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT session, text, ts FROM subject_notes WHERE workspace=? AND slug=? ORDER BY ts, id",
    )?;
    let notes = stmt
        .query_map([key, slug], |r| {
            Ok(Note {
                session: r.get(0)?,
                text: r.get(1)?,
                at: iso(r.get(2)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(notes)
}
