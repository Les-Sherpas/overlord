//! The fact kinds, the entities they belong to, and each
//! kind's body at its current schema version. Only the `upgrade` entity is followed: a stored `ticket.removed` is an
//! unknown kind, a `seeded` body of table `subject` or `queue` an error, never a silent skip.
//!
//! A body is kept as the JSON it was written as (weak schema: unknown fields pass through) and parsed into its typed
//! [`Body`] when read; zod's `parse` checks become the field reads below.

use overlord_core::Error;
use serde_json::{Map, Value};

/// A live row's columns, as `SELECT *` reads them.
pub type Row = Map<String, Value>;

/// The entity tables: which live table a fact's entity follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntityTable {
    Upgrade,
}

impl EntityTable {
    /// Every entity table.
    pub const ALL: [EntityTable; 1] = [EntityTable::Upgrade];

    pub fn name(self) -> &'static str {
        match self {
            EntityTable::Upgrade => "upgrade",
        }
    }

    /// `LIVE_TABLE`: the live table each entity table follows.
    pub(crate) fn live_table(self) -> &'static str {
        match self {
            EntityTable::Upgrade => "upgrades",
        }
    }

    fn parse(name: &str) -> Result<EntityTable, Error> {
        match name {
            "upgrade" => Ok(EntityTable::Upgrade),
            "subject" | "queue" => Err(Error::internal(format!(
                "seeded table {name} is not followed"
            ))),
            other => Err(Error::internal(format!("unknown entity table {other}"))),
        }
    }
}

/// What a fact is about: one upgrade row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Entity {
    Upgrade { id: i64 },
}

impl Entity {
    pub fn table(&self) -> EntityTable {
        match self {
            Entity::Upgrade { .. } => EntityTable::Upgrade,
        }
    }

    /// The entity as TS's `entitySchema` parses it: `{id, table}`.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        match self {
            Entity::Upgrade { id } => {
                m.insert("id".into(), Value::from(*id));
                m.insert("table".into(), Value::from("upgrade"));
            }
        }
        Value::Object(m)
    }

    pub fn from_value(v: &Value) -> Result<Entity, Error> {
        let table = str_field(v, "table", "entity")?;
        entity_of_row(EntityTable::parse(&table)?, v)
    }
}

/// One string per entity: the fold's map key and the shadow diff's label.
pub fn entity_id(e: &Entity) -> String {
    match e {
        Entity::Upgrade { id } => format!("upgrade:{id}"),
    }
}

/// The natural key of a row's `seeded` fact.
pub fn seed_key(e: &Entity) -> String {
    match e {
        Entity::Upgrade { id } => format!("upgrade:{id}"),
    }
}

/// The entity a live row of `table` is: its natural key read from the row itself.
pub(crate) fn entity_of_row(table: EntityTable, row: &Value) -> Result<Entity, Error> {
    match table {
        EntityTable::Upgrade => Ok(Entity::Upgrade {
            id: int_field(row, "id", "upgrade row")?,
        }),
    }
}

/// The fact kinds: `seeded` and the eight upgrade kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Seeded,
    UpgradeArmed,
    UpgradeRequested,
    UpgradeRetargeted,
    UpgradeCancelled,
    UpgradeFailed,
    UpgradeTold,
    UpgradeAdopted,
    ImageInstalled,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Seeded,
        Kind::UpgradeArmed,
        Kind::UpgradeRequested,
        Kind::UpgradeRetargeted,
        Kind::UpgradeCancelled,
        Kind::UpgradeFailed,
        Kind::UpgradeTold,
        Kind::UpgradeAdopted,
        Kind::ImageInstalled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Seeded => "seeded",
            Kind::UpgradeArmed => "upgrade.armed",
            Kind::UpgradeRequested => "upgrade.requested",
            Kind::UpgradeRetargeted => "upgrade.retargeted",
            Kind::UpgradeCancelled => "upgrade.cancelled",
            Kind::UpgradeFailed => "upgrade.failed",
            Kind::UpgradeTold => "upgrade.told",
            Kind::UpgradeAdopted => "upgrade.adopted",
            Kind::ImageInstalled => "image.installed",
        }
    }

    /// `isKind`: `None` for a kind this code does not know.
    pub fn parse(kind: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == kind)
    }

    /// The `schema` versions the kind is known at (`VERSIONS`): one each so far.
    fn versions(self) -> &'static [i64] {
        match self {
            Kind::Seeded
            | Kind::UpgradeArmed
            | Kind::UpgradeRequested
            | Kind::UpgradeRetargeted
            | Kind::UpgradeCancelled
            | Kind::UpgradeFailed
            | Kind::UpgradeTold
            | Kind::UpgradeAdopted
            | Kind::ImageInstalled => &[1],
        }
    }

    /// The current version: what `append` writes (`SCHEMA`).
    pub fn schema(self) -> i64 {
        1
    }
}

