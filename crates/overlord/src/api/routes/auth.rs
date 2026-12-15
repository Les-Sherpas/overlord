//! The web app's doors under `/api/auth`: the Google sign-in (its start, Google's callback, and the callback's address
//! pasted from another machine), sessions, CSRF and Origin checks on every mutation, rate limits keyed on the address
//! the server saw, an audit row per sign-in, and a fail-closed 503 when the store cannot be read. These routes bypass
//! the `/api` gate and keep their own guards, so the action buckets are spent once and an Origin mismatch is refused
//! before anything else.
//!
//! The request bodies are parsed by the handlers themselves, after their guards: a validator would run first and
//! answer a stranger's malformed body before the Origin check (the dispatch skips body validation under
//! `/api/auth/`).
//!
//! The start and the callback are browser navigations, answered with a 302: the start to Google, the callback to the
//! page the sign-in returns to, or to `/login?error=<slug>` when it is refused ([`Slug`]). The paste answers JSON.

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use overlord_core::Error;
use overlord_core::json::stringify;
use overlord_core::state::api_port;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::auth::challenges::{ChallengeKind, consume_challenge, store_challenge};
use crate::api::auth::google::{ClientType, Google, Pending, Pkce, client_type};
use crate::api::auth::sessions::{
    SESSION_SECONDS, Session, create_session, csrf_ok, revoke_all, session_count, sweep_sessions,
};
use crate::api::extract::{Query, RawBody};
use crate::api::gate::read;
use crate::api::http::{ApiError, Call, Reply, Shared};
use crate::api::schema;
use crate::api::session_auth::{cookie, cookie_rules, ip_of, session_of};
use crate::api::web::{WebDeps, allowed_emails};
use crate::audit::{AuditEntry, audit};
use crate::digest::base64url;
use crate::digest::random_bytes;

/// Where Google sends the browser back, under this listener.
const CALLBACK: &str = "/api/auth/google/callback";

/// An auth answer's text, as the status and cookies carry it: compact JSON and a newline, `no-store`.
fn rendered(status: StatusCode, text: &str, cookies: &[String]) -> Reply {
    let mut response = Response::new(Body::from(format!("{text}\n")));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    set_cookies(headers, cookies);
    Reply::raw(response)
}

fn set_cookies(headers: &mut axum::http::HeaderMap, cookies: &[String]) {
    for one in cookies {
        if let Ok(value) = HeaderValue::from_str(one) {
            headers.append(header::SET_COOKIE, value);
        }
    }
}

/// An auth answer: `value` as compact JSON and a newline, `no-store`, and the cookies it sets.
fn answer<T: crate::api::http::Answer>(status: StatusCode, value: T, cookies: &[String]) -> Answer {
    Ok(rendered(
        status,
        &stringify(&serde_json::to_value(value)?),
        cookies,
    ))
}

fn error(status: StatusCode, message: &str, cookies: &[String]) -> Reply {
    let body = schema::Error {
        error: message.to_owned(),
    };
    // A struct of one string always serializes.
    let text = stringify(&serde_json::to_value(body).unwrap_or_default());
    rendered(status, &text, cookies)
}

/// A navigation's answer: a 302 to `location`, `no-store`, and the cookies it sets.
fn moved(location: &str, cookies: &[String]) -> Answer {
    let location = HeaderValue::from_str(location)
        .map_err(|e| Error::internal(format!("redirect {location:?}: {e}")))?;
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::LOCATION, location);
    set_cookies(headers, cookies);
    Ok(Reply::raw(response))
}

type Answer = Result<Reply, ApiError>;

/// A guard's verdict: what passed it, or the refusal to send instead of the route.
enum Gate<T> {
    Pass(T),
    Stop(Reply),
}

/// The web app, or a 404: overlordd without it serves the JSON API alone.
fn web_of(call: &Call) -> Result<WebDeps, ApiError> {
    call.deps.web.clone().ok_or_else(|| {
        Error::NotFound("the web app is off: this overlordd serves the JSON API alone".into())
            .into()
    })
}

