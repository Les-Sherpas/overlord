//! A stand-in for the lavish server: a `Spawner` whose "process" is an axum router answered in process on the origin of
//! the port the real start would have been given (a route on the test's network, no socket), answering what the
//! adapter reads (`/health`, `/shutdown`), plus the root a `Tools` resolves against.

use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::api::ApiDeps;
use crate::lavish::adapter::{self, origin_of};
use crate::lavish::runtime::{Lavish, Sig, SpawnSpec, Spawned, Spawner, Timing};
use crate::store::tickets::{NewTicket, add};
use crate::tests::api_support::{Fixture, KEY as WORKSPACE, T0};
use crate::tests::in_process::InProcessServer;
use axum::Router;
use axum::extract::{Path as AxPath, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::http::{HttpClient, HttpRoute};
use overlord_core::{Env, Error, FixedClock};
use overlord_testkit::World;
use serde_json::json;
use tokio::sync::{Notify, oneshot};

/// What the fake saw of one request.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// The page lavish serves: the recorded one, its key and token filled in per request.
pub const PAGE: &str = include_str!("../../../tests/fixtures/lavish/0.1.100/artifact-page.html");
/// The key the fake gives every file.
pub const KEY: &str = "fakekey";

#[derive(Default)]
struct Loads {
    revision: u64,
    sequence: u64,
    handoffs: u64,
}

/// How the fake behaves at its next start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Ready, at the pinned version, on loopback alone.
    Healthy,
    /// Ready, but another version.
    WrongVersion,
    /// Ready, but also listening beyond loopback.
    BeyondLoopback,
    /// Exits (code 1) before it answers.
    ExitsAtOnce,
    /// Never answers, never exits.
    Silent,
    /// Healthy, but `/shutdown` does nothing.
    IgnoresShutdown,
    /// Healthy, but ignores `/shutdown` and SIGTERM (only SIGKILL stops it).
    Stubborn,
}

#[derive(Debug)]
pub struct FakeSpawner {
    /// The network the fake's servers answer on: the one the runtime under test sends from.
    env: Env,
    pub mode: Mutex<Mode>,
    /// Every start, in order.
    pub specs: Mutex<Vec<SpawnSpec>>,
    /// `/shutdown` requests answered, and the signals sent.
    pub shutdowns: Arc<AtomicUsize>,
    pub signals: Arc<Mutex<Vec<Sig>>>,
    /// What each running server stops with.
    stops: Mutex<Vec<Arc<Notify>>>,
    /// Every request any running fake answered, in order.
    pub seen: Arc<Mutex<Vec<Seen>>>,
    /// The page the fake serves for an artifact's `index.html`.
    pub page: Arc<Mutex<String>>,
    /// `chrome-loads/begin` answers after 100 ms.
    pub slow_handoffs: Arc<AtomicBool>,
    /// A stopped server reports its exit only 500 ms after its port closed, as a real lavish that exited is seen a little
    /// after its socket is gone.
    pub quiet_exit: Arc<AtomicBool>,
    /// A start answers nothing for 300 ms after its port is bound: a start still in progress meanwhile.
    pub slow_start: Arc<AtomicBool>,
}

impl FakeSpawner {
    pub fn new(env: &Env, mode: Mode) -> Arc<FakeSpawner> {
        Arc::new(FakeSpawner {
            env: env.clone(),
            mode: Mutex::new(mode),
            specs: Mutex::default(),
            shutdowns: Arc::default(),
            signals: Arc::default(),
            stops: Mutex::default(),
            seen: Arc::default(),
            page: Arc::new(Mutex::new(PAGE.to_owned())),
            slow_handoffs: Arc::default(),
            quiet_exit: Arc::default(),
            slow_start: Arc::default(),
        })
    }

    pub fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    pub fn starts(&self) -> usize {
        self.specs.lock().unwrap().len()
    }

    /// Every running fake exits now (as lavish does when it idles out).
    pub fn stop_all(&self) {
        for stop in self.stops.lock().unwrap().iter() {
            stop.notify_one();
        }
    }

    /// Every running fake closes its port now and reports its exit 500 ms later: lavish gone, its exit not yet seen.
    pub fn vanish(&self) {
        self.quiet_exit.store(true, Ordering::SeqCst);
        self.stop_all();
    }
}

