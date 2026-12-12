//! The contract's Overlord side besides the receiver (design spec §3.1, §3.4, §4.1): the settings and their key
//! files, the client over a fake Vigie (bearer, `Vigie-Caller`, timeouts, the 503 words), the forward helper, the
//! outbox and its sender, and `vigie.enabled = off` leaving everything refused or inert.

#![allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "test clocks are whole epoch seconds"
)]

use crate::tests::api_support;

use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;
use std::time::Duration;

use crate::config::daemon::DaemonFile;
use crate::config::settings::{Writer, set_setting, settings};
use crate::vigie::client::{Caller, Request, Timeout, Vigie};
use crate::vigie::config;
use crate::vigie::forward::{forward, strip_tickets};
use crate::vigie::outbox::{self, OutboxLoop, Outcome};
use crate::vigie::sign::WebhookKey;
use api_support::{Fixture, KEY, T0};
use overlord_core::clock::FakeClock;
use overlord_core::http::HttpRoute;
use overlord_core::main_only::main_only;
use overlord_core::state::SECRET_FILES;
use overlord_core::{Clock as _, Error};
use overlord_testkit::fake_origin;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const WEBHOOK_KEY: &str = "c97b2085786b650e0a3b2e39a356402164e9249792cd7709983b9f2a83291598";
const TOKEN: &str = "vigie-service-token-1";

/// A world pointed at `fake`: `vigie.url`, the token and the webhook key set.
fn wired(fixture: &Fixture, fake: &FakeVigie) {
    let file = DaemonFile::of(&fixture.env);
    file.write(config::ENABLED_SETTING, "on").unwrap();
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    config::write_token(&fixture.env, TOKEN).unwrap();
    config::write_webhook_key(&fixture.env, WEBHOOK_KEY).unwrap();
}

fn unavailable(e: &Error) -> &str {
    match e {
        Error::Unavailable(why) => why,
        other => panic!("not Unavailable: {other:?}"),
    }
}

// ── settings ────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn vigie_is_off_unless_the_file_or_the_environment_says_on() {
    let f = Fixture::new();
    assert!(!config::enabled(&f.env).unwrap());
    let from_env = f.env.clone().with(config::ENABLED_SETTING, "on");
    assert!(config::enabled(&from_env).unwrap());
    // The file beats the environment, and is read on every call: no restart.
    let file = DaemonFile::of(&from_env);
    file.write(config::ENABLED_SETTING, "off").unwrap();
    assert!(!config::enabled(&from_env).unwrap());
    file.write(config::ENABLED_SETTING, "on").unwrap();
    assert!(config::enabled(&f.env).unwrap());
    file.write(config::ENABLED_SETTING, "").unwrap();
    assert!(!config::enabled(&f.env).unwrap());
}

#[test]
fn a_value_that_is_neither_on_nor_off_is_refused_naming_it_and_never_read_as_on() {
    let f = Fixture::new();
    for bad in ["On", "yes", "vigie"] {
        DaemonFile::of(&f.env)
            .write(config::ENABLED_SETTING, bad)
            .unwrap();
        let said = config::enabled(&f.env).unwrap_err();
        assert!(
            said.message().contains("on or off") && said.message().contains(bad),
            "{said:?}"
        );
    }
}

#[test]
fn require_enabled_refuses_in_the_words_every_to_do_surface_shares_while_vigie_is_off() {
    let f = Fixture::new();
    let said = config::require_enabled(&f.env).unwrap_err();
    assert!(said.is_refusal(), "{said:?}");
    assert!(said.message().starts_with("to-dos are off"), "{said:?}");
    let said = Vigie::load(&f.env).unwrap_err();
    assert!(said.message().starts_with("to-dos are off"), "{said:?}");
    DaemonFile::of(&f.env)
        .write(config::ENABLED_SETTING, "on")
        .unwrap();
    config::require_enabled(&f.env).unwrap();
}

