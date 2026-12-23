//! A workspace's stored settings (the `settings` table). Each reader passes its own code default,
//! so this module imports none of them and every module that reads a setting may import it without a cycle.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::json::js_integer;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use crate::session_files::session::SessionModel;

pub(crate) fn value_of(db: &Db, key: &str, id: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT value FROM settings WHERE workspace=? AND id=?",
            [key, id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The stored whole number for `id`, else `fallback`; a row that no longer parses reads as the default too.
pub fn stored_int(db: &Db, key: &str, id: &str, fallback: i64) -> Result<i64, Error> {
    Ok(value_of(db, key, id)?
        .and_then(|v| js_integer(&v))
        .unwrap_or(fallback))
}

/// [`stored_int`] for a whole number of seconds, as the `f64` every clock here compares against.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a stored number of seconds, far below f64's exact range (2^53)"
)]
pub fn stored_seconds(db: &Db, key: &str, id: &str, fallback: i64) -> Result<f64, Error> {
    Ok(stored_int(db, key, id, fallback)? as f64)
}

/// [`stored_int`] for a whole number of minutes, in seconds as the `f64` every clock here compares against.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a stored number of minutes, far below f64's exact range (2^53)"
)]
pub fn stored_minutes(db: &Db, key: &str, id: &str, fallback: i64) -> Result<f64, Error> {
    Ok(stored_int(db, key, id, fallback)? as f64 * 60.0)
}

/// The stored value for `id` when it is one of `choices`, else `fallback`: a row no longer valid reads as the default.
pub fn stored_choice<'c>(
    db: &Db,
    key: &str,
    id: &str,
    choices: &[&'c str],
    fallback: &'c str,
) -> Result<&'c str, Error> {
    let value = value_of(db, key, id)?;
    Ok(choices
        .iter()
        .copied()
        .find(|choice| value.as_deref() == Some(*choice))
        .unwrap_or(fallback))
}

/// Every stored `<prefix>*` row, by id.
pub fn stored_with_prefix(
    db: &Db,
    key: &str,
    prefix: &str,
) -> Result<BTreeMap<String, String>, Error> {
    // TS passes `prefix.length`, UTF-16 units, to SQLite's `substr`.
    let length = i64::try_from(prefix.encode_utf16().count()).unwrap_or(i64::MAX);
    let mut stmt = db
        .conn()
        .prepare("SELECT id, value FROM settings WHERE workspace=? AND substr(id, 1, ?)=?")?;
    let rows = stmt
        .query_map(rusqlite::params![key, length, prefix], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
    Ok(rows)
}

/// Drop `id`'s row, so its reader falls back to its code default.
pub fn forget_value(db: &Db, key: &str, id: &str) -> Result<(), Error> {
    db.conn()
        .execute("DELETE FROM settings WHERE workspace=? AND id=?", [key, id])?;
    Ok(())
}

/// A model setting's compatible text and the exact pair, when a picker supplied one.
#[derive(Debug)]
pub(crate) struct ModelValue {
    pub value: String,
    pub choice: Option<SessionModel>,
}

pub(crate) fn model_value_of(db: &Db, key: &str, id: &str) -> Result<Option<ModelValue>, Error> {
    let row: Option<(String, Option<String>)> = db
        .conn()
        .query_row(
            "SELECT value, model_choice FROM settings WHERE workspace=? AND id=?",
            [key, id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    row.map(|(value, choice)| {
        let choice = choice.as_deref().map(serde_json::from_str).transpose()?;
        Ok(ModelValue { value, choice })
    })
    .transpose()
}

pub fn store_value(db: &Db, key: &str, id: &str, value: &str, now: f64) -> Result<(), Error> {
    store_value_with_choice(db, key, id, value, now, None)
}

/// Atomically replace a setting and any exact pair; a legacy write clears the pair.
pub(crate) fn store_value_with_choice(
    db: &Db,
    key: &str,
    id: &str,
    value: &str,
    now: f64,
    choice: Option<&SessionModel>,
) -> Result<(), Error> {
    let choice = choice.map(serde_json::to_string).transpose()?;
    db.conn().execute(
        "INSERT INTO settings (workspace, id, value, updated_ts, model_choice) VALUES (?,?,?,?,?)
         ON CONFLICT(workspace, id) DO UPDATE SET value=excluded.value, updated_ts=excluded.updated_ts,
             model_choice=excluded.model_choice",
        rusqlite::params![key, id, value, now, choice],
    )?;
    Ok(())
}

/// Whether `id` has a row: the inventory says "stored" or "default" beside the value.
pub fn is_stored(db: &Db, key: &str, id: &str) -> Result<bool, Error> {
    Ok(value_of(db, key, id)?.is_some())
}

/// The stored text for `id`, else `fallback`; the reader owns validating it.
pub fn stored_text(db: &Db, key: &str, id: &str, fallback: &str) -> Result<String, Error> {
    Ok(value_of(db, key, id)?.unwrap_or_else(|| fallback.to_owned()))
}
