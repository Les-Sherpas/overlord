//! The 429 watch's parts. `HttpFeed` reads a fake Mimic over HTTP. The light ticket model has no session roles: TS's
//! debugger is a session on the pinned model.
#![allow(clippy::assert_is_empty)]

use crate::tests::mimic_feed_support::Feed;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use crate::catalog::CatalogEntry;
use crate::model::thinking::ThinkingLevel::{High, Low, Max};
use crate::rpc::backend::BoxFuture;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::tickets::{NewTicket, add};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::models::{Catalog, enabled_models};
use crate::vocab::vocabulary;
use crate::watch429::episodes::{Episode, pending, record, settle};
use crate::watch429::sources::{
    FeedError, HttpFeed, Kind, MacCursors, MacRead, MimicFeed, SessionEntry, Sighting, Source,
    mac_sightings, session_sightings,
};
use crate::watch429::ticket::{
    LaunchDeps, MODEL, MacState, SLUG_PREFIX, TicketDispatch, WatchHost, count_words, launch,
    open_ticket, ticket_body,
};
use overlord_core::Error;
use overlord_core::state::iso_millis;
use overlord_db::{Db, testdb};
use serde_json::{Value, json};

const KEY: &str = "/test/watch429";
/// `2026-11-25T10:00:00Z`.
const T0: f64 = 1_795_600_800.0;