#[test]
fn vigie_url_is_an_http_address_without_credentials_query_or_trailing_slash() {
    assert_eq!(
        config::normalize_url(" http://localhost:7381/ ").unwrap(),
        "http://localhost:7381"
    );
    assert_eq!(
        config::normalize_url("https://vigie.example.com").unwrap(),
        "https://vigie.example.com"
    );
    for bad in [
        "localhost",
        "ftp://x",
        "http://x?a=1",
        "http://x#f",
        "",
        "http://u:p@x",
        "http://token@x",
    ] {
        let said = config::normalize_url(bad).unwrap_err();
        assert!(
            !said.message().contains("token@") && !said.message().contains("u:p"),
            "{bad}: {said:?}"
        );
    }
    let f = Fixture::new();
    assert_eq!(config::url(&f.env).unwrap(), None);
}

#[test]
fn vigie_home_is_the_oldest_workspace_until_set_and_takes_an_absolute_key() {
    let f = Fixture::new();
    assert_eq!(config::home_setting(&f.env).unwrap(), "");
    assert_eq!(config::home(&f.open_db(), &f.env).unwrap(), KEY);
    DaemonFile::of(&f.env)
        .write(config::HOME_SETTING, "/work/home")
        .unwrap();
    assert_eq!(config::home_setting(&f.env).unwrap(), "/work/home");
    assert_eq!(config::home(&f.open_db(), &f.env).unwrap(), "/work/home");
    assert!(config::check_home("relative").is_err());
    assert!(config::check_home("/with space").is_err());
    assert!(config::check_home("/ok").is_ok());
}

#[test]
fn the_two_key_files_are_written_0600_from_settings_and_never_shown() {
    let f = Fixture::new();
    let db = f.open_db();
    let w = Writer::default();
    let token = set_setting(&db, &f.env, KEY, "vigie.token", "tok-123456\n", T0, &w).unwrap();
    let hook = set_setting(&db, &f.env, KEY, "vigie.webhook-key", WEBHOOK_KEY, T0, &w).unwrap();
    for row in [&token, &hook] {
        assert!(row.secret && row.value.is_none() && row.direct, "{row:?}");
        assert_eq!(
            row.stdin_set.as_deref().unwrap().last().map(String::as_str),
            Some("--stdin")
        );
        assert!(
            !format!("{row:?}").contains("tok-123456") && !format!("{row:?}").contains(WEBHOOK_KEY)
        );
        assert!(row.note.starts_with("Set."), "{}", row.note);
    }
    let state = f.world.state_dir();
    for (name, content) in [
        ("vigie-token", "tok-123456\n"),
        ("vigie-webhook-key", &format!("{WEBHOOK_KEY}\n")),
    ] {
        let path = state.join(name);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        config::token(&f.env).unwrap().as_deref(),
        Some("tok-123456")
    );
    assert!(config::webhook_key(&f.env).unwrap().is_some());
    // Neither lands in overlordd.json.
    let json = std::fs::read_to_string(DaemonFile::of(&f.env).path()).unwrap_or_default();
    assert!(!json.contains("tok-123456") && !json.contains(WEBHOOK_KEY));
}

#[test]
fn a_token_or_key_that_does_not_fit_is_refused_and_nothing_is_written() {
    let f = Fixture::new();
    for bad in ["", "   ", "two words", "tab\tkey"] {
        assert!(config::write_token(&f.env, bad).is_err(), "{bad:?}");
    }
    for bad in [
        "",
        "abc",
        &"a".repeat(63),
        &"g".repeat(64),
        &"a".repeat(66),
        &format!("+{}", "a".repeat(63)),
    ] {
        assert!(config::write_webhook_key(&f.env, bad).is_err(), "{bad:?}");
    }
    assert!(!f.world.state_dir().join("vigie-token").exists());
    assert!(!f.world.state_dir().join("vigie-webhook-key").exists());
}

#[test]
fn a_hand_edited_key_file_is_reported_not_called_unset_and_not_echoed() {
    let f = Fixture::new();
    std::fs::write(
        f.world.state_dir().join("vigie-webhook-key"),
        "not-a-key-at-all\n",
    )
    .unwrap();
    let said = config::webhook_key(&f.env).unwrap_err();
    assert!(
        said.message().contains("does not hold a Vigie webhook key"),
        "{said:?}"
    );
    assert!(!said.message().contains("not-a-key-at-all"));
    let row = config::webhook_key_row(&f.env, KEY);
    assert!(row.note.contains("not usable"), "{}", row.note);
    std::fs::write(f.world.state_dir().join("vigie-token"), "two words\n").unwrap();
    let said = config::token(&f.env).unwrap_err();
    assert!(!said.message().contains("two words"), "{said:?}");
}

