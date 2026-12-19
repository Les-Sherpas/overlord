//! The pools and the daemon's session-health passes, ported from the TS reviewer pool tests: the reviewer pool keeper
//! (`reviewer::pool`) and its view, the hung-session pass (`swarm::hung`), the provider fallback (`swarm::fallback`),
//! and `overlord reviewer show` through the CLI.

use crate::tests::notice_support::{Told, body, head};
use crate::tests::verb_support;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::config::stored::SPAWN_BACKOFF_SECONDS;
use crate::config::stored::{FALLBACK_DEFAULT, POOL_SIZE};
use crate::reviewer::pool::{PoolMemory, PoolOps, keep_pool};
use crate::reviewer::requests::{
    Ask, MergeAsk, RequestState, assign, open_requests, request_merge,
};
use crate::reviewer::show::pool_view;
use crate::rpc::backend::BoxFuture;
use crate::session_host::{PROGRAM, SessionPane};
use crate::store::overrides::{ModelOverride, override_of, put_override};
use crate::store::sessions::Session;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::fallback::{
    FRESH_SECONDS, FallbackEpisodes, FallbackOps, FallbackOutcome, RefusalKind, fallback_all,
    fallback_idle, fallback_model, refusal_at,
};
use crate::swarm::hung::{
    HungClocks, HungEpisodes, HungKind, HungOps, HungOutcome, PaneReader, STALL_SECONDS, hung_all,
    hung_idle, session_state,
};
use crate::tests::slot_support::{ReadySlot, ready_slot};
use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Value, json};

const T0: f64 = 1_800_000_000.0;
const REPO: &str = "Les-Sherpas/overlord";
/// The slug as the db stores it (migration step 95): a notice quoting a stored request names it so.
const STORED: &str = "les-sherpas/overlord";

/// An empty list, shown whole on failure.
#[track_caller]
fn none<T: std::fmt::Debug + PartialEq>(items: &[T]) {
    assert_eq!(items, []);
}

fn workspace(key: &str) -> Db {
    let db = testdb();
    init_workspace(
        &db,
        key,
        "Lead",
        T0,
        &WorkspaceFields {
            name: Some("garden"),
            pane: Some("Lead"),
            home: Some("Lead"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    db
}

fn sql(db: &Mutex<Db>, sql: &str, params: impl rusqlite::Params) {
    db.lock().unwrap().conn().execute(sql, params).unwrap();
}

fn add_reviewer(db: &Db, key: &str, session: &str, idle: f64, slot: &str) {
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, instance, name, pane, home, model, created_ts, idle_ts)
             VALUES ('reviewer', ?, ?, ?, ?, ?, NULL, ?, ?)",
            rusqlite::params![
                key,
                slot,
                session,
                format!("pr{slot}"),
                format!("wr{slot}"),
                idle,
                idle
            ],
        )
        .unwrap();
}

fn ticket(db: &Db, key: &str, slug: &str, session: Option<&str>, title: &str) {
    tickets::add(
        db,
        key,
        &NewTicket {
            slug,
            title,
            session,
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
}

/// A ready merge slot for `s1`'s PR 1 at `h1`, and its review request.
fn merge_request(db: &Db, key: &str, repo: &str, author: Option<&str>) {
    ready_slot(
        db,
        key,
        &ReadySlot {
            repo,
            base: "main",
            pr: 1,
            slug: "s1",
            session: author.unwrap_or(""),
            head: "h1",
        },
        T0,
    );
    request_merge(
        db,
        key,
        MergeAsk {
            slug: "s1",
            repo,
            pr: 1,
            sha: "h1",
            author,
            pinned: None,
            delta_from: None,
        },
        &Ask {
            subject: "s".to_owned(),
            body: "b".to_owned(),
        },
        T0,
    )
    .unwrap();
}

/// The session host's panes: one home per session, named after it, its agent child in a status; a child not running
/// reads as a home between agents.
#[derive(Debug, Default)]
struct Panes(Mutex<BTreeMap<String, SessionPane>>);

impl Panes {
    fn child(&self, name: &str, status: &str) {
        self.0.lock().unwrap().insert(
            name.to_owned(),
            SessionPane {
                pane_id: name.to_owned(),
                session: Some(PROGRAM.to_owned()),
                env_session: None,
                status: Some(status.to_owned()),
                home_id: Some(name.to_owned()),
                cwd: None,
                node: None,
                failed: None,
            },
        );
    }

    fn set_status(&self, name: &str, status: &str) {
        let mut panes = self.0.lock().unwrap();
        let p = panes.get_mut(name).unwrap();
        p.session = Some(PROGRAM.to_owned());
        p.status = Some(status.to_owned());
    }

    fn stop(&self, name: &str) {
        let mut panes = self.0.lock().unwrap();
        let p = panes.get_mut(name).unwrap();
        p.session = None;
        p.status = None;
    }

    fn get(&self, pane: &str) -> Option<SessionPane> {
        self.0.lock().unwrap().get(pane).cloned()
    }
}

fn iso_ms(ts: f64) -> String {
    overlord_core::state::iso_millis(ts).unwrap()
}

/// Session files in a temp dir.
struct Sessions {
    world: World,
    files: Mutex<usize>,
}

impl Sessions {
    fn new() -> Sessions {
        Sessions {
            world: World::new(),
            files: Mutex::new(0),
        }
    }

    fn write(&self, body: &str) -> PathBuf {
        let mut n = self.files.lock().unwrap();
        *n += 1;
        let path = self.world.root().join(format!("s{n}.jsonl"));
        std::fs::write(&path, body).unwrap();
        path
    }

    fn absent(&self) -> PathBuf {
        self.world.root().join("absent.jsonl")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// reviewer pool

const POOL_KEY: &str = "/test/workspace";

/// A tick's ops: a spawn writes the row the real one would, `R<slot>x<n>` in pane `pr<slot>`.
struct PoolFake<'a> {
    db: &'a Mutex<Db>,
    gone: Mutex<HashSet<String>>,
    /// The session host answers every status read with an error.
    host_down: Mutex<bool>,
    spawned: Mutex<Vec<String>>,
    retired: Mutex<Vec<String>>,
    fail_spawn: Mutex<bool>,
    now: Mutex<f64>,
}

impl<'a> PoolFake<'a> {
    fn new(db: &'a Mutex<Db>) -> PoolFake<'a> {
        PoolFake {
            db,
            gone: Mutex::default(),
            host_down: Mutex::new(false),
            spawned: Mutex::default(),
            retired: Mutex::default(),
            fail_spawn: Mutex::new(false),
            now: Mutex::new(T0),
        }
    }

    async fn tick(&self, memory: &mut PoolMemory, now: f64) -> Vec<String> {
        *self.now.lock().unwrap() = now;
        keep_pool(self.db, POOL_KEY, now, self, memory)
            .await
            .unwrap()
    }

    fn slots(&self) -> Vec<String> {
        let db = self.db.lock().unwrap();
        let mut stmt = db
            .conn()
            .prepare("SELECT instance FROM sessions WHERE profile='reviewer' AND workspace=? ORDER BY CAST(instance AS INTEGER)")
            .unwrap();
        stmt.query_map([POOL_KEY], |r| r.get(0))
            .unwrap()
            .collect::<Result<Vec<String>, _>>()
            .unwrap()
    }

    fn spawned(&self) -> Vec<String> {
        self.spawned.lock().unwrap().clone()
    }

    fn retired(&self) -> Vec<String> {
        self.retired.lock().unwrap().clone()
    }
}

impl PoolOps for PoolFake<'_> {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        let gone = self.gone.lock().unwrap().contains(pane);
        let down = *self.host_down.lock().unwrap();
        Box::pin(async move {
            if down {
                return Err(Error::Unavailable(
                    "the session host did not answer status within 60000 ms".to_owned(),
                ));
            }
            Ok((!gone).then(|| SessionPane {
                pane_id: pane.to_owned(),
                session: None,
                env_session: None,
                status: None,
                home_id: None,
                cwd: None,
                node: None,
                failed: None,
            }))
        })
    }

    fn spawn<'a>(&'a self, key: &'a str, slot: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move {
            if *self.fail_spawn.lock().unwrap() {
                return Err(Error::refused("session host down"));
            }
            let mut spawned = self.spawned.lock().unwrap();
            let name = format!("R{slot}x{}", spawned.len());
            spawned.push(slot.to_owned());
            let db = self.db.lock().unwrap();
            db.conn()
                .execute(
                    "DELETE FROM sessions WHERE profile='reviewer' AND workspace=? AND instance=?",
                    [key, slot],
                )
                .unwrap();
            add_reviewer(&db, key, &name, *self.now.lock().unwrap(), slot);
            Ok(name)
        })
    }

    fn retire<'a>(&'a self, key: &'a str, reviewer: &'a Session) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.retired.lock().unwrap().push(reviewer.name.clone());
            sql(
                self.db,
                "DELETE FROM sessions WHERE profile='reviewer' AND workspace=? AND instance=?",
                rusqlite::params![key, reviewer.instance],
            );
            Ok(())
        })
    }
}

