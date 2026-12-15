//! HTTP for every source overlord reads: one JSON client, one error that carries the status, the
//! body's reason and the `Retry-After` header, and the two encodings the sources share (a query string, an SSE reply's
//! JSON). No config, no secrets, no retry policy: those belong to the caller.
//!
//! The pure helpers are always built; [`HttpClient`] is under `rt`. The client answers an origin the
//! [`Env`](crate::Env) routes ([`Env::with_http_route`](crate::Env::with_http_route)) in this process, with no
//! socket: that is how a unit test stands a fake in for a server.
//! A test's environment is sealed ([`HttpRoutes::sealed`], `OVERLORD_UNDER_TEST`): any request to an origin it does not
//! route is refused before a connection, so no test reaches the network.
//! [`JSON_HEADERS`] is the one `content-type` pair a JSON request or reply carries.

use crate::json::{js_trim, slice_utf16};
use serde_json::Value;
use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

/// What an in-process handler answers, later: the future of a whole reply.
pub type InProcessReply = Pin<Box<dyn Future<Output = http::Response<Vec<u8>>> + Send>>;

/// A server stood in by a function: the request, body and all, to its reply.
pub type InProcessHandler = Arc<dyn Fn(http::Request<Vec<u8>>) -> InProcessReply + Send + Sync>;

/// What a routed origin does with a request.
#[derive(Clone)]
pub enum HttpRoute {
    /// The handler answers it.
    Answer(InProcessHandler),
    /// Nothing listens: the request fails as a refused connection does, before any reply.
    Refused,
}

impl std::fmt::Debug for HttpRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            HttpRoute::Answer(_) => "HttpRoute::Answer",
            HttpRoute::Refused => "HttpRoute::Refused",
        })
    }
}

impl HttpRoute {
    /// A route answered by a function that never waits.
    pub fn from_fn(
        handler: impl Fn(http::Request<Vec<u8>>) -> http::Response<Vec<u8>> + Send + Sync + 'static,
    ) -> HttpRoute {
        HttpRoute::Answer(Arc::new(move |request| {
            let reply = handler(request);
            Box::pin(std::future::ready(reply))
        }))
    }

    /// A route answered by an async function: it may wait, hold a lock across an await, or never answer.
    pub fn from_async<Fut>(
        handler: impl Fn(http::Request<Vec<u8>>) -> Fut + Send + Sync + 'static,
    ) -> HttpRoute
    where
        Fut: Future<Output = http::Response<Vec<u8>>> + Send + 'static,
    {
        HttpRoute::Answer(Arc::new(move |request| Box::pin(handler(request))))
    }
}

/// The origins answered in this process, keyed as `Url::origin().ascii_serialization()` prints them
/// (`http://vigie.test`, `http://127.0.0.1:7380`: scheme, host, and the port unless it is the scheme's default).
/// Sealed: an origin it does not route is refused instead of reached.
///
/// One table is shared by every clone of the [`Env`](crate::Env) that holds it: a fake started after a test built its
/// environment still answers that environment's requests once [`HttpRoutes::serve`] registered it.
#[derive(Clone, Default)]
pub struct HttpRoutes {
    table: Arc<Mutex<RouteTable>>,
}

#[derive(Clone, Default)]
struct RouteTable {
    routes: BTreeMap<String, HttpRoute>,
    sealed: bool,
}

fn origin_key(origin: &str) -> String {
    origin.trim_end_matches('/').to_owned()
}

impl HttpRoutes {
    /// No route, and every other origin refused: a test's network.
    pub fn sealed() -> HttpRoutes {
        HttpRoutes {
            table: Arc::new(Mutex::new(RouteTable {
                routes: BTreeMap::new(),
                sealed: true,
            })),
        }
    }

    /// A table of its own holding these routes and `origin` routed to `route`, sealed; this one is unchanged.
    #[must_use]
    pub fn with(&self, origin: &str, route: HttpRoute) -> HttpRoutes {
        let mut table = self.lock().clone();
        table.routes.insert(origin_key(origin), route);
        table.sealed = true;
        HttpRoutes {
            table: Arc::new(Mutex::new(table)),
        }
    }

    /// Routes `origin` to `route` in this shared table, for every environment holding it, and seals it.
    pub fn serve(&self, origin: &str, route: HttpRoute) {
        let mut table = self.lock();
        table.routes.insert(origin_key(origin), route);
        table.sealed = true;
    }