/// A 503 when the session store cannot be read.
fn fail_closed(call: &Call) -> Option<Reply> {
    if session_count(&call.deps.db()).is_ok() {
        None
    } else {
        Some(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the session store is unreadable",
            &[],
        ))
    }
}

/// The request's Origin is one `OVERLORD_WEB_ORIGINS` lists: the list CORS and the `/api` gate read too.
fn listed_origin(call: &Call) -> bool {
    call.header("origin")
        .is_some_and(|origin| call.deps.origins().iter().any(|o| o == origin))
}

fn ip(call: &Call, web: &WebDeps) -> Option<String> {
    ip_of(call, &call.deps.guards, web)
}

/// A mutation from a browser: a listed Origin, a bucket for the peer, the session's CSRF token, one for the session.
/// Every refusal after the session read carries its rotated cookie, or the browser is signed out after the grace.
fn mutating(call: &Call, web: &WebDeps) -> Gate<(Session, Vec<String>)> {
    if !listed_origin(call) {
        return Gate::Stop(error(StatusCode::FORBIDDEN, "origin mismatch", &[]));
    }
    let guards = &call.deps.guards;
    if let Some(ip) = ip(call, web)
        && !guards.action.take(&format!("ip:{ip}"), call.now())
    {
        return Gate::Stop(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many actions from this address",
            &[],
        ));
    }
    let Some((session, cookies)) = session_of(call, web) else {
        return Gate::Stop(error(StatusCode::UNAUTHORIZED, "no session", &[]));
    };
    if !csrf_ok(&session, call.header("x-overlord-csrf")) {
        return Gate::Stop(error(
            StatusCode::FORBIDDEN,
            "missing or wrong x-overlord-csrf",
            &cookies,
        ));
    }
    if !guards
        .action
        .take(&format!("session:{}", session.id), call.now())
    {
        return Gate::Stop(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many actions in this session",
            &cookies,
        ));
    }
    Gate::Pass((session, cookies))
}

/// The per-address bucket a sign-in's end spends (the callback, the paste): a client that keeps guessing codes and
/// states runs dry before it costs Google a call.
fn attempts_left(call: &Call, ip: Option<&str>) -> Option<Reply> {
    let key = format!("ip:{}", ip.unwrap_or("local"));
    if call.deps.guards.ip.take(&key, call.now()) {
        None
    } else {
        Some(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts from this address",
            &[],
        ))
    }
}

/// Why a sign-in is refused, as `/login?error=<slug>` and the paste's `error` name it; the web app explains each.
#[derive(Debug, Clone, Copy)]
enum Slug {
    /// The state is spent, older than five minutes, or never minted here.
    Expired,
    /// Google's address is not verified, or not one `OVERLORD_AUTH_ALLOW` lists.
    NotAllowed,
    /// Google refused the code, or the profile could not be read.
    Exchange,
    /// `OVERLORD_AUTH_ALLOW` lists nobody.
    Disabled,
    /// This install has no Google OAuth client: its id (`auth.google-client-id`) or its secret (`GOOGLE_CLIENT_SECRET`)
    /// is unset.
    Unconfigured,
}

impl Slug {
    fn as_str(self) -> &'static str {
        match self {
            Slug::Expired => "expired",
            Slug::NotAllowed => "not-allowed",
            Slug::Exchange => "exchange",
            Slug::Disabled => "disabled",
            Slug::Unconfigured => "unconfigured",
        }
    }

    fn page(self) -> String {
        format!("/login?error={}", self.as_str())
    }
}

/// Where a sign-in's end leads: a session (its cookies, and the page to return to), or a refusal.
enum Outcome {
    Signed {
        cookies: Vec<String>,
        redirect: String,
    },
    Refused(Slug),
}

