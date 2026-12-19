//! `/agentation/{project}/{*rest}`: the panel's Agentation toolbar talks to the agentation-mcp HTTP server omp runs next
//! to the sessions (loopback only, `OVERLORD_AGENTATION_URL`, default `http://127.0.0.1:4747`) through this same-origin
//! proxy, since the browser runs on the user's laptop. `{project}` is the workspace key, percent-encoded; the route sits
//! on the root router, outside `/api`.
//!
//! The contract:
//! - Who: the bearer, a user's client token or a web session ([`session_auth::authorize`]); anyone else is 401. A web
//!   session's mutation carries an `Origin` the API lists (Agentation cannot send `x-overlord-csrf`), else 403.
//! - Only while the workspace's `panel.section.agentation` is on; else 404 naming it.
//! - Only what the toolbar calls ([`allowed`]): `GET /health`, `POST /sessions`, `GET /sessions/{id}`,
//!   `GET /sessions/{id}/events` (SSE, streamed), `POST /sessions/{id}/annotations`, `GET|PATCH|DELETE
//!   /annotations/{id}`. Anything else (`/mcp`, `/pending`, `/events`, the session list) is 404 and never reaches it.
//! - Upstream gets the body (at most [`BODY_MAX`]) and `content-type`, `accept`, `last-event-id`: no cookie, no
//!   authorization, no origin or referer, no query. The browser gets the status, `content-type`, `cache-control` and the
//!   body streamed; nothing else of upstream's.
//! - A 2xx `POST /sessions/{id}/annotations` arms the workspace's notice ([`Agentation::annotated`]): one
//!   `[agentation]` notice to its main session per [`NOTICE_DELAY`] batch, counting the batch, never quoting a comment.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::any;
use overlord_core::Env;

use crate::api::http::problem;
use crate::api::{Call, Principal, Shared, session_auth};
use crate::config::row::PanelFlag;
use crate::locks::lock;
use crate::notice::{Notice, OVERLORD, RpcNotify, tell_main};

/// The daemon setting naming the agentation-mcp server's base URL.
pub const UPSTREAM_SETTING: &str = "OVERLORD_AGENTATION_URL";
/// Where omp's `agentation` MCP server listens when [`UPSTREAM_SETTING`] is unset.
pub const UPSTREAM_DEFAULT: &str = "http://127.0.0.1:4747";
/// The largest request body forwarded: an annotation with its element path and nearby text.
pub const BODY_MAX: usize = 1024 * 1024;
/// How long the first annotation of a batch waits for others before the main session hears of them all at once.
#[cfg(not(test))]
pub const NOTICE_DELAY: Duration = Duration::from_secs(5);
#[cfg(test)]
pub const NOTICE_DELAY: Duration = Duration::from_millis(300);
/// The notices' tag.
pub const NOTICE_TAG: &str = "agentation";

/// The request headers forwarded upstream; every other is dropped.
const FORWARDED_REQUEST: [header::HeaderName; 3] = [
    header::CONTENT_TYPE,
    header::ACCEPT,
    header::HeaderName::from_static("last-event-id"),
];
/// The response headers carried back; every other is dropped.
const CARRIED_RESPONSE: [header::HeaderName; 2] = [header::CONTENT_TYPE, header::CACHE_CONTROL];

/// The agentation-mcp server the proxy reaches, its client, and each workspace's annotations not yet told.
#[derive(Debug)]
pub struct Agentation {
    /// The server's base URL, without a trailing slash.
    upstream: String,
    client: reqwest::Client,
    /// Per workspace key: the annotations of the batch whose notice is armed. A key is present while its timer runs.
    pending: Mutex<HashMap<String, usize>>,
}

impl Agentation {
    /// The proxy to `upstream` (a base URL such as `http://127.0.0.1:4747`).
    pub fn new(upstream: &str) -> Agentation {
        // No proxy: the server is on loopback, and a configured HTTP proxy must not see the annotations. No overall
        // timeout: an events stream stays open as long as the page.
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Agentation {
            upstream: upstream.trim_end_matches('/').to_owned(),
            client,
            pending: Mutex::default(),
        }
    }