/// An upgrade kind's body, at its current version.
#[derive(Clone, Debug, PartialEq)]
pub enum UpgradeBody {
    Armed {
        id: i64,
        target: String,
        /// When overlordd fires it: announced at arm time, never moved.
        fire_ts: f64,
        /// The pin installed when it was armed; `None` when unread.
        installed: Option<String>,
    },
    Requested {
        id: i64,
        target: String,
        by: String,
        installed: Option<String>,
    },
    Retargeted {
        id: i64,
        target: String,
    },
    Cancelled {
        id: i64,
        by: String,
    },
    Failed {
        id: i64,
        why: String,
    },
    Told {
        id: i64,
        what: String,
    },
    /// One pin read: `descends` from `target` (git merge-base --is-ancestor), asked at the read.
    Installed {
        id: i64,
        pin: String,
        target: String,
        descends: bool,
    },
    /// The live row taken as observed truth.
    Adopted {
        id: i64,
        row: Row,
    },
}

fn opt_str(v: Option<&str>) -> Value {
    v.map_or(Value::Null, Value::from)
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
}

impl UpgradeBody {
    pub fn kind(&self) -> Kind {
        match self {
            UpgradeBody::Armed { .. } => Kind::UpgradeArmed,
            UpgradeBody::Requested { .. } => Kind::UpgradeRequested,
            UpgradeBody::Retargeted { .. } => Kind::UpgradeRetargeted,
            UpgradeBody::Cancelled { .. } => Kind::UpgradeCancelled,
            UpgradeBody::Failed { .. } => Kind::UpgradeFailed,
            UpgradeBody::Told { .. } => Kind::UpgradeTold,
            UpgradeBody::Adopted { .. } => Kind::UpgradeAdopted,
            UpgradeBody::Installed { .. } => Kind::ImageInstalled,
        }
    }

    /// The row the body is about.
    pub fn id(&self) -> i64 {
        match self {
            UpgradeBody::Armed { id, .. }
            | UpgradeBody::Requested { id, .. }
            | UpgradeBody::Retargeted { id, .. }
            | UpgradeBody::Cancelled { id, .. }
            | UpgradeBody::Failed { id, .. }
            | UpgradeBody::Told { id, .. }
            | UpgradeBody::Installed { id, .. }
            | UpgradeBody::Adopted { id, .. } => *id,
        }
    }

