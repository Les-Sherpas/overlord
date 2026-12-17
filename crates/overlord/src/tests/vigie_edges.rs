//! The refusals and fallbacks of `crate::vigie` that the larger suites do not reach: the settings' wrong values, what
//! Vigie's failed answers become, the merged settings page when Vigie is silent or odd, the outbox's classes and cap,
//! the link reconcile against a failing Vigie, and the secrets never printed.

use crate::tests::api_support::{KEY, T0};
use crate::tests::vigie_verbs::{Who, World};
use crate::vigie::client::VIGIE_USER_CALLER;

use std::time::Duration;

use crate::caller::Principal;
use crate::config::row::{Applies, Control, Section, Setting, SettingRow};
use crate::vigie::client::{Answer as Reply, Caller, Request, Vigie};
use crate::vigie::config;
use crate::vigie::forward::Forwarded;
use crate::vigie::{merge, outbox, reconcile, verbs};
use overlord_core::Error;
use overlord_testkit::fake_vigie::Answer;
use serde_json::json;

#[test]
fn an_address_with_an_at_sign_is_never_echoed_in_the_refusal() {
    let leaky = config::normalize_url("tok@en://nope").unwrap_err();
    assert!(leaky.message().ends_with("not that"), "{}", leaky.message());
    assert!(!leaky.message().contains("tok"));
    let plain = config::normalize_url("ftp://x").unwrap_err();
    assert!(
        plain.message().ends_with("not 'ftp://x'"),
        "{}",
        plain.message()
    );
    let userinfo = config::normalize_url("https://user:secret@vigie.test").unwrap_err();
    assert!(userinfo.message().contains("no username or password"));
    assert!(!userinfo.message().contains("secret"));
}

#[tokio::test]
async fn a_token_file_that_cannot_be_read_is_an_error_naming_it_not_an_absent_token() {
    let w = World::new();
    let file = config::token_file(&w.f.env).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let error = config::token(&w.f.env).unwrap_err();
    assert!(
        error.message().starts_with(&format!(
            "the Vigie token cannot be read ({}): ",
            file.display()
        )),
        "{}",
        error.message()
    );
}

#[tokio::test]
async fn the_secrets_never_appear_in_a_debug_print() {
    let w = World::new();
    let vigie = Vigie::load(&w.f.env).unwrap();
    let shown = format!("{vigie:?}");
    assert!(shown.contains(&w.fake.url()), "{shown}");
    assert!(!shown.contains("vigie-service-token-3"), "{shown}");
    let key = "c97b2085786b650e0a3b2e39a356402164e9249792cd7709983b9f2a83291598";
    let parsed = crate::vigie::sign::WebhookKey::parse(key).unwrap();
    assert_eq!(format!("{parsed:?}"), "WebhookKey(…)");
}

#[tokio::test]
async fn a_body_that_is_not_utf8_reaches_the_caller_with_replacement_characters() {
    let w = World::new();
    w.fake.route(
        "GET",
        "/v1/health",
        Answer::bytes(
            200,
            "application/octet-stream",
            vec![b'o', b'k', 0xff, b'!'],
        ),
    );
    let vigie = Vigie::load(&w.f.env).unwrap();
    let answer = vigie.send(&Request::get("/health")).await.unwrap();
    assert_eq!(
        answer,
        Reply {
            status: 200,
            body: "ok\u{fffd}!".to_owned()
        }
    );
}

#[test]
fn a_status_no_http_response_can_carry_is_an_internal_error_not_a_panic() {
    let odd = Forwarded {
        status: 42,
        body: String::new(),
    };
    let refused = odd.into_reply().unwrap_err();
    assert!(
        matches!(&refused, crate::api::http::ApiError::Core(e) if e.message() == "Vigie answered status 42"),
        "{refused:?}"
    );
}