    /// The proxy to [`UPSTREAM_SETTING`] as `env`'s overlordd.json (else its environment) names it, else
    /// [`UPSTREAM_DEFAULT`]; read once, at start.
    pub fn of_env(env: &Env) -> Agentation {
        let upstream = crate::config::daemon::daemon_setting(env, UPSTREAM_SETTING)
            .ok()
            .flatten()
            .unwrap_or_else(|| UPSTREAM_DEFAULT.to_owned());
        Agentation::new(&upstream)
    }

    pub fn upstream(&self) -> &str {
        &self.upstream
    }

    /// One more annotation posted for workspace `key`: the first of a batch arms a [`NOTICE_DELAY`] timer, after which
    /// the main session is told how many came in the meantime.
    fn annotated(deps: &Shared, key: &str) {
        let first = {
            let mut pending = lock(&deps.agentation.pending);
            let count = pending.entry(key.to_owned()).or_insert(0);
            *count += 1;
            *count == 1
        };
        if !first {
            return;
        }
        let deps = Arc::clone(deps);
        let key = key.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(NOTICE_DELAY).await;
            let count = lock(&deps.agentation.pending)
                .remove(&key)
                .unwrap_or_default();
            if count == 0 {
                return;
            }
            let subject = notice_subject(count);
            let notice = Notice {
                tag: NOTICE_TAG,
                subject: &subject,
                from: OVERLORD,
                body: NOTICE_BODY,
            };
            let notify = RpcNotify::new(Arc::clone(&deps.rpc));
            if let Err(e) = tell_main(&notify, &deps.db, &key, &notice).await {
                tracing::warn!(
                    "agentation: notice to {key}'s main session: {}",
                    e.message()
                );
            }
        });
    }
}

/// `1 new annotation from the panel`, `3 new annotations from the panel`.
fn notice_subject(count: usize) -> String {
    let noun = if count == 1 {
        "annotation"
    } else {
        "annotations"
    };
    format!("{count} new {noun} from the panel")
}

/// What the main session does with a batch; the comments stay in agentation-mcp, read through its tools.
const NOTICE_BODY: &str = "Read them with `mcp__agentation_get_all_pending`. Dispatch each to the session or ticket that owns its page (the annotation's `url`; an `overlord://lens/<id>` page is a lens, an `overlord://artifact/<id>` page a lavish artifact), then reply on the annotation (`mcp__agentation_reply`) and resolve it once handled (`mcp__agentation_resolve`).";

pub fn router(deps: Shared) -> Router {
    Router::new()
        .route("/agentation/{project}/{*rest}", any(proxy))
        .with_state(deps)
}

/// The upstream calls the toolbar makes, by method and path segments: an id is `[A-Za-z0-9_-]+` (agentation-mcp's are
/// base-36 and `-`), so no segment can climb or add a query.
fn allowed(method: &Method, rest: &str) -> bool {
    let segments: Vec<&str> = rest.split('/').collect();
    let id = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    match (method.as_str(), segments.as_slice()) {
        ("GET", ["health"]) | ("POST", ["sessions"]) => true,
        ("GET", ["sessions", s] | ["sessions", s, "events"])
        | ("POST", ["sessions", s, "annotations"])
        | ("GET" | "PATCH" | "DELETE", ["annotations", s]) => id(s),
        _ => false,
    }
}

/// Whether `rest` is the annotation post the main session hears of.
fn is_annotation_post(method: &Method, rest: &str) -> bool {
    *method == Method::POST && rest.starts_with("sessions/") && rest.ends_with("/annotations")
}

fn not_found() -> Response {
    problem(StatusCode::NOT_FOUND, "not found")
}

async fn proxy(
    State(deps): State<Shared>,
    Path((project, rest)): Path<(String, String)>,
    req: Request,
) -> Response {
    let (parts, body) = req.into_parts();
    let call = Call::of(Arc::clone(&deps), &parts);
    let set_cookies = match session_auth::authorize(&call) {
        Some(Principal::Bearer | Principal::User { .. }) => Vec::new(),
        Some(Principal::Session { set_cookies, .. }) => {
            let mutation = !(parts.method == Method::GET || parts.method == Method::HEAD);
            let listed = parts
                .headers
                .get(header::ORIGIN)
                .and_then(|o| o.to_str().ok())
                .is_some_and(|o| deps.origins().iter().any(|listed| listed == o));
            if mutation && !listed {
                return problem(StatusCode::FORBIDDEN, "origin check failed");
            }
            set_cookies
        }
        _ => {
            return problem(
                StatusCode::UNAUTHORIZED,
                "missing or wrong bearer token, and no session",
            );
        }
    };
    let mut response = answer(&deps, &project, &rest, parts, body).await;
    for one in set_cookies {
        if let Ok(value) = HeaderValue::from_str(&one) {
            response.headers_mut().append(header::SET_COOKIE, value);
        }
    }
    response
}

