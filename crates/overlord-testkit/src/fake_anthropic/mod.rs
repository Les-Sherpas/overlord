//! A fake Anthropic Messages API answered in process, on an origin of its own on a test's network
//! ([`Env::http_routes`]): no socket. It answers
//! `POST /v1/messages` (a whole SSE body when the request asks `stream: true`, else JSON) from a script of replies, and
//! `GET /v1/models` (paged), recording every request's headers and body. [`FakeAnthropic::write_models_yml`] points a
//! provider of an agent dir's `models.yml` at it; the same server is a fake Mimic: it serves `GET /status` and
//! `GET /requests` from a script, can require a key, and [`FakeAnthropic::mimic_env`] builds the `Env` of an overlordd
//! that talks to it. [`FakeAnthropic::serve_hub_instances`] makes it a fake Mimic hub too: its instance admin
//! (`POST /control/hub/instances`, `DELETE /control/hub/instances/{name}`) for one admin key, whose minted keys the
//! gateway then takes until they are removed.

mod sse;

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::Env;
use overlord_core::http::{HttpRoute, HttpRoutes};
use serde_json::{Value, json};

/// The key the written `models.yml` gives the provider.
pub const API_KEY: &str = "sk-fake-anthropic";
/// The token the `control.json` [`FakeAnthropic::mimic_env`] writes names for Mimic's control API.
pub const CONTROL_TOKEN: &str = "fake-control-token";

/// One scripted answer to `POST /v1/messages`.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// A whole message (`content`, `stop_reason`, `usage`…): JSON as is, or streamed as SSE events.
    Message(Value),
    /// An HTTP error: `{"type":"error","error":{"type": kind,"message"}}` with `status`, and `retry-after` when set.
    Error {
        status: u16,
        kind: String,
        message: String,
        retry_after: Option<String>,
    },
    /// A stream that starts (`message_start`), then sends an SSE `error` event; a JSON call gets it as a 500.
    SseError { kind: String, message: String },
    /// No answer at all: the call ends only when the client's own timeout does.
    Stall,
    /// A stream of the message whose body ends right after its first content delta; a JSON call gets the whole
    /// message.
    Cut(Value),
}

/// A message answering `text`, stopped on `end_turn`.
pub fn text(text: &str) -> Reply {
    message(&[json!({"type": "text", "text": text})], "end_turn")
}

/// A message of `blocks`, stopped on `stop_reason`.
pub fn message(blocks: &[Value], stop_reason: &str) -> Reply {
    Reply::Message(json!({
        "id": "msg_fake",
        "type": "message",
        "role": "assistant",
        "model": "fake",
        "content": blocks,
        "stop_reason": stop_reason,
        "stop_sequence": null,
        "usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0},
    }))
}

/// An HTTP error reply.
pub fn error(status: u16, kind: &str, message: &str) -> Reply {
    Reply::Error {
        status,
        kind: kind.to_owned(),
        message: message.to_owned(),
        retry_after: None,
    }
}

/// One request the fake received.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    pub method: String,
    /// The path with its query.
    pub path: String,
    /// Header names lower-cased.
    pub headers: BTreeMap<String, String>,
    /// The JSON body (`Null` without one).
    pub body: Value,
}

#[derive(Debug)]
struct State {
    script: VecDeque<Reply>,
    fallback: Reply,
    requests: Vec<Recorded>,
    models: Vec<String>,
    /// `max_input_tokens` and `max_tokens` a listed model carries, by id; a model without lists neither.
    limits: BTreeMap<String, (u64, u64)>,
    page: usize,
    /// What `GET /v1/models` answers instead of its pages: an error status and its message.
    models_error: Option<(u16, String)>,
    /// `GET /status`'s body (Mimic's usage status); none: the route is not served (404).
    status: Option<Value>,
    /// `GET /requests`'s body; none: the route is not served (404).
    requests_body: Option<Value>,
    /// When some, a request must carry it (`authorization: Bearer …` or `x-api-key`) or is answered 401.
    required_key: Option<String>,
    /// The hub's instance admin, once [`FakeAnthropic::serve_hub_instances`] serves it; none: those routes 404.
    hub: Option<Hub>,
}