/// The page a sign-in returns to: a path of this origin, else `/`. A URL, a `//host` or a `/\host` would send the
/// signed-in browser to another site, and anything outside ASCII's visible range cannot stand in a `Location`
/// (`HeaderValue::from_str` refuses it), so a non-ASCII path — `%2Fcaf%C3%A9` decoded — falls back too.
fn local_path(redirect: Option<String>) -> String {
    match redirect {
        Some(path)
            if path.starts_with('/')
                && !path.starts_with("//")
                && !path.starts_with("/\\")
                && path.is_ascii()
                && !path.chars().any(char::is_control) =>
        {
            path
        }
        _ => "/".to_owned(),
    }
}

/// The redirect URI Google returns to.
///
/// A `web` client: the callback under the web origin (`OVERLORD_WEB_ORIGINS`) whose host is the request's Host, so the
/// session cookie lands on the host the browser already uses; else under the first, the web origin. Each origin's
/// callback is registered in the console.
///
/// A `desktop` client: on a loopback Host (`localhost` or `127.0.0.1`, any port) that Host's own callback, overlordd's
/// listener speaking plain http there. Any other Host (a tailnet name) is not one Google returns to for this loopback
/// client: the callback is this listener's on 127.0.0.1, which only a browser on this machine reaches, and the web app
/// offers the paste.
fn redirect_uri(call: &Call, client: ClientType) -> String {
    let host = call.header("host").unwrap_or_default();
    if client == ClientType::Web {
        let origins = call.deps.origins();
        let origin = origins
            .iter()
            .find(|o| {
                o.split_once("://")
                    .is_some_and(|(_, h)| h.trim_end_matches('/') == host)
            })
            .or_else(|| origins.first())
            .map_or("", |o| o.trim_end_matches('/'));
        return format!("{origin}{CALLBACK}");
    }
    let (name, port) = host.rsplit_once(':').unwrap_or((host, ""));
    let loopback =
        matches!(name, "localhost" | "127.0.0.1") && port.bytes().all(|b| b.is_ascii_digit());
    if loopback {
        format!("http://{host}{CALLBACK}")
    } else {
        format!("http://127.0.0.1:{}{CALLBACK}", api_port(&call.deps.env))
    }
}

/// A sign-in's audit row: its outcome on `target` (Google's address, once one was read) and why, when refused.
fn audit_sign_in(
    call: &Call,
    subject: Option<&str>,
    (target, ip): (Option<&str>, Option<&str>),
    refusal: Option<String>,
) {
    let entry = AuditEntry {
        subject: subject.map(str::to_owned),
        verb: "auth.login".into(),
        target: target.map(str::to_owned),
        ip: ip.map(str::to_owned),
        outcome: if refusal.is_some() { "refused" } else { "ok" },
        detail: refusal,
    };
    audit(&call.deps.db(), &entry, call.now());
}

fn start(call: &Call, query: schema::GoogleStart) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    // Two buckets, as every unauthenticated route that writes a row: one per address, and one for the service, because
    // an address is the server's own count but a botnet still has many. The address's own first: a client that spends
    // its five attempts must not also drain the bucket that stands in front of everyone else's.
    let guards = &call.deps.guards;
    let key = format!(
        "login:{}",
        ip(call, &web).unwrap_or_else(|| "local".to_owned())
    );
    if !guards.login.take(&key, call.now()) {
        return Ok(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many logins from this address",
            &[],
        ));
    }
    if !guards.login_global.take("all", call.now()) {
        return Ok(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many logins in flight",
            &[],
        ));
    }
    // Nobody may sign in: no trip to Google whose end is refused anyway. Not audited: nobody is named yet.
    if allowed_emails(&call.deps.env)?.is_empty() {
        return moved(&Slug::Disabled.page(), &[]);
    }
    // Nor without a client of this install's own: Google would answer with its opaque `invalid_client` page. Not
    // audited: nobody is named yet.
    let Some(google) = Google::of(&call.deps.env, &call.deps.db(), call.now())? else {
        return moved(&Slug::Unconfigured.page(), &[]);
    };
    let redirect_uri = redirect_uri(call, client_type(&call.deps.env)?);
    let state = base64url(&random_bytes(32)?);
    let pkce = Pkce::new()?;
    let pending = Pending {
        verifier: pkce.verifier,
        redirect: local_path(query.redirect),
        redirect_uri,
    };
    store_challenge(
        &call.deps.db(),
        ChallengeKind::Google,
        &state,
        &stringify(&serde_json::to_value(&pending)?),
        call.now(),
    )?;
    let to = google.authorization_url(&pending.redirect_uri, &state, &pkce.challenge);
    moved(&to, &[])
}

