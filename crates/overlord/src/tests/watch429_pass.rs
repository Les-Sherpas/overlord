//! overlordd's 429 watch, one pass at a time, on a fake swarm (a dispatch that spawns its session and records a
//! ticket), a scripted Mimic read, session files and a recorded notify. The light
//! ticket model has no session roles: TS's debugger is a session on the pinned model, and TS's `setState(done)` is a
//! ticket close.
#![allow(clippy::assert_is_empty)]

use crate::tests::mimic_feed_support::Feed;
use crate::tests::notice_support::{Told, head};

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::catalog::CatalogEntry;
use crate::daemon::boot::Pass;
use crate::model::thinking::ThinkingLevel::{High, Low, Max};
use crate::rpc::backend::BoxFuture;
use crate::rpc::fake::FakeHost;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add, close};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::models::{Catalog, enabled_models};
use crate::watch429::episodes::pending;
use crate::watch429::pass::{
    Anthropic429Pass, MAC_EVERY_S, WatchDeps, WatchOutcome, watch429, watch429_workspace,
};
use crate::watch429::settings::MAC_SETTING;
use crate::watch429::ticket::{TicketDispatch, WatchHost};
use overlord_core::exec::FakeExec;
use overlord_core::state::iso_millis;
use overlord_core::{Error, FakeClock};
use overlord_db::{Db, testdb};
use serde_json::{Value, json};

const KEY: &str = "/test/watch429";
/// `2026-11-25T10:00:00Z`.
const T0: f64 = 1_795_600_800.0;

/// The swarm a pass acts through: the agent's catalog, a dispatch that spawns its session `Debug<n>` and records a ticket.
#[derive(Debug)]
struct Host<'a> {
    db: &'a Mutex<Db>,
    now: Mutex<f64>,
    spawned: Mutex<u32>,
    dispatched: Mutex<Vec<TicketDispatch>>,
}

impl WatchHost for Host<'_> {
    fn catalog(&self) -> BoxFuture<'_, Catalog> {
        Box::pin(async {
            Ok(enabled_models(&[CatalogEntry {
                thinking: vec![Low, High, Max],
                ..CatalogEntry::new("mimic", "auto")
            }]))
        })
    }

    fn check(&self, _key: &str, _d: &TicketDispatch) -> Result<(), Error> {
        Ok(())
    }

    fn dispatch<'a>(&'a self, key: &'a str, d: &'a TicketDispatch) -> BoxFuture<'a, String> {
        Box::pin(async move {
            let n = {
                let mut spawned = self.spawned.lock().unwrap();
                *spawned += 1;
                *spawned
            };
            let name = format!("Debug{n}");
            let pane = format!("w{n}:p1");
            let now = *self.now.lock().unwrap();
            self.dispatched.lock().unwrap().push(d.clone());
            let db = self.db.lock().unwrap();
            add_worker(
                &db,
                key,
                NewSession {
                    name: &name,
                    pane: Some(&pane),
                    model: Some(&d.model),
                    ..NewSession::default()
                },
                now,
            )?;
            add(
                &db,
                key,
                &NewTicket {
                    slug: &d.slug,
                    title: &d.title,
                    body: "",
                    session: Some(&name),
                    repo: None,
                    worktree: None,
                    branch: None,
                    opened_by: None,
                },
                now,
            )?;
            Ok(name)
        })
    }
}

fn host(db: &Mutex<Db>) -> Host<'_> {
    Host {
        db,
        now: Mutex::new(T0),
        spawned: Mutex::new(0),
        dispatched: Mutex::new(Vec::new()),
    }
}

/// One overlordd: its db, its Mimic read (scripted), what it tells, and the dir its main session's file lives in.
#[derive(Debug)]
struct World {
    dir: tempfile::TempDir,
    db: Mutex<Db>,
    told: Told,
    feed: Feed,
}

/// Mimic answering the read with `accounts` and `requests`.
fn mimic(accounts: Value, requests: Value) -> Feed {
    Feed::answering(accounts, requests)
}

fn empty_mimic() -> Feed {
    Feed::answering(json!([]), json!([]))
}

/// mimic's account `k1` (`Work`), whose usage poll it last saw refused with 429 at `at` (epoch seconds), with what
/// Anthropic answered.
fn polled_429(at: f64) -> Value {
    json!({"key": "k1", "label": "Work", "lastError": {"status": 429, "at": at * 1000.0, "retryAt": (at + 600.0) * 1000.0,
        "refusal": {"requestId": "req_k1", "errorType": "rate_limit_error", "errorMessage": "Rate limited."}}})
}