fn db() -> Db {
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0,
        &WorkspaceFields {
            pane: Some("q:p1"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    db
}

fn usage(at: f64, account: Option<&str>) -> Sighting {
    Sighting {
        kind: Kind::Usage,
        source: Source::MimicStatus,
        account: account.map(str::to_owned),
        email: None,
        at,
        detail: "mimic's usage poll got 429".to_owned(),
    }
}

#[test]
fn t0_is_the_ts_date() {
    assert_eq!(iso_millis(T0).unwrap(), "2026-11-25T10:00:00.000Z");
}

// ── episodes ────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_morning_of_refused_polls_never_30_minutes_apart_is_one_episode() {
    let db = db();
    let burst: Vec<Sighting> = (0..459)
        .map(|i| usage(T0 + f64::from(i) * 55.0, None))
        .collect();
    assert_eq!(record(&db, KEY, &burst, 1800.0).unwrap().len(), 1);
    let e = &pending(&db, KEY).unwrap()[0];
    assert_eq!(e.count(Source::MimicStatus), 459);
    assert_eq!(e.key, "usage|unattributed");
    assert_eq!(e.samples.len(), 20);
    assert_eq!(e.last_ts, T0 + 458.0 * 55.0);
}

#[test]
fn a_silence_longer_than_the_cooldown_opens_a_second_episode() {
    let db = db();
    let two = |a: f64, b: f64, cooldown: f64| {
        record(&db, KEY, &[usage(a, None), usage(b, None)], cooldown)
            .unwrap()
            .len()
    };
    assert_eq!(two(T0, T0 + 31.0 * 60.0, 1800.0), 2);
    assert_eq!(two(T0 + 3600.0, T0 + 3600.0 + 360.0, 300.0), 2);
    assert_eq!(two(T0 + 7200.0, T0 + 7200.0 + 360.0, 1800.0), 1);
}

#[test]
fn two_accounts_or_two_kinds_are_two_episodes() {
    let db = db();
    let inference = Sighting {
        kind: Kind::Inference,
        source: Source::Session,
        ..usage(T0, Some("a|o"))
    };
    let opened = record(
        &db,
        KEY,
        &[usage(T0, Some("a|o")), usage(T0, Some("b|o")), inference],
        1800.0,
    )
    .unwrap();
    let mut keys: Vec<String> = opened.into_iter().map(|e| e.key).collect();
    keys.sort();
    assert_eq!(keys, ["inference|a|o", "usage|a|o", "usage|b|o"]);
}

#[test]
fn a_settled_episode_leaves_the_pending_list_and_still_counts_what_comes_after() {
    let db = db();
    let e = record(&db, KEY, &[usage(T0, None)], 1800.0)
        .unwrap()
        .remove(0);
    settle(&db, e.id, "anthropic-429-x", T0 + 1.0).unwrap();
    assert!(pending(&db, KEY).unwrap().is_empty());
    assert!(
        record(&db, KEY, &[usage(T0 + 60.0, None)], 1800.0)
            .unwrap()
            .is_empty()
    );
}

// ── sessions' session tails ───────────────────────────────────────────────────────────────────────────────────────────

fn session_file(dir: &Path, name: &str, status: i64, model: &str, message: &str) -> String {
    let path = dir.join(format!("{name}.jsonl"));
    std::fs::write(
        &path,
        format!(
            "{}\n",
            json!({"type": "message", "timestamp": iso_millis(T0 - 30.0).unwrap(), "message": {
                "content": [], "errorMessage": message, "errorStatus": status, "model": model,
                "provider": "anthropic", "role": "assistant", "stopReason": "error"}})
        ),
    )
    .unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn sees_an_anthropic_429_at_the_tail_and_neither_a_529_nor_openrouters() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let session = |name: &str, session_file: Option<String>| SessionEntry {
        name: name.to_owned(),
        session_file,
    };
    let found = session_sightings(
        &[
            session(
                "Ann",
                Some(session_file(
                    d,
                    "ann",
                    429,
                    "claude-opus-5-5",
                    "rate_limit_error",
                )),
            ),
            session(
                "Bob",
                Some(session_file(
                    d,
                    "bob",
                    529,
                    "claude-opus-5-5",
                    "rate_limit_error",
                )),
            ),
            session(
                "Cat",
                Some(session_file(
                    d,
                    "cat",
                    429,
                    "~anthropic/claude-sonnet-latest",
                    "rate_limit_error",
                )),
            ),
            session(
                "Fay",
                Some(session_file(
                    d,
                    "fay",
                    429,
                    "mimic/claude-opus-5-5",
                    "rate_limit_error",
                )),
            ),
            session("Dan", None),
        ],
        T0,
    );
    assert_eq!(
        found
            .iter()
            .map(|s| (s.source, s.kind, s.account.clone()))
            .collect::<Vec<_>>(),
        [
            (Source::Session, Kind::Inference, None),
            (Source::Session, Kind::Inference, None)
        ]
    );
    assert!(found[0].detail.starts_with("Ann: "));
    assert!(found[1].detail.starts_with("Fay: "));
}

#[test]
fn reads_mimics_own_pool_refusal_as_the_gateways_not_as_anthropics() {
    let dir = tempfile::tempdir().unwrap();
    let path = session_file(
        dir.path(),
        "pool",
        429,
        "claude-opus-5-5",
        r#"429 {"type":"error","error":{"type":"rate_limit_error","message":"pool quota exhausted"}} retry-after-ms=12718000"#,
    );
    let found = session_sightings(
        &[SessionEntry {
            name: "Eve".to_owned(),
            session_file: Some(path),
        }],
        T0,
    );
    assert_eq!(
        found
            .iter()
            .map(|s| (s.kind, s.account.clone()))
            .collect::<Vec<_>>(),
        [(Kind::Inference, Some("mimic:unattributed".to_owned()))]
    );
}

// ── mimic, read over HTTP ───────────────────────────────────────────────────────────────────────────────────────────

fn request(seq: i32, code: i64, account: Option<&str>) -> Value {
    let at = iso_millis(T0 + f64::from(seq)).unwrap();
    json!({"seq": seq, "at": at, "route": "/v1/messages", "status": code, "accountId": account,
           "upstreamRequestId": format!("req_{seq}"),
           "error": if code == 429 { Value::from("rate_limit_error: slow down") } else { Value::Null }})
}

#[tokio::test]
async fn reads_its_usage_poll_429s_and_its_429_requests_once_each() {
    let answer = json!({
        "accounts": [
            {"key": "acct-a", "label": "alice@x.test", "lastError": {"status": 429, "at": T0 * 1000.0, "retryAt": (T0 + 60.0) * 1000.0}},
            {"key": "acct-b", "label": "bob", "lastError": null},
        ],
        "requests": [request(1, 200, Some("a")), request(2, 429, Some("a")), request(3, 429, None)],
    });
    let feed = Feed::answering(answer["accounts"].clone(), answer["requests"].clone());
    let MacRead::Ok { sightings, cursors } =
        mac_sightings(&feed, &MacCursors::default()).await.unwrap()
    else {
        panic!("not read")
    };
    assert_eq!(
        sightings
            .iter()
            .map(|s| (s.source, s.kind, s.account.clone(), s.email.clone()))
            .collect::<Vec<_>>(),
        [
            (
                Source::MimicStatus,
                Kind::Usage,
                Some("mimic:acct-a".to_owned()),
                Some("alice@x.test".to_owned())
            ),
            (
                Source::MimicRequest,
                Kind::Inference,
                Some("mimic:acct-a".to_owned()),
                Some("alice@x.test".to_owned())
            ),
            (
                Source::MimicRequest,
                Kind::Inference,
                Some("mimic:unattributed".to_owned()),
                None
            ),
        ]
    );
    assert!(sightings[1].detail.contains("request-id req_2"));
    let again = mac_sightings(&feed, &cursors).await.unwrap();
    assert!(matches!(again, MacRead::Ok { sightings, .. } if sightings.is_empty()));
}

fn usage_429(refusal: &Value) -> Value {
    json!([{"key": "acct-a", "label": "alice@x.test", "lastError": {
        "status": 429, "at": T0 * 1000.0, "retryAt": (T0 + 300.0) * 1000.0, "refusal": refusal}}])
}

async fn usage_detail_of(accounts: Value) -> String {
    let feed = Feed::answering(accounts, json!([]));
    let MacRead::Ok { sightings, .. } = mac_sightings(&feed, &MacCursors::default()).await.unwrap()
    else {
        panic!("not read")
    };
    let [sighting] = sightings.as_slice() else {
        panic!("one sighting expected, got {sightings:?}")
    };
    sighting.detail.clone()
}

#[tokio::test]
async fn a_usage_poll_429_says_what_anthropic_answered() {
    let detail = usage_detail_of(usage_429(&json!({
        "requestId": "req_011CVx",
        "organizationId": "org-1",
        "rateLimit": {"anthropic-ratelimit-requests-remaining": "0", "anthropic-ratelimit-requests-reset": "2026-11-25T10:05:00Z"},
        "errorType": "rate_limit_error",
        "errorMessage": "Rate limited.\nPlease retry later.",
    })))
    .await;
    assert_eq!(
        detail,
        "mimic's usage poll got 429 rate_limit_error: Rate limited. Please retry later., request-id req_011CVx, \
         anthropic-organization-id org-1, anthropic-ratelimit-requests-remaining 0, \
         anthropic-ratelimit-requests-reset 2026-11-25T10:05:00Z, retry at 2026-11-25T10:05:00.000Z"
    );
}

#[tokio::test]
async fn a_usage_poll_429_whose_body_is_not_anthropics_error_quotes_the_body() {
    let detail = usage_detail_of(usage_429(
        &json!({"requestId": "req_2", "body": "<html>\n  Too Many Requests\n</html>"}),
    ))
    .await;
    assert_eq!(
        detail,
        "mimic's usage poll got 429: <html> Too Many Requests </html>, request-id req_2, \
         retry at 2026-11-25T10:05:00.000Z"
    );
}

#[tokio::test]
async fn a_usage_poll_429_without_a_refusal_says_only_when_it_retries() {
    for refusal in [Value::Null, json!({})] {
        assert_eq!(
            usage_detail_of(usage_429(&refusal)).await,
            "mimic's usage poll got 429, retry at 2026-11-25T10:05:00.000Z"
        );
    }
}

#[tokio::test]
async fn starts_its_request_cursor_over_when_mimic_restarted() {
    let feed = Feed::answering(json!([]), json!([request(1, 429, Some("a"))]));
    let read = mac_sightings(
        &feed,
        &MacCursors {
            seq: 900.0,
            errors: BTreeMap::new(),
        },
    )
    .await
    .unwrap();
    let MacRead::Ok { sightings, .. } = read else {
        panic!("not read")
    };
    assert_eq!(
        sightings.iter().map(|s| s.source).collect::<Vec<_>>(),
        [Source::MimicRequest]
    );
}

#[tokio::test]
async fn a_failed_read_says_why_and_is_no_missing_mimic() {
    let feed = Feed::failing("mimic read: Mimic unreachable at http://127.0.0.1:9: refused");
    let read = mac_sightings(&feed, &MacCursors::default()).await.unwrap();
    assert_eq!(
        read,
        MacRead::Failed {
            why: "mimic read: Mimic unreachable at http://127.0.0.1:9: refused".to_owned(),
            missing: false
        }
    );
}

#[tokio::test]
async fn an_unconfigured_mimic_is_a_missing_source_not_a_failure() {
    let read = mac_sightings(&Feed::unconfigured(), &MacCursors::default())
        .await
        .unwrap();
    assert_eq!(
        read,
        MacRead::Failed {
            why: "mimic not configured".to_owned(),
            missing: true
        }
    );
    // A Mimic whose control API does not serve `/status` or `/requests`: its 404 is an absent source, never three failed
    // reads and a "Mimic unavailable" notice.
    let why = "mimic read: Mimic at http://127.0.0.1:52403 answered 404 not_found_error: /status";
    let read = mac_sightings(&Feed::not_serving(why), &MacCursors::default())
        .await
        .unwrap();
    assert_eq!(
        read,
        MacRead::Failed {
            why: why.to_owned(),
            missing: true
        }
    );
}

#[tokio::test]
async fn the_http_feed_reads_status_and_requests_with_the_key_and_keeps_only_the_fields_the_watch_reads()
 {
    let fake =
        overlord_testkit::fake_anthropic::FakeAnthropic::start(&overlord_core::Env::for_tests());
    fake.set_status(Some(json!({
        "proxyRunning": true,
        "apiKey": "sk-local-secret",
        "usage": {"accounts": [
            {"key": "k1", "label": "Work", "lastError": null, "token": "t-secret"},
            {"key": "k2", "label": "Home", "lastError": {"status": 429, "at": 1, "retryAt": 2, "token": "t-secret",
             "refusal": {"requestId": "req_9", "errorType": "rate_limit_error", "authorization": "Bearer t-secret"}}},
        ]},
    })));
    fake.set_requests(Some(json!({"requests": [
        {"seq": 1, "at": "2026-12-04T10:00:00.000Z", "route": "/v1/messages", "status": 429, "accountId": "a1",
         "upstreamRequestId": "req_1", "error": "rate_limit_error: slow down", "body": "never relayed"}
    ]})));
    let dir = tempfile::tempdir().unwrap();
    let feed = HttpFeed {
        env: fake.mimic_env(dir.path()),
    };
    let text = feed.read().await.unwrap();
    assert!(
        !text.contains("secret") && !text.contains("never relayed"),
        "{text}"
    );
    let read: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        read["accounts"],
        json!([
            {"key": "k1", "label": "Work", "lastError": null},
            {"key": "k2", "label": "Home", "lastError": {"status": 429, "at": 1, "retryAt": 2, "refusal": {
                "requestId": "req_9", "organizationId": null, "rateLimit": null, "errorType": "rate_limit_error",
                "errorMessage": null, "body": null}}},
        ])
    );
    assert_eq!(read["requests"][0]["accountId"], "a1");
    let asked: Vec<(String, String)> = fake
        .requests()
        .into_iter()
        .map(|r| (r.path, r.headers["authorization"].clone()))
        .collect();
    let bearer = format!("Bearer {}", overlord_testkit::fake_anthropic::CONTROL_TOKEN);
    assert_eq!(
        asked,
        [
            ("/status".to_owned(), bearer.clone()),
            ("/requests?limit=200".to_owned(), bearer)
        ]
    );
}

