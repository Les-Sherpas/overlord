//! The forward-migration runner the cutover adds (`migrate`, `MIGRATIONS`, `SCHEMA_VERSION`): no TS test covers it.
//! The TS `migrate`'s own cases (a step runs once, concurrent first opens) are `tests/connect.rs`'s; these
//! pin what the Rust runner adds: `schema.sql` is step 1 of a list whose length is the schema version, and each step
//! runs with foreign keys off and ends with `PRAGMA foreign_key_check` when the connection enforces them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::Path;

use crate::{Db, MIGRATIONS, SCHEMA, SCHEMA_VERSION, Step, migrate, testdb};
use overlord_core::Env;
use rusqlite::{Connection, OptionalExtension as _};

/// A parent table another references, one row each.
const PARENT_CHILD: &str = "
    CREATE TABLE parent (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
    CREATE TABLE child (id INTEGER PRIMARY KEY, parent_id INTEGER NOT NULL REFERENCES parent(id));
    INSERT INTO parent VALUES (1, 'one');
    INSERT INTO child VALUES (10, 1);
";

/// SQLite's 12-step `ALTER TABLE` procedure on `parent`: a new table, the rows copied, the old one dropped, the new
/// one renamed into place.
const REBUILD_PARENT: &str = "
    CREATE TABLE parent_new (id INTEGER PRIMARY KEY, name TEXT NOT NULL, note TEXT NOT NULL DEFAULT '');
    INSERT INTO parent_new (id, name) SELECT id, name FROM parent;
    DROP TABLE parent;
    ALTER TABLE parent_new RENAME TO parent;
";

/// A file db a test migrates on, `synchronous=OFF` as `Db::open` leaves every test's db (`unsynced_in_tests`). A chain
/// commits once per step, up to `MIGRATIONS`' 80, and at SQLite's default `FULL` every commit fsyncs; the two tests
/// that migrate a db and then a fresh one commit ~160 times. Under llvm-cov on a loaded CI host that fsync per commit
/// is what nextest's 60 s kill caught, where the chain itself takes well under a second. The db dies with the test's
/// temp dir: nothing to keep.
fn file_db(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "synchronous", "OFF").unwrap();
    conn
}

/// The test's file db is the one a chain may cost seconds on, and only `file_db` sets that: a plain `Connection`
/// keeps SQLite's `FULL`, whose fsync per commit is what a long chain pays for. Pinned because re-inlining
/// `Connection::open` in a test would look harmless and bring the CI timeout back.
#[test]
fn a_test_file_db_skips_the_fsync_a_plain_connection_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let sync = |c: &Connection| -> i64 {
        c.pragma_query_value(None, "synchronous", |r| r.get(0))
            .unwrap()
    };
    assert_eq!(sync(&file_db(&path)), 0, "file_db turns the fsync off");
    assert_eq!(
        sync(&Connection::open(&path).unwrap()),
        2,
        "SQLite's own default is FULL"
    );
}

/// Explicit both ways: the bundled SQLite turns foreign keys on by default (`SQLITE_DEFAULT_FOREIGN_KEYS=1`).
fn enforcing() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    conn
}

/// The steps before 129, which dropped the reviewer pool: the tests of the steps that wrote its tables and columns read
/// them on the db those steps built.
const BEFORE_POOL_GONE: usize = 128;

fn foreign_keys(conn: &Connection) -> bool {
    conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap()
}

fn version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn master(conn: &Connection) -> Vec<(String, String, Option<String>)> {
    conn.prepare("SELECT type, name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn open_legacy_probes_with_missing_attribution_get_a_tracked_wake() {
    let conn = enforcing();
    migrate(&conn, &MIGRATIONS[..148]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces(key, created_ts, updated_ts) VALUES ('/test/legacy-probes', 0, 0);
         INSERT INTO sessions(workspace, name, profile, main, created_ts) VALUES
           ('/test/legacy-probes', 'Next', 'lead', 1, 0),
           ('/test/legacy-probes', 'Worker', 'worker', 0, 0);
         INSERT INTO subjects(workspace, slug, title, created_ts, session)
           VALUES ('/test/legacy-probes', 'task', 'Task', 0, 'Worker');
         INSERT INTO blockers(workspace, slug, kind, name, prose, raised_by, raised_ts, cleared_ts) VALUES
           ('/test/legacy-probes', 'task', 'wait', 'probe:rotated', '', 'OldLead', 1, NULL),
           ('/test/legacy-probes', 'task', 'wait', 'probe:current', '', 'Next', 1, NULL),
           ('/test/legacy-probes', 'task', 'wait', 'probe:ordinary', '', 'Worker', 1, NULL),
           ('/test/legacy-probes', 'task', 'wait', 'probe:user', '', 'the user', 1, NULL),
           ('/test/legacy-probes', 'task', 'wait', 'probe:already-ended', '', 'OldLead', 1, 2),
           ('/test/legacy-probes', 'task', 'wait', 'pr-checks-done', '', 'OldLead', 1, NULL);",
    ).unwrap();
    migrate(&conn, MIGRATIONS).unwrap();
    let mut stmt = conn
        .prepare("SELECT name FROM blockers WHERE tracked_probe_wake ORDER BY name")
        .unwrap();
    let tracked = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(tracked, ["probe:current", "probe:rotated"]);
}

#[test]
fn a_legacy_queued_answer_id_cannot_answer_the_question_reopened_by_migration() {
    let conn = enforcing();
    migrate(&conn, &MIGRATIONS[..148]).unwrap();
    conn.execute(
        "INSERT INTO asks (id, session, pid, request, html, created_ts, kind, urgent)
            VALUES (17, 'Lead', 0, 'ship', '{\"title\":\"Ship the replacement?\"}', 1, 'question', 'today')",
        [],
    )
    .unwrap();
    migrate(&conn, MIGRATIONS).unwrap();
    assert_eq!(
        conn.execute(
            "UPDATE asks SET state='answered' WHERE id=17 AND state='pending'",
            []
        )
        .unwrap(),
        0,
        "an answer queued before upgrade still posts id 17"
    );
    let (fresh, logical_id, title, urgent) = conn.query_row(
        "SELECT id, request, json_extract(html, '$.title'), urgent FROM asks WHERE state='pending' AND kind='question'",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)),
    ).unwrap();
    assert_ne!(fresh, 17);
    assert_eq!(
        (logical_id.as_str(), title.as_str(), urgent.as_str()),
        ("ship", "Ship the replacement?", "today")
    );
}

#[test]
fn the_schema_version_is_the_step_count_and_step_one_is_schema_sql() {
    assert_eq!(SCHEMA_VERSION, i64::try_from(MIGRATIONS.len()).unwrap());
    let stepped = Connection::open_in_memory().unwrap();
    MIGRATIONS[0](&stepped).unwrap();
    let direct = Connection::open_in_memory().unwrap();
    direct.execute_batch(SCHEMA).unwrap();
    assert_eq!(master(&stepped), master(&direct));
}

#[test]
fn a_step_rebuilds_a_referenced_table_and_foreign_keys_are_on_again_after() {
    let conn = enforcing();
    migrate(&conn, &[&|c: &Connection| c.execute_batch(PARENT_CHILD)]).unwrap();
    // What the runner spares a step: with foreign keys on, dropping the referenced table fails.
    let refused = conn.execute_batch(&format!("BEGIN; {REBUILD_PARENT} COMMIT;"));
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("FOREIGN KEY constraint failed"),
        "the rebuild needs foreign keys off"
    );
    conn.execute_batch("ROLLBACK").unwrap();

    migrate(
        &conn,
        &[
            &|c: &Connection| c.execute_batch(PARENT_CHILD),
            &|c: &Connection| c.execute_batch(REBUILD_PARENT),
        ],
    )
    .unwrap();
    assert_eq!(version(&conn), 2);
    assert!(foreign_keys(&conn));
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM child JOIN parent ON parent.id = child.parent_id WHERE note = ''"
        ),
        1
    );
}

#[test]
fn a_step_leaving_a_dangling_reference_is_refused_and_rolled_back() {
    let conn = enforcing();
    migrate(&conn, &[&|c: &Connection| c.execute_batch(PARENT_CHILD)]).unwrap();
    let err = migrate(
        &conn,
        &[
            &|c: &Connection| c.execute_batch(PARENT_CHILD),
            &|c: &Connection| c.execute_batch("DELETE FROM parent WHERE id = 1"),
        ],
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "migration 2 left a dangling reference: child row 10 has no parent row"
    );
    assert_eq!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::ConstraintViolation)
    );
    assert_eq!(version(&conn), 1);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM parent"), 1);
    assert!(foreign_keys(&conn));
}

/// `PRAGMA foreign_key_check` reports no rowid for a `WITHOUT ROWID` table (`mail_deliveries` is one).
#[test]
fn a_dangling_reference_from_a_without_rowid_table_names_no_row() {
    let conn = enforcing();
    let setup = |c: &Connection| {
        c.execute_batch(PARENT_CHILD)?;
        c.execute_batch(
            "CREATE TABLE wr (a INTEGER PRIMARY KEY, p INTEGER NOT NULL REFERENCES parent(id)) WITHOUT ROWID;
             INSERT INTO wr VALUES (1, 1);",
        )
    };
    migrate(&conn, &[&setup]).unwrap();
    let err = migrate(
        &conn,
        &[&setup, &|c: &Connection| {
            c.execute_batch("DELETE FROM child; DELETE FROM parent WHERE id = 1")
        }],
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "migration 2 left a dangling reference: wr a row has no parent row"
    );
    assert_eq!(version(&conn), 1);
    assert!(foreign_keys(&conn));
}

#[test]
fn a_failing_step_keeps_the_version_and_turns_foreign_keys_back_on() {
    let conn = enforcing();
    let err = migrate(
        &conn,
        &[
            &|c: &Connection| c.execute_batch(PARENT_CHILD),
            &|c: &Connection| c.execute_batch("CREATE TABLE parent (id INTEGER)"),
        ],
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("table parent already exists"),
        "{err}"
    );
    assert_eq!(version(&conn), 1);
    assert!(foreign_keys(&conn));
}

#[test]
fn a_connection_without_foreign_keys_keeps_them_off_and_is_not_checked() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    migrate(
        &conn,
        &[
            &|c: &Connection| c.execute_batch(PARENT_CHILD),
            &|c: &Connection| c.execute_batch("DELETE FROM parent WHERE id = 1"),
        ],
    )
    .unwrap();
    assert_eq!(version(&conn), 2);
    assert!(!foreign_keys(&conn));
}

#[test]
fn a_current_db_runs_nothing_and_keeps_foreign_keys_on() {
    let conn = enforcing();
    let steps: [Step<'_>; 1] = [&|c: &Connection| c.execute_batch(PARENT_CHILD)];
    migrate(&conn, &steps).unwrap();
    // A second run would fail on `CREATE TABLE parent`.
    migrate(&conn, &steps).unwrap();
    assert_eq!(version(&conn), 1);
    assert!(foreign_keys(&conn));
}

/// A db already current takes no lock: it migrates while another connection holds the write lock, without waiting.
#[test]
fn a_current_db_migrates_while_another_connection_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("current.db");
    let conn = file_db(&path);
    let steps: [Step<'_>; 1] = [&|c: &Connection| c.execute_batch(PARENT_CHILD)];
    migrate(&conn, &steps).unwrap();
    let writer = Connection::open(&path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    conn.busy_timeout(std::time::Duration::ZERO).unwrap();
    migrate(&conn, &steps).unwrap();
    assert_eq!(version(&conn), 1);
}

/// A db the cutover's binary built (step 1 only, `user_version` 1) opened by this code: every later step runs, and it
/// ends with the schema a fresh db has. With one step this pins nothing yet; it covers `Db::open`'s forward path from
/// step 2 on.
#[test]
fn db_open_brings_a_step_one_db_to_the_schema_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let raw = file_db(&path);
    raw.execute_batch(SCHEMA).unwrap();
    raw.pragma_update(None, "user_version", 1).unwrap();
    drop(raw);
    let env = Env::empty()
        .with("HOME", dir.path().to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    let db = Db::open(&path, &env).unwrap();
    assert_eq!(db.user_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(master(db.conn()), master(testdb().conn()));
}

/// An empty model the reset of a model setting stored before step 2 reads as no model of its own again: the row
/// inherits the workspace's model instead of naming an empty one.
#[test]
fn db_open_clears_the_empty_models_a_reset_stored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let raw = file_db(&path);
    raw.execute_batch(SCHEMA).unwrap();
    raw.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 0, 0);
         INSERT INTO agents (workspace, name, created_ts, model) VALUES ('/w', 'Ann', 0, ''), ('/w', 'Bob', 0, 'm1');
         INSERT INTO triagers (workspace, agent, created_ts, model) VALUES ('/w', 'Tri', 0, '');",
    )
    .unwrap();
    raw.pragma_update(None, "user_version", 1).unwrap();
    drop(raw);
    let env = Env::empty()
        .with("HOME", dir.path().to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    let db = Db::open(&path, &env).unwrap();
    let model =
        |sql: &str| -> Option<String> { db.conn().query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(model("SELECT model FROM sessions WHERE name='Ann'"), None);
    assert_eq!(
        model("SELECT model FROM sessions WHERE name='Bob'").as_deref(),
        Some("m1")
    );
    assert_eq!(model("SELECT model FROM sessions WHERE name='Tri'"), None);
}

/// Step 4: overlord's repository moved to `Les-Sherpas/overlord`. Its queue rows keep their places, its reviews, waits,
/// PR urls and settings follow it, a setting already under the new name wins, other repos' rows stay, and a second
/// run changes nothing.
#[test]
fn db_open_moves_overlords_rows_to_its_new_repository() {
    const OLD: &str = "spare-cycles/overlord";
    const NEW: &str = "Les-Sherpas/overlord";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let raw = file_db(&path);
    // A db every step before this one built.
    migrate(&raw, &MIGRATIONS[..3]).unwrap();
    raw.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 0, 0);
         INSERT INTO merge_queue (workspace, repo, base, pr, slug, head_sha, pos, phase, enqueued_ts, updated_ts) VALUES
           ('/w', 'spare-cycles/overlord', 'main', 676, 'prompts', 'aaa', 0, 'ci', 1, 1),
           ('/w', 'Spare-Cycles/Overlord', 'main', 677, 'cutover', 'bbb', 1, 'queued', 2, 2),
           ('/w', 'spare-cycles/raven', 'main', 88, 'raven', 'ccc', 0, 'queued', 3, 3);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts) VALUES
           ('/w', 'spare-cycles/overlord', 676, 'aaa', 'Rev', 'approved', 1);
         INSERT INTO review_requests (workspace, kind, slug, repo, pr, seq, subject, body, created_ts) VALUES
           ('/w', 'merge', 'prompts', 'spare-cycles/overlord', 676, 1, 's', 'b', 1);
         INSERT INTO merge_plan (workspace, repo, base, plan, ts) VALUES ('/w', 'spare-cycles/overlord', 'main', '{}', 1);
         INSERT INTO merge_event (workspace, repo, pr, ts, kind) VALUES ('/w', 'spare-cycles/overlord', 676, 1, 'enqueued');
         INSERT INTO merge_after (workspace, repo, pr, dep_repo, dep_pr) VALUES
           ('/w', 'spare-cycles/raven', 88, 'spare-cycles/overlord', 676);
         INSERT INTO waits (workspace, slug, agent, kind, target, declared_ts) VALUES
           ('/w', 'prompts', 'Ann', 'merged', 'https://github.com/spare-cycles/overlord/pull/676', 1),
           ('/w', 'other', 'Ann', 'merged', 'spare-cycles/raven#88', 1);
         INSERT INTO subjects (workspace, slug, created_ts, pr_url) VALUES
           ('/w', 'prompts', 1, 'https://github.com/spare-cycles/overlord/pull/676'),
           ('/w', 'raven', 1, 'https://github.com/spare-cycles/raven/pull/88');
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'merge.repo.spare-cycles/overlord.account', 'alice-dev', 1),
           ('/w', 'merge.enabled.spare-cycles/overlord#main', 'off', 1),
           ('/w', 'merge.enabled.Les-Sherpas/overlord#main', 'on', 2),
           ('/w', 'merge.repo.spare-cycles/raven.method', 'rebase', 1);",
    )
    .unwrap();
    migrate(&raw, &MIGRATIONS[..4]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        raw.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let snapshot = || {
        [
            rows(
                "SELECT repo || '#' || pr || '@' || pos || ':' || phase FROM merge_queue ORDER BY repo, pr",
            ),
            rows("SELECT repo FROM merge_reviews"),
            rows("SELECT repo FROM review_requests"),
            rows("SELECT repo FROM merge_plan"),
            rows("SELECT repo FROM merge_event"),
            rows("SELECT repo || '>' || dep_repo FROM merge_after"),
            rows("SELECT target FROM waits ORDER BY slug"),
            rows("SELECT pr_url FROM subjects ORDER BY slug"),
            rows("SELECT id || '=' || value FROM settings ORDER BY id"),
        ]
    };
    let moved = snapshot();
    assert_eq!(
        moved,
        [
            vec![
                format!("{NEW}#676@0:ci"),
                format!("{NEW}#677@1:queued"),
                "spare-cycles/raven#88@0:queued".to_owned(),
            ],
            vec![NEW.to_owned()],
            vec![NEW.to_owned()],
            vec![NEW.to_owned()],
            vec![NEW.to_owned()],
            vec![format!("spare-cycles/raven>{NEW}")],
            vec![
                "spare-cycles/raven#88".to_owned(),
                format!("https://github.com/{NEW}/pull/676"),
            ],
            vec![
                format!("https://github.com/{NEW}/pull/676"),
                "https://github.com/spare-cycles/raven/pull/88".to_owned(),
            ],
            vec![
                format!("merge.enabled.{NEW}#main=on"),
                format!("merge.repo.{NEW}.account=alice-dev"),
                "merge.repo.spare-cycles/raven.method=rebase".to_owned(),
            ],
        ]
    );
    assert!(!moved.iter().flatten().any(|row| row.contains(OLD)));
    MIGRATIONS[3](&raw).unwrap();
    assert_eq!(snapshot(), moved);
}

/// Step 25: overlord's home is `spare-cycles/overlord` again. Every row under `Les-Sherpas/overlord` follows it, queue
/// places kept; the work lane's account override goes, so the home lane merges as its registry's perso account; a row
/// already under the home name wins; real work repos' rows stay; a second run changes nothing.
#[test]
fn step_25_moves_overlords_rows_back_to_spare_cycles() {
    const OLD: &str = "Les-Sherpas/overlord";
    const NEW: &str = "spare-cycles/overlord";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let raw = file_db(&path);
    // A db every step before this one built.
    migrate(&raw, &MIGRATIONS[..24]).unwrap();
    raw.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO merge_queue (workspace, repo, base, pr, slug, head_sha, pos, phase, enqueued_ts, updated_ts) VALUES
           ('/w', 'Les-Sherpas/overlord', 'main', 775, 'merge', 'aaa', 0, 'ci', 1, 1),
           ('/w', 'les-sherpas/OVERLORD', 'main', 776, 'client', 'bbb', 1, 'queued', 2, 2),
           ('/w', 'acme/api', 'dev', 88, 'api', 'ccc', 0, 'queued', 3, 3);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts) VALUES
           ('/w', 'Les-Sherpas/overlord', 775, 'aaa', 'Rev', 'approved', 1);
         INSERT INTO review_requests (workspace, kind, slug, repo, pr, seq, subject, body, created_ts) VALUES
           ('/w', 'merge', 'merge', 'Les-Sherpas/overlord', 775, 1, 's', 'b', 1);
         INSERT INTO merge_plan (workspace, repo, base, plan, ts) VALUES ('/w', 'Les-Sherpas/overlord', 'main', '{}', 1);
         INSERT INTO merge_event (workspace, repo, pr, ts, kind) VALUES ('/w', 'Les-Sherpas/overlord', 775, 1, 'enqueued');
         INSERT INTO merge_after (workspace, repo, pr, dep_repo, dep_pr) VALUES
           ('/w', 'acme/api', 88, 'Les-Sherpas/overlord', 775);
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES
           ('/w', 'merge', 'Ann', 'merged', 'Les-Sherpas/overlord#775', 1),
           ('/w', 'api', 'Ann', 'merged', 'acme/api#88', 1);
         INSERT INTO subjects (workspace, slug, created_ts, pr_url) VALUES
           ('/w', 'merge', 1, 'https://github.com/Les-Sherpas/overlord/pull/775'),
           ('/w', 'api', 1, 'https://github.com/acme/api/pull/88');
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'merge.repo.Les-Sherpas/overlord.account', 'alice-dev', 1),
           ('/w', 'merge.repo.Les-Sherpas/overlord.method', 'rebase', 1),
           ('/w', 'merge.enabled.Les-Sherpas/overlord#main', 'off', 1),
           ('/w', 'merge.enabled.spare-cycles/overlord#main', 'on', 2),
           ('/w', 'merge.enabled.acme/api#dev', 'on', 1);",
    )
    .unwrap();
    migrate(&raw, &MIGRATIONS[..25]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        raw.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let snapshot = || {
        [
            rows(
                "SELECT repo || '#' || pr || '@' || pos || ':' || phase FROM merge_queue ORDER BY repo, pr",
            ),
            rows("SELECT repo FROM merge_reviews"),
            rows("SELECT repo FROM review_requests"),
            rows("SELECT repo FROM merge_plan"),
            rows("SELECT repo FROM merge_event"),
            rows("SELECT repo || '>' || dep_repo FROM merge_after"),
            rows("SELECT target FROM waits ORDER BY slug"),
            rows("SELECT pr_url FROM subjects ORDER BY slug"),
            rows("SELECT id || '=' || value FROM settings ORDER BY id"),
        ]
    };
    let moved = snapshot();
    assert_eq!(
        moved,
        [
            vec![
                "acme/api#88@0:queued".to_owned(),
                format!("{NEW}#775@0:ci"),
                format!("{NEW}#776@1:queued"),
            ],
            vec![NEW.to_owned()],
            vec![NEW.to_owned()],
            vec![NEW.to_owned()],
            vec![NEW.to_owned()],
            vec![format!("acme/api>{NEW}")],
            vec!["acme/api#88".to_owned(), format!("{NEW}#775"),],
            vec![
                "https://github.com/acme/api/pull/88".to_owned(),
                format!("https://github.com/{NEW}/pull/775"),
            ],
            vec![
                "merge.enabled.acme/api#dev=on".to_owned(),
                format!("merge.enabled.{NEW}#main=on"),
                format!("merge.repo.{NEW}.method=rebase"),
            ],
        ]
    );
    assert!(
        !moved
            .iter()
            .flatten()
            .any(|row| row.to_lowercase().contains(&OLD.to_lowercase()))
    );
    MIGRATIONS[24](&raw).unwrap();
    assert_eq!(snapshot(), moved);
}

/// Step 9: each todo's channel and message time, from its first citation, else from an accepted proposal's citation in
/// its source, else its source and no time.
#[test]
fn migration_9_backfills_a_todos_channel_and_message_time() {
    let conn = Connection::open_in_memory().unwrap();
    for step in MIGRATIONS.iter().take(8) {
        step(&conn).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts)
              VALUES ('/w','P','p','gmail-work:1a18bee9f2d03cb5 (https://mail.google.com/mail/u/0/#all/1a18bee9f2d03cb5)','new','',2e9,2e9);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts)
              VALUES ('/w','C','c','slack','new','',2e9,2e9);
         INSERT INTO todo_sources (workspace, todo_id, channel, msg_id, msg_ts)
              VALUES ('/w','C','slack','C0:1800000000.5',NULL);
         INSERT INTO todo_sources (workspace, todo_id, channel, msg_id, msg_ts)
              VALUES ('/w','C','whatsapp','ABC',1700000000.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts)
              VALUES ('/w','Y','y','panel','new','',2e9,2e9);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts)
              VALUES ('/w','S','s','slack','new','',2e9,2e9);
         INSERT INTO todo_sources (workspace, todo_id, channel, msg_id, msg_ts)
              VALUES ('/w','S','slack','C0:1800000000.5',NULL);",
    )
    .unwrap();
    MIGRATIONS[8](&conn).unwrap();
    let read = |id: &str| -> (String, Option<f64>) {
        conn.query_row(
            "SELECT channel, cited_ts FROM todos WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    let (channel, sent) = read("P");
    assert_eq!(channel, "gmail-work");
    assert!((sent.unwrap() - 1_793_349_033.773).abs() < 0.001);
    assert_eq!(read("C"), ("slack".to_owned(), Some(1_700_000_000.0)));
    assert_eq!(read("Y"), ("panel".to_owned(), None));
    assert_eq!(read("S"), ("slack".to_owned(), Some(1_800_000_000.5)));
}

/// Step 12: a db from before it admits `noise` as a todo state, on its own connection and on one opened before the
/// migration ran, and keeps its rows, its search index (keyed by rowid) and that index's triggers.
#[test]
fn migration_12_admits_noise_and_keeps_the_todos_and_their_search() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let conn = file_db(&path);
    migrate(&conn, &MIGRATIONS[..11]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts, title)
              VALUES ('/w','A','a lunch invite','panel','new','',100.0,100.0,'Lunch');",
    )
    .unwrap();
    let refused = conn.execute("UPDATE todos SET state='noise' WHERE id='A'", []);
    assert!(refused.is_err(), "before step 12 the CHECK refuses noise");
    let other = file_db(&path);
    assert_eq!(count(&other, "SELECT count(*) FROM todos"), 1);
    migrate(&conn, &MIGRATIONS[..12]).unwrap();
    assert_eq!(version(&conn), 12);
    other
        .execute("UPDATE todos SET state='noise' WHERE id='A'", [])
        .unwrap();
    assert!(
        conn.execute("UPDATE todos SET state='bogus' WHERE id='A'", [])
            .is_err(),
        "the CHECK still refuses an unknown state"
    );
    conn.execute(
        "INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts, title)
              VALUES ('/w','B','a dinner','panel','noise','',100.0,100.0,'Dinner')",
        [],
    )
    .unwrap();
    let found = |q: &str| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM todos_fts f JOIN todos t ON t.rowid = f.rowid WHERE todos_fts MATCH ?",
            [q],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(found("lunch"), 1);
    assert_eq!(found("dinner"), 1, "the insert trigger still indexes");
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Step 13: `investigating` is `in_progress`: the rows and their journal move, the CHECK refuses the old name, a stored
/// word moves to the new term's id (one already there wins), and the search index still finds the row.
#[test]
fn migration_13_renames_investigating_to_in_progress_in_rows_journal_check_and_words() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, &MIGRATIONS[..12]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts, title)
              VALUES ('/w','A','a lunch invite','panel','investigating','sent to the lead',100.0,100.0,'Lunch'),
                     ('/w','B','a dinner','panel','new','',100.0,100.0,'Dinner');
         INSERT INTO todo_events (workspace, todo_id, ts, state, note)
              VALUES ('/w','A',100.0,'new',''), ('/w','A',101.0,'investigating','sent to the lead');
         INSERT INTO settings (workspace, id, value, updated_ts)
              VALUES ('/w','vocab.state.todo.investigating','on it|on it',1.0),
                     ('/w','vocab.menu.todo.investigating','Old|Old',1.0),
                     ('/w','vocab.menu.todo.in_progress','Kept|Kept',1.0);",
    )
    .unwrap();
    migrate(&conn, &MIGRATIONS[..13]).unwrap();
    assert_eq!(version(&conn), 13);
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todos WHERE state='in_progress'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todo_events WHERE state='in_progress'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todo_events WHERE state='investigating'"
        ),
        0
    );
    assert!(
        conn.execute("UPDATE todos SET state='investigating' WHERE id='B'", [])
            .is_err(),
        "the CHECK refuses the old name"
    );
    conn.execute("UPDATE todos SET state='noise' WHERE id='B'", [])
        .unwrap();
    let words: Vec<(String, String)> = conn
        .prepare("SELECT id, value FROM settings WHERE id LIKE 'vocab.%' ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        words,
        [
            (
                "vocab.menu.todo.in_progress".to_owned(),
                "Kept|Kept".to_owned()
            ),
            (
                "vocab.state.todo.in_progress".to_owned(),
                "on it|on it".to_owned()
            ),
        ]
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todos_fts WHERE todos_fts MATCH 'lunch'"
        ),
        1
    );
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Step 14: `todo_followups` holds a decision without an op and a calendar change with one, and refuses either the
/// other way round.
#[test]
fn migration_14_adds_the_follow_ups_and_ties_an_op_to_a_calendar_change() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, &MIGRATIONS[..14]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);",
    )
    .unwrap();
    let insert = |kind: &str, op: Option<&str>| {
        conn.execute(
            "INSERT INTO todo_followups (workspace, todo_id, channel, msg_id, kind, op, spec, created_ts, updated_ts)
                  VALUES ('/w','A','slack','C1:1.0',?,?,'{}',1.0,1.0)",
            rusqlite::params![kind, op],
        )
    };
    insert("decision", None).unwrap();
    insert("calendar", Some("create")).unwrap();
    assert!(
        insert("calendar", None).is_err(),
        "a calendar change names its op"
    );
    assert!(
        insert("decision", Some("delete")).is_err(),
        "a decision has no op"
    );
    assert!(
        insert("calendar", Some("move")).is_err(),
        "only create, update, delete"
    );
    insert("commitment", None).unwrap();
    assert!(
        insert("commitment", Some("create")).is_err(),
        "a commitment has no op"
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todo_followups WHERE state='open'"
        ),
        3
    );
    conn.execute_batch(
        "INSERT INTO todos (workspace, id, text, source, state, created_ts, updated_ts)
              VALUES ('/w','A','t','cli','new',1.0,1.0);",
    )
    .unwrap();
    assert_eq!(
        count(&conn, "SELECT count(*) FROM todos WHERE commitment=0"),
        1,
        "a todo is not committed to"
    );
    assert!(
        conn.execute("UPDATE todos SET commitment=3", []).is_err(),
        "the flag is 0, 1 or 2"
    );
}

/// Step 15: a todo's commitment may be made by the user (`2`) and carry a deadline, a follow-up may be a `done` reply, and
/// the rows and the search index already there come through unchanged.
#[test]
fn migration_15_admits_made_commitments_their_deadline_and_done_replies() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, &MIGRATIONS[..14]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts, title, commitment)
              VALUES ('/w','A','croquettes in bulk','panel','in_progress','committed',100.0,100.0,'Croquettes',1);",
    )
    .unwrap();
    assert!(
        conn.execute("UPDATE todos SET commitment=2", []).is_err(),
        "before step 15 a commitment is only asked"
    );
    migrate(&conn, &MIGRATIONS[..15]).unwrap();
    assert_eq!(version(&conn), 15);
    conn.execute(
        "UPDATE todos SET commitment=2, due_ts=200.0 WHERE id='A'",
        [],
    )
    .unwrap();
    assert!(
        conn.execute("UPDATE todos SET commitment=3", []).is_err(),
        "the flag is 0, 1 or 2"
    );
    conn.execute(
        "INSERT INTO todo_followups (workspace, todo_id, channel, msg_id, kind, spec, created_ts, updated_ts)
              VALUES ('/w','A','whatsapp','m1','done','{}',1.0,1.0)",
        [],
    )
    .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO todo_followups (workspace, todo_id, channel, msg_id, kind, spec, created_ts, updated_ts)
                  VALUES ('/w','A','whatsapp','m1','bogus','{}',1.0,1.0)",
            [],
        )
        .is_err(),
        "the kind CHECK still refuses an unknown kind"
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todos_fts f JOIN todos t ON t.rowid = f.rowid WHERE todos_fts MATCH 'croquettes'"
        ),
        1
    );
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Step 17: a proposal keeps its message's time; a todo that showed no message time takes its citations' and
/// follow-ups' earliest one, a pending proposal its follow-ups', and a todo with a time or none to take keeps its own.
#[test]
fn migration_17_dates_the_todos_and_proposals_whose_message_time_was_lost() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, &MIGRATIONS[..16]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts, cited_ts)
              VALUES ('/w','F','f','whatsapp:9F01 (Dana)','in_progress','committed',900.0,900.0,NULL),
                     ('/w','S','s','whatsapp:9F02 (Dana)','new','',900.0,900.0,NULL),
                     ('/w','K','k','gmail-work:1a20','new','',900.0,900.0,300.0),
                     ('/w','N','n','panel','new','',900.0,900.0,NULL);
         INSERT INTO todo_followups (workspace, todo_id, channel, msg_id, msg_ts, kind, spec, created_ts, updated_ts)
              VALUES ('/w','F','whatsapp','3A31',500.0,'commitment','{}',900.0,900.0),
                     ('/w','F','whatsapp','3A33',400.0,'commitment','{}',900.0,900.0),
                     ('/w','K','gmail-work','1a20',100.0,'decision','{}',900.0,900.0),
                     ('/w','P','whatsapp','3A34',450.0,'commitment','{}',900.0,900.0);
         INSERT INTO todo_sources (workspace, todo_id, channel, msg_id, msg_ts)
              VALUES ('/w','S','whatsapp','3A35',600.0);
         INSERT INTO todo_proposals (workspace, id, level, title, source, evidence, ts)
              VALUES ('/w','P','LOW','p','whatsapp:9F04 (Dana)','e',900.0);",
    )
    .unwrap();
    migrate(&conn, &MIGRATIONS[..17]).unwrap();
    assert_eq!(version(&conn), 17);
    let cited = |id: &str| -> Option<f64> {
        conn.query_row("SELECT cited_ts FROM todos WHERE id=?", [id], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        [cited("F"), cited("S"), cited("K"), cited("N")],
        [Some(400.0), Some(600.0), Some(300.0), None]
    );
    let proposal: Option<f64> = conn
        .query_row("SELECT msg_ts FROM todo_proposals WHERE id='P'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(proposal, Some(450.0));
}

/// Step 18: a todo's journal carries its level; the lines written before it take the todo's level as it stands.
#[test]
fn migration_18_journals_the_level_its_old_lines_at_the_todo_s_level_as_it_stands() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, &MIGRATIONS[..17]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);
         INSERT INTO todos (workspace, id, text, source, state, note, created_ts, updated_ts, title, level)
              VALUES ('/w','A','a lunch invite','panel','done','',100.0,100.0,'Lunch','HIGH');
         INSERT INTO todo_events (workspace, todo_id, ts, state, note)
              VALUES ('/w','A',100.0,'new',''), ('/w','A',101.0,'done','');",
    )
    .unwrap();
    migrate(&conn, &MIGRATIONS[..18]).unwrap();
    assert_eq!(version(&conn), 18);
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM todo_events WHERE todo_id='A' AND level='HIGH'"
        ),
        2
    );
    conn.execute(
        "INSERT INTO todo_events (workspace, todo_id, ts, state) VALUES ('/w','A',102.0,'new')",
        [],
    )
    .unwrap();
    assert_eq!(
        count(&conn, "SELECT count(*) FROM todo_events WHERE level='NONE'"),
        1,
        "a line written without a level reads NONE"
    );
    assert!(
        conn.execute("UPDATE todo_events SET level='URGENT'", [])
            .is_err(),
        "the CHECK refuses a level that is none of the five"
    );
}

