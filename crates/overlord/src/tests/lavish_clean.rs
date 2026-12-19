//! The daily clean of artifacts (`lavish::clean`): rows and archive folders go 30 days after `ended_ts`, by the
//! injected clock.

use crate::tests::api_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::jobs::JobDeps;

/// `lavish.keep-seconds` at its code default, in seconds: the ages this fixture writes are measured from it.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds"
)]
const KEEP_SECONDS: f64 = crate::config::stored::LAVISH_KEEP_SECONDS as f64;
use crate::lavish::clean::{
    ARTIFACTS_CRON, ARTIFACTS_SCHEDULE, artifacts_clean, clean, ensure_artifacts_schedule,
};
use crate::lavish::store;
use crate::rpc::fake::FakeHost;
use api_support::{Fixture, KEY, T0};
use overlord_core::FixedClock;
use overlord_db::Db;
use serde_json::{Map, json};

const DAY: f64 = 86_400.0;
const NOW: f64 = T0 + 100.0 * DAY;

fn insert(db: &Db, id: &str, state: &str, file: &Path, ended: Option<f64>) {
    db.conn()
        .execute(
            "INSERT INTO artifacts (workspace, id, kind, session, slug, file, files, title, lavish_key, state, created_ts, updated_ts, ended_ts)
             VALUES (?1, ?2, 'lavish', 'Ann', 't1', ?3, json_array(?3), 'Billing', 'k', ?4, 1, 1, ?5)",
            rusqlite::params![KEY, id, file.to_string_lossy(), state, ended],
        )
        .unwrap();
}

fn ids(db: &Db) -> Vec<String> {
    let mut ids: Vec<String> = store::list(db, KEY, None, None, None)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    ids.sort();
    ids
}

struct Rig {
    fixture: Fixture,
    state: PathBuf,
    /// A worktree: the source files of `ended` rows.
    tree: tempfile::TempDir,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let state = fixture.world.state_dir();
    Rig {
        fixture,
        state,
        tree: tempfile::tempdir().unwrap(),
    }
}

impl Rig {
    /// An archive as `lavish::archive` writes it: `<state>/artifacts/test-workspace/<folder>/index.html`, with a second
    /// file beside it to show the whole folder goes. The canonical path of `index.html`.
    fn archive(&self, folder: &str) -> PathBuf {
        let dir = self.state.join("artifacts/test-workspace").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html>archived</html>").unwrap();
        std::fs::write(dir.join("note.txt"), "beside it").unwrap();
        std::fs::canonicalize(dir.join("index.html")).unwrap()
    }

    fn source(&self, name: &str) -> PathBuf {
        let file = self.tree.path().join(name);
        std::fs::write(&file, "<html>source</html>").unwrap();
        file
    }
}

fn folder(file: &Path) -> &Path {
    file.parent().unwrap()
}

/// The retention counts `clean` reports beside the artifact ones.
fn retention(out: &serde_json::Value) -> serde_json::Value {
    out["retention"].clone()
}

#[test]
fn clean_deletes_what_ended_thirty_days_ago_and_only_the_archive_folders_it_made() {
    let rig = rig();
    let db = rig.fixture.open_db();
    let old = NOW - KEEP_SECONDS - DAY;
    let (gone, boundary, kept) = (
        rig.archive("art-aaaaaaaa"),
        rig.archive("art-ffffffff"),
        rig.archive("art-bbbbbbbb"),
    );
    insert(&db, "art-aaaaaaaa", "archived", &gone, Some(old));
    insert(
        &db,
        "art-ffffffff",
        "archived",
        &boundary,
        Some(NOW - KEEP_SECONDS),
    );
    insert(
        &db,
        "art-bbbbbbbb",
        "archived",
        &kept,
        Some(NOW - KEEP_SECONDS + 1.0),
    );
    let source = rig.source("ended.html");
    insert(&db, "art-cccccccc", "ended", &source, Some(old));
    insert(&db, "art-dddddddd", "open", &rig.source("open.html"), None);
    // An archived row whose file is not one the archive made: the row goes, the file is nobody's to delete.
    let outside = rig.source("outside.html");
    insert(&db, "art-eeeeeeee", "archived", &outside, Some(old));
    // An archive already gone from disk does not keep its row.
    insert(
        &db,
        "art-hhhhhhhh",
        "archived",
        &rig.state
            .join("artifacts/test-workspace/art-hhhhhhhh/index.html"),
        Some(old),
    );
    // An archived row pointing into a folder that is not named by its id: the folder is not this row's to delete.
    let foreign = rig.archive("shared");
    insert(&db, "art-iiiiiiii", "archived", &foreign, Some(old));

    let out = clean(&db, &rig.state, NOW).unwrap();

    assert_eq!(
        retention(&out),
        json!({ "memory_docs": 0, "web_audit": 0, "watcher_history": 0, "ticket_history": 0 })
    );
    assert_eq!(out["rows"], 6);
    assert_eq!(out["archives"], 2);
    assert_eq!(ids(&db), ["art-bbbbbbbb", "art-dddddddd"]);
    assert!(
        !folder(&gone).exists() && !folder(&boundary).exists(),
        "30 days after ended_ts, inclusive: the whole folder"
    );
    assert!(kept.exists(), "29 days and 23 h 59 min 59 s: kept");
    assert!(
        source.exists() && outside.exists() && foreign.exists(),
        "nothing that is not an archive folder of the row's goes"
    );
}