#[tokio::test]
async fn the_http_feed_says_unconfigured_and_says_why_a_read_failed() {
    let dir = tempfile::tempdir().unwrap();
    let fake =
        overlord_testkit::fake_anthropic::FakeAnthropic::start(&overlord_core::Env::for_tests());
    let env = fake.mimic_env(dir.path());
    let feed = HttpFeed { env: env.clone() };
    assert!(
        matches!(feed.read().await, Err(FeedError::NotServed(why)) if why.starts_with("mimic read: Mimic at ") && why.contains("404")),
        "no /status route"
    );
    fake.set_status(Some(json!({"proxyRunning": true})));
    fake.require_key("not-the-control-token");
    let refused = feed.read().await;
    assert!(
        matches!(&refused, Err(FeedError::Failed(why)) if why.contains("refused the token in control.json") && !why.contains("set the key again")),
        "{refused:?}"
    );
    std::fs::remove_file(
        dir.path()
            .join("Library/Application Support/SherpasProxy/control.json"),
    )
    .unwrap();
    // No control.json: the gateway at mimic.url, with the gateway key.
    fake.require_key(overlord_testkit::fake_anthropic::API_KEY);
    fake.set_requests(Some(json!({"requests": []})));
    assert!(feed.read().await.is_ok());
    let bearer = format!("Bearer {}", overlord_testkit::fake_anthropic::API_KEY);
    let asked: Vec<(String, String)> = fake
        .requests()
        .into_iter()
        .rev()
        .take(2)
        .map(|r| (r.path, r.headers["authorization"].clone()))
        .collect();
    assert_eq!(
        asked,
        [
            ("/requests?limit=200".to_owned(), bearer.clone()),
            ("/status".to_owned(), bearer)
        ]
    );
    // Neither control.json nor mimic.url: no Mimic to read.
    std::fs::remove_file(dir.path().join("overlordd.json")).unwrap();
    assert_eq!(feed.read().await, Err(FeedError::NotConfigured));
}

