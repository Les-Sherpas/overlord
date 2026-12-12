//! The db `Db::open` builds on disk is the one `testdb` copies, at `SCHEMA_VERSION`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::{Db, SCHEMA_VERSION, testdb};
use overlord_core::Env;

type Row = (String, String, String, Option<String>);

fn actual_rows(db: &Db) -> Vec<Row> {
    let mut stmt = db
        .conn()
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_db_open_builds_on_disk_what_testdb_copies() {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::empty()
        .with("HOME", dir.path().to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    let db = Db::open(&dir.path().join("state.db"), &env).unwrap();
    assert_eq!(actual_rows(&db), actual_rows(&testdb()));
    assert_eq!(db.user_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(testdb().user_version().unwrap(), SCHEMA_VERSION);
}