    /// The body as TS's callers build it (their keys sorted, as the schemas list them).
    pub fn to_value(&self) -> Value {
        match self {
            UpgradeBody::Armed {
                id,
                target,
                fire_ts,
                installed,
            } => object([
                ("fire_ts", Value::from(*fire_ts)),
                ("id", Value::from(*id)),
                ("installed", opt_str(installed.as_deref())),
                ("target", Value::from(target.as_str())),
            ]),
            UpgradeBody::Requested {
                id,
                target,
                by,
                installed,
            } => object([
                ("by", Value::from(by.as_str())),
                ("id", Value::from(*id)),
                ("installed", opt_str(installed.as_deref())),
                ("target", Value::from(target.as_str())),
            ]),
            UpgradeBody::Retargeted { id, target } => object([
                ("id", Value::from(*id)),
                ("target", Value::from(target.as_str())),
            ]),
            UpgradeBody::Cancelled { id, by } => {
                object([("by", Value::from(by.as_str())), ("id", Value::from(*id))])
            }
            UpgradeBody::Failed { id, why } => {
                object([("id", Value::from(*id)), ("why", Value::from(why.as_str()))])
            }
            UpgradeBody::Told { id, what } => object([
                ("id", Value::from(*id)),
                ("what", Value::from(what.as_str())),
            ]),
            UpgradeBody::Installed {
                id,
                pin,
                target,
                descends,
            } => object([
                ("descends", Value::from(*descends)),
                ("id", Value::from(*id)),
                ("pin", Value::from(pin.as_str())),
                ("target", Value::from(target.as_str())),
            ]),
            UpgradeBody::Adopted { id, row } => object([
                ("id", Value::from(*id)),
                ("row", Value::Object(row.clone())),
            ]),
        }
    }

    fn parse(kind: Kind, v: &Value) -> Result<UpgradeBody, Error> {
        let what = kind.as_str();
        let id = int_field(v, "id", what)?;
        let s = |k: &str| str_field(v, k, what);
        Ok(match kind {
            Kind::UpgradeArmed => UpgradeBody::Armed {
                id,
                target: s("target")?,
                fire_ts: num_field(v, "fire_ts", what)?,
                installed: opt_str_field(v, "installed", what)?,
            },
            Kind::UpgradeRequested => UpgradeBody::Requested {
                id,
                target: s("target")?,
                by: s("by")?,
                installed: opt_str_field(v, "installed", what)?,
            },
            Kind::UpgradeRetargeted => UpgradeBody::Retargeted {
                id,
                target: s("target")?,
            },
            Kind::UpgradeCancelled => UpgradeBody::Cancelled { id, by: s("by")? },
            Kind::UpgradeFailed => UpgradeBody::Failed { id, why: s("why")? },
            Kind::UpgradeTold => UpgradeBody::Told {
                id,
                what: s("what")?,
            },
            Kind::ImageInstalled => UpgradeBody::Installed {
                id,
                pin: s("pin")?,
                target: s("target")?,
                descends: v
                    .get("descends")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| bad(what, "descends", "a boolean"))?,
            },
            Kind::UpgradeAdopted => UpgradeBody::Adopted {
                id,
                row: v
                    .get("row")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(|| bad(what, "row", "an object"))?,
            },
            Kind::Seeded => return Err(Error::internal("seeded is not an upgrade kind")),
        })
    }
}

/// A body, parsed as the current version of its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// The live row's columns, and which table it came from.
    Seeded {
        table: EntityTable,
        row: Row,
    },
    Upgrade(UpgradeBody),
}

impl Body {
    pub fn kind(&self) -> Kind {
        match self {
            Body::Seeded { .. } => Kind::Seeded,
            Body::Upgrade(b) => b.kind(),
        }
    }

    /// The body as JSON: a seed is `{row, table}`.
    pub fn to_value(&self) -> Value {
        match self {
            Body::Seeded { table, row } => object([
                ("row", Value::Object(row.clone())),
                ("table", Value::from(table.name())),
            ]),
            Body::Upgrade(b) => b.to_value(),
        }
    }

    /// `parseSeeded`/`parseUpgrade`: `body` read as `kind` at version `schema` (one version each: the upcast is the
    /// identity).
    pub fn parse(kind: Kind, schema: i64, body: &Value) -> Result<Body, Error> {
        known(kind, schema)?;
        Body::parse_current(kind, body)
    }

    /// `body` read as the current version of `kind`.
    pub(crate) fn parse_current(kind: Kind, body: &Value) -> Result<Body, Error> {
        match kind {
            Kind::Seeded => Ok(Body::Seeded {
                table: EntityTable::parse(&str_field(body, "table", "seeded")?)?,
                row: body
                    .get("row")
                    .and_then(Value::as_object)
                    .cloned()
                    .ok_or_else(|| bad("seeded", "row", "an object"))?,
            }),
            _ => UpgradeBody::parse(kind, body).map(Body::Upgrade),
        }
    }

