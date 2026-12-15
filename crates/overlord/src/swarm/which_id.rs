//! `overlord id`, what an id names in a workspace, new or old. The tables first (new ids, then old ones). A new id names one
//! row (one sequence per workspace); an old id may name several, since a subject's old id is a hash of its slug that
//! another subject's, or a pin's, can share. A to-do's id is Vigie's to name (`vigie::ids`).

use overlord_core::Error;
use overlord_core::ids::did_you_mean;
use overlord_core::json::repr;
use overlord_db::Db;
use overlord_db::ids::{IdTable, NearTable, near_ids};
use serde::Serialize;

use crate::store::tickets::{IdColumn, by_new_then_old_id};

/// What kind of row an id names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IdKind {
    Subject,
    Pin,
}

impl IdKind {
    pub fn name(self) -> &'static str {
        match self {
            IdKind::Subject => "subject",
            IdKind::Pin => "pin",
        }
    }
}

/// One row an id names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdHit {
    pub kind: IdKind,
    pub id: String,
    /// The slug for a subject, the id itself for a pin.
    pub key: String,
    pub old_id: Option<String>,
    pub title: String,
}

/// Each table's kind, table and the columns read as `id, key, old_id, title`.
const TABLES: [(IdKind, NearTable, &str); 2] = [
    (
        IdKind::Subject,
        NearTable::Subjects,
        "id, slug AS key, old_id, title",
    ),
    (
        IdKind::Pin,
        NearTable::Id(IdTable::Pins),
        "id, id AS key, old_id, title",
    ),
];

fn db_hits(db: &Db, key: &str, column: &str, given: &str) -> Result<Vec<IdHit>, Error> {
    let mut hits = Vec::new();
    for (kind, table, select) in TABLES {
        let table = table.name();
        let mut stmt = db.conn().prepare(&format!(
            "SELECT {select} FROM {table} WHERE workspace=? AND {column}=?"
        ))?;
        let rows = stmt
            .query_map([key, given], |r| {
                Ok(IdHit {
                    kind,
                    id: r.get(0)?,
                    key: r.get(1)?,
                    old_id: r.get(2)?,
                    title: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        hits.extend(rows);
    }
    Ok(hits)
}

/// Every row `given` names in workspace `key`; no hit refuses, naming any id equal to it but for case.
pub fn which_id(db: &Db, key: &str, given: &str) -> Result<Vec<IdHit>, Error> {
    let found = by_new_then_old_id(|column| {
        let hits = db_hits(db, key, column.name(), given)?;
        Ok((!hits.is_empty()).then_some(hits))
    })?;
    if let Some((hits, column)) = found {
        if column == IdColumn::OldId {
            for hit in &hits {
                tracing::info!("{given} is the old id of {} {}", hit.kind.name(), hit.id);
            }
        }
        return Ok(hits);
    }
    let mut near: Vec<String> = Vec::new();
    for (_, table, _) in TABLES {
        near.extend(near_ids(db, table, key, given)?);
    }
    let mut unique: Vec<String> = Vec::new();
    for id in near {
        if !unique.contains(&id) {
            unique.push(id);
        }
    }
    Err(Error::refused(format!(
        "no id {} in workspace {}{}",
        repr(given),
        repr(key),
        did_you_mean(&unique)
    )))
}