fn pool_db() -> Mutex<Db> {
    let db = workspace(POOL_KEY);
    add_worker(
        &db,
        POOL_KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    Mutex::new(db)
}

#[tokio::test]
async fn spawns_the_pool_to_its_size_and_retires_idle_extras_a_busy_one_once_its_review_closes() {
    let db = pool_db();
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    fake.tick(&mut memory, T0).await;
    assert_eq!(fake.slots(), ["1", "2", "3"]);
    assert_eq!(fake.spawned(), ["1", "2", "3"]);
    // Slot 3 is reviewing #1.
    {
        let db = db.lock().unwrap();
        ticket(&db, POOL_KEY, "s1", Some("Ann"), "s1");
        db.conn()
            .execute(
                "UPDATE sessions SET idle_ts=? WHERE profile='reviewer' AND workspace=? AND instance='3'",
                rusqlite::params![T0 - 100.0, POOL_KEY],
            )
            .unwrap();
        merge_request(&db, POOL_KEY, REPO, Some("Ann"));
        let assigned: Vec<String> = assign(&db, POOL_KEY, T0 + 1.0)
            .unwrap()
            .into_iter()
            .map(|a| a.reviewer)
            .collect();
        assert_eq!(assigned, ["R3x2"]);
        store_value(&db, POOL_KEY, POOL_SIZE, "1", T0 + 2.0).unwrap();
    }
    fake.tick(&mut memory, T0 + 10.0).await;
    assert_eq!(fake.retired(), ["R2x1"]);
    assert_eq!(fake.slots(), ["1", "3"]);
    // Its review closed (the row left the queue): slot 3 retires on the next tick.
    sql(
        &db,
        "UPDATE review_requests SET state='closed' WHERE workspace=?",
        [POOL_KEY],
    );
    fake.tick(&mut memory, T0 + 20.0).await;
    assert_eq!(fake.retired(), ["R2x1", "R3x2"]);
    assert_eq!(fake.slots(), ["1"]);
}

#[tokio::test]
async fn a_pane_gone_on_two_ticks_has_its_review_taken_back_and_its_slot_respawned() {
    let db = pool_db();
    {
        let db = db.lock().unwrap();
        store_value(&db, POOL_KEY, POOL_SIZE, "1", T0).unwrap();
        add_reviewer(&db, POOL_KEY, "Old", T0 - 10.0, "1");
        ticket(&db, POOL_KEY, "s1", Some("Ann"), "s1");
        merge_request(&db, POOL_KEY, REPO, Some("Ann"));
        assign(&db, POOL_KEY, T0 + 1.0).unwrap();
    }
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    fake.gone.lock().unwrap().insert("pr1".to_owned());
    // One tick: maybe a session host hiccup, nothing moves.
    none(&fake.tick(&mut memory, T0 + 10.0).await);
    assert_eq!(
        open_requests(&db.lock().unwrap(), POOL_KEY).unwrap()[0]
            .reviewer
            .as_deref(),
        Some("Old")
    );
    // Gone again: dead.
    let out = fake.tick(&mut memory, T0 + 20.0).await;
    assert_eq!(
        out,
        [
            format!("1 Old: pane gone, {STORED}#1 h1 back in the queue"),
            "1: spawned R1x0".to_owned()
        ]
    );
    let r = &open_requests(&db.lock().unwrap(), POOL_KEY).unwrap()[0];
    assert_eq!((r.state, r.reviewer.clone()), (RequestState::Waiting, None));
}

#[tokio::test]
async fn a_session_host_error_on_every_tick_never_reads_as_a_gone_pane() {
    let db = pool_db();
    {
        let db = db.lock().unwrap();
        store_value(&db, POOL_KEY, POOL_SIZE, "1", T0).unwrap();
        add_reviewer(&db, POOL_KEY, "Old", T0 - 10.0, "1");
        ticket(&db, POOL_KEY, "s1", Some("Ann"), "s1");
        merge_request(&db, POOL_KEY, REPO, Some("Ann"));
        assign(&db, POOL_KEY, T0 + 1.0).unwrap();
    }
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    *fake.host_down.lock().unwrap() = true;
    none(&fake.tick(&mut memory, T0 + 10.0).await);
    none(&fake.tick(&mut memory, T0 + 20.0).await);
    none(&fake.spawned());
    assert!(memory.suspect.is_empty(), "{:?}", memory.suspect);
    let r = &open_requests(&db.lock().unwrap(), POOL_KEY).unwrap()[0];
    assert_eq!(r.reviewer.as_deref(), Some("Old"));
}

/// A pool of one slot whose live reviewer `Old` runs `on`, the reviewer role's model set to `ANOTHER`.
fn pool_on_model(on: Option<&str>) -> Mutex<Db> {
    let db = pool_db();
    {
        let db = db.lock().unwrap();
        store_value(&db, POOL_KEY, POOL_SIZE, "1", T0).unwrap();
        crate::role_models::write_role_model(
            &db,
            POOL_KEY,
            crate::profile::Profile::Reviewer,
            &crate::role_models::RoleModel {
                model: Some(ANOTHER.to_owned()),
                effort: None,
            },
            T0,
        )
        .unwrap();
        add_reviewer(&db, POOL_KEY, "Old", T0 - 10.0, "1");
        db.conn()
            .execute(
                "UPDATE sessions SET model=? WHERE workspace=? AND name='Old'",
                rusqlite::params![on, POOL_KEY],
            )
            .unwrap();
    }
    db
}

const ANOTHER: &str = "anthropic/claude-sonnet-5-5";

#[tokio::test]
async fn a_live_reviewer_on_another_model_than_its_role_s_keeps_its_own() {
    let db = pool_on_model(Some("anthropic/claude-opus-5-5"));
    let fake = PoolFake::new(&db);
    none(&fake.tick(&mut PoolMemory::default(), T0 + 10.0).await);
    none(&fake.spawned());
}

#[tokio::test]
async fn a_reviewer_with_no_pane_is_suspect_on_the_first_tick_and_respawned_on_the_second() {
    let db = pool_on_model(None);
    sql(
        &db,
        "UPDATE sessions SET pane=NULL WHERE workspace=? AND name='Old'",
        [POOL_KEY],
    );
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    none(&fake.tick(&mut memory, T0 + 10.0).await);
    assert_eq!(memory.suspect.len(), 1, "{:?}", memory.suspect);
    none(&fake.spawned());
    let out = fake.tick(&mut memory, T0 + 20.0).await;
    assert_eq!(
        out,
        ["1 Old: pane gone".to_owned(), "1: spawned R1x0".to_owned()]
    );
    assert!(memory.suspect.is_empty());
}

#[tokio::test]
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds"
)]
async fn a_failed_spawn_waits_out_its_backoff_before_the_next_try() {
    let db = pool_db();
    store_value(&db.lock().unwrap(), POOL_KEY, POOL_SIZE, "1", T0).unwrap();
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    *fake.fail_spawn.lock().unwrap() = true;
    fake.tick(&mut memory, T0).await;
    *fake.fail_spawn.lock().unwrap() = false;
    fake.tick(&mut memory, T0 + 60.0).await;
    none(&fake.spawned());
    fake.tick(&mut memory, T0 + SPAWN_BACKOFF_SECONDS as f64)
        .await;
    assert_eq!(fake.spawned(), ["1"]);
}

#[tokio::test]
async fn a_failed_spawn_is_retried_after_a_minute_while_a_request_has_waited_the_queue_minutes() {
    let db = pool_db();
    store_value(&db.lock().unwrap(), POOL_KEY, POOL_SIZE, "1", T0).unwrap();
    ticket(&db.lock().unwrap(), POOL_KEY, "s1", Some("Ann"), "s1");
    merge_request(&db.lock().unwrap(), POOL_KEY, REPO, Some("Ann"));
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    *fake.fail_spawn.lock().unwrap() = true;
    let starved = T0 + 400.0;
    fake.tick(&mut memory, starved).await;
    *fake.fail_spawn.lock().unwrap() = false;
    fake.tick(&mut memory, starved + 30.0).await;
    none(&fake.spawned());
    fake.tick(&mut memory, starved + 60.0).await;
    assert_eq!(fake.spawned(), ["1"]);
}

#[test]
fn shows_how_many_minutes_each_waiting_request_has_waited() {
    let db = pool_db().into_inner().unwrap();
    ticket(&db, POOL_KEY, "s1", Some("Ann"), "s1");
    merge_request(&db, POOL_KEY, REPO, Some("Ann"));
    let view = serde_json::to_value(pool_view(&db, POOL_KEY, T0 + 400.0).unwrap()).unwrap();
    assert_eq!(view["waiting"][0]["waited_minutes"], 6);
}

#[tokio::test]
async fn a_stopped_workspace_spawns_nothing() {
    let db = pool_db();
    sql(
        &db,
        "UPDATE workspaces SET stopped_ts=? WHERE key=?",
        rusqlite::params![T0, POOL_KEY],
    );
    let fake = PoolFake::new(&db);
    let mut memory = PoolMemory::default();
    none(&fake.tick(&mut memory, T0).await);
    none(&fake.slots());
}

#[test]
fn shows_a_slot_that_never_went_idle_through_the_pool_as_idle_since_unknown_not_1970() {
    let db = workspace(POOL_KEY);
    add_reviewer(&db, POOL_KEY, "Rex", 0.0, "1");
    add_reviewer(&db, POOL_KEY, "Ray", T0, "2");
    let view = pool_view(&db, POOL_KEY, T0 + 100.0).unwrap();
    let seen: Vec<(String, Option<String>)> = view
        .reviewers
        .into_iter()
        .map(|r| (r.session, r.idle_since))
        .collect();
    assert_eq!(
        seen,
        [("Rex".to_owned(), None), ("Ray".to_owned(), iso(Some(T0)))]
    );
}

