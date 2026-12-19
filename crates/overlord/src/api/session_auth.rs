//! Who a request to `/api` is (the bearer token, a client token of the user's or a session's, or a web
//! session's cookie, rotated at half-life), and the guard a session's mutation passes: a listed origin, the session's
//! CSRF token, the per-address and per-session action buckets.

use std::sync::{Mutex, OnceLock};

use axum::http::StatusCode;
use overlord_core::Env;

use super::auth::limits::Limiter;
use super::auth::sessions::{SESSION_SECONDS, Session, same_token, session_for};
use super::http::{Call, Principal, Refusal};
use super::web::{WebDeps, configured_origins};
use crate::locks::lock;
use crate::store::tokens::{TokenOwner, token_owner};

/// The buckets every browser mutation spends, the sign-in's own, and the origins CORS and the guards accept.
#[derive(Debug)]
pub struct WebGuards {
    pub action: Limiter,
    pub ip: Limiter,
    pub login: Limiter,
    pub login_global: Limiter,
    origins: OnceLock<Vec<String>>,
    /// Whether the unset-proxy warning was logged already: once per app.
    warned_proxy: Mutex<bool>,
}

impl Default for WebGuards {
    fn default() -> WebGuards {
        WebGuards {
            action: Limiter::new(60.0, 1.0),
            ip: Limiter::new(10.0, 1.0 / 6.0),
            login: Limiter::new(5.0, 1.0 / 12.0),
            login_global: Limiter::new(120.0, 1.0),
            origins: OnceLock::new(),
            warned_proxy: Mutex::new(false),
        }
    }
}

impl WebGuards {
    /// The web origins, read once: `OVERLORD_WEB_ORIGINS`, the web app's origin first.
    pub fn origins(&self, env: &Env, web: Option<&WebDeps>) -> &[String] {
        self.origins.get_or_init(|| {
            let configured = configured_origins(env);
            match web {
                None => configured,
                Some(web) => std::iter::once(web.origin.clone())
                    .chain(configured.into_iter().filter(|o| *o != web.origin))
                    .collect(),
            }
        })
    }
}

/// The cookie rules from the configured origin: `__Host-` needs Secure, so plain http keeps the plain name.
pub fn cookie_rules(web: &WebDeps) -> (bool, &'static str) {
    let secure = web.origin.starts_with("https:");
    (
        secure,
        if secure {
            "__Host-overlord_sid"
        } else {
            "overlord_sid"
        },
    )
}

/// A `Set-Cookie` value.
pub fn cookie(name: &str, value: &str, max_age: f64, http_only: bool, secure: bool) -> String {
    format!(
        "{name}={value}; Path=/; Max-Age={}; SameSite=Strict{}{}",
        overlord_core::json::stringify(&serde_json::json!(max_age)),
        if http_only { "; HttpOnly" } else { "" },
        if secure { "; Secure" } else { "" }
    )
}

/// The cookie `name` in a `Cookie` header.
pub fn read_cookie<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|part| {
        let part = part.trim();
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        (key == name).then_some(value)
    })
}

/// The session behind the request's cookie, with the rotated cookie to set when the id was due.
pub fn session_of(call: &Call, web: &WebDeps) -> Option<(Session, Vec<String>)> {
    let (secure, sid) = cookie_rules(web);
    let value = read_cookie(call.header("cookie").unwrap_or(""), sid)?;
    let used = session_for(&call.deps.db(), value, call.now()).ok()??;
    let cookies = used
        .rotated
        .map_or_default(|next| vec![cookie(sid, &next, SESSION_SECONDS, true, secure)]);
    Some((used.session, cookies))
}

/// Who the request came from: the peer, or, when the peer is the configured proxy, the rightmost
/// `X-Forwarded-For` hop; an IPv4-mapped address reads as its plain form.
pub fn ip_of(call: &Call, guards: &WebGuards, web: &WebDeps) -> Option<String> {
    let peer = call
        .ip
        .as_deref()
        .map(|ip| ip.strip_prefix("::ffff:").unwrap_or(ip).to_owned());
    let forwarded = call.header("x-forwarded-for");
    if forwarded.is_some() && web.trusted_proxy.is_none() {
        let mut warned = lock(&guards.warned_proxy);
        if !*warned {
            *warned = true;
            tracing::info!(
                "web: ignoring X-Forwarded-For, OVERLORD_WEB_PROXY is unset: every client behind a proxy reads as one address"
            );
        }
    }
    let (Some(forwarded), Some(proxy)) = (forwarded, web.trusted_proxy.as_deref()) else {
        return peer;
    };
    if peer.as_deref() != Some(proxy) {
        return peer;
    }
    match forwarded.split(',').map(str::trim).rfind(|h| !h.is_empty()) {
        Some(last) => Some(last.strip_prefix("::ffff:").unwrap_or(last).to_owned()),
        None => peer,
    }
}

/// The bearer first, in constant time; then a client token (a session's or the user's); else the session cookie, rotation
/// included.
pub fn authorize(call: &Call) -> Option<Principal> {
    let deps = &call.deps;
    let header = call.header("authorization").unwrap_or("");
    if !deps.token.is_empty() && same_token(header, &format!("Bearer {}", deps.token)) {
        return Some(Principal::Bearer);
    }
    if let Some(token) = header.strip_prefix("Bearer ")
        && let Ok(Some(owner)) = token_owner(&deps.db(), token)
    {
        return Some(match owner {
            TokenOwner::Session { workspace, session } => Principal::Child { session, workspace },
            TokenOwner::User { name } => Principal::User { name },
            TokenOwner::Condition { workspace, lens } => Principal::Condition { workspace, lens },
        });
    }
    let web = deps.web.as_ref()?;
    let (session, set_cookies) = session_of(call, web)?;
    Some(Principal::Session {
        subject: session.subject,
        csrf: session.csrf,
        session_id: session.id,
        created_ts: session.created_ts,
        set_cookies,
    })
}

fn origin_or_csrf() -> Refusal {
    Refusal {
        status: StatusCode::FORBIDDEN,
        error: "origin or csrf check failed".into(),
    }
}

/// Why a session's mutation is refused, or `None`: a listed Origin, a held address bucket, the session's
/// `x-overlord-csrf`, a held session bucket, in that order.
pub fn mutation_refusal(
    call: &Call,
    web: &WebDeps,
    csrf: &str,
    session_id: &str,
) -> Option<Refusal> {
    let deps = &call.deps;
    let guards = &deps.guards;
    let listed = call
        .header("origin")
        .is_some_and(|origin| deps.origins().iter().any(|o| o == origin));
    if !listed {
        return Some(origin_or_csrf());
    }
    let now = deps.now();
    if let Some(ip) = ip_of(call, guards, web)
        && !guards.action.take(&format!("ip:{ip}"), now)
    {
        return Some(Refusal {
            status: StatusCode::TOO_MANY_REQUESTS,
            error: "too many actions from this address".into(),
        });
    }
    if !same_token(call.header("x-overlord-csrf").unwrap_or(""), csrf) {
        return Some(origin_or_csrf());
    }
    if !guards.action.take(&format!("session:{session_id}"), now) {
        return Some(Refusal {
            status: StatusCode::TOO_MANY_REQUESTS,
            error: "too many actions in this session".into(),
        });
    }
    None
}