/// mimic's request `seq`, answered 429 at `at`, booked on `account`; none: refused before any account was booked.
fn request_429(seq: i32, at: f64, account: Option<&str>) -> Value {
    json!({"seq": seq, "at": iso_millis(at).unwrap(), "route": "/v1/messages", "status": 429,
        "accountId": account, "upstreamRequestId": format!("req_{seq}"), "error": "rate_limit_error"})
}

/// The main session's session file, its tail an Anthropic 429 at `at` saying `message`.
fn session_429(db: &Db, dir: &Path, at: f64, message: &str) {
    let path = dir.join("lead.jsonl");
    std::fs::write(
        &path,
        format!(
            "{}\n",
            json!({"type": "message", "timestamp": iso_millis(at).unwrap(), "message": {
                "content": [], "errorMessage": message, "errorStatus": 429, "model": "claude-opus-5-5",
                "provider": "anthropic", "role": "assistant", "stopReason": "error"}})
        ),
    )
    .unwrap();
    db.conn()
        .execute(
            "UPDATE sessions SET session_file=? WHERE workspace=? AND main=1",
            [path.to_str().unwrap(), KEY],
        )
        .unwrap();
}

/// mimic's own pool guard refusing, before it books an account: the 429 a session file and mimic's log both record.
const POOL_REFUSAL: &str =
    r#"429 {"type":"error","error":{"type":"rate_limit_error","message":"pool quota exhausted"}}"#;

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0 - 86_400.0,
        &WorkspaceFields {
            pane: Some("q:p1"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    World {
        dir,
        db: Mutex::new(db),
        told: Told::default(),
        feed: empty_mimic(),
    }
}

impl World {
    async fn pass(&self, host: &Host<'_>, now: f64) -> WatchOutcome {
        self.try_pass(host, now).await.unwrap()
    }

    async fn try_pass(
        &self,
        host: &Host<'_>,
        now: f64,
    ) -> Result<WatchOutcome, overlord_core::Error> {
        *host.now.lock().unwrap() = now;
        watch429(&WatchDeps {
            db: &self.db,
            notify: &self.told,
            host,
            now,
            mimic: &self.feed,
            workspace: None,
        })
        .await
    }

    /// The main session's file, its tail a 429 at `at`.
    fn session_429(&self, at: f64, message: &str) {
        session_429(&self.db.lock().unwrap(), self.dir.path(), at, message);
    }

    fn episode_keys(&self) -> Vec<String> {
        let db = self.db.lock().unwrap();
        let mut stmt = db
            .conn()
            .prepare("SELECT episode_key FROM anthropic_429_episodes WHERE workspace=?")
            .unwrap();
        stmt.query_map([KEY], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }
}

/// The body of the ticket the pass dispatched first.
fn first_body(host: &Host<'_>) -> String {
    host.dispatched.lock().unwrap()[0].body.clone()
}

// ── the 429 watch pass ──────────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn turns_a_mimic_status_429_into_one_debugger_ticket() {
    let mut w = world();
    let host = host(&w.db);
    assert_eq!(w.pass(&host, T0).await.opened, 0);
    w.feed = mimic(json!([polled_429(T0 + 10.0)]), json!([]));
    let out = w.pass(&host, T0 + MAC_EVERY_S).await;
    assert_eq!(out.opened, 1);
    assert!(out.launched.is_some());
    assert_eq!(w.episode_keys(), ["usage|mimic:k1"]);
    let dispatched = host.dispatched.lock().unwrap().clone();
    assert_eq!(dispatched.len(), 1);
    assert_eq!(*host.spawned.lock().unwrap(), 1);
    let body = &dispatched[0].body;
    assert!(body.contains("- Account: Work (mimic:k1)"), "{body}");
    assert!(
        body.contains("Sightings by source: mimic-status 1"),
        "{body}"
    );
    assert!(
        body.contains(
            "mimic-status: mimic's usage poll got 429 rate_limit_error: Rate limited., request-id req_k1, retry at"
        ),
        "{body}"
    );
    // The main session's notice of the ticket is a quiet kind: nothing is told.
    assert!(w.told.sent().is_empty());
}

#[tokio::test]
async fn turns_a_mimic_request_429_into_one_debugger_ticket() {
    let mut w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.feed = mimic(json!([]), json!([request_429(1, T0 + 10.0, Some("a1"))]));
    let out = w.pass(&host, T0 + MAC_EVERY_S).await;
    assert_eq!(out.opened, 1);
    assert!(out.launched.is_some());
    assert_eq!(w.episode_keys(), ["inference|mimic:acct-a1"]);
    let body = first_body(&host);
    assert!(body.contains("- Account: mimic:acct-a1"), "{body}");
    assert!(
        body.contains("Sightings by source: mimic-request 1"),
        "{body}"
    );
    assert!(
        body.contains("mimic-request: /v1/messages, request-id req_1, rate_limit_error"),
        "{body}"
    );
}

#[tokio::test]
async fn turns_a_session_file_429_into_one_debugger_ticket() {
    let w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.session_429(T0 + 10.0, "rate_limit_error");
    let out = w.pass(&host, T0 + 60.0).await;
    assert_eq!(out.opened, 1);
    assert!(out.launched.is_some());
    assert_eq!(w.episode_keys(), ["inference|unattributed"]);
    let body = first_body(&host);
    assert!(body.contains("- Account: an unnamed account"), "{body}");
    assert!(body.contains("Sightings by source: session 1"), "{body}");
    assert!(body.contains("session: Lead: rate_limit_error"), "{body}");
}

#[tokio::test]
async fn counts_a_session_and_a_request_that_mimics_pool_refused_as_one_episode_in_source_order() {
    let mut w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.session_429(T0 + 10.0, POOL_REFUSAL);
    w.feed = mimic(json!([]), json!([request_429(1, T0 + 20.0, None)]));
    let out = w.pass(&host, T0 + MAC_EVERY_S).await;
    assert_eq!(out.opened, 1);
    assert_eq!(w.episode_keys(), ["inference|mimic:unattributed"]);
    let body = first_body(&host);
    assert!(
        body.contains("Sightings by source: session 1, mimic-request 1"),
        "{body}"
    );
}

#[tokio::test]
async fn records_a_429_read_by_a_pass_that_failed_later_on_the_next_pass() {
    let w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.session_429(T0 + 10.0, "rate_limit_error");
    // mimic's stored error cursor no longer parses: the pass reads the sessions, then fails on its mimic read.
    w.db.lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE anthropic_429_cursors SET value='not json' WHERE workspace=? AND name='mac:errors'",
            [KEY],
        )
        .unwrap();
    assert!(w.try_pass(&host, T0 + MAC_EVERY_S).await.is_err());
    assert!(w.episode_keys().is_empty());
    // The next pass, before mimic is due again, still has the 429 to record.
    let out = w.pass(&host, T0 + MAC_EVERY_S + 60.0).await;
    assert_eq!(out.opened, 1);
    assert!(out.launched.is_some());
}

