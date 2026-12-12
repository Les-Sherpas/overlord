//! 429 sightings grouped into episodes: one per kind and account, kept open while
//! sightings keep coming. A sighting with none of its key for `cooldown_s` opens a new episode; one ticket (or one
//! appended mail) per episode.

use overlord_core::Error;
use overlord_core::state::iso_millis;
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Map, Value};

use super::sources::{Kind, SOURCES, Sighting, Source};

/// How many sighting details an episode keeps for the ticket body, oldest first.
const MAX_SAMPLES: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub id: i64,
    pub key: String,
    pub kind: Kind,
    pub email: Option<String>,
    pub first_ts: f64,
    pub last_ts: f64,
    /// Sightings by source, in [`SOURCES`] order.
    pub counts: [i64; 3],
    pub samples: Vec<String>,
    pub slug: Option<String>,
    pub told_ts: Option<f64>,
}

impl Episode {
    /// The sightings `source` gave.
    pub fn count(&self, source: Source) -> i64 {
        SOURCES
            .iter()
            .position(|s| *s == source)
            .and_then(|i| self.counts.get(i).copied())
            .unwrap_or(0)
    }
}

/// `<kind>|<account>`: `usage|<accountId>|<orgId>`, `inference|mimic:acct-1`, `usage|unattributed`.
pub fn episode_key(s: &Sighting) -> String {
    format!(
        "{}|{}",
        s.kind.as_str(),
        s.account.as_deref().unwrap_or("unattributed")
    )
}

const COLUMNS: &str =
    "id, episode_key, kind, email, first_ts, last_ts, counts, samples, slug, told_ts";

/// One row, its JSON columns still text.
type RawRow = (
    i64,
    String,
    String,
    Option<String>,
    f64,
    f64,
    String,
    String,
    Option<String>,
    Option<f64>,
);

fn raw(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
    ))
}

fn episode_of(r: RawRow) -> Result<Episode, Error> {
    let (id, key, kind, email, first_ts, last_ts, counts, samples, slug, told_ts) = r;
    let stored: Map<String, Value> = serde_json::from_str(&counts)?;
    let mut out = [0_i64; 3];
    for (slot, source) in out.iter_mut().zip(SOURCES) {
        *slot = match stored.get(source.as_str()) {
            None => 0,
            Some(v) => v
                .as_i64()
                .ok_or_else(|| Error::internal(format!("episode {id}: a count is not a number")))?,
        };
    }
    Ok(Episode {
        id,
        kind: Kind::parse(&kind)
            .ok_or_else(|| Error::internal(format!("episode {id}: kind {kind}")))?,
        key,
        email,
        first_ts,
        last_ts,
        counts: out,
        samples: serde_json::from_str(&samples)?,
        slug,
        told_ts,
    })
}

/// `JSON.stringify(counts)`, keys in [`SOURCES`] order.
fn counts_json(counts: &[i64; 3]) -> String {
    let map: Map<String, Value> = SOURCES
        .iter()
        .zip(counts)
        .map(|(s, n)| (s.as_str().to_owned(), Value::from(*n)))
        .collect();
    Value::Object(map).to_string()
}

fn sample(s: &Sighting) -> Result<String, Error> {
    Ok(format!(
        "{} {}: {}",
        iso_millis(s.at)?,
        s.source.as_str(),
        s.detail
    ))
}

fn latest(conn: &Connection, workspace: &str, key: &str) -> Result<Option<Episode>, Error> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM anthropic_429_episodes WHERE workspace=? AND episode_key=? ORDER BY last_ts DESC LIMIT 1"
        ),
        [workspace, key],
        raw,
    )
    .optional()?
    .map(episode_of)
    .transpose()
}

/// Adds the sightings, oldest first, to their keys' episodes; returns the episodes they opened. A sighting joins its
/// key's newest episode when that one's last sighting is no more than `cooldown_s` before it.
pub fn record(
    db: &Db,
    workspace: &str,
    sightings: &[Sighting],
    cooldown_s: f64,
) -> Result<Vec<Episode>, Error> {
    let mut sorted: Vec<&Sighting> = sightings.iter().collect();
    sorted.sort_by(|a, b| a.at.total_cmp(&b.at));
    let opened = db.tx(|conn| -> Result<Vec<i64>, Error> {
        let mut opened = Vec::new();
        for s in sorted {
            let key = episode_key(s);
            let slot = SOURCES.iter().position(|x| *x == s.source).unwrap_or(0);
            if let Some(e) = latest(conn, workspace, &key)?.filter(|e| s.at - e.last_ts <= cooldown_s) {
                let mut counts = e.counts;
                if let Some(n) = counts.get_mut(slot) {
                    *n += 1;
                }
                let mut samples = e.samples;
                if samples.len() < MAX_SAMPLES {
                    samples.push(sample(s)?);
                }
                conn.execute(
                    "UPDATE anthropic_429_episodes SET last_ts=?, counts=?, samples=?, email=COALESCE(email, ?) WHERE id=?",
                    rusqlite::params![
                        e.last_ts.max(s.at),
                        counts_json(&counts),
                        serde_json::to_string(&samples)?,
                        s.email,
                        e.id
                    ],
                )?;
                continue;
            }
            let mut counts = [0_i64; 3];
            if let Some(n) = counts.get_mut(slot) {
                *n = 1;
            }
            conn.execute(
                "INSERT INTO anthropic_429_episodes (workspace, episode_key, kind, email, first_ts, last_ts, counts, samples)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                rusqlite::params![
                    workspace,
                    key,
                    s.kind.as_str(),
                    s.email,
                    s.at,
                    s.at,
                    counts_json(&counts),
                    serde_json::to_string(&[sample(s)?])?
                ],
            )?;
            opened.push(conn.last_insert_rowid());
        }
        Ok(opened)
    })?;
    opened.into_iter().map(|id| read_episode(db, id)).collect()
}

pub fn read_episode(db: &Db, id: i64) -> Result<Episode, Error> {
    let r = db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM anthropic_429_episodes WHERE id=?"),
            [id],
            raw,
        )
        .optional()?
        .ok_or_else(|| Error::internal(format!("no anthropic 429 episode {id}")))?;
    episode_of(r)
}

/// Episodes that started no ticket and were mailed into none, oldest first.
pub fn pending(db: &Db, workspace: &str) -> Result<Vec<Episode>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM anthropic_429_episodes WHERE workspace=? AND slug IS NULL ORDER BY first_ts, id"
    ))?;
    let rows = stmt
        .query_map([workspace], raw)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(episode_of).collect()
}

/// The ticket an episode started, or the open one it was mailed into; `told` when the main session heard of it.
pub fn settle(db: &Db, id: i64, slug: &str, told: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE anthropic_429_episodes SET slug=?, told_ts=? WHERE id=?",
        rusqlite::params![slug, told, id],
    )?;
    Ok(())
}
