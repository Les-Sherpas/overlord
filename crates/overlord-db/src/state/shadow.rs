//! The shadow diff. Each live row of `upgrades` against the `columns` its shadow row holds, cell by cell, each column
//! labelled with its owner (`upgrade`, or `unowned` for a column only the shadow has).

use std::collections::{HashMap, HashSet};

use overlord_core::Error;
use serde_json::Value;

use super::fold::js_equal;
use super::kinds::{EntityTable, entity_id, entity_of_row};
use super::projector::shadow_rows;
use super::select_rows;
use crate::Db;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Upgrade,
    Unowned,
}

impl Owner {
    pub fn as_str(self) -> &'static str {
        match self {
            Owner::Upgrade => "upgrade",
            Owner::Unowned => "unowned",
        }
    }
}

/// The owner of a column of `table`.
pub fn owner_of(table: EntityTable) -> Owner {
    match table {
        EntityTable::Upgrade => Owner::Upgrade,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffCell {
    pub entity: String,
    pub column: String,
    pub owner: Owner,
    pub live: Value,
    pub shadow: Value,
}

/// The cells counted per owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByOwner {
    pub upgrade: u64,
    pub unowned: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShadowDiff {
    pub cells: Vec<DiffCell>,
    /// Live rows the fold has no visible row for: no seed yet.
    pub live_only: Vec<String>,
    /// Visible shadow rows with no live row: the writer deleted it with no fact.
    pub shadow_only: Vec<String>,
    pub by_owner: ByOwner,
}

/// Every difference between the live tables and the shadow's visible rows.
pub fn shadow_diff(db: &Db) -> Result<ShadowDiff, Error> {
    let shadow = shadow_rows(db)?;
    let visible: HashMap<&str, &Value> = shadow
        .iter()
        .map(|(id, r)| (id.as_str(), &r.columns))
        .collect();
    let mut cells = Vec::new();
    let mut live_only = Vec::new();
    let mut seen = HashSet::new();
    let mut by_owner = ByOwner::default();
    for table in EntityTable::ALL {
        let sql = format!("SELECT * FROM {}", table.live_table());
        for row in select_rows(db, &sql, Vec::new())? {
            let id = entity_id(&entity_of_row(table, &Value::Object(row.clone()))?);
            seen.insert(id.clone());
            let Some(Value::Object(columns)) = visible.get(id.as_str()).copied() else {
                live_only.push(id);
                continue;
            };
            let mut names: Vec<&String> = row.keys().collect();
            names.extend(columns.keys().filter(|k| !row.contains_key(*k)));
            for column in names {
                let a = row.get(column).unwrap_or(&Value::Null);
                let b = columns.get(column).unwrap_or(&Value::Null);
                if js_equal(a, b) {
                    continue;
                }
                let owner = if row.contains_key(column) {
                    owner_of(table)
                } else {
                    Owner::Unowned
                };
                match owner {
                    Owner::Upgrade => by_owner.upgrade += 1,
                    Owner::Unowned => by_owner.unowned += 1,
                }
                cells.push(DiffCell {
                    entity: id.clone(),
                    column: column.clone(),
                    owner,
                    live: a.clone(),
                    shadow: b.clone(),
                });
            }
        }
    }
    let shadow_only = shadow
        .iter()
        .filter(|(id, s)| !seen.contains(id) && s.columns.is_object())
        .map(|(id, _)| id.clone())
        .collect();
    Ok(ShadowDiff {
        cells,
        live_only,
        shadow_only,
        by_owner,
    })
}