    /// The route of `origin`, when one is set.
    pub fn get(&self, origin: &str) -> Option<HttpRoute> {
        self.lock().routes.get(origin).cloned()
    }

    /// Whether an origin with no route is refused.
    pub fn is_sealed(&self) -> bool {
        self.lock().sealed
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RouteTable> {
        self.table
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl PartialEq for HttpRoutes {
    /// The same table, or two with no route sealed alike: handlers have no equality of their own.
    fn eq(&self, other: &HttpRoutes) -> bool {
        if Arc::ptr_eq(&self.table, &other.table) {
            return true;
        }
        let (mine, theirs) = (self.lock(), other.lock());
        mine.sealed == theirs.sealed && mine.routes.is_empty() && theirs.routes.is_empty()
    }
}

impl Eq for HttpRoutes {}

impl std::fmt::Debug for HttpRoutes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let table = self.lock();
        f.debug_struct("HttpRoutes")
            .field("origins", &table.routes.keys().collect::<Vec<_>>())
            .field("sealed", &table.sealed)
            .finish()
    }
}

/// The one JSON content type: header names and values are compared case-insensitively, so one spelling serves all.
pub const JSON_CONTENT_TYPE: &str = "application/json";

/// A JSON request's headers, to pass as they are or extend (`ntfy`'s `Authorization`).
pub const JSON_HEADERS: [(&str, &str); 1] = [("content-type", JSON_CONTENT_TYPE)];

/// Whether a method only reads: the API gate skips a session's CSRF check for these, and the shell guards let a
/// `gh api`/`curl` call with one through as a read. OPTIONS is not one: `cors()` answers preflights before the gate.
pub(crate) fn is_safe_method(method: &str) -> bool {
    method == "GET" || method == "HEAD"
}

/// What an error body says: its message, and the machine reason when it names one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiErrorBody {
    pub message: String,
    pub reason: Option<String>,
}

/// The most of a body an error message quotes, in UTF-16 units (`text.slice(0, 300)`).
const BODY_QUOTE_MAX: usize = 300;

