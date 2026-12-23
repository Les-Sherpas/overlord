//! The API's middleware. [`cors`] answers the preflight and marks the answers for the listed origins. [`gate`] runs
//! on every request under `/api`: who calls (`authorize`), a session token's allowlisted reads, a web session's
//! mutation guard (`mutationRefusal`). [`Guard`] wraps each route: its body cap, and the `audited` row an action
//! writes, refused when the mutation guard refused it.

use std::sync::Arc;

use axum::Extension;
use axum::body::Body;
use axum::extract::{FromRequestParts as _, OriginalUri, RawPathParams, Request, State};
use axum::http::{Extensions, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use utoipa_axum::router::{UtoipaMethodRouter, UtoipaMethodRouterExt};

use super::http::{AuditWhat, Call, Outcome, Principal, Refusal, Shared, Target, param, problem};
use super::{
    BODY_MAX, ICON_BODY_MAX, PROMPT_BODY_MAX, PROMPT_SETTING_BODY_MAX, SECRET_BODY_MAX,
    UPLOAD_BODY_MAX, VERB_BODY_MAX, session_auth, session_reads,
};
use crate::audit::{AuditEntry, audit};

/// CORS for the origins the deps list (none without the web app): the request's Origin echoed when listed, with
/// credentials; the preflight allows the API's methods and headers.
pub fn cors(deps: &Shared) -> CorsLayer {
    let deps = Arc::clone(deps);
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin: &HeaderValue, _| {
            origin
                .to_str()
                .is_ok_and(|origin| deps.origins().iter().any(|o| o == origin))
        }))
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::PUT,
            Method::POST,
            Method::DELETE,
            Method::PATCH,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("x-overlord-csrf"),
            header::AUTHORIZATION,
            HeaderName::from_static("last-event-id"),
        ])
}

/// A session's mutation the guard refused: the route answers the refusal instead of running ([`Guard`]).
#[derive(Debug, Clone)]
pub struct Blocked(Refusal);

