//! The projector, the only writer of the shadow tables and of the live table the fold owns
//! (`upgrades`). Inside the caller's transaction it holds `projector_token`, without which every write to a shadow
//! table aborts (the schema's guard triggers), evolves each touched entity from the `state` its shadow row already
//! holds, and writes the state, the `columns` a reader would see and the `last_seq` folded. A fact at or below
//! `last_seq` is skipped, so projecting the same facts twice folds them once.

use overlord_core::Error;
use overlord_core::json::stringify;
use rusqlite::OptionalExtension;
use rusqlite::types::Value as SqlValue;
use serde_json::Value;

use super::facts::Fact;
use super::fold::{EntityState, Folded, columns, columns_value, evolve};
use super::kinds::{Entity, EntityTable, Kind, entity_id};
use crate::Db;

/// Each entity table's shadow and its key columns, in primary-key order.
pub(crate) fn shadow_table(table: EntityTable) -> (&'static str, &'static [&'static str]) {
    match table {
        EntityTable::Upgrade => ("upgrade_view_shadow", &["id"]),
    }
}

fn key_values(e: &Entity) -> Vec<SqlValue> {
    match e {
        Entity::Upgrade { id } => vec![SqlValue::Integer(*id)],
    }
}

/// A shadow row as the projector and the replay check read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ShadowRow {
    pub state: EntityState,
    pub columns: Value,
    pub last_seq: i64,
}

fn parse_shadow(row: &rusqlite::Row<'_>) -> Result<ShadowRow, Error> {
    let state: String = row.get("state")?;
    let columns: String = row.get("columns")?;
    Ok(ShadowRow {
        state: EntityState::from_value(&serde_json::from_str(&state)?)?,
        columns: serde_json::from_str(&columns)?,
        last_seq: row.get("last_seq")?,
    })
}

/// An entity's shadow row; `None` while no fact about it is folded.
pub fn shadow_of(db: &Db, e: &Entity) -> Result<Option<ShadowRow>, Error> {
    let (table, key) = shadow_table(e.table());
    let wheres: Vec<String> = key.iter().map(|k| format!("{k}=?")).collect();
    let sql = format!(
        "SELECT state, columns, last_seq FROM {table} WHERE {}",
        wheres.join(" AND ")
    );
    let row = db
        .conn()
        .query_row(&sql, rusqlite::params_from_iter(key_values(e)), |r| {
            Ok(parse_shadow(r))
        })
        .optional()?;
    row.transpose()
}

pub(crate) fn has_shadow(db: &Db, e: &Entity) -> Result<bool, Error> {
    Ok(shadow_of(db, e)?.is_some())
}

/// Every shadow row by entity id.
pub(crate) fn shadow_rows(db: &Db) -> Result<Vec<(String, ShadowRow)>, Error> {
    let mut out = Vec::new();
    for t in EntityTable::ALL {
        let (table, _) = shadow_table(t);
        let mut stmt = db
            .conn()
            .prepare(&format!("SELECT state, columns, last_seq FROM {table}"))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let parsed = parse_shadow(r)?;
            out.push((entity_id(&parsed.state.entity), parsed));
        }
    }
    Ok(out)
}

/// The shadow rows' states, as a [`Folded`] (the shadow side of the properties).
pub fn shadow_states(db: &Db) -> Result<Folded, Error> {
    let mut out = Folded::default();
    for (id, r) in shadow_rows(db)? {
        out.insert(id, r.state);
    }
    Ok(out)
}

fn write_shadow(db: &Db, s: &EntityState, last_seq: i64) -> Result<(), Error> {
    let (table, key) = shadow_table(s.entity.table());
    let cols: Vec<&str> = key
        .iter()
        .copied()
        .chain(["state", "columns", "last_seq"])
        .collect();
    let marks = vec!["?"; cols.len()].join(", ");
    let sql = format!(
        "INSERT INTO {table} ({}) VALUES ({marks})
         ON CONFLICT ({}) DO UPDATE
           SET state=excluded.state, columns=excluded.columns, last_seq=excluded.last_seq",
        cols.join(", "),
        key.join(", "),
    );
    let mut values = key_values(&s.entity);
    values.push(SqlValue::Text(stringify(&s.to_value())));
    values.push(SqlValue::Text(stringify(&columns_value(s))));
    values.push(SqlValue::Integer(last_seq));
    db.conn()
        .execute(&sql, rusqlite::params_from_iter(values))?;
    Ok(())
}

/// Run `f` holding the projector's token: inserted inside the current transaction and deleted before it ends, so no
/// other connection ever sees it, and a write outside this call finds the table empty and aborts.
pub fn with_token<T>(db: &Db, f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    if !db.in_transaction() {
        return Err(Error::internal(
            "the projector runs inside the transaction of the facts it folds",
        ));
    }
    let held: Option<i64> = db
        .conn()
        .query_row("SELECT id FROM projector_token", [], |r| r.get(0))
        .optional()?;
    if held.is_some() {
        return Err(Error::internal(
            "the projector token is already held: withToken does not nest",
        ));
    }
    db.conn()
        .execute("INSERT INTO projector_token (id) VALUES (1)", [])?;
    let out = f();
    db.conn().execute("DELETE FROM projector_token", [])?;
    out
}

fn sql_value(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::String(s) => SqlValue::Text(s.clone()),
        Value::Number(n) => n
            .as_i64()
            .map(SqlValue::Integer)
            .or_else(|| n.as_f64().map(SqlValue::Real))
            .unwrap_or(SqlValue::Null),
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        other => SqlValue::Text(stringify(other)),
    }
}

/// The live row of an entity whose table the fold owns: `upgrades` is upserted whole from `columns(state)`.
fn write_live(db: &Db, s: &EntityState) -> Result<(), Error> {
    match s.entity {
        Entity::Upgrade { .. } => {
            let Some(row) = columns(s) else {
                return Ok(());
            };
            let names: Vec<String> = row.keys().map(|n| format!("\"{n}\"")).collect();
            let sets: Vec<String> = names.iter().map(|n| format!("{n}=excluded.{n}")).collect();
            let sql = format!(
                "INSERT INTO upgrades ({}) VALUES ({}) ON CONFLICT (id) DO UPDATE SET {}",
                names.join(", "),
                vec!["?"; names.len()].join(", "),
                sets.join(", "),
            );
            db.conn().execute(
                &sql,
                rusqlite::params_from_iter(row.values().map(sql_value)),
            )?;
            Ok(())
        }
    }
}

/// Fold `facts` (just appended, in this transaction) into the shadow rows of the entities they touch.
pub fn project(db: &Db, facts: &[Fact]) -> Result<(), Error> {
    if facts.is_empty() {
        return Ok(());
    }
    let mut ordered: Vec<&Fact> = facts.iter().collect();
    ordered.sort_by_key(|f| f.seq);
    with_token(db, || {
        for f in ordered {
            let e = f.fact.entity()?;
            let current = shadow_of(db, &e)?;
            if current.as_ref().is_some_and(|c| f.seq <= c.last_seq) {
                continue;
            }
            let next = evolve(current.as_ref().map(|c| &c.state), f)?;
            write_shadow(db, &next, f.seq)?;
            // A seed or an adoption is a copy of the live row: writing it back could only revert a row that moved
            // since (rule S2b), as `rebuild` replaying an old seed would.
            if f.fact.kind != Kind::Seeded && f.fact.kind != Kind::UpgradeAdopted {
                write_live(db, &next)?;
            }
        }
        Ok(())
    })
}
