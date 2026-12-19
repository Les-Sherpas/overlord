//! Alerts raised from outside overlordd: a watcher in the container, a host script, a webhook relay. One row per
//! caller key; an episode begins at the first raise, lasts while the caller renews it, and ends when it clears the key
//! or the row lapses (`expires_ts`). Every workspace's alerts read them (`swarm::alerts`).

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

/// The longest `what` and `why`, in chars: the panel's alert line, whoever raises it.
pub const WHAT_MAX: usize = 200;
pub const WHY_MAX: usize = 1000;

/// One open host alert.
#[derive(Debug, Clone, PartialEq)]
pub struct HostAlert {
    pub key: String,
    pub what: String,
    pub why: String,
    /// Epoch seconds the episode began.
    pub since: f64,
    /// Epoch seconds it lapses, none while it stays until cleared.
    pub expires: Option<f64>,
}

/// A key is 1 to 64 characters of `[A-Za-z0-9._-]`: it names the caller's alert in a URL and in an episode id.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Raise `key`, or renew it: the episode keeps its `since` while the row is still live, and a lapsed or cleared one
/// starts a new episode.
pub fn put(
    db: &Db,
    key: &str,
    what: &str,
    why: &str,
    ttl_seconds: Option<u32>,
    now: f64,
) -> Result<HostAlert, Error> {
    let expires = ttl_seconds.map(|t| now + f64::from(t));
    let since = db.tx::<_, rusqlite::Error>(|conn| {
        // Lapsed rows have no reader; drop them here so keys that are never raised again do not pile up.
        conn.execute("DELETE FROM host_alerts WHERE expires_ts IS NOT NULL AND expires_ts <= ?1", rusqlite::params![now])?;
        let held: Option<f64> = conn
            .query_row(
                "SELECT since_ts FROM host_alerts WHERE key=?1 AND (expires_ts IS NULL OR expires_ts > ?2)",
                rusqlite::params![key, now],
                |r| r.get(0),
            )
            .optional()?;
        let since = held.unwrap_or(now);
        conn.execute(
            "INSERT INTO host_alerts (key, what, why, since_ts, updated_ts, expires_ts) VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(key) DO UPDATE SET what=?2, why=?3, since_ts=?4, updated_ts=?5, expires_ts=?6",
            rusqlite::params![key, what, why, since, now, expires],
        )?;
        Ok(since)
    })?;
    Ok(HostAlert {
        key: key.to_owned(),
        what: what.to_owned(),
        why: why.to_owned(),
        since,
        expires,
    })
}

/// Hold `key` at `raised` (`what`, `why`): raised or renewed with no expiry, or cleared when none. What overlordd's own
/// passes call for a condition they read each round: the alert stays while the condition holds and goes with it.
pub fn keep(db: &Db, key: &str, raised: Option<(&str, &str)>, now: f64) -> Result<(), Error> {
    match raised {
        Some((what, why)) => put(db, key, what, why, None, now).map(drop),
        None => clear(db, key).map(drop),
    }
}

/// The alert `key` while it is open at `now`.
pub fn get(db: &Db, key: &str, now: f64) -> Result<Option<HostAlert>, Error> {
    Ok(live(db, now)?.into_iter().find(|a| a.key == key))
}

/// Clear `key`; whether a row was there. Clearing what is not raised is not an error.
pub fn clear(db: &Db, key: &str) -> Result<bool, Error> {
    let n = db.tx(|conn| conn.execute("DELETE FROM host_alerts WHERE key=?1", [key]))?;
    Ok(n > 0)
}

/// The alerts open at `now`, the oldest episode first.
pub fn live(db: &Db, now: f64) -> Result<Vec<HostAlert>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT key, what, why, since_ts, expires_ts FROM host_alerts
          WHERE expires_ts IS NULL OR expires_ts > ?1 ORDER BY since_ts, key",
    )?;
    let rows = stmt
        .query_map([now], |r| {
            Ok(HostAlert {
                key: r.get(0)?,
                what: r.get(1)?,
                why: r.get(2)?,
                since: r.get(3)?,
                expires: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