/// Step 20: a session whose row still records the model an earlier fallback moved it to gets a temporary override
/// carrying the model it moved from (the journal mail's "Back to its recorded model"), scoped to the ticket it holds
/// now; one no fallback touched, and the rows themselves, stay as they are. A mail whose model is the one the session
/// inherits means it had none of its own.
#[test]
fn migration_20_leaves_an_earlier_fallback_as_an_override_scoped_to_the_ticket() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn, &MIGRATIONS[..19]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts, model)
              VALUES ('/w','Lead',1.0,1.0,'anthropic/claude-opus-5-5');
         INSERT INTO agents (workspace, name, created_ts, model)
              VALUES ('/w','Fluffy',1.0,'deepseek/deepseek-v4-pro-0813:high'),
                     ('/w','Floopy',1.0,'deepseek/deepseek-v4-pro-0813:high'),
                     ('/w','Sane',1.0,'openai/gpt-5-5');
         INSERT INTO subjects (workspace, slug, title, agent, level, created_ts)
              VALUES ('/w','t0','Old','Fluffy','NONE',1.5), ('/w','t1','T','Fluffy','NONE',2.0),
                     ('/w','t2','T','Floopy','NONE',2.0);
         UPDATE subjects SET closed_ts=1.8 WHERE slug='t0';
         INSERT INTO mail_messages (workspace, sender, to_json, cc_json, subject, body, thread_id,
                                    importance, ack_required, created_ts)
              VALUES ('/w','Lead','[]','[]',
                      '[provider-fallback] Fluffy moved to deepseek/deepseek-v4-pro-0813:high',
                      'overlordd moved it to `x` in `t1`.

Back to its recorded model: `overlord agent set-model --project /w --name Fluffy --model anthropic/claude-opus-5.5:med`',
                      1,'normal',0,'2026-11-30T09:00:00.000Z'),
                     ('/w','Lead','[]','[]',
                      '[provider-fallback] Floopy moved to deepseek/deepseek-v4-pro-0813:high',
                      'overlordd moved it to `x` in `t2`.

Back to its recorded model: `overlord agent set-model --project /w --name Floopy --model anthropic/claude-opus-5-5`',
                      2,'normal',0,'2026-11-30T09:00:00.000Z');",
    )
    .unwrap();
    migrate(&conn, MIGRATIONS).unwrap();
    assert_eq!(version(&conn), SCHEMA_VERSION);
    let over = |session: &str| -> (Option<String>, Option<String>, String, String, String) {
        conn.query_row(
            "SELECT slug, configured, back, model, reason FROM model_overrides WHERE session=?",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
    };
    assert_eq!(
        over("Fluffy"),
        (
            Some("t1".to_owned()),
            Some("mimic/claude-opus-5.5:med".to_owned()),
            "mimic/claude-opus-5.5:med".to_owned(),
            "deepseek/deepseek-v4-pro-0813:high".to_owned(),
            "an earlier fallback rewrote its recorded model".to_owned()
        )
    );
    assert_eq!(
        over("Floopy"),
        (
            Some("t2".to_owned()),
            None,
            "mimic/claude-opus-5-5".to_owned(),
            "deepseek/deepseek-v4-pro-0813:high".to_owned(),
            "an earlier fallback rewrote its recorded model".to_owned()
        )
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM model_overrides WHERE session='Sane'"
        ),
        0,
        "no fallback mail: its row is its own"
    );
    assert_eq!(
        conn.query_row("SELECT model FROM sessions WHERE name='Fluffy'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "deepseek/deepseek-v4-pro-0813:high",
        "the migration records the override; the pass restores the model at the ticket boundary"
    );
}

/// A session's name, profile, main flag, instance and session file.
type Session = (String, Option<String>, i64, Option<String>, Option<String>);

/// One `scout_scans` row: workspace, source, created, scan start, scan end.
type Scan = (String, String, f64, Option<f64>, Option<f64>);

/// Step 24: the main session, the scouts, the triagers, the reviewers and the sessions become one `sessions` table, and every
/// name of one elsewhere is a session's: its columns, its values, its settings, its prompt overrides and their
/// placeholders.
#[test]
fn step_24_folds_every_role_into_sessions() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..23]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces(key, lead, lead_pane, lead_session, home, created_ts, updated_ts)
           VALUES ('/w', 'Ada', 'p-lead', '/s/lead.jsonl', '/h/lead', 1, 1);
         INSERT INTO agents(workspace, name, pane, brief, home, model, session, created_ts, retired_ts, host)
           VALUES ('/w', 'Ann', 'p-ann', '/b/ann.md', '/h/ann', 'm1', '/s/ann.jsonl', 2, NULL, 'rpc'),
                  ('/w', 'Old', NULL, NULL, NULL, NULL, NULL, 2, 9, 'rpc'),
                  ('/w', 'Sky', 'p-sky', NULL, NULL, NULL, NULL, 2, NULL, 'rpc');
         INSERT INTO scouts(workspace, source, agent, pane, brief, created_ts, scan_end_ts, session, host)
           VALUES ('/w', 'slack', 'Sky', 'p-sky', '/b/sky.md', 3, 7, '/s/sky.jsonl', 'rpc');
         INSERT INTO triagers(workspace, agent, created_ts, host) VALUES ('/w', 'Tia', 4, 'rpc');
         INSERT INTO reviewers(workspace, slot, agent, created_ts, idle_ts, host) VALUES ('/w', 'r1', 'Rev', 5, 6, 'rpc');
         INSERT INTO subjects(workspace, slug, agent, created_ts, lead_ts) VALUES ('/w', 't1', 'Ann', 1, 2);
         INSERT INTO waits(workspace, slug, agent, kind, declared_ts) VALUES ('/w', 't1', 'Ann', 'lead', 1);
         INSERT INTO settings(workspace, id, value, updated_ts)
           VALUES ('/w', 'vocab.lead', 'boss', 1), ('/w', 'vocab.agent', 'crew', 1);
         INSERT INTO strikes(workspace, agent, ts, rule, command) VALUES ('/w', 'Ann', 1, 'agent-host-reach', 'x');
         INSERT INTO prompt_overrides(id, text, default_sha, set_ts)
           VALUES ('brief', 'Hi {{ a_agent }}, ask the {{ t_lead }} {{ LEAD }}', 'x', 1);
         INSERT INTO mail_agents(workspace, name, program, model, task, created_ts)
           VALUES ('/w', 'Ada', 'agent', 'm', 'Swarm lead', '1');",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..24]).unwrap();

    let rows: Vec<Session> = c
        .prepare("SELECT name, profile, main, instance, omp_session FROM sessions ORDER BY name")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "Ada".into(),
                Some("soul".into()),
                1,
                None,
                Some("/s/lead.jsonl".into())
            ),
            (
                "Ann".into(),
                Some("worker".into()),
                0,
                None,
                Some("/s/ann.jsonl".into())
            ),
            ("Old".into(), Some("worker".into()), 0, None, None),
            (
                "Rev".into(),
                Some("reviewer".into()),
                0,
                Some("r1".into()),
                None
            ),
            (
                "Sky".into(),
                Some("scout".into()),
                0,
                Some("slack".into()),
                Some("/s/sky.jsonl".into())
            ),
            ("Tia".into(), Some("triager".into()), 0, None, None),
        ]
    );
    let one = |sql: &str| -> String { c.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(one("SELECT session FROM subjects WHERE slug='t1'"), "Ann");
    assert_eq!(one("SELECT kind FROM waits"), "main");
    assert_eq!(
        one("SELECT value FROM settings WHERE id='vocab.main-session'"),
        "boss"
    );
    assert_eq!(
        one("SELECT value FROM settings WHERE id='vocab.session'"),
        "crew"
    );
    assert_eq!(
        one("SELECT session || ':' || rule FROM strikes"),
        "Ann:session-host-reach"
    );
    assert_eq!(
        one("SELECT id || ':' || text FROM prompt_overrides"),
        "worker:Hi {{ a_session }}, ask the {{ t_main_session }} {{ MAIN }}"
    );
    assert_eq!(
        one("SELECT task FROM mail_sessions WHERE name='Ada'"),
        "Main session"
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM pragma_table_info('workspaces') WHERE name IN ('lead','lead_pane','lead_session','home')"
        ),
        0
    );
    for gone in [
        "agents",
        "scouts",
        "triagers",
        "reviewers",
        "lead_digest",
        "mail_agents",
    ] {
        assert_eq!(
            count(
                &c,
                &format!("SELECT count(*) FROM sqlite_master WHERE name='{gone}'")
            ),
            0,
            "{gone}"
        );
    }
}

/// Step 24 rebuilds `wake_events`, an `AUTOINCREMENT` table: its sequence survives, so an id it handed out (here one
/// whose row is gone) is never handed out again.
#[test]
fn step_24_keeps_a_rebuilt_tables_sequence() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..23]).unwrap();
    c.execute_batch(
        "INSERT INTO wake_events(id, project, agent, message_id) VALUES (41, '/w', 'Ann', 1), (42, '/w', 'Ann', 2);
         DELETE FROM wake_events WHERE id = 42;",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..24]).unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT seq FROM sqlite_sequence WHERE name = 'wake_events'"
        ),
        42
    );
    assert_eq!(
        count(&c, "SELECT id FROM wake_events WHERE session = 'Ann'"),
        41
    );
}

/// Step 24 is the first a past release cannot read, so a db with data is copied to `<path>.v23.bak` before it runs:
/// a rollback past it puts that copy back. A fresh db has nothing to keep.
#[test]
fn step_24_backs_up_a_db_with_data_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let conn = file_db(&path);
    migrate(&conn, &MIGRATIONS[..23]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (key, lead, created_ts, updated_ts) VALUES ('/w', 'Lead', 1.0, 1.0);",
    )
    .unwrap();
    migrate(&conn, MIGRATIONS).unwrap();
    let backup = Connection::open(dir.path().join("state.db.v23.bak")).unwrap();
    assert_eq!(version(&backup), 23);
    assert_eq!(
        count(&backup, "SELECT count(*) FROM workspaces WHERE lead='Lead'"),
        1
    );

    let fresh = dir.path().join("fresh.db");
    migrate(&file_db(&fresh), MIGRATIONS).unwrap();
    assert!(!dir.path().join("fresh.db.v23.bak").exists());
}

/// Step 26: `sessions.omp_session` is `sessions.session_file`; every session keeps its file path and the
/// old name is gone.
#[test]
fn step_26_renames_the_session_file_column_keeping_every_path() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..25]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces(key, created_ts, updated_ts) VALUES ('/w', 1, 1);
         INSERT INTO sessions(workspace, name, profile, omp_session, created_ts)
           VALUES ('/w', 'Ann', 'worker', '/s/ann.jsonl', 1), ('/w', 'Bob', 'worker', NULL, 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let files: Vec<(String, Option<String>)> = c
        .prepare("SELECT name, session_file FROM sessions ORDER BY name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        files,
        vec![
            ("Ann".to_owned(), Some("/s/ann.jsonl".to_owned())),
            ("Bob".to_owned(), None),
        ]
    );
    assert!(c.prepare("SELECT omp_session FROM sessions").is_err());
}

/// Step 27: a stored schedule in the old crontab (weekdays 0 = Monday, `last`, an open `a/step`) is croner's, the
/// same fire times; one already read alike stays as written; a stored template's Liquid-only tags are Jinja's.
#[test]
fn step_27_rewrites_old_only_schedules_and_liquid_tags() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..26]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces(key, created_ts, updated_ts) VALUES ('/w', 1, 1);
         INSERT INTO crons(workspace, name, schedule, action, created_ts, updated_ts) VALUES
           ('/w', 'old', '0 9 last * 0/2; 30 2 * * 5-6', 'backup.run', 1, 1),
           ('/w', 'same', '*/10 * * * *', 'backup.run', 1, 1);
         INSERT INTO cron_schedule(job_id, schedule, next_run) VALUES ('/w#old', '0 9 last * 0/2; 30 2 * * 5-6', 5);
         INSERT INTO prompt_overrides(id, text, default_sha, set_ts)
           VALUES ('worker', '{% unless on %}a{% elsif x %}b{% endunless %}', 'sha', 1);
         INSERT INTO rule_amendments(workspace, id, text, set_ts) VALUES ('/w', 'merge', '{% comment %}n{% endcomment %}', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..86]).unwrap();
    let text = |sql: &str| -> String { c.query_row(sql, [], |r| r.get(0)).unwrap() };
    let rewritten = "0 9 L * 1-7/2; 30 2 * * 6-7";
    assert_eq!(
        text("SELECT schedule FROM crons WHERE name = 'old'"),
        rewritten
    );
    assert_eq!(
        text("SELECT schedule FROM crons WHERE name = 'same'"),
        "*/10 * * * *"
    );
    assert_eq!(text("SELECT schedule FROM cron_schedule"), rewritten);
    // Step 80 then wraps the ruled prompt's override as the header of a TOML prompt.
    let doc: toml::Table = toml::from_str(&text("SELECT text FROM prompt_overrides")).unwrap();
    assert_eq!(
        doc["header"]["text"].as_str(),
        Some("{% if not (on) %}a{% elif x %}b{% endif %}")
    );
    assert_eq!(text("SELECT text FROM rule_amendments"), "{#n#}");
}

/// Step 28: the passkeys of the hand-written verifier are not converted: they, their challenges and sessions, and the
/// enrollment flag go, the audit and the other `web_meta` rows stay, and the two tables take webauthn-rs's state.
#[test]
fn step_28_clears_the_old_passkeys_and_reopens_the_enrollment() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..27]).unwrap();
    c.execute_batch(
        "INSERT INTO web_passkeys (id, subject, cose, alg, sign_count, created_ts) VALUES ('k', 'loup', 'pQ', -7, 3, 1);
         INSERT INTO web_challenges (id, kind, created_ts) VALUES ('c', 'login', 1);
         INSERT INTO web_sessions (id, subject, csrf, created_ts, expires_ts, minted_ts) VALUES ('s', 'loup', 'x', 1, 2, 1);
         INSERT INTO web_meta (key, value) VALUES ('enrolled', '1'), ('other', 'kept');
         INSERT INTO web_audit (ts, subject, verb, outcome) VALUES (1, 'loup', 'auth.login', 'ok');",
    )
    .unwrap();
    // Up to the step before 108, which drops the passkeys this test reads.
    migrate(&c, &MIGRATIONS[..107]).unwrap();
    for table in ["web_passkeys", "web_challenges", "web_sessions"] {
        assert_eq!(
            count(&c, &format!("SELECT count(*) FROM {table}")),
            0,
            "{table}"
        );
    }
    assert_eq!(
        count(&c, "SELECT count(*) FROM web_meta WHERE key = 'enrolled'"),
        0
    );
    assert_eq!(
        count(&c, "SELECT count(*) FROM web_meta WHERE key = 'other'"),
        1
    );
    assert_eq!(count(&c, "SELECT count(*) FROM web_audit"), 1);
    c.execute_batch(
        "INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts) VALUES ('k', 'loup', '{}', 0, 2);
         INSERT INTO web_challenges (id, kind, state, created_ts) VALUES ('c', 'login', '{}', 2);",
    )
    .unwrap();
    assert!(c.prepare("SELECT cose FROM web_passkeys").is_err());
}

/// Step 29: the merge queue gives way to merge tickets. A queue row still in its lane becomes a `requested` ticket on
/// its head, held by its ticket's session; a `done` row is dropped; the queue's tables, its fact-log seeds, its gate
/// jobs and its panel flag go; the lane switches, the ticket log and the reviews stay.
#[test]
fn step_29_turns_the_queue_rows_in_flight_into_requested_tickets() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..28]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Ann', 'worker', 0);
         INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/w', 'tickets', 'Ann', 0), ('/w', 'orphan', NULL, 0);
         INSERT INTO merge_queue (workspace, repo, base, pr, slug, head_sha, pos, phase, enqueued_ts, updated_ts, reviewer)
           VALUES ('/w', 'o/r', 'main', 1, 'tickets', 'aaa', 0, 'ci', 10, 20, 'Rev'),
                  ('/w', 'o/r', 'main', 2, 'orphan', 'bbb', 1, 'queued', 11, 21, NULL),
                  ('/w', 'o/r', 'main', 3, 'tickets', 'ccc', 2, 'done', 12, 22, NULL);
         INSERT INTO merge_after (workspace, repo, pr, dep_repo, dep_pr) VALUES ('/w', 'o/r', 2, 'o/r', 1);
         INSERT INTO merge_plan (workspace, repo, base, plan, ts) VALUES ('/w', 'o/r', 'main', '{}', 1);
         INSERT INTO merge_event (workspace, repo, pr, ts, kind) VALUES ('/w', 'o/r', 1, 1, 'enqueued');
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts) VALUES ('/w', 'o/r', 1, 'aaa', 'Rev', 'approved', 1);
         INSERT INTO facts (workspace, subject, kind, key, observed_ts, by, body) VALUES
           ('/w', '', 'seeded', 'queue:o/r#1', 1, 't', '{\"row\":{\"pr\":1},\"table\":\"queue\"}'),
           ('', '', 'seeded', 'upgrade:7', 1, 't', '{\"row\":{\"id\":7},\"table\":\"upgrade\"}');
         INSERT INTO jobs (type, payload, enqueued) VALUES ('merge.gate', '{}', 1), ('other', '{}', 1);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'merge.enabled.o/r#main', 'on', 1), ('/w', 'merge.repo.o/r.method', 'rebase', 1),
           ('/w', 'panel.section.merge', 'off', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..52]).unwrap();
    assert_eq!(version(&c), 52);
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        rows(
            "SELECT repo || '#' || pr || ' ' || base || ' ' || slug || ' ' || session || ' ' || head_sha || ' ' || state
                    || ' ' || requested_ts || ' ' || COALESCE(reviewer, '-') || ' ' || updated_ts
                    || ' ' || COALESCE(granted_ts, '-') || ' ' || COALESCE(expires_ts, '-')
               FROM merge_ticket ORDER BY pr"
        ),
        [
            "o/r#1 main tickets Ann aaa requested 10.0 Rev 20.0 - -",
            "o/r#2 main orphan  bbb requested 11.0 - 21.0 - -",
        ]
    );
    for table in [
        "merge_queue",
        "merge_after",
        "merge_plan",
        "queue_view_shadow",
    ] {
        assert_eq!(
            count(
                &c,
                &format!("SELECT count(*) FROM sqlite_master WHERE name = '{table}'")
            ),
            0,
            "{table}"
        );
    }
    assert_eq!(rows("SELECT key FROM facts"), ["upgrade:7"]);
    assert_eq!(rows("SELECT type FROM jobs"), ["other"]);
    // The lane switches stay: an off lane is granted no merge.
    assert_eq!(
        rows("SELECT id FROM settings ORDER BY id"),
        ["merge.enabled.o/r#main", "merge.repo.o/r.method"]
    );
    assert_eq!(count(&c, "SELECT count(*) FROM merge_event"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM merge_reviews"), 1);
    // The sessions admit the orchestrator, and still refuse a profile nobody runs.
    c.execute(
        "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Orch', 'orchestrator', 0)",
        [],
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'X', 'nobody', 0)",
            [],
        )
        .is_err()
    );
    // The next step turns those tickets into slots, and a second run on the db it built does nothing.
    migrate(&c, MIGRATIONS).unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(version(&c), SCHEMA_VERSION);
    assert_eq!(count(&c, "SELECT count(*) FROM merge_slot"), 2);
}

/// Step 30: each live per-source scout session becomes a `scout_scans` row with its scan times; the workspace's
/// `scout.model` is its scouts' most frequent model (ties: the one whose smallest source sorts first); the `all`
/// scout, a retired one and a triager leave no row; the removed roles' orphaned rows go; a proposal can be unsure.
#[test]
fn step_30_turns_scout_sessions_into_scout_scans_and_seeds_the_scan_model() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..29]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces(key, created_ts, updated_ts) VALUES ('/w', 1, 1), ('/x', 1, 1), ('/y', 1, 1);
         INSERT INTO sessions (workspace, name, profile, instance, model, created_ts, scan_start_ts, scan_end_ts, retired_ts) VALUES
           ('/w', 'Owl',  'scout', 'slack',      'm-b', 10, 100, 90, NULL),
           ('/w', 'Kite', 'scout', 'gmail-work', 'm-a', 11, NULL, NULL, NULL),
           ('/w', 'Wren', 'scout', 'whatsapp',   'm-b', 12, NULL, 50, NULL),
           ('/w', 'Old',  'scout', 'all',        'm-z', 9, NULL, NULL, NULL),
           ('/w', 'Gone', 'scout', 'imessage',   'm-z', 9, NULL, NULL, 5),
           ('/x', 'Fox',  'scout', 'slack',      'm-c', 20, NULL, NULL, NULL),
           ('/x', 'Tia',  'triager', NULL,       'm-t', 21, NULL, NULL, NULL),
           ('/y', 'Ant',  'scout', 'slack',      'm-a', 30, NULL, NULL, NULL),
           ('/y', 'Bee',  'scout', 'gmail-work', 'm-b', 31, NULL, NULL, NULL);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'scout.slack.retired-model', 'm-q', 1), ('/w', 'vocab.triager', 'judge', 1), ('/x', 'scout.model', 'kept', 1);
         INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
           ('scout', 't', 's', 1), ('triager', 't', 's', 1), ('worker', 't', 's', 1);
         INSERT INTO todo_proposals (workspace, id, level, title, source, evidence, ts) VALUES ('/w', 'T1', 'LOW', 't', 's', 'e', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..30]).unwrap();
    let scans: Vec<Scan> = c
        .prepare("SELECT workspace, source, created_ts, scan_start_ts, scan_end_ts FROM scout_scans ORDER BY workspace, source")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        scans,
        [
            ("/w".to_owned(), "gmail-work".to_owned(), 11.0, None, None),
            (
                "/w".to_owned(),
                "slack".to_owned(),
                10.0,
                Some(100.0),
                Some(90.0)
            ),
            (
                "/w".to_owned(),
                "whatsapp".to_owned(),
                12.0,
                None,
                Some(50.0)
            ),
            ("/x".to_owned(), "slack".to_owned(), 20.0, None, None),
            ("/y".to_owned(), "gmail-work".to_owned(), 31.0, None, None),
            ("/y".to_owned(), "slack".to_owned(), 30.0, None, None),
        ]
    );
    let model = |key: &str| -> String {
        c.query_row(
            "SELECT value FROM settings WHERE workspace=? AND id='scout.model'",
            [key],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(model("/w"), "m-b", "two scouts on m-b, one on m-a");
    assert_eq!(model("/x"), "kept", "a stored scout.model is kept");
    assert_eq!(model("/y"), "m-b", "a tie: gmail-work sorts before slack");
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM settings WHERE id LIKE 'scout.%.retired-model' OR id='vocab.triager'"
        ),
        0
    );
    assert_eq!(count(&c, "SELECT count(*) FROM prompt_overrides"), 1);
    c.execute("UPDATE todo_proposals SET unsure_ts=5 WHERE id='T1'", [])
        .unwrap();
    assert_eq!(
        count(&c, "SELECT count(*) FROM todo_proposals WHERE unsure_ts=5"),
        1
    );
    assert_eq!(
        count(&c, "SELECT count(*) FROM sessions WHERE profile='scout'"),
        8,
        "the rows stay for the boot to retire"
    );
}

/// Step 31, the Mimic step: every stored `anthropic/<id>[:level]` names `mimic/<id>[:level]` in the model settings,
/// the sessions, the workspaces and the fallback's overrides; other refs, NULLs and other rows stay; the "Delegate everything
/// to Mimic" rows go. A second run changes nothing.
#[test]
fn step_31_moves_anthropic_refs_keeping_the_level_and_drops_the_mode_rows() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..30]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces(key, created_ts, updated_ts, model) VALUES
           ('/w', 1, 1, 'anthropic/claude-opus-5-5:high'), ('/x', 1, 1, 'mimic/auto'), ('/y', 1, 1, NULL);
         INSERT INTO sessions(workspace, name, profile, main, model, created_ts) VALUES
           ('/w', 'Ada', 'soul', 1, 'anthropic/claude-haiku-5-5', 1),
           ('/w', 'Ann', 'worker', 0, 'openrouter/~x/y:max', 1),
           ('/w', 'Bob', 'worker', 0, NULL, 1);
         INSERT INTO settings(workspace, id, value, updated_ts) VALUES
           ('/w', 'reviewers.model', 'anthropic/claude-sonnet-5-5:low', 1),
           ('/w', 'watchers.model', 'anthropic/claude-sonnet-5-5:low', 1),
           ('/w', 'footprint.model', 'anthropic/claude-haiku-5-5', 1),
           ('/w', 'navigator.model', 'mimic/claude-haiku-5-5', 1),
           ('/w', 'scout.model', 'anthropic/claude-haiku-5-5:low', 1),
           ('/w', 'orchestrator.model', 'anthropic/claude-opus-5-5:high', 1),
           ('/w', 'model.fallback', 'off', 1),
           ('/w', 'model.session.Ann', 'anthropic/claude-opus-5-5:xhigh', 1),
           ('/w', 'models.mimic', 'on', 1), ('/w', 'models.mimic-tier', 'auto-max', 1),
           ('/w', 'models.mimic-moved', 'Ann', 1), ('/w', 'models.mimic-down', '1', 1),
           ('/w', 'vocab.main-session', 'anthropic/boss', 1);
         INSERT INTO model_overrides(workspace, session, slug, configured, back, model, reason, set_ts) VALUES
           ('/w', 'Ada', 't1', 'anthropic/claude-opus-5-5', 'anthropic/claude-opus-5-5:high', 'anthropic/claude-sonnet-5-5', 'refusal', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..31]).unwrap();
    // A deleted row reads as none, as a NULL does.
    let one = |sql: &str| -> Option<String> {
        c.query_row(sql, [], |r| r.get(0))
            .optional()
            .unwrap()
            .flatten()
    };
    assert_eq!(
        one("SELECT model FROM workspaces WHERE key='/w'").as_deref(),
        Some("mimic/claude-opus-5-5:high")
    );
    assert_eq!(
        one("SELECT model FROM workspaces WHERE key='/x'").as_deref(),
        Some("mimic/auto")
    );
    assert_eq!(one("SELECT model FROM workspaces WHERE key='/y'"), None);
    assert_eq!(
        one("SELECT model FROM sessions WHERE name='Ada'").as_deref(),
        Some("mimic/claude-haiku-5-5")
    );
    assert_eq!(
        one("SELECT model FROM sessions WHERE name='Ann'").as_deref(),
        Some("openrouter/~x/y:max")
    );
    assert_eq!(one("SELECT model FROM sessions WHERE name='Bob'"), None);
    let setting = |id: &str| one(&format!("SELECT value FROM settings WHERE id='{id}'"));
    assert_eq!(
        setting("reviewers.model").as_deref(),
        Some("mimic/claude-sonnet-5-5:low")
    );
    assert_eq!(
        setting("watchers.model").as_deref(),
        Some("mimic/claude-sonnet-5-5:low")
    );
    assert_eq!(
        setting("footprint.model").as_deref(),
        Some("mimic/claude-haiku-5-5")
    );
    assert_eq!(
        setting("navigator.model").as_deref(),
        Some("mimic/claude-haiku-5-5")
    );
    assert_eq!(
        setting("scout.model").as_deref(),
        Some("mimic/claude-haiku-5-5:low")
    );
    assert_eq!(
        setting("orchestrator.model").as_deref(),
        Some("mimic/claude-opus-5-5:high")
    );
    assert_eq!(
        setting("model.session.Ann").as_deref(),
        Some("mimic/claude-opus-5-5:xhigh")
    );
    assert_eq!(setting("model.fallback").as_deref(), Some("off"));
    assert_eq!(
        setting("vocab.main-session").as_deref(),
        Some("anthropic/boss"),
        "only model settings move"
    );
    for gone in [
        "models.mimic",
        "models.mimic-tier",
        "models.mimic-moved",
        "models.mimic-down",
    ] {
        assert_eq!(setting(gone), None, "{gone}");
    }
    assert_eq!(
        one("SELECT configured || ' ' || back || ' ' || model FROM model_overrides").as_deref(),
        Some("mimic/claude-opus-5-5 mimic/claude-opus-5-5:high mimic/claude-sonnet-5-5")
    );
    MIGRATIONS[30](&c).unwrap();
    assert_eq!(
        one("SELECT model FROM workspaces WHERE key='/w'").as_deref(),
        Some("mimic/claude-opus-5-5:high")
    );
}

/// Step 32: `session_names` holds every name the mail backend registered and every name a session carries, case-folded
/// once, so none is picked or given twice.
#[test]
fn step_32_reserves_the_names_mail_and_sessions_already_hold() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..31]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Ann', 'worker', 0), ('/w', 'Bea', 'worker', 0);
         INSERT INTO mail_sessions (workspace, name, program, model, task, created_ts)
           VALUES ('/w', 'ann', 'p', 'm', 't', '2026-01-01T00:00:00Z'), ('/w', 'Cid', 'p', 'm', 't', '2026-01-01T00:00:00Z');",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(version(&c), SCHEMA_VERSION);
    let names: Vec<String> = c
        .prepare("SELECT name FROM session_names ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(names.len(), 3);
    assert!(names.contains(&"Bea".to_owned()) && names.contains(&"Cid".to_owned()));
    // `session_names` is BINARY (step 102): the row is `Ann` as the session wrote it, and `ANN` is not a row.
    assert_eq!(
        count(&c, "SELECT count(*) FROM session_names WHERE name = 'Ann'"),
        1
    );
    assert_eq!(
        count(&c, "SELECT count(*) FROM session_names WHERE name = 'ANN'"),
        0
    );
}

