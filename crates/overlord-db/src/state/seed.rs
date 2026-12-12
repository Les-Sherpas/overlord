//! The seed. A `seeded` fact per upgrade that has no fact at all yet, its body the row's columns as they stand, so the
//! fold starts each entity where its row is. Keyed on the entity, so a second run appends nothing; `append` seeds an
//! entity whose first fact is of another kind (`seed_entity`).

use std::collections::HashSet;

use overlord_core::Error;
use rusqlite::types::Value as SqlValue;
use serde_json::Value;

use super::facts::{NewFact, append, facts_of};
use super::kinds::{Body, Entity, EntityTable, Kind, Row, entity_id, entity_of_row, seed_key};
use super::select_rows;
use crate::Db;

/// The seeds `seed_new` appended, per table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeedCounts {
    pub upgrade: u64,
}

/// The `seeded` fact for `row`, the live row of `entity`: an upgrade is overlord-wide, filed under no workspace and no
/// ticket.
fn seed_of(entity: &Entity, row: Row, now: f64, by: &str) -> NewFact {
    NewFact {
        workspace: String::new(),
        subject: String::new(),
        key: seed_key(entity),
        source_ts: None,
        observed_ts: now,
        by: by.to_owned(),
        kind: Kind::Seeded,
        body: Body::Seeded {
            table: entity.table(),
            row,
        }
        .to_value(),
    }
}

/// The live row an entity follows, by its natural key.
fn live_row(db: &Db, entity: &Entity) -> Result<Option<Row>, Error> {
    let (sql, params) = match entity {
        Entity::Upgrade { id } => (
            "SELECT * FROM upgrades WHERE id=?1",
            vec![SqlValue::Integer(*id)],
        ),
    };
    Ok(select_rows(db, sql, params)?.into_iter().next())
}

/// The seed `append` stores before an entity's first fact of another kind: its live row's columns, or `None` when no
/// live row exists (the fact creates the entity, as `upgrade.armed` does).
pub(crate) fn seed_entity(
    db: &Db,
    entity: &Entity,
    now: f64,
    by: &str,
) -> Result<Option<NewFact>, Error> {
    Ok(live_row(db, entity)?.map(|row| seed_of(entity, row, now, by)))
}

/// Append a seed for every live row whose entity has no fact; the count appended per table. Joins the caller's
/// transaction as `append` does.
pub fn seed_new(db: &Db, now: f64, by: &str) -> Result<SeedCounts, Error> {
    let run = || -> Result<SeedCounts, Error> {
        let known: HashSet<String> = facts_of(db, 0)?
            .iter()
            .map(|f| f.fact.entity().map(|e| entity_id(&e)))
            .collect::<Result<_, _>>()?;
        let mut seeds = Vec::new();
        let mut counts = SeedCounts::default();
        for table in EntityTable::ALL {
            let sql = format!("SELECT * FROM {}", table.live_table());
            for row in select_rows(db, &sql, Vec::new())? {
                let entity = entity_of_row(table, &Value::Object(row.clone()))?;
                if known.contains(&entity_id(&entity)) {
                    continue;
                }
                seeds.push(seed_of(&entity, row, now, by));
                match table {
                    EntityTable::Upgrade => counts.upgrade += 1,
                }
            }
        }
        append(db, &seeds)?;
        Ok(counts)
    };
    if db.in_transaction() {
        run()
    } else {
        db.tx(|_| run())
    }
}
