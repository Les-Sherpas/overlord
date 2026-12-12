//! A fake Vigie answered in the test's own process: an in-process HTTP route (no socket) on an origin of its own,
//! answering `/v1` routes from a script and recording every request's method, path, query, headers and raw body. A
//! route answers from its queue of one-shot answers ([`FakeVigie::push`]), else from its standing answer
//! ([`FakeVigie::route`]), else 404 `{"error": "no scripted route: <METHOD> <path>"}`. [`FakeVigie::require_token`]
//! makes every route answer 401 unless the request carries that bearer token. An answer is JSON unless it names its
//! own `content-type` ([`Answer::bytes`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::HttpRoute;
use serde_json::{Value, json};

/// One scripted answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    /// Extra response headers.
    pub headers: Vec<(String, String)>,
    /// How long the fake waits before it answers (a call that must time out waits longer than its timeout).
    pub delay: Duration,
}

impl Answer {
    /// `status` with `body` as JSON.
    pub fn json(status: u16, body: &Value) -> Answer {
        Answer::text(status, body.to_string())
    }

    /// `status` with `body` as it is.
    pub fn text(status: u16, body: impl Into<String>) -> Answer {
        Answer {
            status,
            body: body.into().into_bytes(),
            headers: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    /// 200 `{}`.
    pub fn ok() -> Answer {
        Answer::json(200, &json!({}))
    }

    /// `status` with `body`'s bytes as `content_type`: an icon.
    pub fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Answer {
        Answer {
            status,
            body,
            headers: vec![("content-type".to_owned(), content_type.to_owned())],
            delay: Duration::ZERO,
        }
    }

    #[must_use]
    pub fn delayed(mut self, delay: Duration) -> Answer {
        self.delay = delay;
        self
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Answer {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// One request the fake received.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    pub method: String,
    /// The path without its query.
    pub path: String,
    /// The query as sent, without its `?`.
    pub query: String,
    /// Header names lower-cased.
    pub headers: BTreeMap<String, String>,
    /// The body as sent, lossy UTF-8.
    pub body: String,
    /// The body's bytes as sent.
    pub raw: Vec<u8>,
}

impl Recorded {
    /// The body as JSON (`Null` when it is none).
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// The query's pairs, percent-decoded, in order.
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        self.query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                (decode(k), decode(v))
            })
            .collect()
    }
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                at += 1;
            }
            _ => {
                out.push(b);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug, Default)]
struct State {
    /// By `METHOD path`.
    once: BTreeMap<String, VecDeque<Answer>>,
    standing: BTreeMap<String, Answer>,
    requests: Vec<Recorded>,
    token: Option<String>,
}

/// The fake; it answers every environment that shares the table it was served on.
#[derive(Debug, Clone)]
pub struct FakeVigie {
    origin: String,
    state: Arc<Mutex<State>>,
}

fn key(method: &str, path: &str) -> String {
    format!("{} {path}", method.to_ascii_uppercase())
}

impl FakeVigie {
    /// A fresh fake on an origin of its own, served on `env`'s network (and every clone of `env`).
    pub fn start(env: &Env) -> FakeVigie {
        let fake = FakeVigie {
            origin: crate::fake_origin(),
            state: Arc::new(Mutex::new(State::default())),
        };
        let state = Arc::clone(&fake.state);
        env.http_routes().serve(
            &fake.origin,
            HttpRoute::from_async(move |request| answer(Arc::clone(&state), request)),
        );
        fake
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `http://127.0.0.1:<port>`: what `vigie.url` is set to. Nothing listens there; the route answers it.
    pub fn url(&self) -> String {
        self.origin.clone()
    }

    /// `method path` (the path as Vigie serves it, `/v1/todos`) answers `answer` every time its one-shot queue is empty.
    pub fn route(&self, method: &str, path: &str, answer: Answer) {
        self.state().standing.insert(key(method, path), answer);
    }

    /// `method path` answers `answer` once, before any standing answer.
    pub fn push(&self, method: &str, path: &str, answer: Answer) {
        self.state()
            .once
            .entry(key(method, path))
            .or_default()
            .push_back(answer);
    }

    /// Every route answers 401 unless the request carries `Authorization: Bearer <token>`.
    pub fn require_token(&self, token: &str) {
        self.state().token = Some(token.to_owned());
    }

    /// Every request so far, in order.
    pub fn requests(&self) -> Vec<Recorded> {
        self.state().requests.clone()
    }

    /// The requests to `method path`.
    pub fn requests_to(&self, method: &str, path: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.method.eq_ignore_ascii_case(method) && r.path == path)
            .collect()
    }
}

/// One request, one reply: recorded, then answered from the script.
async fn answer(
    state: Arc<Mutex<State>>,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let recorded = record(request);
    let route = key(&recorded.method, &recorded.path);
    let answer = {
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        state.requests.push(recorded.clone());
        let carried = recorded
            .header("authorization")
            .and_then(|h| h.strip_prefix("Bearer "));
        if state.token.as_deref().is_some_and(|t| carried != Some(t)) {
            Answer::json(401, &json!({"error": "missing or wrong bearer token"}))
        } else if let Some(answer) = state.once.get_mut(&route).and_then(VecDeque::pop_front) {
            answer
        } else if let Some(answer) = state.standing.get(&route) {
            answer.clone()
        } else {
            Answer::json(
                404,
                &json!({"error": format!("no scripted route: {} {}", recorded.method, recorded.path)}),
            )
        }
    };
    if !answer.delay.is_zero() {
        tokio::time::sleep(answer.delay).await;
    }
    crate::json_reply(answer.status, &answer.headers, answer.body)
}

fn record(request: http::Request<Vec<u8>>) -> Recorded {
    let (head, body) = request.into_parts();
    Recorded {
        method: head.method.as_str().to_owned(),
        path: head.uri.path().to_owned(),
        query: head.uri.query().unwrap_or_default().to_owned(),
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
        body: String::from_utf8_lossy(&body).into_owned(),
        raw: body,
    }
}