/// Step 33: the mailbox, the wake and their reply state go: every mail and wake table is dropped, `quiet_wakes` is
/// `starting_tickets`, the subjects' thread and reply columns and the pushes' message id go, and the rows that named
/// the mailbox (a `main` wait, the `messaging.backend` setting, a `mail.send` job and cron, the `mail` and `inbox`
/// amendments) are deleted. A stored override's `{{ MAIL_START }}` reads `{{ PEERS_START }}`.
#[test]
fn step_33_drops_the_mailbox_and_points_overrides_at_the_peers_rule() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..32]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Ann', 'worker', 0);
         INSERT INTO mail_messages (id, workspace, sender, to_json, cc_json, subject, body, thread_id, importance, ack_required, created_ts)
           VALUES (1, '/w', 'Ann', '[]', '[]', 's', 'b', 1, 'normal', 0, 't');
         INSERT INTO mail_deliveries (workspace, session, message_id, kind) VALUES ('/w', 'Ann', 1, 'to');
         INSERT INTO mail_aliases (workspace, backend, name, alias) VALUES ('/w', 'raven', 'Ann', 'a');
         INSERT INTO mail_sessions (workspace, name, program, model, task, created_ts) VALUES ('/w', 'Ann', 'p', 'm', 't', 't');
         INSERT INTO wake_events (project, session, message_id) VALUES ('/w', 'Ann', 1);
         INSERT INTO wake_cursors (field, cursor) VALUES ('/w:Ann', 1);
         INSERT INTO quiet_wakes (project, session, slug, ts) VALUES ('/w', 'Ann', 's1', 5);
         INSERT INTO subjects (workspace, slug, session, thread_id, created_ts, last_reply_id, last_reply_ts, reply_ack_ts, main_ts)
           VALUES ('/w', 's1', 'Ann', '1', 0, 1, 1, 1, 1);
         INSERT INTO supervisor_pushes (workspace, kind, slug, session, mark, text, message_id, ts)
           VALUES ('/w', 'nudge', 's1', 'Ann', 'm', 't', 1, 0);
         INSERT INTO waits (workspace, slug, session, kind, declared_ts) VALUES ('/w', 's1', 'Ann', 'main', 0), ('/w', 's1', 'Ann', 'merged', 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES ('/w', 'messaging.backend', 'raven', 0), ('/w', 'merge.enabled', 'on', 0);
         INSERT INTO jobs (type, payload, enqueued) VALUES ('mail.send', '{}', 0), ('backup.run', '{}', 0);
         INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts)
           VALUES ('/w', 'mail', '0 * * * *', 'mail.send', 0, 0), ('/w', 'backup', '0 * * * *', 'backup.run', 0, 0);
         INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES ('worker', 'a\n{{ MAIL_START }}\nb', 's', 0);
         INSERT INTO rule_amendments (workspace, id, text, set_ts)
           VALUES ('/w', 'mail', 'm', 0), ('/w', 'inbox', 'i', 0), ('/w', 'merge', 'see {{ MAIL_START }}', 0);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..86]).unwrap();
    assert_eq!(version(&c), 86);
    for table in [
        "mail_deliveries",
        "mail_messages",
        "mail_aliases",
        "mail_sessions",
        "wake_events",
        "wake_cursors",
        "quiet_wakes",
    ] {
        assert_eq!(
            count(
                &c,
                &format!("SELECT count(*) FROM sqlite_master WHERE tbl_name = '{table}'")
            ),
            0,
            "{table}"
        );
    }
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM starting_tickets WHERE project='/w' AND session='Ann' AND slug='s1' AND ts=5"
        ),
        1
    );
    let columns = |table: &str| -> Vec<String> {
        c.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let subjects = columns("subjects");
    for gone in [
        "thread_id",
        "last_reply_id",
        "last_reply_ts",
        "reply_ack_ts",
        "main_ts",
    ] {
        assert!(!subjects.contains(&gone.to_owned()), "{gone}");
    }
    assert!(subjects.contains(&"pending_brief".to_owned()));
    assert!(!columns("supervisor_pushes").contains(&"message_id".to_owned()));
    assert_eq!(count(&c, "SELECT count(*) FROM subjects"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM supervisor_pushes"), 1);
    let texts = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(texts("SELECT kind FROM waits"), ["merged"]);
    assert_eq!(texts("SELECT id FROM settings"), ["merge.enabled"]);
    assert_eq!(texts("SELECT type FROM jobs"), ["backup.run"]);
    assert_eq!(texts("SELECT action FROM crons"), ["backup.run"]);
    // Step 80 then wraps the worker's override, free text, as the header of a TOML prompt.
    let worker: toml::Table =
        toml::from_str(&texts("SELECT text FROM prompt_overrides")[0]).unwrap();
    assert_eq!(
        worker["header"]["text"].as_str(),
        Some("a\n{{ PEERS_START }}\nb")
    );
    assert_eq!(
        texts("SELECT id || ': ' || text FROM rule_amendments"),
        ["merge: see {{ PEERS_START }}"]
    );
    // A second run on the db it built does nothing.
    migrate(&c, &MIGRATIONS[..86]).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM starting_tickets"), 1);
}

/// Step 37: a closed ticket's watcher state reads how it closed at full progress (`merged` on its merged pull request,
/// else `closed`), summed up by the note written with the close; an open ticket's and an already final one's stay, and
/// the history keeps its points.
#[test]
fn step_37_stamps_each_closed_tickets_final_watcher_state() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..36]).unwrap();
    let mid = |status: &str, progress: f64| {
        format!(
            r#"{{"updated_at":"t","current_status":"{status}","previous_status":"x","summary":"s","progress":{progress},"confidence":{{"value":0.8,"reason":"r"}}}}"#
        )
    };
    c.execute_batch(&format!(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Ann', 'worker', 0);
         INSERT INTO subjects (workspace, slug, session, created_ts, closed_ts, pr_number, pr_url) VALUES
           ('/w', 'merged', 'Ann', 0, 1796482362.5, 887, 'https://github.com/o/r/pull/887'),
           ('/w', 'noted', 'Ann', 0, 100, NULL, NULL),
           ('/w', 'bare', 'Ann', 0, 100, 5, NULL),
           ('/w', 'final', 'Ann', 0, 100, NULL, NULL),
           ('/w', 'stateless', 'Ann', 0, 100, NULL, NULL),
           ('/w', 'open', 'Ann', 0, NULL, NULL, NULL);
         INSERT INTO merge_ticket (workspace, repo, base, pr, slug, session, head_sha, state, requested_ts, updated_ts)
           VALUES ('/w', 'o/r', 'main', 887, 'merged', 'Ann', 'h', 'merged', 0, 0),
                  ('/w', 'o/r', 'main', 5, 'bare', 'Ann', 'h', 'requested', 0, 0);
         INSERT INTO merge_event (workspace, repo, pr, ts, kind, detail) VALUES ('/w', 'o/r', 887, 50, 'merged', 'abc');
         INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES
           ('/w', 'noted', 'Ann', 'An older note.', 90), ('/w', 'noted', 'Ann', 'Report published.', 100);
         INSERT INTO watchers (workspace, slug, state) VALUES
           ('/w', 'merged', '{}'), ('/w', 'noted', '{}'), ('/w', 'bare', '{}'), ('/w', 'final', '{}'),
           ('/w', 'open', '{}'), ('/w', 'stateless', NULL);
         INSERT INTO watcher_history (workspace, slug, ts, state) VALUES ('/w', 'merged', 40, '{}');",
        mid("researching", 0.95),
        mid("implementing", 0.5),
        mid("reviewing", 0.8),
        mid("closed", 1.0),
        mid("implementing", 0.4),
        mid("researching", 0.95),
    ))
    .unwrap();
    migrate(&c, &MIGRATIONS[..37]).unwrap();
    assert_eq!(version(&c), 37);
    let state = |slug: &str| -> serde_json::Value {
        let text: String = c
            .query_row(
                "SELECT state FROM watchers WHERE workspace='/w' AND slug=?",
                [slug],
                |r| r.get(0),
            )
            .unwrap();
        serde_json::from_str(&text).unwrap()
    };
    let merged = state("merged");
    assert_eq!(merged["current_status"], "merged");
    assert_eq!(merged["previous_status"], "researching");
    assert_eq!(merged["progress"], 1.0);
    assert_eq!(merged["summary"], "PR #887 merged.");
    assert_eq!(merged["updated_at"], "2026-12-05T14:52:42Z");
    assert_eq!(merged["confidence"]["value"], 1.0);
    let noted = state("noted");
    assert_eq!(noted["current_status"], "closed");
    assert_eq!(noted["summary"], "Report published.");
    assert_eq!(noted["progress"], 1.0);
    // A pull request never merged: the close is no merge.
    assert_eq!(state("bare")["current_status"], "closed");
    assert_eq!(state("bare")["summary"], "Closed.");
    assert_eq!(
        state("final")["previous_status"],
        "x",
        "already final: untouched"
    );
    // A watcher that never ran reads the close too, as `tickets::close` stamps it.
    assert_eq!(state("stateless")["current_status"], "closed");
    assert_eq!(state("stateless")["previous_status"], "not started");
    assert_eq!(state("open")["current_status"], "implementing");
    assert_eq!(state("open")["progress"], 0.4);
    assert_eq!(count(&c, "SELECT count(*) FROM watcher_history"), 1);
}

/// Step 39: call markup a model leaked into a stored state's free text is cut off in `watchers` and `watcher_history`;
/// a row without markup (even one with angle brackets in prose) stays byte for byte, and a second run changes nothing.
#[test]
fn step_39_cuts_leaked_call_markup_from_stored_states() {
    let leak = r#"</parameter> <parameter name=\"progress\">0.93"#;
    let state = |summary: &str, reason: &str, waiting_on: &str| {
        format!(
            r#"{{"updated_at":"t","current_status":"waiting","waiting_on":"{waiting_on}","previous_status":"x","summary":"{summary}","progress":0.9,"confidence":{{"value":0.8,"reason":"{reason}"}}}}"#
        )
    };
    let dirty = state(
        &format!("Final stack merge remains.{leak}"),
        &format!("Read cleanly.{leak}"),
        &format!("CI on #7{leak}"),
    );
    let clean = state(
        "Changed Vec<T> to Option<Vec<T>>.",
        "Read cleanly.",
        "CI on #7",
    );
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..38]).unwrap();
    c.execute_batch("INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);")
        .unwrap();
    for (slug, text) in [("dirty", &dirty), ("clean", &clean)] {
        c.execute(
            "INSERT INTO watchers (workspace, slug, state) VALUES ('/w', ?1, ?2)",
            (slug, text),
        )
        .unwrap();
        c.execute(
            "INSERT INTO watcher_history (workspace, slug, ts, state) VALUES ('/w', ?1, 10, ?2), ('/w', ?1, 20, ?2)",
            (slug, text),
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO watchers (workspace, slug, state) VALUES ('/w', 'none', NULL)",
        [],
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..39]).unwrap();
    assert_eq!(version(&c), 39);

    let stored = |sql: &str, slug: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([slug], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let watchers = "SELECT state FROM watchers WHERE slug = ?";
    let history = "SELECT state FROM watcher_history WHERE slug = ? ORDER BY ts";
    for text in stored(watchers, "dirty")
        .into_iter()
        .chain(stored(history, "dirty"))
    {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["summary"], "Final stack merge remains.");
        assert_eq!(value["confidence"]["reason"], "Read cleanly.");
        assert_eq!(value["waiting_on"], "CI on #7");
        assert_eq!(value["progress"], 0.9);
        assert_eq!(value["current_status"], "waiting");
    }
    assert_eq!(stored(history, "dirty").len(), 2);
    assert_eq!(stored(watchers, "clean"), std::slice::from_ref(&clean));
    assert_eq!(stored(history, "clean"), [clean.clone(), clean]);
    assert_eq!(
        count(&c, "SELECT count(*) FROM watchers WHERE state IS NULL"),
        1
    );

    let before = stored(history, "dirty");
    MIGRATIONS[38](&c).unwrap();
    assert_eq!(stored(history, "dirty"), before);
    assert_eq!(stored(watchers, "clean").len(), 1);
}

/// Step 101: the daily retention pass's three indexes (`overlord::retention`) are added to a db at the schema just
/// before it, and every table, index and row it held is left as it was.
#[test]
fn step_101_adds_the_retention_indexes_and_leaves_the_rest_of_the_schema_and_its_rows() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..100]).unwrap();
    assert_eq!(version(&c), 100);
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO web_audit (ts, verb, outcome) VALUES (1, 'read', 'ok');",
    )
    .unwrap();
    let before = master(&c);
    let rows = count(&c, "SELECT count(*) FROM web_audit");
    migrate(&c, &MIGRATIONS[..101]).unwrap();
    assert_eq!(version(&c), 101);
    let after = master(&c);
    let mut added: Vec<&str> = after
        .iter()
        .filter(|row| !before.contains(row))
        .map(|(_, name, _)| name.as_str())
        .collect();
    added.sort_unstable();
    assert_eq!(
        added,
        [
            "memory_docs_by_source_ts",
            "watcher_history_ts",
            "web_audit_ts"
        ]
    );
    assert!(
        before.iter().all(|row| after.contains(row)),
        "an existing table or index changed"
    );
    assert_eq!(count(&c, "SELECT count(*) FROM web_audit"), rows);
    // A second run on the db it built is a no-op and inserts nothing.
    migrate(&c, &MIGRATIONS[..101]).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM web_audit"), 1);
}

/// Step 103: a head kept before it is a clean rebase of nothing, so no other head's verdict counts for it.
#[test]
fn step_103_gives_each_kept_head_an_empty_clean_rebase_list() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..102]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts)
           VALUES ('/w', 'acme/one', 10, 'h', 'p', '[]', 3, 0);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..103]).unwrap();
    assert_eq!(version(&c), 103);
    let kept: String = c
        .query_row(
            "SELECT clean_rebase_of FROM merge_head_facts WHERE sha='h'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, "[]");
}

/// Step 104: a request, a verdict and a link kept before it read as a full review, a full verdict and a link whose
/// checks were never read on any head.
#[test]
fn step_104_reads_kept_requests_and_verdicts_as_full_and_links_as_unread() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..103]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO review_requests (workspace, kind, slug, repo, pr, sha, seq, subject, body, created_ts)
           VALUES ('/w', 'merge', 's', 'acme/one', 10, 'h', 1, 'x', 'y', 0);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts)
           VALUES ('/w', 'acme/one', 10, 'h', 'Rex', 'approved', 0);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..104]).unwrap();
    assert_eq!(version(&c), 104);
    let request: (Option<String>, Option<String>, i64) = c
        .query_row(
            "SELECT delta_from, fell_back, drop_due FROM review_requests",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(request, (None, None, 0));
    let verdict: (String, Option<String>) = c
        .query_row("SELECT kind, delta_from FROM merge_reviews", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(verdict, ("full".to_owned(), None));
    assert!(
        c.execute("UPDATE merge_reviews SET kind='quick'", [],)
            .is_err(),
        "a verdict's kind is full, delta or fallback"
    );
    let unread: i64 = c
        .query_row(
            "SELECT count(*) FROM pragma_table_info('task_links') WHERE name IN ('checks_head', 'checks_head_ts')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unread, 2);
}

/// Step 44: the contract with Vigie adds `vigie_inbox`, `vigie_outbox` and the outbox's index to a db at the schema
/// just before it, and leaves every other table, index and row as it was.
#[test]
fn step_44_adds_the_vigie_tables_and_leaves_the_rest_of_the_schema_and_its_rows() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..43]).unwrap();
    assert_eq!(version(&c), 43);
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO todos (workspace, id, text, source, state, created_ts, updated_ts)
           VALUES ('/w', 'a1', 'a to-do', 'main', 'new', 1, 1);",
    )
    .unwrap();
    let before = master(&c);
    let todos = count(&c, "SELECT count(*) FROM todos");
    assert_eq!(todos, 1);
    migrate(&c, &MIGRATIONS[..44]).unwrap();
    assert_eq!(version(&c), 44);
    let after = master(&c);
    let mut added: Vec<&str> = after
        .iter()
        .filter(|row| !before.contains(row))
        .map(|(_, name, _)| name.as_str())
        .collect();
    added.sort_unstable();
    assert_eq!(
        added,
        [
            "sqlite_autoindex_vigie_inbox_1",
            "sqlite_autoindex_vigie_outbox_1",
            "vigie_inbox",
            "vigie_outbox",
            "vigie_outbox_due",
        ]
    );
    assert!(
        before.iter().all(|row| after.contains(row)),
        "an existing table or index changed"
    );
    assert_eq!(count(&c, "SELECT count(*) FROM todos"), todos);
    c.execute_batch(
        "INSERT INTO vigie_inbox (id, type, received_ts, status) VALUES ('e1', 'ping', 1, 200);
         INSERT INTO vigie_outbox (id, type, payload, created_ts, next_ts) VALUES ('o1', 'ping', '{}', 1, 1);",
    )
    .unwrap();
    let (attempts, delivered): (i64, Option<f64>) = c
        .query_row(
            "SELECT attempts, delivered_ts FROM vigie_outbox WHERE id='o1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((attempts, delivered), (0, None));
    // A second run on the db it built does nothing.
    migrate(&c, &MIGRATIONS[..44]).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM vigie_outbox"), 1);
}

/// A db at the schema before step 47: Overlord's own to-do, scout and task rows beside rows that are not Vigie's.
const BEFORE_47: &str = "
    INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
    INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Ann', 'worker', 0);
    INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/w', 'tickets', 'Ann', 0);
    INSERT INTO todos (workspace, id, text, source, state, created_ts, updated_ts, title)
      VALUES ('/w', 'a1', 'lunch with Ada', 'slack', 'new', 1, 1, 'Lunch');
    INSERT INTO todo_events (workspace, todo_id, ts, state) VALUES ('/w', 'a1', 1, 'new');
    INSERT INTO todo_sources (workspace, todo_id, channel, msg_id) VALUES ('/w', 'a1', 'slack', 'm1');
    INSERT INTO todo_subjects (workspace, todo_id, subject_slug, created_ts) VALUES ('/w', 'a1', 'tickets', 1);
    INSERT INTO todo_followups (workspace, todo_id, channel, msg_id, kind, spec, created_ts, updated_ts)
      VALUES ('/w', 'a1', 'slack', 'm1', 'decision', '{}', 1, 1);
    INSERT INTO todo_proposals (workspace, id, level, title, source, evidence, ts)
      VALUES ('/w', 'p1', 'LOW', 't', 's', 'e', 1);
    INSERT INTO reply_drafts (workspace, todo_id, channel, msg_id, recipient, version, option, body, model, created_ts)
      VALUES ('/w', 'a1', 'slack', 'm1', 'ada', 1, 1, 'ok', 'm', 1);
    INSERT INTO scout_cursors (workspace, source, scope, cursor, updated_ts) VALUES ('/w', 'slack', 'c', '1', 1);
    INSERT INTO scout_seen (workspace, source, msg_id, seen_ts) VALUES ('/w', 'slack', 'm1', 1);
    INSERT INTO scout_scans (workspace, source, created_ts) VALUES ('/w', 'slack', 1);
    INSERT INTO scout_unclear (workspace, channel, msg_id, excerpt, reason, ts) VALUES ('/w', 'slack', 'm2', 'x', 'y', 1);
    INSERT INTO tasks (workspace, id, title, state, created_ts, state_ts) VALUES ('/w', 'k1', 'buy milk', 'open', 1, 1);
    INSERT INTO source_icons (workspace, source, mime, bytes, sha, set_ts) VALUES ('/w', 'slack', 'image/png', x'00', 's', 1);
    INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts) VALUES
      ('/w', 'notify-sync', '*/5 * * * *', 'notify.sync', 1, 1),
      ('/w', 'scout-scan:slack', '*/10 * * * *', 'scout.scan', 1, 1),
      ('/w', 'followups', '0 * * * *', 'followup.order', 1, 1),
      ('/w', 'nightly', '0 3 * * *', 'backup.run', 1, 1);
    INSERT INTO cron_schedule (job_id, schedule, next_run) VALUES
      ('/w#notify-sync', '*/5 * * * *', 10), ('/w#scout-scan:slack', '*/10 * * * *', 10),
      ('/w#followups', '0 * * * *', 10), ('/w#nightly', '0 3 * * *', 10);
    INSERT INTO jobs (type, payload, enqueued) VALUES
      ('scout.scan', '{}', 1), ('notify.sync', '{}', 1), ('followup.order', '{}', 1), ('backup.run', '{}', 1);
    INSERT INTO settings (workspace, id, value, updated_ts) VALUES
      ('/w', 'scout.model', 'm', 1), ('/w', 'scout.fetch-limit', '10', 1), ('/w', 'scout.slack.enabled', 'on', 1),
      ('/w', 'todos.triage', 'on', 1), ('/w', 'replies.model', 'm', 1), ('/w', 'models.default', 'm', 1),
      ('/w', 'panel.interval', '30', 1), ('/w', 'scoutish', 'x', 1);
    INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
      ('voice', 't', 's', 1), ('reply-draft', 't', 's', 1), ('scout-scan', 't', 's', 1),
      ('calendar-order', 't', 's', 1), ('todo-triage', 't', 's', 1), ('watcher-state', 't', 's', 1);
    INSERT INTO pins (workspace, id, text, level, created_ts, updated_ts, until_kind, until_ref)
      VALUES ('/w', 'pa', 'wait for a1', 'LOW', 1, 1, 'todo', 'a1');";

fn names(c: &Connection, sql: &str) -> Vec<String> {
    c.prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Step 47: Vigie is the only to-do store. The to-do, scout, reply, task and icon tables go with their indexes and
/// triggers, and so do the schedules, queued jobs, settings and prompt overrides of the jobs and prompts Vigie owns;
/// every other table, row and pin that waits `until todo:<id>` stays.
#[test]
fn step_47_drops_the_native_todo_tables_and_vigies_schedules_settings_and_prompts_only() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..46]).unwrap();
    c.execute_batch(BEFORE_47).unwrap();
    let dropped = [
        "todos",
        "todos_fts",
        "todos_fts_config",
        "todos_fts_content",
        "todos_fts_data",
        "todos_fts_docsize",
        "todos_fts_idx",
        "todo_events",
        "todo_sources",
        "todo_subjects",
        "todo_followups",
        "todo_proposals",
        "reply_drafts",
        "scout_cursors",
        "scout_seen",
        "scout_scans",
        "scout_unclear",
        "source_icons",
        "tasks",
    ];
    let rows = |c: &Connection| -> Vec<(String, String, String)> {
        c.prepare("SELECT type, name, tbl_name FROM sqlite_master ORDER BY type, name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let before = rows(&c);
    for tbl in dropped {
        assert!(
            before
                .iter()
                .any(|(kind, name, _)| kind == "table" && name == tbl),
            "{tbl} exists before the step"
        );
    }
    migrate(&c, &MIGRATIONS[..47]).unwrap();
    assert_eq!(version(&c), 47);
    let after = rows(&c);
    let kept: Vec<_> = before
        .into_iter()
        .filter(|(_, _, tbl)| !dropped.contains(&tbl.as_str()))
        .collect();
    assert_eq!(
        after, kept,
        "exactly the dropped tables' tables, indexes and triggers went"
    );

    assert_eq!(
        names(&c, "SELECT job_id FROM cron_schedule ORDER BY job_id"),
        ["/w#nightly"]
    );
    assert_eq!(names(&c, "SELECT name FROM crons"), ["nightly"]);
    assert_eq!(names(&c, "SELECT type FROM jobs"), ["backup.run"]);
    assert_eq!(
        names(&c, "SELECT id FROM settings ORDER BY id"),
        ["panel.interval", "scoutish"]
    );
    assert_eq!(
        names(&c, "SELECT id FROM prompt_overrides"),
        ["watcher-state"]
    );
    assert_eq!(
        names(&c, "SELECT until_kind || ':' || until_ref FROM pins"),
        ["todo:a1"]
    );
    assert_eq!(names(&c, "SELECT slug FROM subjects"), ["tickets"]);
    assert_eq!(names(&c, "SELECT name FROM sessions"), ["Ann"]);
    let check: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// Step 47 on a db with no to-do rows, and the whole chain on a fresh db, run without a table to drop missing.
#[test]
fn step_47_runs_on_a_db_that_never_held_a_todo_and_a_second_run_changes_nothing() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..46]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES ('/w', 'panel.interval', '30', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let after = master(&c);
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(master(&c), after);
    assert_eq!(count(&c, "SELECT count(*) FROM settings"), 1);

    let fresh = enforcing();
    migrate(&fresh, MIGRATIONS).unwrap();
    assert_eq!(version(&fresh), SCHEMA_VERSION);
    assert_eq!(master(&fresh), after);
}

/// Step 47 drops tables only a copy still holds, so a file db with data is copied to `<path>.v46.bak` first, holding
/// the to-dos and at version 46; a fresh db and a db already at 47 leave no copy.
#[test]
fn step_47_backs_up_a_db_with_data_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let conn = file_db(&path);
    migrate(&conn, &MIGRATIONS[..46]).unwrap();
    conn.execute_batch(BEFORE_47).unwrap();
    migrate(&conn, MIGRATIONS).unwrap();
    assert!(!dir.path().join("state.db.v23.bak").exists());
    let backup = Connection::open(dir.path().join("state.db.v46.bak")).unwrap();
    assert_eq!(version(&backup), 46);
    assert_eq!(count(&backup, "SELECT count(*) FROM todos"), 1);
    assert_eq!(count(&backup, "SELECT count(*) FROM tasks"), 1);
    assert_eq!(count(&backup, "SELECT count(*) FROM prompt_overrides"), 6);
    assert_eq!(count(&conn, "SELECT count(*) FROM prompt_overrides"), 1);

    let fresh = dir.path().join("fresh.db");
    migrate(&file_db(&fresh), MIGRATIONS).unwrap();
    assert!(!dir.path().join("fresh.db.v46.bak").exists());
    migrate(&conn, MIGRATIONS).unwrap();
    assert!(!dir.path().join("state.db.v47.bak").exists());
}

/// Step 51: every stored `dispatch.do-skill` goes, other settings stay, and a second run changes nothing.
#[test]
fn step_51_drops_dispatch_do_skill_only() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..50]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0), ('/v', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'dispatch.do-skill', 'off', 1), ('/v', 'dispatch.do-skill', 'on', 1), ('/w', 'panel.interval', '30', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let ids = || {
        count(
            &c,
            "SELECT count(*) FROM settings WHERE id = 'dispatch.do-skill'",
        )
    };
    assert_eq!(ids(), 0);
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM settings WHERE id = 'panel.interval'"
        ),
        1
    );
    MIGRATIONS[50](&c).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM settings"), 1);
}

/// Step 52: the pipelines A/B's table and its settings rows go, other settings stay.
#[test]
fn step_52_drops_the_pipelines_ab() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..51]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'experiment.pipelines_ab.enabled', 'on', 1), ('/w', 'panel.interval', '30', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM settings"), 1);
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name LIKE 'experiment_assignments%'"
        ),
        0
    );
}

/// Step 55: each merge ticket becomes a slot of its workspace by its state, numbered by its request time; events and
/// carriages are rekeyed by slot (an event no ticket owns goes), a train learns its slot, and a pull request claimed
/// through a merge ticket is claimed through a merge slot.
#[test]
fn step_55_turns_every_merge_ticket_into_a_slot_numbered_per_workspace_by_age() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..54]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0), ('/v', 0, 0);
         INSERT INTO merge_ticket (workspace, repo, pr, base, slug, session, head_sha, state, requested_ts, granted_ts,
                                   expires_ts, note, reviewer, phase_ts, updated_ts, async_review, async_settled_ts)
           VALUES
           ('/w', 'o/r', 9, 'main', 'nine', 'Ann', 'h9', 'requested', 10, NULL, NULL, NULL, 'Rev', 10, 11, 0, NULL),
           ('/w', 'o/r', 4, 'main', 'four', 'Ann', 'h4', 'granted', 20, 25, 85, NULL, 'Rev', 25, 26, 1, NULL),
           ('/w', 'o/r', 7, 'main', 'seven', 'Bob', 'h7', 'carried', 30, NULL, NULL, NULL, NULL, 30, 31, 0, NULL),
           ('/w', 'o/r', 2, 'main', 'two', 'Ann', 'h2', 'merged', 40, 41, 100, NULL, NULL, 42, 42, 0, NULL),
           ('/w', 'o/r', 8, 'main', 'eight', 'Ann', 'h8', 'closed', 50, NULL, NULL, NULL, NULL, 50, 51, 0, NULL),
           ('/w', 'o/r', 5, 'main', 'five', 'Ann', 'h5', 'withdrawn', 60, NULL, NULL, 'not needed', NULL, 60, 61, 0, NULL),
           ('/w', 'o/r', 6, 'main', 'six', 'Ann', 'h6', 'expired', 70, 71, 72, NULL, NULL, 72, 72, 0, NULL),
           ('/w', 'o/r', 3, 'main', 'three', 'Ann', 'h3', 'revoked', 80, 81, 150, 'base red', NULL, 90, 90, 0, NULL),
           ('/v', 'o/r', 1, 'main', 'one', 'Cy', 'h1', 'requested', 5, NULL, NULL, NULL, NULL, 5, 5, 0, NULL);
         INSERT INTO merge_event (workspace, repo, pr, ts, kind, detail) VALUES
           ('/w', 'o/r', 9, 11, 'requested', 'h9'),
           ('/w', 'o/r', 4, 25, 'granted', 'h4'),
           ('/w', 'o/r', 99, 12, 'requested', 'no ticket owns it'),
           ('/v', 'o/r', 1, 6, 'requested', 'h1');
         INSERT INTO merge_train (id, workspace, repo, base, driver, state, train_pr, created_ts, updated_ts) VALUES
           (1, '/w', 'o/r', 'main', 'Ann', 'live', 4, 20, 26),
           (2, '/w', 'o/r', 'main', 'Bob', 'assembling', NULL, 30, 30);
         INSERT INTO merge_train_member (workspace, repo, train_id, pr, pos, head_sha, added_ts, ended_ts, outcome,
                                         landed_sha, landed_ts) VALUES
           ('/w', 'o/r', 1, 7, 1, 'h7', 25, NULL, NULL, NULL, NULL),
           ('/w', 'o/r', 1, 9, 2, 'h9', 25, NULL, NULL, NULL, NULL),
           ('/w', 'o/r', 1, 2, 3, 'h2', 25, 41, 'merged', 'landed2', 41);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES
           ('/w', 'nine', 0), ('/w', 'four', 0), ('/w', 'seven', 0), ('/w', 'two', 0), ('/w', 'eight', 0),
           ('/w', 'five', 0), ('/w', 'six', 0), ('/w', 'three', 0), ('/v', 'one', 0);
         INSERT INTO ticket_prs (workspace, slug, repo, pr, state, head_ref, how, seen_ts) VALUES
           ('/w', 'nine', 'o/r', 9, 'open', 'nine', 'merge-ticket', 1),
           ('/w', 'four', 'o/r', 4, 'open', 'four', 'branch', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..BEFORE_POOL_GONE]).unwrap();
    assert_eq!(version(&c), i64::try_from(BEFORE_POOL_GONE).unwrap());
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        rows(
            "SELECT workspace || ' #' || slot_no || ' o/r#' || pr || ' ' || state || ' ordered ' || ordered_ts
                    || ' called ' || COALESCE(called_ts, '-') || ' expires ' || COALESCE(expires_ts, '-')
                    || ' ' || session || ' ' || head_sha || ' ' || COALESCE(reviewer, '-')
               FROM merge_slot ORDER BY workspace, slot_no"
        ),
        [
            "/v #1 o/r#1 ready ordered 5.0 called - expires - Cy h1 -",
            "/w #1 o/r#9 ready ordered 10.0 called - expires - Ann h9 Rev",
            "/w #2 o/r#4 called ordered 20.0 called 25.0 expires 85.0 Ann h4 Rev",
            "/w #3 o/r#7 ready ordered 30.0 called - expires - Bob h7 -",
            "/w #4 o/r#2 merged ordered 40.0 called 41.0 expires 100.0 Ann h2 -",
            "/w #5 o/r#8 cancelled ordered 50.0 called - expires - Ann h8 -",
            "/w #6 o/r#5 cancelled ordered 60.0 called - expires - Ann h5 -",
            "/w #7 o/r#6 expired ordered 70.0 called 71.0 expires 72.0 Ann h6 -",
            "/w #8 o/r#3 expired ordered 80.0 called 81.0 expires 150.0 Ann h3 -",
        ]
    );
    // What a slot reads for the plan starts empty, and the call that was in flight keeps its low-risk flag and note.
    assert_eq!(
        rows("SELECT areas || size || depends FROM merge_slot GROUP BY areas || size || depends"),
        ["[]medium[]"]
    );
    assert_eq!(
        rows(
            "SELECT slot_no || ' ' || async_review || ' ' || COALESCE(note, '-') FROM merge_slot WHERE workspace = '/w' AND slot_no IN (2, 6, 8) ORDER BY slot_no"
        ),
        ["2 1 -", "6 0 not needed", "8 0 base red"]
    );
    // Each event follows its ticket to its slot; the one no ticket owned is gone.
    assert_eq!(
        rows(
            "SELECT workspace || ' #' || slot_no || ' ' || kind || ' ' || detail FROM merge_event ORDER BY ts"
        ),
        [
            "/v #1 requested h1",
            "/w #1 requested h9",
            "/w #2 granted h4"
        ]
    );
    assert_eq!(
        rows("SELECT name FROM pragma_table_info('merge_event') ORDER BY cid"),
        ["id", "workspace", "slot_no", "ts", "kind", "detail"]
    );
    // A carriage keeps its place, head, end and landing, and hangs off the slot of its pull request.
    assert_eq!(
        rows(
            "SELECT train_id || ' #' || slot_no || ' pos ' || pos || ' ' || head_sha || ' '
                    || COALESCE(outcome, 'active') || ' ' || COALESCE(landed_sha, '-')
               FROM merge_train_member ORDER BY train_id, pos"
        ),
        [
            "1 #3 pos 1 h7 active -",
            "1 #1 pos 2 h9 active -",
            "1 #4 pos 3 h2 merged landed2"
        ]
    );
    assert_eq!(
        rows("SELECT id || ' ' || COALESCE(slot_no, 'none') FROM merge_train ORDER BY id"),
        ["1 2", "2 none"]
    );
    assert_eq!(
        rows(
            "SELECT slug || ' ' || how FROM task_links WHERE slug IN ('four', 'nine') ORDER BY slug"
        ),
        ["four branch", "nine merge-slot"]
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name = 'merge_ticket'"
        ),
        0
    );
    // A slot is carried by one train at a time, as a ticket's pull request was.
    assert!(
        c.execute(
            "INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
             VALUES ('/w', 'o/r', 2, 3, 1, 'h7', 40)",
            [],
        )
        .is_err()
    );
}

/// Step 53: the strike tables go with their rows, and the strikes' index with them; other tables stay.
#[test]
fn step_53_drops_the_strikes_and_their_candidates() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..52]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO strikes (id, workspace, session, ts, rule, command) VALUES (1, '/w', 'Ann', 1, 'gh-pr-merge', 'x');
         INSERT INTO strike_candidates (workspace, session, call, ts, rule, command, strike)
           VALUES ('/w', 'Ann', 'c1', 1, 'git-stash', 'git stash', 1);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES ('/w', 'panel.interval', '30', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name LIKE 'strike%'"
        ),
        0
    );
    assert_eq!(count(&c, "SELECT count(*) FROM settings"), 1);
}

#[test]
fn a_fallback_row_from_before_exact_choices_remains_legacy_after_migration() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..150]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts)
         VALUES ('/w', 'model.fallback', 'p/m:high', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let setting: (String, Option<String>) = c
        .query_row(
            "SELECT value, model_choice FROM settings WHERE workspace='/w' AND id='model.fallback'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(setting, ("p/m:high".to_owned(), None));
}

/// Step 61: a slot keeps its head's CI reading, and the supervisor may record a `ci-red` push.
#[test]
fn step_61_adds_the_slots_ci_columns_and_the_ci_red_push_kind() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..60]).unwrap();
    c.execute_batch("INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);")
        .unwrap();
    assert!(
        c.execute(
            "INSERT INTO supervisor_pushes (workspace, kind, slug, mark, text, ts) VALUES ('/w', 'ci-red', 's', 'm', 't', 1)",
            [],
        )
        .is_err()
    );
    migrate(&c, &MIGRATIONS[..61]).unwrap();
    c.execute(
        "INSERT INTO supervisor_pushes (workspace, kind, slug, mark, text, ts) VALUES ('/w', 'ci-red', 's', 'm', 't', 1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
         VALUES ('/w', 1, 'o/r', 'main', 's', 'S', 'ordered', 1, 1)",
        [],
    )
    .unwrap();
    let (head, red, pending, since): (Option<String>, Option<String>, i64, Option<f64>) = c
        .query_row(
            "SELECT ci_head, ci_red, ci_pending, ci_red_since FROM merge_slot WHERE slot_no=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((head, red, pending, since), (None, None, 0, None));
}