#[test]
fn a_stored_agent_log_count_is_ignored_and_the_ticket_never_names_an_empty_line() {
    let db = db();
    let insert = |counts: &str| {
        db.conn()
            .execute(
                &format!(
                    "INSERT INTO anthropic_429_episodes (workspace, episode_key, kind, first_ts, last_ts, counts, samples) \
                     VALUES ('{KEY}', 'usage|k{counts}', 'usage', 1.0, 2.0, '{counts}', '[]')"
                ),
                [],
            )
            .unwrap();
    };
    insert(r#"{"agent-log":3,"session":1}"#);
    insert(r#"{"agent-log":3}"#);
    let mut found = pending(&db, KEY).unwrap();
    found.sort_by_key(|e| e.id);
    assert_eq!(found[0].count(Source::Session), 1);
    assert_eq!(found[0].counts.iter().sum::<i64>(), 1);
    assert_eq!(count_words(&found[0]), "session 1");
    assert_eq!(count_words(&found[1]), "none from current sources");
}

// ── the ticket ──────────────────────────────────────────────────────────────────────────────────────────────────────

fn episode(db: &Db) -> Episode {
    record(
        db,
        KEY,
        &[
            Sighting {
                source: Source::Session,
                email: Some("a@x.test".to_owned()),
                detail: "a session's request got 429 (https://api.anthropic.com)".to_owned(),
                ..usage(T0 - 120.0, Some("mimic:acct-a1b2c3d4"))
            },
            usage(T0 - 60.0, Some("mimic:acct-a1b2c3d4")),
        ],
        1800.0,
    )
    .unwrap()
    .remove(0)
}

const NO_MAC: MacState = MacState {
    unavailable: false,
    why: String::new(),
};

#[test]
fn the_ticket_body_carries_the_episode_the_five_evidence_steps_and_the_rule_verbatim() {
    let db = db();
    let body = ticket_body(&episode(&db), &NO_MAC, &vocabulary(&db, KEY).unwrap()).unwrap();
    assert!(body.contains("# Task: why did Anthropic refuse"), "{body}");
    assert!(body.contains("as a note on this task (`subject_note`)"));
    assert!(body.contains("with a\n`QUESTION:` line; never the user."));
    assert!(body.contains("- Account: a@x.test (mimic:acct-a1b2c3d4)"));
    assert!(body.contains("Sightings by source: session 1, mimic-status 1"));
    assert!(body.contains("Check credential refusals first"));
    for step in [
        "1. The 429's response body and every header",
        "2. The token's scope and expiry, and the last successful calls for this account.",
        "3. mimic's logs around the 429.",
        "4. One controlled read-only probe with the stored credential",
        "5. When the body says `rate_limit_error`: whether the limit clears when the polling stops.",
    ] {
        assert!(body.contains(step), "{step}");
    }
    assert!(body.contains("Never just \"it was rate limited\""));
    assert!(!body.contains("mimic source is unavailable"));
    assert!(!body.contains("{{"));
}

#[test]
fn the_ticket_body_says_the_mimic_source_is_unavailable_after_three_failed_reads() {
    let db = db();
    let mac = MacState {
        unavailable: true,
        why: "mimic read exit 255: refused".to_owned(),
    };
    let body = ticket_body(&episode(&db), &mac, &vocabulary(&db, KEY).unwrap()).unwrap();
    assert!(body.contains(
        "The mimic source is unavailable: the last three reads of mimic failed (mimic read exit 255: refused)"
    ));
}

fn catalog() -> Catalog {
    enabled_models(&[
        CatalogEntry {
            thinking: vec![Low, High, Max],
            ..CatalogEntry::new("mimic", "auto")
        },
        CatalogEntry {
            thinking: vec![Low, Max],
            ..CatalogEntry::new("anthropic", "claude-opus-5-5")
        },
    ])
}

/// The swarm a launch acts through: a dispatch check (refused with `refusal` when set), a catalog whose reads it counts,
/// and a dispatch that spawns a session on the ticket's model and records the ticket on it.
#[derive(Debug)]
struct Host<'a> {
    db: &'a Mutex<Db>,
    catalog: Catalog,
    refusal: Option<&'static str>,
    catalog_reads: Mutex<u32>,
    spawned: Mutex<Vec<String>>,
    dispatched: Mutex<Vec<TicketDispatch>>,
}

impl WatchHost for Host<'_> {
    fn catalog(&self) -> BoxFuture<'_, Catalog> {
        *self.catalog_reads.lock().unwrap() += 1;
        let c = self.catalog.clone();
        Box::pin(async move { Ok(c) })
    }

    fn check(&self, _key: &str, _d: &TicketDispatch) -> Result<(), Error> {
        self.refusal.map_or(Ok(()), |why| Err(Error::refused(why)))
    }

    fn dispatch<'a>(&'a self, key: &'a str, d: &'a TicketDispatch) -> BoxFuture<'a, String> {
        Box::pin(async move {
            self.spawned.lock().unwrap().push(d.model.clone());
            self.dispatched.lock().unwrap().push(d.clone());
            let db = self.db.lock().unwrap();
            add_worker(
                &db,
                key,
                NewSession {
                    name: "DebugOne",
                    pane: Some("w9:p1"),
                    model: Some(&d.model),
                    ..NewSession::default()
                },
                T0,
            )?;
            add(
                &db,
                key,
                &NewTicket {
                    slug: &d.slug,
                    title: &d.title,
                    body: "",
                    session: Some("DebugOne"),
                    repo: None,
                    worktree: None,
                    branch: None,
                    opened_by: None,
                },
                T0,
            )?;
            Ok("DebugOne".to_owned())
        })
    }
}