#[test]
fn shows_a_reviewing_slot_and_the_waiting_requests_oldest_first() {
    let db = pool_db().into_inner().unwrap();
    add_reviewer(&db, POOL_KEY, "Rex", T0 - 5.0, "1");
    ticket(&db, POOL_KEY, "s1", Some("Ann"), "s1");
    merge_request(&db, POOL_KEY, REPO, Some("Ann"));
    assign(&db, POOL_KEY, T0 + 1.0).unwrap();
    let view = serde_json::to_value(pool_view(&db, POOL_KEY, T0 + 100.0).unwrap()).unwrap();
    assert_eq!(view["reviewers"][0]["state"], "reviewing");
    assert_eq!(view["reviewers"][0]["reviewing"], format!("{STORED}#1 h1"));
    assert_eq!(view["reviewers"][0]["idle_since"], Value::Null);
    assert_eq!(view["waiting"], json!([]));
    // Assigned at `T0 + 1`, it has held the review a minute when the pool is read at `T0 + 61`.
    assert_eq!(
        serde_json::to_value(pool_view(&db, POOL_KEY, T0 + 61.0).unwrap()).unwrap()["reviewers"][0]
            ["held_minutes"],
        json!(1)
    );
}

#[test]
fn shows_each_waiting_request_oldest_first_with_its_kind_pin_age_and_what_it_asks() {
    let db = pool_db().into_inner().unwrap();
    add_reviewer(&db, POOL_KEY, "Rex", T0 - 5.0, "1");
    ticket(&db, POOL_KEY, "s1", Some("Ann"), "s1");
    merge_request(&db, POOL_KEY, REPO, Some("Ann"));
    assign(&db, POOL_KEY, T0 + 1.0).unwrap();
    for (n, slug, pinned, at) in [
        (2_i64, "s2", None, T0 + 20.0),
        (3, "s3", Some("Zed"), T0 + 30.0),
    ] {
        ticket(&db, POOL_KEY, slug, Some("Ann"), slug);
        ready_slot(
            &db,
            POOL_KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: n,
                slug,
                session: "Ann",
                head: "h2",
            },
            at,
        );
        request_merge(
            &db,
            POOL_KEY,
            MergeAsk {
                slug,
                repo: REPO,
                pr: n,
                sha: "h2",
                author: Some("Ann"),
                pinned,
                delta_from: None,
            },
            &Ask {
                subject: "s".to_owned(),
                body: "b".to_owned(),
            },
            at,
        )
        .unwrap();
    }
    let view = serde_json::to_value(pool_view(&db, POOL_KEY, T0 + 100.0).unwrap()).unwrap();
    let waiting = view["waiting"].as_array().unwrap();
    let seen: Vec<(&Value, &Value, &Value, &Value)> = waiting
        .iter()
        .map(|w| (&w["kind"], &w["pinned"], &w["since"], &w["what"]))
        .collect();
    assert_eq!(
        seen,
        [
            (
                &json!("merge"),
                &Value::Null,
                &json!(iso(Some(T0 + 20.0))),
                &json!(format!("{STORED}#2 h2"))
            ),
            (
                &json!("merge"),
                &json!("Zed"),
                &json!(iso(Some(T0 + 30.0))),
                &json!(format!("{STORED}#3 h2"))
            ),
        ]
    );
}

// ---------------------------------------------------------------------------------------------------------------
// hung

const HUNG_KEY: &str = "/test/hung";

fn entry(ts: f64, message: &Value) -> String {
    format!(
        "{}\n",
        json!({ "message": message, "timestamp": iso_ms(ts), "type": "message" })
    )
}

fn call(ts: f64, id: &str, tool: &str, timeout: Option<f64>) -> String {
    let args = match timeout {
        None => json!({ "command": "x" }),
        Some(t) => json!({ "command": "x", "timeout": t }),
    };
    entry(
        ts,
        &json!({
            "content": [{ "arguments": args, "id": id, "name": tool, "type": "toolCall" }],
            "role": "assistant",
        }),
    )
}

fn result(ts: f64, id: &str) -> String {
    entry(
        ts,
        &json!({ "content": [], "role": "toolResult", "toolCallId": id, "toolName": "bash" }),
    )
}

fn said(ts: f64) -> String {
    entry(
        ts,
        &json!({ "content": [{ "text": "ok", "type": "text" }], "role": "assistant" }),
    )
}

fn hung_of(files: &Sessions, body: &str) -> Option<crate::swarm::hung::Hung> {
    session_state(&files.write(body), T0, HungClocks::defaults()).hung
}

#[test]
fn a_bash_call_is_hung_past_its_own_timeout_plus_grace_with_no_result() {
    let f = Sessions::new();
    let hung = hung_of(&f, &call(T0 - 700.0, "a", "bash", Some(300.0))).unwrap();
    assert_eq!(
        (hung.kind, hung.since, hung.timeout),
        (HungKind::ToolCall, T0 - 700.0, Some(300.0))
    );
    assert!(hung_of(&f, &call(T0 - 400.0, "a", "bash", Some(300.0))).is_none());
}

#[test]
fn a_call_naming_no_timeout_is_bounded_by_its_tools_default_and_never_a_tool_that_has_none() {
    let f = Sessions::new();
    assert!(hung_of(&f, &call(T0 - 3000.0, "a", "bash", None)).is_none());
    assert_eq!(
        hung_of(&f, &call(T0 - 3901.0, "a", "bash", None))
            .unwrap()
            .timeout,
        Some(3600.0)
    );
    assert!(hung_of(&f, &call(T0 - 3600.0, "a", "task", None)).is_none());
    // Timeout 0 is no deadline, never a 0 s bound.
    assert!(hung_of(&f, &call(T0 - 4000.0, "a", "bash", Some(0.0))).is_none());
}

#[test]
fn no_clock_starts_behind_an_unbounded_call_of_the_same_message() {
    let f = Sessions::new();
    let both = entry(
        T0 - 900.0,
        &json!({
            "content": [
                { "arguments": {}, "id": "w", "name": "wait", "type": "toolCall" },
                { "arguments": { "command": "bun test", "timeout": 300 }, "id": "b", "name": "bash", "type": "toolCall" },
            ],
            "role": "assistant",
        }),
    );
    assert!(hung_of(&f, &both).is_none());
    // A long call within its timeout is not stalled, however long the session has been silent.
    assert!(hung_of(&f, &call(T0 - 3000.0, "a", "bash", Some(3600.0))).is_none());
}

#[test]
fn not_hung_once_the_result_landed_nor_on_an_older_turns_open_call_and_reminders_are_stepped_over()
{
    let f = Sessions::new();
    let answered = call(T0 - 700.0, "a", "bash", Some(300.0)) + &result(T0 - 10.0, "a");
    assert!(hung_of(&f, &answered).is_none());
    let older = call(T0 - 900.0, "a", "bash", Some(60.0)) + &said(T0 - 10.0);
    assert!(hung_of(&f, &older).is_none());
    let reminder = format!(
        "{}\n",
        json!({ "customType": "date-cwd-reminder", "timestamp": iso_ms(T0 - 5.0), "type": "custom" })
    );
    let stuck = call(T0 - 700.0, "a", "bash", Some(300.0)) + &reminder;
    assert_eq!(hung_of(&f, &stuck).unwrap().kind, HungKind::ToolCall);
}

#[test]
fn a_session_silent_for_twenty_minutes_with_no_call_in_flight_is_stalled() {
    let f = Sessions::new();
    let hung = hung_of(&f, &said(T0 - STALL_SECONDS - 1.0)).unwrap();
    assert_eq!(
        (hung.kind, hung.since, hung.timeout),
        (HungKind::Stalled, T0 - STALL_SECONDS - 1.0, None)
    );
    assert!(hung_of(&f, &said(T0 - 10.0)).is_none());
    assert!(
        session_state(&f.absent(), T0, HungClocks::defaults())
            .hung
            .is_none()
    );
}

/// The hung pass's world: a db behind its lock, panes, and the relaunches. A hung session's notice to the main session
/// is a quiet kind: the pass has nothing to send it through, and its outcome's `told` is the episode marked told.
struct HungFx {
    db: Mutex<Db>,
    panes: Panes,
    files: Sessions,
    episodes: HungEpisodes,
    relaunched: Mutex<Vec<String>>,
    fail_relaunch: Mutex<bool>,
    path: Mutex<Option<PathBuf>>,
}

impl PaneReader for HungFx {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        let found = self.panes.get(pane);
        Box::pin(async move { Ok(found) })
    }

    fn recorded(&self, db: &Db, key: &str, name: &str) -> Option<String> {
        if let Some(p) = self.path.lock().unwrap().clone() {
            return Some(p.to_string_lossy().into_owned());
        }
        crate::store::sessions::session_file_of(db, key, name).unwrap()
    }
}

impl HungOps for HungFx {
    fn restart<'a>(&'a self, _key: &'a str, name: &'a str) -> BoxFuture<'a, ()> {
        let fail = *self.fail_relaunch.lock().unwrap();
        Box::pin(async move {
            if fail {
                return Err(Error::refused("the agent did not exit"));
            }
            self.relaunched.lock().unwrap().push(name.to_owned());
            Ok(())
        })
    }
}