    /// The entity the body is about (`entityOf`).
    pub fn entity(&self) -> Result<Entity, Error> {
        match self {
            Body::Seeded { table, row } => entity_of_row(*table, &Value::Object(row.clone())),
            Body::Upgrade(b) => Ok(Entity::Upgrade { id: b.id() }),
        }
    }
}

/// A version missing from `VERSIONS` is refused at the read, never guessed.
pub(crate) fn known(kind: Kind, schema: i64) -> Result<(), Error> {
    if kind.versions().contains(&schema) {
        Ok(())
    } else {
        Err(Error::internal(format!(
            "fact kind {} has no schema version {schema}",
            kind.as_str()
        )))
    }
}

/// The natural key of an upgrade command: the row, and the entity's `last_seq` it was appended after.
pub fn command_key(id: i64, after: i64) -> String {
    format!("{id}:{after}")
}

/// The natural key of an `image.installed` read: one per row, pin and target.
pub fn installed_key(id: i64, pin: &str, target: &str) -> String {
    format!("{id}:{pin}:{target}")
}

fn bad(what: &str, field: &str, expected: &str) -> Error {
    Error::internal(format!("{what}: {field} is not {expected}"))
}

fn str_field(v: &Value, field: &str, what: &str) -> Result<String, Error> {
    v.get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| bad(what, field, "a string"))
}

fn opt_str_field(v: &Value, field: &str, what: &str) -> Result<Option<String>, Error> {
    match v.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        _ => Err(bad(what, field, "a string or null")),
    }
}

fn num_field(v: &Value, field: &str, what: &str) -> Result<f64, Error> {
    v.get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| bad(what, field, "a number"))
}