#[test]
fn settings_list_the_enabled_switch_and_the_four_vigie_rows() {
    let f = Fixture::new();
    let rows = settings(&f.open_db(), &f.env, KEY).unwrap();
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    for id in [
        "vigie.enabled",
        "vigie.url",
        "vigie.home",
        "vigie.token",
        "vigie.webhook-key",
    ] {
        assert!(ids.contains(&id), "{id} in {ids:?}");
    }
    assert!(!ids.contains(&"todos.backend"), "{ids:?}");
    let enabled = rows.iter().find(|r| r.id == "vigie.enabled").unwrap();
    assert_eq!(enabled.value.as_deref(), Some("off"));
    assert!(enabled.direct && enabled.toggle.is_some(), "{enabled:?}");
    let url = rows.iter().find(|r| r.id == "vigie.url").unwrap();
    assert!(url.direct && url.set.is_some(), "{url:?}");
    let home = rows.iter().find(|r| r.id == "vigie.home").unwrap();
    assert_eq!(home.value.as_deref(), Some(""));
}

#[test]
fn the_enabled_row_turns_vigie_on_and_off_in_the_daemon_file_and_refuses_other_words() {
    let f = Fixture::new();
    let db = f.open_db();
    let w = Writer::default();
    let on = set_setting(&db, &f.env, KEY, "vigie.enabled", "on", T0, &w).unwrap();
    assert_eq!(on.value.as_deref(), Some("on"));
    assert!(config::enabled(&f.env).unwrap());
    let file = std::fs::read_to_string(DaemonFile::of(&f.env).path()).unwrap();
    assert!(file.contains("OVERLORD_VIGIE_ENABLED"), "{file}");
    assert!(set_setting(&db, &f.env, KEY, "vigie.enabled", "vigie", T0, &w).is_err());
    assert!(config::enabled(&f.env).unwrap());
    let off = set_setting(&db, &f.env, KEY, "vigie.enabled", "off", T0, &w).unwrap();
    assert_eq!(off.value.as_deref(), Some("off"));
    assert!(!config::enabled(&f.env).unwrap());
}

#[test]
fn the_url_row_refuses_what_is_no_address_and_keeps_the_file_beside_it() {
    let f = Fixture::new();
    let db = f.open_db();
    DaemonFile::of(&f.env)
        .write("OVERLORD_BACKUP_TARGET", "h:/p")
        .unwrap();
    let w = Writer::default();
    assert!(set_setting(&db, &f.env, KEY, "vigie.url", "localhost", T0, &w).is_err());
    let row = set_setting(
        &db,
        &f.env,
        KEY,
        "vigie.url",
        "http://localhost:7381/",
        T0,
        &w,
    )
    .unwrap();
    assert_eq!(row.value.as_deref(), Some("http://localhost:7381"));
    let file = std::fs::read_to_string(DaemonFile::of(&f.env).path()).unwrap();
    assert!(
        file.contains("OVERLORD_BACKUP_TARGET") && file.contains("OVERLORD_VIGIE_URL"),
        "{file}"
    );
}

#[test]
fn the_vigie_settings_are_the_main_sessions_and_the_keys_are_secret_files() {
    for id in [
        "vigie.url",
        "vigie.home",
        "vigie.token",
        "vigie.webhook-key",
    ] {
        assert!(main_only(id).is_some(), "{id}");
    }
    assert!(SECRET_FILES.contains(&"vigie-token") && SECRET_FILES.contains(&"vigie-webhook-key"));
}

// ── the client ──────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn the_timeout_classes_are_the_contracts_table() {
    let secs = |t: Timeout| t.duration().as_secs();
    assert_eq!(
        [
            Timeout::Read,
            Timeout::Mutation,
            Timeout::Model,
            Timeout::Verb,
            Timeout::Bulk,
        ]
        .map(secs),
        [10, 30, 210, 60, 60]
    );
}

#[test]
fn a_caller_is_named_as_vigie_reads_it() {
    assert_eq!(Caller::User.header(), "loup");
    assert_eq!(Caller::Service.header(), "service");
    assert_eq!(
        Caller::Main {
            workspace: "/perso/overlord".into()
        }
        .header(),
        "main@/perso/overlord"
    );
    assert_eq!(
        Caller::Session {
            name: "Ann".into(),
            workspace: "/w".into()
        }
        .header(),
        "session:Ann@/w"
    );
}