/// A fake Mimic hub's instances.
#[derive(Debug)]
struct Hub {
    /// The key the instance routes take; any other is answered 401 with `x-mimic-hub-refused: 1`.
    admin_key: String,
    /// Each instance's key, by name.
    instances: BTreeMap<String, String>,
    /// How many keys it minted, so each is new.
    minted: u32,
    /// What the instance routes answer instead: an error status.
    error: Option<u16>,
}

/// The fake; it answers every environment that shares the network it was served on.
#[derive(Debug, Clone)]
pub struct FakeAnthropic {
    origin: String,
    port: u16,
    routes: HttpRoutes,
    state: Arc<Mutex<State>>,
}

/// A fresh origin on `env`'s network where nothing listens: a request to it fails as a refused connection does.
pub fn refused_origin(env: &Env) -> String {
    let origin = crate::fake_origin();
    env.http_routes().serve(&origin, HttpRoute::Refused);
    origin
}

impl FakeAnthropic {
    /// A fresh fake on an origin of its own, served on `env`'s network (and every clone of `env`). With an empty
    /// script it answers `text("ok")`.
    ///
    /// # Panics
    ///
    /// When the fake's origin has no port: [`crate::fake_origin`] always gives one.
    #[allow(clippy::expect_used)]
    pub fn start(env: &Env) -> FakeAnthropic {
        let origin = crate::fake_origin();
        let port = origin
            .rsplit_once(':')
            .and_then(|(_, port)| port.parse().ok())
            .expect("a fake origin ends in its port");
        let state = Arc::new(Mutex::new(State {
            script: VecDeque::new(),
            fallback: text("ok"),
            requests: Vec::new(),
            models: vec!["fake-model".to_owned()],
            limits: BTreeMap::new(),
            page: 2,
            models_error: None,
            status: None,
            requests_body: None,
            required_key: None,
            hub: None,
        }));
        let serving = Arc::clone(&state);
        env.http_routes().serve(
            &origin,
            HttpRoute::from_async(move |request| {
                let answered = answer(&serving, request);
                async move {
                    match answered {
                        Some(reply) => reply,
                        None => std::future::pending().await,
                    }
                }
            }),
        );
        FakeAnthropic {
            origin,
            port,
            routes: env.http_routes().clone(),
            state,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `http://127.0.0.1:<port>`: a provider's `baseUrl`. Nothing listens there; the route answers it.
    pub fn url(&self) -> String {
        self.origin.clone()
    }

    /// Queues `reply` for the next `POST /v1/messages`.
    pub fn push(&self, reply: Reply) {
        self.state().script.push_back(reply);
    }

    /// What an empty script answers.
    pub fn set_fallback(&self, reply: Reply) {
        self.state().fallback = reply;
    }

    /// The models `GET /v1/models` lists, `page` per page.
    pub fn set_models(&self, ids: &[&str], page: usize) {
        let mut state = self.state();
        state.models = ids.iter().map(|id| (*id).to_owned()).collect();
        state.page = page.max(1);
    }

    /// `GET /v1/models` lists `id` with its window (`max_input_tokens`) and its output limit (`max_tokens`).
    pub fn set_model_limits(&self, id: &str, max_input_tokens: u64, max_tokens: u64) {
        self.state()
            .limits
            .insert(id.to_owned(), (max_input_tokens, max_tokens));
    }

    /// `GET /v1/models` answers `status` (an `api_error`) when some, its pages again when none.
    pub fn fail_models(&self, status: Option<u16>) {
        self.state().models_error = status.map(|s| (s, "models unavailable".to_owned()));
    }

    /// `GET /v1/models` answers 503 as a hub with no account connected does, until [`FakeAnthropic::fail_models`].
    pub fn serve_no_account(&self) {
        self.state().models_error = Some((503, "the hub has no account connected".to_owned()));
    }

    /// `GET /status` answers `body` (Mimic's usage status), or 404 when none.
    pub fn set_status(&self, body: Option<Value>) {
        self.state().status = body;
    }

    /// `GET /requests` answers `body`, or 404 when none.
    pub fn set_requests(&self, body: Option<Value>) {
        self.state().requests_body = body;
    }

    /// Every route answers 401 unless the request carries `key`.
    pub fn require_key(&self, key: &str) {
        self.state().required_key = Some(key.to_owned());
    }

    /// Serve a Mimic hub's instance admin for `admin_key`: `POST /control/hub/instances {name}` mints a key
    /// (`201 {name, key}`, `409` for a name taken), `DELETE /control/hub/instances/{name}` removes it (`204`, `404` with
    /// an `error` for a name it does not hold). While an instance holds its key, the gateway takes that key as it takes
    /// [`FakeAnthropic::require_key`]'s.
    pub fn serve_hub_instances(&self, admin_key: &str) {
        self.state().hub = Some(Hub {
            admin_key: admin_key.to_owned(),
            instances: BTreeMap::new(),
            minted: 0,
            error: None,
        });
    }

    /// The instance routes answer `status` when some, as they should when none.
    pub fn fail_hub_instances(&self, status: Option<u16>) {
        if let Some(hub) = self.state().hub.as_mut() {
            hub.error = status;
        }
    }

    /// The hub's instances, by name, with their keys.
    pub fn hub_instances(&self) -> BTreeMap<String, String> {
        self.state()
            .hub
            .as_ref()
            .map_or_else(BTreeMap::new, |hub| hub.instances.clone())
    }

    /// The `Env` of a test overlordd whose Mimic is this fake, on the network the fake is served on: `mimic.url` in an `overlordd.json` of `dir`, the key
    /// [`API_KEY`] in `<dir>/state/mimic-key` (0600), the agent dir `<dir>/agent`, and Mimic's `control.json` under
    /// `dir` as HOME naming this fake as its control API, with the token [`CONTROL_TOKEN`].
    ///
    /// # Panics
    ///
    /// When `dir` cannot be written.
    #[allow(clippy::expect_used)]
    pub fn mimic_env(&self, dir: &Path) -> Env {
        let state = dir.join("state");
        std::fs::create_dir_all(&state).expect("the state dir");
        std::fs::create_dir_all(dir.join("agent")).expect("the agent dir");
        std::fs::write(
            dir.join("overlordd.json"),
            json!({"OVERLORD_MIMIC_URL": self.url()}).to_string(),
        )
        .expect("overlordd.json");
        let key = state.join("mimic-key");
        std::fs::write(&key, format!("{API_KEY}\n")).expect("the key file");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600))
            .expect("the key file's mode");
        let control = dir.join("Library/Application Support/SherpasProxy");
        std::fs::create_dir_all(&control).expect("Mimic's state dir");
        std::fs::write(
            control.join("control.json"),
            json!({"port": self.port, "token": CONTROL_TOKEN}).to_string(),
        )
        .expect("control.json");
        let root = dir.to_string_lossy().into_owned();
        Env::empty()
            .with_http_routes(self.routes.clone())
            .with("HOME", root.clone())
            .with("TMPDIR", root.clone())
            .with("PATH", "/usr/bin:/bin")
            .with("OVERLORD_UNDER_TEST", "1")
            .with("OVERLORD_STATE_DIR", format!("{root}/state"))
            .with("OVERLORD_DAEMON_CONFIG", format!("{root}/overlordd.json"))
            .with("OVERLORD_AGENT_DIR", format!("{root}/agent"))
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<Recorded> {
        self.state().requests.clone()
    }

    /// The `POST /v1/messages` requests so far.
    pub fn messages(&self) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.path.starts_with("/v1/messages"))
            .collect()
    }

    /// A `models.yml` whose provider `name` is this fake (`anthropic-messages`, key [`API_KEY`]) listing `models`
    /// (each a YAML flow map such as `{ id: m, reasoning: false }`, or a bare id).
    pub fn models_yml(&self, name: &str, models: &[&str]) -> String {
        let mut out = format!(
            "providers:\n  {name}:\n    baseUrl: {}\n    api: anthropic-messages\n    apiKey: {API_KEY}\n    models:\n",
            self.url()
        );
        for model in models {
            let _ = if model.starts_with('{') {
                writeln!(out, "      - {model}")
            } else {
                writeln!(out, "      - {{ id: {model} }}")
            };
        }
        if models.is_empty() {
            out.push_str("      []\n");
        }
        out
    }

    /// [`FakeAnthropic::models_yml`] written as `<agent_dir>/models.yml` (the dir created); its path.
    ///
    /// # Panics
    ///
    /// When the file cannot be written.
    #[allow(clippy::expect_used)]
    pub fn write_models_yml(&self, agent_dir: &Path, name: &str, models: &[&str]) -> PathBuf {
        std::fs::create_dir_all(agent_dir).expect("the agent dir");
        let path = agent_dir.join("models.yml");
        std::fs::write(&path, self.models_yml(name, models)).expect("models.yml");
        path
    }
}