#[derive(Clone)]
struct Served {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    page: Arc<Mutex<String>>,
    loads: Arc<Mutex<Loads>>,
    slow_handoffs: Arc<AtomicBool>,
    version: String,
    hosts: Vec<&'static str>,
    state_dir: String,
    stop: Arc<Notify>,
    shutdowns: Arc<AtomicUsize>,
    obeys_shutdown: bool,
}

async fn health(State(s): State<Served>) -> axum::Json<serde_json::Value> {
    axum::Json(json!({
        "ok": true, "app": "lavish-axi", "version": s.version, "state_dir": s.state_dir,
        "hosts": s.hosts, "requested_hosts": s.hosts, "listeners": [],
    }))
}

async fn shutdown(State(s): State<Served>) -> axum::Json<serde_json::Value> {
    s.shutdowns.fetch_add(1, Ordering::SeqCst);
    if s.obeys_shutdown {
        s.stop.notify_one();
    }
    axum::Json(json!({ "status": "shutting-down" }))
}

async fn record(State(s): State<Served>, req: Request, next: Next) -> Response {
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20)
        .await
        .unwrap_or_default();
    let mut headers: Vec<(String, String)> = parts
        .headers
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                v.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    // An in-process request carries no `Host`: the origin it was sent to is the host a socket would have named.
    if let Some(authority) = parts.uri.authority()
        && !headers.iter().any(|(k, _)| k == "host")
    {
        headers.push(("host".to_owned(), authority.to_string()));
    }
    s.seen.lock().unwrap().push(Seen {
        method: parts.method.to_string(),
        path: parts.uri.path().to_owned(),
        query: parts.uri.query().unwrap_or_default().to_owned(),
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    });
    next.run(Request::from_parts(parts, axum::body::Body::from(bytes)))
        .await
}

async fn sessions(axum::Json(body): axum::Json<serde_json::Value>) -> Response {
    let file = body["file"].as_str().unwrap_or_default();
    let html = std::path::Path::new(file)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    if !html {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "status": "error", "code": "VALIDATION_ERROR", "error": "Lavish Editor expects an HTML file" })),
        )
            .into_response();
    }
    axum::Json(json!({ "key": KEY, "file": file, "url": "http://fake/session/fakekey", "status": "opened" }))
        .into_response()
}

async fn end() -> axum::Json<serde_json::Value> {
    axum::Json(json!({ "status": "ended" }))
}

/// Lavish's own check: the handoff's `Origin` must be the server's.
async fn chrome_begin(State(s): State<Served>, headers: HeaderMap) -> Response {
    let origin = format!("http://127.0.0.1:{}", s.port);
    if headers.get("origin").and_then(|v| v.to_str().ok()) != Some(origin.as_str()) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({ "error": "cross-origin chrome handoff rejected" })),
        )
            .into_response();
    }
    let body = {
        let mut loads = s.loads.lock().unwrap();
        loads.handoffs += 1;
        json!({
            "chrome_load_token": format!("h{}", loads.handoffs),
            "artifact_revision": loads.revision,
            "artifact_load_token": "",
            "artifact_load_sequence": loads.sequence,
        })
    };
    // A slow answer opens the window in which a second handoff would supersede this one.
    if s.slow_handoffs.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    axum::Json(body).into_response()
}

async fn artifact_begin(
    State(s): State<Served>,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> Response {
    let mut loads = s.loads.lock().unwrap();
    if body["chrome_load_token"] != json!(format!("h{}", loads.handoffs)) {
        return (
            StatusCode::CONFLICT,
            axum::Json(json!({ "status": "superseded" })),
        )
            .into_response();
    }
    let sequence = body["request_sequence"].as_u64().unwrap_or(0);
    if sequence < loads.sequence {
        return (
            StatusCode::CONFLICT,
            axum::Json(json!({ "status": "out-of-order" })),
        )
            .into_response();
    }
    loads.sequence = sequence;
    loads.revision += 1;
    axum::Json(json!({ "artifact_revision": loads.revision, "artifact_load_token": format!("tok{}", loads.revision) }))
        .into_response()
}

async fn page(State(s): State<Served>, AxPath(key): AxPath<String>, req: Request) -> Response {
    let token = req
        .uri()
        .query()
        .and_then(|q| {
            q.split('&')
                .find_map(|p| p.strip_prefix("artifact_load_token="))
        })
        .unwrap_or("none")
        .to_owned();
    let html = s
        .page
        .lock()
        .unwrap()
        .replace("<key>", &key)
        .replace("<token>", &token);
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
            (
                header::CONTENT_SECURITY_POLICY,
                crate::lavish::adapter::ARTIFACT_CSP.to_owned(),
            ),
            (header::SET_COOKIE, "lavish=1".to_owned()),
        ],
        html,
    )
        .into_response()
}