/// A sign-in's end, from the `state` Google sent back and its `code` (or why it sent none): the state taken once, the
/// code exchanged with the verifier the start kept, Google's address checked against the allowlist, then a session.
async fn finish(
    call: &Call,
    web: &WebDeps,
    state: &str,
    code: Result<String, String>,
    ip: Option<String>,
) -> Result<Outcome, ApiError> {
    let ip = ip.as_deref();
    // The state first: only a caller holding one this server minted (rate-limited at the start) may add an audit row,
    // so a stranger cannot grow the table with made-up states. It is also the sign-in's whole anti-CSRF proof: a
    // browser lands here only with the state its own start stored, spent by the first callback that brings it.
    let taken = consume_challenge(&call.deps.db(), ChallengeKind::Google, state, call.now())?;
    let Some(taken) = taken else {
        return Ok(Outcome::Refused(Slug::Expired));
    };
    let pending: Pending = serde_json::from_str(&taken)
        .map_err(|e| Error::internal(format!("a google challenge's state: {e}")))?;
    let env = &call.deps.env;
    let allowed = allowed_emails(env)?;
    if allowed.is_empty() {
        let why = "OVERLORD_AUTH_ALLOW lists nobody".to_owned();
        audit_sign_in(call, None, (None, ip), Some(why));
        return Ok(Outcome::Refused(Slug::Disabled));
    }
    // The client is read before any await: the db guard must not be held across one.
    let google = Google::of(env, &call.deps.db(), call.now());
    let profile = match (code, google) {
        (Ok(code), Ok(Some(google))) => {
            google
                .profile(env, &code, &pending.verifier, &pending.redirect_uri)
                .await
        }
        (Err(why), _) => Err(why),
        (Ok(_), Ok(None)) => {
            let why = "this install's Google OAuth client was unset during the sign-in".to_owned();
            audit_sign_in(call, None, (None, ip), Some(why));
            return Ok(Outcome::Refused(Slug::Unconfigured));
        }
        (Ok(_), Err(e)) => Err(e.message().to_owned()),
    };
    let profile = match profile {
        Ok(profile) => profile,
        Err(why) => {
            audit_sign_in(call, None, (None, ip), Some(why));
            return Ok(Outcome::Refused(Slug::Exchange));
        }
    };
    let email = profile.email.as_str();
    let refusal = if !profile.email_verified {
        Some("Google has not verified this address")
    } else if !allowed.contains(&email.to_lowercase()) {
        Some("OVERLORD_AUTH_ALLOW does not list this address")
    } else {
        None
    };
    if let Some(why) = refusal {
        audit_sign_in(call, None, (Some(email), ip), Some(why.to_owned()));
        return Ok(Outcome::Refused(Slug::NotAllowed));
    }
    let now = call.now();
    let (sid_value, session) = {
        let db = call.deps.db();
        sweep_sessions(&db, now)?;
        create_session(&db, &web.subject, now)?
    };
    audit_sign_in(call, Some(&web.subject), (Some(email), ip), None);
    let (secure, sid) = cookie_rules(web);
    let cookies = vec![
        cookie(sid, &sid_value, SESSION_SECONDS, true, secure),
        cookie(
            "overlord_csrf",
            &session.csrf,
            SESSION_SECONDS,
            false,
            secure,
        ),
    ];
    Ok(Outcome::Signed {
        cookies,
        redirect: pending.redirect,
    })
}