/// One request, one whole reply: recorded, then answered from the script; `None` for a stall, which never answers.
fn answer(
    state: &Mutex<State>,
    request: http::Request<Vec<u8>>,
) -> Option<http::Response<Vec<u8>>> {
    let recorded = record(request);
    let lock = || state.lock().unwrap_or_else(PoisonError::into_inner);
    lock().requests.push(recorded.clone());
    let route = recorded
        .path
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    if route.starts_with("/control/hub/instances") {
        return Some(hub_answer(&mut lock(), &recorded, &route));
    }
    let refused = {
        let state = lock();
        state.required_key.as_deref().is_some_and(|key| {
            !carries(&recorded, key)
                && !state
                    .hub
                    .as_ref()
                    .is_some_and(|hub| hub.instances.values().any(|k| carries(&recorded, k)))
        })
    };
    if refused {
        return Some(failure(401, "authentication_error", "invalid x-api-key"));
    }
    let route = route.as_str();
    if recorded.method == "GET" && matches!(route, "/status" | "/requests") {
        let body = {
            let state = lock();
            if route == "/status" {
                state.status.clone()
            } else {
                state.requests_body.clone()
            }
        };
        return Some(match body {
            Some(body) => reply(200, &[], &body.to_string()),
            None => failure(404, "not_found_error", &recorded.path),
        });
    }
    if recorded.method == "GET" && route.starts_with("/v1/models") {
        let (page, failed) = {
            let state = lock();
            (
                models_page(&state.models, &state.limits, state.page, &recorded.path),
                state.models_error.clone(),
            )
        };
        return Some(match failed {
            Some((status, message)) => failure(status, "api_error", &message),
            None => reply(200, &[], &page.to_string()),
        });
    }
    if recorded.method != "POST" || !route.starts_with("/v1/messages") {
        return Some(failure(404, "not_found_error", &recorded.path));
    }
    let scripted = {
        let mut state = lock();
        let fallback = state.fallback.clone();
        state.script.pop_front().unwrap_or(fallback)
    };
    let streamed = recorded.body.get("stream").and_then(Value::as_bool) == Some(true);
    match scripted {
        Reply::Error {
            status,
            kind,
            message,
            retry_after,
        } => {
            let body = json!({"type": "error", "error": {"type": kind, "message": message}});
            let headers: Vec<(&str, &str)> = retry_after
                .as_deref()
                .map_or_default(|after| vec![("retry-after", after)]);
            Some(reply(status, &headers, &body.to_string()))
        }
        Reply::Message(message) | Reply::Cut(message) if !streamed => {
            Some(reply(200, &[], &message.to_string()))
        }
        Reply::Message(message) => Some(sse_reply(&sse::frames(&message))),
        Reply::Cut(message) => {
            let frames = sse::frames(&message);
            let cut = frames
                .find("event: content_block_delta")
                .and_then(|at| frames.get(at..)?.find("\n\n").map(|end| at + end + 2))
                .unwrap_or(frames.len());
            Some(sse_reply(frames.get(..cut).unwrap_or_default()))
        }
        Reply::SseError { kind, message } if streamed => {
            let error = json!({"type": "error", "error": {"type": kind, "message": message}});
            let frames = format!("{}{}", sse::start_frame(), sse::frame("error", &error));
            Some(sse_reply(&frames))
        }
        Reply::SseError { kind, message } => Some(failure(500, &kind, &message)),
        Reply::Stall => None,
    }
}

