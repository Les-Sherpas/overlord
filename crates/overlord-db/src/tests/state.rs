//! The TS state suite's facts, seed and properties cases and the fold- and store-level cases of its upgrade cases,
//! with its world helpers, onto the `upgrade` entity. The subject entity is gone (Decision 15), and the queue entity
//! with the merge queue: their cases are rewritten on `upgrades` rows.
//!
//! Left out:
//! - seed: "a slug removed and dispatched again is a new ticket the old tombstone does not hide": it is about
//!   `ticket.removed` and ticket ids, which no longer exist.
//! - properties: the tombstone half of each log (`ticket.removed`), gone with the subject entity.
//! - upgrade: "the upgrade verbs append facts" (but its two store-level cases, "seeds a row before its first fact"
//!   through `append` and "S2b"), and "migration 87": layer 17 owns the verbs and the upgrade migration.
//! - doctor: layer 21's.
//!
//! The fast-check properties run over a deterministic generator (an xorshift seeded per property), with no new
//! dependency: small logs, a few hundred pure runs and 25 runs through SQLite each.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::state::{
    Body, Entity, EntityState, Fact, Folded, Kind, NewFact, ReplayField, Row, UpgradeBody, append,
    columns, command_key, entity_id, facts_of, fold_all, installed_key, project, rebuild,
    replay_check, seed_key, seed_new, shadow_diff, shadow_states, with_token,
};
use crate::{Db, testdb};
use overlord_core::json::stringify;
use serde_json::{Value, json};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

// ---- world.ts ----

/// A fresh db with one workspace and nothing else.
fn world() -> Db {
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db
}

fn add_upgrade(db: &Db, id: i64) {
    db.conn()
        .execute(
            "INSERT INTO upgrades (id, target, by, requested_ts) VALUES (?1, 'deadbee', 'Lead', ?2)",
            rusqlite::params![id, T0],
        )
        .unwrap();
}