#[tokio::test]
async fn what_vigie_answers_when_it_took_nothing_becomes_the_refusal_its_status_names() {
    let said = |status: u16, body: &str| {
        verbs::failure(&Forwarded {
            status,
            body: body.to_owned(),
        })
    };
    assert_eq!(
        said(404, r#"{"error":"no such to-do"}"#),
        Error::NotFound("no such to-do".to_owned())
    );
    assert_eq!(
        said(409, r#"{"error":"already closed"}"#),
        Error::refused("already closed")
    );
    assert_eq!(said(400, "  plain words \n"), Error::refused("plain words"));
    assert_eq!(
        said(503, r#"{"error":"starting"}"#),
        Error::Unavailable("starting".to_owned())
    );
    assert_eq!(
        said(500, r#"{"error":"boom"}"#),
        Error::internal("Vigie answered 500: boom")
    );
    assert_eq!(
        said(502, "<html>bad gateway</html>"),
        Error::internal("Vigie answered 502: <html>bad gateway</html>")
    );
}

#[tokio::test]
async fn a_caller_is_the_principal_it_proves_and_a_claimed_session_is_refused() {
    let w = World::new();
    let db = w.f.open_db();
    let header = |env: &overlord_core::Env, principal: Option<Principal>| {
        verbs::caller_of(env, &db, principal.as_ref()).map(|c| c.header())
    };
    let session = |name: &str| Principal::Session {
        name: name.to_owned(),
        workspace: KEY.to_owned(),
    };
    let env = &w.f.env;
    assert_eq!(
        header(env, Some(session("Lead"))).unwrap(),
        format!("main@{KEY}")
    );
    assert_eq!(
        header(env, Some(session("Ann"))).unwrap(),
        format!("session:Ann@{KEY}")
    );
    assert_eq!(
        header(env, Some(Principal::User)).unwrap(),
        VIGIE_USER_CALLER
    );
    assert_eq!(header(env, Some(Principal::System)).unwrap(), "service");
    assert_eq!(header(env, None).unwrap(), VIGIE_USER_CALLER);
    let claimed = env.clone().with("OVERLORD_SESSION", " Ann ");
    let error = header(&claimed, None).unwrap_err();
    assert_eq!(
        error.message(),
        "Ann is not proven here: a session's verbs run through overlordd, with the token its spawn gave it (OVERLORD_TOKEN)"
    );
    assert_eq!(
        header(&claimed, Some(Principal::User)).unwrap(),
        VIGIE_USER_CALLER
    );
}

#[tokio::test]
async fn a_verb_answer_without_an_exit_code_is_an_error_and_not_a_success() {
    let w = World::new();
    w.fake.route(
        "POST",
        "/v1/verb",
        Answer::json(200, &json!({"stdout": "done", "stderr": ""})),
    );
    let ran = w.run(Who::User, &["todo", "list", "--project", KEY]).await;
    assert_ne!(ran.code, 0, "{ran:?}");
    assert!(
        ran.err.contains("Vigie's verb answer carries no exit code")
            || ran.out.contains("Vigie's verb answer carries no exit code"),
        "{ran:?}"
    );
}

#[tokio::test]
async fn schedules_and_ids_tell_a_silent_vigie_from_a_wrong_one() {
    let w = World::new();
    let env = &w.f.env;
    let caller = Caller::User;

    w.fake.route(
        "GET",
        "/v1/schedules",
        Answer::json(200, &json!({"not": "a list"})),
    );
    assert_eq!(
        verbs::schedules(env, &caller).await,
        Err(Error::internal("Vigie's schedules are not a list"))
    );
    w.fake.route(
        "GET",
        "/v1/schedules",
        Answer::json(
            200,
            &json!([{"name": "scout-scan:slack", "schedule": "*/5 * * * *", "action": "scout.scan",
                     "args": {"source": "slack"}, "enabled": true}, {"name": "broken"}]),
        ),
    );
    // A row that does not fit the contract is left out.
    let rows = verbs::schedules(env, &caller).await.unwrap().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "scout-scan:slack");
    assert_eq!(rows[0].next_run, None);
    w.fake
        .route("GET", "/v1/schedules", Answer::text(503, "starting"));
    assert_eq!(verbs::schedules(env, &caller).await.unwrap(), None);
    w.fake
        .route("GET", "/v1/schedules", Answer::text(500, "boom"));
    assert_eq!(
        verbs::schedules(env, &caller).await,
        Err(Error::internal("Vigie answered 500: boom"))
    );

    w.fake.route("GET", "/v1/ids/a1", Answer::text(404, "{}"));
    assert_eq!(verbs::ids(env, &caller, "a1").await.unwrap(), None);
    w.fake.route(
        "GET",
        "/v1/ids/a1",
        Answer::json(200, &json!({"kind": "todo"})),
    );
    assert_eq!(
        verbs::ids(env, &caller, "a1").await,
        Err(Error::internal("Vigie's ids are not a list"))
    );
    w.fake.route(
        "GET",
        "/v1/ids/a1",
        Answer::json(200, &json!([{"kind": "todo", "id": "a1"}])),
    );
    assert_eq!(
        verbs::ids(env, &caller, "a1").await.unwrap(),
        Some(vec![json!({"kind": "todo", "id": "a1"})])
    );
    w.fake.route(
        "GET",
        "/v1/ids/a1",
        Answer::json(500, &json!({"error": "db"})),
    );
    assert_eq!(
        verbs::ids(env, &caller, "a1").await,
        Err(Error::internal("Vigie answered 500: db"))
    );
}

#[tokio::test]
async fn overlord_id_stops_on_a_vigie_that_answers_with_a_failure() {
    let w = World::new();
    w.fake.route(
        "GET",
        "/v1/ids/zz9",
        Answer::json(500, &json!({"error": "db"})),
    );
    let ran = w
        .run(Who::User, &["id", "--id", "zz9", "--project", KEY])
        .await;
    assert_ne!(ran.code, 0, "{ran:?}");
    assert!(ran.err.contains("Vigie answered 500: db"), "{ran:?}");
}

fn setting_row(id: &str, note: &str, warning: Option<&str>) -> SettingRow {
    SettingRow {
        row: Setting {
            note: note.to_owned(),
            warning: warning.map(str::to_owned),
            ..Setting::new(
                id,
                Section::Integrations,
                id,
                Applies::Live,
                Control::text(),
            )
        },
        changed: false,
        visible: true,
    }
}

fn url_row(note: Option<&str>, warning: Option<&str>) -> Vec<SettingRow> {
    vec![
        setting_row("mimic.url", "", None),
        setting_row("vigie.url", note.unwrap_or_default(), warning),
    ]
}

/// One scout row as Vigie reports it, its run never started.
fn scout(source: &str, scan_end_ts: Option<&str>) -> merge::ScoutItem {
    merge::ScoutItem {
        source: source.to_owned(),
        next_scan: None,
        run: crate::cron::run::RunView {
            at: None,
            detail: None,
            phase: crate::cron::run::RunPhase::Never,
        },
        scan_start_iso: None,
        scan_end_iso: scan_end_ts.map(str::to_owned),
    }
}

#[test]
fn the_url_row_carries_vigie_s_health_and_leads_its_warning_with_what_is_wrong() {
    let found = merge::Health {
        health: Ok(
            json!({"version": "0.2.0", "scheduler": "running", "now": T0 + 90.0,
            "outbox": {"pending": 4, "stuck": 1}}),
        ),
        scouts: Some(vec![
            scout("slack", Some("2026-12-06T10:00:00Z")),
            scout("gmail-work", None),
        ]),
    };
    let mut rows = url_row(Some("Where Vigie answers."), Some("Standing warning"));
    merge::health_row(&mut rows, &found, T0);
    assert_eq!(
        rows[0],
        setting_row("mimic.url", "", None),
        "the other rows stay as they are"
    );
    assert_eq!(
        rows[1].row.note,
        "Where Vigie answers. Vigie 0.2.0, scheduler running. Outbox: 4 pending, 1 stuck. Last scans: slack 2026-12-06T10:00:00Z, gmail-work never."
    );
    assert_eq!(
        rows[1].row.warning.as_deref(),
        Some("1 event stuck; Vigie clock off by 90s. Standing warning")
    );

    let found = merge::Health {
        health: Ok(json!({"outbox": {"stuck": 3}, "now": T0 + 10.0})),
        scouts: Some(Vec::new()),
    };
    let mut rows = url_row(None, None);
    merge::health_row(&mut rows, &found, T0);
    assert_eq!(
        rows[1].row.note,
        "Vigie ?, scheduler ?. Outbox: 0 pending, 3 stuck."
    );
    assert_eq!(
        rows[1].row.warning.as_deref(),
        Some("3 events stuck"),
        "ten seconds of skew is not worth a word"
    );
}

#[test]
fn a_silent_vigie_is_the_url_row_s_warning_and_no_note() {
    let found = merge::Health {
        health: Err("Vigie unreachable at http://x: refused".to_owned()),
        scouts: None,
    };
    let mut rows = url_row(None, Some("Standing"));
    merge::health_row(&mut rows, &found, T0);
    assert_eq!(rows[1].row.note, "");
    assert_eq!(
        rows[1].row.warning.as_deref(),
        Some("Vigie unreachable at http://x: refused. Standing")
    );

    let mut without_row = vec![setting_row("mimic.url", "", None)];
    merge::health_row(&mut without_row, &found, T0);
    assert_eq!(without_row, vec![setting_row("mimic.url", "", None)]);
}

#[tokio::test]
async fn vigie_s_scouts_are_read_only_when_it_answers_a_list() {
    let w = World::new();
    let env = &w.f.env;
    w.fake
        .route("GET", "/v1/scouts", Answer::json(200, &json!({"slack": 1})));
    assert_eq!(merge::scouts(env).await, None);
    w.fake.route("GET", "/v1/scouts", Answer::text(200, "nope"));
    assert_eq!(merge::scouts(env).await, None);
    w.fake.route("GET", "/v1/scouts", Answer::text(500, "boom"));
    assert_eq!(merge::scouts(env).await, None);
    w.fake.route(
        "GET",
        "/v1/scouts",
        Answer::json(
            200,
            &json!([{"source": "slack", "run": {"at": null, "detail": null, "phase": "never"}}, {"source": 3}]),
        ),
    );
    // A row that does not fit the contract is left out.
    assert_eq!(merge::scouts(env).await, Some(vec![scout("slack", None)]));
    w.fake
        .route("GET", "/v1/health", Answer::text(200, "ok but not json"));
    let found = merge::health(env).await;
    assert_eq!(found.health, Err("Vigie's health answered 200".to_owned()));
    assert_eq!(found.scouts, Some(vec![scout("slack", None)]));
}

#[test]
fn an_answer_is_classified_by_its_status_and_a_body_less_one_quotes_the_status_alone() {
    let answered = |status: u16, body: &str| {
        outbox::classify(Ok(Reply {
            status,
            body: body.to_owned(),
        }))
    };
    assert_eq!(
        answered(200, ""),
        outbox::Outcome::Delivered { status: 200 }
    );
    assert_eq!(
        answered(500, "  "),
        outbox::Outcome::Retry {
            status: Some(500),
            error: "HTTP 500".to_owned()
        }
    );
    assert_eq!(
        answered(409, "duplicate-ish"),
        outbox::Outcome::Permanent {
            status: 409,
            error: "HTTP 409: duplicate-ish".to_owned()
        }
    );
    for transient in [401, 408, 429] {
        assert!(
            matches!(answered(transient, ""), outbox::Outcome::Retry { .. }),
            "{transient}"
        );
    }
    let long = "x".repeat(500);
    let outbox::Outcome::Permanent { error, .. } = answered(400, &long) else {
        panic!("a 400 is permanent");
    };
    assert_eq!(error.len(), "HTTP 400: ".len() + 300);
    assert_eq!(
        outbox::classify(Err(Error::Unavailable("Vigie unreachable".to_owned()))),
        outbox::Outcome::Retry {
            status: None,
            error: "Vigie unreachable".to_owned()
        }
    );
}

#[tokio::test]
async fn a_capped_sender_gives_up_on_a_slow_vigie_and_keeps_the_event_for_later() {
    let w = World::new();
    config::write_webhook_key(
        &w.f.env,
        "c97b2085786b650e0a3b2e39a356402164e9249792cd7709983b9f2a83291598",
    )
    .unwrap();
    w.fake.route(
        "POST",
        "/v1/events",
        Answer::json(200, &json!({})).delayed(Duration::from_millis(400)),
    );
    let db = w.f.open_db();
    db.tx(|conn| outbox::scouts_paused(conn, T0, "section", true))
        .unwrap();
    let clock = std::sync::Arc::new(overlord_core::clock::FakeClock::new(T0));
    let sender = outbox::OutboxLoop::new(w.f.open_db(), w.f.env.clone(), clock)
        .capped(Duration::from_millis(50));
    assert_eq!(sender.run_once().await.unwrap(), 1);
    let (attempts, error, delivered): (i64, String, Option<f64>) = db
        .conn()
        .query_row(
            "SELECT attempts, last_error, delivered_ts FROM vigie_outbox",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(attempts, 1);
    assert!(error.contains("no answer within 0.05 s"), "{error}");
    assert_eq!(delivered, None);
}

#[tokio::test]
async fn an_outbox_pass_without_vigie_configured_leaves_every_event_queued() {
    use crate::daemon::Loop as _;
    let w = World::new();
    let db = w.f.open_db();
    db.tx(|conn| outbox::scouts_paused(conn, T0, "section", true))
        .unwrap();
    std::fs::remove_file(config::token_file(&w.f.env).unwrap()).unwrap();
    let clock = std::sync::Arc::new(overlord_core::clock::FakeClock::new(T0));
    let mut sender = outbox::OutboxLoop::new(w.f.open_db(), w.f.env.clone(), clock);
    assert_eq!(sender.name(), "vigie outbox");
    assert_eq!(sender.interval(), Duration::from_secs(1));
    assert!(matches!(
        sender.run_once().await,
        Err(Error::Unavailable(_))
    ));
    sender.pass().await;
    let queued: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM vigie_outbox WHERE delivered_ts IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(queued, 1);
    assert_eq!(w.fake.requests().len(), 0);
}

#[tokio::test]
async fn an_outbox_pass_while_vigie_is_off_sends_nothing_and_leaves_every_event_queued() {
    let w = World::off();
    let db = w.f.open_db();
    db.tx(|conn| outbox::scouts_paused(conn, T0, "section", true))
        .unwrap();
    config::write_webhook_key(
        &w.f.env,
        "c97b2085786b650e0a3b2e39a356402164e9249792cd7709983b9f2a83291598",
    )
    .unwrap();
    let clock = std::sync::Arc::new(overlord_core::clock::FakeClock::new(T0));
    let sender = outbox::OutboxLoop::new(w.f.open_db(), w.f.env.clone(), clock);
    assert_eq!(sender.run_once().await.unwrap(), 0);
    let stats = outbox::stats(db.conn()).unwrap();
    assert_eq!((stats.pending, stats.stuck), (1, 0));
    assert_eq!(w.fake.requests().len(), 0);
}

#[tokio::test]
async fn the_reconcile_names_why_vigie_s_links_could_not_be_read() {
    let w = World::new();
    let swarm = w.f.swarm(T0);
    w.fake.route(
        "GET",
        "/v1/links",
        Answer::json(500, &json!({"error": "db locked"})),
    );
    assert_eq!(
        reconcile::reconcile(&swarm).await,
        Err(Error::internal("Vigie answered 500: db locked"))
    );
    w.fake.route("GET", "/v1/links", Answer::text(200, "[{"));
    let error = reconcile::reconcile(&swarm).await.unwrap_err();
    assert!(
        error.message().starts_with("Vigie's links: "),
        "{}",
        error.message()
    );
    w.fake
        .route("GET", "/v1/links", Answer::json(200, &json!([])));
    assert_eq!(reconcile::reconcile(&swarm).await, Ok(0));
}

#[tokio::test]
async fn the_home_pauses_are_queued_only_when_the_home_workspace_is_recorded() {
    let w = World::new();
    w.set(config::HOME_SETTING, "/not/recorded");
    let db = w.f.open_db();
    reconcile::sync_pauses(&db, &w.f.env, T0).unwrap();
    let queued: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM vigie_outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(queued, 0);
    w.set(config::HOME_SETTING, KEY);
    reconcile::sync_pauses(&db, &w.f.env, T0).unwrap();
    let kinds: Vec<String> = db
        .conn()
        .prepare("SELECT payload FROM vigie_outbox ORDER BY payload")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        kinds,
        [
            r#"{"reason":"section","paused":false}"#,
            r#"{"reason":"stopped","paused":false}"#
        ]
    );
}