#[test]
fn an_archive_folder_that_cannot_be_removed_keeps_its_row_for_the_next_day() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig();
    let db = rig.fixture.open_db();
    // A folder its files cannot be unlinked from (not run as root: root ignores the mode).
    let stuck = rig.archive("art-gggggggg");
    std::fs::set_permissions(folder(&stuck), std::fs::Permissions::from_mode(0o555)).unwrap();
    insert(
        &db,
        "art-gggggggg",
        "archived",
        &stuck,
        Some(NOW - KEEP_SECONDS - 1.0),
    );
    insert(
        &db,
        "art-aaaaaaaa",
        "ended",
        &rig.source("e.html"),
        Some(NOW - KEEP_SECONDS - 1.0),
    );
    let out = clean(&db, &rig.state, NOW).unwrap();
    std::fs::set_permissions(folder(&stuck), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out["rows"], 1);
    assert_eq!(out["archives"], 0);
    assert_eq!(ids(&db), ["art-gggggggg"]);
    assert!(stuck.exists());
}

#[tokio::test]
async fn the_job_cleans_on_the_injected_clock_through_its_own_db_handle() {
    let rig = rig();
    let db = rig.fixture.open_db();
    let file = rig.archive("art-aaaaaaaa");
    insert(&db, "art-aaaaaaaa", "archived", &file, Some(T0));
    let shared = Arc::new(Mutex::new(rig.fixture.open_db()));
    let deps = |now: f64| JobDeps {
        db: Arc::clone(&shared),
        notify: Arc::new(crate::notice::RecordingNotify::default()),
        env: rig.fixture.env.clone(),
        clock: Arc::new(FixedClock::new(now)),
        rpc: Arc::new(FakeHost::down()),
    };
    // Twenty-nine days on: nothing.
    let early = artifacts_clean(Map::new(), deps(T0 + 29.0 * DAY))
        .await
        .unwrap();
    assert_eq!(early["rows"], 0);
    assert_eq!(early["archives"], 0);
    assert!(file.exists());
    let late = artifacts_clean(Map::new(), deps(T0 + 30.0 * DAY))
        .await
        .unwrap();
    assert_eq!(late["rows"], 1);
    assert_eq!(late["archives"], 1);
    assert!(!folder(&file).exists());
    assert_eq!(ids(&db), Vec::<String>::new());
}

#[test]
fn the_cron_row_is_seeded_once_daily_and_an_edited_one_is_left_alone() {
    let rig = rig();
    let db = rig.fixture.open_db();
    let env = rig
        .fixture
        .env
        .clone()
        .with("OVERLORD_ARTIFACTS_WORKSPACE", KEY);
    assert_eq!(ensure_artifacts_schedule(&db, &env, T0).unwrap(), "added");
    let row = |db: &Db| -> (String, String, String, i64) {
        db.conn()
            .query_row(
                "SELECT workspace, schedule, action, enabled FROM crons WHERE name=?",
                [ARTIFACTS_CRON],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
    };
    assert_eq!(
        row(&db),
        (
            KEY.to_owned(),
            ARTIFACTS_SCHEDULE.to_owned(),
            "artifacts.clean".to_owned(),
            1
        )
    );
    assert_eq!(ARTIFACTS_SCHEDULE, "17 4 * * *");
    assert_eq!(
        ensure_artifacts_schedule(&db, &env, T0 + 1.0).unwrap(),
        "present"
    );
    db.conn()
        .execute("UPDATE crons SET enabled=0 WHERE name=?", [ARTIFACTS_CRON])
        .unwrap();
    assert_eq!(
        ensure_artifacts_schedule(&db, &env, T0 + 2.0).unwrap(),
        "present"
    );
    assert_eq!(row(&db).3, 0);
}

#[test]
fn the_action_is_declared_and_the_lavish_table_registers_it() {
    assert!(crate::jobs::actions::JOB_ACTIONS.contains(&"artifacts.clean"));
    let registered: Vec<&str> = crate::daemon::compose::job_tables()
        .iter()
        .flatten()
        .map(|(name, _)| *name)
        .collect();
    assert!(registered.contains(&"artifacts.clean"), "{registered:?}");
}
