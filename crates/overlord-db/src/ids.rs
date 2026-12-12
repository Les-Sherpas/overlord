//! The ids' db half: the per-workspace id sequence (`id_seq`) and id lookups. The pure half (`encode`, `decode`,
//! `next_seq`, `did_you_mean`) is `overlord_core::ids`.

use overlord_core::Error;
use overlord_core::ids::{did_you_mean, encode, next_seq};
use overlord_core::json::repr;
use rusqlite::OptionalExtension;

use crate::Db;

/// The workspace's next id. Inside the caller's `db.tx` only: `BEGIN IMMEDIATE` holds the write lock, so two writers
/// cannot read the same `last`; outside one, the read and the write race.
pub fn next_id(db: &Db, workspace: &str) -> Result<String, Error> {
    if !db.in_transaction() {
        return Err(Error::internal(
            "next_id runs inside db.tx: outside one, two writers can read the same last id",
        ));
    }
    let conn = db.conn();
    conn.execute(
        "INSERT OR IGNORE INTO id_seq (workspace, last) VALUES (?1, 0)",
        [workspace],
    )?;
    let last: i64 = conn.query_row(
        "SELECT last FROM id_seq WHERE workspace=?1",
        [workspace],
        |row| row.get(0),
    )?;
    let last = u64::try_from(last)
        .map_err(|_| Error::internal(format!("id_seq of {workspace} is negative: {last}")))?;
    let n = next_seq(last);
    let id = encode(n)?;
    let stored = i64::try_from(n).map_err(|_| Error::internal(format!("not an id number: {n}")))?;
    conn.execute(
        "UPDATE id_seq SET last=?1 WHERE workspace=?2",
        rusqlite::params![stored, workspace],
    )?;
    Ok(id)
}

/// The tables whose rows carry a per-workspace unique `id` and a unique `old_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdTable {
    Pins,
}

impl IdTable {
    pub fn name(self) -> &'static str {
        match self {
            IdTable::Pins => "pins",
        }
    }
}

/// The tables `near_ids` searches: the `IdTable`s and `subjects`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NearTable {
    Id(IdTable),
    Subjects,
}

impl NearTable {
    pub fn name(self) -> &'static str {
        match self {
            NearTable::Id(table) => table.name(),
            NearTable::Subjects => "subjects",
        }
    }
}

/// The row an id names: `old` when `given` was its old id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundId {
    pub id: String,
    pub old: bool,
}

/// The id `given` names in `table`: itself, else the row whose `old_id` it is; `None` when neither.
pub fn find_id(
    db: &Db,
    table: IdTable,
    workspace: &str,
    given: &str,
) -> Result<Option<FoundId>, Error> {
    let name = table.name();
    let lookup = |column: &str| -> Result<Option<String>, Error> {
        Ok(db
            .conn()
            .query_row(
                &format!("SELECT id FROM {name} WHERE workspace=?1 AND {column}=?2"),
                [workspace, given],
                |row| row.get(0),
            )
            .optional()?)
    };
    if let Some(id) = lookup("id")? {
        return Ok(Some(FoundId { id, old: false }));
    }
    Ok(lookup("old_id")?.map(|id| FoundId { id, old: true }))
}

/// Ids and old ids in `table` equal to `given` but for case: what a refusal names, never what resolves.
pub fn near_ids(
    db: &Db,
    table: NearTable,
    workspace: &str,
    given: &str,
) -> Result<Vec<String>, Error> {
    let table = table.name();
    let mut stmt = db.conn().prepare(&format!(
        "SELECT id FROM {table} WHERE workspace=?1 AND lower(id)=lower(?2)
         UNION SELECT old_id AS id FROM {table} WHERE workspace=?1 AND lower(old_id)=lower(?2)"
    ))?;
    let ids = stmt
        .query_map([workspace, given], |row| row.get::<_, String>(0))?
        .filter(|id| id.as_ref().map_or(true, |id| id != given))
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// `find_id`, with a stderr note when it went through an old id; else a refusal naming any case near-miss.
pub fn require_id(
    db: &Db,
    table: IdTable,
    workspace: &str,
    given: &str,
    noun: &str,
) -> Result<String, Error> {
    if let Some(hit) = find_id(db, table, workspace, given)? {
        if hit.old {
            tracing::info!("{given} is the old id of {noun} {}", hit.id);
        }
        return Ok(hit.id);
    }
    let near = near_ids(db, NearTable::Id(table), workspace, given)?;
    Err(Error::refused(format!(
        "no {noun} {} in workspace {}{}",
        repr(given),
        repr(workspace),
        did_you_mean(&near),
    )))
}