#[tokio::test]
async fn a_call_carries_the_bearer_the_caller_the_query_and_the_body_and_any_answer_comes_back_as_it_is()
 {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    fake.require_token(TOKEN);
    fake.route("GET", "/v1/todos", Answer::json(200, &json!({"todos": []})));
    fake.route(
        "POST",
        "/v1/todos/a1/state",
        Answer::json(409, &json!({"error": "refused in the CLI's words"})),
    );
    let vigie = Vigie::load(&f.env).unwrap();
    let read = Request {
        query: &[("viewer", "/perso/overlord"), ("q", "a b&c")],
        ..Request::get("/todos")
    };
    let answer = vigie.send(&read).await.unwrap();
    assert_eq!(
        (answer.status, answer.body.as_str()),
        (200, "{\"todos\":[]}")
    );
    let caller = Caller::Main {
        workspace: "/perso/overlord".into(),
    };
    let write = Request {
        body: Some("{\"state\":\"done\"}".to_owned()),
        caller: Some(&caller),
        ..Request::new("POST", "/todos/a1/state", Timeout::Mutation)
    };
    let answer = vigie.send(&write).await.unwrap();
    assert_eq!(
        (answer.status, answer.body.as_str()),
        (409, "{\"error\":\"refused in the CLI's words\"}")
    );
    let [first, second] = fake.requests().try_into().unwrap();
    assert_eq!(
        first.header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(first.header("vigie-caller"), None);
    assert_eq!(
        first.query_pairs(),
        [
            ("viewer".to_owned(), "/perso/overlord".to_owned()),
            ("q".to_owned(), "a b&c".to_owned())
        ]
    );
    assert_eq!(second.header("vigie-caller"), Some("main@/perso/overlord"));
    assert_eq!(second.header("content-type"), Some("application/json"));
    assert_eq!(second.json(), json!({"state": "done"}));
    // A wrong token is Vigie's 401, passed on.
    let other = Vigie::new(&f.env, fake.url(), "wrong".to_owned()).unwrap();
    assert_eq!(
        other.send(&Request::get("/todos")).await.unwrap().status,
        401
    );
}

#[tokio::test]
async fn vigie_not_answering_is_503_in_the_contracts_words() {
    let f = Fixture::new();
    let closed = {
        let closed = fake_origin();
        f.env.http_routes().serve(&closed, HttpRoute::Refused);
        closed
    };
    let vigie = Vigie::new(&f.env, closed.clone(), TOKEN.to_owned()).unwrap();
    let said = vigie.send(&Request::get("/todos")).await.unwrap_err();
    assert!(
        unavailable(&said).starts_with(&format!("Vigie unreachable at {closed}: ")),
        "{said:?}"
    );
    assert!(
        !unavailable(&said).contains("error sending request"),
        "{said:?}"
    );

    let fake = FakeVigie::start(&f.env);
    fake.route(
        "GET",
        "/v1/slow",
        Answer::ok().delayed(Duration::from_secs(5)),
    );
    let vigie = Vigie::new(&f.env, fake.url(), TOKEN.to_owned())
        .unwrap()
        .capped(Duration::from_millis(150));
    let said = vigie.send(&Request::get("/slow")).await.unwrap_err();
    assert_eq!(
        unavailable(&said),
        format!(
            "Vigie unreachable at {}: no answer within 0.15 s",
            fake.url()
        )
    );
}

#[test]
fn vigie_unset_is_a_503_that_says_what_is_missing() {
    let f = Fixture::new();
    DaemonFile::of(&f.env)
        .write(config::ENABLED_SETTING, "on")
        .unwrap();
    let said = Vigie::load(&f.env).unwrap_err();
    assert_eq!(
        unavailable(&said),
        "Vigie is not configured: vigie.url is not set"
    );
    DaemonFile::of(&f.env)
        .write(config::URL_SETTING, "http://127.0.0.1:1")
        .unwrap();
    let said = Vigie::load(&f.env).unwrap_err();
    assert_eq!(
        unavailable(&said),
        "Vigie is not configured: vigie.token is not set"
    );
}

// ── forward ─────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn tickets_are_removed_at_every_depth_and_nothing_else() {
    let mut value = json!({
        "todos": [{"id": "a", "tickets": [{"slug": "s"}], "subjects": ["s"]}, {"id": "b"}],
        "tickets": [],
        "total": 2
    });
    strip_tickets(&mut value);
    assert_eq!(
        value,
        json!({"todos": [{"id": "a", "subjects": ["s"]}, {"id": "b"}], "total": 2})
    );
}

