//! The usage bar's contract — Mimic's own `/status` (its control API on this host, else its gateway) relayed cut to
//! Mimic's `Status` shape, its API key never past it;
//! no status when Mimic does not answer; one read per poll period. The 2 s timeout case runs on tokio's paused clock.
#![allow(
    clippy::float_cmp,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::map_unwrap_or,
    clippy::redundant_clone,
    clippy::useless_vec,
    clippy::semicolon_if_nothing_returned,
    clippy::redundant_closure
)]

use std::sync::Arc;

use crate::tests::in_process::InProcessServer;
use crate::usage::status::{MimicRead, Status, StatusReader, UsageStatus, read_mimic};
use axum::Router;
use axum::http::{Request, header};
use axum::response::Response;
use overlord_core::Env;
use overlord_core::http::{HttpRoute, HttpRoutes};
use serde_json::{Value, json};

const H: f64 = 3_600_000.0;
const NOW: f64 = 1_795_780_800_000.0; // Date.UTC(2026,10,27,12,0,0)
const RESET: f64 = NOW + 30.0 * H;

/// A full `/status` as Mimic answers it, secrets included.
fn mimic_body() -> Value {
    json!({
        "accounts": [{"active": true, "expiresAt": 1, "id": "7", "label": "Work", "credential": {"state": "ok"}}],
        "apiKey": "sk-local-secret",
        "fallbackReady": false,
        "poolLocked": false,
        "proxyRunning": true,
        "proxyUrl": "http://127.0.0.1:8787",
        "restoring": false,
        "routing": {"selected": "fill"},
        "usage": {
            "accounts": [
                {
                    "fable": null,
                    "fetchedAt": NOW,
                    "fiveHour": null,
                    "key": "acct-7",
                    "label": "Work",
                    "lastError": null,
                    "sevenDay": {"resetsAt": RESET, "usedPct": 43},
                    "weight": 5,
                    "stale": false,
                }
            ],
            "gap5h": {"at": null, "sharePct": 21},
            "lockout": {"at": NOW + 400.0 * H, "back": NOW + 404.0 * H},
            "pace": {"long": 1.08, "short": 0.64, "sustainable": 1.05},
            "pool": {"approx": false, "nextResetAt": RESET, "staleSince": null, "usedPct": 34},
            "prediction": {
                "atP10": null,
                "atP50": null,
                "atP90": null,
                "forHoursP10": null,
                "forHoursP50": null,
                "horizonHours": 336,
                "learnedHours": 3,
                "pLockout": null,
                "state": "learning",
            },
            "projection": {"at": RESET, "hoursMissing": 50, "state": "waiting", "usedPctAtReset": 61.7},
        },
        "usageLine": "week 66%",
        "version": "0.9.0",
    })
}

/// What the relay must answer for `mimic_body()`: its `Status` fields, values untouched, nothing else.
fn relayed() -> Value {
    json!({
        "proxyRunning": true,
        "restoring": false,
        "poolLocked": false,
        "fallbackReady": false,
        "usage": {
            "pool": {"approx": false, "nextResetAt": RESET, "staleSince": null, "usedPct": 34},
            "projection": {"at": RESET, "state": "waiting", "usedPctAtReset": 61.7},
            "pace": {"short": 0.64, "sustainable": 1.05, "long": 1.08},
            "lockout": {"at": NOW + 400.0 * H, "back": NOW + 404.0 * H},
            "prediction": {
                "state": "learning",
                "pLockout": null,
                "atP10": null,
                "atP50": null,
                "atP90": null,
                "forHoursP50": null,
            },
            "accounts": [
                {
                    "key": "acct-7",
                    "label": "Work",
                    "weight": 5,
                    "sevenDay": {"resetsAt": RESET, "usedPct": 43},
                    "fiveHour": null,
                    "stale": false,
                    "lastError": null,
                }
            ],
        },
        "accounts": [{"id": "7", "label": "Work", "enabled": true}],
    })
}

fn response(status: u16, body: &str) -> Response<axum::body::Body> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_owned()))
        .unwrap()
}

fn port_of(origin: &str) -> u16 {
    origin.rsplit(':').next().unwrap().parse().unwrap()
}

/// `router` answered in process on a fresh port of `env`'s network; the port.
fn serve(env: &Env, router: Router) -> (u16, InProcessServer) {
    let origin = overlord_testkit::fake_origin();
    let server = InProcessServer::serve(env, &origin, router);
    (port_of(&origin), server)
}

/// Where Mimic writes its control API's port and token, under `home`.
fn control_json(home: &std::path::Path) -> std::path::PathBuf {
    home.join("Library/Application Support/SherpasProxy/control.json")
}