/// The hub's instance admin, as Mimic's `/control/hub/instances` routes answer (Mimic #197): 404 with no body while
/// not served, 403 for one of its instance keys that is not the admin key, 401 (and `x-mimic-hub-refused: 1`) for a key
/// it does not know.
fn hub_answer(state: &mut State, recorded: &Recorded, route: &str) -> http::Response<Vec<u8>> {
    let Some(hub) = state.hub.as_mut() else {
        return reply(404, &[], "");
    };
    if !carries(recorded, &hub.admin_key) {
        if hub.instances.values().any(|key| carries(recorded, key)) {
            let body = json!({"error": "this instance key is not an admin key"});
            return reply(403, &[], &body.to_string());
        }
        return reply(401, &[("x-mimic-hub-refused", "1")], "");
    }
    if let Some(status) = hub.error {
        return reply(status, &[], &json!({"error": "the hub failed"}).to_string());
    }
    let refused =
        |status: u16, error: String| reply(status, &[], &json!({"error": error}).to_string());
    match (
        recorded.method.as_str(),
        route.strip_prefix("/control/hub/instances"),
    ) {
        ("POST", Some("")) => {
            let Some(name) = recorded.body.get("name").and_then(Value::as_str) else {
                return refused(422, "missing field `name`".to_owned());
            };
            if hub.instances.contains_key(name) {
                return refused(409, format!("an instance named {name:?} already exists"));
            }
            hub.minted += 1;
            let key = format!("sk-hub-fake-{}", hub.minted);
            hub.instances.insert(name.to_owned(), key.clone());
            reply(201, &[], &json!({"name": name, "key": key}).to_string())
        }
        ("DELETE", Some(rest)) if rest.len() > 1 && rest.starts_with('/') => {
            let name = rest.get(1..).unwrap_or_default();
            if hub.instances.remove(name).is_some() {
                reply(204, &[], "")
            } else {
                refused(404, format!("no instance named {name:?}"))
            }
        }
        _ => reply(404, &[], ""),
    }
}

