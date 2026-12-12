//! What a plugin keeps (README section 4, `storage.*`): JSON values by key, per plugin and per workspace, in the
//! `plugin_storage` table. A plugin reads and writes only its own rows, since the route takes its id from the grant it was
//! authorized under, never from the frame. The keys and values of one plugin in one workspace hold at most [`QUOTA_BYTES`].

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::Value;

/// The most bytes (each key's and each value's JSON text, summed) one plugin keeps in one workspace: 1 MiB.
pub const QUOTA_BYTES: u64 = 1024 * 1024;

/// The longest key, in bytes.
pub const KEY_MAX: usize = 256;

/// A key as it is stored, and its value's size.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredKey {
    pub key: String,
    /// The key's and the value's bytes, as the quota counts them.
    pub bytes: u64,
    pub updated_ts: f64,
}

/// Why a write was refused.
#[derive(Debug)]
pub enum StorageError {
    /// The key is empty, longer than [`KEY_MAX`] bytes, or holds a control character.
    BadKey(String),
    /// The write would take the plugin past [`QUOTA_BYTES`] in this workspace.
    OverQuota {
        would_hold: u64,
    },
    Db(Error),
}

impl From<Error> for StorageError {
    fn from(e: Error) -> StorageError {
        StorageError::Db(e)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> StorageError {
        StorageError::Db(e.into())
    }
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::BadKey(key) => write!(
                f,
                "storage key `{key}` is not 1 to {KEY_MAX} bytes without control characters"
            ),
            StorageError::OverQuota { would_hold } => write!(
                f,
                "the write would hold {would_hold} bytes, over the plugin's storage limit of {QUOTA_BYTES} bytes (1 MiB) in this workspace: delete keys or store less"
            ),
            StorageError::Db(e) => write!(f, "{e}"),
        }
    }
}

fn checked_key(key: &str) -> Result<(), StorageError> {
    if key.is_empty() || key.len() > KEY_MAX || key.chars().any(char::is_control) {
        return Err(StorageError::BadKey(key.to_owned()));
    }
    Ok(())
}

fn byte_count(key: &str, text: &str) -> u64 {
    u64::try_from(key.len() + text.len()).unwrap_or(u64::MAX)
}

/// The bytes `plugin_id` holds in `workspace`.
pub fn used(db: &Db, workspace: &str, plugin_id: &str) -> Result<u64, Error> {
    let used: i64 = db.conn().query_row(
        "SELECT COALESCE(SUM(length(CAST(key AS BLOB)) + length(CAST(value AS BLOB))), 0)
         FROM plugin_storage WHERE workspace = ?1 AND plugin_id = ?2",
        [workspace, plugin_id],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(used).unwrap_or(0))
}

/// `key`'s value, when `plugin_id` stored one in `workspace`.
pub fn get(db: &Db, workspace: &str, plugin_id: &str, key: &str) -> Result<Option<Value>, Error> {
    let text: Option<String> = db
        .conn()
        .query_row(
            "SELECT value FROM plugin_storage WHERE workspace = ?1 AND plugin_id = ?2 AND key = ?3",
            [workspace, plugin_id, key],
            |row| row.get(0),
        )
        .optional()?;
    text.map(|t| serde_json::from_str(&t).map_err(Error::internal))
        .transpose()
}

/// Stores `value` under `key`, replacing what was there, unless the plugin would then hold more than [`QUOTA_BYTES`] in
/// `workspace`. Answers the bytes it holds after the write.
pub fn set(
    db: &Db,
    workspace: &str,
    plugin_id: &str,
    key: &str,
    value: &Value,
    now: f64,
) -> Result<u64, StorageError> {
    checked_key(key)?;
    let text = serde_json::to_string(value).map_err(Error::internal)?;
    db.tx(|conn| {
        let others: i64 = conn.query_row(
            "SELECT COALESCE(SUM(length(CAST(key AS BLOB)) + length(CAST(value AS BLOB))), 0)
             FROM plugin_storage WHERE workspace = ?1 AND plugin_id = ?2 AND key <> ?3",
            [workspace, plugin_id, key],
            |row| row.get(0),
        )?;
        let would_hold = u64::try_from(others).unwrap_or(0) + byte_count(key, &text);
        if would_hold > QUOTA_BYTES {
            return Err(StorageError::OverQuota { would_hold });
        }
        conn.execute(
            "INSERT INTO plugin_storage (workspace, plugin_id, key, value, updated_ts) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (workspace, plugin_id, key) DO UPDATE SET value = excluded.value, updated_ts = excluded.updated_ts",
            rusqlite::params![workspace, plugin_id, key, text, now],
        )?;
        Ok(would_hold)
    })
}

/// Drops `key`; whether it was there.
pub fn delete(db: &Db, workspace: &str, plugin_id: &str, key: &str) -> Result<bool, Error> {
    let gone = db.conn().execute(
        "DELETE FROM plugin_storage WHERE workspace = ?1 AND plugin_id = ?2 AND key = ?3",
        [workspace, plugin_id, key],
    )?;
    Ok(gone > 0)
}

/// The keys `plugin_id` keeps in `workspace` that start with `prefix`, in key order.
pub fn list(
    db: &Db,
    workspace: &str,
    plugin_id: &str,
    prefix: &str,
) -> Result<Vec<StoredKey>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT key, length(CAST(key AS BLOB)) + length(CAST(value AS BLOB)), updated_ts FROM plugin_storage
         WHERE workspace = ?1 AND plugin_id = ?2 AND substr(key, 1, length(?3)) = ?3 ORDER BY key",
    )?;
    let rows = stmt
        .query_map([workspace, plugin_id, prefix], |row| {
            Ok(StoredKey {
                key: row.get(0)?,
                bytes: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                updated_ts: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
