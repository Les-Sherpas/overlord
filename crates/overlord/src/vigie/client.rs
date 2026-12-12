//! The HTTP client to Vigie (design spec §3.1): `{vigie.url}/v1/<path>` with the service token as a bearer, the
//! `Vigie-Caller` of whoever acted, the timeout of the call's class, and one failure of its own: Vigie not answering is
//! `503 Vigie unreachable at <vigie.url>: <why>`. Any answer Vigie gives, whatever its status, comes back as it is.

use std::sync::OnceLock;
use std::time::Duration;

use overlord_core::http::{BytesReply, HttpClient, HttpFailure, urlencode};
use overlord_core::{Env, Error};

use super::config;

/// The user's `Vigie-Caller`: Vigie (spare-cycles/vigie, `vigie-api`'s `caller.rs`) accepts no other name for them yet.
/// Overlord's own name for the principal is `user`; this switches to it once a Vigie release accepts `user`.
pub const VIGIE_USER_CALLER: &str = "loup";

/// Who acted, as Vigie's `Vigie-Caller` header names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// The CLI, or a passkey session in the panel.
    User,
    /// A workspace's main session.
    Main { workspace: String },
    /// Any other session.
    Session { name: String, workspace: String },
    /// overlordd itself.
    Service,
}

impl Caller {
    /// The header's value: [`VIGIE_USER_CALLER`], `main@<workspace>`, `session:<name>@<workspace>` or `service`.
    pub fn header(&self) -> String {
        match self {
            Caller::User => VIGIE_USER_CALLER.to_owned(),
            Caller::Main { workspace } => format!("main@{workspace}"),
            Caller::Session { name, workspace } => format!("session:{name}@{workspace}"),
            Caller::Service => "service".to_owned(),
        }
    }
}

/// How long a call may take: the classes of the contract's timeout table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timeout {
    /// Reads: 10 s.
    Read,
    /// To-do mutations: 30 s.
    Mutation,
    /// `followups/*/draft|send|accept`, `/v1/verb` for `reply-*` and `followup-*`: 210 s, Vigie's 180 s model deadline
    /// plus slack.
    Model,
    /// `/v1/verb` otherwise: 60 s.
    Verb,
    /// `POST /v1/todos/bulk`: 60 s.
    Bulk,
}

impl Timeout {
    pub const fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Timeout::Read => 10,
            Timeout::Mutation => 30,
            Timeout::Verb | Timeout::Bulk => 60,
            Timeout::Model => 210,
        })
    }
}

/// One call to Vigie.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    pub method: &'a str,
    /// The path under `/v1`, with its leading slash: `/todos/ids`.
    pub path: &'a str,
    /// The query's pairs, encoded here.
    pub query: &'a [(&'a str, &'a str)],
    /// The JSON body, as it goes.
    pub body: Option<String>,
    /// Bytes with their content type in place of a JSON body: an icon's picture.
    pub bytes: Option<(&'a str, Vec<u8>)>,
    /// Who acted; every mutation and every `/v1/verb` call names one.
    pub caller: Option<&'a Caller>,
    pub timeout: Timeout,
    /// More headers, beside the token, the caller and the content type.
    pub headers: &'a [(&'a str, &'a str)],
}

impl<'a> Request<'a> {
    /// A read of `path`.
    pub fn get(path: &'a str) -> Request<'a> {
        Request::new("GET", path, Timeout::Read)
    }

    pub fn new(method: &'a str, path: &'a str, timeout: Timeout) -> Request<'a> {
        Request {
            method,
            path,
            query: &[],
            body: None,
            bytes: None,
            caller: None,
            timeout,
            headers: &[],
        }
    }
}

/// What Vigie answered: its status and its body, unread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// The shared HTTP client: building one loads the TLS roots, so a process builds one, never one per call; each call
/// takes its own environment's routes, so one test's in-process fakes never answer another's.
fn http(env: &Env) -> Result<HttpClient, Error> {
    static SHARED: OnceLock<HttpClient> = OnceLock::new();
    if let Some(client) = SHARED.get() {
        return Ok(client.routed_by(env));
    }
    let client = HttpClient::new(env)?;
    Ok(SHARED.get_or_init(|| client).routed_by(env))
}