impl HungFx {
    fn new() -> HungFx {
        HungFx {
            db: Mutex::new(workspace(HUNG_KEY)),
            panes: Panes::default(),
            files: Sessions::new(),
            episodes: HungEpisodes::new(),
            relaunched: Mutex::default(),
            fail_relaunch: Mutex::new(false),
            path: Mutex::new(None),
        }
    }

    fn session(&self, name: &str, status: &str) {
        self.panes.child(name, status);
        add_worker(
            &self.db.lock().unwrap(),
            HUNG_KEY,
            NewSession {
                name,
                pane: Some(name),
                home: Some(name),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }

    fn reviewer(&self, name: &str) {
        self.panes.child(name, "working");
        sql(
            &self.db,
            "INSERT INTO sessions (profile, workspace, instance, name, pane, home, created_ts, idle_ts) VALUES ('reviewer', ?, '1', ?, ?, ?, ?, ?)",
            rusqlite::params![HUNG_KEY, name, name, name, T0, T0],
        );
    }

    fn session_file(&self, body: &str) -> PathBuf {
        self.files.write(body)
    }

    async fn pass(&mut self, path: &Path, now: f64) -> HungOutcome {
        *self.path.lock().unwrap() = Some(path.to_path_buf());
        let mut episodes = std::mem::take(&mut self.episodes);
        let out = hung_idle(&self.db, HUNG_KEY, now, &*self, &mut episodes)
            .await
            .unwrap();
        self.episodes = episodes;
        out
    }

    fn relaunched(&self) -> Vec<String> {
        self.relaunched.lock().unwrap().clone()
    }
}

fn outcome(restarted: &[&str], told: &[&str]) -> HungOutcome {
    HungOutcome {
        restarted: restarted.iter().map(|s| (*s).to_owned()).collect(),
        told: told.iter().map(|s| (*s).to_owned()).collect(),
    }
}

#[tokio::test]
async fn relaunches_once_waits_out_the_relaunch_then_marks_the_episode_told_once() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&stuck, T0).await, outcome(&["BeeOne"], &[]));
    assert_eq!(fx.relaunched(), ["BeeOne"]);
    // The next tick still reads the call the old agent left open: the relaunch gets its window.
    assert_eq!(fx.pass(&stuck, T0 + 60.0).await, outcome(&[], &[]));
    assert_eq!(
        fx.pass(&stuck, T0 + STALL_SECONDS).await,
        outcome(&[], &["BeeOne"])
    );
    assert_eq!(
        fx.pass(&stuck, T0 + STALL_SECONDS + 60.0).await,
        outcome(&[], &[])
    );
    assert_eq!(fx.relaunched().len(), 1);
}

/// The names of the open cards on `slug` (`<kind>/<name>`).
fn open_cards(fx: &HungFx, slug: &str) -> Vec<String> {
    crate::store::blockers::open_of(&fx.db.lock().unwrap(), HUNG_KEY, slug)
        .unwrap()
        .into_iter()
        .map(|c| format!("{}/{}", c.kind.as_str(), c.name))
        .collect()
}

#[tokio::test]
async fn a_relaunch_opens_a_hung_card_on_the_head_ticket_that_clears_when_the_session_recovers() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    ticket(&fx.db.lock().unwrap(), HUNG_KEY, "s1", Some("BeeOne"), "s1");
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&stuck, T0).await.restarted, ["BeeOne"]);
    assert_eq!(open_cards(&fx, "s1"), ["broken-agent/hung"]);
    // Still inside the relaunch's window: the card stays.
    fx.pass(&stuck, T0 + 60.0).await;
    assert_eq!(open_cards(&fx, "s1"), ["broken-agent/hung"]);
    let healthy = fx.session_file(&said(T0 + STALL_SECONDS + 30.0));
    fx.pass(&healthy, T0 + STALL_SECONDS + 60.0).await;
    none(&open_cards(&fx, "s1"));
}

#[tokio::test]
async fn a_silent_session_waiting_on_its_own_jobs_is_not_stalled_but_a_stuck_call_still_hangs() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    ticket(&fx.db.lock().unwrap(), HUNG_KEY, "s1", Some("BeeOne"), "s1");
    crate::store::blockers::raise(
        &fx.db.lock().unwrap(),
        HUNG_KEY,
        &crate::store::blockers::NewBlocker {
            slug: "s1",
            kind: crate::store::blockers::BlockerKind::Wait,
            name: "local-jobs-done",
            target: Some("4242"),
            prose: "Waits for its 1 sub-agent to settle",
            detail: None,
            owner: None,
            raised_by: "BeeOne",
            next_ts: None,
            every_s: None,
        },
        T0,
    )
    .unwrap();
    let silent = fx.session_file(&said(T0 - STALL_SECONDS - 60.0));
    assert_eq!(fx.pass(&silent, T0).await, outcome(&[], &[]));
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&stuck, T0).await.restarted, ["BeeOne"]);
}

#[tokio::test]
async fn tells_the_main_when_the_relaunched_agent_hangs_on_a_turn_of_its_own() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    let first = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&first, T0).await.restarted, ["BeeOne"]);
    // The new agent re-issues the call at T0 + 10; it hangs past its 300 s bound plus grace.
    let again = fx.session_file(&call(T0 + 10.0, "b", "bash", Some(300.0)));
    let mut told = Vec::new();
    let mut t = T0 + 60.0;
    while t <= T0 + 720.0 {
        let out = fx.pass(&again, t).await;
        none(&out.restarted);
        told.extend(out.told);
        t += 60.0;
    }
    assert_eq!(told, ["BeeOne"]);
    assert_eq!(fx.relaunched(), ["BeeOne"]);
}

#[tokio::test]
async fn the_episode_ends_once_the_session_is_healthy_after_the_relaunch_so_a_later_hang_relaunches_again()
 {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    let first = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&first, T0).await.restarted, ["BeeOne"]);
    // Moving but still inside the window: the episode stays.
    let moving = fx.session_file(&said(T0 + 30.0));
    assert_eq!(fx.pass(&moving, T0 + 60.0).await, outcome(&[], &[]));
    assert_eq!(fx.episodes.len(), 1);
    // Healthy and moving a full window after the relaunch: recovered.
    let healthy = fx.session_file(&said(T0 + STALL_SECONDS + 30.0));
    fx.pass(&healthy, T0 + STALL_SECONDS + 60.0).await;
    assert!(fx.episodes.is_empty());
    let later = fx.session_file(&call(T0 + 2000.0, "c", "bash", Some(60.0)));
    assert_eq!(fx.pass(&later, T0 + 2400.0).await.restarted, ["BeeOne"]);
}

#[tokio::test]
async fn the_episode_ends_when_the_relaunched_agent_finishes_its_turn_and_goes_idle() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    fx.pass(&stuck, T0).await;
    fx.panes.set_status("BeeOne", "idle");
    let done = fx.session_file(&said(T0 + 30.0));
    fx.pass(&done, T0 + 60.0).await;
    assert!(fx.episodes.is_empty());
}

#[tokio::test]
async fn the_episode_stays_while_the_home_is_between_agents_so_it_never_relaunches_twice() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    fx.pass(&stuck, T0).await;
    fx.panes.stop("BeeOne");
    fx.pass(&stuck, T0 + 60.0).await;
    fx.panes.set_status("BeeOne", "working");
    assert_eq!(fx.pass(&stuck, T0 + 120.0).await, outcome(&[], &[]));
    assert_eq!(fx.relaunched().len(), 1);
}

#[tokio::test]
async fn marks_the_episode_told_once_when_the_relaunch_itself_fails() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    *fx.fail_relaunch.lock().unwrap() = true;
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&stuck, T0).await, outcome(&[], &["BeeOne"]));
    assert_eq!(fx.pass(&stuck, T0 + 60.0).await, outcome(&[], &[]));
}

#[tokio::test]
async fn leaves_an_idle_session_and_a_working_one_with_a_healthy_session_alone() {
    let mut fx = HungFx::new();
    fx.session("BeeTwo", "idle");
    fx.session("BeeThree", "working");
    let healthy = fx.session_file(&said(T0 - 10.0));
    assert_eq!(fx.pass(&healthy, T0).await, outcome(&[], &[]));
    none(&fx.relaunched());
}

#[tokio::test]
async fn a_hung_pool_reviewer_is_relaunched_like_a_session() {
    let mut fx = HungFx::new();
    fx.reviewer("Rex");
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&stuck, T0).await, outcome(&["Rex"], &[]));
}

#[tokio::test]
async fn a_hung_reviewer_overlordd_cannot_bring_back_has_its_review_taken_back() {
    let mut fx = HungFx::new();
    fx.reviewer("Rex");
    {
        let db = fx.db.lock().unwrap();
        ticket(&db, HUNG_KEY, "s1", None, "s1");
        merge_request(&db, HUNG_KEY, "o/r", None);
        assign(&db, HUNG_KEY, T0).unwrap();
    }
    // Its recorded session (`reviewers.session`) is stuck on a call past its timeout.
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    sql(
        &fx.db,
        "UPDATE sessions SET session_file=? WHERE profile='reviewer' AND workspace=? AND name='Rex'",
        rusqlite::params![stuck.to_string_lossy(), HUNG_KEY],
    );
    *fx.fail_relaunch.lock().unwrap() = true;
    let now = || T0 + 10.0;
    let mut episodes = std::mem::take(&mut fx.episodes);
    let out = hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    assert_eq!(out.told, [format!("{HUNG_KEY}:Rex")]);
    let r = &open_requests(&fx.db.lock().unwrap(), HUNG_KEY).unwrap()[0];
    assert_eq!(
        (r.state, r.reviewer.clone(), r.note.as_str()),
        (RequestState::Waiting, None, "Rex is hung")
    );
}

