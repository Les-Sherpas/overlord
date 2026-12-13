//! The db `Db::open` builds on disk is the one `testdb` copies, at `SCHEMA_VERSION`.
//!
//! What this proves: `Db::open` and `testdb` run the same steps to the same shape, and both end at `SCHEMA_VERSION`.
//! What it cannot: drift against the TS baseline. `schema.sql` is step 1 of both, so a shape this test agrees on may
//! still be the wrong shape. The baseline that would catch that was `test/core/schema-v103.json` (44 KB,
//! `{"sqlite_master": […160 rows…], "user_version": 103}`), deleted with the TS backend in 1097558d; nothing in the
//! tree reads a committed `sqlite_master` any more, so there is no golden to compare against.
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