/// Step 57: a note's title is its leading `**headline**` (taken out of the body) or its first sentence, truncated; a
/// document's is its old text and its body is empty.
#[test]
fn step_57_gives_every_pin_a_title_from_its_text() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..56]).unwrap();
    let long = format!("{} and on it goes", "word ".repeat(30));
    c.execute_batch("INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);")
        .unwrap();
    let rows = [
        (
            "bold",
            "note",
            "**Revoke the tokens**\n- the trial ended\n- after: the queue stops".to_owned(),
        ),
        ("colon", "note", "**Sign in:** run the command".to_owned()),
        (
            "sentence",
            "note",
            "Deploys wait for the user. Nothing else moves until they answer.".to_owned(),
        ),
        ("whole", "note", "Jitsi room for Thursday".to_owned()),
        ("stop", "note", "Do the thing.".to_owned()),
        ("shout", "note", "Do the thing!".to_owned()),
        ("long", "note", long.clone()),
        ("bullet", "note", "- first step\n- second step".to_owned()),
        ("doc", "doc", "Chat readability report".to_owned()),
    ];
    for (id, kind, text) in &rows {
        c.execute(
            "INSERT INTO pins (workspace, id, text, level, created_ts, updated_ts, kind) VALUES ('/w', ?, ?, 'NONE', 1, 1, ?)",
            rusqlite::params![id, text, kind],
        )
        .unwrap();
    }
    migrate(&c, &MIGRATIONS[..57]).unwrap();
    let pin = |id: &str| -> (String, String) {
        c.query_row("SELECT title, text FROM pins WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
    };
    let pair = |title: &str, text: &str| (title.to_owned(), text.to_owned());
    assert_eq!(
        pin("bold"),
        pair(
            "Revoke the tokens",
            "- the trial ended\n- after: the queue stops"
        )
    );
    assert_eq!(pin("colon"), pair("Sign in", "run the command"));
    assert_eq!(
        pin("sentence"),
        pair(
            "Deploys wait for the user",
            "Deploys wait for the user. Nothing else moves until they answer."
        )
    );
    assert_eq!(pin("whole"), pair("Jitsi room for Thursday", ""));
    // A one-sentence note leaves no body that only repeats its title, a closing stop or not.
    assert_eq!(pin("stop"), pair("Do the thing", ""));
    assert_eq!(pin("shout"), pair("Do the thing!", ""));
    let (title, text) = pin("long");
    assert!(
        title.ends_with('…') && title.encode_utf16().count() <= 80,
        "{title}"
    );
    assert_eq!(text, long.trim());
    assert_eq!(
        pin("bullet"),
        pair("first step", "- first step\n- second step")
    );
    assert_eq!(pin("doc"), pair("Chat readability report", ""));
}

/// Step 58: a db already at 57 (v8.5.0 shipped its backfill before it stopped repeating the title) keeps no body whose
/// first paragraph is the title, trailing punctuation aside; every other body, and every document, is left alone.
#[test]
fn step_58_strips_a_body_paragraph_that_repeats_the_title() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..57]).unwrap();
    assert_eq!(version(&c), 57);
    c.execute_batch("INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);")
        .unwrap();
    let rows = [
        (
            "repeat",
            "note",
            "Mac is offline",
            "Mac is offline\n\nIt did not come back.\n\nTell me when it is up.",
        ),
        (
            "stop",
            "note",
            "Mac is offline",
            "Mac is offline.\n\nIt did not come back.",
        ),
        ("alone", "note", "Mac is offline", "Mac is offline"),
        (
            "other",
            "note",
            "Mac is offline",
            "It did not come back.\n\nMac is offline",
        ),
        (
            "longer",
            "note",
            "Mac is offline",
            "Mac is offline since 23:52\n\nrest",
        ),
        ("doc", "doc", "Report", "Report"),
    ];
    for (id, kind, title, text) in rows {
        c.execute(
            "INSERT INTO pins (workspace, id, title, text, level, created_ts, updated_ts, kind) VALUES ('/w', ?, ?, ?, 'NONE', 1, 1, ?)",
            rusqlite::params![id, title, text, kind],
        )
        .unwrap();
    }
    migrate(&c, &MIGRATIONS[..58]).unwrap();
    let text = |id: &str| -> String {
        c.query_row("SELECT text FROM pins WHERE id=?", [id], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        text("repeat"),
        "It did not come back.\n\nTell me when it is up."
    );
    assert_eq!(text("stop"), "It did not come back.");
    assert_eq!(text("alone"), "");
    assert_eq!(text("other"), "It did not come back.\n\nMac is offline");
    assert_eq!(text("longer"), "Mac is offline since 23:52\n\nrest");
    assert_eq!(text("doc"), "Report");
}

/// Step 59: the main session's profile is `lead`, its access settings follow, and a stored `soul` prompt override
/// becomes the Lead Personality's; no `soul` is left, and the new CHECK refuses the old name.
#[test]
fn step_59_renames_the_soul_profile_to_lead_and_its_prompt_override_to_the_lead_personality() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..58]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES
           ('/w', 'Ada', 'soul', 1, 1), ('/w', 'Ann', 'worker', 0, 1);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'sessions.mcp.soul', 'exa', 1), ('/w', 'sessions.skills.soul', 'x', 1),
           ('/w', 'sessions.mcp.worker', '', 1);
         INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
           ('soul', 'my own voice {{ MAIN }}', 'abc', 1), ('worker', 'w', 'abc', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..86]).unwrap();
    let ids = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        ids("SELECT profile FROM sessions ORDER BY name"),
        ["lead", "worker"]
    );
    assert_eq!(
        ids("SELECT id FROM settings ORDER BY id"),
        [
            "sessions.mcp.lead",
            "sessions.mcp.worker",
            "sessions.skills.lead"
        ]
    );
    assert_eq!(
        ids("SELECT id || ':' || text FROM prompt_overrides ORDER BY id"),
        [
            "lead-personality:my own voice {{ MAIN }}",
            "worker:[header]\ntext = \"w\"\n"
        ],
        "the Lead Personality is prose; step 80 wraps the worker's override as a TOML header"
    );
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES ('/w', 'Old', 'soul', 0, 1)",
            []
        )
        .is_err()
    );
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES ('/w', 'New', 'worker', 1, 1)",
            []
        )
        .is_err(),
        "a main session is a lead"
    );
}

/// Step 60: review requests gain `escalated_ts` and `requeued_ts`, unset on every existing row.
#[test]
fn step_60_gives_review_requests_an_unset_escalated_ts() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..59]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO review_requests (workspace, kind, slug, seq, subject, body, created_ts)
         VALUES ('/w', 'merge', 's', '1', 's', 'b', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..BEFORE_POOL_GONE]).unwrap();
    let stamps: (Option<f64>, Option<f64>) = c
        .query_row(
            "SELECT escalated_ts, requeued_ts FROM review_requests",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stamps, (None, None));
}

#[test]
fn step_62_gives_review_requests_an_unset_nudged_ts_and_an_empty_passed_over() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..61]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO review_requests (workspace, kind, slug, seq, subject, body, created_ts)
         VALUES ('/w', 'merge', 's', '1', 's', 'b', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..BEFORE_POOL_GONE]).unwrap();
    let held: (Option<f64>, String) = c
        .query_row(
            "SELECT nudged_ts, passed_over FROM review_requests",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(held, (None, "[]".to_owned()));
}

#[test]
fn step_63_adds_the_admin_merge_grants_one_per_session_and_refuses_an_unknown_level_or_event() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..62]).unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let grant = "INSERT INTO admin_merge_grant (workspace, repo, pr, session, level, granted_by, granted_ts)
                 VALUES ('/w', 'o/r', 5, ?1, ?2, 'Lead', 1)";
    c.execute(grant, ["Ann", "ask-every-time"]).unwrap();
    c.execute(grant, ["Bob", "ask-every-time"]).unwrap();
    assert!(
        c.execute(grant, ["Ann", "ask-once"]).is_err(),
        "one row per session"
    );
    assert!(c.execute(grant, ["Cy", "on"]).is_err(), "`on` gives no yes");
    let event = "INSERT INTO admin_merge_event (workspace, repo, pr, session, kind, ts) VALUES ('/w', 'o/r', 5, 'Ann', ?1, 1)";
    for kind in ["requested", "granted", "revoked", "merged"] {
        c.execute(event, [kind]).unwrap();
    }
    assert!(c.execute(event, ["asked"]).is_err());
}

/// Step 64: overlord and mimic live under Les-Sherpas. Their rows follow, a setting already under
/// the new name wins and the stale one goes, other repos' rows stay (`spare-cycles/overlord-skills` too), the update
/// channel `spare-cycles` is `repository`, and a second run changes nothing.
#[test]
fn step_64_moves_overlord_and_mimic_rows_to_les_sherpas() {
    let dir = tempfile::tempdir().unwrap();
    let raw = file_db(&dir.path().join("state.db"));
    migrate(&raw, &MIGRATIONS[..63]).unwrap();
    raw.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts) VALUES
           ('/w', 'spare-cycles/overlord', 1, 'aaa', 'Rev', 'approved', 1),
           ('/w', 'spare-cycles/mimic', 2, 'bbb', 'Rev', 'approved', 1),
           ('/w', 'spare-cycles/vigie', 3, 'ccc', 'Rev', 'approved', 1);
         INSERT INTO admin_merge_grant (workspace, repo, pr, session, level, granted_by, granted_ts) VALUES
           ('/w', 'spare-cycles/mimic', 2, 'S', 'ask-once', 'Main', 1);
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES
           ('/w', 'a', 'Ann', 'merged', 'spare-cycles/overlord#1', 1),
           ('/w', 'b', 'Ann', 'live', 'https://github.com/spare-cycles/mimic/pull/2', 1),
           ('/w', 'c', 'Ann', 'merged', 'spare-cycles/overlord-skills#3', 1);
         INSERT INTO subjects (workspace, slug, created_ts, pr_url) VALUES
           ('/w', 'a', 1, 'https://github.com/spare-cycles/mimic/pull/2');
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'merge.enabled.spare-cycles/overlord#main', 'off', 1),
           ('/w', 'merge.enabled.Les-Sherpas/overlord#main', 'on', 2),
           ('/w', 'merge.repo.spare-cycles/mimic.method', 'rebase', 1),
           ('/w', 'merge.enabled.spare-cycles/vigie#main', 'on', 1),
           ('/w', 'merge.enabled.spare-cycles/overlord-skills#main', 'on', 1),
           ('/w', 'merge.repo.spare-cycles/overlord-skills.method', 'squash', 1),
           ('/w', 'upgrade.channel', 'spare-cycles', 1);",
    )
    .unwrap();
    migrate(&raw, &MIGRATIONS[..64]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        raw.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let snapshot = || {
        [
            rows("SELECT repo || '#' || pr FROM merge_reviews ORDER BY pr"),
            rows("SELECT repo FROM admin_merge_grant"),
            rows("SELECT target FROM waits ORDER BY slug"),
            rows("SELECT pr_url FROM subjects"),
            rows("SELECT id || '=' || value FROM settings ORDER BY id"),
        ]
    };
    let moved = snapshot();
    assert_eq!(
        moved,
        [
            vec![
                "Les-Sherpas/overlord#1".to_owned(),
                "Les-Sherpas/mimic#2".to_owned(),
                "spare-cycles/vigie#3".to_owned(),
            ],
            vec!["Les-Sherpas/mimic".to_owned()],
            vec![
                "les-sherpas/overlord#1".to_owned(),
                "https://github.com/les-sherpas/mimic/pull/2".to_owned(),
                "spare-cycles/overlord-skills#3".to_owned(),
            ],
            vec!["https://github.com/Les-Sherpas/mimic/pull/2".to_owned()],
            vec![
                "merge.enabled.Les-Sherpas/overlord#main=on".to_owned(),
                "merge.enabled.spare-cycles/overlord-skills#main=on".to_owned(),
                "merge.enabled.spare-cycles/vigie#main=on".to_owned(),
                "merge.repo.Les-Sherpas/mimic.method=rebase".to_owned(),
                "merge.repo.spare-cycles/overlord-skills.method=squash".to_owned(),
                "upgrade.channel=repository".to_owned(),
            ],
        ]
    );
    MIGRATIONS[63](&raw).unwrap();
    assert_eq!(snapshot(), moved);
}

/// Step 68: oh-my-pi lives under Les-Sherpas. Its lane rows follow, the account override alice-dev goes (the account
/// comes from `github.accounts` again), the lane's other settings stay, and a second run changes nothing.
#[test]
fn step_68_moves_oh_my_pi_lane_and_drops_its_account_override() {
    let dir = tempfile::tempdir().unwrap();
    let raw = file_db(&dir.path().join("state.db"));
    migrate(&raw, &MIGRATIONS[..67]).unwrap();
    raw.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO lane_facts (workspace, repo, base, account, method, read_ts) VALUES
           ('/w', 'spare-cycles/oh-my-pi', 'spare-cycles', '', 'squash', 1);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'merge.repo.spare-cycles/oh-my-pi.account', 'alice-dev', 1),
           ('/w', 'merge.repo.spare-cycles/oh-my-pi.method', 'squash', 1),
           ('/w', 'merge.enabled.spare-cycles/oh-my-pi#spare-cycles', 'on', 1),
           ('/w', 'merge.repo.spare-cycles/vigie.account', 'alice-dev', 1);",
    )
    .unwrap();
    migrate(&raw, &MIGRATIONS[..68]).unwrap();
    let snapshot = || -> Vec<String> {
        raw.prepare(
            "SELECT repo FROM lane_facts UNION ALL SELECT id || '=' || value FROM settings ORDER BY 1",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    };
    let moved = snapshot();
    assert_eq!(
        moved,
        [
            "Les-Sherpas/oh-my-pi",
            "merge.enabled.Les-Sherpas/oh-my-pi#spare-cycles=on",
            "merge.repo.Les-Sherpas/oh-my-pi.method=squash",
            "merge.repo.spare-cycles/vigie.account=alice-dev",
        ]
    );
    MIGRATIONS[67](&raw).unwrap();
    assert_eq!(snapshot(), moved);
}

/// Step 69: voice input's option, the speech cleaner's settings and its prompt override go; other settings and
/// prompt overrides stay.
#[test]
fn step_69_drops_voice_input_settings_and_the_speech_cleaner_prompt() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..68]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'voice.ptt', 'on', 1), ('/w', 'voice.cleaner', 'on', 1),
           ('/w', 'voice.cleaner.model', 'mimic/claude-haiku-5-5:off', 1), ('/w', 'panel.interval', '30', 1);
         INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
           ('speech-cleaner', 't', 's', 1), ('voice', 'Dry.', 's', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM settings WHERE id = 'panel.interval'"
        ),
        1
    );
    assert_eq!(count(&c, "SELECT count(*) FROM settings"), 1);
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM prompt_overrides WHERE id = 'voice'"
        ),
        1
    );
    assert_eq!(count(&c, "SELECT count(*) FROM prompt_overrides"), 1);
}

fn setting(c: &Connection, ws: &str, id: &str) -> Option<String> {
    c.query_row(
        "SELECT value FROM settings WHERE workspace = ?1 AND id = ?2",
        [ws, id],
        |r| r.get(0),
    )
    .ok()
}

/// Step 71: the merge lanes collapse into `merge.auto-merge`: `ask` where any lane was on (a switch `on`, or a lane
/// with no switch that `merge.default-off` does not list), `no` where none was; the lane rows and per-repo rows go, an
/// account joins `github.accounts` unless its owner is named, `merge.default-off` becomes `merge.deploys`, and a
/// workspace that had lanes gets one line saying so. A second boot changes nothing.
#[test]
fn step_71_collapses_the_lanes_into_auto_merge_and_moves_accounts_to_github_accounts() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..70]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/on', 0, 0), ('/off', 0, 0), ('/default', 0, 0),
                ('/none', 0, 0), ('/kept', 0, 0);
         INSERT INTO lane_facts (workspace, repo, base, account, method, read_ts) VALUES
           ('/on', 'acme/app', 'main', '', 'squash', 1),
           ('/off', 'acme/app', 'main', '', 'squash', 1),
           ('/default', 'acme/app', 'main', '', 'squash', 1),
           ('/default', 'widgets/api', 'dev', '', 'squash', 1),
           ('/kept', 'acme/app', 'main', '', 'squash', 1);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/on', 'merge.enabled.acme/app#main', 'on', 1),
           ('/on', 'merge.repo.acme/app.account', 'octocat', 1),
           ('/on', 'merge.repo.widgets/api.account', 'hubot', 1),
           ('/on', 'merge.repo.acme/app.method', 'rebase', 1),
           ('/on', 'github.accounts', 'widgets=other', 1),
           ('/off', 'merge.enabled.acme/app#main', 'off', 1),
           ('/default', 'merge.default-off', 'acme/*', 1),
           ('/default', 'merge.enabled.widgets/api#dev', 'off', 1),
           ('/kept', 'merge.auto-merge', 'yes', 1),
           ('/kept', 'merge.enabled.acme/app#main', 'on', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..71]).unwrap();

    let option = |ws: &str| setting(&c, ws, "merge.auto-merge");
    assert_eq!(option("/on").as_deref(), Some("ask"));
    assert_eq!(option("/off").as_deref(), Some("no"));
    assert_eq!(
        option("/default").as_deref(),
        Some("no"),
        "both lanes were off"
    );
    assert_eq!(
        option("/none"),
        None,
        "no lane: unset, and `no` is the default"
    );
    assert_eq!(
        option("/kept").as_deref(),
        Some("yes"),
        "an option already set stays"
    );

    assert_eq!(
        setting(&c, "/on", "github.accounts").as_deref(),
        Some("widgets=other,acme=octocat"),
        "an owner already named keeps its account"
    );
    assert_eq!(
        setting(&c, "/default", "merge.deploys").as_deref(),
        Some("acme/*")
    );
    assert_eq!(setting(&c, "/default", "merge.default-off"), None);
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM settings WHERE id LIKE 'merge.enabled.%' OR id LIKE 'merge.repo.%'"
        ),
        0
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name = 'lane_facts'"
        ),
        0
    );
    let note = setting(&c, "/on", "merge.auto-merge.migrated").unwrap();
    assert!(
        note.contains("`ask`") && note.contains("acme=octocat"),
        "{note}"
    );
    assert!(note.contains("1 stored merge method(s) dropped"), "{note}");
    assert!(
        setting(&c, "/default", "merge.auto-merge.migrated")
            .unwrap()
            .contains("`no`")
    );
    assert_eq!(setting(&c, "/none", "merge.auto-merge.migrated"), None);

    let snapshot = || -> Vec<String> {
        c.prepare("SELECT workspace || id || value FROM settings ORDER BY 1")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let before = snapshot();
    // A second boot finds the db at its version and runs nothing.
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(version(&c), i64::try_from(MIGRATIONS.len()).unwrap());
    assert_eq!(snapshot(), before);
}

/// A lane that has no switch and no `merge.default-off` entry was on by default: that counts as a lane on.
#[test]
fn step_71_counts_a_lane_with_no_switch_as_on_unless_default_off_lists_it() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..70]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO lane_facts (workspace, repo, base, account, method, read_ts) VALUES
           ('/w', 'acme/app', 'main', '', 'squash', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..71]).unwrap();
    assert_eq!(
        setting(&c, "/w", "merge.auto-merge").as_deref(),
        Some("ask")
    );
    assert!(
        setting(&c, "/w", "merge.auto-merge.migrated")
            .unwrap()
            .contains("a lane was on")
    );
}

/// Step 72: `sessions.profile` admits `documentalist`, and each stored role skills row but the documentalist's gains
/// `-research` and `-cite-or-refuse` unless it lists them: what the user configured stays, and a row not stored is left to
/// its default. A second run adds nothing.
#[test]
fn step_72_admits_the_documentalist_and_denies_its_two_skills_to_every_stored_role_list_additively()
{
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..71]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0), ('/v', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'sessions.skills.worker', 'git-*, -lavish', 1),
           ('/w', 'sessions.skills.lead', 'git-*', 1),
           ('/w', 'sessions.skills.reviewer', '-research', 1),
           ('/w', 'sessions.skills.sweeper', 'research,cite-or-refuse', 1),
           ('/w', 'sessions.mcp.worker', 'exa', 1),
           ('/v', 'sessions.skills.worker', '-@old', 1);",
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Doc', 'documentalist', 0)",
            [],
        )
        .is_err(),
        "the CHECK refuses the profile before the step"
    );
    migrate(&c, &MIGRATIONS[..72]).unwrap();
    c.execute(
        "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Doc', 'documentalist', 0)",
        [],
    )
    .unwrap();

    let skills = |ws: &str, role: &str| setting(&c, ws, &format!("sessions.skills.{role}"));
    assert_eq!(
        skills("/w", "worker").as_deref(),
        Some("git-*,-lavish,-research,-cite-or-refuse"),
        "the user's allow and deny entries stay, the two denials follow"
    );
    assert_eq!(
        skills("/w", "lead").as_deref(),
        Some("git-*"),
        "the Lead keeps every skill: its row is not touched"
    );
    assert_eq!(
        skills("/w", "reviewer").as_deref(),
        Some("-research,-cite-or-refuse"),
        "an entry already there is not repeated"
    );
    assert_eq!(
        skills("/w", "sweeper").as_deref(),
        Some("research,cite-or-refuse,-research,-cite-or-refuse"),
        "a deny entry wins over the allow the user stored"
    );
    assert_eq!(
        skills("/w", "orchestrator"),
        None,
        "an unset row stays unset"
    );
    assert_eq!(skills("/w", "documentalist"), None);
    assert_eq!(
        setting(&c, "/w", "sessions.mcp.worker").as_deref(),
        Some("exa"),
        "the MCP lists are not touched"
    );
    assert_eq!(
        skills("/v", "worker").as_deref(),
        Some("-@old,-research,-cite-or-refuse")
    );
}

/// Step 78: every `ticket_prs` row becomes a `task_links` row with its head branch, and, when a merge slot of the same
/// task holds that pull request, the newest such slot and its base; a slot of another task links nothing.
/// `ticket_prs` goes.
#[test]
fn step_78_turns_each_ticket_pull_request_into_a_task_link_carried_by_its_newest_slot() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..77]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 'a', 0), ('/w', 'b', 0);
         INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'O/R', 'main', 5, 'a', 'Ann', 'h', 'cancelled', 1, 1),
                  ('/w', 2, 'O/R', 'release', 5, 'a', 'Ann', 'h', 'merged', 2, 2),
                  ('/w', 3, 'o/r', 'main', 7, 'b', 'Bob', 'h', 'ready', 3, 3);
         INSERT INTO ticket_prs (workspace, slug, repo, pr, state, head_ref, how, seen_ts) VALUES
           ('/w', 'a', 'o/r', 5, 'merged', 'feat/a', 'merge-slot', 1),
           ('/w', 'a', 'o/r', 6, 'open', 'feat/a2', 'branch', 2),
           ('/w', 'a', 'o/r', 7, 'open', 'x', 'marker', 3);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let rows: Vec<String> = c
        .prepare(
            "SELECT slug || ' ' || repo || '#' || pr || ' ' || state || ' ' || branch || ' base=' || base || ' '
                    || how || ' slot=' || COALESCE(slot_no, '-') FROM task_links ORDER BY pr",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            "a o/r#5 merged feat/a base=release merge-slot slot=2",
            "a o/r#6 open feat/a2 base= branch slot=-",
            "a o/r#7 open x base= marker slot=-",
        ]
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name = 'ticket_prs'"
        ),
        0
    );
}

/// Step 79: every merge slot carries a link. An ordered slot with no pull request gets a pending one on its task's branch
/// (else `feat/<slug>`); a live slot holding a pull request no link names gets an open one; a slot already linked, and a
/// settled one, get nothing.
#[test]
fn step_79_gives_every_live_slot_its_link_pending_on_its_tasks_branch_or_open_on_its_pull_request()
{
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..78]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, branch, created_ts) VALUES ('/w', 'a', 'feat/a-work', 0), ('/w', 'b', NULL, 0);
         INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'O/R', 'main', NULL, 'a', 'Ann', '', 'ordered', 1, 1),
                  ('/w', 2, 'o/r', 'main', NULL, 'b', 'Bob', '', 'ordered', 2, 2),
                  ('/w', 3, 'o/r', 'main', 7, 'b', 'Bob', 'h7', 'ready', 3, 30),
                  ('/w', 4, 'o/r', 'main', 8, 'a', 'Ann', 'h8', 'preparing', 4, 40),
                  ('/w', 5, 'o/r', 'main', 9, 'a', 'Ann', 'h9', 'merged', 5, 50);
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
           VALUES ('/w', 'a', 'o/r', 'main', 'feat/a', 8, 'open', 'branch', NULL, 4);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let rows: Vec<String> = c
        .prepare(
            "SELECT slug || ' ' || repo || ' ' || state || ' ' || branch || ' pr=' || COALESCE(pr, '-') || ' slot='
                    || COALESCE(slot_no, '-') || ' head=' || head FROM task_links ORDER BY link_id",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            "a o/r open feat/a pr=8 slot=- head=",
            "a o/r pending feat/a-work pr=- slot=1 head=",
            "b o/r pending feat/b pr=- slot=2 head=",
            "b o/r open  pr=7 slot=3 head=h7",
        ]
    );
}

/// Step 80: an override of a ruled prompt, free text before, becomes the TOML `[header]` holding that text exactly, quotes
/// and backslashes included; a prose or tool prompt's override is left as it was.
#[test]
fn step_80_wraps_a_ruled_prompts_override_as_the_header_of_a_toml_prompt() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..79]).unwrap();
    let orchestrator = "You are {{ S }}.\n\n1. It's ''' and \"\"\" and \\n here.\n";
    c.execute(
        "INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
           ('orchestrator', ?1, 's', 0), ('voice', 'Plain voice.', 's', 0), ('lead-personality', 'Calm.', 's', 0)",
        [orchestrator],
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let text = |id: &str| -> String {
        c.query_row(
            "SELECT text FROM prompt_overrides WHERE id = ?",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let doc: toml::Table = toml::from_str(&text("orchestrator")).unwrap();
    assert_eq!(doc.len(), 1, "{doc:?}");
    assert_eq!(doc["header"]["text"].as_str(), Some(orchestrator));
    assert_eq!(text("voice"), "Plain voice.");
    assert_eq!(text("lead-personality"), "Calm.");
}

/// Step 81: the red checks a live slot recorded on its current head become `fail` rows of its link, a red record of an
/// older head or of a merged slot is dropped, and the slot's and ticket's own CI columns go; an override stays.
#[test]
fn step_81_moves_a_live_slots_red_checks_of_its_head_onto_its_link_and_drops_the_ci_columns() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..80]).unwrap();
    c.execute_batch(
        r#"INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts, pr_checks) VALUES ('/w', 'a', 0, 'fail');
         INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts,
                                 ci_head, ci_red, ci_pending, ci_red_since, ci_override_head, ci_override_checks)
           VALUES ('/w', 1, 'o/r', 'main', 7, 'a', 'Ann', 'h7', 'preparing', 1, 10,
                   'h7', '[{"name":"linux-rust","url":"https://ci/1"},{"name":"linux-web"}]', 1, 5, 'h7', '["linux-web"]'),
                  ('/w', 2, 'o/r', 'main', 8, 'a', 'Ann', 'h8', 'ready', 1, 20, 'old', '[{"name":"x"}]', 0, 6, NULL, NULL),
                  ('/w', 3, 'o/r', 'main', 9, 'a', 'Ann', 'h9', 'merged', 1, 30, 'h9', '[{"name":"y"}]', 0, 7, NULL, NULL),
                  ('/w', 4, 'o/r', 'main', 10, 'a', 'Ann', 'h10', 'ready', 1, 40, 'h10', 'not json', 0, NULL, NULL, NULL);
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
           VALUES ('/w', 'a', 'o/r', 'main', '', 7, 'open', 'merge-slot', 1, 0),
                  ('/w', 'a', 'o/r', 'main', '', 8, 'open', 'merge-slot', 2, 0),
                  ('/w', 'a', 'o/r', 'main', '', 9, 'merged', 'merge-slot', 3, 0),
                  ('/w', 'a', 'o/r', 'main', '', 10, 'open', 'merge-slot', 4, 0);"#,
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let rows: Vec<String> = c
        .prepare(
            "SELECT link_id || ' ' || head || ' ' || name || ' ' || state || ' ' || url || ' ' || since
               FROM task_link_checks ORDER BY link_id, name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            "1 h7 linux-rust fail https://ci/1 5.0",
            "1 h7 linux-web fail  5.0"
        ]
    );
    let columns = |table: &str| -> Vec<String> {
        c.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let slot = columns("merge_slot");
    for gone in ["ci_head", "ci_red", "ci_pending", "ci_red_since"] {
        assert!(!slot.iter().any(|c| c == gone), "{gone} in {slot:?}");
    }
    assert!(slot.iter().any(|c| c == "ci_override_checks"));
    assert!(!columns("subjects").iter().any(|c| c == "pr_checks"));
    assert!(columns("task_links").iter().any(|c| c == "merge_sha"));
}

/// Step 83: a recorded pull request no link names becomes a link (open on an open task, merged when a merged slot holds
/// it in its repository, else closed); one a link already names, or a URL that is not GitHub's, adds none; one two
/// tickets recorded goes to the newer; both columns go.
#[test]
fn step_83_turns_a_tickets_unlinked_pull_request_into_a_link_and_drops_pr_number_and_pr_url() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..82]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts, closed_ts, pr_number, pr_url) VALUES
           ('/w', 'open', 1, NULL, 4, 'https://github.com/O/R/pull/4'),
           ('/w', 'merged', 2, 20, 5, 'https://github.com/o/r/pull/5'),
           ('/w', 'closed', 3, 30, 6, 'https://github.com/o/r/pull/6#x'),
           ('/w', 'linked', 4, NULL, 7, 'https://github.com/o/r/pull/7'),
           ('/w', 'other', 5, NULL, 8, 'https://example.com/o/r/pull/8'),
           ('/w', 'older', 6, NULL, 9, 'https://github.com/o/r/pull/9'),
           ('/w', 'newer', 7, NULL, 9, 'https://github.com/o/r/pull/9');
         INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'o/r', 'main', 5, 'merged', 'Ann', 'h', 'merged', 1, 1),
                  ('/w', 2, 'x/y', 'main', 6, 'closed', 'Ann', 'h', 'merged', 1, 1);
         INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
           VALUES ('/w', 'linked', 'o/r', 7, 'open', 'marker', 0);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let rows: Vec<String> = c
        .prepare(
            "SELECT slug || ' ' || repo || '#' || pr || ' ' || state || ' ' || how || ' ' || seen_ts
               FROM task_links ORDER BY pr",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            "open o/r#4 open branch 1.0",
            "merged o/r#5 merged branch 20.0",
            "closed o/r#6 closed branch 30.0",
            "linked o/r#7 open marker 0.0",
            "newer o/r#9 open branch 7.0",
        ]
    );
    let columns: Vec<String> = c
        .prepare("SELECT name FROM pragma_table_info('subjects')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    for gone in ["pr_number", "pr_url"] {
        assert!(!columns.iter().any(|c| c == gone), "{gone} in {columns:?}");
    }
}