#[tokio::test]
async fn a_review_that_could_not_be_taken_back_is_taken_back_on_the_next_pass() {
    let mut fx = HungFx::new();
    fx.reviewer("Rex");
    {
        let db = fx.db.lock().unwrap();
        ticket(&db, HUNG_KEY, "s1", None, "s1");
        merge_request(&db, HUNG_KEY, "o/r", None);
        assign(&db, HUNG_KEY, T0).unwrap();
    }
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    sql(
        &fx.db,
        "UPDATE sessions SET session_file=? WHERE profile='reviewer' AND workspace=? AND name='Rex'",
        rusqlite::params![stuck.to_string_lossy(), HUNG_KEY],
    );
    sql(
        &fx.db,
        "CREATE TRIGGER locked BEFORE UPDATE ON review_requests BEGIN SELECT RAISE(ABORT, 'database is locked'); END",
        rusqlite::params![],
    );
    *fx.fail_relaunch.lock().unwrap() = true;
    let now = || T0 + 10.0;
    let mut episodes = std::mem::take(&mut fx.episodes);
    let out = hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    assert_eq!(out.told, [format!("{HUNG_KEY}:Rex")]);
    let held = open_requests(&fx.db.lock().unwrap(), HUNG_KEY).unwrap();
    assert_eq!(held[0].reviewer.as_deref(), Some("Rex"));

    sql(&fx.db, "DROP TRIGGER locked", rusqlite::params![]);
    let out = hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    assert_eq!(out.told, Vec::<String>::new());
    let r = &open_requests(&fx.db.lock().unwrap(), HUNG_KEY).unwrap()[0];
    assert_eq!(
        (r.state, r.reviewer.clone(), r.note.as_str()),
        (RequestState::Waiting, None, "Rex is hung")
    );
}

#[tokio::test]
async fn the_episode_of_a_retired_session_is_forgotten() {
    let mut fx = HungFx::new();
    fx.session("BeeOne", "working");
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    assert_eq!(fx.pass(&stuck, T0).await.restarted, ["BeeOne"]);
    assert_eq!(fx.episodes.len(), 1);
    sql(
        &fx.db,
        "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name='BeeOne'",
        rusqlite::params![T0 + 30.0, HUNG_KEY],
    );
    assert_eq!(fx.pass(&stuck, T0 + 60.0).await, outcome(&[], &[]));
    assert!(fx.episodes.is_empty());
}

#[tokio::test]
async fn a_retired_reviewer_s_told_episode_stays_until_its_review_is_taken_back() {
    let mut fx = HungFx::new();
    fx.reviewer("Rex");
    {
        let db = fx.db.lock().unwrap();
        ticket(&db, HUNG_KEY, "s1", None, "s1");
        merge_request(&db, HUNG_KEY, "o/r", None);
        assign(&db, HUNG_KEY, T0).unwrap();
    }
    let stuck = fx.session_file(&call(T0 - 700.0, "a", "bash", Some(300.0)));
    sql(
        &fx.db,
        "UPDATE sessions SET session_file=? WHERE profile='reviewer' AND workspace=? AND name='Rex'",
        rusqlite::params![stuck.to_string_lossy(), HUNG_KEY],
    );
    sql(
        &fx.db,
        "CREATE TRIGGER locked BEFORE UPDATE ON review_requests BEGIN SELECT RAISE(ABORT, 'database is locked'); END",
        rusqlite::params![],
    );
    *fx.fail_relaunch.lock().unwrap() = true;
    let now = || T0 + 10.0;
    let mut episodes = std::mem::take(&mut fx.episodes);
    hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    sql(
        &fx.db,
        "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name='Rex'",
        rusqlite::params![T0 + 5.0, HUNG_KEY],
    );
    hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    assert!(
        episodes.contains_key(&format!("{HUNG_KEY}:Rex")),
        "it still holds its review"
    );

    sql(&fx.db, "DROP TRIGGER locked", rusqlite::params![]);
    hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    let r = &open_requests(&fx.db.lock().unwrap(), HUNG_KEY).unwrap()[0];
    assert_eq!(r.state, RequestState::Waiting);
    hung_all(&fx.db, &now, &fx, &mut episodes).await.unwrap();
    assert!(episodes.is_empty());
}

// ---------------------------------------------------------------------------------------------------------------
// provider fallback

const FB_KEY: &str = "/test/fallback";
const DEEPSEEK: &str = "openrouter/deepseek/deepseek-v4-pro-0813";
const REFUSAL: &str = "Refusal (reasoning_extraction): This request was blocked as it seems to violate Anthropic's Terms of Service.";
const LOOP: &str = "Thinking loop detected: the model repeated near-identical content (4 near-identical segments within the last 16). Treating as a stream stall and retrying.";

fn line(kind: &str, ts: f64, extra: &Value) -> String {
    let mut e = json!({ "id": format!("e{ts}"), "timestamp": iso_ms(ts), "type": kind });
    for (k, v) in extra.as_object().unwrap() {
        e[k] = v.clone();
    }
    format!("{e}\n")
}

fn refused_with(ts: f64, error: &str, provider: &str, model: &str) -> String {
    line(
        "message",
        ts,
        &json!({ "message": {
            "content": [], "errorMessage": error, "model": model, "provider": provider,
            "role": "assistant", "stopReason": "error",
        } }),
    )
}

fn refused(ts: f64) -> String {
    refused_with(ts, REFUSAL, "anthropic", "claude-opus-5-5")
}

fn fb_said(ts: f64) -> String {
    line(
        "message",
        ts,
        &json!({ "message": { "content": [{ "text": "ok", "type": "text" }], "role": "assistant", "stopReason": "stop" } }),
    )
}

#[test]
fn refusal_at_names_each_trigger_with_its_model_and_the_errors_first_line() {
    let f = Sessions::new();
    let cases: [(&str, RefusalKind); 13] = [
        (REFUSAL, RefusalKind::Refusal),
        (
            "Provider finish_reason: content_filter",
            RefusalKind::ContentFilter,
        ),
        ("No API key for provider: anthropic", RefusalKind::NoApiKey),
        (LOOP, RefusalKind::StreamStall),
        (
            r#"502 Provider returned error {"error":{"message":"Your resource has been temporarily blocked because we detected behavior that may violate our content policy."}}"#,
            RefusalKind::ContentFilter,
        ),
        (
            "Couldn't reach openrouter.ai (getaddrinfo ENOTFOUND). Check the URL, your network, or proxy.",
            RefusalKind::Network,
        ),
        (
            "server_error: Your resource has been temporarily blocked because we detected behavior that may violate our content policy.",
            RefusalKind::ContentFilter,
        ),
        ("502 Provider returned error", RefusalKind::Server),
        ("503 Service Unavailable", RefusalKind::Server),
        (
            r#"529 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            RefusalKind::Overloaded,
        ),
        (
            "400 [400]: You have reached your specified API usage limits. You will regain access on 2026-12-01.",
            RefusalKind::Quota,
        ),
        (
            "402 This request would exceed your available credits given your current in-flight requests.",
            RefusalKind::Quota,
        ),
        (
            "403 Key limit exceeded (monthly limit).",
            RefusalKind::Quota,
        ),
    ];
    for (error, kind) in cases {
        let path = f.write(&refused_with(
            T0 - 10.0,
            &format!("{error}\nraw-http-request=/x"),
            "anthropic",
            "claude-opus-5-5",
        ));
        let r = refusal_at(&path, T0).unwrap_or_else(|| panic!("{error}"));
        let message: String = error.chars().take(200).collect();
        assert_eq!(
            (
                r.entry.as_str(),
                r.kind,
                r.message.as_str(),
                r.model.as_str(),
                r.moved,
                r.since
            ),
            (
                format!("e{}", T0 - 10.0).as_str(),
                kind,
                message.as_str(),
                "anthropic/claude-opus-5-5",
                false,
                T0 - 10.0
            ),
            "{error}"
        );
    }
}

#[test]
fn refusal_at_steps_over_records_and_reminders_but_not_a_later_turn_prompt_or_wake() {
    let f = Sessions::new();
    let record = line(
        "custom",
        T0 - 11.0,
        &json!({ "customType": "provider_refusal" }),
    );
    let reminder = line(
        "custom",
        T0 - 5.0,
        &json!({ "customType": "date-cwd-reminder" }),
    );
    let body = record + &refused(T0 - 10.0) + &reminder;
    assert_eq!(
        refusal_at(&f.write(&body), T0).unwrap().kind,
        RefusalKind::Refusal
    );
    let later = refused(T0 - 10.0) + &fb_said(T0 - 5.0);
    assert!(refusal_at(&f.write(&later), T0).is_none());
    let user = line(
        "message",
        T0 - 5.0,
        &json!({ "message": { "content": "go on", "role": "user" } }),
    );
    assert!(refusal_at(&f.write(&(refused(T0 - 10.0) + &user)), T0).is_none());
    let wake = line(
        "custom_message",
        T0 - 5.0,
        &json!({ "customType": "async-result" }),
    );
    assert!(refusal_at(&f.write(&(refused(T0 - 10.0) + &wake)), T0).is_none());
    // A refusal the model was changed after.
    let change = line("model_change", T0 - 5.0, &json!({ "model": DEEPSEEK }));
    assert!(
        refusal_at(&f.write(&(refused(T0 - 10.0) + &change)), T0)
            .unwrap()
            .moved
    );
}