async fn asset(AxPath((_key, asset)): AxPath<(String, String)>) -> Response {
    if asset == "pic.svg" {
        return (
            [
                (header::CONTENT_TYPE, "image/svg+xml".to_owned()),
                (
                    header::CONTENT_SECURITY_POLICY,
                    crate::lavish::adapter::ARTIFACT_CSP.to_owned(),
                ),
            ],
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        )
            .into_response();
    }
    (StatusCode::FORBIDDEN, "Forbidden").into_response()
}

async fn sdk() -> Response {
    ([(header::CONTENT_TYPE, "application/javascript")], "// sdk").into_response()
}

/// A port no other fake of this process was given: nothing binds it, the route the fake registers answers it.
pub fn fake_port() -> u16 {
    overlord_testkit::fake_origin()
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok())
        .unwrap_or_default()
}

/// Whether a lavish answers `/health` on `port` of `env`'s network.
pub async fn listening(env: &Env, port: u16) -> bool {
    adapter::health_of_any_version(&HttpClient::loopback(env), port)
        .await
        .is_ok()
}

impl Spawner for FakeSpawner {
    fn free_port(&self) -> Result<u16, Error> {
        Ok(fake_port())
    }

    fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error> {
        self.specs.lock().unwrap().push(spec.clone());
        let mode = *self.mode.lock().unwrap();
        let (exit_tx, exit_rx) = oneshot::channel();
        let tail = Arc::new(Mutex::new(VecDeque::from(["boom".to_owned()])));
        let stop = Arc::new(Notify::new());
        let signals = Arc::clone(&self.signals);
        let stubborn = mode == Mode::Stubborn;
        let stop_for_signal = Arc::clone(&stop);
        let signal: Arc<dyn Fn(Sig) + Send + Sync> = Arc::new(move |sig| {
            signals.lock().unwrap().push(sig);
            if sig == Sig::Kill || !stubborn {
                stop_for_signal.notify_one();
            }
        });
        let spawned = |exited| Spawned {
            pid: 4242,
            exited,
            signal: Arc::clone(&signal),
            tail: Arc::clone(&tail),
        };
        let port: u16 = spec
            .args
            .iter()
            .skip_while(|a| *a != "--port")
            .nth(1)
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| Error::internal("the start names no --port"))?;
        let origin = origin_of(port);
        let routes = self.env.http_routes().clone();
        match mode {
            Mode::ExitsAtOnce => {
                routes.serve(&origin, HttpRoute::Refused);
                let _ = exit_tx.send(Some(1));
                return Ok(spawned(exit_rx));
            }
            Mode::Silent => {
                routes.serve(&origin, HttpRoute::Refused);
                // The sender lives as long as the test's process: no exit is ever reported.
                std::mem::forget(exit_tx);
                return Ok(spawned(exit_rx));
            }
            _ => {}
        }
        let state_dir = spec
            .env
            .iter()
            .find(|(k, _)| k == "LAVISH_AXI_STATE_DIR")
            .map_or_else(String::new, |(_, v)| v.clone());
        let served = Served {
            version: if mode == Mode::WrongVersion {
                "9.9.9".to_owned()
            } else {
                "0.1.100".to_owned()
            },
            hosts: if mode == Mode::BeyondLoopback {
                vec!["127.0.0.1", "100.64.0.1"]
            } else {
                vec!["127.0.0.1"]
            },
            state_dir,
            stop: Arc::clone(&stop),
            shutdowns: Arc::clone(&self.shutdowns),
            obeys_shutdown: !matches!(mode, Mode::IgnoresShutdown | Mode::Stubborn),
            port,
            seen: Arc::clone(&self.seen),
            page: Arc::clone(&self.page),
            loads: Arc::default(),
            slow_handoffs: Arc::clone(&self.slow_handoffs),
        };
        let mut app = Router::new()
            .route("/health", get(health))
            .route("/shutdown", post(shutdown))
            .route("/api/sessions", post(sessions))
            .route("/api/end", post(end))
            .route("/api/{key}/chrome-loads/begin", post(chrome_begin))
            .route("/api/{key}/artifact-loads/begin", post(artifact_begin))
            .route("/artifact/{key}/index.html", get(page))
            .route("/artifact/{key}/{*asset}", get(asset))
            .route("/sdk.js", get(sdk))
            .route("/whiteboard-frame", get(|| async { "whiteboard" }))
            .layer(middleware::from_fn_with_state(served.clone(), record))
            .with_state(served);
        if self.slow_start.load(Ordering::SeqCst) {
            // A start still in progress: the server answers nothing until 300 ms after it began.
            let ready = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
            app = app.layer(middleware::from_fn(
                move |req: Request, next: Next| async move {
                    tokio::time::sleep_until(ready).await;
                    next.run(req).await
                },
            ));
        }
        let route = InProcessServer::serve(&self.env, &origin, app);
        self.stops.lock().unwrap().push(Arc::clone(&stop));
        let quiet_exit = Arc::clone(&self.quiet_exit);
        tokio::spawn(async move {
            stop.notified().await;
            routes.serve(&origin, HttpRoute::Refused);
            drop(route);
            if quiet_exit.load(Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            let _ = exit_tx.send(Some(0));
        });
        Ok(spawned(exit_rx))
    }
}

