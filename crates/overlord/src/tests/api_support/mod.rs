//! Shared helpers of the API tests (`api*.rs`), as TS's API test helpers built them: a world whose db holds the base
//! workspace (Lead p0, Ann p1/t1, Bob p2/t2), an in-memory session host
//! that records what the API asks of it, the API router over both, and requests sent in-process with
//! `tower::ServiceExt::oneshot`.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::api::auth::sessions::create_session;
use crate::api::openapi::document;
use crate::api::web::WebDeps;
use crate::api::{ApiDeps, serve_app};
use crate::config::daemon::DaemonFile;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::{Backend, BoxFuture, WatchStream};
use crate::rpc::protocol::{Foreground, StatusReply};
use crate::rpc::supervisor::Quiet;
use crate::rpc::watch::{WatchCursor, WatchFrame};
use crate::session_files::session::SessionModel;
use crate::session_host::RpcHost;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::models::CatalogModels;
use crate::swarm::tickets::TicketHooks;
use crate::vigie::config as vigie_config;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use overlord_core::{Env, Error, FixedClock};
use overlord_db::Db;
use overlord_node_proto::session::{
    AskReply, ImageContent, SessionStatus, SpawnSpec, StreamingBehavior,
};
use overlord_testkit::World;
use overlord_testkit::fake_vigie::FakeVigie;
use serde_json::{Value, json};
use tower::ServiceExt as _;

pub const KEY: &str = "/test/workspace";
pub const T0: f64 = 1_800_000_000.0;
pub const TOKEN: &str = "t0k";
/// The tests' web app: its origin and subject.
pub const ORIGIN: &str = "http://workspace.test";
pub const SUBJECT: &str = "user";
/// The token overlordd carries to the fake Vigie.
pub const VIGIE_TOKEN: &str = "vigie-service-token-2";

/// What the fake session host answers and what it was asked.
#[derive(Debug, Default)]
pub struct FakeState {
    /// The sessions it knows, and their child's status (`None`: known, no status).
    pub children: BTreeMap<String, Option<SessionStatus>>,
    /// Every call, in order: `[verb, …args]`.
    pub calls: Vec<Value>,
    /// An answer refuses: the child that asked is gone.
    pub gone_child: bool,
    /// What the agent answers per command type (`get_available_commands`, …); absent: refused.
    pub commands: BTreeMap<String, Value>,
    /// An applied selection different from the one requested by `set_model`.
    pub applied_model: Option<SessionModel>,
    /// What `fresh_session` answers.
    pub fresh: Option<String>,
    /// The frames a `watch` replays (then the stream stays open until dropped).
    pub frames: Vec<WatchFrame>,
    /// Errors to answer per verb (`prompt`, `set_model`, …), refused with this text.
    pub refuse: BTreeMap<String, String>,
    /// The newest watch's sender: [`FakeBackend::emit`] sends a live frame through it.
    pub live: Option<tokio::sync::mpsc::UnboundedSender<WatchFrame>>,
    /// How long a `status` takes to answer (zero: at once).
    pub status_delay: Duration,
    /// `status` calls awaiting their answer now, and the most there ever were at once.
    pub status_in_flight: usize,
    pub status_peak: usize,
    /// What `live_agents` answers: each session whose child runs, with its running subagents.
    pub live_agents: BTreeMap<String, Option<usize>>,
}

/// An in-memory session host (TS `fakeRpc`).
#[derive(Debug, Clone, Default)]
pub struct FakeBackend(pub Arc<Mutex<FakeState>>);

/// A running, ready, settled child on `session`.
pub fn running(session: &str) -> SessionStatus {
    SessionStatus {
        running: true,
        ready: true,
        session: Some(session.to_owned()),
        settled: Some(true),
        pid: Some(4242),
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
    }
}

impl FakeBackend {
    pub fn with(children: &[(&str, SessionStatus)]) -> FakeBackend {
        let fake = FakeBackend::default();
        for (name, status) in children {
            fake.0
                .lock()
                .unwrap()
                .children
                .insert((*name).to_owned(), Some(status.clone()));
        }
        fake
    }