/// A session's tail error stays in its file for the whole window the passes read: it is one sighting, not one per pass.
#[tokio::test]
async fn a_session_429_read_by_several_passes_is_one_sighting_and_a_later_one_is_another() {
    let w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.session_429(T0 + 10.0, "rate_limit_error");
    w.pass(&host, T0 + 60.0).await;
    w.pass(&host, T0 + 120.0).await;
    let session_count = || -> i64 {
        let counts: String =
            w.db.lock()
                .unwrap()
                .conn()
                .query_row(
                    "SELECT counts FROM anthropic_429_episodes WHERE workspace=?",
                    [KEY],
                    |r| r.get(0),
                )
                .unwrap();
        serde_json::from_str::<serde_json::Value>(&counts).unwrap()["session"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(session_count(), 1);
    w.session_429(T0 + 130.0, "rate_limit_error");
    w.pass(&host, T0 + 180.0).await;
    assert_eq!(session_count(), 2);
}

#[tokio::test]
async fn tells_a_second_episode_to_the_open_ticket_s_session_and_launches_it_once_that_one_is_done()
{
    let mut w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.feed = mimic(json!([]), json!([request_429(1, T0 + 10.0, Some("a1"))]));
    let first = w.pass(&host, T0 + MAC_EVERY_S).await.launched.unwrap();
    // An hour on, a new 429 on the same account: a new episode for the same key, while the first ticket is open.
    w.feed = mimic(
        json!([]),
        json!([
            request_429(1, T0 + 10.0, Some("a1")),
            request_429(2, T0 + 3700.0, Some("a1"))
        ]),
    );
    let second = w.pass(&host, T0 + 3760.0).await;
    assert_eq!(
        (second.opened, second.launched, second.appended),
        (1, None, 1)
    );
    assert_eq!(host.dispatched.lock().unwrap().len(), 1);
    let sent = w.told.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "Debug1");
    assert_eq!(
        head(&sent[0]),
        format!("[{first}] another Anthropic 429 episode")
    );
    assert!(pending(&w.db.lock().unwrap(), KEY).unwrap().is_empty());
    // The first ticket closed: the next episode starts its own.
    close(
        &w.db.lock().unwrap(),
        KEY,
        &first,
        "Lead",
        "done",
        T0 + 3760.0,
    )
    .unwrap();
    w.feed = mimic(json!([]), json!([request_429(3, T0 + 7400.0, Some("a1"))]));
    let third = w.pass(&host, T0 + 7460.0).await;
    assert!(third.launched.is_some());
    assert_eq!(host.dispatched.lock().unwrap().len(), 2);
    // Only the ticket's session was told: the main session's notices are quiet, and nothing reached the user.
    let to: BTreeSet<String> = w.told.sent().into_iter().map(|(to, _)| to).collect();
    assert_eq!(to, ["Debug1"].map(str::to_owned).into_iter().collect());
}

#[tokio::test]
async fn goes_on_past_a_refused_session_notice_and_settles_the_episode() {
    let mut w = world();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.feed = mimic(json!([]), json!([request_429(1, T0 + 10.0, Some("a1"))]));
    w.pass(&host, T0 + MAC_EVERY_S).await.launched.unwrap();
    w.feed = mimic(
        json!([]),
        json!([
            request_429(1, T0 + 10.0, Some("a1")),
            request_429(2, T0 + 3700.0, Some("a1"))
        ]),
    );
    w.told.refuse(Some("rpc Debug1 is not running"));
    let second = w.pass(&host, T0 + 3760.0).await;
    assert_eq!(
        (second.opened, second.launched, second.appended),
        (1, None, 1)
    );
    assert_eq!(*w.told.tries.lock().unwrap(), 1);
    assert!(w.told.sent().is_empty());
    assert!(pending(&w.db.lock().unwrap(), KEY).unwrap().is_empty());
    assert_eq!(host.dispatched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn names_mimic_unavailable_after_three_failed_reads_and_still_launches_a_sessions_episode() {
    let mut w = world();
    w.feed = Feed::failing("mimic read: Mimic unreachable at http://127.0.0.1:9: refused");
    let host = host(&w.db);
    let mut now = T0;
    for i in 0..3 {
        now = T0 + f64::from(i) * MAC_EVERY_S;
        w.pass(&host, now).await;
    }
    assert_eq!(w.feed.calls(), 3);
    assert!(host.dispatched.lock().unwrap().is_empty());
    w.session_429(now + 10.0, "rate_limit_error");
    w.pass(&host, now + 60.0).await;
    assert_eq!(w.feed.calls(), 3);
    assert!(
        first_body(&host)
            .contains("The mimic source is unavailable: the last three reads of mimic failed")
    );
}

#[tokio::test]
async fn spawns_no_read_with_the_mimic_setting_off() {
    let w = world();
    store_value(&w.db.lock().unwrap(), KEY, MAC_SETTING, "off", T0).unwrap();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.pass(&host, T0 + MAC_EVERY_S).await;
    assert_eq!(w.feed.calls(), 0);
}

#[tokio::test]
async fn reports_mimic_not_configured_as_no_failure() {
    let mut w = world();
    w.feed = Feed::unconfigured();
    let host = host(&w.db);
    w.pass(&host, T0).await;
    w.pass(&host, T0 + MAC_EVERY_S).await;
    let cursor = |name: &str| -> Option<String> {
        w.db.lock()
            .unwrap()
            .conn()
            .query_row(
                "SELECT value FROM anthropic_429_cursors WHERE workspace=? AND name=?",
                [KEY, name],
                |row| row.get(0),
            )
            .ok()
    };
    assert_eq!(cursor("mac:why").as_deref(), Some("mimic not configured"));
    assert_eq!(cursor("mac:failures"), None);
}

// ── 429s from before the watch began ────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn are_history_a_first_pass_over_older_sightings_opens_nothing_a_later_sighting_opens_a_ticket()
 {
    let mut w = world();
    w.feed = mimic(
        json!([polled_429(T0 - 7200.0)]),
        json!([request_429(1, T0 - 3600.0, Some("a1"))]),
    );
    let host = host(&w.db);
    assert_eq!(w.pass(&host, T0).await.opened, 0);
    // A session's 429 and a request first read after the watch began, both older than it.
    w.session_429(T0 - 30.0, "rate_limit_error");
    w.feed = mimic(
        json!([polled_429(T0 - 7200.0)]),
        json!([
            request_429(1, T0 - 3600.0, Some("a1")),
            request_429(2, T0 - 1800.0, Some("a1"))
        ]),
    );
    assert_eq!(w.pass(&host, T0 + MAC_EVERY_S).await.opened, 0);
    assert!(w.episode_keys().is_empty());
    assert!(host.dispatched.lock().unwrap().is_empty());
    w.feed = mimic(
        json!([polled_429(T0 - 7200.0)]),
        json!([request_429(3, T0 + MAC_EVERY_S + 10.0, Some("a1"))]),
    );
    let out = w.pass(&host, T0 + 2.0 * MAC_EVERY_S).await;
    assert_eq!(out.opened, 1);
    assert!(out.launched.is_some());
}

#[tokio::test]
async fn keeps_the_moment_the_watch_began_across_a_restart_so_a_429_while_overlordd_was_down_still_counts()
 {
    let mut w = world();
    w.pass(&host(&w.db), T0).await;
    // mimic refused a request while overlordd was down: its request log keeps it, read on from the stored cursor.
    // A restarted overlordd: a fresh mimic read and a fresh clock, an hour on.
    w.feed = mimic(json!([]), json!([request_429(1, T0 + 600.0, Some("a1"))]));
    assert_eq!(w.pass(&host(&w.db), T0 + 3600.0).await.opened, 1);
    assert_eq!(w.episode_keys().len(), 1);
}

// ── the daemon's pass ───────────────────────────────────────────────────────────────────────────────────────────────

/// The round's swarm, in a world kept alive beside it: no Mimic (no `mimic.url`), no model catalog, `told` what it
/// tells.
fn round_swarm(
    db: Db,
    dir: &Path,
    told: &Arc<Told>,
    clock: &FakeClock,
) -> (overlord_testkit::World, Swarm) {
    let home = overlord_testkit::World::new();
    let env = home.env.clone().with(
        "OVERLORD_MODEL_CATALOG",
        dir.join("absent-catalog.json").to_str().unwrap(),
    );
    let mut swarm = Swarm::of(
        db,
        &env,
        Arc::new(clock.clone()),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    swarm.notify = Arc::<Told>::clone(told);
    (home, swarm)
}

#[tokio::test]
async fn the_daemons_pass_watches_the_rounds_workspace_and_keeps_an_episode_whose_ticket_cannot_start()
 {
    let w = world();
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0 - 86_400.0,
        &WorkspaceFields {
            pane: Some("q:p1"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let told = Arc::new(Told::default());
    let clock = FakeClock::new(T0);
    let (_home, swarm) = round_swarm(db, w.dir.path(), &told, &clock);
    let mut pass = Anthropic429Pass::new(Arc::new(FakeExec::new()));
    pass.run(&swarm).await.unwrap();
    session_429(
        &swarm.db.lock().unwrap(),
        w.dir.path(),
        T0 + 10.0,
        "rate_limit_error",
    );
    clock.advance(Duration::from_secs(60));
    pass.run(&swarm).await.unwrap();
    let episodes: i64 = swarm
        .db
        .lock()
        .unwrap()
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM anthropic_429_episodes WHERE workspace=?",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(episodes, 1);
    // The launch was refused (the workspace names no repository): the episode waits for the next try, and the main
    // session's notice of it is a quiet kind.
    assert_eq!(pending(&swarm.db.lock().unwrap(), KEY).unwrap().len(), 1);
    assert!(told.sent().is_empty());
}

#[tokio::test]
async fn the_daemons_pass_does_nothing_with_no_workspace() {
    let w = world();
    let told = Arc::new(Told::default());
    let clock = FakeClock::new(T0);
    let (_home, swarm) = round_swarm(testdb(), w.dir.path(), &told, &clock);
    let mut pass = Anthropic429Pass::new(Arc::new(FakeExec::new()));
    pass.run(&swarm).await.unwrap();
    let cursors: i64 = swarm
        .db
        .lock()
        .unwrap()
        .conn()
        .query_row("SELECT COUNT(*) FROM anthropic_429_cursors", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(cursors, 0);
    assert!(told.sent().is_empty());
}

// ── the workspace it dispatches into ────────────────────────────────────────────────────────────────────────────────

#[test]
fn is_overlord_429_workspace_when_set_else_the_oldest_workspace() {
    let w = world();
    let db = w.db.lock().unwrap();
    init_workspace(
        &db,
        "/test/other",
        "Other",
        T0,
        &WorkspaceFields {
            pane: Some("q:p2"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    assert_eq!(watch429_workspace(&db, None).unwrap().as_deref(), Some(KEY));
    assert_eq!(
        watch429_workspace(&db, Some("/test/other"))
            .unwrap()
            .as_deref(),
        Some("/test/other")
    );
}