fn int_field(v: &Value, field: &str, what: &str) -> Result<i64, Error> {
    v.get(field)
        .and_then(Value::as_i64)
        .ok_or_else(|| bad(what, field, "an integer"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::*;

    fn row() -> Row {
        json!({"id": 7, "target": "0.4.0"})
            .as_object()
            .unwrap()
            .clone()
    }

    fn every_body() -> Vec<UpgradeBody> {
        vec![
            UpgradeBody::Armed {
                id: 7,
                target: "0.4.0".into(),
                fire_ts: 12.5,
                installed: Some("0.3.0".into()),
            },
            UpgradeBody::Requested {
                id: 7,
                target: "0.4.0".into(),
                by: "user".into(),
                installed: None,
            },
            UpgradeBody::Retargeted {
                id: 7,
                target: "0.4.1".into(),
            },
            UpgradeBody::Cancelled {
                id: 7,
                by: "Q".into(),
            },
            UpgradeBody::Failed {
                id: 7,
                why: "exit 1".into(),
            },
            UpgradeBody::Told {
                id: 7,
                what: "armed".into(),
            },
            UpgradeBody::Installed {
                id: 7,
                pin: "0.4.0".into(),
                target: "0.4.0".into(),
                descends: true,
            },
            UpgradeBody::Adopted { id: 7, row: row() },
        ]
    }

    #[test]
    fn every_body_survives_its_json_and_names_its_kind_and_row() {
        for body in every_body() {
            let kind = body.kind();
            let parsed = Body::parse(kind, kind.schema(), &body.to_value()).unwrap();
            assert_eq!(parsed, Body::Upgrade(body.clone()), "{}", kind.as_str());
            assert_eq!(parsed.kind(), kind);
            assert_eq!(parsed.to_value(), body.to_value());
            assert_eq!(parsed.entity().unwrap(), Entity::Upgrade { id: 7 });
        }
    }

    #[test]
    fn a_seed_carries_its_table_and_row_and_names_the_entity_from_the_row() {
        let seed = Body::Seeded {
            table: EntityTable::Upgrade,
            row: row(),
        };
        assert_eq!(seed.kind(), Kind::Seeded);
        let back = Body::parse(Kind::Seeded, 1, &seed.to_value()).unwrap();
        assert_eq!(back, seed);
        assert_eq!(back.entity().unwrap(), Entity::Upgrade { id: 7 });
        let err = Body::parse(Kind::Seeded, 1, &json!({"table": "upgrade"})).unwrap_err();
        assert_eq!(err.message(), "seeded: row is not an object");
    }

    #[test]
    fn a_body_with_a_field_of_the_wrong_type_is_refused_naming_the_field() {
        let cases = [
            (
                Kind::UpgradeArmed,
                json!({"id": 1, "target": "t", "fire_ts": "soon", "installed": null}),
                "upgrade.armed: fire_ts is not a number",
            ),
            (
                Kind::UpgradeArmed,
                json!({"id": 1, "target": "t", "fire_ts": 1.0, "installed": 3}),
                "upgrade.armed: installed is not a string or null",
            ),
            (
                Kind::UpgradeArmed,
                json!({"id": 1, "target": "t", "fire_ts": 1.0}),
                "upgrade.armed: installed is not a string or null",
            ),
            (
                Kind::UpgradeFailed,
                json!({"id": "1", "why": "x"}),
                "upgrade.failed: id is not an integer",
            ),
            (
                Kind::UpgradeFailed,
                json!({"id": 1}),
                "upgrade.failed: why is not a string",
            ),
            (
                Kind::ImageInstalled,
                json!({"id": 1, "pin": "p", "target": "t", "descends": "yes"}),
                "image.installed: descends is not a boolean",
            ),
            (
                Kind::UpgradeAdopted,
                json!({"id": 1, "row": []}),
                "upgrade.adopted: row is not an object",
            ),
        ];
        for (kind, body, said) in cases {
            let err = Body::parse(kind, 1, &body).unwrap_err();
            assert_eq!(err.message(), said);
        }
        let err = Body::parse_current(Kind::UpgradeTold, &json!({"id": 1})).unwrap_err();
        assert_eq!(err.message(), "upgrade.told: what is not a string");
    }

    #[test]
    fn a_version_the_code_does_not_know_is_refused_and_seeded_is_no_upgrade_kind() {
        let err = Body::parse(Kind::UpgradeTold, 2, &json!({"id": 1, "what": "x"})).unwrap_err();
        assert_eq!(
            err.message(),
            "fact kind upgrade.told has no schema version 2"
        );
        let err = UpgradeBody::parse(Kind::Seeded, &json!({"id": 1})).unwrap_err();
        assert_eq!(err.message(), "seeded is not an upgrade kind");
    }

    #[test]
    fn an_entity_is_read_from_its_table_and_a_table_that_is_not_followed_is_refused() {
        let entity = Entity::from_value(&json!({"table": "upgrade", "id": 3})).unwrap();
        assert_eq!(entity, Entity::Upgrade { id: 3 });
        assert_eq!(entity.to_value(), json!({"id": 3, "table": "upgrade"}));
        assert_eq!(entity_id(&entity), "upgrade:3");
        assert_eq!(seed_key(&entity), "upgrade:3");
        assert_eq!(entity.table().live_table(), "upgrades");
        for (table, said) in [
            ("subject", "seeded table subject is not followed"),
            ("queue", "seeded table queue is not followed"),
            ("ticket", "unknown entity table ticket"),
        ] {
            let err = Entity::from_value(&json!({"table": table, "id": 3})).unwrap_err();
            assert_eq!(err.message(), said);
        }
        let err = Entity::from_value(&json!({"id": 3})).unwrap_err();
        assert_eq!(err.message(), "entity: table is not a string");
    }

    #[test]
    fn kinds_parse_by_their_dotted_names_and_keys_are_stable() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(Kind::parse("ticket.removed"), None);
        assert_eq!(command_key(7, 2), "7:2");
        assert_eq!(installed_key(7, "0.3.0", "0.4.0"), "7:0.3.0:0.4.0");
    }
}
