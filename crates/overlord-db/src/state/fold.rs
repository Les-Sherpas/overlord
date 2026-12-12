//! The pure fold. An entity's view is `columns` of its folded state. Each fact belongs to one
//! entity, and an entity's state is the join of its facts: the seed is a min by value, so any order of the same seeds,
//! duplicates included, folds to the same state. The upgrade commands fold in seq order, and its observations commute
//! (`upgrade_fold`).

use std::cmp::Ordering;
use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::compare::compare_strings;
use overlord_core::json::stringify;
use serde_json::{Map, Value};

use super::facts::Fact;
use super::kinds::{Body, Entity, Row, entity_id};
use super::upgrade_fold::{UpgradeState, evolve_upgrade};

/// One entity's folded state: what the shadow's `state` column holds, the projector's only input.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityState {
    pub entity: Entity,
    /// The columns its seed carried, as the domain's facts evolved them; `None` until a seed or a creating fact.
    pub row: Option<Row>,
    /// An upgrade row's observations; absent until its first upgrade fact.
    pub upgrade: Option<UpgradeState>,
}

impl EntityState {
    /// `{entity, removed, row, upgrade?}`, as `JSON.stringify` writes TS's state. `removed` is always false:
    /// `ticket.removed`, the only kind that set it, was the subject entity's; the stored state keeps the key.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("entity".into(), self.entity.to_value());
        m.insert("removed".into(), Value::Bool(false));
        m.insert(
            "row".into(),
            self.row.clone().map_or(Value::Null, Value::Object),
        );
        if let Some(u) = &self.upgrade {
            m.insert("upgrade".into(), u.to_value());
        }
        Value::Object(m)
    }

    /// `entityStateSchema.parse`, which still requires `removed`; a state removed `true` is none this fold writes.
    pub fn from_value(v: &Value) -> Result<EntityState, Error> {
        let bad = || Error::internal(format!("not an entity state: {}", stringify(v)));
        let entity = Entity::from_value(v.get("entity").ok_or_else(bad)?)?;
        if v.get("removed") != Some(&Value::Bool(false)) {
            return Err(bad());
        }
        Ok(EntityState {
            entity,
            row: match v.get("row") {
                Some(Value::Null) => None,
                Some(Value::Object(row)) => Some(row.clone()),
                _ => return Err(bad()),
            },
            upgrade: match v.get("upgrade") {
                None => None,
                Some(u) => Some(UpgradeState::from_value(u)?),
            },
        })
    }
}

/// `a` or `b`, whichever serialises smaller: the order-free choice between two seeds of one entity.
fn min_row(a: Row, b: &Row) -> Row {
    let sa = stringify(&Value::Object(a.clone()));
    let sb = stringify(&Value::Object(b.clone()));
    if compare_strings(&sb, &sa) == Ordering::Less {
        b.clone()
    } else {
        a
    }
}

/// One fact folded into its entity's state (`None`: nothing folded yet). Pure.
pub(crate) fn evolve(s: Option<&EntityState>, f: &Fact) -> Result<EntityState, Error> {
    let body = f.fact.parsed()?;
    let mut next = match s {
        Some(s) => s.clone(),
        None => EntityState {
            entity: body.entity()?,
            row: None,
            upgrade: None,
        },
    };
    match &body {
        Body::Seeded { row, .. } => {
            next.row = Some(match next.row.take() {
                None => row.clone(),
                Some(current) => min_row(current, row),
            });
        }
        Body::Upgrade(b) => {
            let (row, upgrade) = evolve_upgrade(
                next.row.as_ref(),
                next.upgrade.as_ref(),
                b,
                f.fact.observed_ts,
            );
            next.row = row;
            next.upgrade = Some(upgrade);
        }
    }
    Ok(next)
}

/// Entity states by entity id, in the order each entity was first folded (a JS `Map`'s order).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folded {
    order: Vec<String>,
    states: HashMap<String, EntityState>,
}

impl Folded {
    pub fn get(&self, id: &str) -> Option<&EntityState> {
        self.states.get(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.states.contains_key(id)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn insert(&mut self, id: String, state: EntityState) {
        if !self.states.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.states.insert(id, state);
    }

    /// Every entry, in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &EntityState)> {
        self.order
            .iter()
            .filter_map(|id| self.states.get(id).map(|s| (id, s)))
    }
}

/// Every entity's state, folded from `from` over `facts` in the order given.
pub fn fold_all(facts: &[Fact], from: Folded) -> Result<Folded, Error> {
    let mut states = from;
    for f in facts {
        let id = entity_id(&f.fact.entity()?);
        let next = evolve(states.get(&id), f)?;
        states.insert(id, next);
    }
    Ok(states)
}

/// The row a reader would see for this entity: `None` while it has no seed.
pub fn columns(s: &EntityState) -> Option<&Row> {
    s.row.as_ref()
}

/// [`columns`] as JSON: the shadow's `columns` cell.
pub(crate) fn columns_value(s: &EntityState) -> Value {
    columns(s).cloned().map_or(Value::Null, Value::Object)
}

/// `isDeepStrictEqual` over JSON: numbers by value (an integer equals the float of the same value), objects by their
/// key sets whatever the order.
pub(crate) fn js_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| js_equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| js_equal(v, w)))
        }
        _ => a == b,
    }
}
