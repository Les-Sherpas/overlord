//! The upgrade row's fold. The row is the entity state's `row`, the whole `upgrades`
//! column set; the commands evolve it under today's guards, and every pin read is kept in a grow-only set of
//! observations. After every fact the row is `landed` as soon as one observation qualifies against the row as it
//! stands then: the pin is the target, or it differs from the pin recorded at request and descends from the target
//! (#515's rule). The first outcome wins, in seq order; a landed row never opens again.

use std::cmp::Ordering;

use overlord_core::Error;
use overlord_core::compare::compare_strings;
use overlord_core::json::stringify;
use serde_json::{Map, Value, json};

use super::kinds::{Row, UpgradeBody};

/// One `image.installed` read, as the fold keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub pin: String,
    pub target: String,
    pub descends: bool,
    pub observed_ts: f64,
}

impl Observation {
    /// `{descends, observed_ts, pin, target}`, the shape the stored observation's schema parses.
    pub fn to_value(&self) -> Value {
        json!({
            "descends": self.descends,
            "observed_ts": self.observed_ts,
            "pin": self.pin,
            "target": self.target,
        })
    }

    fn from_value(v: &Value) -> Result<Observation, Error> {
        let bad = || Error::internal(format!("not an observation: {}", stringify(v)));
        Ok(Observation {
            descends: v.get("descends").and_then(Value::as_bool).ok_or_else(bad)?,
            observed_ts: v
                .get("observed_ts")
                .and_then(Value::as_f64)
                .ok_or_else(bad)?,
            pin: v
                .get("pin")
                .and_then(Value::as_str)
                .ok_or_else(bad)?
                .to_owned(),
            target: v
                .get("target")
                .and_then(Value::as_str)
                .ok_or_else(bad)?
                .to_owned(),
        })
    }
}

/// An upgrade row's observations.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct UpgradeState {
    /// Every pin read for this row, sorted and distinct by value: the same set in any order.
    pub observations: Vec<Observation>,
    /// The fold landed the row (its `outcome_ts` is then the earliest qualifying read); false for a row seeded landed.
    pub landed: bool,
}

impl UpgradeState {
    /// `{landed, observations}`.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("landed".into(), Value::Bool(self.landed));
        m.insert(
            "observations".into(),
            Value::Array(
                self.observations
                    .iter()
                    .map(Observation::to_value)
                    .collect(),
            ),
        );
        Value::Object(m)
    }

    pub fn from_value(v: &Value) -> Result<UpgradeState, Error> {
        let bad = || Error::internal(format!("not an upgrade state: {}", stringify(v)));
        Ok(UpgradeState {
            landed: v.get("landed").and_then(Value::as_bool).ok_or_else(bad)?,
            observations: v
                .get("observations")
                .and_then(Value::as_array)
                .ok_or_else(bad)?
                .iter()
                .map(Observation::from_value)
                .collect::<Result<_, _>>()?,
        })
    }
}

fn str<'a>(row: &'a Row, column: &str) -> Option<&'a str> {
    row.get(column).and_then(Value::as_str)
}

fn is_null(row: &Row, column: &str) -> bool {
    matches!(row.get(column), None | Some(Value::Null))
}

fn is_open(row: &Row) -> bool {
    is_null(row, "outcome")
}

fn is_armed_only(row: &Row) -> bool {
    is_open(row) && is_null(row, "requested_ts")
}

fn sort_key(o: &Observation) -> String {
    stringify(&json!([o.pin, o.target, o.descends, o.observed_ts]))
}

fn compare(a: &Observation, b: &Observation) -> Ordering {
    compare_strings(&sort_key(a), &sort_key(b))
}

fn with_observation(set: &[Observation], o: Observation) -> Vec<Observation> {
    let mut out = set.to_vec();
    if set.iter().all(|x| compare(x, &o) != Ordering::Equal) {
        out.push(o);
        out.sort_by(compare);
    }
    out
}

/// The reads that land `row`: the pin is its target, or a pin other than the one recorded at request that descends.
fn qualifying<'a>(row: &Row, set: &'a [Observation]) -> Vec<&'a Observation> {
    let target = str(row, "target");
    let installed = str(row, "installed");
    set.iter()
        .filter(|o| {
            Some(o.target.as_str()) == target
                && (Some(o.pin.as_str()) == target
                    || (Some(o.pin.as_str()) != installed && o.descends))
        })
        .collect()
}

fn opt(v: Option<&str>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// A new upgrade row: `id` toward `target` from `installed`, by `by`, armed at `armed_ts` to fire at `fire_ts`, or
/// requested at `requested_ts`; no outcome yet, nothing told.
struct FreshRow<'a> {
    id: i64,
    target: &'a str,
    installed: Option<&'a str>,
    by: &'a str,
    armed_ts: Option<f64>,
    fire_ts: Option<f64>,
    requested_ts: Option<f64>,
}