/// An overlordd with `dir` as HOME, on a network of its own. `mimic.url` is a gateway nothing listens at, with another
/// key; no `control.json` yet.
fn env_in(dir: &std::path::Path) -> Env {
    let root = dir.to_string_lossy().into_owned();
    std::fs::write(
        dir.join("overlordd.json"),
        json!({"OVERLORD_MIMIC_URL": "http://127.0.0.1:9"}).to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::write(dir.join("state/mimic-key"), "gateway-key\n").unwrap();
    Env::empty()
        .with_http_routes(HttpRoutes::sealed())
        .with("HOME", root.clone())
        .with("OVERLORD_UNDER_TEST", "1")
        .with("OVERLORD_STATE_DIR", format!("{root}/state"))
        .with("OVERLORD_DAEMON_CONFIG", format!("{root}/overlordd.json"))
}

/// `dir`'s `control.json`: Mimic's control API at `port` with the token `tok` (what `relay_handler` wants). While it
/// is here the status is never read from the gateway.
fn control_at(dir: &std::path::Path, port: u16) {
    let control = control_json(dir);
    std::fs::create_dir_all(control.parent().unwrap()).unwrap();
    std::fs::write(&control, json!({"port": port, "token": "tok"}).to_string()).unwrap();
}

/// An overlordd whose Mimic serves its control API from a router.
struct Fake {
    dir: tempfile::TempDir,
    env: Env,
    port: u16,
    _server: InProcessServer,
}

fn spawn_fake(router: Router) -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let (port, server) = serve(&env, router);
    control_at(dir.path(), port);
    Fake {
        dir,
        env,
        port,
        _server: server,
    }
}

#[tokio::test]
async fn while_control_json_is_here_the_status_is_read_from_mimics_control_api_not_its_gateway() {
    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let gateway_asked = Arc::clone(&asked);
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let (gateway, _gateway) = serve(
        &env,
        Router::new().fallback(async move |req: Request<axum::body::Body>| {
            gateway_asked.lock().unwrap().push(format!("gateway {}", req.uri().path()));
            response(
                404,
                r#"{"type":"error","error":{"type":"not_found_error","message":"/status is not a gateway route"}}"#,
            )
        }),
    );
    let control_asked = Arc::clone(&asked);
    let (control, _control) = serve(
        &env,
        Router::new().fallback(async move |req: Request<axum::body::Body>| {
            control_asked
                .lock()
                .unwrap()
                .push(format!("control {}", req.uri().path()));
            relay_handler(req)
        }),
    );
    control_at(dir.path(), control);
    std::fs::write(
        dir.path().join("overlordd.json"),
        json!({"OVERLORD_MIMIC_URL": format!("http://127.0.0.1:{gateway}")}).to_string(),
    )
    .unwrap();
    let status = read_mimic(&env).await;
    assert_eq!(
        status.map(|s| serde_json::to_value(s).unwrap()),
        Some(relayed())
    );
    assert_eq!(*asked.lock().unwrap(), ["control /status"]);
}

#[tokio::test]
async fn with_no_control_json_the_status_is_read_from_the_gateway_with_the_gateway_key() {
    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let gateway_asked = Arc::clone(&asked);
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let (gateway, _gateway) = serve(
        &env,
        Router::new().fallback(async move |req: Request<axum::body::Body>| {
            let auth = req
                .headers()
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            gateway_asked
                .lock()
                .unwrap()
                .push(format!("{} {auth}", req.uri().path()));
            if auth == "Bearer gateway-key" && req.uri().path() == "/status" {
                response(200, &mimic_body().to_string())
            } else {
                response(401, "no")
            }
        }),
    );
    std::fs::write(
        dir.path().join("overlordd.json"),
        json!({"OVERLORD_MIMIC_URL": format!("http://127.0.0.1:{gateway}")}).to_string(),
    )
    .unwrap();
    let status = read_mimic(&env).await.unwrap();
    let wire = serde_json::to_value(&status).unwrap();
    assert_eq!(wire, relayed());
    assert!(!overlord_core::json::stringify(&wire).contains("sk-local-secret"));
    assert_eq!(*asked.lock().unwrap(), ["/status Bearer gateway-key"]);
}

#[tokio::test]
async fn no_control_json_a_port_of_0_or_an_empty_token_is_no_status() {
    let fake = spawn_fake(Router::new().fallback(async |req| relay_handler(req)));
    let (env, port) = (&fake.env, fake.port);
    let control = control_json(fake.dir.path());
    for body in [
        json!({"port": 0, "token": "tok"}).to_string(),
        json!({"port": port, "token": ""}).to_string(),
        "{".to_owned(),
    ] {
        std::fs::write(&control, body).unwrap();
        assert_eq!(read_mimic(env).await, None);
    }
    std::fs::remove_file(&control).unwrap();
    assert_eq!(read_mimic(env).await, None);
}

