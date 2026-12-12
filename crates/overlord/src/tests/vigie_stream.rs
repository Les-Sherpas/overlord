//! The change stream while Vigie is on (design spec §4.6, §9 bug 3), over the fake Vigie: the receiver keeps
//! the highest generation `todos.changed` announces, the `todos` topic's print is that generation (so a change that
//! moves no count still emits), and a lost webhook is caught by the stream's 15 s read of `GET /v1/todos/generation`,
//! which runs only while a stream is open. While Vigie is off the topic never moves and Vigie is never read.

#![allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "test clocks are whole epoch seconds"
)]

use crate::tests::api_stream::Wire;
use crate::tests::api_support;
use crate::tests::vigie_contract::assert_sent_fits;

use std::net::SocketAddr;
use std::time::Duration;

use crate::api::stream::TICK;
use crate::api::topics::BACKSTOP_EVERY;
use crate::config::daemon::DaemonFile;
use crate::vigie::config;
use crate::vigie::events::Generation;
use crate::vigie::sign::WebhookKey;
use api_support::{Fixture, KEY, T0, app};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::json;
use tower::ServiceExt as _;

const VIGIE_TOKEN: &str = "vigie-service-token-5";
const HOOK_KEY: &str = "c97b2085786b650e0a3b2e39a356402164e9249792cd7709983b9f2a83291598";
/// The stream's tick in these tests.
const TICK_MS: u64 = 20;

struct World {
    _f: Fixture,
    app: Router,
    fake: FakeVigie,
    generation: Generation,
}

/// The API on a 20 ms tick over a world with Vigie on, Vigie answering `generation` for the backstop.
fn world(generation: i64) -> World {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    let file = DaemonFile::of(&f.env);
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    file.write(config::ENABLED_SETTING, "on").unwrap();
    file.write(config::HOME_SETTING, KEY).unwrap();
    config::write_token(&f.env, VIGIE_TOKEN).unwrap();
    config::write_webhook_key(&f.env, HOOK_KEY).unwrap();
    fake.require_token(VIGIE_TOKEN);
    announce(&fake, generation);
    let mut deps = f.deps();
    deps.seams.stream.tick = Some(Duration::from_millis(TICK_MS));
    let generation = deps.generation.clone();
    World {
        _f: f,
        app: app(deps),
        fake,
        generation,
    }
}

/// What Vigie's counter reads from now on.
fn announce(fake: &FakeVigie, generation: i64) {
    fake.route(
        "GET",
        "/v1/todos/generation",
        Answer::json(200, &json!({ "generation": generation })),
    );
}

impl World {
    /// A signed `todos.changed {generation}` posted to the receiver; its status.
    async fn webhook(&self, id: &str, generation: i64) -> StatusCode {
        let ts = T0 as i64;
        let body = json!({
            "id": id, "type": "todos.changed", "ts": ts as f64, "data": {"generation": generation}
        })
        .to_string();
        let signature = WebhookKey::parse(HOOK_KEY)
            .unwrap()
            .sign(ts, id, body.as_bytes());
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/vigie/events")
            .header("vigie-event-id", id)
            .header("vigie-timestamp", ts.to_string())
            .header("vigie-signature", signature)
            .body(Body::from(body))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
        self.app.clone().oneshot(req).await.unwrap().status()
    }

    /// A stream opened, then a few ticks let pass: every topic's baseline is taken and nothing is pending.
    async fn open(&self) -> Wire {
        let mut wire = Wire::open(&self.app).await;
        assert_eq!(
            wire.changed(Duration::from_millis(TICK_MS * 6)).await,
            None,
            "a stream's first prints are baselines"
        );
        wire
    }
}

#[tokio::test]
async fn todos_topic_on_generation() {
    let w = world(4);
    let mut wire = w.open().await;

    // A write that moves no count (a title, a note, a level) bumps Vigie's generation and queues this webhook.
    assert_eq!(w.webhook("g-5", 5).await, StatusCode::OK);
    let topics = wire.changed(Duration::from_millis(TICK_MS * 12)).await;
    assert_eq!(topics, Some(vec!["todos".to_owned()]));
    assert_eq!(w.generation.get(), 5);

    // The same generation again, an older one and a duplicate id change nothing.
    assert_eq!(w.webhook("g-5-again", 5).await, StatusCode::OK);
    assert_eq!(w.webhook("g-3-late", 3).await, StatusCode::OK);
    assert_eq!(w.webhook("g-5", 5).await, StatusCode::OK);
    assert_eq!(
        wire.changed(Duration::from_millis(TICK_MS * 6)).await,
        None,
        "a generation that did not rise changes nothing"
    );
    assert_eq!(w.generation.get(), 5, "the highest generation is kept");

    assert_eq!(w.webhook("g-9", 9).await, StatusCode::OK);
    assert_eq!(
        wire.changed(Duration::from_millis(TICK_MS * 12)).await,
        Some(vec!["todos".to_owned()])
    );
}

#[tokio::test]
async fn backstop_poll() {
    let w = world(4);
    let mut wire = w.open().await;
    assert_eq!(w.generation.get(), 4, "the first tick read Vigie's counter");

    // The webhook is lost: Vigie's counter moves and nothing tells overlordd.
    announce(&w.fake, 7);
    let wait = TICK_MS * (BACKSTOP_EVERY + 10) + 1000;
    let topics = wire.changed(Duration::from_millis(wait)).await;
    assert_eq!(topics, Some(vec!["todos".to_owned()]));
    assert_eq!(w.generation.get(), 7);

    let reads = w.fake.requests_to("GET", "/v1/todos/generation");
    assert!(reads.len() >= 2, "{} reads", reads.len());
    for read in &reads {
        assert_sent_fits("get", &read.path, &read.raw);
    }

    // Vigie failing: the counter stays put and the topic stays quiet.
    w.fake.route(
        "GET",
        "/v1/todos/generation",
        Answer::json(503, &json!({"error": "down"})),
    );
    let wait = TICK_MS * (BACKSTOP_EVERY + 5);
    assert_eq!(wire.changed(Duration::from_millis(wait)).await, None);
    assert_eq!(w.generation.get(), 7);
}

#[test]
fn the_backstop_reads_every_15_seconds_of_the_stream_s_tick() {
    let ticks = u32::try_from(BACKSTOP_EVERY).unwrap();
    assert_eq!(TICK * ticks, Duration::from_secs(15));
}

#[tokio::test]
async fn nothing_is_read_while_no_stream_is_open() {
    let w = world(4);
    tokio::time::sleep(Duration::from_millis(TICK_MS * (BACKSTOP_EVERY + 5))).await;
    assert!(
        w.fake.requests_to("GET", "/v1/todos/generation").is_empty(),
        "the tick runs only while a stream is open"
    );
}

#[tokio::test]
async fn while_vigie_is_off_the_todos_topic_never_moves_and_vigie_is_never_read() {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    DaemonFile::of(&f.env)
        .write(config::URL_SETTING, &fake.url())
        .unwrap();
    config::write_token(&f.env, VIGIE_TOKEN).unwrap();
    announce(&fake, 4);
    let mut deps = f.deps();
    deps.seams.stream.tick = Some(Duration::from_millis(TICK_MS));
    let app = app(deps);
    let mut wire = Wire::open(&app).await;
    assert_eq!(wire.changed(Duration::from_millis(TICK_MS * 6)).await, None);
    let wait = TICK_MS * (BACKSTOP_EVERY + 10);
    assert_eq!(wire.changed(Duration::from_millis(wait)).await, None);
    assert!(
        fake.requests().is_empty(),
        "nothing is sent while Vigie is off"
    );
}