/// Who calls, before the route: the bearer, a client token (a session's or the user's), a web session; anyone else is
/// 401, refused before the body is read, so a large cap (`/api/verb`'s) is never spent on an anonymous request. The
/// `/api/auth/*` routes and Vigie's webhooks (whose signature is the proof) prove who calls themselves.
pub async fn gate(State(deps): State<Shared>, req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    // The path as sent: the nested router sees it without its `/api`.
    let path = full_path(&parts.extensions, &parts.uri);
    if path == super::routes::ecluse::FULL_PATH {
        if parts.method != Method::GET {
            return problem(
                StatusCode::METHOD_NOT_ALLOWED,
                "review eligibility requires GET",
            );
        }
        // This route verifies its own bearer; no session authorization or cookie rotation applies.
        return next.run(Request::from_parts(parts, body)).await;
    }
    let mut call = Call::of(Arc::clone(&deps), &parts);
    if path == "/api/openapi.json" {
        return next.run(Request::from_parts(parts, body)).await;
    }
    // Vigie's webhooks carry their own proof: the HMAC signature the route checks.
    if path.starts_with("/api/auth/") || path == "/api/vigie/events" {
        return forward(parts, call, body, next).await;
    }
    let Some(principal) = session_auth::authorize(&call) else {
        return problem(
            StatusCode::UNAUTHORIZED,
            "missing or wrong bearer token, and no session",
        );
    };
    call.principal = Some(principal.clone());
    match principal {
        Principal::Bearer | Principal::User { .. } => forward(parts, call, body, next).await,
        // A session's client token runs verbs, as such or as its profile's MCP tools (their access classes and
        // gates decide); any other request of a session's is one of the allowlisted reads. `/api/mcp` is also open to
        // its `GET` and `DELETE`: the route answers 405, as Streamable HTTP's clients (omp's GET listener) expect,
        // rather than this gate refusing, and auditing, a read no session may make. Any other method stays refused.
        // `/api/artifacts` is open to publishing, listing its own and ending its own (the routes check ownership).
        // `/api/vault/clean` and `/api/vault/scan` are every session's extensions' cleaning and secret scan, unaudited
        // (the scan writes its own row on a hit). `/api/github/token` is a session's GitHub token, audited by its route.
        // A lens's refresh script's token also calls that lens's egress fetch, and no other lens's.
        Principal::Condition { workspace, lens } => {
            let api_path = path.strip_prefix("/api").unwrap_or(&path);
            let own_fetch = lens.as_deref().is_some_and(|lens| {
                parts.method == axum::http::Method::POST
                    && api_path == format!("/lenses/{lens}/fetch")
            });
            let reads = (own_fetch
                || session_reads::condition_read_allowed(parts.method.as_str(), api_path))
                && call.project.as_deref() == Some(workspace.as_str());
            if !reads {
                let error = format!(
                    "a condition token reads only the public API (GET) of its workspace ({workspace}, with ?project={workspace}), and a lens's refresh script calls its own lens's fetch besides; {} {path} is neither",
                    parts.method
                );
                let entry = AuditEntry {
                    subject: Some(format!("condition:{workspace}")),
                    verb: "read".into(),
                    target: Some(path.clone()),
                    ip: call.ip.clone(),
                    outcome: "refused",
                    detail: Some(error.clone()),
                };
                audit(&deps.db(), &entry, deps.now());
                return problem(StatusCode::FORBIDDEN, &error);
            }
            forward(parts, call, body, next).await
        }
        Principal::Child { .. } if child_may_call(&parts.method, &path) => {
            forward(parts, call, body, next).await
        }
        Principal::Child { session, .. } => {
            let api_path = path.strip_prefix("/api").unwrap_or(&path);
            let allowed = session_reads::read_allowed(parts.method.as_str(), api_path, &session);
            let entry = |detail: String, outcome: &'static str| AuditEntry {
                subject: Some(format!("session:{session}")),
                verb: "read".into(),
                target: Some(path.clone()),
                ip: call.ip.clone(),
                outcome,
                detail: Some(detail),
            };
            let at = deps.now();
            if !allowed {
                let error = format!(
                    "a session's token opens its verbs and the live-check reads (GET), and {} {path} is not one",
                    parts.method
                );
                audit(&deps.db(), &entry(error.clone(), "refused"), at);
                return problem(StatusCode::FORBIDDEN, &error);
            }
            let ok = entry(String::new(), "ok");
            parts.extensions.insert(call);
            let response = next.run(Request::from_parts(parts, body)).await;
            let row = AuditEntry {
                detail: Some(response.status().as_u16().to_string()),
                ..ok
            };
            audit(&deps.db(), &row, at);
            response
        }
        Principal::Session {
            set_cookies,
            csrf,
            session_id,
            ..
        } => {
            let mutation = !(parts.method == Method::GET || parts.method == Method::HEAD);
            if mutation
                && let Some(web) = deps.web.as_ref()
                && let Some(refusal) =
                    session_auth::mutation_refusal(&call, web, &csrf, &session_id)
            {
                parts.extensions.insert(Blocked(refusal));
            }
            parts.extensions.insert(call);
            let mut response = next.run(Request::from_parts(parts, body)).await;
            for one in set_cookies {
                if let Ok(value) = HeaderValue::from_str(&one) {
                    response.headers_mut().append(header::SET_COOKIE, value);
                }
            }
            response
        }
    }
}

/// Whether a session's client token reaches `path` past the read allowlist: its verbs, its MCP endpoint, and the
/// artifact, vault and GitHub token routes open to sessions.
fn child_may_call(method: &Method, path: &str) -> bool {
    (path == "/api/verb" && method == Method::POST)
        || (path == "/api/mcp" && matches!(*method, Method::POST | Method::GET | Method::DELETE))
        || super::routes::artifacts::child_may(method, path)
        || super::routes::vault::child_may(method, path)
        || super::routes::github::child_may(method, path)
}

/// Run the route with `call` as the request's caller.
async fn forward(
    mut parts: axum::http::request::Parts,
    call: Call,
    body: Body,
    next: Next,
) -> Response {
    parts.extensions.insert(call);
    next.run(Request::from_parts(parts, body)).await
}

/// What no route answers: 404, or the mutation guard's refusal of a session's write (it refused before the route was
/// looked up, as it always did).
pub async fn no_route(blocked: Option<Extension<Blocked>>) -> Response {
    match blocked {
        Some(Extension(Blocked(refusal))) => problem(refusal.status, &refusal.error),
        None => problem(StatusCode::NOT_FOUND, "no such route"),
    }
}

/// The request's path as sent, `/api` included.
fn full_path(extensions: &Extensions, uri: &Uri) -> String {
    extensions
        .get::<OriginalUri>()
        .map_or_else(|| uri.path(), |original| original.path())
        .to_owned()
}

/// A route's body cap and its 413's words.
#[derive(Debug, Clone)]
pub struct BodyCap {
    pub limit: usize,
    pub too_large: String,
}