/// A world with the pinned lavish install under `OVERLORD_ROOT` and a node in its `bin/`, and an `Exec` that answers
/// node's `--version`.
pub struct Install {
    pub world: World,
    pub env: Env,
    pub exec: Arc<FakeExec>,
}

/// The pinned lavish install and a node under a runtime root inside `world`: the env that finds them.
pub fn lavish_root(world: &World) -> Env {
    let root: PathBuf = world.root().join("overlord-root");
    let pin = crate::tool_pins::get(crate::tool_pins::Kind::Npm, "lavish-axi").unwrap();
    let cli = root
        .join("tools")
        .join(format!("{}-{}", pin.name, pin.version))
        .join(&pin.bins()[0]);
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, "").unwrap();
    exe(&root.join("bin/node"));
    world
        .env
        .clone()
        .with("OVERLORD_ROOT", root.to_string_lossy())
}

/// An `Exec` that answers node's `--version`.
pub fn node_exec() -> Arc<FakeExec> {
    Arc::new(FakeExec::new().on("--version", Ran::ok("v26.13.1\n")))
}

pub fn install() -> Install {
    let world = World::new();
    let env = lavish_root(&world);
    Install {
        world,
        env,
        exec: node_exec(),
    }
}

pub fn exe(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn quick() -> Timing {
    Timing {
        ready_within: std::time::Duration::from_millis(600),
        ready_poll: std::time::Duration::from_millis(20),
        term_after: std::time::Duration::from_millis(150),
        kill_after: std::time::Duration::from_millis(400),
    }
}

/// The API's deps over `fixture` with the web app at its origin and `lavish` as the runtime.
pub fn deps_with(fixture: &Fixture, lavish: Arc<Lavish>) -> ApiDeps {
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    deps.lavish = lavish;
    deps
}

/// [`deps_with`] a lavish started through `spawner`.
pub fn lavish_deps(fixture: &Fixture, spawner: Arc<FakeSpawner>) -> ApiDeps {
    let env = lavish_root(&fixture.world);
    deps_with(
        fixture,
        Arc::new(Lavish::with(
            &env,
            Arc::new(FixedClock::new(T0)),
            node_exec(),
            spawner,
            quick(),
        )),
    )
}

/// A worktree (canonical) that Ann's open ticket `t1` holds.
pub fn ticket_tree(fixture: &Fixture) -> tempfile::TempDir {
    let tree = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(tree.path()).unwrap();
    add(
        &fixture.open_db(),
        WORKSPACE,
        &NewTicket {
            slug: "t1",
            title: "Billing",
            session: Some("Ann"),
            worktree: Some(path.to_str().unwrap()),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    tree
}