fn host(db: &Mutex<Db>, catalog: Catalog) -> Host<'_> {
    Host {
        db,
        catalog,
        refusal: None,
        catalog_reads: Mutex::new(0),
        spawned: Mutex::new(Vec::new()),
        dispatched: Mutex::new(Vec::new()),
    }
}

async fn launch_now(db: &Mutex<Db>, host: &Host<'_>) -> (Episode, Result<String, Error>) {
    let e = episode(&db.lock().unwrap());
    let launched = launch(
        &LaunchDeps {
            db,
            key: KEY,
            now: T0,
            host,
        },
        &e,
        &NO_MAC,
    )
    .await;
    (e, launched)
}

#[tokio::test]
async fn launch_spawns_a_session_on_the_pinned_model_dispatches_the_ticket_and_settles_the_episode()
{
    let db = Mutex::new(db());
    let host = host(&db, catalog());
    let (e, slug) = launch_now(&db, &host).await;
    let slug = slug.unwrap();
    assert_eq!(*host.spawned.lock().unwrap(), [MODEL]);
    let dispatched = host.dispatched.lock().unwrap().clone();
    assert_eq!(dispatched.len(), 1);
    assert_eq!(dispatched[0].slug, slug);
    assert_eq!(dispatched[0].model, MODEL);
    assert!(slug.starts_with(SLUG_PREFIX));
    assert_eq!(slug, "anthropic-429-20261125-1000-a1b2c3d4");
    let db = db.lock().unwrap();
    assert_eq!(
        dispatched[0].body,
        ticket_body(&e, &NO_MAC, &vocabulary(&db, KEY).unwrap()).unwrap()
    );
    assert!(pending(&db, KEY).unwrap().is_empty());
    assert_eq!(open_ticket(&db, KEY).unwrap().unwrap().slug, slug);
}