/// Step 84: Les-Sherpas/oh-my-pi's links and merge rows from before the name passed to the public fork move to the
/// deleted archive's name, still readable there, and its later ones get the fork's id, so a new #2 of the fork is no
/// other ticket's; the archive's #1 and the fork's #1, recorded in two cases by two tasks, stay two links. Then links of
/// one pull request spelled in two cases merge into one lowercased row (the slot-carried one kept, what the other knew
/// filled in, merged if either was), and a link whose merge slot merged reads merged.
#[test]
fn step_84_moves_the_omp_archive_off_the_reused_name_merges_casing_duplicates_and_settles_merged_slots()
 {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..83]).unwrap();
    let before = 1_797_000_000.0_f64;
    let after = 1_797_080_000.0_f64;
    c.execute_batch(&format!(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 'old', 0), ('/w', 'pub', 0), ('/w', 'x', 0);
         INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'Les-Sherpas/oh-my-pi', 'les-sherpas', 2, 'old', 'Ann', 'h', 'merged', {before}, {before}),
                  ('/w', 2, 'Les-Sherpas/oh-my-pi', 'les-sherpas', 40, 'old', 'Ann', 'h', 'merged', {before}, {before}),
                  ('/w', 3, 'Les-Sherpas/oh-my-pi', 'les-sherpas', 3, 'pub', 'Bob', 'h', 'preparing', {after}, {after}),
                  ('/w', 4, 'O/R', 'main', 7, 'x', 'Cy', 'h', 'merged', 1, 1),
                  ('/w', 5, 'Les-Sherpas/oh-my-pi', 'les-sherpas', 1, 'old', 'Ann', 'h', 'merged', {before}, {before}),
                  ('/w', 6, 'Les-Sherpas/oh-my-pi', 'les-sherpas', 1, 'pub', 'Bob', 'h', 'merged', {after}, {after});
         INSERT INTO task_links (link_id, workspace, slug, repo, base, branch, pr, state, head, how, slot_no, seen_ts)
           VALUES (1, '/w', 'old', 'Les-Sherpas/oh-my-pi', '', 'feat/a', 2, 'merged', '', 'branch', NULL, {before}),
                  (2, '/w', 'old', 'les-sherpas/oh-my-pi', 'les-sherpas', '', 2, 'open', 'h2', 'merge-slot', 1, {before}),
                  (3, '/w', 'old', 'les-sherpas/oh-my-pi', '', 'feat/b', 40, 'open', '', 'branch', 2, {before}),
                  (4, '/w', 'pub', 'les-sherpas/oh-my-pi', 'les-sherpas', 'docs/c', 3, 'open', '', 'merge-slot', 3, {after}),
                  (5, '/w', 'x', 'O/R', '', 'feat/x', 7, 'open', '', 'branch', NULL, 1),
                  (6, '/w', 'x', 'o/r', '', '', 7, 'open', '', 'merge-slot', 4, 1),
                  (7, '/w', 'old', 'Les-Sherpas/oh-my-pi', '', 'feat/one', 1, 'merged', '', 'recorded', 5, {before}),
                  (8, '/w', 'pub', 'les-sherpas/oh-my-pi', '', 'feat/pub-one', 1, 'open', '', 'merge-slot', 6, {after}),
                  (9, '/w', 'old', 'les-sherpas/oh-my-pi', '', 'feat/six', 6, 'merged', '', 'branch', NULL, {after}),
                  (10, '/w', 'old', 'les-sherpas/oh-my-pi-archive', '', 'feat/18', 18, 'merged', '', 'branch', NULL, {before}),
                  (11, '/w', 'old', 'les-sherpas/oh-my-pi', '', 'feat/18', 18, 'merged', '', 'branch', NULL, {before});
         INSERT INTO ticket_history (workspace, slug, ts, kind, tier, text, source)
           VALUES ('/w', 'old', {before}, 'pr_opened', 'milestone', 'opened', 'pr_opened:les-sherpas/oh-my-pi:6');
         INSERT INTO task_link_checks (workspace, link_id, head, name, state, since)
           VALUES ('/w', 1, 'h1', 'ci', 'pass', 0), ('/w', 5, 'h5', 'ci', 'fail', 0);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts)
           VALUES ('/w', 'Les-Sherpas/oh-my-pi', 40, 'h', 'Rev', 'approved', {before}),
                  ('/w', 'Les-Sherpas/oh-my-pi', 3, 'h', 'Rev', 'approved', {after});"
    ))
    .unwrap();
    migrate(&c, &MIGRATIONS[..BEFORE_POOL_GONE]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        rows(
            "SELECT link_id || ' ' || slug || ' ' || repo || '#' || pr || ' ' || state || ' ' || branch || ' base='
                    || base || ' slot=' || COALESCE(slot_no, '-') || ' id=' || COALESCE(repo_id, '-')
               FROM task_links ORDER BY link_id"
        ),
        [
            "2 old les-sherpas/oh-my-pi-archive#2 merged feat/a base=les-sherpas slot=1 id=1488753519",
            "3 old les-sherpas/oh-my-pi-archive#40 merged feat/b base= slot=2 id=1488753519",
            "4 pub les-sherpas/oh-my-pi#3 open docs/c base=les-sherpas slot=3 id=1492117122",
            "6 x o/r#7 merged feat/x base= slot=4 id=-",
            "7 old les-sherpas/oh-my-pi-archive#1 merged feat/one base= slot=5 id=1488753519",
            "8 pub les-sherpas/oh-my-pi#1 merged feat/pub-one base= slot=6 id=1492117122",
            "9 old les-sherpas/oh-my-pi-archive#6 merged feat/six base= slot=- id=1488753519",
            "10 old les-sherpas/oh-my-pi-archive#18 merged feat/18 base= slot=- id=-",
        ]
    );
    assert_eq!(
        rows(
            "SELECT link_id || ' ' || head || ' ' || state FROM task_link_checks ORDER BY link_id"
        ),
        ["2 h1 pass", "6 h5 fail"]
    );
    // Step 100 lowercases every slug after this one (step 84 lowercases `task_links` alone), so the `merge_slot` and
    // `merge_reviews` spellings step 84 wrote read lowercased here.
    assert_eq!(
        rows("SELECT slot_no || ' ' || repo FROM merge_slot ORDER BY slot_no"),
        [
            "1 les-sherpas/oh-my-pi-archive",
            "2 les-sherpas/oh-my-pi-archive",
            "3 les-sherpas/oh-my-pi",
            "4 o/r",
            "5 les-sherpas/oh-my-pi-archive",
            "6 les-sherpas/oh-my-pi"
        ]
    );
    assert_eq!(
        rows("SELECT repo || '#' || pr FROM merge_reviews ORDER BY pr"),
        ["les-sherpas/oh-my-pi#3", "les-sherpas/oh-my-pi-archive#40"]
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM task_links WHERE repo = 'les-sherpas/oh-my-pi' AND pr IN (2, 6, 18, 40)"
        ),
        0,
        "no link of the archive is left under the public fork's name"
    );
}

/// Step 85: a workspace where Chantiers ran and that never set its board keeps the board the plugin defaulted to; one
/// that set it keeps its own, one where it never ran (and a fresh db) gets none.
#[test]
fn step_85_pins_the_chantiers_board_only_where_the_plugin_already_ran() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..84]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/ran', 0, 0), ('/set', 0, 0), ('/never', 0, 0);
         INSERT INTO plugin_storage (workspace, plugin_id, key, value, updated_ts) VALUES
           ('/ran', 'chantiers@overlord', 'board', '{}', 1),
           ('/ran', 'chantiers@overlord', 'other', '{}', 1),
           ('/set', 'chantiers@overlord', 'board', '{}', 1),
           ('/never', 'journal@overlord', 'k', '{}', 1);
         INSERT INTO settings (workspace, id, value, updated_ts)
           VALUES ('/set', 'plugin.chantiers@overlord.board', 'acme/9', 1);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let rows: Vec<String> = c
        .prepare("SELECT workspace || ' ' || id || '=' || value FROM settings ORDER BY workspace")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            "/ran plugin.chantiers@overlord.board=Les-Sherpas/4",
            "/set plugin.chantiers@overlord.board=acme/9",
        ]
    );
    let fresh = enforcing();
    migrate(&fresh, MIGRATIONS).unwrap();
    let pinned: i64 = fresh
        .query_row(
            "SELECT count(*) FROM settings WHERE id LIKE 'plugin.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 0);
}

/// Step 86: every stored `loup` principal reads `user` (the passkey, session and audit subjects, an upgrade's `by` in
/// its row, its projector shadow and its facts, column, body and adopted row), other values untouched; a renamed
/// passkey keeps the user handle its old subject gave it; a user's client token keeps `loup`, which a rollback reads,
/// and the kind admits `user` beside it; `janitor_reports` goes.
#[test]
fn step_86_renames_the_loup_principal_to_user_and_keeps_a_renamed_passkey_s_user_handle() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..85]).unwrap();
    c.execute_batch(
        "INSERT INTO client_tokens (hash, kind, name, created_ts) VALUES ('u', 'loup', 'laptop', 1);
         INSERT INTO client_tokens (hash, kind, workspace, session, created_ts) VALUES ('s', 'session', '/w', 'Ann', 1);
         INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts) VALUES ('k1', 'loup', '{}', 4, 1),
                                                                                      ('k2', 'ada', '{}', 0, 2);
         INSERT INTO web_sessions (id, subject, csrf, created_ts, expires_ts, minted_ts) VALUES ('s1', 'loup', 'x', 1, 2, 1);
         INSERT INTO web_audit (ts, subject, verb, outcome) VALUES
           (1, 'loup', 'todo.state', 'ok'), (2, 'web:loup', 'auth.login', 'ok'), (3, 'loup:laptop', 'x', 'ok'),
           (4, 'session:Ann', 'x', 'ok'), (5, 'louper', 'x', 'ok');
         INSERT INTO upgrades (id, target, by) VALUES (1, '1.0.0', 'loup'), (2, '1.0.1', 'overlordd');
         INSERT INTO projector_token (id) VALUES (1);
         INSERT INTO upgrade_view_shadow (id, state, columns, last_seq) VALUES
           (1, '{\"entity\":{\"id\":1},\"removed\":false,\"row\":{\"id\":1,\"by\":\"loup\"}}', '{\"id\":1,\"by\":\"loup\"}', 3),
           (2, '{\"entity\":{\"id\":2},\"removed\":false,\"row\":{\"id\":2,\"by\":\"overlordd\"}}', '{\"id\":2,\"by\":\"overlordd\"}', 4);
         DELETE FROM projector_token;
         INSERT INTO facts (workspace, subject, kind, key, observed_ts, by, body) VALUES
           ('', '', 'upgrade.requested', 'a', 1, 'loup', '{\"id\":1,\"by\":\"loup\"}'),
           ('', '', 'upgrade.armed', 'b', 1, 'overlordd', 'not json'),
           ('', '', 'upgrade.adopted', 'c', 1, 'overlordd', '{\"id\":1,\"row\":{\"id\":1,\"by\":\"loup\"}}');",
    )
    .unwrap();
    // Up to the step before 108, which drops the passkeys this test reads.
    migrate(&c, &MIGRATIONS[..107]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        rows("SELECT hash || ' ' || kind FROM client_tokens ORDER BY hash"),
        ["s session", "u loup"]
    );
    assert_eq!(
        rows(
            "SELECT id || ' ' || subject || ' ' || coalesce(user_handle, '-') || ' ' || sign_count
               FROM web_passkeys ORDER BY id"
        ),
        [
            "k1 user 16f5551f-7013-88c6-07a9-a934dd4d9bf1 4",
            "k2 ada - 0"
        ]
    );
    assert_eq!(rows("SELECT subject FROM web_sessions"), ["user"]);
    assert_eq!(
        rows("SELECT subject FROM web_audit ORDER BY ts"),
        ["user", "web:user", "user:laptop", "session:Ann", "louper"]
    );
    assert_eq!(
        rows("SELECT by FROM upgrades ORDER BY id"),
        ["user", "overlordd"]
    );
    assert_eq!(
        rows("SELECT state || ' ' || columns FROM upgrade_view_shadow ORDER BY id"),
        [
            "{\"entity\":{\"id\":1},\"removed\":false,\"row\":{\"id\":1,\"by\":\"user\"}} {\"id\":1,\"by\":\"user\"}",
            "{\"entity\":{\"id\":2},\"removed\":false,\"row\":{\"id\":2,\"by\":\"overlordd\"}} {\"id\":2,\"by\":\"overlordd\"}"
        ]
    );
    assert_eq!(count(&c, "SELECT count(*) FROM projector_token"), 0);
    assert_eq!(
        rows("SELECT by || ' ' || body FROM facts ORDER BY key"),
        [
            "user {\"id\":1,\"by\":\"user\"}",
            // A body that is not JSON reads as no body at all: step 102's `CHECK (json_valid(body))` repairs it.
            "overlordd {}",
            "overlordd {\"id\":1,\"row\":{\"id\":1,\"by\":\"user\"}}"
        ]
    );
    c.execute(
        "INSERT INTO client_tokens (hash, kind, name, created_ts) VALUES ('next', 'user', 'phone', 2)",
        [],
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO client_tokens (hash, kind, name, created_ts) VALUES ('x', 'agent', 'n', 2)",
            []
        )
        .is_err()
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name LIKE 'janitor_reports%'"
        ),
        0
    );
}

/// Step 87: the amendments and the session prompts' overrides become each workspace's layer over the shipped parts. A
/// header-only override switches every repo rule off; an amendment keeps its text, hashes and time; a global override is
/// copied into every workspace; Voice's override and one the parser refuses stay overrides; every layer is a revision.
#[test]
fn step_87_turns_amendments_and_overrides_into_each_workspaces_layer() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..86]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/a', 0, 0), ('/b', 0, 0);
         INSERT INTO rule_amendments (workspace, id, text, added, base_hash, told_hash, set_ts) VALUES
           ('/a', 'zz-mine', 'Mine.', 1, NULL, NULL, 5),
           ('/a', 'ask', 'Ask {{ MAIN }} only.', 0, 'h-ask', 't-ask', 6),
           ('/a', 'gone', 'A rule no prompt reads.', 0, 'h-gone', NULL, 7);
         INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
           ('orchestrator', '[header]\ntext = \"All mine, {{ MAIN }}.\"\n', 's', 8),
           ('lead-personality', 'My voice.', 's', 9),
           ('voice', 'Short.', 's', 10),
           ('reviewer', 'not toml at all', 's', 11);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..BEFORE_POOL_GONE]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name = 'rule_amendments'"
        ),
        0
    );
    assert_eq!(
        rows("SELECT id FROM prompt_overrides ORDER BY id"),
        ["reviewer", "voice"]
    );
    assert_eq!(
        rows(
            "SELECT id || ' ' || origin || ' ' || coalesce(text, '-') || ' ' || coalesce(after, '-') || ' '
                    || coalesce(base_hash, '-') || ' ' || coalesce(told_hash, '-') || ' ' || set_ts
               FROM part_rules WHERE workspace = '/a' AND part = 'worker' ORDER BY id"
        ),
        [
            "ask repo Ask {{ MAIN }} only. - h-ask t-ask 6.0",
            "gone repo A rule no prompt reads. - h-gone - 7.0",
            "zz-mine workspace Mine. - - - 5.0",
        ]
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM part_rules WHERE workspace = '/b' AND part = 'worker'"
        ),
        0,
        "amendments are their workspace's"
    );
    for ws in ["/a", "/b"] {
        assert_eq!(
            rows(&format!(
                "SELECT block || ':' || text FROM part_blocks WHERE workspace = '{ws}' AND part = 'orchestrator' ORDER BY block"
            )),
            ["footer:", "header:All mine, {{ MAIN }}."]
        );
        assert_eq!(
            count(
                &c,
                &format!(
                    "SELECT count(*) FROM part_rules WHERE workspace = '{ws}' AND part = 'orchestrator' AND active = 1"
                )
            ),
            0,
            "the header-only override reads no repo rule"
        );
        assert_eq!(
            rows(&format!(
                "SELECT text FROM part_blocks WHERE workspace = '{ws}' AND part = 'lead-personality' AND block = 'body'"
            )),
            ["My voice."]
        );
    }
    assert_eq!(
        rows(
            "SELECT workspace || ' ' || part || ' ' || rev || ' ' || by FROM part_revisions ORDER BY workspace, part"
        ),
        [
            "/a lead-personality 1 migration",
            "/a orchestrator 1 migration",
            "/a worker 1 migration",
            "/b lead-personality 1 migration",
            "/b orchestrator 1 migration",
        ]
    );
    let snapshot: serde_json::Value = serde_json::from_str(
        &rows("SELECT snapshot FROM part_revisions WHERE workspace = '/a' AND part = 'worker'")[0],
    )
    .unwrap();
    assert_eq!(snapshot["rules"].as_array().unwrap().len(), 3);
}

/// Every row of the tables step 89 reads, one string each, for comparing a db before and after a run.
fn prompt_rows(c: &Connection) -> Vec<String> {
    [
        "SELECT 'rule ' || workspace || ' ' || part || ' ' || id || ' ' || origin || ' ' || coalesce(text, '-') || ' '
                || active || ' ' || coalesce(after, '-') || ' ' || coalesce(base_after, '-') || ' '
                || coalesce(base_hash, '-') || ' ' || set_ts FROM part_rules",
        "SELECT 'block ' || workspace || ' ' || part || ' ' || block || ' ' || text FROM part_blocks",
        "SELECT 'rev ' || workspace || ' ' || part || ' ' || rev || ' ' || by || ' ' || snapshot FROM part_revisions",
        "SELECT 'stack ' || workspace || ' ' || role || ' ' || includes FROM role_stacks",
        "SELECT 'stack-rev ' || workspace || ' ' || role || ' ' || rev || ' ' || coalesce(includes, '-')
           FROM role_stack_revisions",
    ]
    .iter()
    .flat_map(|sql| {
        c.prepare(&format!("{sql} ORDER BY 1"))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    })
    .collect()
}

/// Step 89: the rules the shared parts took out of the role parts take the workspace's edits along. A worker edit of
/// `gate` or `delegate-to-omp` moves to its new part, kept after a rule of that part, else in its shipped place; a row
/// placed after a rule its part lost is placed after the rule before it; a role part's `peers` row goes, and so does a
/// line of its own text that is only the peers placeholder, while a line that merely mentions it stays; a workspace part
/// named `peers` takes a free id, and a `peers` rule promoted into a workspace part goes; a stack the workspace set gains the new parts before the role's own parts, a fork
/// included, a moved rule switched off staying off on its new part. A layer or stack it does not change keeps its rows
/// and revisions; a changed one gains one revision by `migration`, the one before it intact; a second run changes
/// nothing.
#[test]
fn step_89_moves_the_workspaces_edits_with_the_rules_the_shared_parts_took() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..88]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/a', 0, 0), ('/b', 0, 0);
         INSERT INTO part_rules (workspace, part, id, origin, text, active, after, base_after, base_hash, set_ts) VALUES
           ('/a', 'worker', 'gate', 'repo', 'My gate.', 1, 'merge', 'agent-native-code', 'h-gate', 3),
           ('/a', 'worker', 'pr-titles', 'repo', NULL, 0, 'gate', 'merge', 'h-pr', 4),
           ('/a', 'worker', 'delegate-to-omp', 'repo', 'Delegate, {{ MAIN }}.', 1, NULL, NULL, 'h-omp', 5),
           ('/a', 'worker', 'peers', 'repo', 'My peers.', 1, NULL, NULL, 'h-peers', 6),
           ('/a', 'worker', 'zz-mine', 'workspace', 'Mine: see {{ PEERS_START }} above.', 1, 'gate', NULL, NULL, 7),
           ('/a', 'orchestrator', 'peers', 'repo', NULL, 0, NULL, 'workspace-dir', NULL, 8),
           ('/a', 'orchestrator', 'plan', 'repo', NULL, 0, NULL, 'peers', NULL, 8),
           ('/a', 'peers', 'house', 'workspace', 'House.', 1, NULL, NULL, NULL, 12),
           ('/a', 'my-peers', 'peers', 'workspace', '{{ PEERS_START }}', 1, NULL, NULL, NULL, 13),
           ('/a', 'my-peers', 'theirs', 'workspace', 'Ours: {{ PEERS_START }} stays.', 1, NULL, NULL, NULL, 13),
           ('/a', 'reviewer', 'zz-only-peers', 'workspace', '1. {{ PEERS_START }}', 1, NULL, NULL, NULL, 9),
           ('/a', 'lead-system', 'quiet', 'repo', 'Quiet.', 1, NULL, NULL, 'h-quiet', 10),
           ('/b', 'worker', 'memory', 'repo', 'Recall.', 1, NULL, NULL, 'h-mem', 11);
         INSERT INTO parts (workspace, id, title, scope, role, kind, forked_from, forked_rev, created_ts) VALUES
           ('/a', 'merge-worker', 'Merge for worker', 'local', 'worker', 'ruled', 'merge', 0, 1),
           ('/a', 'peers', 'Our peers', 'shared', NULL, 'ruled', NULL, NULL, 1),
           ('/a', 'my-peers', 'My peers', 'shared', NULL, 'ruled', NULL, NULL, 1);
         INSERT INTO part_blocks (workspace, part, block, text, base_hash, set_ts) VALUES
           ('/a', 'orchestrator', 'header', 'Mine.\n\n1. {{ PEERS_START }}\n2. Call.\n   1. {{ PEERS_START }} indented\n', NULL, 8),
           ('/a', 'orchestrator', 'footer', '', NULL, 8);
         INSERT INTO part_revisions (workspace, part, rev, snapshot, by, note, ts) VALUES
           ('/a', 'worker', 1, '{\"before\":\"worker\"}', 'migration', NULL, 1),
           ('/a', 'orchestrator', 1, '{\"before\":\"orchestrator\"}', 'migration', NULL, 1),
           ('/a', 'reviewer', 1, '{\"before\":\"reviewer\"}', 'user', NULL, 1),
           ('/a', 'lead-system', 1, '{\"before\":\"lead-system\"}', 'user', NULL, 1),
           ('/a', 'peers', 1, '{\"before\":\"peers\"}', 'user', NULL, 1),
           ('/a', 'my-peers', 1, '{\"before\":\"my-peers\"}', 'user', NULL, 1),
           ('/b', 'worker', 1, '{\"before\":\"b\"}', 'user', NULL, 1);
         INSERT INTO role_stacks (workspace, role, includes, base_hash, set_ts) VALUES
           ('/a', 'worker', '[{\"part\":\"common\"},{\"part\":\"merge-worker\"},{\"part\":\"worker\",\"disabledRules\":[\"gate\",\"peers\",\"memory\"]}]', 's', 1),
           ('/a', 'sweeper', '[{\"part\":\"common\",\"disabledRules\":[\"voice\"]},{\"part\":\"merge\"},{\"part\":\"peers\"},{\"part\":\"sweeper\"}]', 's', 1),
           ('/a', 'lead', '[{\"part\":\"common\"},{\"part\":\"delegate-to-omp\"},{\"part\":\"lead-system\"},{\"part\":\"lead-personality\"}]', 's', 1);
         INSERT INTO role_stack_revisions (workspace, role, rev, includes, by, ts) VALUES
           ('/a', 'worker', 1, 'w', 'user', 1), ('/a', 'lead', 1, 'l', 'user', 1);",
    )
    .unwrap();
    let before = prompt_rows(&c);
    migrate(&c, &MIGRATIONS[..89]).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        rows(
            "SELECT part || ' ' || id || ' ' || origin || ' ' || coalesce(text, '-') || ' ' || active || ' '
                    || coalesce(after, '-') || ' ' || coalesce(base_after, '-') || ' ' || coalesce(base_hash, '-')
                    || ' ' || set_ts
               FROM part_rules WHERE workspace = '/a' ORDER BY part, id"
        ),
        [
            "delegate-to-omp delegate-to-omp repo Delegate, {{ MAIN }}. 1 - ^ h-omp 5.0",
            "delivery-basics gate repo My gate. 1 - ^ h-gate 3.0",
            "delivery-basics pr-titles repo - 0 gate gate h-pr 4.0",
            "lead-system quiet repo Quiet. 1 - - h-quiet 10.0",
            "my-peers theirs workspace Ours: {{ PEERS_START }} stays. 1 - - - 13.0",
            "orchestrator plan repo - 0 - workspace-dir - 8.0",
            "peers-own house workspace House. 1 - - - 12.0",
            "worker zz-mine workspace Mine: see {{ PEERS_START }} above. 1 agent-native-code - - 7.0",
        ]
    );
    assert_eq!(
        rows(
            "SELECT text FROM part_blocks WHERE workspace = '/a' AND part = 'orchestrator' AND block = 'header'"
        ),
        ["Mine.\n\n2. Call.\n   1. {{ PEERS_START }} indented\n"]
    );
    assert_eq!(
        rows(
            "SELECT workspace || ' ' || part || ' ' || group_concat(rev || ':' || by, ',')
               FROM (SELECT * FROM part_revisions ORDER BY workspace, part, rev) GROUP BY workspace, part ORDER BY 1"
        ),
        [
            "/a delegate-to-omp 1:migration",
            "/a delivery-basics 1:migration",
            "/a lead-system 1:user",
            "/a my-peers 1:user,2:migration",
            "/a orchestrator 1:migration,2:migration",
            "/a peers-own 1:user",
            "/a reviewer 1:user,2:migration",
            "/a worker 1:migration,2:migration",
            "/b worker 1:user",
        ]
    );
    let snapshot = |part: &str, rev: i64| -> serde_json::Value {
        serde_json::from_str(
            &rows(&format!(
                "SELECT snapshot FROM part_revisions WHERE workspace = '/a' AND part = '{part}' AND rev = {rev}"
            ))[0],
        )
        .unwrap()
    };
    for part in ["worker", "orchestrator", "reviewer"] {
        assert_eq!(
            snapshot(part, 1),
            serde_json::json!({ "before": part }),
            "{part}: the revision before stays"
        );
    }
    let worker = snapshot("worker", 2);
    assert_eq!(
        worker["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["zz-mine"]
    );
    assert_eq!(
        snapshot("orchestrator", 2)["header"]["text"],
        serde_json::json!("Mine.\n\n2. Call.\n   1. {{ PEERS_START }} indented\n")
    );
    assert_eq!(
        snapshot("delivery-basics", 1)["rules"][0]["place"],
        serde_json::json!("shipped")
    );
    assert_eq!(snapshot("reviewer", 2)["rules"], serde_json::json!([]));
    assert_eq!(
        rows(
            "SELECT role || ' ' || includes FROM role_stacks WHERE workspace = '/a' ORDER BY role"
        ),
        [
            "lead [{\"part\":\"common\"},{\"part\":\"delegate-to-omp\"},{\"part\":\"lead-system\"},\
             {\"part\":\"lead-personality\"}]",
            "sweeper [{\"part\":\"common\",\"disabledRules\":[\"voice\"]},{\"part\":\"merge\"},{\"part\":\"peers-own\"},\
             {\"part\":\"peers\"},{\"part\":\"sweeper\"}]",
            "worker [{\"part\":\"common\"},{\"part\":\"peers\"},\
             {\"part\":\"delivery-basics\",\"disabledRules\":[\"gate\"]},{\"part\":\"delegate-to-omp\"},\
             {\"part\":\"merge-worker\"},{\"part\":\"worker\",\"disabledRules\":[\"memory\"]}]",
        ]
    );
    assert_eq!(
        rows(
            "SELECT role || ' ' || rev || ' ' || by || ' ' || coalesce(includes, '-') FROM role_stack_revisions
              WHERE workspace = '/a' AND NOT (rev = 1 AND by = 'user') ORDER BY role, rev"
        ),
        rows(
            "SELECT role || ' ' || CASE role WHEN 'worker' THEN 2 ELSE 1 END || ' migration ' || includes FROM role_stacks
              WHERE workspace = '/a' AND role <> 'lead' ORDER BY role"
        ),
        "a changed stack gains a revision holding it; the unchanged main session's one keeps its own"
    );
    assert_ne!(before, prompt_rows(&c));
    let after = prompt_rows(&c);
    MIGRATIONS[88](&c).unwrap();
    assert_eq!(prompt_rows(&c), after, "a second run changes nothing");
}

/// Step 91: `waits.kind` admits `node` (a node of distributed Overlord back online); every wait stays as it was, and a
/// kind outside the four is still refused.
#[test]
fn step_91_lets_a_ticket_wait_on_a_node_and_keeps_every_wait() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..90]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/a', 0, 0);
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts, checked_ts, held_ts, evidence, released_ts, woken_ts)
           VALUES ('/a', 't', 'Ann', 'merged', 'https://github.com/o/r/pull/7', 1, 1.5, 2, 'o/r#7 merged', 3, 4),
                  ('/a', 't', 'Ann', 'main', '', 1, NULL, NULL, NULL, NULL, NULL);",
    )
    .unwrap();
    let rows = |c: &Connection| -> Vec<String> {
        c.prepare(
            "SELECT workspace || ' ' || slug || ' ' || session || ' ' || kind || ' ' || target || ' ' || declared_ts
                    || ' ' || coalesce(checked_ts, '-') || ' ' || coalesce(held_ts, '-') || ' ' || coalesce(evidence, '-')
                    || ' ' || coalesce(released_ts, '-') || ' ' || coalesce(woken_ts, '-')
               FROM waits ORDER BY kind",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    };
    let before = rows(&c);
    assert!(
        c.execute(
            "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES ('/a', 't', 'Ann', 'node', 'laptop', 5)",
            [],
        )
        .is_err(),
        "before step 91, no wait on a node"
    );
    migrate(&c, &MIGRATIONS[..91]).unwrap();
    assert_eq!(rows(&c), before);
    c.execute(
        "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES ('/a', 't', 'Ann', 'node', 'laptop', 5)",
        [],
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES ('/a', 't', 'Ann', 'lead', '', 5)",
            [],
        )
        .is_err()
    );
}

/// Step 93: the main session's `workspaces.model` and the stored reviewers', orchestrator's and sweeper's models move to
/// `role_models`, each `:level` suffix split into the effort (a unique prefix read as its level, `inherit` as none, a
/// suffix naming no level left in the id); an empty reviewers' model needs no row while an empty sweeper's becomes one
/// naming no model; the old rows and the column go, every other setting stays.
#[test]
fn step_93_moves_every_role_model_into_role_models_with_its_effort_apart() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..92]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, model, created_ts, updated_ts) VALUES
           ('/a', 'mimic/claude-opus-5-5:medium', 0, 5), ('/b', 'mimic/claude-fable-5-2', 0, 6),
           ('/c', NULL, 0, 7);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/a', 'reviewers.model', 'mimic/claude-sonnet-5-5:hi', 1),
           ('/a', 'orchestrator.model', 'openrouter/x/y:inherit', 2),
           ('/a', 'sweeper.model', 'mimic/claude-haiku-5-5', 3),
           ('/b', 'reviewers.model', '', 4),
           ('/b', 'sweeper.model', '', 4),
           ('/c', 'orchestrator.model', 'p/m:free', 8),
           ('/c', 'footprint.model', 'p/f', 9);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..93]).unwrap();
    let rows: Vec<String> = c
        .prepare(
            "SELECT workspace || ' ' || role || ' ' || coalesce(model, '-') || ' ' || coalesce(effort, '-') || ' ' || set_ts
               FROM role_models ORDER BY workspace, role",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            "/a lead mimic/claude-opus-5-5 medium 5.0",
            "/a orchestrator openrouter/x/y - 2.0",
            "/a reviewer mimic/claude-sonnet-5-5 high 1.0",
            "/a sweeper mimic/claude-haiku-5-5 - 3.0",
            "/b lead mimic/claude-fable-5-2 - 6.0",
            "/b sweeper - - 4.0",
            "/c orchestrator p/m:free - 8.0",
        ]
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM settings WHERE id IN ('reviewers.model', 'orchestrator.model', 'sweeper.model')"
        ),
        0
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM settings WHERE id = 'footprint.model'"
        ),
        1
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM pragma_table_info('workspaces') WHERE name = 'model'"
        ),
        0
    );
}

/// Step 94: a session placed on a node, its park, the sessions failed while their node slept and each node's frames
/// taken have their tables; a park is all of its columns or none.
#[test]
fn step_94_keeps_the_central_s_placements_and_refuses_half_a_park() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..94]).unwrap();
    c.execute_batch(
        "INSERT INTO node_placements (session, node, node_name, replica, cwd, label, status, stopping, events_through)
           VALUES ('A', 'nd_a', 'laptop', 'folders/a', NULL, '', NULL, 'keep', 3);
         INSERT INTO node_placements (session, node, node_name, replica, label, events_through,
                                      parked_since, parked_reason, parked_choice, parked_events_through)
           VALUES ('B', 'nd_a', 'laptop', 'folders/b', 'Bea', 0, 5, 'silent', 'wait', 0);
         INSERT INTO node_abandoned (session, node) VALUES ('C', 'nd_a');
         INSERT INTO node_frames (node, taken_through) VALUES ('nd_a', 12);",
    )
    .unwrap();
    for refused in [
        "INSERT INTO node_placements (session, node, node_name, replica, label, events_through, parked_since)
           VALUES ('D', 'nd_a', 'laptop', 'folders/d', '', 0, 5)",
        "INSERT INTO node_placements (session, node, node_name, replica, label, events_through, stopping)
           VALUES ('E', 'nd_a', 'laptop', 'folders/e', '', 0, 'later')",
        "INSERT INTO node_placements (session, node, node_name, replica, label, events_through,
                                      parked_since, parked_reason, parked_choice, parked_events_through)
           VALUES ('F', 'nd_a', 'laptop', 'folders/f', '', 0, 5, 'asleep', 'wait', 0)",
        "INSERT INTO node_frames (node, taken_through) VALUES ('nd_b', -1)",
    ] {
        assert!(c.execute(refused, []).is_err(), "{refused}");
    }
}

/// Step 95 revokes the live session tokens whose session has no row, and only those: a token of a session whose row is
/// merely retired keeps it (that is a deliberate retire, not an orphan), a user's token is another kind, an already
/// revoked one keeps its timestamp, and a name another workspace holds a row for is not an orphan. Step 96 adds the
/// index `retire_session_tokens` and the rename's repair of the table read by session and workspace.
#[test]
fn step_95_revokes_the_live_session_tokens_a_missing_session_left_and_step_96_indexes_them() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..94]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0), ('/other', 0, 0);
         INSERT INTO sessions (workspace, name, profile, main, created_ts, retired_ts)
           VALUES ('/w', 'Live', 'worker', 0, 0, NULL), ('/w', 'Retired', 'worker', 0, 0, 5),
                  ('/other', 'Gone', 'worker', 0, 0, NULL);
         INSERT INTO client_tokens (hash, kind, workspace, session, created_ts) VALUES
           ('live', 'session', '/w', 'Live', 1),
           ('gone', 'session', '/w', 'Gone', 2),
           ('gone-again', 'session', '/w', 'Gone', 3),
           ('retired', 'session', '/w', 'Retired', 4),
           ('elsewhere', 'session', '/other', 'Gone', 5),
           ('user', 'loup', NULL, NULL, 6);
         UPDATE client_tokens SET revoked_ts = 9 WHERE hash = 'gone-again';",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    let rows = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        rows(
            "SELECT hash || ' ' || CASE WHEN revoked_ts IS NULL THEN 'live' ELSE 'revoked' END
               FROM client_tokens ORDER BY hash"
        ),
        [
            "elsewhere live",
            "gone revoked",
            "gone-again revoked",
            "live live",
            "retired live",
            "user live",
        ],
        "only the live tokens of a name their own workspace has no `sessions` row for are revoked; the retired \
         session's and the user's are left, the same name live in another workspace proves it, and the already revoked \
         one keeps the timestamp it had"
    );
    assert_eq!(
        rows(
            "SELECT name FROM sqlite_master WHERE type='index' AND name='client_tokens_by_session'"
        ),
        ["client_tokens_by_session"]
    );
    let revoked = |hash: &str| -> f64 {
        c.query_row(
            "SELECT revoked_ts FROM client_tokens WHERE hash=?",
            [hash],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        revoked("gone-again"),
        9.0,
        "an earlier revoke is not restamped"
    );
    assert!(
        revoked("gone") > 1_600_000_000.0,
        "the step stamps the clock it ran on ({}), not the test's",
        revoked("gone")
    );
}