fn record(request: http::Request<Vec<u8>>) -> Recorded {
    let (head, body) = request.into_parts();
    Recorded {
        method: head.method.as_str().to_owned(),
        path: head
            .uri
            .path_and_query()
            .map_or_else(|| head.uri.path().to_owned(), |p| p.as_str().to_owned()),
        headers: head
            .headers
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect(),
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    }
}

fn reply(status: u16, headers: &[(&str, &str)], body: &str) -> http::Response<Vec<u8>> {
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    crate::json_reply(status, &headers, body.as_bytes().to_vec())
}

fn failure(status: u16, kind: &str, message: &str) -> http::Response<Vec<u8>> {
    let body = json!({"type": "error", "error": {"type": kind, "message": message}});
    reply(status, &[], &body.to_string())
}

fn sse_reply(frames: &str) -> http::Response<Vec<u8>> {
    reply(
        200,
        &[
            ("content-type", "text/event-stream"),
            ("cache-control", "no-cache"),
        ],
        frames,
    )
}

/// Whether the request carries `key` as Mimic takes it: `authorization: Bearer <key>` or `x-api-key: <key>`.
fn carries(request: &Recorded, key: &str) -> bool {
    request
        .headers
        .get("authorization")
        .is_some_and(|h| h.strip_prefix("Bearer ") == Some(key))
        || request.headers.get("x-api-key").is_some_and(|h| h == key)
}

/// `GET /v1/models` paged by `after_id`.
fn models_page(
    models: &[String],
    limits: &BTreeMap<String, (u64, u64)>,
    page: usize,
    path: &str,
) -> Value {
    let after = path
        .split_once('?')
        .map_or_default(|(_, query)| query)
        .split('&')
        .find_map(|pair| pair.strip_prefix("after_id="));
    let start = after
        .and_then(|after| models.iter().position(|m| m == after))
        .map_or(0, |at| at + 1);
    let rest = models.get(start..).unwrap_or_default();
    let taken: Vec<&String> = rest.iter().take(page).collect();
    json!({
        "data": taken.iter().map(|id| {
            let mut model = json!({"type": "model", "id": id, "display_name": format!("Fake {id}")});
            if let (Some((input, output)), Some(fields)) = (limits.get(id.as_str()), model.as_object_mut()) {
                fields.insert("max_input_tokens".to_owned(), json!(input));
                fields.insert("max_tokens".to_owned(), json!(output));
            }
            model
        }).collect::<Vec<_>>(),
        "has_more": rest.len() > taken.len(),
        "first_id": taken.first(),
        "last_id": taken.last(),
    })
}
