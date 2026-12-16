//! The dashboard's card layout: one JSON document per workspace, written by the web app (each card's cell and size
//! keyed by its ref). The server keeps it as given; the web app repairs overlaps when it reads one.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

/// The workspace's stored layout JSON, or none before the user first moved a card.
pub fn read(db: &Db, workspace: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT cards FROM dashboard_layout WHERE workspace = ?1",
            [workspace],
            |row| row.get(0),
        )
        .optional()?)
}

/// Replaces the workspace's layout with `cards`.
pub fn write(db: &Db, workspace: &str, cards: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO dashboard_layout (workspace, cards, set_ts) VALUES (?1, ?2, ?3)
         ON CONFLICT (workspace) DO UPDATE SET cards = excluded.cards, set_ts = excluded.set_ts",
        rusqlite::params![workspace, cards, now],
    )?;
    Ok(())
}