/// Step 97: `sessions_instance` widened over the singleton profiles. Two live orchestrators, sweepers, triagers or
/// scouts of one source are impossible from here on; rows already sharing an instance are retired to the newest
/// (`created_ts`, then `name`); and many live workers stay allowed, which is why the index covers no `worker`.
#[test]
fn step_97_refuses_a_second_live_singleton_and_retires_the_older_one_it_finds() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..96]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         -- Two live rows of one orchestrator and of one sweeper: what step 24's index did not cover.
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES
           ('/w', 'OrchestratorOld', 'orchestrator', 1),
           ('/w', 'OrchestratorNew', 'orchestrator', 2),
           ('/w', 'SweeperOld', 'sweeper', 1),
           ('/w', 'SweeperNew', 'sweeper', 2),
           ('/w', 'WorkerA', 'worker', 1),
           ('/w', 'WorkerB', 'worker', 2),
           ('/w', 'OrchestratorDead', 'orchestrator', 3);
         UPDATE sessions SET retired_ts = 9 WHERE name = 'OrchestratorDead';",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..97]).unwrap();
    assert_eq!(version(&c), 97);
    // Every instance keeps its newest row and only its newest, a row already retired stays retired.
    assert_eq!(
        live(&c, "profile IN ('orchestrator','sweeper')"),
        ["OrchestratorNew", "SweeperNew"]
    );
    assert_eq!(
        live(&c, "profile = 'orchestrator' AND name = 'OrchestratorDead'"),
        [""; 0]
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM sessions WHERE name = 'OrchestratorDead' AND retired_ts IS NOT NULL"
        ),
        1
    );
    // A second live orchestrator, sweeper, or scout of a source already covered fails the insert.
    for singleton in ["orchestrator", "sweeper"] {
        let refused = format!(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Second{singleton}', '{singleton}', 4)"
        );
        assert!(c.execute(&refused, []).is_err(), "{singleton}");
    }
    c.execute_batch(
        "INSERT INTO sessions (workspace, name, profile, instance, created_ts) VALUES
           ('/w', 'ScoutSrc', 'scout', 'src', 4), ('/w', 'ScoutOther', 'scout', 'other', 4),
           ('/w', 'ReviewerSlot', 'reviewer', '1', 4);",
    )
    .unwrap();
    for (name, profile, instance) in [
        ("ScoutMore", "scout", "src"),
        ("ReviewerMore", "reviewer", "1"),
        ("WorkerC", "worker", "src"),
    ] {
        let refused = format!(
            "INSERT INTO sessions (workspace, name, profile, instance, created_ts) VALUES ('/w', '{name}', '{profile}', '{instance}', 5)"
        );
        assert_eq!(
            c.execute(&refused, []).is_err(),
            profile != "worker",
            "{name}"
        );
    }
    // Many live workers of one workspace stay the point; a scout of a source no live scout holds is fine too.
    assert_eq!(
        live(&c, "profile = 'worker'"),
        ["WorkerA", "WorkerB", "WorkerC"]
    );
    assert_eq!(live(&c, "profile = 'scout'"), ["ScoutOther", "ScoutSrc"]);
}

/// The live sessions matching `filter`, by name.
fn live(c: &Connection, filter: &str) -> Vec<String> {
    c.prepare(&format!(
        "SELECT name FROM sessions WHERE retired_ts IS NULL AND {filter} ORDER BY name"
    ))
    .unwrap()
    .query_map([], |r| r.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// Step 98: the child index the `subjects(workspace, session)` foreign key checks through, and the
/// `supervisor_incidents` rows naming no session. A live session's incident and a cleared one both stay: only the row
/// whose session is gone goes, and running the delete again changes nothing.
#[test]
fn step_98_indexes_the_subject_fk_and_clears_incidents_of_gone_sessions() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..97]).unwrap();
    // A cleared orphan stays the same shape as an open one for this step: both go, since neither names a session.
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Live', 'worker', 0);
         INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/w', 'one', 'Live', 0);
         INSERT INTO supervisor_incidents (workspace, session, profile, error, since_ts)
           VALUES ('/w', 'Live', 'worker', 'wedged', 1),
                  ('/w', 'Gone', 'worker', 'wedged', 2);
         INSERT INTO supervisor_incidents (workspace, session, profile, error, since_ts, cleared_ts)
           VALUES ('/w', 'AlsoGone', 'worker', 'wedged', 3, 4);",
    )
    .unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name = 'subjects_by_session'"
        ),
        0,
        "the index is the step's, not step 1's"
    );
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sqlite_master WHERE name = 'subjects_by_session'"
        ),
        1
    );
    assert_eq!(
        c.prepare("SELECT session FROM supervisor_incidents ORDER BY session")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap(),
        vec!["Live".to_owned()],
        "only the rows naming no session go"
    );
    assert_eq!(
        count(&c, "SELECT count(*) FROM subjects WHERE session = 'Live'"),
        1,
        "the index changes no row"
    );
    // The point of the index: the foreign key's child lookup and `owner_of`'s id lookup reach the one subject by
    // index, not by scanning the workspace's subjects.
    let plan = c
        .prepare(
            "EXPLAIN QUERY PLAN SELECT 1 FROM subjects WHERE workspace = '/w' AND session = 'Live'",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(
        plan.iter().any(|d| d.contains("subjects_by_session")),
        "{plan:?}"
    );
    // The delete is a delete: a second run of it removes nothing and does not fail on the index it would recreate.
    assert_eq!(
        c.execute(
            "DELETE FROM supervisor_incidents
              WHERE NOT EXISTS (SELECT 1 FROM sessions s
                                 WHERE s.workspace = supervisor_incidents.workspace
                                   AND s.name = supervisor_incidents.session)",
            [],
        )
        .unwrap(),
        0
    );
}

/// Step 100: `repo` is stored lowercased in every table that keys a GitHub repository; every table whose UNIQUE or
/// PRIMARY KEY names `repo` keeps one row per lowercased key first, so two spellings of one repository — which no
/// constraint forbids until both are lowercased — do not fail the step. `subjects.repo` and `footprint_repos.repo`
/// hold directories on disk, not slugs, and keep their case.
#[test]
fn step_100_lowercases_every_repository_slug_and_merges_the_two_spellings_each_key_forbids() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..98]).unwrap();
    // Two spellings of one repository under each UNIQUE/PRIMARY KEY that names `repo`, and two under the tables with
    // no such key: the first must come out as one row, the second as two (lowercased).
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         -- Directories, not slugs: their case is the filesystem's.
         INSERT INTO subjects (workspace, slug, repo, created_ts) VALUES ('/w', 't', '/Perso/Overlord', 0);
         INSERT INTO footprint_repos (repo) VALUES ('/Perso/Overlord');
         -- `merge_slot_pr` UNIQUE (workspace, repo, pr) over the covered states.
         INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'Acme/One', 'main', 't', 'Ann', 1, 'ready', 0, 0),
                  ('/w', 2, 'acme/one', 'main', 't', 'Ann', 1, 'ready', 5, 5),
                  ('/w', 3, 'Acme/Two', 'main', 't', 'Ann', 2, 'ready', 0, 0);
         -- `merge_train_pr` UNIQUE (workspace, repo, train_pr) ...
         INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, created_ts, updated_ts)
           VALUES ('/w', 'Acme/Three', 'main', '', 'live', 7, 0, 0),
                  ('/w', 'acme/three', 'main', '', 'live', 7, 5, 5);
         -- ... and `merge_train_driver` UNIQUE (workspace, repo, base, driver) while assembling.
         INSERT INTO merge_train (workspace, repo, base, driver, state, created_ts, updated_ts)
           VALUES ('/w', 'Acme/Four', 'main', 'Bob', 'assembling', 0, 0),
                  ('/w', 'acme/four', 'main', 'Bob', 'assembling', 5, 5);
         -- `task_links_pr` UNIQUE (workspace, repo, pr).
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, seen_ts)
           VALUES ('/w', 't', 'Acme/Five', 'main', 'b', 3, 'open', 'branch', 0),
                  ('/w', 't', 'acme/five', 'main', 'b', 3, 'open', 'branch', 5);
         -- `admin_merge_grant` PRIMARY KEY (workspace, repo, pr, session), a `WITHOUT ROWID` table.
         INSERT INTO admin_merge_grant (workspace, repo, pr, session, level, granted_by, granted_ts)
           VALUES ('/w', 'Acme/Six', 1, 'Ann', 'ask-once', 'Lead', 10),
                  ('/w', 'acme/six', 1, 'Ann', 'ask-once', 'Lead', 20);
         -- `protected_push_grant` PRIMARY KEY (workspace, repo, branch, session).
         INSERT INTO protected_push_grant (workspace, repo, branch, session, level, granted_by, granted_ts)
           VALUES ('/w', 'Acme/Seven', 'main', 'Ann', 'ask-once', 'Lead', 10),
                  ('/w', 'acme/seven', 'main', 'Ann', 'ask-once', 'Lead', 20);
         -- `merge_head_facts` PRIMARY KEY (workspace, repo, pr, sha).
         INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts) VALUES
           ('/w', 'Acme/Eight', 1, 'h', 'old', '[]', 1, 10),
           ('/w', 'acme/eight', 1, 'h', 'new', '[]', 2, 20);
         -- No key names `repo`: both spellings stay as two rows, only lowercased.
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts)
           VALUES ('/w', 'Acme/Nine', 1, 'h', 'Rev', 'approved', 0),
                  ('/w', 'acme/nine', 2, 'h', 'Rev', 'approved', 0);
         INSERT INTO review_requests
           (workspace, kind, slug, repo, pr, sha, author, pinned, seq, state, subject, body, created_ts)
           VALUES ('/w', 'merge', 't', 'Acme/Ten', 1, 'h', 'Ann', '', 1, 'waiting', 's', 'b', 0),
                  ('/w', 'merge', 't', 'acme/ten', 2, 'h', 'Ann', '', 2, 'waiting', 's', 'b', 0);
         INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
           VALUES ('/w', 'Acme/Eleven', 1, 1, 1, 'h', 0), ('/w', 'acme/eleven', 1, 2, 2, 'h', 0);
         INSERT INTO admin_merge_event (workspace, repo, pr, session, kind, detail, ts)
           VALUES ('/w', 'Acme/Twelve', 1, 'Ann', 'granted', '', 0),
                  ('/w', 'acme/twelve', 2, 'Ann', 'granted', '', 0);
         INSERT INTO protected_push_event (workspace, repo, branch, session, kind, detail, ts)
           VALUES ('/w', 'Acme/Thirteen', 'main', 'Ann', 'granted', '', 0),
                  ('/w', 'acme/thirteen', 'main', 'Ann', 'granted', '', 0);",
    )
    .unwrap();
    // The step does not fail on the pre-existing collisions; it merges each pair and lowercases the rest.
    migrate(&c, &MIGRATIONS[..BEFORE_POOL_GONE]).unwrap();

    // The tables a repo-keyed key forbids a second row in: two spellings came out as one, under the lowercase spelling.
    for (table, rows) in [
        ("merge_slot", 2),
        ("merge_train", 2),
        ("task_links", 1),
        ("admin_merge_grant", 1),
        ("protected_push_grant", 1),
        ("merge_head_facts", 1),
        ("merge_reviews", 2),
        ("review_requests", 2),
        ("merge_train_member", 2),
        ("admin_merge_event", 2),
        ("protected_push_event", 2),
    ] {
        assert_eq!(
            count(
                &c,
                &format!("SELECT COUNT(*) FROM {table} WHERE repo <> lower(repo)")
            ),
            0,
            "{table} still holds a mixed-case slug"
        );
        assert_eq!(
            count(&c, &format!("SELECT COUNT(*) FROM {table}")),
            rows,
            "{table}: the step kept the wrong number of rows"
        );
    }

    // The kept row of each merged pair is the newer one, deterministically.
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM merge_slot WHERE repo = 'acme/one' AND pr = 1"
        ),
        1,
        "merge_slot_pr's pair is one row"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM merge_train WHERE repo = 'acme/three' AND train_pr = 7"
        ),
        1,
        "merge_train_pr's pair is one row"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM merge_train WHERE repo = 'acme/four' AND driver = 'Bob' AND state = 'assembling'"
        ),
        1,
        "merge_train_driver's pair is one row"
    );
    // The `WITHOUT ROWID` grants have no rowid: the newest `granted_ts` is the row kept.
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM admin_merge_grant WHERE repo = 'acme/six'"
        ),
        1,
        "admin_merge_grant keeps its newest row"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM protected_push_grant WHERE repo = 'acme/seven'"
        ),
        1,
        "protected_push_grant keeps its newest row"
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM merge_head_facts WHERE repo = 'acme/eight' AND patch_id = 'new'"
        ),
        1,
        "merge_head_facts keeps its newest row"
    );

    // A directory is not a slug: its case is the filesystem's.
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM subjects WHERE repo = '/Perso/Overlord'"
        ),
        1
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM footprint_repos WHERE repo = '/Perso/Overlord'"
        ),
        1
    );

    // The two indexes the reads needed.
    for index in ["merge_event_slot", "sessions_live_instance"] {
        assert_eq!(
            count(
                &c,
                &format!(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='{index}'"
                )
            ),
            1,
            "{index} is missing"
        );
    }
}

/// Step 102 (`overlord-db-deep-review`): the constraints the code relied on and the schema did not state, each one
/// with the row it would have let through repaired by the step itself.
#[test]
fn step_102_states_the_constraints_the_code_relies_on_and_repairs_the_rows_that_violated_them() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..94]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         -- F23: a main row with no profile, which the old CHECK accepted (it evaluated to NULL).
         INSERT INTO sessions (workspace, name, main, profile, created_ts) VALUES ('/w', 'Lead', 1, NULL, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Ann', 'worker', 0);
         INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/w', 'kept', 'Ann', 0);
         -- F24: a child of a ticket no longer held (a deleted ticket's slug is free again).
         INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('/w', 'gone', 'Ann', 'x', 1);
         INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('/w', 'kept', 'Ann', 'kept note', 1);
         INSERT INTO subject_alerts (workspace, slug, kind, since_ts, detail, opened_ts) VALUES ('/w', 'gone', 'stall', 1, '', 1);
         INSERT INTO idle_watches (workspace, session, slug) VALUES ('/w', 'Ann', 'gone');
         INSERT INTO waits (workspace, slug, session, kind, declared_ts) VALUES ('/w', 'gone', 'Ann', 'main', 1);
         INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES ('/w', 'gone', 'o/r', 1, 'open', 'branch', 1);
         INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'o/r', 'main', 'gone', 'Ann', 'merged', 1, 1);
         INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
           VALUES ('/w', 2, 'o/r', 'main', 'kept', 'Ann', 'ordered', 1, 1);
         -- F25: a fact whose body is not JSON, which failed the whole fold and replay.
         INSERT INTO facts (workspace, subject, kind, key, observed_ts, by, body)
           VALUES ('', '', 'upgrade.requested', 'a', 1, 'user', 'not json');
         -- F26: a dead letter whose job id is the text of one.
         INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error)
           VALUES ('4459', 'x', '{}', 1, 2, 'boom'), ('abc', 'y', '{}', 1, 2, 'boom');
         -- F27: a reserved name in another case than the session that carries it.
         INSERT INTO session_names (name) VALUES ('ANN');
         -- F28: a stored fire time for a cron that is gone, and one for a cron that exists.
         INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts)
           VALUES ('/w', 'scan', '0 * * * *', 'backup.run', 0, 0);
         INSERT INTO cron_schedule (job_id, schedule, next_run) VALUES ('/w#scan', '0 * * * *', 100), ('/w#gone', '0 * * * *', 100);
         INSERT INTO cron_changes (job_id) VALUES ('/w#scan');
         -- F13: a watcher's session column holds a session file path.
         INSERT INTO watchers (workspace, slug, session, updated_ts) VALUES ('/w', 'kept', '/state/ann.jsonl', 1);",
    )
    .unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM merge_slot"), 2);

    migrate(&c, &MIGRATIONS[..115]).unwrap();
    assert_eq!(version(&c), 115);

    // F23: the row was repaired, not deleted, and the hole is closed.
    assert!(
        master(&c)
            .into_iter()
            .find(|(_, name, _)| name == "sessions")
            .and_then(|(_, _, sql)| sql)
            .is_some_and(|sql| sql.contains("CHECK (main = 0 OR profile IS 'lead')")),
        "the sessions CHECK is not null-safe"
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM sessions WHERE name = 'Lead' AND main = 1 AND profile = 'lead'"
        ),
        1
    );
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, main, created_ts) VALUES ('/w', 'Other', 1, 0)",
            [],
        )
        .is_err(),
        "a main session with no profile"
    );

    // F24: the rows of the deleted ticket went, the kept one's stayed, and the constraint holds.
    for table in [
        "subject_notes",
        "subject_alerts",
        "idle_watches",
        "waits",
        "task_links",
        "merge_slot",
    ] {
        assert_eq!(
            count(
                &c,
                &format!("SELECT count(*) FROM {table} WHERE slug = 'gone'")
            ),
            0,
            "{table}"
        );
    }
    assert_eq!(
        count(&c, "SELECT count(*) FROM subject_notes WHERE slug = 'kept'"),
        1
    );
    assert_eq!(
        count(&c, "SELECT count(*) FROM merge_slot WHERE slug = 'kept'"),
        1
    );
    for refused in [
        "INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('/w', 'gone', 'Ann', 'x', 1)",
        "INSERT INTO subject_alerts (workspace, slug, kind, since_ts, detail, opened_ts) VALUES ('/w', 'gone', 'stall', 1, '', 1)",
        "INSERT INTO idle_watches (workspace, session, slug) VALUES ('/w', 'Ann', 'gone')",
        "INSERT INTO waits (workspace, slug, session, kind, declared_ts) VALUES ('/w', 'gone', 'Ann', 'main', 1)",
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES ('/w', 'gone', 'o/r', 1, 'open', 'branch', 1)",
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
           VALUES ('/w', 3, 'o/r', 'main', 'gone', 'Ann', 'ordered', 1, 1)",
    ] {
        assert!(c.execute(refused, []).is_err(), "{refused}");
    }
    // A deleted ticket takes them with it, when the pragma is on.
    c.execute(
        "DELETE FROM subjects WHERE workspace = '/w' AND slug = 'kept'",
        [],
    )
    .unwrap();
    for table in [
        "subject_notes",
        "subject_alerts",
        "idle_watches",
        "waits",
        "task_links",
        "merge_slot",
    ] {
        assert_eq!(
            count(&c, &format!("SELECT count(*) FROM {table}")),
            0,
            "{table} after its ticket went"
        );
    }

    // F25: the unreadable body was replaced by an empty one, and a body that is not JSON is refused.
    assert_eq!(rows_of(&c, "SELECT body FROM facts"), ["{}"]);
    assert!(
        c.execute(
            "INSERT INTO facts (workspace, subject, kind, key, observed_ts, by, body)
             VALUES ('', '', 'upgrade.requested', 'b', 1, 'user', 'not json')",
            [],
        )
        .is_err(),
        "a fact body that is not JSON"
    );

    // F26: the integer-shaped id kept its number as an integer, the other one is no id at all, and a text id is refused.
    assert_eq!(
        rows_of(
            &c,
            "SELECT COALESCE(CAST(job_id AS TEXT), '-') FROM jobs_dead ORDER BY id"
        ),
        ["4459", "-"]
    );
    assert!(
        c.execute(
            "INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error) VALUES ('abc', 'z', '{}', 1, 2, 'boom')",
            [],
        )
        .is_err(),
        "a dead letter's job id that is not an integer"
    );

    // F27: the reserved name is stored as it is written, and one name is one row.
    assert_eq!(rows_of(&c, "SELECT name FROM session_names"), ["ANN"]);
    assert_eq!(
        count(&c, "SELECT count(*) FROM session_names WHERE name = 'ann'"),
        0
    );
    assert!(
        c.execute("INSERT INTO session_names (name) VALUES ('ANN')", [])
            .is_err(),
        "a name reserved twice"
    );

    // F28: the fire time is keyed by the cron's own parts, and one for a cron that is gone is refused.
    assert_eq!(
        rows_of(&c, "SELECT workspace || '#' || name FROM cron_schedule"),
        ["/w#scan"]
    );
    assert_eq!(
        rows_of(&c, "SELECT workspace || '#' || name FROM cron_changes"),
        ["/w#scan"]
    );
    assert!(
        c.execute(
            "INSERT INTO cron_schedule (workspace, name, schedule) VALUES ('/w', 'gone', '0 * * * *')",
            [],
        )
        .is_err(),
        "a fire time for a cron that does not exist"
    );

    // F13: the watcher's column is the session file it holds.
    assert_eq!(
        rows_of(&c, "SELECT session_file FROM watchers"),
        ["/state/ann.jsonl"]
    );
    assert!(
        c.execute("SELECT session FROM watchers", []).is_err(),
        "the old column name"
    );

    // Every constraint the step added holds on the db it built.
    assert_eq!(
        count(&c, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
}

/// One column of every row of `sql`, as text.
fn rows_of(conn: &Connection, sql: &str) -> Vec<String> {
    conn.prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Step 102 on a db that held nothing: every table the step rebuilds exists, with the same columns in the same order
/// as on a db that held rows (`testdb` is that db, and `a_db_open_builds_on_disk_what_testdb_copies` compares the two
/// schemas), and the step runs twice without changing anything.
#[test]
fn step_102_rebuilds_every_table_on_an_empty_db_too_and_a_second_run_changes_nothing() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..94]).unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(version(&c), SCHEMA_VERSION);
    let once = master(&c);
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(master(&c), once);
    for (table, columns) in [
        (
            "sessions",
            "workspace name profile main pane home brief model session_file created_ts joined_ts \
             last_activity_ts retired_ts gone_ts idle_ts scan_start_ts scan_end_ts node model_effort model_exact",
        ),
        ("jobs_dead", "id job_id type payload enqueued dead error"),
        ("session_names", "name"),
        ("cron_schedule", "workspace name schedule next_run"),
        ("cron_changes", "id workspace name"),
    ] {
        assert_eq!(
            rows_of(
                &c,
                &format!(
                    "SELECT group_concat(name, ' ') FROM pragma_table_info('{table}') ORDER BY cid"
                )
            ),
            [columns],
            "{table}"
        );
    }
    // The indexes the rebuilds dropped are back, under their own names.
    assert_eq!(
        rows_of(
            &c,
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN
               ('sessions_main','sessions_standing','sessions_live_standing','subject_alerts_open','subject_notes_by_subject',
                'merge_slot_pr','merge_slot_state','task_links_pr','task_links_slot','task_links_slug')
             ORDER BY name"
        ),
        [
            "merge_slot_pr",
            "merge_slot_state",
            "sessions_live_standing",
            "sessions_main",
            "sessions_standing",
            "subject_alerts_open",
            "subject_notes_by_subject",
            "task_links_pr",
            "task_links_slot",
            "task_links_slug"
        ]
    );
}

/// Step 105: `asks.state` admits `superseded`, and every open `tool` ask a newer `tool` ask of its session follows is
/// superseded, whatever that newer one's state; the newest open one, another session's, and a native form stay open.
#[test]
fn step_105_admits_superseded_and_supersedes_the_open_tool_asks_a_newer_one_follows() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..104]).unwrap();
    c.execute_batch(
        "INSERT INTO asks (id, session, pid, request, html, created_ts, state, kind) VALUES
           (1, 'Lead', 0, 'a', '', 1, 'pending', 'tool'),
           (2, 'Lead', 0, 'b', '', 2, 'pending', 'tool'),
           (3, 'Lead', 7, 'n', '', 3, 'pending', 'form'),
           (4, 'Lead', 0, 'c', '', 4, 'pending', 'tool'),
           (5, 'Q', 0, 'd', '', 5, 'pending', 'tool'),
           (6, 'Q', 0, 'e', '', 6, 'answered', 'tool'),
           (7, 'R', 0, 'f', '', 7, 'pending', 'tool');",
    )
    .unwrap();
    assert!(
        c.execute("UPDATE asks SET state = 'superseded' WHERE id = 7", [])
            .is_err(),
        "the state is the step's"
    );
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || state || ' ' || (answered_ts IS NOT NULL) FROM asks ORDER BY id"
        ),
        [
            "1 superseded 1",
            "2 superseded 1",
            "3 pending 0",
            "4 pending 0",
            "5 superseded 1",
            "6 answered 0",
            "7 pending 0"
        ]
    );
    c.execute("UPDATE asks SET state = 'superseded' WHERE id = 7", [])
        .unwrap();
    assert!(
        c.execute("UPDATE asks SET state = 'stale' WHERE id = 7", [])
            .is_err()
    );
}

/// Step 109: `asks.kind` admits `card`, and an ask kept before it reads back unchanged.
#[test]
fn step_109_admits_card_asks() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..108]).unwrap();
    c.execute_batch(
        "INSERT INTO asks (id, session, pid, request, html, created_ts, state, kind) VALUES
           (1, 'Lead', 0, 'a', '<form></form>', 1, 'pending', 'tool');",
    )
    .unwrap();
    let card = "INSERT INTO asks (id, session, pid, request, html, created_ts, kind) VALUES (2, 'Lead', 0, 'b', '{}', 2, 'card')";
    assert!(c.execute(card, []).is_err(), "the kind is the step's");
    migrate(&c, &MIGRATIONS[..109]).unwrap();
    c.execute(card, []).unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || kind || ' ' || state FROM asks ORDER BY id"
        ),
        ["1 tool pending", "2 card pending"]
    );
    assert!(
        c.execute("UPDATE asks SET kind = 'note' WHERE id = 2", [])
            .is_err()
    );
}

/// Step 127: `lenses.actions` is `[]` for a lens kept before it, `asks.kind` admits `lens` instead of `card`, an open
/// card ask ends `gone` and a settled one reads as a `lens` ask.
#[test]
fn step_127_moves_card_asks_to_lens_asks_and_adds_lens_actions() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..126]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO lenses (workspace, id, placement, session, title, set_by, set_ts, created_ts)
           VALUES ('/w', 'plan', 'chat', 'Lead', 'Plan', 'Lead', 1, 1);
         INSERT INTO asks (id, session, pid, request, html, created_ts, state, kind) VALUES
           (1, 'Lead', 0, 'a', '{}', 1, 'pending', 'card'),
           (2, 'Lead', 0, 'b', '{}', 2, 'answered', 'card'),
           (3, 'Lead', 0, 'c', '<form></form>', 3, 'pending', 'tool');",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..127]).unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || kind || ' ' || state FROM asks ORDER BY id"
        ),
        ["1 lens gone", "2 lens answered", "3 tool pending"]
    );
    assert_eq!(rows_of(&c, "SELECT actions FROM lenses"), ["[]"]);
    let card = "INSERT INTO asks (id, session, pid, request, html, created_ts, kind) VALUES (9, 'Lead', 0, 'z', '{}', 9, 'card')";
    assert!(c.execute(card, []).is_err(), "`card` is no kind any more");
}

/// Step 110: the sweeper's rows, tables, settings and pin columns go; a note it closed reads as marked done, its own
/// failure pin closes, and the other profiles', jobs' and pins' rows stay.
#[test]
fn step_110_removes_the_sweeper_and_keeps_every_other_row() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..109]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, profile, created_ts) VALUES
           ('/w', 'Sweep', 'sweeper', 1), ('/w', 'Orch', 'orchestrator', 1);
         INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts) VALUES
           ('/w', 'sweeper-pass', '*/5 * * * *', 'sweeper.pass', 1, 1),
           ('/w', 'supervisor-pass', '* * * * *', 'supervisor.pass', 1, 1);
         INSERT INTO cron_schedule (workspace, name, schedule, next_run) VALUES
           ('/w', 'sweeper-pass', '*/5 * * * *', 5), ('/w', 'supervisor-pass', '* * * * *', 5);
         INSERT INTO jobs (type, payload, enqueued) VALUES ('sweeper.pass', '{}', 1), ('supervisor.pass', '{}', 1);
         INSERT INTO job_state (workspace, job, last_end_ts) VALUES ('/w', 'sweeper', 1), ('/w', 'supervisor', 1);
         INSERT INTO sweeper_runs (workspace, ts, outcome) VALUES ('/w', 1, 'sent');
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'sweeper.enabled', 'off', 1), ('/w', 'sweeper.failure-pin-seconds', '60', 1),
           ('/w', 'sessions.mcp.sweeper', 'exa', 1), ('/w', 'sessions.mcp.worker', 'exa', 1);
         INSERT INTO role_models (workspace, role, model, set_ts) VALUES
           ('/w', 'sweeper', 'p/cheap', 1), ('/w', 'reviewer', 'p/x', 1);
         INSERT INTO role_stacks (workspace, role, includes, set_ts) VALUES
           ('/w', 'sweeper', '[]', 1), ('/w', 'worker', '[]', 1);
         INSERT INTO part_rules (workspace, part, id, origin, text, set_ts) VALUES
           ('/w', 'sweeper', 'mine', 'workspace', 'Mine.', 1), ('/w', 'worker', 'mine', 'workspace', 'Mine.', 1);
         INSERT INTO pins (workspace, id, text, level, created_ts, updated_ts, done_ts, keep_kind, resolved_by,
                           evidence, end_reason, source) VALUES
           ('/w', 'A', 'a', 'NONE', 1, 1, 2, 'user-only', 'Sweep', 'PR merged', 'swept', NULL),
           ('/w', 'B', 'b', 'NONE', 1, 1, NULL, 'decision', NULL, NULL, NULL, NULL),
           ('/w', 'C', 'c', 'NONE', 1, 1, NULL, NULL, NULL, NULL, NULL, 'sweeper'),
           ('/w', 'D', 'd', 'NONE', 1, 1, 2, NULL, NULL, NULL, 'expired', NULL);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..110]).unwrap();
    assert_eq!(version(&c), 110);
    assert_eq!(rows_of(&c, "SELECT name FROM sessions"), ["Orch"]);
    assert_eq!(rows_of(&c, "SELECT name FROM crons"), ["supervisor-pass"]);
    assert_eq!(
        rows_of(&c, "SELECT name FROM cron_schedule"),
        ["supervisor-pass"]
    );
    assert_eq!(rows_of(&c, "SELECT type FROM jobs"), ["supervisor.pass"]);
    assert_eq!(rows_of(&c, "SELECT job FROM job_state"), ["supervisor"]);
    assert!(c.prepare("SELECT 1 FROM sweeper_runs").is_err());
    assert!(c.prepare("SELECT 1 FROM sweeper_checks").is_err());
    assert_eq!(
        rows_of(&c, "SELECT id FROM settings"),
        ["sessions.mcp.worker"]
    );
    assert_eq!(rows_of(&c, "SELECT role FROM role_models"), ["reviewer"]);
    assert_eq!(rows_of(&c, "SELECT role FROM role_stacks"), ["worker"]);
    assert_eq!(rows_of(&c, "SELECT part FROM part_rules"), ["worker"]);
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || (done_ts IS NOT NULL) || ' ' || coalesce(end_reason, '-') FROM pins ORDER BY id"
        ),
        ["A 1 done", "B 0 -", "C 1 done", "D 1 expired"]
    );
    assert!(c.prepare("SELECT keep_kind FROM pins").is_err());
    assert!(
        c.prepare("SELECT resolved_by, evidence, told_ts FROM pins")
            .is_err()
    );
    for refused in [
        "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'S2', 'sweeper', 2)",
        "INSERT INTO job_state (workspace, job) VALUES ('/w', 'sweeper')",
        "UPDATE pins SET end_reason = 'swept' WHERE id = 'A'",
    ] {
        assert!(c.execute(refused, []).is_err(), "{refused}");
    }
}

/// Step 106: a link's stored check keeps its row, not queued and with no GitHub times until the next read writes them,
/// and `check_durations` refuses a negative duration.
#[test]
fn step_106_keeps_a_stored_check_and_adds_its_times_and_the_duration_history() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..105]).unwrap();
    c.execute_batch(
        "INSERT INTO task_link_checks (workspace, link_id, head, name, state, since)
           VALUES ('w', 1, 'h1', 'rust', 'pending', 10.0);",
    )
    .unwrap();
    migrate(&c, MIGRATIONS).unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT name || ' ' || state || ' ' || queued || ' ' || (started IS NULL) || ' ' || (finished IS NULL)
               FROM task_link_checks"
        ),
        ["rust pending 0 1 1"]
    );
    c.execute(
        "INSERT INTO check_durations (workspace, repo, name, head, seconds, finished)
           VALUES ('w', 'o/r', 'rust', 'h1', 300.0, 20.0)",
        [],
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO check_durations (workspace, repo, name, head, seconds, finished)
               VALUES ('w', 'o/r', 'rust', 'h2', -1.0, 20.0)",
            [],
        )
        .is_err()
    );
}

/// Step 108: the passkeys and the enrollment flag go with the old ceremonies' challenges; a session, the audit, the
/// other `web_meta` rows and a Google sign-in's challenge stay.
#[test]
fn step_108_drops_the_passkeys_and_the_enrollment_flag_and_keeps_the_sessions() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..107]).unwrap();
    c.execute_batch(
        "INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts, user_handle) VALUES ('k', 'user', '{}', 4, 1, 'h');
         INSERT INTO web_challenges (id, kind, state, created_ts) VALUES ('l', 'login', '{}', 1), ('r', 'register', '{}', 1),
                                                                         ('g', 'google', '{}', 1);
         INSERT INTO web_sessions (id, subject, csrf, created_ts, expires_ts, minted_ts) VALUES ('s', 'user', 'x', 1, 2, 1);
         INSERT INTO web_meta (key, value) VALUES ('enrolled', '1'), ('other', 'kept');
         INSERT INTO web_audit (ts, subject, verb, outcome) VALUES (1, 'user', 'auth.login', 'ok');",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..108]).unwrap();
    assert_eq!(version(&c), 108);
    assert!(c.prepare("SELECT id FROM web_passkeys").is_err());
    assert_eq!(rows_of(&c, "SELECT id FROM web_challenges"), ["g"]);
    assert_eq!(rows_of(&c, "SELECT key FROM web_meta"), ["other"]);
    assert_eq!(count(&c, "SELECT count(*) FROM web_sessions"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM web_audit"), 1);
}

/// Step 112: a cron row keeps who proposed it, and its runs go with it.
#[test]
fn step_112_adds_the_proposer_and_the_runs_that_go_with_their_schedule() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..111]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts)
           VALUES ('/w', 'backup', '0 3 * * *', 'backup.run', 1, 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..112]).unwrap();
    assert_eq!(version(&c), 112);
    assert_eq!(
        rows_of(
            &c,
            "SELECT name || ' ' || ifnull(proposed_by, '-') FROM crons"
        ),
        ["backup -"]
    );
    c.execute_batch(
        "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts, proposed_by)
           VALUES ('/w', 'digest', '0 9 * * 1-5', 'schedule.dispatch', '{}', 0, 2, 2, 'Lead');
         INSERT INTO schedule_runs (workspace, name, ts, status, ticket, session)
           VALUES ('/w', 'digest', 3, 'dispatched', 'digest-20261216-0900', 'Ada');",
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO schedule_runs (workspace, name, ts, status) VALUES ('/w', 'digest', 4, 'queued')",
            []
        )
        .is_err()
    );
    assert!(
        c.execute(
            "INSERT INTO schedule_runs (workspace, name, ts, status) VALUES ('/w', 'nope', 4, 'failed')",
            []
        )
        .is_err()
    );
    c.execute("DELETE FROM crons WHERE name = 'digest'", [])
        .unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM schedule_runs"), 0);
}