fn fresh_row(fresh: &FreshRow<'_>) -> Row {
    let ts = |t: Option<f64>| t.map_or(Value::Null, Value::from);
    [
        ("armed_ts", ts(fresh.armed_ts)),
        ("by", Value::from(fresh.by)),
        ("fire_ts", ts(fresh.fire_ts)),
        ("id", Value::from(fresh.id)),
        ("installed", opt(fresh.installed)),
        ("outcome", Value::Null),
        ("outcome_ts", Value::Null),
        ("requested_ts", ts(fresh.requested_ts)),
        ("target", Value::from(fresh.target)),
        ("told", Value::Null),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// Close `row` when it is open: its outcome and when.
fn close_open(row: Option<&mut Row>, outcome: String, ts: f64) {
    if let Some(r) = row.filter(|r| is_open(r)) {
        r.insert("outcome".into(), Value::from(outcome));
        r.insert("outcome_ts".into(), Value::from(ts));
    }
}

/// The row after one command, under the guards today's SQL had; observations are applied by the caller.
fn command(row: Option<&Row>, body: &UpgradeBody, ts: f64) -> Option<Row> {
    let mut next = row.cloned();
    match body {
        UpgradeBody::Armed {
            id,
            target,
            fire_ts,
            installed,
        } => {
            if row.is_none() {
                next = Some(fresh_row(&FreshRow {
                    id: *id,
                    target,
                    installed: installed.as_deref(),
                    by: "overlordd",
                    armed_ts: Some(ts),
                    fire_ts: Some(*fire_ts),
                    requested_ts: None,
                }));
            }
        }
        UpgradeBody::Requested {
            id,
            target,
            by,
            installed,
        } => match &mut next {
            None => {
                next = Some(fresh_row(&FreshRow {
                    id: *id,
                    target,
                    installed: installed.as_deref(),
                    by,
                    armed_ts: None,
                    fire_ts: None,
                    requested_ts: Some(ts),
                }));
            }
            Some(r) if is_armed_only(r) => {
                let installed = installed
                    .as_deref()
                    .or_else(|| str(r, "installed"))
                    .map(str::to_owned);
                r.insert("by".into(), Value::from(by.as_str()));
                r.insert("installed".into(), opt(installed.as_deref()));
                r.insert("requested_ts".into(), Value::from(ts));
                r.insert("target".into(), Value::from(target.as_str()));
            }
            Some(_) => {}
        },
        UpgradeBody::Retargeted { target, .. } => {
            if let Some(r) = next.as_mut().filter(|r| is_armed_only(r)) {
                r.insert("target".into(), Value::from(target.as_str()));
            }
        }
        UpgradeBody::Cancelled { by, .. } => {
            close_open(next.as_mut(), format!("cancelled by {by}"), ts);
        }
        UpgradeBody::Failed { why, .. } => close_open(next.as_mut(), format!("failed: {why}"), ts),
        UpgradeBody::Told { what, .. } => {
            if let Some(r) = next.as_mut() {
                r.insert("told".into(), Value::from(what.as_str()));
            }
        }
        UpgradeBody::Adopted { row: adopted, .. } => next = Some(adopted.clone()),
        UpgradeBody::Installed { .. } => {}
    }
    next
}

/// One upgrade fact folded into the row and its observations. Pure: no clock, nothing outside the state and the fact.
pub(crate) fn evolve_upgrade(
    row: Option<&Row>,
    state: Option<&UpgradeState>,
    body: &UpgradeBody,
    observed_ts: f64,
) -> (Option<Row>, UpgradeState) {
    let empty = UpgradeState::default();
    let before = state.unwrap_or(&empty);
    let observations = match body {
        UpgradeBody::Installed {
            pin,
            target,
            descends,
            ..
        } => with_observation(
            &before.observations,
            Observation {
                pin: pin.clone(),
                target: target.clone(),
                descends: *descends,
                observed_ts,
            },
        ),
        _ => before.observations.clone(),
    };
    // An adopted row is the truth as the live table had it: it was not landed by this fold.
    let landed_before = !matches!(body, UpgradeBody::Adopted { .. }) && before.landed;
    let unlanded = |next| {
        (
            next,
            UpgradeState {
                observations: observations.clone(),
                landed: landed_before,
            },
        )
    };
    let Some(mut next) = command(row, body, observed_ts) else {
        return unlanded(None);
    };
    let lands = qualifying(&next, &observations);
    let Some(outcome_ts) = lands
        .iter()
        .map(|o| o.observed_ts)
        .reduce(f64::min)
        .filter(|_| is_open(&next) || landed_before)
    else {
        return unlanded(Some(next));
    };
    next.insert("outcome".into(), Value::from("landed"));
    next.insert("outcome_ts".into(), Value::from(outcome_ts));
    (
        Some(next),
        UpgradeState {
            observations,
            landed: true,
        },
    )
}