/// The `GET /status` bearer-guarded relay.
#[allow(clippy::needless_pass_by_value, reason = "an axum handler")]
fn relay_handler(req: Request<axum::body::Body>) -> Response<axum::body::Body> {
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if auth == "Bearer tok" && req.uri().path() == "/status" {
        response(200, &mimic_body().to_string())
    } else {
        response(401, "no")
    }
}

#[tokio::test]
async fn relays_status_cut_to_status_the_values_untouched_the_api_key_and_the_rest_never_past_it() {
    let fake = spawn_fake(Router::new().fallback(async |req| relay_handler(req)));
    let status = read_mimic(&fake.env).await.unwrap();
    assert_eq!(status.json(), relayed());
    let wire = overlord_core::json::stringify(&status.json());
    for secret in [
        "sk-local-secret",
        "expiresAt",
        "credential",
        "8787",
        "routing",
        "usageLine",
    ] {
        assert!(!wire.contains(secret), "leaked {secret}: {wire}");
    }
}

#[tokio::test]
async fn a_stopped_proxy_is_still_mimics_answer() {
    let fake = spawn_fake(
        Router::new().fallback(async |_: Request<axum::body::Body>| {
            response(200, r#"{"proxyRunning": false, "restoring": false}"#)
        }),
    );
    let status = read_mimic(&fake.env).await.unwrap();
    assert_eq!(
        status.json(),
        json!({"proxyRunning": false, "restoring": false})
    );
}

#[tokio::test]
async fn a_proxyd_that_reports_no_accounts_still_has_its_line_relayed_with_no_accounts() {
    let body = mimic_body();
    let body = {
        let mut b = body;
        b["usage"].as_object_mut().unwrap().remove("accounts");
        b
    };
    let fake = spawn_fake(Router::new().fallback({
        let body = body.to_string();
        async move |_: Request<axum::body::Body>| response(200, &body)
    }));
    let status = read_mimic(&fake.env).await.unwrap();
    assert_eq!(status.json()["usage"]["accounts"], json!([]));
}

#[tokio::test]
async fn a_mimic_older_than_its_forecast_relays_no_weight_and_no_long_pace() {
    let mut body = mimic_body();
    body["usage"]["pace"]
        .as_object_mut()
        .unwrap()
        .remove("long");
    body["usage"]["accounts"][0]
        .as_object_mut()
        .unwrap()
        .remove("weight");
    let fake = spawn_fake(Router::new().fallback({
        let body = body.to_string();
        async move |_: Request<axum::body::Body>| response(200, &body)
    }));
    let status = read_mimic(&fake.env).await.unwrap();
    assert_eq!(
        status.json()["usage"]["pace"],
        json!({"short": 0.64, "sustainable": 1.05})
    );
    assert!(
        status.json()["usage"]["accounts"][0]
            .get("weight")
            .is_none()
    );
}

#[tokio::test]
async fn a_weight_mimic_reports_as_null_stays_null_for_an_unknown_plan() {
    let mut body = mimic_body();
    body["usage"]["accounts"][0]["weight"] = json!(null);
    body["usage"]["pace"]["long"] = json!(null);
    let fake = spawn_fake(Router::new().fallback({
        let body = body.to_string();
        async move |_: Request<axum::body::Body>| response(200, &body)
    }));
    let status = read_mimic(&fake.env).await.unwrap();
    assert_eq!(status.json()["usage"]["accounts"][0]["weight"], json!(null));
    assert_eq!(status.json()["usage"]["pace"]["long"], json!(null));
}

#[tokio::test]
async fn not_configured_a_refused_key_a_closed_port_a_missing_route_a_500_or_a_body_that_is_no_status_is_no_status()
 {
    // not configured
    let bare = tempfile::tempdir().unwrap();
    let env = Env::empty()
        .with("HOME", bare.path().to_string_lossy().into_owned())
        .with("OVERLORD_UNDER_TEST", "1");
    assert_eq!(read_mimic(&env).await, None);
    // a closed port
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let closed = overlord_testkit::fake_origin();
    env.http_routes().serve(&closed, HttpRoute::Refused);
    control_at(dir.path(), port_of(&closed));
    assert_eq!(read_mimic(&env).await, None);
    // a refused key (the relay wants `tok`), a Mimic without the route, a 500, a body that is no Status
    for (status, body) in [
        (401, "no"),
        (404, "no"),
        (500, "boom"),
        (200, r#"{"usage": "nope"}"#),
    ] {
        let fake = spawn_fake(
            Router::new()
                .fallback(async move |_: Request<axum::body::Body>| response(status, body)),
        );
        assert_eq!(read_mimic(&fake.env).await, None, "{status} {body}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_proxyd_that_never_answers_is_given_up_after_2_s() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let silent = overlord_testkit::fake_origin();
    env.http_routes()
        .serve(&silent, HttpRoute::from_async(|_| std::future::pending()));
    control_at(dir.path(), port_of(&silent));
    assert_eq!(read_mimic(&env).await, None);
}

struct FakeMimic {
    reads: Arc<std::sync::atomic::AtomicUsize>,
    answer: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for FakeMimic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeMimic")
    }
}

impl MimicRead for FakeMimic {
    fn read(&self) -> crate::usage::status::BoxFuture<'_, Option<Status>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let yes = self.answer.load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            if yes {
                Some(Status::parse(&relayed()).unwrap())
            } else {
                None
            }
        })
    }
}