fn count(db: &Db, table: &str) -> i64 {
    db.conn()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn obj(v: Value) -> Row {
    match v {
        Value::Object(m) => m,
        other => panic!("not an object: {other}"),
    }
}

// ---- facts.test.ts ----

/// An upgrade row's seed (the TS seeds a subject row: the subject entity is gone).
fn upgrade_seed(id: i64, target: &str) -> NewFact {
    let entity = Entity::Upgrade { id };
    NewFact {
        workspace: String::new(),
        subject: String::new(),
        key: seed_key(&entity),
        source_ts: None,
        observed_ts: T0,
        by: "test".into(),
        kind: Kind::Seeded,
        body: Body::Seeded {
            table: entity.table(),
            row: seed_row(&entity, target, None),
        }
        .to_value(),
    }
}

#[test]
fn append_stores_a_fact_once_the_same_natural_key_again_is_a_no_op() {
    let db = world();
    let seqs: Vec<i64> = append(&db, &[upgrade_seed(1, "first")])
        .unwrap()
        .iter()
        .map(|f| f.seq)
        .collect();
    assert_eq!(seqs, [1]);
    assert_eq!(append(&db, &[upgrade_seed(1, "second")]).unwrap(), []);
    let targets: Vec<Value> = facts_of(&db, 0)
        .unwrap()
        .iter()
        .map(|f| f.fact.body["row"]["target"].clone())
        .collect();
    assert_eq!(targets, [json!("first")]);
}

#[test]
fn append_rolls_the_facts_back_when_the_projector_throws() {
    let db = world();
    // An upgrade seed whose row has no id: its entity cannot be named.
    let mut broken = upgrade_seed(2, "x");
    broken.body = json!({"row": {"target": "x"}, "table": "upgrade"});
    assert!(append(&db, &[upgrade_seed(1, "ok"), broken]).is_err());
    assert_eq!(count(&db, "facts"), 0);
    assert_eq!(count(&db, "upgrade_view_shadow"), 0);
}

#[test]
fn append_refuses_to_project_outside_a_transaction() {
    let db = world();
    let fact = Fact {
        seq: 1,
        schema: 1,
        fact: upgrade_seed(1, "t"),
    };
    let err = project(&db, &[fact]).unwrap_err();
    assert!(err.message().contains("inside the transaction"), "{err}");
}

fn insert_raw_fact(db: &Db, kind: &str, schema: i64, body: &str) {
    db.conn()
        .execute(
            "INSERT INTO facts (workspace, subject, kind, key, observed_ts, by, schema, body)
             VALUES (?1, 'S', ?2, 'k', ?3, 'test', ?4, ?5)",
            rusqlite::params![KEY, kind, T0, schema, body],
        )
        .unwrap();
}

#[test]
fn a_stored_fact_this_code_does_not_follow_is_an_error_never_a_skip() {
    let db = world();
    insert_raw_fact(&db, "ticket.removed", 1, "{}");
    let err = facts_of(&db, 0).unwrap_err();
    assert_eq!(err.message(), "fact 1 has unknown kind ticket.removed");

    let db = world();
    insert_raw_fact(
        &db,
        "seeded",
        1,
        r#"{"row":{"id":"A","workspace":"/k"},"table":"subject"}"#,
    );
    let err = facts_of(&db, 0).unwrap_err();
    assert_eq!(
        err.message(),
        "fact 1: seeded table subject is not followed"
    );

    // The merge queue's entity went with the queue: a seed of its table left in a log is an error too.
    let db = world();
    insert_raw_fact(
        &db,
        "seeded",
        1,
        r#"{"row":{"pr":1,"repo":"o/r","workspace":"/k"},"table":"queue"}"#,
    );
    let err = facts_of(&db, 0).unwrap_err();
    assert_eq!(err.message(), "fact 1: seeded table queue is not followed");

    let db = world();
    insert_raw_fact(&db, "seeded", 2, r#"{"row":{"id":1},"table":"upgrade"}"#);
    let err = facts_of(&db, 0).unwrap_err();
    assert_eq!(err.message(), "fact kind seeded has no schema version 2");
}

const GUARDED_WRITES: [(&str, &str); 3] = [
    (
        "upgrade_view_shadow",
        "UPDATE upgrade_view_shadow SET last_seq = 0",
    ),
    ("upgrade_view_shadow", "DELETE FROM upgrade_view_shadow"),
    (
        "upgrade_view_shadow",
        "INSERT INTO upgrade_view_shadow (id, state, columns, last_seq) VALUES (1, '{}', '{}', 9)",
    ),
];

#[test]
fn every_write_on_a_shadow_table_outside_the_projector_throws() {
    for (table, sql) in GUARDED_WRITES {
        let db = world();
        // A row in every shadow table: a BEFORE UPDATE/DELETE trigger fires per row.
        add_upgrade(&db, 1);
        seed_new(&db, T0, "test").unwrap();
        let err = db.conn().execute(sql, []).unwrap_err();
        assert!(
            err.to_string()
                .contains(&format!("{table} is written only by the projector")),
            "{sql}: {err}"
        );
    }
}

#[test]
fn the_projector_writes_and_leaves_no_token_behind() {
    let db = world();
    add_upgrade(&db, 1);
    append(&db, &[upgrade_seed(1, "t")]).unwrap();
    assert_eq!(count(&db, "upgrade_view_shadow"), 1);
    assert_eq!(count(&db, "projector_token"), 0);
    // Holding the token, a write goes through: what the projector itself relies on.
    db.tx(|_| {
        with_token(&db, || {
            db.conn()
                .execute("UPDATE upgrade_view_shadow SET last_seq = 1", [])?;
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn a_nested_token_is_refused_by_name_not_by_a_primary_key_error() {
    let db = world();
    let err = db
        .tx(|_| with_token(&db, || with_token(&db, || Ok(0))))
        .unwrap_err();
    assert!(err.message().contains("withToken does not nest"), "{err}");
    assert_eq!(count(&db, "projector_token"), 0);
}

// ---- seed.test.ts ----

fn seeded_world() -> Db {
    let db = world();
    add_upgrade(&db, 7);
    add_upgrade(&db, 8);
    db
}

/// Every row of the live tables, to prove a repair never touches them.
fn live_tables(db: &Db) -> Vec<Row> {
    select_all(db, "SELECT * FROM upgrades ORDER BY id")
}

fn select_all(db: &Db, sql: &str) -> Vec<Row> {
    let mut stmt = db.conn().prepare(sql).unwrap();
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    stmt.query_map([], |r| {
        let mut row = Row::new();
        for (i, name) in names.iter().enumerate() {
            let v = match r.get_ref(i)? {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(n) => json!(n),
                rusqlite::types::ValueRef::Real(x) => json!(x),
                rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                rusqlite::types::ValueRef::Blob(_) => panic!("blob"),
            };
            row.insert(name.clone(), v);
        }
        Ok(row)
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn upgrade_row(db: &Db, id: i64) -> Option<Row> {
    select_all(db, &format!("SELECT * FROM upgrades WHERE id={id}"))
        .into_iter()
        .next()
}

#[test]
fn seed_new_seeds_every_row_once_and_the_shadow_then_matches_the_live_tables() {
    let db = seeded_world();
    let counts = seed_new(&db, T0, "test").unwrap();
    assert_eq!(counts.upgrade, 2);
    let counts = seed_new(&db, T0 + 60.0, "test").unwrap();
    assert_eq!(counts.upgrade, 0);
    let diff = shadow_diff(&db).unwrap();
    assert_eq!(diff.cells, []);
    assert_eq!(diff.live_only, Vec::<String>::new());
    assert_eq!(diff.shadow_only, Vec::<String>::new());
    // An upgrade's seed is filed under no ticket.
    let subjects: Vec<(String, String)> = facts_of(&db, 0)
        .unwrap()
        .into_iter()
        .map(|f| (f.fact.key, f.fact.subject))
        .collect();
    assert_eq!(
        subjects,
        [
            ("upgrade:7".to_owned(), String::new()),
            ("upgrade:8".to_owned(), String::new()),
        ]
    );
}

#[test]
fn seed_new_a_write_the_fold_does_not_own_yet_shows_in_its_owners_group() {
    let db = seeded_world();
    seed_new(&db, T0, "test").unwrap();
    db.conn()
        .execute(
            "UPDATE upgrades SET outcome='landed', told='x' WHERE id=8",
            [],
        )
        .unwrap();
    let diff = shadow_diff(&db).unwrap();
    assert_eq!((diff.by_owner.upgrade, diff.by_owner.unowned), (2, 0));
    let cells: Vec<(String, String, Value, Value)> = diff
        .cells
        .into_iter()
        .map(|c| (c.entity, c.column, c.live, c.shadow))
        .collect();
    assert_eq!(
        cells,
        [
            (
                "upgrade:8".to_owned(),
                "outcome".to_owned(),
                json!("landed"),
                Value::Null
            ),
            (
                "upgrade:8".to_owned(),
                "told".to_owned(),
                json!("x"),
                Value::Null
            ),
        ]
    );
}

#[test]
fn shadow_diff_a_column_only_the_shadow_has_is_unowned() {
    let db = seeded_world();
    seed_new(&db, T0, "test").unwrap();
    db.tx(|_| {
        with_token(&db, || {
            db.conn().execute(
                "UPDATE upgrade_view_shadow SET columns = json_set(columns, '$.legacy', 'x') WHERE id=7",
                [],
            )?;
            Ok(())
        })
    })
    .unwrap();
    let diff = shadow_diff(&db).unwrap();
    assert_eq!((diff.by_owner.upgrade, diff.by_owner.unowned), (0, 1));
    let cells: Vec<(String, String, Value, Value, &str)> = diff
        .cells
        .into_iter()
        .map(|c| (c.entity, c.column, c.live, c.shadow, c.owner.as_str()))
        .collect();
    assert_eq!(
        cells,
        [(
            "upgrade:7".to_owned(),
            "legacy".to_owned(),
            Value::Null,
            json!("x"),
            "unowned"
        )]
    );
}

#[test]
fn seed_new_a_row_added_after_the_seed_is_live_only_until_the_next_seed_new() {
    let db = seeded_world();
    seed_new(&db, T0, "test").unwrap();
    add_upgrade(&db, 9);
    assert_eq!(shadow_diff(&db).unwrap().live_only, ["upgrade:9"]);
    assert_eq!(seed_new(&db, T0 + 60.0, "test").unwrap().upgrade, 1);
    assert_eq!(shadow_diff(&db).unwrap().live_only, Vec::<String>::new());
}

#[test]
fn seed_new_never_seeds_an_entity_that_already_has_a_fact() {
    // TS: a tombstone; here an upgrade fact, which `append` seeds first.
    let db = seeded_world();
    append(
        &db,
        &[upgrade_fact(
            7,
            &command_key(7, 0),
            T0,
            &UpgradeBody::Told {
                id: 7,
                what: "x".into(),
            },
        )],
    )
    .unwrap();
    let counts = seed_new(&db, T0, "test").unwrap();
    assert_eq!(counts.upgrade, 1);
    let kinds: Vec<Kind> = facts_of(&db, 0)
        .unwrap()
        .iter()
        .map(|f| f.fact.kind)
        .collect();
    assert_eq!(kinds, [Kind::Seeded, Kind::UpgradeTold, Kind::Seeded]);
}

#[test]
fn replay_check_is_ok_after_a_seed_and_reports_a_corrupted_cell_or_last_seq_until_rebuild() {
    let db = seeded_world();
    seed_new(&db, T0, "test").unwrap();
    let report = replay_check(&db).unwrap();
    assert_eq!((report.entities, report.facts, report.ok), (2, 2, true));

    db.tx(|_| {
        with_token(&db, || {
            db.conn().execute(
                "UPDATE upgrade_view_shadow SET columns = json_set(columns, '$.told', 'wrong') WHERE id=7",
                [],
            )?;
            db.conn()
                .execute("UPDATE upgrade_view_shadow SET last_seq = 99 WHERE id=8", [])?;
            Ok(())
        })
    })
    .unwrap();
    let report = replay_check(&db).unwrap();
    assert!(!report.ok);
    let diffs: Vec<(String, ReplayField)> = report
        .diffs
        .into_iter()
        .map(|d| (d.entity, d.field))
        .collect();
    assert_eq!(
        diffs,
        [
            ("upgrade:7".to_owned(), ReplayField::Columns),
            ("upgrade:8".to_owned(), ReplayField::LastSeq),
        ]
    );

    let live = live_tables(&db);
    rebuild(&db).unwrap();
    assert!(replay_check(&db).unwrap().ok);
    assert_eq!(live_tables(&db), live);
}

#[test]
fn replay_check_reports_a_state_array_corrupted_without_changing_its_length() {
    let db = world();
    append(&db, &[armed(Some(P0), T, T0)]).unwrap();
    append(&db, &[installed(T, T, true, T0 + 30.0)]).unwrap();
    assert!(replay_check(&db).unwrap().ok);
    db.tx(|_| {
        with_token(&db, || {
            let corrupted = db.conn().execute(
                "UPDATE upgrade_view_shadow SET state = json_set(state, '$.upgrade.observations[0].pin', 'x')
                  WHERE id=1 AND json_array_length(state, '$.upgrade.observations') = 1",
                [],
            )?;
            assert_eq!(corrupted, 1);
            Ok(())
        })
    })
    .unwrap();
    let report = replay_check(&db).unwrap();
    let diffs: Vec<(String, ReplayField)> = report
        .diffs
        .into_iter()
        .map(|d| (d.entity, d.field))
        .collect();
    assert_eq!(diffs, [("upgrade:1".to_owned(), ReplayField::State)]);
}

#[test]
fn replay_check_reports_a_shadow_row_with_no_fact_extra_and_a_fact_with_no_shadow_row_missing() {
    let db = world();
    append(&db, &[armed(Some(P0), T, T0)]).unwrap();
    assert!(replay_check(&db).unwrap().ok);
    db.tx(|_| {
        with_token(&db, || {
            db.conn().execute(
                "INSERT INTO upgrade_view_shadow (id, state, columns, last_seq)
                 SELECT 77, json_set(state, '$.entity.id', 77), columns, last_seq FROM upgrade_view_shadow WHERE id=1",
                [],
            )?;
            db.conn()
                .execute("DELETE FROM upgrade_view_shadow WHERE id=1", [])?;
            Ok(())
        })
    })
    .unwrap();
    let report = replay_check(&db).unwrap();
    assert!(!report.ok);
    let diffs: Vec<(String, ReplayField, bool, bool)> = report
        .diffs
        .iter()
        .map(|d| {
            (
                d.entity.clone(),
                d.field,
                d.folded.is_null(),
                d.shadow.is_null(),
            )
        })
        .collect();
    assert_eq!(
        diffs,
        [
            ("upgrade:1".to_owned(), ReplayField::Missing, false, true),
            ("upgrade:77".to_owned(), ReplayField::Extra, true, false),
        ]
    );
    let names: Vec<&str> = [
        ReplayField::Missing,
        ReplayField::Extra,
        ReplayField::State,
        ReplayField::Columns,
        ReplayField::LastSeq,
    ]
    .into_iter()
    .map(ReplayField::as_str)
    .collect();
    assert_eq!(names, ["missing", "extra", "state", "columns", "last_seq"]);
}

// ---- upgrade.test.ts ----

const T: &str = "1111111111111111111111111111111111111111";
const U: &str = "2222222222222222222222222222222222222222";
const P: &str = "3333333333333333333333333333333333333333";
const P0: &str = "4444444444444444444444444444444444444444";

fn upgrade_fact(_id: i64, key: &str, ts: f64, body: &UpgradeBody) -> NewFact {
    NewFact {
        workspace: String::new(),
        subject: String::new(),
        key: key.to_owned(),
        source_ts: None,
        observed_ts: ts,
        by: "test".into(),
        kind: body.kind(),
        body: body.to_value(),
    }
}

fn armed(installed: Option<&str>, target: &str, ts: f64) -> NewFact {
    upgrade_fact(
        1,
        &command_key(1, 0),
        ts,
        &UpgradeBody::Armed {
            id: 1,
            target: target.into(),
            fire_ts: ts + 600.0,
            installed: installed.map(str::to_owned),
        },
    )
}

fn requested(installed: Option<&str>, target: &str) -> NewFact {
    upgrade_fact(
        1,
        &command_key(1, 1),
        T0 + 10.0,
        &UpgradeBody::Requested {
            id: 1,
            target: target.into(),
            by: "user".into(),
            installed: installed.map(str::to_owned),
        },
    )
}

fn retargeted(target: &str) -> NewFact {
    upgrade_fact(
        1,
        &command_key(1, 2),
        T0 + 5.0,
        &UpgradeBody::Retargeted {
            id: 1,
            target: target.into(),
        },
    )
}

fn failed() -> NewFact {
    upgrade_fact(
        1,
        &command_key(1, 3),
        T0 + 20.0,
        &UpgradeBody::Failed {
            id: 1,
            why: "exit 1".into(),
        },
    )
}

fn installed(pin: &str, target: &str, descends: bool, ts: f64) -> NewFact {
    upgrade_fact(
        1,
        &installed_key(1, pin, target),
        ts,
        &UpgradeBody::Installed {
            id: 1,
            pin: pin.into(),
            target: target.into(),
            descends,
        },
    )
}

fn sequenced(log: &[NewFact]) -> Vec<Fact> {
    log.iter()
        .zip(1..)
        .map(|(f, seq)| Fact {
            seq,
            schema: 1,
            fact: f.clone(),
        })
        .collect()
}

/// Row 1's visible columns after folding `log` in this order.
fn row_after(log: &[NewFact]) -> Option<Row> {
    let folded = fold_all(&sequenced(log), Folded::default()).unwrap();
    folded.get("upgrade:1").and_then(|s| columns(s).cloned())
}

fn outcome(row: Option<&Row>) -> Value {
    row.and_then(|r| r.get("outcome").cloned())
        .unwrap_or(Value::Null)
}

#[test]
fn the_upgrade_fold_lands_when_a_later_command_makes_an_earlier_read_qualify_in_either_order() {
    // The read of pin P for target U is stored while the row targets T; then the row is retargeted to U.
    let before = row_after(&[
        armed(Some(P0), T, T0),
        installed(P, U, true, T0 + 30.0),
        retargeted(U),
    ]);
    let after = row_after(&[
        armed(Some(P0), T, T0),
        retargeted(U),
        installed(P, U, true, T0 + 30.0),
    ]);
    assert_eq!(outcome(before.as_ref()), json!("landed"));
    assert_eq!(before, after);
}

#[test]
fn the_upgrade_fold_legacy_armed_without_installed_read_then_request_lands_request_then_read_stays_open()
 {
    let landed = row_after(&[
        armed(None, T, T0),
        installed(P, T, true, T0 + 30.0),
        requested(Some(P), T),
    ]);
    assert_eq!(outcome(landed.as_ref()), json!("landed"));
    let open = row_after(&[
        armed(None, T, T0),
        requested(Some(P), T),
        installed(P, T, true, T0 + 30.0),
    ]);
    assert_eq!(outcome(open.as_ref()), Value::Null);
}

#[test]
fn the_upgrade_fold_keeps_the_first_outcome_a_row_that_failed_never_lands_on_a_later_read() {
    let row = row_after(&[
        requested(Some(P0), T),
        failed(),
        installed(T, T, true, T0 + 30.0),
    ]);
    assert_eq!(outcome(row.as_ref()), json!("failed: exit 1"));
}

#[test]
fn the_upgrade_fold_515_rollback_the_pin_recorded_at_request_never_lands_an_older_target() {
    let open = row_after(&[requested(Some(P), T), installed(P, T, true, T0 + 30.0)]);
    assert_eq!(outcome(open.as_ref()), Value::Null);
    let landed = row_after(&[
        requested(Some(P), T),
        installed(P, T, true, T0 + 30.0),
        installed(T, T, true, T0 + 30.0),
    ]);
    assert_eq!(outcome(landed.as_ref()), json!("landed"));
    assert_eq!(landed.unwrap()["outcome_ts"], json!(T0 + 30.0));
}

/// A deterministic stand-in for fast-check: xorshift64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// In `0..n`.
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }

    /// A permutation of `log` with up to `max_dups` of its facts repeated.
    fn shuffled_with_duplicates(&mut self, log: &[NewFact], max_dups: usize) -> Vec<NewFact> {
        let mut all = log.to_vec();
        for _ in 0..self.below(max_dups + 1) {
            all.push(self.pick(log).clone());
        }
        self.shuffle(&mut all);
        all
    }
}

#[test]
fn the_upgrade_fold_p3_any_permutation_of_the_reads_duplicates_included_folds_to_the_same_row() {
    let mut rng = Rng(0x5eed_0001);
    for _ in 0..200 {
        let reads: Vec<NewFact> = (0..=rng.below(6))
            .map(|_| {
                let pin = *rng.pick(&[T, U, P, P0]);
                let target = *rng.pick(&[T, U]);
                let descends = rng.below(2) == 1;
                let dt = f64::from(u32::try_from(rng.below(101)).unwrap());
                installed(pin, target, descends, T0 + 30.0 + dt)
            })
            .collect();
        let shuffled = rng.shuffled_with_duplicates(&reads, 3);
        let mut a = vec![requested(Some(P0), T)];
        a.extend(shuffled);
        let mut b = vec![requested(Some(P0), T)];
        b.extend(reads);
        assert_eq!(row_after(&a), row_after(&b));
    }
}

#[test]
fn upgrade_append_seeds_a_row_before_its_first_fact_a_told_keeps_every_other_column() {
    let db = world();
    add_upgrade(&db, 7);
    append(
        &db,
        &[upgrade_fact(
            7,
            &command_key(7, 0),
            T0 + 5.0,
            &UpgradeBody::Told {
                id: 7,
                what: "failed".into(),
            },
        )],
    )
    .unwrap();
    let kinds: Vec<Kind> = facts_of(&db, 0)
        .unwrap()
        .iter()
        .map(|f| f.fact.kind)
        .collect();
    assert_eq!(kinds, [Kind::Seeded, Kind::UpgradeTold]);
    let row = upgrade_row(&db, 7).unwrap();
    assert_eq!(
        (&row["by"], &row["target"], &row["told"]),
        (&json!("Lead"), &json!("deadbee"), &json!("failed"))
    );
    assert!(replay_check(&db).unwrap().ok);
}

#[test]
fn upgrade_s2b_a_rebuild_never_writes_a_seed_back_over_a_live_row_that_moved_since() {
    let db = world();
    add_upgrade(&db, 7);
    seed_new(&db, T0, "test").unwrap();
    db.conn()
        .execute(
            "UPDATE upgrades SET outcome='landed', outcome_ts=?1 WHERE id=7",
            [T0 + 50.0],
        )
        .unwrap();
    let moved = upgrade_row(&db, 7);
    rebuild(&db).unwrap();
    assert_eq!(upgrade_row(&db, 7), moved);
}

#[test]
fn upgrade_facts_write_the_live_row_from_the_fold() {
    let db = world();
    append(&db, &[armed(Some(P0), T, T0)]).unwrap();
    append(&db, &[installed(T, T, true, T0 + 30.0)]).unwrap();
    let row = upgrade_row(&db, 1).unwrap();
    assert_eq!(
        stringify(&Value::Object(row)),
        format!(
            r#"{{"id":1,"target":"{T}","by":"overlordd","armed_ts":1800000000,"fire_ts":1800000600,"requested_ts":null,"outcome":"landed","outcome_ts":1800000030,"told":null,"installed":"{P0}"}}"#
        )
    );
    assert!(replay_check(&db).unwrap().ok);
}

// ---- properties.test.ts ----

const SQL_RUNS: usize = 25;
const PURE_RUNS: usize = 100;

fn entities() -> Vec<Entity> {
    vec![
        Entity::Upgrade { id: 1 },
        Entity::Upgrade { id: 2 },
        Entity::Upgrade { id: 3 },
        Entity::Upgrade { id: 4 },
    ]
}

/// A seed's row: a real `upgrades` row, since the projector writes it into that table.
fn seed_row(e: &Entity, title: &str, n: Option<i64>) -> Row {
    match e {
        Entity::Upgrade { id } => obj(json!({
            "armed_ts": null, "by": "prop", "fire_ts": null, "id": id, "installed": null, "outcome": null,
            "outcome_ts": null, "requested_ts": n, "target": title, "told": null,
        })),
    }
}

fn seed_of(e: &Entity, title: &str, n: Option<i64>) -> NewFact {
    NewFact {
        workspace: String::new(),
        subject: String::new(),
        key: seed_key(e),
        source_ts: None,
        observed_ts: T0,
        by: "prop".into(),
        kind: Kind::Seeded,
        body: Body::Seeded {
            table: e.table(),
            row: seed_row(e, title, n),
        }
        .to_value(),
    }
}

const TITLES: [&str; 5] = ["", "a", "b\"", "zz", "é"];

/// A log as the store could hold it: at most one seed per entity (its key).
fn log_arb(rng: &mut Rng) -> Vec<NewFact> {
    let mut all = entities();
    rng.shuffle(&mut all);
    all.truncate(1 + rng.below(all.len()));
    all.iter()
        .map(|e| {
            let title = *rng.pick(&TITLES);
            let n = rng.pick(&[None, Some(0), Some(-3), Some(7)]).to_owned();
            seed_of(e, title, n)
        })
        .collect()
}

fn plain(states: &Folded) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = states
        .iter()
        .map(|(id, s)| (id.clone(), stringify(&s.to_value())))
        .collect();
    out.sort();
    out
}

fn fold(log: &[NewFact]) -> Folded {
    fold_all(&sequenced(log), Folded::default()).unwrap()
}

fn natural_key(f: &NewFact) -> String {
    stringify(&json!([f.workspace, f.subject, f.kind.as_str(), f.key]))
}

#[test]
fn p1_replay_the_same_log_folds_to_the_same_state_pure() {
    let mut rng = Rng(0x5eed_0101);
    for _ in 0..PURE_RUNS {
        let log = log_arb(&mut rng);
        assert_eq!(plain(&fold(&log)), plain(&fold(&log)));
    }
}

#[test]
fn p1_replay_two_dbs_appended_the_same_log_hold_the_same_shadow() {
    let mut rng = Rng(0x5eed_0102);
    for _ in 0..SQL_RUNS {
        let log = log_arb(&mut rng);
        let (a, b) = (world(), world());
        append(&a, &log).unwrap();
        append(&b, &log).unwrap();
        assert_eq!(
            plain(&shadow_states(&a).unwrap()),
            plain(&shadow_states(&b).unwrap())
        );
    }
}

#[test]
fn p2_incremental_equals_rebuild_pure_persisting_the_state_as_json_at_any_cut() {
    let mut rng = Rng(0x5eed_0201);
    for _ in 0..PURE_RUNS {
        let log = log_arb(&mut rng);
        let facts = sequenced(&log);
        let cut = rng.below(facts.len() + 1);
        let persisted: Vec<(String, String)> = fold_all(&facts[..cut], Folded::default())
            .unwrap()
            .iter()
            .map(|(id, s)| (id.clone(), stringify(&s.to_value())))
            .collect();
        let mut restored = Folded::default();
        for (id, text) in persisted {
            let state = EntityState::from_value(&serde_json::from_str(&text).unwrap()).unwrap();
            restored.insert(id, state);
        }
        assert_eq!(
            plain(&fold_all(&facts[cut..], restored).unwrap()),
            plain(&fold_all(&facts, Folded::default()).unwrap())
        );
    }
}

#[test]
fn p2_incremental_equals_rebuild_through_the_projector_two_appends_at_any_cut() {
    let mut rng = Rng(0x5eed_0202);
    for _ in 0..SQL_RUNS {
        let log = log_arb(&mut rng);
        let cut = rng.below(log.len() + 1);
        let db = world();
        append(&db, &log[..cut]).unwrap();
        append(&db, &log[cut..]).unwrap();
        assert_eq!(replay_check(&db).unwrap().diffs, []);
    }
}

#[test]
fn p3_commutation_any_order_of_the_facts_duplicates_included_folds_equal() {
    let mut rng = Rng(0x5eed_0301);
    for _ in 0..PURE_RUNS {
        let log = log_arb(&mut rng);
        let shuffled = rng.shuffled_with_duplicates(&log, 4);
        assert_eq!(plain(&fold(&shuffled)), plain(&fold(&log)));
    }
}

#[test]
fn p3_commutation_even_with_two_different_seeds_for_one_entity() {
    let mut rng = Rng(0x5eed_0302);
    let e = &entities()[0];
    for _ in 0..PURE_RUNS {
        let log = [
            seed_of(e, rng.pick(&TITLES), Some(1)),
            seed_of(e, rng.pick(&TITLES), Some(2)),
        ];
        let reversed = [log[1].clone(), log[0].clone()];
        assert_eq!(plain(&fold(&reversed)), plain(&fold(&log)));
    }
}

#[test]
fn p5_idempotent_ingestion_reorders_and_duplicates_store_exactly_the_distinct_facts() {
    let mut rng = Rng(0x5eed_0501);
    for _ in 0..SQL_RUNS {
        let log = log_arb(&mut rng);
        let shuffled = rng.shuffled_with_duplicates(&log, 4);
        let db = world();
        for f in &shuffled {
            append(&db, std::slice::from_ref(f)).unwrap();
        }
        let stored = facts_of(&db, 0).unwrap();
        let mut keys: Vec<String> = stored.iter().map(|f| natural_key(&f.fact)).collect();
        keys.sort();
        let mut expected: Vec<String> = log.iter().map(natural_key).collect();
        expected.sort();
        expected.dedup();
        assert_eq!(keys, expected);
        assert_eq!(plain(&shadow_states(&db).unwrap()), plain(&fold(&log)));
    }
}

#[test]
fn entity_ids_and_state_json_keep_ts_key_order() {
    let u = Entity::Upgrade { id: 3 };
    assert_eq!(entity_id(&u), "upgrade:3");
    assert_eq!(stringify(&u.to_value()), r#"{"id":3,"table":"upgrade"}"#);
    let folded = fold(&[armed(None, T, T0)]);
    let state = folded.get("upgrade:1").unwrap();
    assert_eq!(
        stringify(&state.to_value()),
        format!(
            r#"{{"entity":{{"id":1,"table":"upgrade"}},"removed":false,"row":{{"armed_ts":1800000000,"by":"overlordd","fire_ts":1800000600,"id":1,"installed":null,"outcome":null,"outcome_ts":null,"requested_ts":null,"target":"{T}","told":null}},"upgrade":{{"landed":false,"observations":[]}}}}"#
        )
    );
}