/// The authorized request's answer: the flag and allowlist checks, then upstream's.
async fn answer(
    deps: &Shared,
    project: &str,
    rest: &str,
    parts: axum::http::request::Parts,
    body: Body,
) -> Response {
    let on = crate::config::panel::section_on(&deps.db(), project, PanelFlag::Agentation);
    match on {
        Ok(true) => {}
        Ok(false) => {
            return problem(
                StatusCode::NOT_FOUND,
                &format!(
                    "Agentation is off in this workspace: turn {} on (Settings → Experimental)",
                    PanelFlag::Agentation.id()
                ),
            );
        }
        Err(e) => return problem(StatusCode::INTERNAL_SERVER_ERROR, e.message()),
    }
    if !allowed(&parts.method, rest) {
        return not_found();
    }
    let Ok(bytes) = axum::body::to_bytes(body, BODY_MAX).await else {
        return problem(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("an agentation request body is at most {BODY_MAX} bytes"),
        );
    };
    let upstream = &deps.agentation.upstream;
    let mut request = deps
        .agentation
        .client
        .request(parts.method.clone(), format!("{upstream}/{rest}"));
    for name in &FORWARDED_REQUEST {
        if let Some(value) = parts.headers.get(name) {
            request = request.header(name, value);
        }
    }
    if !bytes.is_empty() {
        request = request.body(bytes);
    }
    let reply = match request.send().await {
        Ok(reply) => reply,
        Err(e) => {
            tracing::info!("agentation: proxy: {e}");
            return problem(
                StatusCode::BAD_GATEWAY,
                &format!(
                    "the agentation server at {upstream} is not running (it starts with an omp session's MCP server `agentation`)"
                ),
            );
        }
    };
    let status = reply.status();
    if status.is_success() && is_annotation_post(&parts.method, rest) {
        Agentation::annotated(deps, project);
    }
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    for name in &CARRIED_RESPONSE {
        if let Some(value) = reply.headers().get(name) {
            response.headers_mut().insert(name, value.clone());
        }
    }
    *response.body_mut() = Body::from_stream(reply.bytes_stream());
    response
}

#[cfg(test)]
mod tests {
    use axum::http::Method;

    use super::{allowed, notice_subject};

    #[test]
    fn only_the_toolbars_calls_are_allowed_and_ids_cannot_climb() {
        for (method, rest) in [
            (Method::GET, "health"),
            (Method::POST, "sessions"),
            (Method::GET, "sessions/mj1-abc"),
            (Method::GET, "sessions/mj1-abc/events"),
            (Method::POST, "sessions/mj1-abc/annotations"),
            (Method::GET, "annotations/a_1"),
            (Method::PATCH, "annotations/a_1"),
            (Method::DELETE, "annotations/a_1"),
        ] {
            assert!(allowed(&method, rest), "{method} {rest}");
        }
        for (method, rest) in [
            (Method::GET, "sessions"),
            (Method::POST, "mcp"),
            (Method::GET, "pending"),
            (Method::GET, "events"),
            (Method::OPTIONS, "health"),
            (Method::GET, "sessions/../pending"),
            (Method::GET, "sessions//events"),
            (Method::GET, "sessions/x/pending"),
            (Method::POST, "sessions/x/action"),
            (Method::GET, "annotations/x/thread"),
            (Method::DELETE, "sessions/x"),
        ] {
            assert!(!allowed(&method, rest), "{method} {rest}");
        }
    }

    #[test]
    fn the_notice_subject_counts_the_batch() {
        assert_eq!(notice_subject(1), "1 new annotation from the panel");
        assert_eq!(notice_subject(3), "3 new annotations from the panel");
    }
}