#[test]
fn refusal_at_ignores_other_errors_side_jobs_stale_refusals_and_absent_files() {
    let f = Sessions::new();
    let other = refused_with(
        T0 - 10.0,
        "TypeError: Cannot read properties of undefined",
        "anthropic",
        "claude-opus-5-5",
    );
    assert!(refusal_at(&f.write(&other), T0).is_none());
    let title = line(
        "model_usage",
        T0 - 5.0,
        &json!({ "errorMessage": REFUSAL, "purpose": "title", "stopReason": "error" }),
    );
    assert!(refusal_at(&f.write(&(fb_said(T0 - 10.0) + &title)), T0).is_none());
    assert!(refusal_at(&f.write(&refused(T0 - FRESH_SECONDS - 1.0)), T0).is_none());
    assert!(refusal_at(&f.absent(), T0).is_none());
}

#[test]
fn fallback_model_is_the_default_until_set_the_stored_one_once_set_and_none_when_off() {
    let db = workspace(FB_KEY);
    assert_eq!(
        fallback_model(&db, FB_KEY).unwrap().as_deref(),
        Some(FALLBACK_DEFAULT)
    );
    for (value, want) in [
        (
            "anthropic/claude-sonnet-5-5",
            Some("anthropic/claude-sonnet-5-5"),
        ),
        ("off", None),
        ("", Some(FALLBACK_DEFAULT)),
    ] {
        store_value(&db, FB_KEY, "model.fallback", value, T0).unwrap();
        assert_eq!(fallback_model(&db, FB_KEY).unwrap().as_deref(), want);
    }
}

/// The fallback pass's world. The main session's notice is a quiet kind: never sent, its episode settled as if told
/// (the outcome's `told`); the session's notice is recorded in `told`.
struct FbFx {
    db: Mutex<Db>,
    panes: Panes,
    told: Told,
    files: Sessions,
    episodes: FallbackEpisodes,
    moves: Mutex<Vec<String>>,
    fail_move: Mutex<Option<String>>,
    sessions: Mutex<BTreeMap<String, PathBuf>>,
}

impl PaneReader for FbFx {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        let found = self.panes.get(pane);
        Box::pin(async move { Ok(found) })
    }

    fn recorded(&self, _db: &Db, _key: &str, name: &str) -> Option<String> {
        self.sessions
            .lock()
            .unwrap()
            .get(name)
            .map(|p| p.to_string_lossy().into_owned())
    }
}

impl FallbackOps for FbFx {
    fn resolve<'a>(&'a self, selector: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move {
            if selector == FALLBACK_DEFAULT {
                Ok(DEEPSEEK.to_owned())
            } else {
                Err(Error::refused(format!(
                    "the agent cannot run \"{selector}\""
                )))
            }
        })
    }

    fn move_to<'a>(&'a self, _key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()> {
        let fail = self.fail_move.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(why) = fail {
                return Err(Error::refused(why));
            }
            self.moves.lock().unwrap().push(format!("{name}→{model}"));
            Ok(())
        })
    }
}

impl FbFx {
    fn new() -> FbFx {
        FbFx {
            db: Mutex::new(workspace(FB_KEY)),
            panes: Panes::default(),
            told: Told::default(),
            files: Sessions::new(),
            episodes: FallbackEpisodes::new(),
            moves: Mutex::default(),
            fail_move: Mutex::new(None),
            sessions: Mutex::default(),
        }
    }

    fn home_session(&self, name: &str, body: &str, status: &str) {
        add_worker(
            &self.db.lock().unwrap(),
            FB_KEY,
            NewSession {
                name,
                pane: Some(name),
                home: Some(name),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        self.panes.child(name, status);
        self.set_session(name, body);
    }

    fn set_session(&self, name: &str, body: &str) {
        let path = self.files.write(body);
        self.sessions.lock().unwrap().insert(name.to_owned(), path);
    }

    fn setting(&self, value: &str) {
        store_value(
            &self.db.lock().unwrap(),
            FB_KEY,
            "model.fallback",
            value,
            T0,
        )
        .unwrap();
    }

    async fn pass(&mut self, now: f64) -> FallbackOutcome {
        let mut episodes = std::mem::take(&mut self.episodes);
        let out = fallback_idle(&self.db, FB_KEY, now, &self.told, &*self, &mut episodes)
            .await
            .unwrap();
        self.episodes = episodes;
        out
    }

    fn moves(&self) -> Vec<String> {
        self.moves.lock().unwrap().clone()
    }

    /// The notices told to `name`.
    fn to(&self, name: &str) -> Vec<(String, String)> {
        self.told
            .sent()
            .into_iter()
            .filter(|(to, _)| to == name)
            .collect()
    }
}

fn fb(moved: &[&str], told: &[&str]) -> FallbackOutcome {
    FallbackOutcome {
        moved: moved.iter().map(|s| (*s).to_owned()).collect(),
        told: told.iter().map(|s| (*s).to_owned()).collect(),
    }
}

#[tokio::test]
async fn moves_a_refused_session_once_and_tells_it_to_go_on_with_its_ticket() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params!["anthropic/claude-opus-5.5:med", FB_KEY, "BeeOne"],
    );
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await, fb(&["BeeOne"], &["BeeOne"]));
    assert_eq!(fx.moves(), [format!("BeeOne→{FALLBACK_DEFAULT}")]);
    none(&fx.to("Lead"));
    let wake = &fx.to("BeeOne")[0];
    assert_eq!(head(wake), "[fix-it] Fix it");
    assert!(wake.1.contains("\nfrom overlord\n"));
    assert!(body(wake).contains("not a new ticket"));
    // The same refusal, still the session's tail on the next tick: nothing more.
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!((fx.moves().len(), fx.told.sent().len()), (1, 1));
}

#[tokio::test]
async fn moves_an_overloaded_session_reported_blocked_and_leaves_a_working_one_to_agents_retries() {
    let mut fx = FbFx::new();
    let overloaded = refused_with(T0 - 10.0, "529 Overloaded", "anthropic", "claude-opus-5-5");
    fx.home_session("BeeOne", &overloaded, "blocked");
    fx.home_session("BeeTwo", &overloaded, "working");
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
}

#[tokio::test]
async fn moves_a_session_on_every_class_todays_sessions_carried() {
    let mut fx = FbFx::new();
    fx.home_session(
        "BeeKey",
        &refused_with(
            T0 - 10.0,
            "No API key for provider: anthropic",
            "anthropic",
            "claude-opus-5-5",
        ),
        "idle",
    );
    fx.home_session(
        "BeeLoop",
        &refused_with(
            T0 - 10.0,
            LOOP,
            "openrouter",
            "~deepseek/deepseek-flash-latest",
        ),
        "idle",
    );
    fx.home_session(
        "BeeBlock",
        &refused_with(
            T0 - 10.0,
            r#"502 Provider returned error {"error":{"message":"Your resource has been temporarily blocked because we detected behavior that may violate our content policy."}}"#,
            "openrouter",
            "openai/gpt-5.5",
        ),
        "idle",
    );
    fx.home_session(
        "BeeDns",
        &refused_with(
            T0 - 10.0,
            "Couldn't reach openrouter.ai (getaddrinfo ENOTFOUND). Check the URL, your network, or proxy.",
            "openrouter",
            "openai/gpt-5.5",
        ),
        "idle",
    );
    let mut moved = fx.pass(T0).await.moved;
    moved.sort();
    assert_eq!(moved, ["BeeBlock", "BeeDns", "BeeKey", "BeeLoop"]);
    let words: Vec<String> = fx.told.sent().iter().map(|n| body(n).to_owned()).collect();
    for word in [
        "provider auth error",
        "provider stream stall",
        "provider content filter",
        "provider network failure",
    ] {
        assert!(words.iter().any(|w| w.contains(word)), "{word}");
    }
}

#[tokio::test]
async fn switches_a_stalled_session_once_and_not_again_when_the_fallback_stalls_too() {
    let mut fx = FbFx::new();
    let first = refused_with(
        T0 - 20.0,
        LOOP,
        "openrouter",
        "~deepseek/deepseek-flash-latest",
    );
    fx.home_session("BeeOne", &first, "idle");
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    assert!(body(&fx.to("BeeOne")[0]).contains("provider stream stall"));
    // The relaunched agent stalls again, on the fallback: a model_change precedes it.
    fx.set_session(
        "BeeOne",
        &(first
            + &line("model_change", T0 - 15.0, &json!({ "model": DEEPSEEK }))
            + &refused_with(
                T0 - 8.0,
                LOOP,
                "openrouter",
                "deepseek/deepseek-v4-pro-0813",
            )),
    );
    assert_eq!(fx.pass(T0).await, fb(&[], &["BeeOne"]));
    assert_eq!(fx.moves(), [format!("BeeOne→{FALLBACK_DEFAULT}")]);
    none(&fx.to("Lead"));
}