/// Step 107: an empty stored MCP list of a worker, a documentalist, a reviewer, an orchestrator or a sweeper is deleted,
/// so the profile starts on its default; the Lead's empty list, a non-empty list and an empty skills list stay.
#[test]
fn step_107_deletes_the_empty_mcp_lists_of_every_profile_but_the_lead() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..106]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'sessions.mcp.lead', '', 1), ('/w', 'sessions.mcp.worker', '', 1),
           ('/w', 'sessions.mcp.documentalist', '', 1), ('/w', 'sessions.mcp.reviewer', '', 1),
           ('/w', 'sessions.mcp.orchestrator', '', 1), ('/w', 'sessions.mcp.sweeper', 'exa', 1),
           ('/w', 'sessions.skills.worker', '', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..107]).unwrap();
    assert_eq!(
        rows_of(&c, "SELECT id || '=' || value FROM settings ORDER BY id"),
        [
            "sessions.mcp.lead=",
            "sessions.mcp.sweeper=exa",
            "sessions.skills.worker="
        ]
    );
}

/// Two open tickets of one workspace, at `MIGRATIONS[..n]`: the subjects the idleness tables point at.
fn two_tickets(n: usize) -> Connection {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..n]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 'a', 0), ('/w', 'b', 0);",
    )
    .unwrap();
    c
}

/// Step 113: a task waits on another; a link to itself is refused, and deleting either task drops the link.
#[test]
fn step_113_adds_task_deps_that_refuse_a_self_link_and_go_with_either_task() {
    let c = two_tickets(112);
    assert!(c.prepare("SELECT 1 FROM task_deps").is_err());
    migrate(&c, &MIGRATIONS[..113]).unwrap();
    assert_eq!(version(&c), 113);
    c.execute_batch(
        "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts)
           VALUES ('/w', 'a', 'b', 'b ships the API a uses', 'Ada', 1);",
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts)
               VALUES ('/w', 'a', 'a', 'itself', 'Ada', 1)",
            []
        )
        .is_err()
    );
    assert!(
        c.execute(
            "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts)
               VALUES ('/w', 'a', 'nope', 'no such task', 'Ada', 1)",
            []
        )
        .is_err()
    );
    c.execute("DELETE FROM subjects WHERE slug = 'b'", [])
        .unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM task_deps"), 0);
}

/// Step 122: every task link stored before gets a `B<n>` after the cards' numbers, oldest first, and the next card's
/// number comes after the links'.
#[test]
fn step_122_numbers_task_links_in_the_blockers_sequence() {
    let c = two_tickets(121);
    c.execute_batch(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
           VALUES ('/w', 'a', 'wait', 'wait-pr-merged', 'Waits', 'Ada', 1);
         INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts)
           VALUES ('/w', 'b', 'a', 'later', 'Ada', 3), ('/w', 'a', 'b', 'first', 'Ada', 2);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..122]).unwrap();
    assert_eq!(version(&c), 122);
    assert_eq!(
        rows_of(
            &c,
            "SELECT slug || ' B' || card_id || ' ' || ifnull(outcome, '-') FROM task_deps ORDER BY card_id"
        ),
        ["a B2 -", "b B3 -"]
    );
    c.execute(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
           VALUES ('/w', 'b', 'wait', 'wait-pr-merged', 'Waits', 'Ada', 4)",
        [],
    )
    .unwrap();
    assert_eq!(count(&c, "SELECT max(id) FROM blockers"), 4);
    assert!(
        c.execute("UPDATE task_deps SET card_id = 2 WHERE slug = 'b'", [])
            .is_err(),
        "two links never share a number"
    );
}

/// Step 114: a card names one of five kinds and goes with its task; a probe is unique per workspace and name.
#[test]
fn step_114_adds_blockers_that_go_with_their_task_and_probes_unique_by_name() {
    let c = two_tickets(113);
    assert!(c.prepare("SELECT 1 FROM blockers").is_err());
    migrate(&c, &MIGRATIONS[..114]).unwrap();
    assert_eq!(version(&c), 114);
    c.execute_batch(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
           VALUES ('/w', 'a', 'wait', 'pr-checks-done', 'Waits on the checks', 'Ada', 1);
         INSERT INTO probes (workspace, name, description, script, created_by, created_ts)
           VALUES ('/w', 'skill-published', 'The skill is out.', '#!/bin/sh\nexit 1', 'Ada', 1);",
    )
    .unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT kind || ' ' || checks || ' ' || rung || ' ' || nudges FROM blockers"
        ),
        ["wait 0 0 0"]
    );
    assert!(
        c.execute(
            "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
               VALUES ('/w', 'a', 'stuck', 'x', 'x', 'Ada', 1)",
            []
        )
        .is_err()
    );
    assert!(
        c.execute(
            "INSERT INTO probes (workspace, name, description, script, created_by, created_ts)
               VALUES ('/w', 'skill-published', 'Again.', '#!/bin/sh\nexit 0', 'Bo', 2)",
            []
        )
        .is_err()
    );
    c.execute("DELETE FROM subjects WHERE slug = 'a'", [])
        .unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM blockers"), 0);
    assert_eq!(count(&c, "SELECT count(*) FROM probes"), 1);
}

/// Step 115: an ask names its asker's ticket and why it is urgent; a row from before reads both as null.
#[test]
fn step_115_gives_asks_a_slug_and_an_urgent_reason() {
    let c = two_tickets(114);
    c.execute_batch(
        "INSERT INTO asks (session, pid, request, html, created_ts) VALUES ('Lead', 1, 'r1', '<form></form>', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..115]).unwrap();
    assert_eq!(version(&c), 115);
    c.execute_batch(
        "INSERT INTO asks (session, pid, request, html, created_ts, slug, urgent)
           VALUES ('Ada', 2, 'r2', '<form></form>', 2, 'a', 'prod is down');",
    )
    .unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT request || ' ' || ifnull(slug, '-') || ' ' || ifnull(urgent, '-') FROM asks ORDER BY id"
        ),
        ["r1 - -", "r2 a prod is down"]
    );
}

/// Step 116: the open waits of an open ticket become cards, one per fact; a released wait, a closed ticket's wait and the
/// table itself go.
#[test]
fn step_116_turns_open_waits_into_cards_and_drops_the_table() {
    let c = two_tickets(115);
    c.execute_batch(
        "INSERT INTO sessions (workspace, name, main, profile, created_ts) VALUES ('/w', 'Lead', 1, 'lead', 0);
         INSERT INTO sessions (workspace, name, created_ts) VALUES ('/w', 'Ada', 0), ('/w', 'Bo', 0);
         UPDATE subjects SET session = 'Ada' WHERE slug = 'a';
         UPDATE subjects SET session = 'Bo' WHERE slug = 'b';
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES
           ('/w', 'a', 'Ada', 'merged', 'https://github.com/o/r/pull/1', 10),
           ('/w', 'a', 'Ada', 'live', 'https://github.com/o/r/pull/2', 11),
           ('/w', 'a', 'Ada', 'live', 'abcdef1', 12),
           ('/w', 'a', 'Ada', 'node', 'laptop', 13),
           ('/w', 'a', 'Ada', 'main', '2026-12-17T10:00:00Z', 14),
           ('/w', 'b', 'Bo', 'merged', 'https://github.com/o/r/pull/3', 15);
         UPDATE waits SET released_ts = 20 WHERE target LIKE '%pull/3';
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts, held_ts) VALUES
           ('/w', 'b', 'Bo', 'merged', 'https://github.com/o/r/pull/4', 16, 17);
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES
           ('/w', 'b', 'Former', 'main', '', 18);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'supervisor.ticket-nudge-seconds', '60', 1), ('/w', 'supervisor.no-turn-seconds', '90', 1);
         INSERT INTO subjects (workspace, slug, created_ts, closed_ts) VALUES ('/w', 'c', 0, 5);
         INSERT INTO waits (workspace, slug, session, kind, target, declared_ts)
           VALUES ('/w', 'c', 'Cy', 'node', 'laptop', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..116]).unwrap();
    assert_eq!(version(&c), 116);
    assert!(c.prepare("SELECT 1 FROM waits").is_err());
    assert_eq!(
        rows_of(
            &c,
            "SELECT slug || ' ' || kind || ' ' || name || ' ' || ifnull(target, '-') || ' ' || ifnull(owner, '-')
                    || ' ' || raised_by || ' ' || raised_ts
               FROM blockers ORDER BY raised_ts"
        ),
        [
            "a wait outside-pr-merged https://github.com/o/r/pull/1 - Ada 10.0",
            "a wait outside-pr-merged https://github.com/o/r/pull/2 - Ada 11.0",
            "a wait overlord-live abcdef1 - Ada 12.0",
            "a wait node-online laptop - Ada 13.0",
            "a parked parked - Lead Ada 14.0",
        ]
    );
    assert_eq!(
        rows_of(&c, "SELECT prose FROM blockers WHERE kind = 'parked'"),
        ["waited on the main session (migrated)"]
    );
    // A fact that already held, and a row a former holder left, make no card.
    assert_eq!(
        rows_of(&c, "SELECT slug FROM blockers WHERE slug = 'b'"),
        Vec::<String>::new()
    );
    // A retired setting's stored value goes with it; the others stay.
    assert_eq!(
        rows_of(&c, "SELECT id FROM settings"),
        ["supervisor.no-turn-seconds"]
    );
}

/// Step 119: a condition token and a condition review request are storable, and a probe stored before is `pending`
/// again with its name as its title.
#[test]
fn step_119_adds_condition_tokens_reviews_and_reviewed_probes() {
    let c = two_tickets(118);
    c.execute_batch(
        "INSERT INTO probes (workspace, name, description, script, created_by, created_ts)
           VALUES ('/w', 'skill-published', 'The skill is out.', '#!/bin/sh\nexit 1', 'Ada', 1);",
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO client_tokens (hash, kind, workspace, created_ts) VALUES ('h1', 'condition', '/w', 1)",
            []
        )
        .is_err()
    );
    migrate(&c, &MIGRATIONS[..119]).unwrap();
    assert_eq!(version(&c), 119);
    assert_eq!(
        rows_of(
            &c,
            "SELECT title || ' ' || params || ' ' || state || ' ' || ifnull(reasons, '-') FROM probes"
        ),
        ["skill-published [] pending -"]
    );
    c.execute(
        "INSERT INTO client_tokens (hash, kind, workspace, created_ts) VALUES ('h1', 'condition', '/w', 1)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO review_requests (workspace, kind, slug, seq, subject, body, created_ts, probe)
           VALUES ('/w', 'condition', 'skill-published', 1, 's', 'b', 1, 'skill-published')",
        [],
    )
    .unwrap();
    assert!(
        c.execute(
            "UPDATE probes SET state = 'maybe' WHERE name = 'skill-published'",
            []
        )
        .is_err()
    );
}

/// Step 120: every stored watcher state and history point loses `current_status`, `previous_status` and `waiting_on`
/// and keeps the rest; a row without them, a null state and a text that is not a JSON object stay as they were.
#[test]
fn step_120_drops_the_status_keys_from_stored_watcher_states() {
    let c = two_tickets(119);
    let old = r#"{"updated_at":"t","current_status":"waiting","waiting_on":"CI on #7","previous_status":"x","summary":"s","progress":0.9,"remaining":"r","confidence":{"value":0.8,"reason":"why"}}"#;
    let new = r#"{"updated_at":"t","summary":"s","progress":0.5,"confidence":{"value":0.8,"reason":"why"}}"#;
    c.execute(
        "INSERT INTO watchers (workspace, slug, state) VALUES ('/w', 'a', ?1), ('/w', 'b', ?2)",
        (old, new),
    )
    .unwrap();
    c.execute(
        "INSERT INTO watcher_history (workspace, slug, ts, state) VALUES
           ('/w', 'a', 10, ?1), ('/w', 'a', 20, '{}'), ('/w', 'b', 30, 'not json')",
        [old],
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..120]).unwrap();
    assert_eq!(version(&c), 120);
    let expected = serde_json::json!({
        "updated_at": "t", "summary": "s", "progress": 0.9, "remaining": "r",
        "confidence": {"value": 0.8, "reason": "why"},
    });
    for sql in [
        "SELECT state FROM watchers WHERE slug = 'a'",
        "SELECT state FROM watcher_history WHERE ts = 10",
    ] {
        let text: String = c.query_row(sql, [], |r| r.get(0)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value, expected, "{sql}");
    }
    assert_eq!(
        rows_of(&c, "SELECT state FROM watchers WHERE slug = 'b'"),
        [new]
    );
    assert_eq!(
        rows_of(
            &c,
            "SELECT state FROM watcher_history WHERE ts > 10 ORDER BY ts"
        ),
        ["{}", "not json"]
    );
}

/// Step 121: `task_link_trunk_checks` holds one row per link, kind and check name, and refuses a kind or state it does
/// not know.
#[test]
fn step_121_adds_the_trunk_checks_of_a_link() {
    let c = two_tickets(120);
    migrate(&c, &MIGRATIONS[..121]).unwrap();
    assert_eq!(version(&c), 121);
    c.execute_batch(
        "INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, since)
           VALUES ('/w', 1, 'main', 'm1', 'main / rust', 'pending', 10),
                  ('/w', 1, 'queue', 'q1', 'main / rust', 'fail', 10);",
    )
    .unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT kind || ' ' || sha || ' ' || state || ' ' || queued FROM task_link_trunk_checks ORDER BY kind"
        ),
        ["main m1 pending 0", "queue q1 fail 0"]
    );
    for bad in [
        "INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, since)
           VALUES ('/w', 1, 'branch', 's', 'n', 'pass', 0)",
        "INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, since)
           VALUES ('/w', 1, 'main', 's', 'n', 'red', 0)",
        "INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, since)
           VALUES ('/w', 1, 'main', 'm2', 'main / rust', 'pass', 0)",
    ] {
        assert!(c.execute(bad, []).is_err(), "{bad}");
    }
}

/// Step 123: a probe is a condition unless it says otherwise, and a lens is stored per workspace by id, a chat lens
/// naming its session and a dashboard lens none.
#[test]
fn step_123_adds_lenses_and_probe_purposes() {
    let c = two_tickets(122);
    c.execute_batch(
        "INSERT INTO probes (workspace, name, description, script, created_by, created_ts)
           VALUES ('/w', 'skill-published', 'The skill is out.', '#!/bin/sh\nexit 1', 'Ada', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..123]).unwrap();
    assert_eq!(version(&c), 123);
    assert_eq!(rows_of(&c, "SELECT purpose FROM probes"), ["condition"]);
    assert!(
        c.execute("UPDATE probes SET purpose = 'other'", [])
            .is_err()
    );
    c.execute(
        "INSERT INTO lenses (workspace, id, placement, title, body, set_by, set_ts, created_ts)
           VALUES ('/w', 'deploys', 'dashboard', 'Deploys', '<p>3</p>', 'Ada', 1, 1)",
        [],
    )
    .unwrap();
    for refused in [
        "INSERT INTO lenses (workspace, id, placement, title, set_by, set_ts, created_ts)
           VALUES ('/w', 'deploys', 'dashboard', 'Again', 'Ada', 2, 2)",
        "INSERT INTO lenses (workspace, id, placement, title, set_by, set_ts, created_ts)
           VALUES ('/w', 'c1', 'chat', 'No session', 'Ada', 2, 2)",
        "INSERT INTO lenses (workspace, id, placement, session, title, set_by, set_ts, created_ts)
           VALUES ('/w', 'd1', 'dashboard', 'Ada', 'A session', 'Ada', 2, 2)",
    ] {
        assert!(c.execute(refused, []).is_err(), "{refused}");
    }
    c.execute(
        "INSERT INTO lenses (workspace, id, placement, session, title, set_by, set_ts, created_ts)
           VALUES ('/w', 'c1', 'chat', 'Ada', 'Ada''s', 'Ada', 2, 2)",
        [],
    )
    .unwrap();
}

/// Step 125: `nudges` holds one row per workspace, session, ticket and nudge.
#[test]
fn step_125_records_each_nudge_once_per_session_and_ticket() {
    let c = two_tickets(124);
    migrate(&c, &MIGRATIONS[..125]).unwrap();
    assert_eq!(version(&c), 125);
    let insert = "INSERT OR IGNORE INTO nudges (workspace, session, slug, nudge, nudged_ts) VALUES (?1, 'Ann', 'a', ?2, 1)";
    assert_eq!(c.execute(insert, ["/w", "park-on-user"]).unwrap(), 1);
    assert_eq!(
        c.execute(insert, ["/w", "park-on-user"]).unwrap(),
        0,
        "the same nudge twice is one row"
    );
    assert_eq!(c.execute(insert, ["/w", "shell-condition"]).unwrap(), 1);
}

/// Step 130: an egress approval is asked by a lens or a plugin, and a condition token may name its lens.
#[test]
fn step_130_admits_egress_approvals_and_lens_tokens() {
    let c = two_tickets(129);
    migrate(&c, &MIGRATIONS[..130]).unwrap();
    assert_eq!(version(&c), 130);
    c.execute_batch(
        "INSERT INTO user_approvals (workspace, requester_kind, requester, verb, argv, digest, why, state, requested_ts)
           VALUES ('/w', 'lens', 'weather', 'egress secret', '[]', '', 'why', 'pending', 1);
         INSERT INTO egress_secrets (workspace, owner, ref, host, placement, state, approval, requested_ts)
           VALUES ('/w', 'lens:weather', 'secret:perso/KEY', 'api.example.com', 'header x-key', 'pending', 1, 1);
         INSERT INTO client_tokens (hash, kind, workspace, lens, created_ts) VALUES ('h', 'condition', '/w', 'weather', 1);",
    )
    .unwrap();
    assert_eq!(
        rows_of(&c, "SELECT requester_kind FROM user_approvals"),
        ["lens"]
    );
    assert!(
        c.execute_batch(
            "INSERT INTO user_approvals (workspace, requester_kind, requester, verb, argv, digest, why, state, requested_ts)
               VALUES ('/w', 'robot', 'x', 'v', '[]', '', 'why', 'pending', 1);"
        )
        .is_err(),
        "any other requester kind is still refused"
    );
}

/// Step 128: a slot is held by nobody until its session holds it, with a reason.
#[test]
fn step_128_adds_a_slot_hold_reason() {
    let c = two_tickets(127);
    migrate(&c, &MIGRATIONS[..128]).unwrap();
    assert_eq!(version(&c), 128);
    c.execute_batch(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, head_sha, state, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'o/r', 'main', 'a', 'Ada', '', 'ordered', 1, 1);",
    )
    .unwrap();
    assert_eq!(
        rows_of(&c, "SELECT coalesce(hold_reason, 'none') FROM merge_slot"),
        ["none"]
    );
}

/// Step 129: the reviewer pool's tables, slot columns, sessions, settings, role rows and Blockers cases go and every
/// other row stays; a self-review is one row per recording, of a known tool and with no negative findings.
#[test]
fn step_129_drops_the_reviewer_pool_and_adds_self_reviews() {
    let c = two_tickets(128);
    c.execute_batch(
        "INSERT INTO sessions (workspace, name, profile, instance, created_ts) VALUES
           ('/w', 'Rev', 'reviewer', '1', 1), ('/w', 'Orch', 'orchestrator', NULL, 1);
         UPDATE subjects SET session = 'Rev' WHERE slug = 'b';
         INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, reviewer,
                                 async_review, ordered_ts, updated_ts)
           VALUES ('/w', 1, 'o/r', 'main', 'a', 'Ada', 7, 'h', 'ready', 'Rev', 1, 0, 0);
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts)
           VALUES ('/w', 'o/r', 7, 'h', 'Rev', 'approved', 1);
         INSERT INTO review_requests (workspace, kind, slug, seq, subject, body, created_ts)
           VALUES ('/w', 'merge', 'a', 1, 's', 'b', 1);
         INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts)
           VALUES ('/w', 'o/r', 7, 'h', 'p', '[]', 3, 0);
         INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts) VALUES
           ('/w', 'a', 'wait', 'agent-review-done', 'x', 'Ada', 1), ('/w', 'a', 'wait', 'pool-review-done', 'x', 'Ada', 1),
           ('/w', 'a', 'wait', 'pr-merged', 'x', 'Ada', 1);
         INSERT INTO settings (workspace, id, value, updated_ts) VALUES
           ('/w', 'reviewers.pool_size', '3', 1), ('/w', 'merge.async_review.repos', '*', 1),
           ('/w', 'idleness.review-nudges', '2', 1), ('/w', 'sessions.mcp.reviewer', 'exa', 1),
           ('/w', 'sessions.mcp.worker', 'exa', 1), ('/w', 'reviewers.spawn-backoff-seconds', '300', 1);
         INSERT INTO role_models (workspace, role, model, set_ts) VALUES
           ('/w', 'reviewer', 'p/x', 1), ('/w', 'worker', 'p/y', 1);
         INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES
           ('reviewer', 't', 's', 1), ('worker', 't', 's', 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..129]).unwrap();
    assert_eq!(version(&c), 129);
    assert_eq!(rows_of(&c, "SELECT name FROM sessions"), ["Orch"]);
    // A ticket a reviewer held keeps its row, held by no one.
    assert_eq!(
        rows_of(
            &c,
            "SELECT slug || ' ' || COALESCE(session, '-') FROM subjects ORDER BY slug"
        ),
        ["a -", "b -"]
    );
    assert_eq!(rows_of(&c, "SELECT head_sha FROM merge_slot"), ["h"]);
    for gone in [
        "SELECT 1 FROM merge_reviews",
        "SELECT 1 FROM review_requests",
        "SELECT reviewer FROM merge_slot",
        "SELECT async_review FROM merge_slot",
        "SELECT async_settled_ts FROM merge_slot",
        "SELECT clean_rebase_of FROM merge_head_facts",
        "SELECT instance FROM sessions",
        "SELECT nudges FROM blockers",
    ] {
        assert!(c.prepare(gone).is_err(), "{gone}");
    }
    assert_eq!(rows_of(&c, "SELECT patch_id FROM merge_head_facts"), ["p"]);
    // A pending condition is told to the main session once: none was asked yet.
    assert!(c.prepare("SELECT asked_ts FROM probes").is_ok());
    assert_eq!(rows_of(&c, "SELECT name FROM blockers"), ["pr-merged"]);
    assert_eq!(
        rows_of(&c, "SELECT id || '=' || value FROM settings ORDER BY id"),
        [
            "orchestrator.spawn-backoff-seconds=300",
            "sessions.mcp.worker=exa"
        ]
    );
    // One live orchestrator per workspace still: a second one is refused, a retired one is not.
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'Orch2', 'orchestrator', 2)",
            []
        )
        .is_err()
    );
    c.execute(
        "INSERT INTO sessions (workspace, name, profile, created_ts, retired_ts) VALUES ('/w', 'Orch0', 'orchestrator', 0, 1)",
        [],
    )
    .unwrap();
    assert_eq!(rows_of(&c, "SELECT role FROM role_models"), ["worker"]);
    assert_eq!(rows_of(&c, "SELECT id FROM prompt_overrides"), ["worker"]);
    assert!(
        c.execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/w', 'R2', 'reviewer', 2)",
            []
        )
        .is_err()
    );
    let review = |tool: &str, findings: i64| {
        c.execute(
            "INSERT INTO merge_self_reviews (workspace, repo, pr, sha, tool, findings, summary, session, ts)
             VALUES ('/w', 'o/r', 7, 'h', ?1, ?2, 'clean', 'Ada', 5)",
            rusqlite::params![tool, findings],
        )
    };
    review("omp-review", 0).unwrap();
    review("ocr", 2).unwrap();
    assert!(review("someone", 0).is_err());
    assert!(review("ocr", -1).is_err());
}

/// Step 131: a workspace's projects are keyed once each, and a ticket names one and the ticket it follows.
#[test]
fn step_131_adds_projects_and_a_tickets_project_and_follows() {
    let c = two_tickets(130);
    migrate(&c, &MIGRATIONS[..131]).unwrap();
    assert_eq!(version(&c), 131);
    c.execute_batch(
        "INSERT INTO projects (workspace, key, title, created_ts) VALUES ('/w', 'graph', 'Tasks graph', 1);
         UPDATE subjects SET project = 'graph', follows = 'a' WHERE slug = 'b';",
    )
    .unwrap();
    assert!(
        c.execute(
            "INSERT INTO projects (workspace, key, title, created_ts) VALUES ('/w', 'graph', 'Again', 2)",
            []
        )
        .is_err(),
        "a key is one project per workspace"
    );
    assert_eq!(
        rows_of(
            &c,
            "SELECT slug || ':' || coalesce(project, '-') || ':' || coalesce(follows, '-') FROM subjects ORDER BY slug"
        ),
        ["a:-:-", "b:graph:a"]
    );
}

/// Step 132: a lens ask becomes a `choice` question of its buttons, the default one recommended, and an answered one's
/// `action` its `choice`; its lens takes the `question` template, an informational lens keeps its own, `lenses.actions`
/// goes, and `asks.kind` admits `question` instead of `lens`.
#[test]
fn step_132_turns_lens_asks_into_choice_questions_and_drops_lens_actions() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..131]).unwrap();
    let actions = r#"[{"id":"ship","label":"Ship it","default":false,"danger":true},{"id":"wait","label":"Wait","default":true,"danger":false}]"#;
    c.execute_batch(&format!(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO lenses (workspace, id, placement, session, title, body, actions, set_by, set_ts, created_ts) VALUES
           ('/w', 'ship', 'chat', 'Lead', 'Ship?', '<p>Ship?</p>', '{actions}', 'Lead', 1, 1),
           ('/w', 'plan', 'chat', 'Lead', 'Plan', '<p>Plan</p>', '[]', 'Lead', 1, 1);
         INSERT INTO asks (id, session, pid, request, html, created_ts, state, kind, answer) VALUES
           (1, 'Lead', 0, 'ship', '{{\"id\":\"ship\",\"title\":\"Ship?\",\"actions\":{actions}}}', 1, 'pending', 'lens', NULL),
           (2, 'Lead', 0, 'ship', '{{\"id\":\"ship\",\"title\":\"Ship?\",\"actions\":{actions}}}', 2, 'answered', 'lens',
              '{{\"action\":\"ship\",\"note\":\"after lunch\"}}'),
           (3, 'Lead', 0, 'c', '<form></form>', 3, 'pending', 'tool', NULL);"
    ))
    .unwrap();
    migrate(&c, &MIGRATIONS[..132]).unwrap();
    assert_eq!(version(&c), 132);
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || kind || ' ' || state FROM asks ORDER BY id"
        ),
        [
            "1 question pending",
            "2 question answered",
            "3 tool pending"
        ]
    );
    let json_of = |sql: &str| -> serde_json::Value {
        let text: String = c.query_row(sql, [], |r| r.get(0)).unwrap();
        serde_json::from_str(&text).unwrap()
    };
    let question = serde_json::json!({
        "id": "ship",
        "title": "Ship?",
        "context": [],
        "recommendation": null,
        "template": "choice",
        "options": [
            {"id": "ship", "label": "Ship it", "why": null},
            {"id": "wait", "label": "Wait", "why": null}
        ],
        "recommended": "wait"
    });
    assert_eq!(json_of("SELECT html FROM asks WHERE id = 1"), question);
    assert_eq!(json_of("SELECT html FROM asks WHERE id = 2"), question);
    assert_eq!(
        json_of("SELECT answer FROM asks WHERE id = 2"),
        serde_json::json!({"choice": "ship", "note": "after lunch"})
    );
    assert_eq!(
        rows_of(&c, "SELECT html FROM asks WHERE id = 3"),
        ["<form></form>"]
    );
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || coalesce(template, '-') FROM lenses ORDER BY id"
        ),
        ["plan -", "ship question"]
    );
    assert!(c.prepare("SELECT actions FROM lenses").is_err());
    let lens = "INSERT INTO asks (id, session, pid, request, html, created_ts, kind) VALUES (9, 'Lead', 0, 'z', '{}', 9, 'lens')";
    assert!(c.execute(lens, []).is_err(), "`lens` is no kind any more");
    c.execute(&lens.replace("'lens'", "'question'"), [])
        .unwrap();
}

/// Step 134: an open document pin becomes an artifact (a report under `<state>/docs/`, else a document, its pull request
/// read off its links), an open note of the main session a pending `done` question with its chat lens, and everything
/// else (the stale upgrade notes, a job's pin, a done pin, a workspace without a main session) is gone with `pins`.
#[test]
fn step_134_turns_pins_into_artifacts_and_done_questions_and_drops_pins() {
    let dir = tempfile::tempdir().unwrap();
    let c = file_db(&dir.path().join("overlord.db"));
    c.pragma_update(None, "foreign_keys", true).unwrap();
    migrate(&c, &MIGRATIONS[..133]).unwrap();
    let state = dir.path().display();
    c.execute_batch(&format!(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0), ('/bare', 0, 0);
         INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES ('/w', 'Lead', 'lead', 1, 0);
         INSERT INTO artifacts (workspace, id, kind, session, file, files, title, state, created_ts, updated_ts)
           VALUES ('/w', 'art-aaaaaaaa', 'doc', NULL, '/w/taken.md', json_array('/w/taken.md'), 'Taken', 'open', 1, 1);
         INSERT INTO pins (workspace, id, title, text, links, cmd, level, created_ts, updated_ts, done_ts, source, kind, path) VALUES
           ('/w', 'D1', 'Report', '', '[\"https://github.com/o/r/pull/7\"]', NULL, 'NONE', 10, 11, NULL, NULL, 'doc', '{state}/docs/r/report.md'),
           ('/w', 'D2', 'Plain', '', '[]', NULL, 'NONE', 12, 13, NULL, NULL, 'doc', '/w/plain.md'),
           ('/w', 'D3', 'Taken again', '', '[]', NULL, 'NONE', 14, 15, NULL, NULL, 'doc', '/w/taken.md'),
           ('/w', 'D4', 'Done', '', '[]', NULL, 'NONE', 16, 17, 18, NULL, 'doc', '/w/done.md'),
           ('/w', 'N1', 'Revoke the <old> tokens', '- the trial ended'||char(10)||char(10)||'- after: the queue stops', '[\"https://x.y/z\"]', 'revoke --all', 'HIGH', 20, 21, NULL, NULL, 'note', NULL),
           ('/w', 'N2', 'Upgrade the server to Overlord 13.7.0', '', '[]', NULL, 'HIGH', 22, 22, NULL, NULL, 'note', NULL),
           ('/w', 'N3', 'Upgrade the server to Overlord 13.9.0', '', '[]', NULL, 'HIGH', 23, 23, NULL, NULL, 'note', NULL),
           ('/w', 'N4', 'Answered', '', '[]', NULL, 'LOW', 24, 24, 25, NULL, 'note', NULL),
           ('/w', 'N6', 'Sign in to Slack', '', '[]', NULL, 'HIGH', 29, 29, NULL, NULL, 'note', NULL),
           ('/w', 'J1', 'Job', '', '[]', NULL, 'LOW', 26, 26, NULL, 'mcp-logins', 'note', NULL),
           ('/w', 'A1', 'Artifact', '', '[]', NULL, 'LOW', 27, 27, NULL, 'artifact:art-aaaaaaaa', 'note', NULL),
           ('/bare', 'N5', 'No main session', '', '[]', NULL, 'LOW', 28, 28, NULL, NULL, 'note', NULL);"
    ))
    .unwrap();
    migrate(&c, &MIGRATIONS[..134]).unwrap();
    assert_eq!(version(&c), 134);

    assert_eq!(
        rows_of(
            &c,
            "SELECT kind || ' ' || coalesce(session, '-') || ' ' || file || ' ' || files || ' ' || title || ' ' || coalesce(pr, '-') || ' ' || state || ' ' || created_ts || ' ' || updated_ts
               FROM artifacts WHERE id <> 'art-aaaaaaaa' ORDER BY created_ts"
        ),
        [
            format!("report - {state}/docs/r/report.md [\"{state}/docs/r/report.md\"] Report o/r#7 open 10.0 11.0"),
            "doc - /w/plain.md [\"/w/plain.md\"] Plain - open 12.0 13.0".to_owned(),
        ]
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM artifacts WHERE id GLOB 'art-[a-z2-7][a-z2-7][a-z2-7][a-z2-7][a-z2-7][a-z2-7][a-z2-7][a-z2-7]'"
        ),
        3
    );

    assert_eq!(
        rows_of(
            &c,
            "SELECT session || ' ' || request || ' ' || kind || ' ' || state || ' ' || coalesce(slug, '-') FROM asks"
        ),
        [
            "Lead note-n1 question pending -",
            "Lead note-n6 question pending -"
        ]
    );
    let text: String = c
        .query_row("SELECT html FROM asks WHERE request = 'note-n1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({
            "id": "note-n1",
            "title": "Revoke the <old> tokens",
            "context": ["- the trial ended", "- after: the queue stops", "<https://x.y/z>"],
            "recommendation": null,
            "template": "done",
            "command": "revoke --all"
        })
    );
    // A note with no command still names its step: a `done` question's command is never empty.
    let text: String = c
        .query_row("SELECT html FROM asks WHERE request = 'note-n6'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["command"],
        "Sign in to Slack"
    );
    assert_eq!(
        rows_of(
            &c,
            "SELECT placement || ' ' || session || ' ' || id || ' ' || template || ' ' || title FROM lenses ORDER BY id"
        ),
        [
            "chat Lead note-n1 question Revoke the <old> tokens",
            "chat Lead note-n6 question Sign in to Slack"
        ]
    );
    let body: String = c
        .query_row("SELECT body FROM lenses WHERE id = 'note-n1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(body.contains("Revoke the &lt;old&gt; tokens"), "{body}");
    assert!(
        body.contains("<pre><code>revoke --all</code></pre>"),
        "{body}"
    );

    assert!(c.prepare("SELECT 1 FROM pins").is_err(), "pins is dropped");
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'pins%'"
        ),
        0
    );
}

