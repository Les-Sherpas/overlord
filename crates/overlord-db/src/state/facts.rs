//! The append-only fact log. `append` is the only writer of `facts`: a fact already on record
//! under its natural key (workspace, subject, kind, key) is a no-op, so a repeated poll stores nothing, and the
//! projector folds what was stored in the same transaction. A row is never updated or deleted.

use std::collections::HashSet;

use overlord_core::Error;
use overlord_core::json::stringify;
use rusqlite::OptionalExtension;
use serde_json::Value;

use super::kinds::{Body, Entity, Kind, entity_id, known};
use super::projector::{has_shadow, project};
use super::seed::seed_entity;
use crate::Db;

/// A fact as a caller appends it: `body` is the current version of its kind, as JSON (`Body::to_value`).
#[derive(Clone, Debug, PartialEq)]
pub struct NewFact {
    pub workspace: String,
    /// The ticket's id (`subjects.id`), or '' for an overlord-wide fact.
    pub subject: String,
    pub key: String,
    /// When it happened at the source; `None` when the source keeps no time.
    pub source_ts: Option<f64>,
    /// When overlord recorded it.
    pub observed_ts: f64,
    /// The verb and session, or the pass, that appended it.
    pub by: String,
    pub kind: Kind,
    pub body: Value,
}

impl NewFact {
    /// The body parsed as the current version of its kind.
    pub fn parsed(&self) -> Result<Body, Error> {
        Body::parse_current(self.kind, &self.body)
    }

    /// The entity the fact is about, from its own fields only (`entityOf`).
    pub fn entity(&self) -> Result<Entity, Error> {
        self.parsed()?.entity()
    }
}

/// A stored fact: its `seq` is the fold order.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub seq: i64,
    pub schema: i64,
    pub fact: NewFact,
}

const COLUMNS: &str =
    "seq, workspace, subject, kind, key, source_ts, observed_ts, by, schema, body";

/// A `facts` row as a fact: an unknown kind or schema version is an error, never a silent skip.
fn parse_fact(row: &rusqlite::Row<'_>) -> Result<Fact, Error> {
    let seq: i64 = row.get("seq")?;
    let kind: String = row.get("kind")?;
    let schema: i64 = row.get("schema")?;
    let body: String = row.get("body")?;
    let Some(known_kind) = Kind::parse(&kind) else {
        return Err(Error::internal(format!(
            "fact {seq} has unknown kind {kind}"
        )));
    };
    known(known_kind, schema)?;
    let body: Value = serde_json::from_str(&body)?;
    Body::parse_current(known_kind, &body)
        .map_err(|e| Error::internal(format!("fact {seq}: {e}")))?;
    Ok(Fact {
        seq,
        schema,
        fact: NewFact {
            workspace: row.get("workspace")?,
            subject: row.get("subject")?,
            key: row.get("key")?,
            source_ts: row.get("source_ts")?,
            observed_ts: row.get("observed_ts")?,
            by: row.get("by")?,
            kind: known_kind,
            body,
        },
    })
}

/// The log in fold order, from `after_seq` (exclusive) on.
pub fn facts_of(db: &Db, after_seq: i64) -> Result<Vec<Fact>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM facts WHERE seq > ?1 ORDER BY seq"
    ))?;
    let mut rows = stmt.query([after_seq])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(parse_fact(row)?);
    }
    Ok(out)
}

fn insert(db: &Db, f: &NewFact, stored: &mut Vec<Fact>) -> Result<(), Error> {
    let schema = f.kind.schema();
    let seq: Option<i64> = db
        .conn()
        .query_row(
            "INSERT INTO facts (workspace, subject, kind, key, source_ts, observed_ts, by, schema, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT DO NOTHING RETURNING seq",
            rusqlite::params![
                f.workspace,
                f.subject,
                f.kind.as_str(),
                f.key,
                f.source_ts,
                f.observed_ts,
                f.by,
                schema,
                stringify(&f.body),
            ],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(seq) = seq {
        stored.push(Fact {
            seq,
            schema,
            fact: f.clone(),
        });
    }
    Ok(())
}

/// Store `facts` and fold them, in one transaction (the caller's when it holds one). A fact whose natural key is
/// already on record is skipped. An entity's first fact is always its seed: before a fact of another kind about an
/// entity with no shadow row (and none earlier in this append), the seed of its live row is stored, if it has one.
/// Returns the facts actually stored, in seq order, seeds included. A projector failure rolls the whole append back.
pub fn append(db: &Db, facts: &[NewFact]) -> Result<Vec<Fact>, Error> {
    let write = || -> Result<Vec<Fact>, Error> {
        let mut stored = Vec::new();
        let mut seen = HashSet::new();
        for f in facts {
            let entity = f.entity()?;
            let id = entity_id(&entity);
            if f.kind != Kind::Seeded
                && !seen.contains(&id)
                && !has_shadow(db, &entity)?
                && let Some(seed) = seed_entity(db, &entity, f.observed_ts, &f.by)?
            {
                insert(db, &seed, &mut stored)?;
            }
            seen.insert(id);
            insert(db, f, &mut stored)?;
        }
        project(db, &stored)?;
        Ok(stored)
    };
    if db.in_transaction() {
        write()
    } else {
        db.tx(|_| write())
    }
}