#[tokio::test]
async fn status_reader_relays_mimics_answer_no_status_when_it_gives_none_one_read_per_15_s() {
    let mimic_reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let answer = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let reader = StatusReader::new(Arc::new(FakeMimic {
        reads: Arc::clone(&mimic_reads),
        answer: Arc::clone(&answer),
    }));
    let relayed = relayed();
    let first = reader.read(NOW).await;
    assert_eq!(
        first,
        UsageStatus {
            at: NOW,
            status: Some(Status::parse(&relayed).unwrap()),
        }
    );
    assert_eq!(first.json(), json!({"at": NOW, "status": relayed}));
    assert_eq!(reader.read(NOW + 14_999.0).await.at, NOW);
    assert_eq!(mimic_reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    answer.store(false, std::sync::atomic::Ordering::SeqCst);
    let at15 = reader.read(NOW + 15_000.0).await;
    assert_eq!(at15.at, NOW + 15_000.0);
    assert_eq!(at15.status, None);
    assert_eq!(at15.json(), json!({"at": NOW + 15_000.0, "status": null}));
    assert_eq!(mimic_reads.load(std::sync::atomic::Ordering::SeqCst), 2);
}

/// A Mimic that takes a while to answer, counting its reads.
struct SlowMimic {
    reads: Arc<std::sync::atomic::AtomicUsize>,
}

impl std::fmt::Debug for SlowMimic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SlowMimic")
    }
}

impl MimicRead for SlowMimic {
    fn read(&self) -> crate::usage::status::BoxFuture<'_, Option<Status>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            for _ in 0..16 {
                tokio::task::yield_now().await;
            }
            Some(Status::parse(&relayed()).unwrap())
        })
    }
}

/// An answer a change asks for is asked for afresh: the held one is never returned, so it cannot predate the change. It
/// is one ask under the lock, not dropping the held answer and reading, which the 15 s poll or the stream could refill
/// in between.
#[tokio::test]
async fn a_read_afresh_asks_mimic_again_whatever_is_held() {
    let mimic_reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reader = StatusReader::new(Arc::new(FakeMimic {
        reads: Arc::clone(&mimic_reads),
        answer: Arc::new(std::sync::atomic::AtomicBool::new(true)),
    }));
    let held = reader.read(NOW).await;
    assert_eq!(held.at, NOW);
    assert_eq!(mimic_reads.load(std::sync::atomic::Ordering::SeqCst), 1);

    let fresh = reader.read_fresh(NOW + 1.0).await;
    assert_eq!(fresh, held_with(1.0));
    assert_eq!(mimic_reads.load(std::sync::atomic::Ordering::SeqCst), 2);
    // Held in turn: the next ordinary read inside the ttl is that answer, with no third ask.
    assert_eq!(reader.read(NOW + 2.0).await.at, NOW + 1.0);
    assert_eq!(mimic_reads.load(std::sync::atomic::Ordering::SeqCst), 2);
}

/// `relayed()`, read `ms_after` `NOW`.
fn held_with(ms_after: f64) -> UsageStatus {
    UsageStatus {
        at: NOW + ms_after,
        status: Some(Status::parse(&relayed()).unwrap()),
    }
}

#[tokio::test]
async fn status_reader_reads_mimic_once_for_tabs_asking_at_the_same_time() {
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reader = StatusReader::new(Arc::new(SlowMimic {
        reads: Arc::clone(&reads),
    }));
    let (one, two) = tokio::join!(reader.read(NOW), reader.read(NOW + 1.0));
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!((one.at, two.at), (NOW, NOW));
}