#[tokio::test]
async fn does_nothing_when_off_or_when_the_model_was_already_changed_after_the_refusal() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    fx.home_session(
        "BeeTwo",
        &(refused(T0 - 10.0) + &line("model_change", T0 - 5.0, &json!({ "model": DEEPSEEK }))),
        "idle",
    );
    fx.setting("off");
    assert_eq!(fx.pass(T0).await, fb(&[], &[]));
    fx.setting("");
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    assert!(
        fx.told
            .sent()
            .iter()
            .all(|(to, text)| to != "BeeTwo" && !text.contains("BeeTwo"))
    );
}

#[tokio::test]
async fn never_moves_a_session_refused_on_the_fallback_itself_its_episode_settles_once() {
    let mut fx = FbFx::new();
    fx.home_session(
        "BeeOne",
        &refused_with(
            T0 - 10.0,
            "403 Key limit exceeded",
            "openrouter",
            "deepseek/deepseek-v4-pro-0813",
        ),
        "idle",
    );
    assert_eq!(fx.pass(T0).await, fb(&[], &["BeeOne"]));
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!((fx.moves().len(), fx.told.sent().len()), (0, 0));
}

#[tokio::test]
async fn settles_a_failed_move_once_and_never_retries_it() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    *fx.fail_move.lock().unwrap() = Some("the agent pid 7 did not exit within 30s".to_owned());
    assert_eq!(fx.pass(T0).await, fb(&[], &["BeeOne"]));
    *fx.fail_move.lock().unwrap() = None;
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!((fx.moves().len(), fx.told.sent().len()), (0, 0));
}

#[tokio::test]
async fn settles_once_when_model_fallback_does_not_resolve() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    fx.setting("nope/missing");
    assert_eq!(fx.pass(T0).await, fb(&[], &["BeeOne"]));
    assert_eq!((fx.moves().len(), fx.told.sent().len()), (0, 0));
}

#[tokio::test]
async fn retries_a_refused_session_notice_even_once_the_session_is_working() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    fx.told.fail_next("rpc BeeOne is not running");
    assert_eq!(fx.pass(T0).await, fb(&["BeeOne"], &["BeeOne"]));
    assert_eq!(fx.to("BeeOne").len(), 0);
    fx.panes.set_status("BeeOne", "working");
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!((fx.moves().len(), fx.to("BeeOne").len()), (1, 1));
}

#[tokio::test]
async fn records_a_ticket_scoped_override_and_tells_the_session_it_ends_with_the_ticket() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params!["anthropic/claude-opus-5.5:med", FB_KEY, "BeeOne"],
    );
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    let over = override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            over.slug.as_deref(),
            over.configured.as_deref(),
            over.back.as_str(),
            over.model.as_str(),
            over.reason.as_str(),
            over.since,
        ),
        (
            Some("fix-it"),
            Some("anthropic/claude-opus-5.5:med"),
            "anthropic/claude-opus-5.5:med",
            FALLBACK_DEFAULT,
            "refusal: Refusal (reasoning_extraction): This request was blocked as it seems to violate Anthropic's Terms of Service.",
            T0,
        )
    );
    let wake = body(&fx.to("BeeOne")[0]).to_owned();
    assert!(wake.contains("for the rest of `fix-it`"), "{wake}");
    assert!(wake.contains("This is temporary"), "{wake}");
    assert!(wake.contains("when that ticket ends"), "{wake}");
    assert!(
        wake.contains("your own model `anthropic/claude-opus-5.5:med` is untouched"),
        "{wake}"
    );
}

/// The ticket boundary: closed, deleted, or another ticket now its head, the session goes back to its own model, and
/// the pass says nothing (the session was told it would end there).
#[tokio::test]
async fn takes_the_session_back_to_its_own_model_when_its_ticket_ends() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params!["anthropic/claude-opus-5.5:med", FB_KEY, "BeeOne"],
    );
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    sql(
        &fx.db,
        "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug=?",
        rusqlite::params![T0 + 30.0, FB_KEY, "fix-it"],
    );
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!(
        fx.moves(),
        [
            format!("BeeOne→{FALLBACK_DEFAULT}"),
            "BeeOne→anthropic/claude-opus-5.5:med".to_owned()
        ]
    );
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
    assert_eq!(fx.told.sent().len(), 1, "the way back is not a notice");
}

/// The override survives a failed way back and is dropped once the move works.
#[tokio::test]
async fn an_override_whose_way_back_fails_is_kept_until_the_move_back_works() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params!["anthropic/claude-opus-5.5:med", FB_KEY, "BeeOne"],
    );
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    sql(
        &fx.db,
        "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug=?",
        rusqlite::params![T0 + 30.0, FB_KEY, "fix-it"],
    );
    *fx.fail_move.lock().unwrap() = Some("the agent pid 7 did not exit within 30s".to_owned());
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!(fx.moves(), [format!("BeeOne→{FALLBACK_DEFAULT}")]);
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_some(),
        "still running the fallback: the override stays to retry"
    );
    assert_eq!(
        session_model(&fx, "BeeOne").as_deref(),
        Some("anthropic/claude-opus-5.5:med")
    );
    *fx.fail_move.lock().unwrap() = None;
    assert_eq!(fx.pass(T0 + 120.0).await, fb(&[], &[]));
    assert_eq!(
        fx.moves(),
        [
            format!("BeeOne→{FALLBACK_DEFAULT}"),
            "BeeOne→anthropic/claude-opus-5.5:med".to_owned()
        ]
    );
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
}

const OTHER_KEY: &str = "/test/other";

/// `fallback_all` runs every workspace and prefixes what each moved or told with its key.
#[tokio::test]
async fn the_fallback_over_every_workspace_prefixes_what_it_moved_and_told_with_its_key() {
    let fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    {
        let db = fx.db.lock().unwrap();
        init_workspace(
            &db,
            OTHER_KEY,
            "Lead",
            T0 + 1.0,
            &WorkspaceFields {
                name: Some("other"),
                pane: Some("Lead"),
                home: Some("Lead"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        add_worker(
            &db,
            OTHER_KEY,
            NewSession {
                name: "CeeTwo",
                pane: Some("CeeTwo"),
                home: Some("CeeTwo"),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    fx.panes.child("CeeTwo", "idle");
    fx.set_session("CeeTwo", &refused(T0 - 10.0));
    let now = || T0;
    let mut episodes = FallbackEpisodes::new();
    let out = fallback_all(&fx.db, &now, &fx.told, &fx, &mut episodes)
        .await
        .unwrap();
    assert_eq!(
        out,
        fb(
            &[&format!("{FB_KEY}:BeeOne"), &format!("{OTHER_KEY}:CeeTwo")],
            &[&format!("{FB_KEY}:BeeOne"), &format!("{OTHER_KEY}:CeeTwo")],
        )
    );
}

/// The model the session's row records, as the spawn and restore verbs read it.
fn session_model(fx: &FbFx, name: &str) -> Option<String> {
    fx.db
        .lock()
        .unwrap()
        .conn()
        .query_row(
            "SELECT model FROM sessions WHERE workspace=? AND name=?",
            rusqlite::params![FB_KEY, name],
            |r| r.get(0),
        )
        .unwrap()
}

/// Migration 19 backfills an override but leaves the row recording the fallback: at the boundary the pass writes what
/// the row held before that move back, even with no agent left to switch.
#[tokio::test]
async fn puts_a_backfilled_sessions_recorded_model_back_at_its_ticket_boundary() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 7200.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params![DEEPSEEK, FB_KEY, "BeeOne"],
    );
    put_override(
        &fx.db.lock().unwrap(),
        FB_KEY,
        &ModelOverride {
            session: "BeeOne".to_owned(),
            slug: Some("old-one".to_owned()),
            configured: Some("anthropic/claude-opus-5.5:med".to_owned()),
            back: "anthropic/claude-opus-5.5:med".to_owned(),
            model: DEEPSEEK.to_owned(),
            reason: "an earlier fallback rewrote its recorded model".to_owned(),
            since: T0 - 3600.0,
        },
    )
    .unwrap();
    // Its agent is gone: no session to switch, the row is all the next ticket starts from.
    fx.panes.0.lock().unwrap().remove("BeeOne");
    assert_eq!(fx.pass(T0).await, fb(&[], &[]));
    assert_eq!(
        session_model(&fx, "BeeOne").as_deref(),
        Some("anthropic/claude-opus-5.5:med")
    );
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
    assert!(fx.moves().is_empty(), "no agent to switch");
    assert_eq!(fx.told.sent().len(), 0, "the way back is not a notice");
}

/// The same for a session a past fallback left on the fallback though it had no model of its own: the row is cleared,
/// so it inherits the workspace's again.
#[tokio::test]
async fn clears_a_backfilled_row_that_had_no_model_of_its_own_at_the_boundary() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 7200.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params![DEEPSEEK, FB_KEY, "BeeOne"],
    );
    put_override(
        &fx.db.lock().unwrap(),
        FB_KEY,
        &ModelOverride {
            session: "BeeOne".to_owned(),
            slug: Some("old-one".to_owned()),
            configured: None,
            back: "anthropic/claude-opus-5-5".to_owned(),
            model: DEEPSEEK.to_owned(),
            reason: "an earlier fallback rewrote its recorded model".to_owned(),
            since: T0 - 3600.0,
        },
    )
    .unwrap();
    fx.panes.0.lock().unwrap().remove("BeeOne");
    assert_eq!(fx.pass(T0).await, fb(&[], &[]));
    assert_eq!(session_model(&fx, "BeeOne"), None);
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
}

/// The override the pass records itself leaves the row alone, and so does its way back: the row always held its own
/// model and never records the fallback.
#[tokio::test]
async fn the_live_way_back_never_rewrites_the_row() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    sql(
        &fx.db,
        "UPDATE sessions SET model=? WHERE workspace=? AND name=?",
        rusqlite::params!["anthropic/claude-opus-5.5:med", FB_KEY, "BeeOne"],
    );
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    assert_eq!(
        session_model(&fx, "BeeOne").as_deref(),
        Some("anthropic/claude-opus-5.5:med"),
        "moving to the fallback is temporary"
    );
    fx.panes.0.lock().unwrap().remove("BeeOne");
    sql(
        &fx.db,
        "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug=?",
        rusqlite::params![T0 + 30.0, FB_KEY, "fix-it"],
    );
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!(
        session_model(&fx, "BeeOne").as_deref(),
        Some("anthropic/claude-opus-5.5:med")
    );
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
}

/// A mid-ticket respawn starts the agent on its own model again: the next refusal is a fresh entry, and the session is
/// moved once more (the override re-recorded from it), rather than trusted to a stale one.
#[tokio::test]
async fn moves_again_when_a_mid_ticket_respawn_puts_it_back_on_the_failing_model() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    fx.set_session("BeeOne", &refused(T0 + 120.0));
    assert_eq!(fx.pass(T0 + 180.0).await.moved, ["BeeOne"]);
    assert_eq!(
        fx.moves(),
        [
            format!("BeeOne→{FALLBACK_DEFAULT}"),
            format!("BeeOne→{FALLBACK_DEFAULT}")
        ]
    );
    let over = override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
        .unwrap()
        .unwrap();
    assert_eq!(
        (over.model.as_str(), over.since),
        (FALLBACK_DEFAULT, T0 + 180.0),
        "the override follows the agent it covers"
    );
}