    pub fn calls(&self) -> Vec<Value> {
        self.0.lock().unwrap().calls.clone()
    }

    /// A live frame on the newest watch (TS `fakeWatch().emit`/`reset`); dropped when nothing watches.
    pub fn emit(&self, frame: WatchFrame) {
        if let Some(live) = &self.0.lock().unwrap().live {
            let _ = live.send(frame);
        }
    }

    fn record(&self, call: Value) -> Result<(), Error> {
        let mut s = self.0.lock().unwrap();
        let verb = call[0].as_str().unwrap_or("").to_owned();
        s.calls.push(call);
        match s.refuse.get(&verb) {
            Some(why) => Err(Error::refused(why.clone())),
            None => Ok(()),
        }
    }
}

fn ready<'a, T: Send + 'a>(value: Result<T, Error>) -> BoxFuture<'a, T> {
    Box::pin(async move { value })
}

impl Backend for FakeBackend {
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        ready(self.record(json!(["home", session, cwd, label])))
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        ready(Ok(BTreeMap::new()))
    }
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        ready(self.record(json!(["rename", session, label])))
    }
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        ready(self.record(json!(["start", spec])))
    }
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        ready(self.record(json!(["stop", session])).map(|()| None))
    }
    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        ready(
            self.record(json!(["stop_for_relaunch", session]))
                .map(|()| None),
        )
    }
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        let mut s = self.0.lock().unwrap();
        let reply = match s.children.get(session) {
            Some(status) => StatusReply {
                known: true,
                status: status.clone(),
            },
            None => StatusReply {
                known: false,
                status: None,
            },
        };
        let delay = s.status_delay;
        if delay.is_zero() {
            return ready(Ok(reply));
        }
        s.status_in_flight += 1;
        s.status_peak = s.status_peak.max(s.status_in_flight);
        let state = Arc::clone(&self.0);
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            state.lock().unwrap().status_in_flight -= 1;
            Ok(reply)
        })
    }
    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        ready(Ok(self.0.lock().unwrap().live_agents.clone()))
    }
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        let images: Vec<Value> = images.iter().map(ImageContent::to_json).collect();
        ready(self.record(json!([
            "prompt",
            session,
            text,
            behavior.map(|b| b.as_str().to_owned()),
            images
        ])))
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        ready(self.record(json!(["foreground", session])).map(|()| None))
    }
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
        role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        ready(
            self.record(json!(["set_model", session, model, thinking, role]))
                .map(|()| {
                    self.0
                        .lock()
                        .unwrap()
                        .applied_model
                        .clone()
                        .unwrap_or_else(|| SessionModel {
                            model: model.to_owned(),
                            thinking: thinking
                                .filter(|level| *level != "inherit")
                                .map(str::to_owned),
                        })
                }),
        )
    }
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        let fresh = self.0.lock().unwrap().fresh.clone();
        ready(
            self.record(json!(["fresh_session", session]))
                .and_then(|()| fresh.ok_or_else(|| Error::refused("no fresh session"))),
        )
    }
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        let wire = command.to_json();
        let ty = wire["type"].as_str().unwrap_or("").to_owned();
        let answer = self.0.lock().unwrap().commands.get(&ty).cloned();
        ready(
            self.record(json!(["command", session, wire]))
                .and_then(|()| {
                    answer.ok_or_else(|| Error::refused(format!("command {ty}: not scripted")))
                }),
        )
    }
    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        let images: Vec<Value> = images.iter().map(ImageContent::to_json).collect();
        ready(self.record(json!(["steer", session, text, images])))
    }
    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        ready(self.record(json!(["abort", session])))
    }
    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        let gone = self.0.lock().unwrap().gone_child;
        let recorded = self.record(json!(["answer", session, pid, request, reply.to_json()]));
        ready(recorded.and_then(|()| {
            if gone {
                Err(Error::refused(format!(
                    "rpc {session}: the child that asked is gone"
                )))
            } else {
                Ok(())
            }
        }))
    }
    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        let frames = self.0.lock().unwrap().frames.clone();
        let recorded = self.record(json!([
            "watch",
            session,
            after.map(|c| format!("{}.{}", c.pid, c.seq))
        ]));
        ready(recorded.map(|()| {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            for frame in frames {
                let _ = tx.send(frame);
            }
            self.0.lock().unwrap().live = Some(tx.clone());
            // The sender kept alive inside the guard: the stream stays open until the API drops it.
            WatchStream::new(rx, Box::new(tx))
        }))
    }
    fn quiesce(&self, _bound: Duration) -> BoxFuture<'_, Quiet> {
        ready(self.record(json!(["quiesce"])).map(|()| Quiet {
            waited: Duration::from_millis(1500),
            cut: vec![("Ann".to_owned(), "call-1".to_owned())],
        }))
    }
    fn restart(&self) -> BoxFuture<'_, ()> {
        ready(self.record(json!(["restart"])))
    }
}

