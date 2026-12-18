//! `overlord id`, what an id names in a workspace, new or old. The tables first (new ids, then old ones). A new id names one
//! row (one sequence per workspace); an old id may name several, since a subject's old id is a hash of its slug that
//! another subject's, or a pin's, can share. A Blockers card's id is `B<n>` (`B57`): its row number, open or ended, beside
//! any subject or pin the same text names; a task link's is a `B<n>` of the same sequence. A to-do's id is Vigie's to name
//! (`vigie::ids`).

use overlord_core::Error;
use overlord_core::ids::did_you_mean;
use overlord_core::json::repr;
use overlord_db::Db;
use overlord_db::ids::{NearTable, near_ids};
use serde::Serialize;

use crate::store::tickets::{IdColumn, by_new_then_old_id, record_of};
use crate::store::{blockers, task_deps};

/// What kind of row an id names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IdKind {
    Subject,
    Pin,
    Card,
    Link,
}

impl IdKind {
    pub fn name(self) -> &'static str {
        match self {
            IdKind::Subject => "subject",
            IdKind::Pin => "pin",
            IdKind::Card => "card",
            IdKind::Link => "link",
        }
    }
}

/// One row an id names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdHit {
    pub kind: IdKind,
    pub id: String,
    /// The slug for a subject and for a card (the task it holds), the id itself for a pin.
    pub key: String,
    pub old_id: Option<String>,
    /// A card's sentence.
    pub title: String,
    /// A card's task's session, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// A card's state: `open`, or the outcome it ended on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// Each table's kind, table and the columns read as `id, key, old_id, title`.
const TABLES: [(IdKind, NearTable, &str); 2] = [
    (
        IdKind::Subject,
        NearTable::Subjects,
        "id, slug AS key, old_id, title",
    ),
    (IdKind::Pin, NearTable::Pins, "id, id AS key, old_id, title"),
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
                    session: None,
                    state: None,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        hits.extend(rows);
    }
    Ok(hits)
}

/// The Blockers entry `given` names, as the panel's chip shows it (`B57`): a card or a task link, open or ended.
fn card_hit(db: &Db, key: &str, given: &str) -> Result<Option<IdHit>, Error> {
    let Some(n) = given
        .strip_prefix('B')
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|digits| digits.parse::<i64>().ok())
    else {
        return Ok(None);
    };
    if let Some(card) = blockers::get(db, key, n)? {
        let session = record_of(db, key, &card.slug)?.session;
        let state = if card.cleared_ts.is_none() {
            "open".to_owned()
        } else {
            card.outcome.unwrap_or_else(|| "ended".to_owned())
        };
        return Ok(Some(IdHit {
            kind: IdKind::Card,
            id: format!("B{}", card.id),
            key: card.slug,
            old_id: None,
            title: card.prose,
            session,
            state: Some(state),
        }));
    }
    let Some(dep) = task_deps::by_card(db, key, n)? else {
        return Ok(None);
    };
    let state = match (dep.resolved_ts, dep.outcome, dep.resolved_by) {
        (None, _, _) => "open".to_owned(),
        (Some(_), Some(outcome), _) => outcome,
        (Some(_), None, by) => by.unwrap_or_else(|| "ended".to_owned()),
    };
    Ok(Some(IdHit {
        kind: IdKind::Link,
        id: format!("B{}", dep.card_id),
        title: format!("Waits on {}: {}", dep.on_slug, dep.reason),
        session: record_of(db, key, &dep.slug)?.session,
        key: dep.slug,
        old_id: None,
        state: Some(state),
    }))
}

/// Every row `given` names in workspace `key`; no hit refuses, naming any id equal to it but for case.
pub fn which_id(db: &Db, key: &str, given: &str) -> Result<Vec<IdHit>, Error> {
    let card = card_hit(db, key, given)?;
    let found = by_new_then_old_id(|column| {
        let hits = db_hits(db, key, column.name(), given)?;
        Ok((!hits.is_empty()).then_some(hits))
    })?;
    if let Some((mut hits, column)) = found {
        if column == IdColumn::OldId {
            for hit in &hits {
                tracing::info!("{given} is the old id of {} {}", hit.kind.name(), hit.id);
            }
        }
        hits.extend(card);
        return Ok(hits);
    }
    if let Some(card) = card {
        return Ok(vec![card]);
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