#[tokio::test]
async fn forward_passes_status_and_body_through_and_removes_tickets_when_asked() {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    let todo = json!({"id": "a1", "tickets": [{"workspace": "/w", "slug": "s", "closed": false}], "subjects": ["s"]});
    fake.route("GET", "/v1/todos/a1", Answer::json(200, &todo));
    fake.route(
        "GET",
        "/v1/todos/missing",
        Answer::json(404, &json!({"error": "no such todo", "tickets": 1})),
    );
    fake.route("GET", "/v1/todos/ids", Answer::text(200, "[ \"a1\" ]"));
    let read = |path| Request::get(path);
    let stripped = forward(&f.env, &read("/todos/a1"), true).await.unwrap();
    assert_eq!(stripped.status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&stripped.body).unwrap(),
        json!({"id": "a1", "subjects": ["s"]})
    );
    let kept = forward(&f.env, &read("/todos/a1"), false).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&kept.body).unwrap(), todo);
    // An error is Vigie's, byte for byte.
    let missing = forward(&f.env, &read("/todos/missing"), true)
        .await
        .unwrap();
    assert_eq!(
        (missing.status, missing.body.as_str()),
        (404, "{\"error\":\"no such todo\",\"tickets\":1}")
    );
    let ids = forward(&f.env, &read("/todos/ids"), false).await.unwrap();
    assert_eq!(ids.body, "[ \"a1\" ]");
    let reply = missing.into_reply().unwrap();
    assert_eq!(reply.response.status().as_u16(), 404);
    assert_eq!(reply.response.headers()["content-type"], "application/json");
    let silent = Fixture::new();
    DaemonFile::of(&silent.env)
        .write(config::ENABLED_SETTING, "on")
        .unwrap();
    let down = forward(&silent.env, &read("/todos/a1"), true)
        .await
        .unwrap_err();
    assert!(matches!(down, Error::Unavailable(_)));
}

// ── off is inert ────────────────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn while_vigie_is_off_the_to_do_routes_refuse_the_settings_page_stands_and_nothing_reaches_vigie()
 {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    DaemonFile::of(&f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    let app = api_support::app(f.deps());
    for path in ["/api/todos", "/api/todos/ids"] {
        let refused = api_support::get(&app, &format!("{path}?project={KEY}")).await;
        assert_eq!(refused.status, 409, "{path}: {}", refused.text);
        assert!(
            refused.error().starts_with("to-dos are off"),
            "{path}: {}",
            refused.text
        );
    }
    let settings = api_support::get(&app, &format!("/api/settings?project={KEY}")).await;
    assert_eq!(settings.status, 200);
    // And the sender, with an event queued, sends nothing.
    queue(&f, T0, "ping", &json!({}), None);
    let sender = OutboxLoop::new(f.open_db(), f.env.clone(), Arc::new(FakeClock::new(T0)));
    assert_eq!(sender.run_once().await.unwrap(), 0);
    assert_eq!(fake.requests().len(), 0, "{:?}", fake.requests());
}

// ── the outbox ──────────────────────────────────────────────────────────────────────────────────────────────────────

fn delivered(f: &Fixture, id: &str) -> (Option<f64>, i64, Option<i64>, Option<String>, f64) {
    f.open_db()
        .conn()
        .query_row(
            "SELECT delivered_ts, attempts, last_status, last_error, next_ts FROM vigie_outbox WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
}

fn queue(f: &Fixture, now: f64, kind: &str, data: &Value, key: Option<&str>) -> String {
    outbox::enqueue(f.open_db().conn(), now, kind, data, key).unwrap()
}

fn sender(f: &Fixture, clock: &Arc<FakeClock>) -> OutboxLoop {
    OutboxLoop::new(f.open_db(), f.env.clone(), clock.clone()).capped(Duration::from_secs(2))
}

#[test]
fn a_ulid_is_26_crockford_characters_sortable_by_time() {
    assert_eq!(outbox::ulid(0.0, &[0; 10]), "0".repeat(26));
    assert_eq!(
        outbox::ulid(0.001, &[0; 10]),
        format!("{}1{}", "0".repeat(9), "0".repeat(16))
    );
    assert_eq!(
        outbox::ulid(0.0, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 31]),
        format!("{}Z", "0".repeat(25))
    );
    let (a, b) = (outbox::ulid(T0, &[9; 10]), outbox::ulid(T0 + 1.0, &[0; 10]));
    assert!(a < b);
    let id = outbox::new_id(T0).unwrap();
    assert_eq!(id.len(), 26);
    assert!(
        id.bytes()
            .all(|c| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&c)),
        "{id}"
    );
}