/// A test world: its env, its file db (so a verb the API runs in-process opens the same one), the fake host.
pub struct Fixture {
    pub world: World,
    pub env: Env,
    pub rpc: FakeBackend,
}

impl Fixture {
    /// `baseDb()`: the workspace with Lead (p0) and sessions Ann (p1, t1) and Bob (p2, t2), at `T0`.
    pub fn new() -> Fixture {
        let world = World::new();
        let env = world.env.clone();
        std::fs::create_dir_all(world.state_dir()).unwrap();
        let fixture = Fixture {
            world,
            env,
            rpc: FakeBackend::default(),
        };
        let db = fixture.open_db();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("p0"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        for (name, pane) in [("Ann", "p1"), ("Bob", "p2")] {
            let brief = format!("/b/{}.md", name.to_lowercase());
            add_worker(
                &db,
                KEY,
                NewSession {
                    name,
                    pane: Some(pane),
                    home: None,
                    brief: Some(&brief),
                    model: None,
                    ..NewSession::default()
                },
                T0,
            )
            .unwrap();
        }
        fixture
    }

    /// A fresh connection to the world's db.
    pub fn open_db(&self) -> Db {
        Db::open(&overlord_db::path_in(&self.world.state_dir()), &self.env).unwrap()
    }

    /// The swarm the API acts through: this world's db, the fake host, a clock fixed at `now`.
    pub fn swarm(&self, now: f64) -> Swarm {
        let db = Arc::new(Mutex::new(self.open_db()));
        let clock = Arc::new(FixedClock::new(now));
        let rpc: Arc<dyn Backend> = Arc::new(self.rpc.clone());
        Swarm {
            host: Arc::new(RpcHost::new(Arc::clone(&rpc), Arc::clone(&db))),
            notify: Arc::new(crate::notice::RpcNotify::new(rpc)),
            random: Arc::new(|| 0.0),
            db,
            models: Arc::new(CatalogModels {
                env: self.env.clone(),
            }),
            clock,
            env: self.env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::swarm::hooks::NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        }
    }

    /// The API's deps over this world at `T0`, bearer `TOKEN`.
    pub fn deps(&self) -> ApiDeps {
        self.deps_at(T0)
    }

    pub fn deps_at(&self, now: f64) -> ApiDeps {
        let swarm = self.swarm(now);
        let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
        let mut deps = ApiDeps::new(swarm, Arc::new(self.rpc.clone()), TOKEN, nodes);
        deps.mcp_probes = Arc::new(crate::mcp_auth::McpProbes::new(
            Arc::new(overlord_core::FakeExec::new()),
            Arc::clone(&deps.clock),
        ));
        deps.mcp_logins = Arc::new(crate::mcp_auth::McpLogins::new(
            Arc::new(NoOmpLogin),
            Arc::clone(&deps.clock),
        ));
        deps
    }

    /// A fake Vigie answering nothing yet, switched on: `vigie.enabled`, `vigie.url` at it and the service token set.
    pub fn vigie(&self) -> FakeVigie {
        let fake = FakeVigie::start(&self.env);
        self.vigie_at(&fake);
        fake
    }

    /// `fake` wired as this world's Vigie and switched on.
    pub fn vigie_at(&self, fake: &FakeVigie) {
        let file = DaemonFile::of(&self.env);
        file.write(vigie_config::URL_SETTING, &fake.url()).unwrap();
        file.write(vigie_config::ENABLED_SETTING, "on").unwrap();
        vigie_config::write_token(&self.env, VIGIE_TOKEN).unwrap();
        fake.require_token(VIGIE_TOKEN);
    }

    /// `testWeb`: the web app at `ORIGIN`, subject `SUBJECT`.
    pub fn web() -> WebDeps {
        WebDeps {
            origin: ORIGIN.to_owned(),
            subject: SUBJECT.to_owned(),
            trusted_proxy: None,
        }
    }
}

/// A to-do as the API's contract has it.
pub fn todo(id: &str, state: &str) -> Value {
    json!({
        "id": id, "title": "Answer Marie", "text": "Marie asks for the Q3 invoice", "source": "panel",
        "sources": [], "subjects": [], "state": state, "level": "NONE", "postponed_until": null,
        "note": "", "recorded_by": "panel", "created_ts": T0, "state_ts": T0, "seen_ts": null,
        "channel": "panel", "cited_ts": null, "band": "needs", "unseen": true, "commitment": null,
        "due_ts": null,
    })
}

/// A follow-up as the API's contract has it.
pub fn followup() -> Value {
    json!({
        "id": 7, "todo_id": "a1", "kind": "decision",
        "target": {"channel": "slack", "msg_id": "m1", "permalink": null, "sender": "Ann", "msg_ts": 1.0, "chat": null},
        "decision": null, "calendar": null, "commitment": null, "state": "ready",
        "answer": "yes", "draft": "Yes.", "comment": null, "event_id": null, "current": null, "scout": null,
        "dispatched_ts": null, "result": null, "error": null, "created_ts": 1.0, "updated_ts": 2.0
    })
}

/// A signed-in session: its cookie header and its CSRF token.
#[derive(Debug, Clone)]
pub struct Session {
    pub cookie: String,
    pub csrf: String,
}

/// A session row for `SUBJECT`, made as a login makes it (without the ceremony), at `now`.
pub fn sign_in(db: &Db, now: f64) -> Session {
    let (cookie, session) = create_session(db, SUBJECT, now).unwrap();
    Session {
        cookie: format!("overlord_sid={cookie}"),
        csrf: session.csrf,
    }
}

/// An answer: its status, headers, and body text.
#[derive(Debug)]
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub text: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {:?}", self.text))
    }

    pub fn error(&self) -> String {
        self.json()["error"].as_str().unwrap_or("").to_owned()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

/// Who a request goes as.
#[derive(Debug, Clone)]
pub enum As {
    Nobody,
    Bearer,
    /// A raw `authorization` header.
    Header(String),
    /// A session, from `ORIGIN`, its CSRF token sent.
    Session(Session),
}

/// One request through `app`, from 127.0.0.1.
pub async fn send(
    app: &Router,
    method: Method,
    path: &str,
    who: &As,
    body: Option<&str>,
) -> Answer {
    send_raw(
        app,
        method,
        path,
        who,
        body.map(|b| b.as_bytes().to_vec()),
        None,
        &[],
    )
    .await
}

/// [`send`] with extra request headers.
pub async fn send_with(
    app: &Router,
    method: Method,
    path: &str,
    who: &As,
    body: Option<&str>,
    headers: &[(&str, &str)],
) -> Answer {
    send_raw(
        app,
        method,
        path,
        who,
        body.map(|b| b.as_bytes().to_vec()),
        None,
        headers,
    )
    .await
}

async fn send_raw(
    app: &Router,
    method: Method,
    path: &str,
    who: &As,
    body: Option<Vec<u8>>,
    content_type: Option<&str>,
    headers: &[(&str, &str)],
) -> Answer {
    let sent = method.clone();
    let mut req = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    match who {
        As::Nobody => {}
        As::Bearer => req = req.header("authorization", format!("Bearer {TOKEN}")),
        As::Header(h) => req = req.header("authorization", h.as_str()),
        As::Session(s) => {
            req = req
                .header("cookie", s.cookie.as_str())
                .header("origin", ORIGIN)
                .header("x-overlord-csrf", s.csrf.as_str());
        }
    }
    if let Some(content_type) = content_type {
        req = req.header("content-type", content_type);
    }
    let mut req = req.body(body.map_or_else(Body::empty, Body::from)).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let answer = Answer {
        status,
        headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    };
    conforms(&sent, path, &answer);
    answer
}

/// The documented operation `path` (as sent, query and all) lands on: its template with the most fixed segments, as
/// the router prefers `/todos/ids` to `/todos/{id}`.
fn operation(path: &str) -> Option<String> {
    let path = path.split('?').next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    document()["paths"]
        .as_object()?
        .keys()
        .filter(|template| {
            let segs: Vec<&str> = template.split('/').collect();
            segs.len() == parts.len()
                && segs
                    .iter()
                    .zip(&parts)
                    .all(|(s, p)| s == p || (s.starts_with('{') && !p.is_empty()))
        })
        .max_by_key(|template| template.split('/').filter(|s| !s.starts_with('{')).count())
        .cloned()
}

/// Each documented answer's compiled schema, by `METHOD path status`; `None` when it declares no JSON body.
static CONTRACTS: LazyLock<Mutex<HashMap<String, Option<Arc<jsonschema::Validator>>>>> =
    LazyLock::new(Mutex::default);

/// A 2xx JSON answer fits the schema the generated document declares for it: the hand-written answer types
/// (`api::schema`) cannot drift from what the handlers serialise without a test failing here.
fn conforms(method: &Method, path: &str, answer: &Answer) {
    let json = answer
        .header("content-type")
        .is_some_and(|t| t.starts_with("application/json"));
    if !answer.status.is_success() || !json {
        return;
    }
    let Some(template) = operation(path) else {
        return;
    };
    let method = if *method == Method::HEAD {
        "get".to_owned()
    } else {
        method.as_str().to_ascii_lowercase()
    };
    let key = format!("{method} {template} {}", answer.status.as_u16());
    let validator = CONTRACTS
        .lock()
        .unwrap()
        .entry(key.clone())
        .or_insert_with(|| {
            let doc = document();
            let schema = doc["paths"][&template][&method]["responses"]
                [answer.status.as_str()]["content"]["application/json"]["schema"]
                .as_object()?;
            let mut root = schema.clone();
            root.insert("components".to_owned(), doc["components"].clone());
            Some(Arc::new(
                jsonschema::draft202012::new(&Value::Object(root)).unwrap(),
            ))
        })
        .clone();
    let Some(validator) = validator else {
        return;
    };
    let value: Value = serde_json::from_str(&answer.text).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&value)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "{key}: the answer does not fit the document:\n{}\n{}",
        errors.join("\n"),
        answer.text
    );
}