#[tokio::test]
async fn launch_spawns_a_session_for_the_ticket_even_with_an_idle_one_already_on_the_model() {
    let db = Mutex::new(db());
    add_worker(
        &db.lock().unwrap(),
        KEY,
        NewSession {
            name: "FlashDebug",
            pane: Some("w2:p1"),
            model: Some(MODEL),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let host = host(&db, catalog());
    launch_now(&db, &host).await.1.unwrap();
    assert_eq!(*host.spawned.lock().unwrap(), [MODEL]);
    assert_eq!(host.dispatched.lock().unwrap()[0].model, MODEL);
}

#[tokio::test]
async fn launch_refuses_before_any_spawn_when_agents_catalog_lacks_the_model() {
    let db = Mutex::new(db());
    let only: Catalog = [("anthropic/claude-opus-5-5".to_owned(), Vec::new())]
        .into_iter()
        .collect();
    let host = host(&db, only);
    let e = launch_now(&db, &host).await.1.unwrap_err();
    assert!(e.message().contains("unknown or disabled model"), "{e}");
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(host.dispatched.lock().unwrap().is_empty());
    assert_eq!(pending(&db.lock().unwrap(), KEY).unwrap().len(), 1);
}

/// A refusal that holds every minute (a workspace with no repository) must cost no agent and no catalog read (an `omp
/// models` process): the pass tries again each minute.
#[tokio::test]
async fn launch_refused_by_its_dispatch_spawns_no_session_and_reads_no_catalog() {
    let db = Mutex::new(db());
    let host = Host {
        refusal: Some("workspace /test/watch429 names no repository"),
        ..host(&db, catalog())
    };
    let e = launch_now(&db, &host).await.1.unwrap_err();
    assert!(e.message().contains("names no repository"), "{e}");
    assert_eq!(*host.catalog_reads.lock().unwrap(), 0);
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(host.dispatched.lock().unwrap().is_empty());
    assert_eq!(pending(&db.lock().unwrap(), KEY).unwrap().len(), 1);
}