#[test]
fn the_backoff_doubles_from_one_second_to_five_minutes_without_end() {
    let waits: Vec<f64> = (1..=12).map(outbox::backoff).collect();
    assert_eq!(
        waits,
        [
            1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 300.0, 300.0, 300.0
        ]
    );
    assert_eq!(outbox::backoff(10_000), 300.0);
}

#[tokio::test]
async fn events_go_out_signed_oldest_first_and_are_marked_delivered() {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    fake.require_token(TOKEN);
    fake.route(
        "POST",
        "/v1/events",
        Answer::json(200, &json!({"ok": true})),
    );
    let second = queue(
        &f,
        T0 - 1.0,
        "scouts.paused",
        &json!({"reason": "section", "paused": true}),
        None,
    );
    let first = queue(&f, T0 - 5.0, "ping", &json!({}), None);
    let clock = Arc::new(FakeClock::new(T0));
    let sender = sender(&f, &clock);
    assert_eq!(sender.run_once().await.unwrap(), 2);
    let sent = fake.requests_to("POST", "/v1/events");
    let ids: Vec<&str> = sent
        .iter()
        .map(|r| r.header("vigie-event-id").unwrap())
        .collect();
    assert_eq!(ids, [first.as_str(), second.as_str()]);
    let key = WebhookKey::parse(WEBHOOK_KEY).unwrap();
    for request in &sent {
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(request.header("vigie-caller"), Some("service"));
        let ts: i64 = request.header("vigie-timestamp").unwrap().parse().unwrap();
        assert_eq!(ts, T0 as i64);
        key.verify(
            T0,
            ts,
            request.header("vigie-event-id").unwrap(),
            request.body.as_bytes(),
            request.header("vigie-signature").unwrap(),
        )
        .unwrap();
        let body = request.json();
        assert_eq!(body["id"], request.header("vigie-event-id").unwrap());
    }
    assert_eq!(
        sent[1].json(),
        json!({"id": second, "type": "scouts.paused", "ts": T0 - 1.0, "data": {"reason": "section", "paused": true}})
    );
    for id in [&first, &second] {
        let (delivered_ts, attempts, status, error, _) = delivered(&f, id);
        assert_eq!(
            (delivered_ts, attempts, status, error),
            (Some(T0), 1, Some(200), None)
        );
    }
    assert_eq!(sender.run_once().await.unwrap(), 0);
    assert_eq!(fake.requests().len(), 2);
}