impl BodyCap {
    fn bytes(limit: usize) -> BodyCap {
        BodyCap {
            limit,
            too_large: format!("the body is larger than {limit} bytes"),
        }
    }

    /// Any route's: 64 KiB.
    pub fn standard() -> BodyCap {
        BodyCap::bytes(BODY_MAX)
    }

    /// A secret's: its value, up to 64 KiB, escaped.
    pub fn secret() -> BodyCap {
        BodyCap::bytes(SECRET_BODY_MAX)
    }

    /// A client's verb or MCP call: its stdin and files ride in the body.
    pub fn verb() -> BodyCap {
        BodyCap::bytes(VERB_BODY_MAX)
    }

    /// A prompt's or a steer's, images included.
    pub fn prompt() -> BodyCap {
        BodyCap {
            limit: PROMPT_BODY_MAX,
            too_large: "prompt too large: images must fit in one 1 MiB rpc frame".into(),
        }
    }

    /// A setting's: a default prompt's override (`prompt.<id>`) its longest text escaped; the route holds any other
    /// setting to [`BodyCap::standard`].
    pub fn setting() -> BodyCap {
        BodyCap {
            limit: PROMPT_SETTING_BODY_MAX,
            too_large: format!(
                "the body is larger than {PROMPT_SETTING_BODY_MAX} bytes: the longest override is {} bytes",
                crate::prompts::TEXT_MAX
            ),
        }
    }

    /// A plugin's storage write: one key and its value, within the plugin's 1 MiB quota plus the frame around it.
    pub fn plugin_storage() -> BodyCap {
        let limit =
            usize::try_from(crate::plugins::storage::QUOTA_BYTES).unwrap_or(usize::MAX) + 8 * 1024;
        BodyCap {
            limit,
            too_large: format!(
                "the body is larger than {limit} bytes: a plugin keeps at most {} bytes (1 MiB) in a workspace",
                crate::plugins::storage::QUOTA_BYTES
            ),
        }
    }

    /// A source's icon, as base64.
    pub fn icon() -> BodyCap {
        BodyCap {
            limit: ICON_BODY_MAX,
            too_large: format!(
                "the body is larger than {ICON_BODY_MAX} bytes: an icon is at most {} KiB",
                crate::api::routes::sources::ICON_MAX / 1024
            ),
        }
    }

    /// A file attached to a prompt, its raw bytes. The words reach the user as they are, so they say what to do.
    pub fn upload() -> BodyCap {
        BodyCap {
            limit: UPLOAD_BODY_MAX,
            too_large: format!(
                "the file is over {} MiB, the most a prompt attaches: cut or compress it, or give the agent its path on the host",
                UPLOAD_BODY_MAX / (1024 * 1024)
            ),
        }
    }
}

/// What wraps one route: its body cap and, for an action, its audit.
#[derive(Debug, Clone)]
pub struct Guard {
    audit: Option<AuditWhat>,
    cap: BodyCap,
}

/// A read: no audit row, the standard cap.
pub fn read() -> Guard {
    Guard {
        audit: None,
        cap: BodyCap::standard(),
    }
}

/// An action, audited as `verb` on `target`.
pub fn audited(verb: &'static str, target: Target) -> Guard {
    Guard {
        audit: Some(AuditWhat::new(verb, target)),
        cap: BodyCap::standard(),
    }
}

impl Guard {
    /// The route's body cap, when not the standard one.
    #[must_use]
    pub fn cap(mut self, cap: BodyCap) -> Guard {
        self.cap = cap;
        self
    }

    /// `route` wrapped: the cap (tower-http's limit, its 413 in the cap's words), then the audit.
    pub fn on(self, route: UtoipaMethodRouter<Shared>) -> UtoipaMethodRouter<Shared> {
        let limit = self.cap.limit;
        route
            .layer(RequestBodyLimitLayer::new(limit))
            .layer(middleware::from_fn(move |req: Request, next: Next| {
                let guard = self.clone();
                async move { guard.run(req, next).await }
            }))
    }