/// Google's `{error:{message, errors:[{reason}]}}`, or the OAuth endpoint's `{error, error_description}`; a body in
/// neither shape is quoted (300 UTF-16 units); an empty body is `None`.
pub fn api_error_body(raw: &str) -> Option<ApiErrorBody> {
    let text = js_trim(raw);
    if text.is_empty() {
        return None;
    }
    let quoted = || slice_utf16(text, BODY_QUOTE_MAX).to_owned();
    let parsed: Option<Value> = serde_json::from_str(text).ok();
    match parsed.as_ref().and_then(|parsed| parsed.get("error")) {
        Some(Value::String(error)) => {
            let message = match parsed.as_ref().and_then(|p| p.get("error_description")) {
                Some(Value::String(described)) => described.clone(),
                _ => error.clone(),
            };
            Some(ApiErrorBody {
                message,
                reason: Some(error.clone()),
            })
        }
        Some(held @ (Value::Object(_) | Value::Array(_))) => {
            let message = match held.get("message") {
                Some(Value::String(message)) => message.clone(),
                _ => quoted(),
            };
            let reason = match held.get("errors") {
                Some(Value::Array(errors)) => errors
                    .first()
                    .and_then(|first| first.get("reason"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                _ => None,
            };
            Some(ApiErrorBody { message, reason })
        }
        // Not JSON, or no `error`: the body is still the best diagnosis available.
        _ => Some(ApiErrorBody {
            message: quoted(),
            reason: None,
        }),
    }
}

/// A non-2xx reply from an HTTP source; `retry_after` is the header, when the source sent one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpError {
    pub status: u16,
    pub retry_after: Option<String>,
    /// Google's machine reason (`rateLimitExceeded`, `accessNotConfigured`, …), when the body named one.
    pub reason: Option<String>,
    pub message: String,
}

impl HttpError {
    /// `HTTP Error <status>`, then `: <message>` and ` (<reason>)` when the body gave them.
    pub fn new(status: u16, retry_after: Option<String>, body: Option<ApiErrorBody>) -> HttpError {
        match body {
            Some(body) => HttpError {
                status,
                retry_after,
                message: match &body.reason {
                    Some(reason) if !reason.is_empty() => {
                        format!("HTTP Error {status}: {} ({reason})", body.message)
                    }
                    _ => format!("HTTP Error {status}: {}", body.message),
                },
                reason: body.reason,
            },
            None => HttpError {
                status,
                retry_after,
                reason: None,
                message: format!("HTTP Error {status}"),
            },
        }
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpError {}

/// `encodeURIComponent`: what it keeps, every other byte of the UTF-8 percent-encoded in uppercase hex.
pub fn encode_uri_component(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a String cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `urllib.parse.urlencode` for a query string, each side `encodeURIComponent`-encoded.
pub fn urlencode(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                encode_uri_component(key),
                encode_uri_component(value)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Python's `_sse_json`: a JSON body, or the last `data:` line of an SSE reply. Only the tests read it.
#[cfg(test)]
pub fn sse_json(raw: &str) -> Result<Value, serde_json::Error> {
    let trimmed = raw.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let text = if trimmed.starts_with("event:") || trimmed.starts_with("data:") {
        raw.split('\n')
            .filter_map(|line| line.strip_prefix("data:"))
            .next_back()
            .unwrap_or("")
    } else {
        raw
    };
    serde_json::from_str(text)
}

#[cfg(feature = "rt")]
pub use client::{BytesReply, HttpClient, HttpFailure, Reply};

#[cfg(feature = "rt")]
mod client {
    use super::{HttpError, HttpRoute, api_error_body};
    use crate::{Env, Error};
    use serde_json::Value;
    use std::time::Duration;

    /// Why a request gave no JSON.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum HttpFailure {
        /// A non-2xx reply.
        Status(HttpError),
        /// No reply (DNS, connect, TLS, timeout), an unparseable URL, or a 2xx body that is not JSON.
        Transport(String),
        /// A sealed environment stopped the request before any connection: no route answers its origin.
        Refused(String),
    }

    impl std::fmt::Display for HttpFailure {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                HttpFailure::Status(error) => error.fmt(f),
                HttpFailure::Transport(text) | HttpFailure::Refused(text) => f.write_str(text),
            }
        }
    }

    impl std::error::Error for HttpFailure {}

    /// A request that got no reply, its causes joined (`error sending request for url (…): client error (Connect):
    /// tcp connect error: Connection refused …`): reqwest's own text stops at the first, the same for DNS, connect
    /// and TLS failures.
    fn transport(e: &reqwest::Error) -> HttpFailure {
        let mut text = e.to_string();
        let mut cause = std::error::Error::source(e);
        while let Some(c) = cause {
            let shown = c.to_string();
            if !text.ends_with(&shown) {
                text = format!("{text}: {shown}");
            }
            cause = c.source();
        }
        HttpFailure::Transport(text)
    }

    /// A reply of any status, unparsed: what [`HttpClient::raw`] answers.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct RawReply {
        pub status: u16,
        /// Every header, its name lower-cased (as reqwest gives it), in the order received.
        pub headers: Vec<(String, String)>,
        pub body: String,
    }

    /// A reply of any status with its body as bytes, unread: what [`HttpClient::bytes`] answers, an image's included.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BytesReply {
        pub status: u16,
        /// Every header, its name lower-cased, in the order received.
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    /// A reply as it came, whatever its status: what a caller reads that must never quote the whole body.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Reply {
        pub status: u16,
        /// The `Retry-After` header, when the source sent one.
        pub retry_after: Option<String>,
        /// The body, lossy UTF-8.
        pub body: String,
    }

    impl Reply {
        /// A 2xx status (`Response.ok`).
        pub fn ok(&self) -> bool {
            (200..300).contains(&self.status)
        }
    }

    /// The first `Retry-After` of `headers`, whose names are lower-cased.
    pub(super) fn retry_after(headers: &[(String, String)]) -> Option<String> {
        headers
            .iter()
            .find_map(|(name, value)| (name == "retry-after").then(|| value.clone()))
    }

    /// One reply, whoever answered it: a server or an in-process handler.
    struct Exchange {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    /// The client's default timeout, and what an in-process handler is held to.
    const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

    /// `httpJson`'s client: overlord's own User-Agent, a 60 s timeout, and the environment's routes: an origin it
    /// routes is answered in process, any other is refused when the environment is sealed, else reached.
    #[derive(Debug, Clone)]
    pub struct HttpClient {
        client: reqwest::Client,
        routes: super::HttpRoutes,
        /// `OVERLORD_UNDER_TEST` was set, or the routes are sealed: an unrouted origin is refused.
        sealed: bool,
    }

    impl HttpClient {
        pub fn new(env: &Env) -> Result<HttpClient, Error> {
            let client = reqwest::Client::builder()
                .user_agent("overlord/1")
                .timeout(DEFAULT_TIMEOUT)
                .build()
                .map_err(Error::internal)?;
            Ok(HttpClient::routed(client, env))
        }

        /// This client's connection pool under `env`'s routes and sealing: a process may share one pool while
        /// each caller's environment (a test's in-process fakes) decides where a request goes.
        #[must_use]
        pub fn routed_by(&self, env: &Env) -> HttpClient {
            HttpClient::routed(self.client.clone(), env)
        }

        fn routed(client: reqwest::Client, env: &Env) -> HttpClient {
            let routes = env.http_routes().clone();
            let sealed = routes.is_sealed() || env.get("OVERLORD_UNDER_TEST").is_some();
            HttpClient {
                client,
                routes,
                sealed,
            }
        }

        /// A client for a server overlord starts itself on loopback (lavish): no proxy, no redirect, a 5 s connect
        /// timeout and no total timeout (a call sets its own), the routes of `env` as [`HttpClient::new`].
        pub fn loopback(env: &Env) -> HttpClient {
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default();
            HttpClient::routed(client, env)
        }

        /// `httpJson`: GET without a body, POST with one; a non-2xx answer is [`HttpFailure::Status`].
        pub async fn json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<String>,
        ) -> Result<Value, HttpFailure> {
            let method = if body.is_some() { "POST" } else { "GET" };
            self.request(method, url, headers, body).await
        }

        /// [`HttpClient::json`] with any method; `headers` override the User-Agent.
        pub async fn request(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<String>,
        ) -> Result<Value, HttpFailure> {
            let reply = self
                .exchange(method, url, headers, body.map(String::into_bytes), None)
                .await?;
            let raw = String::from_utf8_lossy(&reply.body);
            if !(200..300).contains(&reply.status) {
                return Err(HttpFailure::Status(HttpError::new(
                    reply.status,
                    retry_after(&reply.headers),
                    api_error_body(&raw),
                )));
            }
            serde_json::from_str(&raw).map_err(|e| HttpFailure::Transport(e.to_string()))
        }

        /// One request whose reply, of any status, comes back unparsed with its headers: for a client that reads its
        /// own error envelope or a header. `timeout` replaces the client's 60 s for this one.
        pub async fn raw(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<String>,
            timeout: Option<Duration>,
        ) -> Result<RawReply, HttpFailure> {
            let reply = self
                .exchange(method, url, headers, body.map(String::into_bytes), timeout)
                .await?;
            Ok(RawReply {
                status: reply.status,
                headers: reply.headers,
                body: String::from_utf8_lossy(&reply.body).into_owned(),
            })
        }

        /// [`HttpClient::raw`] with bytes both ways: a body that is not text (an image) goes and comes back unchanged.
        pub async fn bytes(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<Vec<u8>>,
            timeout: Option<Duration>,
        ) -> Result<BytesReply, HttpFailure> {
            let reply = self.exchange(method, url, headers, body, timeout).await?;
            Ok(BytesReply {
                status: reply.status,
                headers: reply.headers,
                body: reply.body,
            })
        }

        /// One request, its reply whatever the status (`fetch`), with only its `Retry-After` header kept;
        /// `timeout` replaces the client's 60 s for this call. Only a refusal and the transport fail it.
        pub async fn send(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<String>,
            timeout: Option<Duration>,
        ) -> Result<Reply, HttpFailure> {
            let raw = self.raw(method, url, headers, body, timeout).await?;
            Ok(Reply {
                status: raw.status,
                retry_after: retry_after(&raw.headers),
                body: raw.body,
            })
        }

        /// The request answered by its origin's route, refused when the environment is sealed and the origin has
        /// none, else sent.
        async fn exchange(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<Vec<u8>>,
            timeout: Option<Duration>,
        ) -> Result<Exchange, HttpFailure> {
            let method = method.to_ascii_uppercase();
            let parsed =
                url::Url::parse(url).map_err(|e| HttpFailure::Transport(format!("{url}: {e}")))?;
            let origin = parsed.origin().ascii_serialization();
            match self.routes.get(&origin) {
                Some(HttpRoute::Answer(handler)) => {
                    let request = in_process_request(&method, &parsed, headers, body)?;
                    let timeout = timeout.unwrap_or(DEFAULT_TIMEOUT);
                    let answered = tokio::time::timeout(timeout, handler(request))
                        .await
                        .map_err(|_| {
                            HttpFailure::Transport(format!(
                                "error sending request for url ({parsed}): operation timed out"
                            ))
                        })?;
                    let (head, body) = answered.into_parts();
                    Ok(Exchange {
                        status: head.status.as_u16(),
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
                        body,
                    })
                }
                Some(HttpRoute::Refused) => Err(HttpFailure::Transport(format!(
                    "error sending request for url ({parsed}): client error (Connect): tcp connect error: Connection refused (os error 111)"
                ))),
                None if self.sealed => Err(HttpFailure::Refused(format!(
                    "a test must not {method} to {origin}: route it to an in-process handler (Env::with_http_route)"
                ))),
                None => {
                    self.send_over_the_network(&method, parsed, headers, body, timeout)
                        .await
                }
            }
        }

        async fn send_over_the_network(
            &self,
            method: &str,
            url: url::Url,
            headers: &[(&str, &str)],
            body: Option<Vec<u8>>,
            timeout: Option<Duration>,
        ) -> Result<Exchange, HttpFailure> {
            let method = reqwest::Method::from_bytes(method.as_bytes())
                .map_err(|e| HttpFailure::Transport(e.to_string()))?;
            let mut request = self.client.request(method, url);
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            if let Some(body) = body {
                request = request.body(body);
            }
            if let Some(timeout) = timeout {
                request = request.timeout(timeout);
            }
            let res = request.send().await.map_err(|e| transport(&e))?;
            let status = res.status().as_u16();
            let headers = res
                .headers()
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_owned(),
                        String::from_utf8_lossy(value.as_bytes()).into_owned(),
                    )
                })
                .collect();
            let body = res.bytes().await.map_err(|e| transport(&e))?.to_vec();
            Ok(Exchange {
                status,
                headers,
                body,
            })
        }
    }

    /// The request a handler gets: the client's User-Agent, then the caller's headers over it.
    fn in_process_request(
        method: &str,
        url: &url::Url,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<http::Request<Vec<u8>>, HttpFailure> {
        let method = http::Method::from_bytes(method.as_bytes())
            .map_err(|e| HttpFailure::Transport(e.to_string()))?;
        let mut builder = http::Request::builder().method(method).uri(url.as_str());
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        {
            builder = builder.header("user-agent", "overlord/1");
        }
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        builder
            .body(body.unwrap_or_default())
            .map_err(|e| HttpFailure::Transport(e.to_string()))
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! New tests for the helpers (the TS module had no test of its own), plus the TS isolation test's "refuses a POST
    //! or PUT to any host but loopback" case, its `fetch` half: the guard now lives in [`HttpClient`]. Its `notify()`
    //! half is `tests/notify.rs`'s (`failed: a test must not POST to …`).

    use super::{ApiErrorBody, HttpError, api_error_body, is_safe_method, sse_json, urlencode};
    use serde_json::json;

    #[test]
    fn only_get_and_head_are_safe() {
        assert!(is_safe_method("GET"));
        assert!(is_safe_method("HEAD"));
        assert!(!is_safe_method("OPTIONS"));
        assert!(!is_safe_method("get"));
    }

    #[test]
    fn urlencode_keeps_what_encode_uri_component_keeps() {
        assert_eq!(
            urlencode(&[("q", "a b&c=d"), ("x", "-_.!~*'()"), ("é", "👍/?#+")]),
            "q=a%20b%26c%3Dd&x=-_.!~*'()&%C3%A9=%F0%9F%91%8D%2F%3F%23%2B"
        );
        assert_eq!(urlencode(&[]), "");
    }

    #[test]
    fn sse_json_reads_plain_json_or_the_last_data_line() {
        assert_eq!(sse_json(r#"{"a": 1}"#).unwrap(), json!({"a": 1}));
        assert_eq!(
            sse_json("data: {\"a\": 1}\n\ndata: {\"a\": 2}\n").unwrap(),
            json!({"a": 2})
        );
        assert_eq!(
            sse_json("  event: message\ndata: [1, 2]\n\n").unwrap(),
            json!([1, 2])
        );
        assert!(sse_json("event: ping\n\n").is_err());
        assert!(sse_json("not json").is_err());
    }

    #[test]
    fn api_error_body_reads_googles_shape() {
        let raw = r#"{"error": {"code": 403, "message": "Daily Limit Exceeded", "errors": [{"reason": "dailyLimitExceeded"}]}}"#;
        assert_eq!(
            api_error_body(raw),
            Some(ApiErrorBody {
                message: "Daily Limit Exceeded".to_owned(),
                reason: Some("dailyLimitExceeded".to_owned()),
            })
        );
        // An error object without a message quotes the body; without `errors`, no reason.
        let bare = r#"{"error": {"code": 500}}"#;
        assert_eq!(
            api_error_body(bare),
            Some(ApiErrorBody {
                message: bare.to_owned(),
                reason: None,
            })
        );
    }

    #[test]
    fn api_error_body_reads_the_oauth_shape() {
        assert_eq!(
            api_error_body(
                r#"{"error": "invalid_grant", "error_description": "Token has been expired or revoked."}"#
            ),
            Some(ApiErrorBody {
                message: "Token has been expired or revoked.".to_owned(),
                reason: Some("invalid_grant".to_owned()),
            })
        );
        assert_eq!(
            api_error_body(r#"{"error": "invalid_client"}"#),
            Some(ApiErrorBody {
                message: "invalid_client".to_owned(),
                reason: Some("invalid_client".to_owned()),
            })
        );
    }

    #[test]
    fn api_error_body_quotes_a_body_that_is_not_json() {
        assert_eq!(api_error_body("  \n "), None);
        assert_eq!(
            api_error_body(" <html>Bad Gateway</html>\n"),
            Some(ApiErrorBody {
                message: "<html>Bad Gateway</html>".to_owned(),
                reason: None,
            })
        );
        let long = "é".repeat(400);
        let quoted = api_error_body(&long).unwrap().message;
        assert_eq!(quoted.chars().count(), 300);
        // Astral characters count two UTF-16 units each.
        let astral = api_error_body(&"👍".repeat(200)).unwrap().message;
        assert_eq!(astral.chars().count(), 150);
        // JS `trim` keeps U+0085 (not JS whitespace), so `JSON.parse` fails and the body is quoted.
        let nel = "\u{85}{\"error\":\"x\"}";
        assert_eq!(
            api_error_body(nel),
            Some(ApiErrorBody {
                message: nel.to_owned(),
                reason: None,
            })
        );
    }

    #[test]
    fn http_error_message_forms() {
        let bare = HttpError::new(502, None, None);
        assert_eq!(bare.to_string(), "HTTP Error 502");
        assert_eq!(bare.reason, None);
        let plain = HttpError::new(
            500,
            None,
            Some(ApiErrorBody {
                message: "boom".to_owned(),
                reason: None,
            }),
        );
        assert_eq!(plain.message, "HTTP Error 500: boom");
        let reasoned = HttpError::new(
            429,
            Some("30".to_owned()),
            Some(ApiErrorBody {
                message: "slow down".to_owned(),
                reason: Some("rateLimitExceeded".to_owned()),
            }),
        );
        assert_eq!(
            reasoned.message,
            "HTTP Error 429: slow down (rateLimitExceeded)"
        );
        assert_eq!(reasoned.reason.as_deref(), Some("rateLimitExceeded"));
        assert_eq!(reasoned.retry_after.as_deref(), Some("30"));
    }

    #[cfg(feature = "rt")]
    mod client {
        use super::super::client::{RawReply, retry_after};
        use super::super::{HttpClient, HttpFailure, HttpRoute};
        use crate::Env;
        use serde_json::json;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        #[test]
        fn retry_after_is_the_first_lower_cased_retry_after_header() {
            let headers = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
                pairs
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect()
            };
            assert_eq!(
                retry_after(&headers(&[
                    ("content-type", "text/plain"),
                    ("retry-after", "7"),
                    ("retry-after", "9"),
                ])),
                Some("7".to_owned())
            );
            assert_eq!(retry_after(&headers(&[("Retry-After", "7")])), None);
            assert_eq!(retry_after(&[]), None);
        }

        fn runtime() -> tokio::runtime::Runtime {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
        }

        /// The requests a route saw, in order.
        type Seen = Arc<Mutex<Vec<http::Request<Vec<u8>>>>>;

        /// `origin` answering `status` with `headers` and `body`, and the requests it saw.
        fn answering(
            origin: &str,
            status: u16,
            headers: &[(&str, &str)],
            body: &[u8],
        ) -> (Env, Seen) {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&seen);
            let headers: Vec<(String, String)> = headers
                .iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect();
            let body = body.to_vec();
            let route = HttpRoute::from_fn(move |request| {
                log.lock().unwrap().push(request);
                let mut reply = http::Response::builder().status(status);
                for (name, value) in &headers {
                    reply = reply.header(name, value);
                }
                reply.body(body.clone()).unwrap()
            });
            (Env::empty().with_http_route(origin, route), seen)
        }

        #[test]
        fn a_sealed_environment_refuses_every_method_to_an_origin_it_does_not_route() {
            let client = HttpClient::new(&Env::for_tests()).unwrap();
            runtime().block_on(async {
                // `.invalid` never resolves: had the request gone out, the failure would be DNS, not a refusal.
                let get = client.json("https://ntfy.invalid/", &[], None).await;
                match get {
                    Err(HttpFailure::Refused(text)) => {
                        assert!(
                            text.starts_with("a test must not GET to https://ntfy.invalid"),
                            "{text}"
                        );
                    }
                    other => panic!("{other:?}"),
                }
                let put = client
                    .request("put", "https://ntfy.invalid/t", &[], None)
                    .await;
                assert!(
                    matches!(&put, Err(HttpFailure::Refused(text)) if text.starts_with("a test must not PUT")),
                    "{put:?}"
                );
            });
        }

        #[test]
        fn the_under_test_variable_seals_an_environment_with_no_routes() {
            let client = HttpClient::new(&Env::empty().with("OVERLORD_UNDER_TEST", "1")).unwrap();
            let got = runtime().block_on(client.json("http://127.0.0.1:9/", &[], None));
            assert!(matches!(got, Err(HttpFailure::Refused(_))), "{got:?}");
        }

        #[test]
        fn a_route_answers_its_own_origin_only() {
            let (env, seen) = answering("http://127.0.0.1:7380/", 200, &[], b"{}");
            let client = HttpClient::new(&env).unwrap();
            let ok = runtime().block_on(client.json("http://127.0.0.1:7380/a/b?c=1", &[], None));
            assert_eq!(ok, Ok(json!({})));
            assert_eq!(
                seen.lock().unwrap()[0].uri().to_string(),
                "http://127.0.0.1:7380/a/b?c=1"
            );
            for other in [
                "http://127.0.0.1:7381/",
                "https://127.0.0.1:7380/",
                "http://localhost:7380/",
            ] {
                let got = runtime().block_on(client.json(other, &[], None));
                assert!(
                    matches!(got, Err(HttpFailure::Refused(_))),
                    "{other}: {got:?}"
                );
            }
        }

        /// A request that never got a reply says why: the connect error under reqwest's "error sending request".
        #[test]
        fn a_refused_route_is_a_transport_failure_naming_its_cause() {
            let env = Env::empty().with_http_route("http://127.0.0.1:9", HttpRoute::Refused);
            let client = HttpClient::new(&env).unwrap();
            let url = "http://127.0.0.1:9/";
            for got in [
                runtime()
                    .block_on(client.raw("GET", url, &[], None, None))
                    .map(drop),
                runtime()
                    .block_on(client.request("GET", url, &[], None))
                    .map(drop),
            ] {
                match got {
                    Err(HttpFailure::Transport(text)) => {
                        assert!(
                            text.starts_with("error sending request for url (http://127.0.0.1:9/)"),
                            "{text}"
                        );
                        assert!(text.contains("Connection refused"), "{text}");
                    }
                    other => panic!("{other:?}"),
                }
            }
        }

        #[test]
        fn a_handler_slower_than_the_timeout_is_a_transport_failure_saying_so() {
            let route = HttpRoute::from_async(|_| async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                http::Response::new(Vec::new())
            });
            let client =
                HttpClient::new(&Env::empty().with_http_route("http://slow.test", route)).unwrap();
            let got = runtime().block_on(client.raw(
                "GET",
                "http://slow.test/",
                &[],
                None,
                Some(Duration::from_millis(20)),
            ));
            match got {
                Err(HttpFailure::Transport(text)) => assert!(text.contains("timed out"), "{text}"),
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn gets_json_with_overlords_user_agent_and_posts_a_body_with_the_callers_headers() {
            let (env, seen) = answering(
                "http://vigie.test",
                200,
                &[("content-type", "application/json")],
                br#"{"a": 1}"#,
            );
            let client = HttpClient::new(&env).unwrap();
            let got = runtime().block_on(client.json(
                "http://vigie.test/path",
                &[("x-test", "yes")],
                Some("{}".to_owned()),
            ));
            assert_eq!(got, Ok(json!({"a": 1})));
            let seen = seen.lock().unwrap();
            let request = &seen[0];
            assert_eq!(request.method(), "POST");
            assert_eq!(request.uri().path(), "/path");
            assert_eq!(request.headers()["user-agent"], "overlord/1");
            assert_eq!(request.headers()["x-test"], "yes");
            assert_eq!(request.body(), b"{}");
        }

        #[test]
        fn a_caller_header_replaces_the_user_agent() {
            let (env, seen) = answering("http://vigie.test", 200, &[], b"{}");
            let client = HttpClient::new(&env).unwrap();
            runtime()
                .block_on(client.json("http://vigie.test/", &[("user-agent", "mine")], None))
                .unwrap();
            let seen = seen.lock().unwrap();
            let agents: Vec<_> = seen[0].headers().get_all("user-agent").iter().collect();
            assert_eq!(agents, ["mine"], "one user-agent, the caller's");
        }

        #[test]
        fn a_non_2xx_reply_is_an_http_error_with_reason_and_retry_after() {
            let (env, _) = answering(
                "http://vigie.test",
                429,
                &[("retry-after", "30")],
                b"{\"error\": {\"message\": \"slow\", \"errors\": [{\"reason\": \"rate\"}]}}  ",
            );
            let client = HttpClient::new(&env).unwrap();
            let got = runtime().block_on(client.json("http://vigie.test/", &[], None));
            match got {
                Err(HttpFailure::Status(error)) => {
                    assert_eq!(error.status, 429);
                    assert_eq!(error.retry_after.as_deref(), Some("30"));
                    assert_eq!(error.reason.as_deref(), Some("rate"));
                    assert_eq!(error.message, "HTTP Error 429: slow (rate)");
                }
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn a_2xx_body_that_is_not_json_is_a_transport_failure() {
            let (env, _) = answering("http://vigie.test", 200, &[], b"<html>");
            let client = HttpClient::new(&env).unwrap();
            let got = runtime().block_on(client.json("http://vigie.test/", &[], None));
            assert!(matches!(got, Err(HttpFailure::Transport(_))), "{got:?}");
        }

        #[test]
        fn send_answers_a_refusal_as_it_came() {
            let (env, _) = answering(
                "http://oauth.test",
                401,
                &[("content-type", "application/json"), ("Retry-After", "7")],
                br#"{"error": "unauthorized_client"}"#,
            );
            let client = HttpClient::new(&env).unwrap();
            let reply = runtime()
                .block_on(client.send(
                    "post",
                    "http://oauth.test/token",
                    &[],
                    Some("a=b".to_owned()),
                    Some(Duration::from_secs(5)),
                ))
                .unwrap();
            assert_eq!(
                (
                    reply.status,
                    reply.ok(),
                    reply.retry_after.as_deref(),
                    reply.body.as_str()
                ),
                (401, false, Some("7"), r#"{"error": "unauthorized_client"}"#)
            );
        }

        #[test]
        fn raw_answers_any_status_with_its_headers_lowercased_and_the_body() {
            let (env, _) = answering(
                "http://mcp.test",
                404,
                &[("Mcp-Session-Id", "abc")],
                br#"{"error": {"code": "unknown_agent", "message": "no agent Ann"}}"#,
            );
            let client = HttpClient::new(&env).unwrap();
            let RawReply {
                status,
                headers,
                body,
            } = runtime()
                .block_on(client.raw("post", "http://mcp.test/", &[], Some("{}".to_owned()), None))
                .unwrap();
            assert_eq!(status, 404);
            assert!(
                headers.contains(&("mcp-session-id".to_owned(), "abc".to_owned())),
                "{headers:?}"
            );
            assert_eq!(
                body,
                r#"{"error": {"code": "unknown_agent", "message": "no agent Ann"}}"#
            );
        }

        #[test]
        fn bytes_go_and_come_back_unchanged_whatever_they_hold() {
            let png = [0x89, b'P', b'N', b'G', 0xFF, 0x00, 0xFE];
            let route = HttpRoute::from_fn(|request| {
                http::Response::builder()
                    .status(200)
                    .body(request.into_body())
                    .unwrap()
            });
            let client =
                HttpClient::new(&Env::empty().with_http_route("http://icons.test", route)).unwrap();
            let reply = runtime()
                .block_on(client.bytes("PUT", "http://icons.test/i", &[], Some(png.to_vec()), None))
                .unwrap();
            assert_eq!((reply.status, reply.body), (200, png.to_vec()));
        }
    }
}