/// A bearer GET.
pub async fn get(app: &Router, path: &str) -> Answer {
    send(app, Method::GET, path, &As::Bearer, None).await
}

/// A bearer POST of `body`'s JSON.
pub async fn post(app: &Router, path: &str, body: &Value) -> Answer {
    send(
        app,
        Method::POST,
        path,
        &As::Bearer,
        Some(&body.to_string()),
    )
    .await
}

/// The API over `deps`.
pub fn app(deps: ApiDeps) -> Router {
    serve_app(deps, None)
}

/// One `web_audit` row: `(subject, verb, target, outcome, detail)`.
pub type AuditRow = (
    Option<String>,
    String,
    Option<String>,
    String,
    Option<String>,
);

/// The newest `web_audit` rows, newest first.
pub fn audit_rows(db: &Db) -> Vec<AuditRow> {
    let mut stmt = db
        .conn()
        .prepare("SELECT subject, verb, target, outcome, detail FROM web_audit ORDER BY id DESC")
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// The login runner of a test's API: it starts no omp and refuses every login.
#[derive(Debug)]
pub struct NoOmpLogin;

impl crate::mcp_auth::LoginRunner for NoOmpLogin {
    fn start<'a>(
        &'a self,
        _: &'a overlord_core::Env,
        name: &'a str,
    ) -> crate::rpc::backend::BoxFuture<'a, crate::mcp_auth::StartedLogin> {
        Box::pin(async move {
            Err(overlord_core::Error::refused(format!(
                "{name}: no omp in this test"
            )))
        })
    }
}
