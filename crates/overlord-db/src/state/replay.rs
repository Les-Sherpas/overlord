//! The replay check. Fold the whole log from empty and compare it with what the projector kept
//! incrementally, entity by entity: the folded state, the visible columns, and the `last_seq` each row says it folded
//! against the entity's newest fact. Any difference means the shadow no longer follows from the log.

use std::collections::HashMap;

use overlord_core::Error;
use serde_json::Value;

use super::facts::facts_of;
use super::fold::{Folded, columns_value, fold_all, js_equal};
use super::kinds::{EntityTable, entity_id};
use super::projector::{project, shadow_rows, shadow_table, with_token};
use crate::Db;

/// Which part of an entity differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayField {
    Missing,
    Extra,
    State,
    Columns,
    LastSeq,
}

impl ReplayField {
    pub fn as_str(self) -> &'static str {
        match self {
            ReplayField::Missing => "missing",
            ReplayField::Extra => "extra",
            ReplayField::State => "state",
            ReplayField::Columns => "columns",
            ReplayField::LastSeq => "last_seq",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayDiff {
    pub entity: String,
    pub field: ReplayField,
    pub folded: Value,
    pub shadow: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayReport {
    pub ok: bool,
    pub entities: usize,
    pub facts: usize,
    pub diffs: Vec<ReplayDiff>,
}

pub fn replay_check(db: &Db) -> Result<ReplayReport, Error> {
    let facts = facts_of(db, 0)?;
    let folded = fold_all(&facts, Folded::default())?;
    let mut newest = HashMap::new();
    for f in &facts {
        newest.insert(entity_id(&f.fact.entity()?), f.seq);
    }
    let shadow = shadow_rows(db)?;
    let by_id: HashMap<&str, _> = shadow.iter().map(|(id, r)| (id.as_str(), r)).collect();
    let mut diffs = Vec::new();
    let diff = |entity: &str, field, folded, shadow| ReplayDiff {
        entity: entity.to_owned(),
        field,
        folded,
        shadow,
    };
    for (id, state) in folded.iter() {
        let Some(row) = by_id.get(id.as_str()) else {
            diffs.push(diff(
                id,
                ReplayField::Missing,
                state.to_value(),
                Value::Null,
            ));
            continue;
        };
        if !js_equal(&row.state.to_value(), &state.to_value()) {
            diffs.push(diff(
                id,
                ReplayField::State,
                state.to_value(),
                row.state.to_value(),
            ));
        }
        if !js_equal(&row.columns, &columns_value(state)) {
            diffs.push(diff(
                id,
                ReplayField::Columns,
                columns_value(state),
                row.columns.clone(),
            ));
        }
        let last = newest.get(id).copied();
        if last != Some(row.last_seq) {
            diffs.push(diff(
                id,
                ReplayField::LastSeq,
                last.map_or(Value::Null, Value::from),
                Value::from(row.last_seq),
            ));
        }
    }
    for (id, row) in &shadow {
        if !folded.contains(id) {
            diffs.push(diff(
                id,
                ReplayField::Extra,
                Value::Null,
                row.state.to_value(),
            ));
        }
    }
    Ok(ReplayReport {
        ok: diffs.is_empty(),
        entities: folded.len(),
        facts: facts.len(),
        diffs,
    })
}

/// Throw away every shadow row and fold the whole log again, in one transaction: the replay check's repair. The live
/// table the fold owns (`upgrades`) is rewritten from the log with it.
pub fn rebuild(db: &Db) -> Result<(), Error> {
    db.tx(|_| {
        with_token(db, || {
            for t in EntityTable::ALL {
                db.conn()
                    .execute(&format!("DELETE FROM {}", shadow_table(t).0), [])?;
            }
            Ok(())
        })?;
        project(db, &facts_of(db, 0)?)
    })
}