    async fn run(self, mut req: Request, next: Next) -> Response {
        req.extensions_mut().insert(self.cap.clone());
        let blocked = req.extensions_mut().remove::<Blocked>();
        let method = req.method().clone();
        let path = full_path(req.extensions(), req.uri());
        let Some(what) = self.audit else {
            if let Some(Blocked(refusal)) = blocked {
                return problem(refusal.status, &refusal.error);
            }
            return self.cap.finish(next.run(req).await, &method, &path);
        };
        let (subject, ip, deps) = match req.extensions().get::<Call>() {
            Some(call) => (call.subject(), call.ip.clone(), Arc::clone(&call.deps)),
            None => return next.run(req).await,
        };
        let (mut parts, body) = req.into_parts();
        let params: Vec<(String, String)> = RawPathParams::from_request_parts(&mut parts, &())
            .await
            .map_or_default(|raw| {
                raw.iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect()
            });
        let (target, body) = match what.target {
            Target::Param(name) => (param(&params, name).to_owned(), body),
            Target::Query(name) => {
                let query = super::extract::first_pairs(parts.uri.query());
                (param(&query, name).to_owned(), body)
            }
            Target::Fixed(text) => (text.to_owned(), body),
            Target::Params(of) => (of(&params), body),
            Target::Body(of) => {
                let Ok(bytes) = axum::body::to_bytes(body, self.cap.limit).await else {
                    return problem(StatusCode::PAYLOAD_TOO_LARGE, &self.cap.too_large);
                };
                (of(&bytes), Body::from(bytes))
            }
        };
        let row = |outcome: &'static str, detail: String| AuditEntry {
            subject: Some(subject.clone()),
            verb: what.verb.to_owned(),
            target: Some(target.clone()),
            ip: ip.clone(),
            outcome,
            detail: Some(detail),
        };
        if let Some(Blocked(refusal)) = blocked {
            audit(
                &deps.db(),
                &row("refused", refusal.error.clone()),
                deps.now(),
            );
            return problem(refusal.status, &refusal.error);
        }
        let response = self.cap.finish(
            next.run(Request::from_parts(parts, body)).await,
            &method,
            &path,
        );
        if response.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return response;
        }
        let outcome = response.extensions().get::<Outcome>().cloned();
        if let Some((kind, detail)) = audited_outcome(outcome, response.status()) {
            audit(&deps.db(), &row(kind, detail), deps.now());
        }
        response
    }
}

/// The audit row a route's answer gets: its outcome and detail, none for an unaudited success. An answer that set no
/// [`Outcome`] is `ok` on a success status and `refused` otherwise.
fn audited_outcome(outcome: Option<Outcome>, status: StatusCode) -> Option<(&'static str, String)> {
    match outcome {
        Some(o) if o.unaudited && !o.refused && !o.error => None,
        Some(o) if o.error => Some(("error", o.detail)),
        Some(o) if o.refused => Some(("refused", o.detail)),
        Some(o) => Some(("ok", o.detail)),
        None if status.is_success() => Some(("ok", String::new())),
        None => Some(("refused", String::new())),
    }
}

impl BodyCap {
    /// The route's answer: tower-http's own 413 (a `Content-Length` over the cap) in the cap's words, a crash logged.
    fn finish(&self, response: Response, method: &Method, path: &str) -> Response {
        if response.status() == StatusCode::PAYLOAD_TOO_LARGE
            && response.extensions().get::<Outcome>().is_none()
        {
            return problem(StatusCode::PAYLOAD_TOO_LARGE, &self.too_large);
        }
        if let Some(outcome) = response.extensions().get::<Outcome>()
            && outcome.error
        {
            tracing::info!("api: {method} {path}: {}", outcome.detail);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::{Outcome, audited_outcome};

    fn outcome(refused: bool, error: bool, unaudited: bool) -> Outcome {
        Outcome {
            refused,
            error,
            detail: "d".to_owned(),
            unaudited,
        }
    }

    #[test]
    fn an_answer_is_audited_as_its_outcome_says_and_an_unaudited_success_is_not() {
        let ok = StatusCode::OK;
        assert_eq!(audited_outcome(Some(outcome(false, false, true)), ok), None);
        let row = |kind: &'static str| Some((kind, "d".to_owned()));
        assert_eq!(
            audited_outcome(Some(outcome(true, false, true)), ok),
            row("refused")
        );
        assert_eq!(
            audited_outcome(Some(outcome(false, true, false)), ok),
            row("error")
        );
        assert_eq!(
            audited_outcome(Some(outcome(true, true, false)), ok),
            row("error")
        );
        assert_eq!(
            audited_outcome(Some(outcome(false, false, false)), ok),
            row("ok")
        );
        assert_eq!(audited_outcome(None, ok), Some(("ok", String::new())));
        assert_eq!(
            audited_outcome(None, StatusCode::FORBIDDEN),
            Some(("refused", String::new()))
        );
    }
}
