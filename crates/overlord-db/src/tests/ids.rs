//! Translates the TS `nextId` cases, the TS writer child process becoming a writer thread with its own `Db::open`
//! (a connection of its own on the one WAL file, as the TS child process has). The workspaces are
//! plain inserts: `initWorkspace` is layer 06's. The pure half (`encode`, `decode`, `nextSeq`, `padId`) is
//! `overlord_core::ids`'s test.
//!
//! Beyond the TS block: `near_ids`, whose TS cases sit in the verbs' tests.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::{Arc, Barrier};
use std::thread;

use crate::ids::{NearTable, near_ids, next_id};
use crate::{Db, testdb};
use overlord_core::ids::decode;
use overlord_core::{Env, Error};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

fn add_workspace(db: &Db, key: &str) {
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?2)",
            rusqlite::params![key, T0],
        )
        .unwrap();
}

fn tx_next_id(db: &Db, workspace: &str) -> String {
    db.tx(|_| next_id(db, workspace)).unwrap()
}

#[test]
fn allocates_b_c_per_workspace_inside_a_transaction_only() {
    let db = testdb();
    add_workspace(&db, KEY);
    add_workspace(&db, "/test/other");
    let err = next_id(&db, KEY).unwrap_err();
    assert!(err.message().contains("db.tx"), "{err}");
    let ids: Vec<String> = (0..3).map(|_| tx_next_id(&db, KEY)).collect();
    assert_eq!(ids, ["B", "C", "D"]);
    assert_eq!(tx_next_id(&db, "/test/other"), "B");
}

#[test]
fn skips_the_dash_and_underscore_leaders() {
    let db = testdb();
    add_workspace(&db, KEY);
    db.conn()
        .execute(
            "INSERT OR REPLACE INTO id_seq (workspace, last) VALUES (?1, 61)",
            [KEY],
        )
        .unwrap();
    assert_eq!(tx_next_id(&db, KEY), "BA");
}

#[test]
fn two_writers_on_one_file_never_share_an_id_and_each_sees_its_own_ids_rise() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("overlord.db");
    let env = Env::empty()
        .with("HOME", dir.path().to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    add_workspace(&Db::open(&path, &env).unwrap(), KEY);
    // Both writers start allocating at once, each on a connection it opened itself.
    let start = Arc::new(Barrier::new(2));
    let writers: Vec<_> = (0..2)
        .map(|_| {
            let (path, env, start) = (path.clone(), env.clone(), Arc::clone(&start));
            thread::spawn(move || -> Result<Vec<String>, Error> {
                let db = Db::open(&path, &env)?;
                start.wait();
                (0..200).map(|_| db.tx(|_| next_id(&db, KEY))).collect()
            })
        })
        .collect();
    let outs: Vec<Vec<String>> = writers
        .into_iter()
        .map(|w| w.join().unwrap().unwrap())
        .collect();
    let all: std::collections::BTreeSet<&String> = outs.iter().flatten().collect();
    assert_eq!(all.len(), 400);
    for out in &outs {
        let ns: Vec<u64> = out.iter().map(|id| decode(id).unwrap()).collect();
        assert!(ns.windows(2).all(|w| w[0] < w[1]), "{out:?}");
    }
}

/// A subject row with id `id` and old id `old`.
fn add_subject(db: &Db, id: &str, old: Option<&str>) {
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, id, old_id, created_ts) VALUES (?1, ?2, '', ?2, ?3, ?4)",
            rusqlite::params![KEY, id, old, T0],
        )
        .unwrap();
}

#[test]
fn near_ids_names_the_case_near_misses_never_the_id_itself() {
    let db = testdb();
    add_workspace(&db, KEY);
    add_subject(&db, "Bc", Some("AB12"));
    let subjects = NearTable::Subjects;
    assert_eq!(near_ids(&db, subjects, KEY, "bc").unwrap(), ["Bc"]);
    assert_eq!(near_ids(&db, subjects, KEY, "ab12").unwrap(), ["AB12"]);
    let none: [&str; 0] = [];
    assert_eq!(near_ids(&db, subjects, KEY, "Bc").unwrap(), none);
    assert_eq!(near_ids(&db, subjects, "/elsewhere", "bc").unwrap(), none);
}