/// Why Google sent no code, for the audit row.
fn no_code(error: Option<&str>) -> String {
    format!(
        "Google sent no code: {}",
        error.filter(|e| !e.is_empty()).unwrap_or("no reason given")
    )
}

/// Google's redirect after the consent screen. No Origin check: a navigation from Google carries none, or Google's.
/// The state is what proves this browser started the sign-in here ([`finish`]).
async fn callback(call: &Call, query: schema::GoogleCallback) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let ip = ip(call, &web);
    if let Some(spent) = attempts_left(call, ip.as_deref()) {
        return Ok(spent);
    }
    let Some(state) = query.state.filter(|s| !s.is_empty()) else {
        return moved(&Slug::Expired.page(), &[]);
    };
    let code = query
        .code
        .filter(|c| !c.is_empty())
        .ok_or_else(|| no_code(query.error.as_deref()));
    match finish(call, &web, &state, code, ip).await? {
        Outcome::Signed { cookies, redirect } => moved(&redirect, &cookies),
        Outcome::Refused(slug) => moved(&slug.page(), &[]),
    }
}

/// The callback's address, pasted by a browser on another machine, which could not load it: the same end, answered as
/// JSON with the cookies on the origin that sent it. A session-less mutation: a listed Origin and the per-address
/// bucket guard it, as the state guards the callback.
async fn paste(call: &Call, body: &[u8]) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    if !listed_origin(call) {
        // An Origin mismatch is noise, not an act: no audit row for it, or a stranger could grow the table.
        return Ok(error(StatusCode::FORBIDDEN, "origin mismatch", &[]));
    }
    let ip = ip(call, &web);
    if let Some(spent) = attempts_left(call, ip.as_deref()) {
        return Ok(spent);
    }
    let pairs = serde_json::from_slice::<schema::GooglePasteBody>(body)
        .ok()
        .and_then(|body| url::Url::parse(&body.url).ok())
        .map(|url| {
            url.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect::<Vec<_>>()
        });
    let value = |pairs: &[(String, String)], key: &str| {
        pairs
            .iter()
            .find(|(k, v)| k == key && !v.is_empty())
            .map(|(_, v)| v.clone())
    };
    let Some((pairs, state)) = pairs.and_then(|p| value(&p, "state").map(|s| (p, s))) else {
        return Ok(error(
            StatusCode::BAD_REQUEST,
            "the body is no callback URL",
            &[],
        ));
    };
    let code = value(&pairs, "code").ok_or_else(|| no_code(value(&pairs, "error").as_deref()));
    match finish(call, &web, &state, code, ip).await? {
        Outcome::Signed { cookies, .. } => answer(StatusCode::OK, schema::SignedIn {}, &cookies),
        Outcome::Refused(slug) => Ok(error(StatusCode::FORBIDDEN, slug.as_str(), &[])),
    }
}

fn logout(call: &Call) -> Answer {
    let web = web_of(call)?;
    let (session, mut cookies) = match mutating(call, &web) {
        Gate::Pass(found) => found,
        Gate::Stop(refusal) => return Ok(refusal),
    };
    let ip = ip(call, &web);
    {
        let db = call.deps.db();
        revoke_all(&db, &session.subject)?;
        let entry = AuditEntry {
            subject: Some(session.subject.clone()),
            verb: "auth.logout".into(),
            target: None,
            ip,
            outcome: "ok",
            detail: None,
        };
        audit(&db, &entry, call.now());
    }
    let (secure, sid) = cookie_rules(&web);
    cookies.push(cookie(sid, "", 0.0, true, secure));
    cookies.push(cookie("overlord_csrf", "", 0.0, false, secure));
    answer(StatusCode::OK, schema::Done { ok: true }, &cookies)
}

