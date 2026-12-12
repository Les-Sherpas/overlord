//! `src/state/**`: the fact log, its pure fold and the projector, for the `upgrade` entity. The subject entity,
//! `ticket.removed` and `ticket_view_shadow` are gone (the plan's Decision 15), and the queue entity with the merge
//! queue.

pub mod facts;
pub mod fold;
pub mod kinds;
pub mod projector;
pub mod replay;
pub mod seed;
pub mod shadow;
pub mod upgrade_fold;

pub use facts::{Fact, NewFact, append, facts_of};
pub use fold::{EntityState, Folded, columns, fold_all};
pub use kinds::{
    Body, Entity, EntityTable, Kind, Row, UpgradeBody, command_key, entity_id, installed_key,
    seed_key,
};
pub use projector::{project, shadow_of, shadow_states, with_token};
pub use replay::{ReplayField, ReplayReport, rebuild, replay_check};
pub use seed::{SeedCounts, seed_new};
pub use shadow::shadow_diff;
pub use upgrade_fold::UpgradeState;

use crate::Db;
use overlord_core::Error;
use rusqlite::types::{Value as SqlValue, ValueRef};
use serde_json::{Number, Value};

/// The rows of a `SELECT *`, as bun:sqlite returns them: INTEGER → integer, REAL → float, TEXT → string, NULL → null;
/// a BLOB is an error.
pub(crate) fn select_rows(db: &Db, sql: &str, params: Vec<SqlValue>) -> Result<Vec<Row>, Error> {
    let mut stmt = db.conn().prepare(sql)?;
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    let mut rows = stmt.query(rusqlite::params_from_iter(params))?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let mut row = Row::new();
        for (i, name) in names.iter().enumerate() {
            let value = match r.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => Value::from(n),
                ValueRef::Real(x) => Number::from_f64(x).map_or(Value::Null, Value::Number),
                ValueRef::Text(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(_) => {
                    return Err(Error::internal(format!("{sql}: column {name} is a BLOB")));
                }
            };
            row.insert(name.clone(), value);
        }
        out.push(row);
    }
    Ok(out)
}