/// Step 135: a custom role that used the vault uses both providers, one that did not none; `vault` is gone.
#[test]
fn step_135_turns_a_role_s_vault_flag_into_its_providers() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c, &MIGRATIONS[..134]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO roles (workspace, name, description, icon, placement, tools, vault, model, prompt, created_by, created_ts, updated_ts) VALUES
           ('/w', 'keys', 'd', 'x', 'scratch', '[]', 1, NULL, 'p', 'user', 1, 1),
           ('/w', 'plain', 'd', 'x', 'worktree', '[]', 0, NULL, 'p', 'user', 1, 1);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..135]).unwrap();
    assert_eq!(version(&c), 135);
    assert_eq!(
        rows_of(
            &c,
            "SELECT name || ' ' || vault_providers FROM roles ORDER BY name"
        ),
        ["keys [\"1password\",\"bitwarden\"]", "plain []"]
    );
    assert!(
        c.prepare("SELECT vault FROM roles").is_err(),
        "vault is dropped"
    );
}

/// Step 139: `lenses.actions` is `[]` for every lens kept before it; a question row and its old question lens stay as
/// they were, and the question still settles through its ask.
#[test]
fn step_139_adds_lens_actions_and_leaves_questions_as_they_were() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..138]).unwrap();
    let question = r#"{"id":"ship","title":"Ship?","context":[],"recommendation":null,"template":"choice","options":[{"id":"go","label":"Go","why":null},{"id":"wait","label":"Wait","why":null}],"recommended":"go"}"#;
    c.execute_batch(&format!(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO lenses (workspace, id, placement, session, title, template, body, set_by, set_ts, created_ts) VALUES
           ('/w', 'ship', 'chat', 'Lead', 'Ship?', 'question', '<p>Ship?</p>', 'Lead', 1, 1),
           ('/w', 'plan', 'chat', 'Lead', 'Plan', NULL, '<p>plan</p>', 'Lead', 1, 1);
         INSERT INTO asks (id, session, pid, request, html, created_ts, state, kind) VALUES
           (1, 'Lead', 0, 'ship', '{question}', 1, 'pending', 'question');"
    ))
    .unwrap();
    migrate(&c, &MIGRATIONS[..139]).unwrap();
    assert_eq!(version(&c), 139);
    assert_eq!(
        rows_of(
            &c,
            "SELECT id || ' ' || coalesce(template, '-') || ' ' || actions FROM lenses ORDER BY id"
        ),
        ["plan - []", "ship question []"]
    );
    assert_eq!(
        rows_of(&c, "SELECT id || ' ' || kind || ' ' || state FROM asks"),
        ["1 question pending"]
    );
    c.execute(
        "UPDATE asks SET state = 'answered', answer = '{\"choice\":\"go\"}' WHERE id = 1 AND state = 'pending'",
        [],
    )
    .unwrap();
    assert_eq!(
        rows_of(&c, "SELECT state || ' ' || answer FROM asks"),
        ["answered {\"choice\":\"go\"}"]
    );
}

#[test]
fn step_143_reserves_only_valid_slot_identities_and_guards_the_previous_writers_insert() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..142]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES
           ('/row', 0, 0), ('/event', 0, 0), ('/reference', 0, 0), ('/invalid', 0, 0), ('/new', 0, 0),
           ('/member', 0, 0), ('/train', 0, 0), ('/review', 0, 0), ('/link', 0, 0);
         INSERT INTO subjects (workspace, slug, title, created_ts) SELECT key, 'fix', 'Fix', 0 FROM workspaces;
         INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, depends, ordered_ts, updated_ts)
           VALUES ('/row', 4, 'acme/a', 'main', 'fix', 'Ann', 'ordered', '[]', 0, 0),
                  ('/event', 1, 'acme/a', 'main', 'fix', 'Ann', 'ordered', '[]', 0, 0),
                  ('/reference', 2, 'acme/a', 'main', 'fix', 'Ann', 'ordered',
                      '[46,0,-1]', 0, 0),
                  ('/invalid', 1, 'acme/a', 'main', 'fix', 'Ann', 'ordered', 'not json', 0, 0),
                  ('/invalid', 2, 'acme/a', 'main', 'fix', 'Ann', 'ordered', '{\"0\":77}', 0, 0),
                  ('/invalid', 3, 'acme/a', 'main', 'fix', 'Ann', 'ordered', '99', 0, 0),
                  ('/invalid', 4, 'acme/a', 'main', 'fix', 'Ann', 'ordered',
                      '[9223372036854775807,\"92\",91.0,9223372036854775808,null,true,{\"other\":99}]', 0, 0);
         INSERT INTO merge_event (workspace, slot_no, ts, kind) VALUES
           ('/event', 14, 0, 'ordered'), ('/vanished', 81, 0, 'ordered');
         INSERT INTO merge_train (id, workspace, repo, base, slot_no, driver, state, created_ts, updated_ts) VALUES
           (1, '/train', 'acme/a', 'main', 22, 'Ann', 'ended', 0, 0),
           (2, '/member', 'acme/a', 'main', NULL, 'Ann', 'ended', 0, 0);
         INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts) VALUES
           ('/member', 'acme/a', 2, 23, 1, 'abc', 0);
         INSERT INTO merge_head_reviews (workspace, repo, pr, sha, slot_no, state, due_ts, queued_ts) VALUES
           ('/review', 'acme/a', 1, 'abc', 24, 'done', 0, 0);
         INSERT INTO task_links (workspace, slug, repo, pr, slot_no, state, how, seen_ts) VALUES
           ('/link', 'fix', 'acme/a', 1, 25, 'merged', 'merge-slot', 0);",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..143]).unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT workspace || ':' || last_no FROM merge_slot_numbers ORDER BY workspace"
        ),
        [
            "/event:14",
            "/invalid:4",
            "/link:25",
            "/member:23",
            "/reference:46",
            "/review:24",
            "/row:4",
            "/train:22"
        ]
    );

    // The installed predecessor authoritatively computes MAX+1 over existing rows only.
    let predecessor = |workspace: &str| {
        c.execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
             VALUES (?1, (SELECT COALESCE(MAX(slot_no), 0) + 1 FROM merge_slot WHERE workspace=?1),
                     'acme/a', 'main', 'fix', 'Ann', 'ordered', 1, 1)",
            [workspace],
        )
    };
    predecessor("/row").unwrap();
    predecessor("/new").unwrap();
    c.execute(
        "DELETE FROM merge_slot WHERE workspace='/row' AND slot_no=5",
        [],
    )
    .unwrap();
    for workspace in [
        "/row",
        "/event",
        "/reference",
        "/member",
        "/train",
        "/review",
        "/link",
    ] {
        let refused = predecessor(workspace).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("merge slot number has already been reserved"),
            "{refused}"
        );
    }
    assert_eq!(
        rows_of(
            &c,
            "SELECT workspace || ':' || last_no FROM merge_slot_numbers ORDER BY workspace"
        ),
        [
            "/event:14",
            "/invalid:4",
            "/link:25",
            "/member:23",
            "/new:1",
            "/reference:46",
            "/review:24",
            "/row:5",
            "/train:22"
        ]
    );
}

fn ticket_assignment(c: &Connection, workspace: &str, slug: &str) -> Option<(i64, i64)> {
    c.query_row(
        "SELECT incarnation, epoch FROM ticket_assignments WHERE workspace=? AND slug=?",
        [workspace, slug],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .unwrap()
}

#[test]
fn step_144_tracks_subject_writes_from_a_connection_open_before_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let old = file_db(&path);
    old.pragma_update(None, "foreign_keys", false).unwrap();
    old.pragma_update(None, "recursive_triggers", false)
        .unwrap();
    migrate(&old, &MIGRATIONS[..143]).unwrap();
    old.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/one', 0, 0), ('/two', 0, 0);
         INSERT INTO subjects (workspace, slug, session, created_ts, pending_brief, started_ts)
           VALUES ('/one', 'fix', 'Ann', 0, 'old queued text', NULL);
         INSERT INTO subjects (workspace, slug, created_ts, closed_ts) VALUES ('/two', 'fix', 0, 1);",
    )
    .unwrap();
    // Prepare the old SQL before the migration so this also exercises statement recompilation.
    let mut transfer = old
        .prepare("UPDATE subjects SET session=? WHERE workspace='/one' AND slug='fix'")
        .unwrap();
    let new = file_db(&path);
    new.pragma_update(None, "foreign_keys", false).unwrap();
    migrate(&new, &MIGRATIONS[..144]).unwrap();
    let first = ticket_assignment(&new, "/one", "fix").unwrap();
    let other = ticket_assignment(&new, "/two", "fix").unwrap();
    assert_ne!(first.0, other.0);
    assert_eq!((first.1, other.1), (0, 0));
    assert_eq!(
        new.query_row::<(String, Option<f64>), _, _>(
            "SELECT pending_brief, started_ts FROM subjects WHERE workspace='/one' AND slug='fix'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap(),
        ("old queued text".to_owned(), None)
    );

    transfer.execute(["Ann"]).unwrap();
    assert_eq!(ticket_assignment(&new, "/one", "fix"), Some(first));
    transfer.execute(["Bob"]).unwrap();
    assert_eq!(ticket_assignment(&new, "/one", "fix"), Some((first.0, 1)));
    transfer.execute(["Ann"]).unwrap();
    assert_eq!(ticket_assignment(&new, "/one", "fix"), Some((first.0, 2)));
    let change_key = old
        .execute(
            "UPDATE subjects SET slug='renamed' WHERE workspace='/one'",
            [],
        )
        .unwrap_err();
    assert!(
        change_key
            .to_string()
            .contains("ticket workspace and slug cannot change")
    );

    old.execute(
        "DELETE FROM subjects WHERE workspace='/one' AND slug='fix'",
        [],
    )
    .unwrap();
    assert_eq!(ticket_assignment(&new, "/one", "fix"), None);
    old.execute(
        "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/one', 'fix', 'Ann', 0)",
        [],
    )
    .unwrap();
    let recreated = ticket_assignment(&new, "/one", "fix").unwrap();
    assert!(recreated.0 > first.0);
    assert_eq!(recreated.1, 0);
    old.execute(
        "INSERT OR REPLACE INTO subjects (workspace, slug, session, created_ts)
         VALUES ('/one', 'fix', 'Ann', 0)",
        [],
    )
    .unwrap();
    let replaced = ticket_assignment(&new, "/one", "fix").unwrap();
    assert!(replaced.0 > recreated.0);
    assert_eq!(replaced.1, 0);
    assert_eq!(ticket_assignment(&new, "/two", "fix"), Some(other));
}

#[test]
fn step_144_refuses_cross_slug_replacement_without_fk_or_recursive_triggers() {
    let c = Connection::open_in_memory().unwrap();
    c.pragma_update(None, "foreign_keys", false).unwrap();
    c.pragma_update(None, "recursive_triggers", false).unwrap();
    migrate(&c, &MIGRATIONS[..144]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/one', 0, 0), ('/two', 0, 0);
         INSERT INTO subjects (workspace, slug, id, created_ts) VALUES
           ('/one', 'fix', 'T1', 0), ('/one', 'other', 'T2', 0), ('/two', 'fix', 'T1', 0);",
    )
    .unwrap();
    let fix = ticket_assignment(&c, "/one", "fix").unwrap();
    let other = ticket_assignment(&c, "/one", "other").unwrap();
    for sql in [
        "INSERT OR REPLACE INTO subjects (workspace, slug, id, created_ts) VALUES ('/one', 'new', 'T1', 0)",
        "INSERT OR REPLACE INTO subjects (workspace, slug, id, created_ts) VALUES ('/one', 'other', 'T1', 0)",
        "UPDATE OR REPLACE subjects SET id='T1' WHERE workspace='/one' AND slug='other'",
    ] {
        let err = c.execute(sql, []).unwrap_err();
        assert!(
            err.to_string()
                .contains("ticket id already belongs to another slug"),
            "{err}"
        );
    }
    assert_eq!(
        rows_of(
            &c,
            "SELECT workspace || ':' || slug || ':' || id FROM subjects ORDER BY workspace, slug"
        ),
        ["/one:fix:T1", "/one:other:T2", "/two:fix:T1"]
    );
    assert_eq!(ticket_assignment(&c, "/one", "fix"), Some(fix));
    assert_eq!(ticket_assignment(&c, "/one", "other"), Some(other));
    assert_eq!(ticket_assignment(&c, "/one", "new"), None);
    assert_eq!(
        count(&c, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
}

#[test]
fn step_144_rolls_back_backfill_and_triggers_if_the_foreign_key_check_fails() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..143]).unwrap();
    c.pragma_update(None, "foreign_keys", false).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/ok', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/ok', 'fix', 0), ('/orphan', 'fix', 0);",
    )
    .unwrap();
    c.pragma_update(None, "foreign_keys", true).unwrap();
    let before = master(&c);

    migrate(&c, &MIGRATIONS[..144]).unwrap_err();

    assert_eq!(version(&c), 143);
    assert_eq!(master(&c), before);
    assert!(foreign_keys(&c));
    c.execute("DELETE FROM subjects WHERE workspace='/orphan'", [])
        .unwrap();
    migrate(&c, &MIGRATIONS[..144]).unwrap();
    assert_eq!(version(&c), 144);
    assert_eq!(count(&c, "SELECT count(*) FROM ticket_assignments"), 1);
    assert!(ticket_assignment(&c, "/ok", "fix").is_some());
}

#[test]
fn step_144_rejects_a_subject_insert_when_incarnations_are_exhausted() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..144]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 'old', 0);
         UPDATE sqlite_sequence SET seq=9223372036854775807 WHERE name='ticket_assignments';",
    )
    .unwrap();
    let old = ticket_assignment(&c, "/w", "old").unwrap();
    let failure = c
        .execute(
            "INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 'new', 0)",
            [],
        )
        .unwrap_err();
    assert_eq!(
        failure.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DiskFull)
    );
    assert_eq!(count(&c, "SELECT count(*) FROM subjects"), 1);
    assert_eq!(ticket_assignment(&c, "/w", "old"), Some(old));
    assert_eq!(ticket_assignment(&c, "/w", "new"), None);
}

fn checkpoint(c: &Connection, workspace: &str, slug: &str) -> i64 {
    c.query_row(
        "SELECT start_revision FROM ticket_assignments WHERE workspace=? AND slug=?",
        [workspace, slug],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn step_145_tracks_equal_checkpoint_writes_from_a_predecessor_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let old = file_db(&path);
    old.pragma_update(None, "recursive_triggers", false)
        .unwrap();
    migrate(&old, &MIGRATIONS[..144]).unwrap();
    old.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/one', 0, 0), ('/two', 0, 0);
         INSERT INTO sessions (workspace, name, created_ts) VALUES ('/one', 'Ann', 0), ('/one', 'Bob', 0), ('/two', 'Ann', 0);
         INSERT INTO subjects (workspace, slug, session, created_ts, pending_brief, started_ts)
           VALUES ('/one', 'fix', 'Ann', 0, 'brief', 4), ('/two', 'fix', 'Ann', 0, 'other', 3);",
    )
    .unwrap();
    let original = ticket_assignment(&old, "/one", "fix").unwrap();
    let table_pages = |conn: &Connection| {
        rows_of(
            conn,
            "SELECT name || ':' || rootpage FROM sqlite_master
             WHERE name IN ('subjects', 'ticket_assignments') ORDER BY name",
        )
    };
    let before = table_pages(&old);
    let mut store = old
        .prepare("UPDATE subjects SET pending_brief=? WHERE workspace='/one' AND slug='fix'")
        .unwrap();
    let mut consume = old
        .prepare(
            "UPDATE subjects SET pending_brief=NULL, started_ts=?
             WHERE workspace='/one' AND slug='fix'",
        )
        .unwrap();
    let mut stamp_head = old
        .prepare(
            "UPDATE subjects SET started_ts=?1
             WHERE workspace=?2 AND slug=(SELECT slug FROM subjects
                 WHERE workspace=?2 AND session=?3 AND closed_ts IS NULL ORDER BY created_ts, slug LIMIT 1)",
        )
        .unwrap();
    let new = file_db(&path);
    new.pragma_update(None, "recursive_triggers", false)
        .unwrap();
    migrate(&new, &MIGRATIONS[..145]).unwrap();
    assert_eq!(version(&new), 145);
    assert_eq!(table_pages(&new), before, "no table rebuild");
    assert_eq!(ticket_assignment(&new, "/one", "fix"), Some(original));
    assert_eq!(checkpoint(&new, "/one", "fix"), 0);
    assert_eq!(
        new.query_row::<(String, f64), _, _>(
            "SELECT pending_brief, started_ts FROM subjects WHERE workspace='/one' AND slug='fix'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap(),
        ("brief".to_owned(), 4.0)
    );

    store.execute(["brief"]).unwrap();
    assert_eq!(checkpoint(&new, "/one", "fix"), 1);
    new.execute(
        "UPDATE subjects SET pending_brief='brief' WHERE workspace='/one' AND slug='fix'",
        [],
    )
    .unwrap();
    assert_eq!(checkpoint(&old, "/one", "fix"), 2);
    consume.execute([4.0]).unwrap();
    assert_eq!(
        checkpoint(&new, "/one", "fix"),
        3,
        "one bump for two columns"
    );
    consume.execute([4.0]).unwrap();
    assert_eq!(
        checkpoint(&new, "/one", "fix"),
        4,
        "same timestamp and NULL"
    );
    stamp_head
        .execute(rusqlite::params![4.0, "/one", "Ann"])
        .unwrap();
    assert_eq!(checkpoint(&new, "/one", "fix"), 5, "started_ts-only writer");
    assert_eq!(
        new.query_row::<(Option<String>, f64), _, _>(
            "SELECT pending_brief, started_ts FROM subjects WHERE workspace='/one' AND slug='fix'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap(),
        (None, 4.0)
    );
    assert_eq!(checkpoint(&new, "/two", "fix"), 0);
    old.execute_batch(
        "UPDATE subjects SET title='new title' WHERE workspace='/one' AND slug='fix';
         UPDATE subjects SET session='Bob' WHERE workspace='/one' AND slug='fix';
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/one', 'fresh', 6);",
    )
    .unwrap();
    assert_eq!(
        ticket_assignment(&new, "/one", "fix"),
        Some((original.0, 1))
    );
    assert_eq!(checkpoint(&new, "/one", "fix"), 5, "unrelated updates");
    assert_eq!(checkpoint(&new, "/one", "fresh"), 0);
    old.execute(
        "INSERT OR REPLACE INTO subjects (workspace, slug, session, created_ts)
         VALUES ('/one', 'fix', 'Bob', 5)",
        [],
    )
    .unwrap();
    assert!(ticket_assignment(&new, "/one", "fix").unwrap().0 > original.0);
    assert_eq!(checkpoint(&new, "/one", "fix"), 0);
}

#[test]
fn step_145_checkpoint_exhaustion_rolls_back_the_brief_write() {
    let c = enforcing();
    migrate(&c, MIGRATIONS).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts, pending_brief) VALUES ('/w', 'fix', 0, 'old');
         UPDATE ticket_assignments SET start_revision=9223372036854775807;",
    )
    .unwrap();
    let error = c
        .execute(
            "UPDATE subjects SET pending_brief='new' WHERE slug='fix'",
            [],
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("ticket start revision exhausted")
    );
    assert_eq!(
        rows_of(&c, "SELECT pending_brief FROM subjects WHERE slug='fix'"),
        ["old"]
    );
    assert_eq!(checkpoint(&c, "/w", "fix"), i64::MAX);
}

#[test]
fn step_146_keeps_terminal_task_links_as_history_not_wake_backlog() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wake.db");
    let old = file_db(&path);
    migrate(&old, &MIGRATIONS[..145]).unwrap();
    old.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/w', 'a', 0), ('/w', 'b', 0);
         INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, resolved_ts,
                                resolved_by, outcome, woken_ts, card_id)
         VALUES ('/w', 'a', 'b', 'link', 'Ann', 1, 2, 'user', 'cleared', 3, 31);",
    )
    .unwrap();
    let new = file_db(&path);
    let pages = |c: &Connection| {
        rows_of(
            c,
            "SELECT name || ':' || rootpage FROM sqlite_master
              WHERE name IN ('subjects', 'task_deps', 'ticket_assignments') ORDER BY name",
        )
    };
    let before = pages(&old);
    migrate(&new, &MIGRATIONS[..146]).unwrap();
    assert_eq!(version(&new), 146);
    assert_eq!(
        pages(&new),
        before,
        "adding the outbox does not rebuild existing tables"
    );
    assert_eq!(
        rows_of(
            &new,
            "SELECT resolved_by || ' ' || outcome FROM task_deps WHERE card_id=31
              AND woken_ts=3 AND woken_incarnation IS NULL AND woken_epoch IS NULL"
        ),
        ["user cleared"]
    );
    assert_eq!(count(&new, "SELECT COUNT(*) FROM task_link_wakes"), 0);
}

#[test]
fn step_152_keeps_existing_split_role_models_as_legacy() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..151]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO role_models (workspace, role, model, effort, set_ts) VALUES
           ('/w', 'lead', 'm', 'high', 0),
           ('/w', 'worker', 'p/m:high', NULL, 0);",
    )
    .unwrap();

    migrate(&c, &MIGRATIONS[..152]).unwrap();
    assert_eq!(
        rows_of(
            &c,
            "SELECT role || ':' || model || ':' || coalesce(effort, '-') || ':' || model_exact
             FROM role_models ORDER BY role",
        ),
        ["lead:m:high:0", "worker:p/m:high:-:0"],
    );
}

#[test]
fn step_153_tracks_recorded_route_changes_and_does_not_mark_legacy_wakes_admitted() {
    let c = enforcing();
    migrate(&c, &MIGRATIONS[..152]).unwrap();
    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
         INSERT INTO sessions (workspace, name, pane, created_ts) VALUES ('/w', 'Ann', 'pane', 0);
         INSERT INTO task_link_wakes (card_id, workspace, slug, session, incarnation, epoch, state, deadline, text)
           VALUES (1, '/w', 'ticket', 'Ann', 1, 0, 'claimed', 10, 'synthetic notice');",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..153]).unwrap();
    let route = || {
        count(
            &c,
            "SELECT id FROM session_route_generations WHERE workspace='/w' AND session='Ann'",
        )
    };
    let original = route();
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM task_link_wakes WHERE observe_route IS NULL AND observe_until IS NULL"
        ),
        1
    );
    c.execute_batch("UPDATE sessions SET gone_ts=1 WHERE name='Ann'")
        .unwrap();
    assert_eq!(route(), original);
    c.execute_batch("UPDATE sessions SET retired_ts=2 WHERE name='Ann'")
        .unwrap();
    let retired = route();
    assert!(retired > original);
    c.execute_batch("UPDATE sessions SET retired_ts=NULL WHERE name='Ann'")
        .unwrap();
    let revived = route();
    assert!(revived > retired);
    c.execute_batch("UPDATE sessions SET pane='new pane' WHERE name='Ann'")
        .unwrap();
    let moved = route();
    assert!(moved > revived);
    c.execute_batch(
        "DELETE FROM sessions WHERE name='Ann';
         INSERT INTO sessions (workspace, name, pane, created_ts) VALUES ('/w', 'Ann', 'new pane', 0);",
    )
    .unwrap();
    assert!(route() > moved);
}

fn queue_check_links() -> Connection {
    let c = two_tickets(153);
    c.execute_batch(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, ordered_ts, updated_ts)
         VALUES ('/w', 1, 'owner/repo', 'main', 'b', 'Ann', 11, 'head-b', 'preparing', 0, 0);
         INSERT INTO task_links (link_id, workspace, slug, repo, repo_id, pr, slot_no, base, state, checks_head, how, seen_ts)
         VALUES (1, '/w', 'a', 'owner/repo', 7, 10, NULL, 'main', 'open', 'head-a', 'manual', 0),
                (2, '/w', 'b', 'owner/repo', 7, 11, 1, 'main', 'open', 'head-b', 'merge-slot', 0);
         INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, since)
         VALUES ('/w', 1, 'queue', 'candidate', 'build', 'fail', 1),
                ('/w', 2, 'queue', 'candidate', 'lint', 'fail', 1);",
    )
    .unwrap();
    c
}

fn prove_queue_check(c: &Connection, link_id: i64) {
    c.execute(
        "INSERT INTO task_link_queue_observations
            (workspace, link_id, incarnation, lane_revision, repo, repo_id, pr, slot_no, base, head, candidate)
         SELECT l.workspace, l.link_id, a.incarnation, r.revision, l.repo, l.repo_id, l.pr, l.slot_no,
                coalesce(q.base, l.base), coalesce(q.head_sha, l.checks_head), 'candidate'
           FROM task_links l JOIN ticket_assignments a USING (workspace, slug)
           JOIN task_link_queue_lane_revisions r USING (link_id)
           LEFT JOIN merge_slot q USING (workspace, slot_no)
          WHERE l.link_id = ?1",
        [link_id],
    )
    .unwrap();
}

fn queue_lane_revision(c: &Connection, link_id: i64) -> i64 {
    c.query_row(
        "SELECT revision FROM task_link_queue_lane_revisions WHERE link_id = ?1",
        [link_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn step_154_keeps_legacy_queue_checks_without_provenance() {
    let c = queue_check_links();
    migrate(&c, &MIGRATIONS[..154]).unwrap();

    assert_eq!(
        rows_of(
            &c,
            "SELECT name || ':' || sha || ':' || state FROM task_link_trunk_checks
              WHERE kind = 'queue' ORDER BY link_id",
        ),
        ["build:candidate:fail", "lint:candidate:fail"],
    );
    assert_eq!(
        count(&c, "SELECT count(*) FROM task_link_queue_observations"),
        0,
    );
}

#[test]
fn step_154_invalidates_queue_provenance_on_legacy_writes() {
    let c = queue_check_links();
    migrate(&c, &MIGRATIONS[..154]).unwrap();

    let prove = |link_id| prove_queue_check(&c, link_id);
    let proven = || {
        rows_of(
            &c,
            "SELECT CAST(link_id AS TEXT) FROM task_link_queue_observations ORDER BY link_id",
        )
    };
    // The existing writer's UPSERT can insert a row or overwrite a same-name result, including with unchanged data.
    let write = |kind: &str, name: &str| {
        c.execute(
            "INSERT INTO task_link_trunk_checks
                (workspace, link_id, kind, sha, name, state, url, since, queued, started, finished)
             VALUES ('/w', 1, ?1, 'candidate', ?2, 'fail', '', 1, 0, NULL, NULL)
             ON CONFLICT (workspace, link_id, kind, name) DO UPDATE SET
               url=excluded.url,
               since=CASE WHEN task_link_trunk_checks.state=excluded.state THEN task_link_trunk_checks.since
                          ELSE excluded.since END,
               step=CASE WHEN task_link_trunk_checks.state=excluded.state THEN task_link_trunk_checks.step
                         ELSE NULL END,
               state=excluded.state,
               queued=excluded.queued,
               started=excluded.started,
               finished=excluded.finished",
            [kind, name],
        )
        .unwrap();
    };

    prove(1);
    prove(2);
    write("main", "build");
    write("main", "build");
    c.execute_batch(
        "DELETE FROM task_link_trunk_checks WHERE workspace='/w' AND link_id=1 AND kind='main';
         UPDATE task_link_trunk_checks SET step='compile'
          WHERE workspace='/w' AND link_id=1 AND kind='queue' AND sha='candidate' AND name='build' AND state='fail';",
    )
    .unwrap();
    assert_eq!(proven(), ["1", "2"], "main writes and step-only edits");

    write("queue", "build");
    assert_eq!(proven(), ["2"], "same-candidate, same-value queue UPSERT");

    prove(1);
    write("queue", "test");
    assert_eq!(proven(), ["2"], "inserting another check on the candidate");

    prove(1);
    c.execute_batch(
        "DELETE FROM task_link_trunk_checks WHERE workspace='/w' AND link_id=1 AND kind='queue' AND name='test';",
    )
    .unwrap();
    assert_eq!(proven(), ["2"], "deleting one of the candidate's checks");

    prove(1);
    c.execute_batch(
        "UPDATE task_link_trunk_checks SET link_id=2 WHERE workspace='/w' AND link_id=1 AND kind='queue' AND name='build';",
    )
    .unwrap();
    assert!(proven().is_empty(), "both sides of a moved queue check");
}

#[test]
fn step_154_an_old_queue_proof_cannot_become_current_after_lane_aba() {
    let c = queue_check_links();
    migrate(&c, &MIGRATIONS[..154]).unwrap();

    for (link_id, changes) in [
        (
            1,
            [
                "UPDATE task_links SET base='release' WHERE link_id=1",
                "UPDATE task_links SET base='main' WHERE link_id=1",
                "UPDATE task_links SET checks_head='head-next' WHERE link_id=1",
                "UPDATE task_links SET checks_head='head-a' WHERE link_id=1",
                "UPDATE task_links SET state='closed' WHERE link_id=1",
                "UPDATE task_links SET state='open' WHERE link_id=1",
            ],
        ),
        (
            2,
            [
                "UPDATE merge_slot SET base='release' WHERE workspace='/w' AND slot_no=1",
                "UPDATE merge_slot SET base='main' WHERE workspace='/w' AND slot_no=1",
                "UPDATE merge_slot SET head_sha='head-next' WHERE workspace='/w' AND slot_no=1",
                "UPDATE merge_slot SET head_sha='head-b' WHERE workspace='/w' AND slot_no=1",
                "UPDATE merge_slot SET state='cancelled' WHERE workspace='/w' AND slot_no=1",
                "UPDATE merge_slot SET state='preparing' WHERE workspace='/w' AND slot_no=1",
            ],
        ),
    ] {
        prove_queue_check(&c, link_id);
        let original = queue_lane_revision(&c, link_id);
        let mut previous = original;
        for change in changes {
            c.execute_batch(change).unwrap();
            let current = queue_lane_revision(&c, link_id);
            assert!(
                current > previous,
                "{change} must replace the lane revision"
            );
            previous = current;
        }
        let stored_proof: i64 = c
            .query_row(
                "SELECT lane_revision FROM task_link_queue_observations WHERE link_id = ?1",
                [link_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stored_proof, original,
            "the receipt keeps its original revision"
        );
        assert_ne!(
            stored_proof, previous,
            "restoring the lane cannot revive the receipt"
        );
    }
}

#[test]
fn step_154_only_replaces_tokens_for_affected_queue_lanes() {
    let c = queue_check_links();
    migrate(&c, &MIGRATIONS[..154]).unwrap();
    let standalone = queue_lane_revision(&c, 1);
    let slotted = queue_lane_revision(&c, 2);

    c.execute_batch(
        "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/other', 0, 0);
         INSERT INTO subjects (workspace, slug, created_ts) VALUES ('/other', 'b', 0);
         INSERT INTO task_links (link_id, workspace, slug, repo, repo_id, pr, slot_no, state, how, seen_ts)
         VALUES (3, '/other', 'b', 'owner/repo', 7, 11, 1, 'open', 'merge-slot', 0);",
    )
    .unwrap();
    let other = queue_lane_revision(&c, 3);

    c.execute_batch(
        "UPDATE task_links SET base=base, checks_head=checks_head, state='merged', seen_ts=1, merge_sha='merge-b';
         UPDATE merge_slot SET base=base, head_sha=head_sha, state='ready', updated_ts=1;
         UPDATE merge_slot SET state='called';
         UPDATE merge_slot SET state='merged';
         INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
         VALUES ('/w', 2, 'owner/repo', 'main', 'b', 'Ann', 'ordered', 0, 0);
         UPDATE merge_slot SET base='release' WHERE workspace='/w' AND slot_no=2;
         DELETE FROM merge_slot WHERE workspace='/w' AND slot_no=2;",
    )
    .unwrap();
    assert_eq!(queue_lane_revision(&c, 1), standalone);
    assert_eq!(queue_lane_revision(&c, 2), slotted);
    assert_eq!(queue_lane_revision(&c, 3), other);

    c.execute_batch(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, ordered_ts, updated_ts)
         VALUES ('/other', 1, 'owner/repo', 'main', 'b', 'Ann', 11, 'head-b', 'preparing', 0, 0);",
    )
    .unwrap();
    let attached = queue_lane_revision(&c, 3);
    assert!(attached > other);

    c.execute_batch("DELETE FROM merge_slot WHERE workspace='/other' AND slot_no=1")
        .unwrap();
    assert!(queue_lane_revision(&c, 3) > attached);
    assert_eq!(
        queue_lane_revision(&c, 2),
        slotted,
        "slot numbers are scoped to a workspace"
    );
    assert_eq!(queue_lane_revision(&c, 1), standalone);
}

#[test]
fn step_154_uses_the_partial_index_to_stream_open_tasks() {
    let c = two_tickets(153);
    c.execute_batch(
        "WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i+1 FROM n WHERE i<200)
         INSERT INTO subjects (workspace, slug, created_ts, closed_ts)
         SELECT '/w', 'closed-' || i, 0, 1 FROM n;",
    )
    .unwrap();
    migrate(&c, &MIGRATIONS[..154]).unwrap();
    c.execute_batch("ANALYZE").unwrap();

    let plan = c
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT s.slug,s.id,s.title,s.project,s.session,s.pending_brief IS NOT NULL,
                    a.incarnation,a.epoch,s.created_ts
               FROM subjects s LEFT JOIN ticket_assignments a ON a.workspace=s.workspace AND a.slug=s.slug
              WHERE s.workspace=?1 AND s.closed_ts IS NULL ORDER BY s.slug",
        )
        .unwrap()
        .query_map(["/w"], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(
        plan.iter().any(|d| d.contains("subjects_open_by_slug")),
        "{plan:?}",
    );
    assert!(!plan.iter().any(|d| d.contains("TEMP B-TREE")), "{plan:?}");
}