fn me(call: &Call) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let Some((session, cookies)) = session_of(call, &web) else {
        return Ok(error(StatusCode::UNAUTHORIZED, "no session", &[]));
    };
    answer(
        StatusCode::OK,
        schema::WebSession {
            csrf: session.csrf,
            subject: session.subject,
        },
        &cookies,
    )
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(get_google_start)))
        .routes(read().on(routes!(get_google_callback)))
        .routes(read().on(routes!(post_google_paste)))
        .routes(read().on(routes!(post_logout)))
        .routes(read().on(routes!(get_me)))
}

/// Start a Google sign-in: a browser navigation, sent on to Google's consent screen
#[utoipa::path(
    get,
    path = "/auth/google/start",
    tag = "auth",
    params(schema::GoogleStart),
    responses(
        (status = 302, description = "To Google's authorization endpoint (PKCE S256, scope `openid email`), whose redirect URI is, for a `web` client (`OVERLORD_GOOGLE_CLIENT_TYPE`), the callback under the web origin whose host is this Host, else under the first; for a `desktop` client, this Host's callback on loopback, else 127.0.0.1's at this listener's port; to `/login?error=disabled` when `OVERLORD_AUTH_ALLOW` lists nobody"),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 429, description = "Too many logins from this address, or in flight", body = schema::Error),
        (status = 503, description = "The session store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn get_google_start(call: Call, Query(query): Query<schema::GoogleStart>) -> Answer {
    start(&call, query)
}

/// Finish a Google sign-in: Google's redirect, sent on to the page the sign-in returns to
#[utoipa::path(
    get,
    path = "/auth/google/callback",
    tag = "auth",
    params(schema::GoogleCallback),
    responses(
        (status = 302, description = "Signed in: the session cookie and the CSRF cookie are set, and the browser goes to the start's `redirect` (`/` by default). Refused: to `/login?error=<slug>`, the slug `expired` (the state is spent, old or unknown), `not-allowed` (Google's address is unverified or not in `OVERLORD_AUTH_ALLOW`), `exchange` (Google refused the code or the profile) or `disabled` (`OVERLORD_AUTH_ALLOW` lists nobody)"),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 429, description = "Too many attempts from this address", body = schema::Error),
        (status = 503, description = "The session store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn get_google_callback(call: Call, Query(query): Query<schema::GoogleCallback>) -> Answer {
    callback(&call, query).await
}

/// Finish a Google sign-in from the callback's address, pasted by a browser that could not load it
#[utoipa::path(
    post,
    path = "/auth/google/paste",
    tag = "auth",
    request_body(content = schema::GooglePasteBody),
    responses(
        (status = 200, description = "Signed in: the session cookie and the CSRF cookie are set", body = schema::SignedIn),
        (status = 400, description = "The body is no callback URL: not `{url}`, or its query has no `state`", body = schema::Error),
        (status = 403, description = "Origin mismatch, or the sign-in is refused: `error` is the slug `expired`, `not-allowed`, `exchange` or `disabled`", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many attempts from this address", body = schema::Error),
        (status = 503, description = "The session store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn post_google_paste(call: Call, RawBody(body): RawBody) -> Answer {
    paste(&call, &body).await
}

/// Log out every session of the subject
#[utoipa::path(
    post,
    path = "/auth/logout",
    tag = "auth",
    responses(
        (status = 200, description = "Every session of the subject is revoked and the cookies are cleared", body = schema::Done),
        (status = 401, description = "No session", body = schema::Error),
        (status = 403, description = "Origin mismatch, or a missing or wrong x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many actions from this address or session", body = schema::Error)
    ),
    security(())
)]
async fn post_logout(call: Call) -> Answer {
    logout(&call)
}

/// Who the session cookie names
#[utoipa::path(
    get,
    path = "/auth/me",
    tag = "auth",
    responses(
        (status = 200, description = "The session's subject and CSRF token", body = schema::WebSession),
        (status = 401, description = "No session", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 503, description = "The session store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn get_me(call: Call) -> Answer {
    me(&call)
}