#[tokio::test]
async fn a_failed_send_retries_after_one_second_then_two_then_four_and_a_day_later_is_still_signed_fresh()
 {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    fake.route(
        "POST",
        "/v1/events",
        Answer::json(503, &json!({"error": "down"})),
    );
    let id = queue(&f, T0, "ping", &json!({}), None);
    let clock = Arc::new(FakeClock::new(T0));
    let sender = sender(&f, &clock);
    let mut at = T0;
    for (n, wait) in [(1, 1.0), (2, 2.0), (3, 4.0)] {
        assert_eq!(sender.run_once().await.unwrap(), 1, "attempt {n}");
        let (delivered_ts, attempts, status, error, next) = delivered(&f, &id);
        assert_eq!((delivered_ts, attempts, status), (None, n, Some(503)));
        assert!(error.unwrap().starts_with("HTTP 503"));
        assert!((next - (at + wait)).abs() < 1e-6, "{next} {at} {wait}");
        // Not due yet: nothing is sent.
        assert_eq!(sender.run_once().await.unwrap(), 0);
        clock.advance(Duration::from_secs_f64(wait));
        at += wait;
    }
    assert_eq!(fake.requests().len(), 3);
    // Vigie is back a day later: the same event goes out with a timestamp of that day.
    clock.advance(Duration::from_hours(24));
    fake.push("POST", "/v1/events", Answer::ok());
    assert_eq!(sender.run_once().await.unwrap(), 1);
    let last = fake.requests().pop().unwrap();
    let now = clock.now();
    WebhookKey::parse(WEBHOOK_KEY)
        .unwrap()
        .verify(
            now,
            last.header("vigie-timestamp").unwrap().parse().unwrap(),
            &id,
            last.body.as_bytes(),
            last.header("vigie-signature").unwrap(),
        )
        .unwrap();
    assert_eq!(delivered(&f, &id).1, 4);
    assert!(delivered(&f, &id).0.is_some());
}

#[tokio::test]
async fn vigie_not_answering_retries_and_names_why() {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    let closed = {
        let closed = fake_origin();
        f.env.http_routes().serve(&closed, HttpRoute::Refused);
        closed
    };
    DaemonFile::of(&f.env)
        .write(config::URL_SETTING, &closed)
        .unwrap();
    let id = queue(&f, T0, "ping", &json!({}), None);
    let clock = Arc::new(FakeClock::new(T0));
    assert_eq!(sender(&f, &clock).run_once().await.unwrap(), 1);
    let (delivered_ts, attempts, status, error, next) = delivered(&f, &id);
    assert_eq!((delivered_ts, attempts, status), (None, 1, None));
    assert!(
        error
            .unwrap()
            .starts_with(&format!("Vigie unreachable at {closed}: "))
    );
    assert!((next - (T0 + 1.0)).abs() < 1e-6);
    assert_eq!(fake.requests().len(), 0);
}

#[tokio::test]
async fn a_401_a_408_and_a_429_retry_and_every_other_4xx_is_permanent_and_never_dropped() {
    let cases = [
        (401, false),
        (408, false),
        (429, false),
        (500, false),
        (400, true),
        (404, true),
        (422, true),
    ];
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    // One event per status, queued in order: the fake answers them in the order they are sent.
    let mut ids = Vec::new();
    for (n, (status, _)) in cases.iter().enumerate() {
        fake.push(
            "POST",
            "/v1/events",
            Answer::json(*status, &json!({"error": "no"})),
        );
        ids.push(queue(
            &f,
            T0 - 100.0 + f64::from(u8::try_from(n).unwrap()),
            "ticket.closed",
            &json!({"workspace": "/w"}),
            None,
        ));
    }
    let clock = Arc::new(FakeClock::new(T0));
    let sender = sender(&f, &clock);
    assert_eq!(sender.run_once().await.unwrap(), 7);
    // An hour later only what is not permanent is sent again, and Vigie takes it.
    clock.advance(Duration::from_hours(1));
    fake.route("POST", "/v1/events", Answer::ok());
    assert_eq!(sender.run_once().await.unwrap(), 4);
    for ((status, permanent), id) in cases.iter().zip(&ids) {
        let (delivered_ts, attempts, last, error, _) = delivered(&f, id);
        if *permanent {
            assert_eq!(
                (delivered_ts, attempts, last),
                (None, 1, Some(i64::from(*status))),
                "{status}"
            );
            assert!(error.unwrap().contains("\"error\":\"no\""), "{status}");
        } else {
            assert_eq!((attempts, last), (2, Some(200)), "{status}");
            assert!(delivered_ts.is_some(), "{status}");
        }
    }
    let stats = outbox::stats(f.open_db().conn()).unwrap();
    assert_eq!((stats.pending, stats.stuck), (3, 3));
    assert_eq!(fake.requests().len(), 11);
    // Fixed on Vigie's side: a stuck event is due again, and goes; a delivered one is no stuck event.
    assert!(outbox::retry(f.open_db().conn(), &ids[4], clock.now()).unwrap());
    assert!(!outbox::retry(f.open_db().conn(), &ids[0], clock.now()).unwrap());
    assert_eq!(sender.run_once().await.unwrap(), 1);
    assert!(delivered(&f, &ids[4]).0.is_some());
    assert_eq!(outbox::stats(f.open_db().conn()).unwrap().stuck, 2);
}