#[tokio::test]
async fn takes_the_session_back_before_it_starts_the_next_ticket() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    sql(
        &fx.db,
        "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug=?",
        rusqlite::params![T0 + 30.0, FB_KEY, "fix-it"],
    );
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "next-one",
        Some("BeeOne"),
        "Next",
    );
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!(
        fx.moves(),
        [
            format!("BeeOne→{FALLBACK_DEFAULT}"),
            "BeeOne→anthropic/claude-opus-5-5".to_owned()
        ]
    );
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
}

/// overlordd restarting loses its episodes, not the override: the same refused entry is never moved twice.
#[tokio::test]
async fn an_override_survives_an_overlordd_restart_and_is_never_moved_again() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    fx.episodes = FallbackEpisodes::new();
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!(fx.moves(), [format!("BeeOne→{FALLBACK_DEFAULT}")]);
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_session_refused_on_the_fallback_under_its_override_is_never_moved_again() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 20.0), "idle");
    ticket(
        &fx.db.lock().unwrap(),
        FB_KEY,
        "fix-it",
        Some("BeeOne"),
        "Fix it",
    );
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    fx.set_session(
        "BeeOne",
        &(refused(T0 - 20.0)
            + &line("model_change", T0 - 15.0, &json!({ "model": DEEPSEEK }))
            + &refused_with(
                T0 - 8.0,
                "403 Key limit exceeded",
                "openrouter",
                "deepseek/deepseek-v4-pro-0813",
            )),
    );
    assert_eq!(fx.pass(T0).await, fb(&[], &["BeeOne"]));
    none(&fx.to("Lead"));
    assert_eq!(fx.moves(), [format!("BeeOne→{FALLBACK_DEFAULT}")]);
}

/// A session holding no ticket falls back for the turn it resumes, and goes back to its own model when that turn ends.
#[tokio::test]
async fn a_session_with_no_ticket_falls_back_for_its_turn_and_goes_back_when_it_ends() {
    let mut fx = FbFx::new();
    fx.home_session("BeeOne", &refused(T0 - 10.0), "idle");
    assert_eq!(fx.pass(T0).await.moved, ["BeeOne"]);
    let over = override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
        .unwrap()
        .unwrap();
    assert_eq!(over.slug, None);
    assert_eq!(over.back, "anthropic/claude-opus-5-5");
    let wake = body(&fx.to("BeeOne")[0]).to_owned();
    assert!(wake.contains("for the turn it resumes"), "{wake}");
    assert!(wake.contains("when that turn ends"), "{wake}");
    // The turn it resumed finishes, on the fallback.
    fx.set_session(
        "BeeOne",
        &(refused(T0 - 10.0)
            + &line("model_change", T0 - 5.0, &json!({ "model": DEEPSEEK }))
            + &fb_said(T0 + 30.0)),
    );
    assert_eq!(fx.pass(T0 + 60.0).await, fb(&[], &[]));
    assert_eq!(
        fx.moves(),
        [
            format!("BeeOne→{FALLBACK_DEFAULT}"),
            "BeeOne→anthropic/claude-opus-5-5".to_owned()
        ]
    );
    assert!(
        override_of(&fx.db.lock().unwrap(), FB_KEY, "BeeOne")
            .unwrap()
            .is_none()
    );
}

// ---------------------------------------------------------------------------------------------------------------
// `reviewer show` through the CLI

struct ShownPool {
    world: World,
}

impl ShownPool {
    fn new() -> ShownPool {
        let world = World::new();
        std::fs::create_dir_all(world.state_dir()).unwrap();
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        init_workspace(
            &db,
            POOL_KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        ShownPool { world }
    }

    fn db(&self) -> Db {
        Db::open(
            &overlord_db::path_in(&self.world.state_dir()),
            &self.world.env,
        )
        .unwrap()
    }

    fn run(&self, group: &str) -> (i32, String, String) {
        let out = verb_support::Cli::new(&self.world)
            .args([group, "show", "--project", POOL_KEY])
            .run();
        (out.code, out.stdout, out.stderr)
    }
}

#[test]
fn reviewer_show_lists_the_pool_by_slot() {
    let c = ShownPool::new();
    add_reviewer(&c.db(), POOL_KEY, "Two", T0, "2");
    add_reviewer(&c.db(), POOL_KEY, "One", 0.0, "1");
    let (code, out, err) = c.run("reviewer");
    assert_eq!(code, 0, "{err}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        shown,
        json!({
            "reviewers": [
                { "session": "One", "idle_since": null, "model": null, "pane": "pr1", "reviewing": null,
                  "slot": "1", "state": "idle", "home": "wr1" },
                { "session": "Two", "idle_since": iso(Some(T0)), "model": null, "pane": "pr2", "reviewing": null,
                  "slot": "2", "state": "idle", "home": "wr2" },
            ],
            "waiting": [],
        })
    );
}

#[test]
fn every_refusal_kind_has_the_name_the_state_keeps_and_the_words_the_mails_use() {
    for (kind, name, words) in [
        (RefusalKind::Refusal, "refusal", "refusal"),
        (
            RefusalKind::ContentFilter,
            "content_filter",
            "content filter",
        ),
        (RefusalKind::Overloaded, "overloaded", "overload"),
        (RefusalKind::Quota, "quota", "spend or quota limit"),
        (RefusalKind::Server, "server", "server error"),
        (RefusalKind::StreamStall, "stream_stall", "stream stall"),
        (RefusalKind::Network, "network", "network failure"),
        (RefusalKind::NoApiKey, "no_api_key", "auth error"),
    ] {
        assert_eq!((kind.name(), kind.words()), (name, words));
    }
}

#[test]
fn a_refused_turn_names_the_model_it_ran_by_whatever_the_agent_recorded_of_it() {
    let f = Sessions::new();
    let entry = |provider: Option<&str>, model: Option<&str>| {
        let mut message = json!({
            "content": [], "errorMessage": REFUSAL, "role": "assistant", "stopReason": "error",
        });
        if let Some(p) = provider {
            message["provider"] = json!(p);
        }
        if let Some(m) = model {
            message["model"] = json!(m);
        }
        line("message", T0 - 10.0, &json!({ "message": message }))
    };
    for (provider, model, want) in [
        (
            Some("anthropic"),
            Some("claude-opus-5-5"),
            "anthropic/claude-opus-5-5",
        ),
        (None, Some("claude-opus-5-5"), "claude-opus-5-5"),
        (Some("anthropic"), None, "anthropic"),
        (None, None, "unknown"),
    ] {
        let r = refusal_at(&f.write(&entry(provider, model)), T0).unwrap();
        assert_eq!(r.model, want);
    }
}

#[test]
fn a_turn_is_over_once_an_assistant_entry_after_the_override_did_not_end_in_an_error() {
    use crate::swarm::fallback::turned_since;
    let f = Sessions::new();
    assert!(turned_since(&f.write(&fb_said(T0 + 5.0)), T0));
    assert!(
        !turned_since(&f.write(&fb_said(T0 - 5.0)), T0),
        "a turn older than the override is not its end"
    );
    assert!(
        !turned_since(&f.write(&refused(T0 + 5.0)), T0),
        "a refused turn is not over"
    );
    let user_last = fb_said(T0 + 5.0)
        + &line(
            "message",
            T0 + 6.0,
            &json!({ "message": { "content": "go on", "role": "user" } }),
        )
        + &line("custom", T0 + 7.0, &json!({ "customType": "x" }));
    assert!(
        turned_since(&f.write(&user_last), T0),
        "steps over a prompt to the newest assistant entry"
    );
    assert!(!turned_since(&f.write(&line("custom", T0, &json!({}))), T0));
    assert!(!turned_since(&f.absent(), T0));
}