/// `error sending request for url (…): ` leaves the cause: the URL is already in the message's own words.
fn cause(text: &str) -> &str {
    text.strip_prefix("error sending request for url (")
        .and_then(|rest| rest.split_once("): "))
        .map_or(text, |(_, cause)| cause)
}

/// Vigie as configured: where it answers and the token it takes.
#[derive(Clone)]
pub struct Vigie {
    http: HttpClient,
    url: String,
    token: String,
    cap: Option<Duration>,
}

impl std::fmt::Debug for Vigie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vigie")
            .field("url", &self.url)
            .field("token", &"…")
            .finish_non_exhaustive()
    }
}

impl Vigie {
    /// Vigie at `url` (as `vigie.url` normalizes it) with `token`.
    pub fn new(env: &Env, url: String, token: String) -> Result<Vigie, Error> {
        Ok(Vigie {
            http: http(env)?,
            url,
            token,
            cap: None,
        })
    }

    /// `vigie.url` and `<state>/vigie-token`, or why Vigie cannot be reached: off (refused: no to-do surface exists
    /// then), or unset, as 503 (`Unavailable`) so a route answers it as it answers Vigie down.
    pub fn load(env: &Env) -> Result<Vigie, Error> {
        config::require_enabled(env)?;
        let Some(url) = config::url(env)? else {
            return Err(Error::Unavailable(format!(
                "Vigie is not configured: {} is not set",
                config::URL_ROW
            )));
        };
        let Some(token) = config::token(env)? else {
            return Err(Error::Unavailable(format!(
                "Vigie is not configured: {} is not set",
                config::TOKEN_ROW
            )));
        };
        Vigie::new(env, url, token)
    }

    /// Every class shortened to at most `cap`: a test waits milliseconds where the contract waits seconds.
    #[must_use]
    pub fn capped(mut self, cap: Duration) -> Vigie {
        self.cap = Some(cap);
        self
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// The call's answer, whatever its status. Vigie not answering (refused, no route, timed out) is
    /// `Unavailable("Vigie unreachable at <vigie.url>: <why>")`.
    pub async fn send(&self, request: &Request<'_>) -> Result<Answer, Error> {
        let reply = self.send_bytes(request).await?;
        Ok(Answer {
            status: reply.status,
            body: String::from_utf8(reply.body)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        })
    }

    /// [`Vigie::send`], the answer's headers kept and its body as bytes: an icon comes back as Vigie sent it.
    pub async fn send_bytes(&self, request: &Request<'_>) -> Result<BytesReply, Error> {
        let mut url = format!("{}/v1{}", self.url, request.path);
        if !request.query.is_empty() {
            url.push('?');
            url.push_str(&urlencode(request.query));
        }
        let bearer = format!("Bearer {}", self.token);
        let caller = request.caller.map(Caller::header);
        let mut headers: Vec<(&str, &str)> = vec![("authorization", bearer.as_str())];
        if let Some(caller) = &caller {
            headers.push(("vigie-caller", caller));
        }
        let body = match (&request.bytes, &request.body) {
            (Some((content_type, bytes)), _) => {
                headers.push(("content-type", content_type));
                Some(bytes.clone())
            }
            (None, Some(body)) => {
                headers.push(("content-type", overlord_core::http::JSON_CONTENT_TYPE));
                Some(body.clone().into_bytes())
            }
            (None, None) => None,
        };
        headers.extend_from_slice(request.headers);
        let limit = request
            .timeout
            .duration()
            .min(self.cap.unwrap_or(Duration::MAX));
        let unreachable =
            |why: &str| Error::Unavailable(format!("Vigie unreachable at {}: {why}", self.url));
        match self
            .http
            .bytes(request.method, &url, &headers, body, Some(limit))
            .await
        {
            Ok(reply) => Ok(reply),
            Err(HttpFailure::Transport(text) | HttpFailure::Refused(text)) => {
                let why = if text.contains("timed out") {
                    format!("no answer within {} s", limit.as_secs_f64())
                } else {
                    cause(&text).to_owned()
                };
                Err(unreachable(&why))
            }
            Err(HttpFailure::Status(e)) => Err(unreachable(&e.message)),
        }
    }
}