#[tokio::test]
async fn a_permanently_refused_event_does_not_hold_back_the_ones_after_it() {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    wired(&f, &fake);
    fake.push(
        "POST",
        "/v1/events",
        Answer::json(400, &json!({"error": "unparseable"})),
    );
    fake.route("POST", "/v1/events", Answer::ok());
    let bad = queue(&f, T0 - 2.0, "ticket.opened", &json!({}), None);
    let good = queue(&f, T0 - 1.0, "ping", &json!({}), None);
    let clock = Arc::new(FakeClock::new(T0));
    assert_eq!(sender(&f, &clock).run_once().await.unwrap(), 2);
    assert!(delivered(&f, &bad).0.is_none() && delivered(&f, &good).0.is_some());
}

#[tokio::test]
async fn without_vigie_set_up_events_wait_untouched() {
    let f = Fixture::new();
    let id = queue(&f, T0, "ping", &json!({}), None);
    let clock = Arc::new(FakeClock::new(T0));
    // Off: nothing is tried.
    assert_eq!(sender(&f, &clock).run_once().await.unwrap(), 0);
    assert_eq!(delivered(&f, &id), (None, 0, None, None, T0));
    DaemonFile::of(&f.env)
        .write(config::ENABLED_SETTING, "on")
        .unwrap();
    let said = sender(&f, &clock).run_once().await.unwrap_err();
    assert!(matches!(said, Error::Unavailable(_)), "{said:?}");
    assert_eq!(delivered(&f, &id), (None, 0, None, None, T0));
    // A url and a token but no webhook key: still nothing sent, nothing recorded.
    let fake = FakeVigie::start(&f.env);
    DaemonFile::of(&f.env)
        .write(config::URL_SETTING, &fake.url())
        .unwrap();
    config::write_token(&f.env, TOKEN).unwrap();
    let said = sender(&f, &clock).run_once().await.unwrap_err();
    assert!(said.message().contains("vigie.webhook-key"), "{said:?}");
    assert_eq!(fake.requests().len(), 0);
    assert_eq!(delivered(&f, &id).1, 0);
}

#[test]
fn a_coalesced_event_replaces_the_undelivered_one_with_its_key_and_only_that() {
    let f = Fixture::new();
    let db = f.open_db();
    let conn = db.conn();
    let old = outbox::enqueue(conn, T0, "scouts.paused", &json!({"n": 1}), Some("pause")).unwrap();
    let other = outbox::enqueue(conn, T0, "ping", &json!({}), None).unwrap();
    let new = outbox::enqueue(
        conn,
        T0 + 1.0,
        "scouts.paused",
        &json!({"n": 2}),
        Some("pause"),
    )
    .unwrap();
    let ids: Vec<String> = conn
        .prepare("SELECT id FROM vigie_outbox ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        !ids.contains(&old) && ids.contains(&other) && ids.contains(&new),
        "{ids:?}"
    );
    // A delivered one is history, kept.
    conn.execute(
        "UPDATE vigie_outbox SET delivered_ts=? WHERE id=?",
        rusqlite::params![T0, new],
    )
    .unwrap();
    outbox::enqueue(
        conn,
        T0 + 2.0,
        "scouts.paused",
        &json!({"n": 3}),
        Some("pause"),
    )
    .unwrap();
    let count: i64 = conn
        .query_row("SELECT count(*) FROM vigie_outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 3);
}

#[test]
fn an_answer_is_classified_by_its_status() {
    use crate::vigie::client::Answer as Got;
    let got = |status: u16| {
        outbox::classify(Ok(Got {
            status,
            body: "x".repeat(1000),
        }))
    };
    assert_eq!(got(204), Outcome::Delivered { status: 204 });
    assert!(matches!(
        got(302),
        Outcome::Retry {
            status: Some(302),
            ..
        }
    ));
    let Outcome::Permanent { error, .. } = got(400) else {
        panic!()
    };
    assert_eq!(error.len(), "HTTP 400: ".len() + 300);
    assert!(matches!(
        outbox::classify(Err(Error::Unavailable("down".into()))),
        Outcome::Retry { status: None, .. }
    ));
}
