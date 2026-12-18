//! The helper every forwarded route goes through (design spec §4.3): one request to `/v1/<path>` with its caller and
//! timeout class, Vigie's status and body handed back unchanged, Vigie not answering as `503 Vigie unreachable at <url>:
//! <why>`, and, for the to-do reads, `tickets` removed from the body so the web's wire is the one it validates today.
//! A route forwards only while Vigie is on (`Vigie::load` refuses otherwise), once its own gates passed: who calls, the
//! workspace it names, and, for the inbox, whose sessions may read it (§12 D17).

use axum::body::Body;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use overlord_core::http::urlencode;
use overlord_core::json::dumps;
use overlord_core::{Env, Error};
use serde_json::Value;

use super::client::{Caller, Request, Vigie};
use super::config;
use crate::api::{ApiError, Call, Principal, Reply};
use crate::store::sessions::main_name;
use crate::store::workspaces::assert_workspace;

/// Vigie's answer to a forwarded request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forwarded {
    pub status: u16,
    pub body: String,
}

/// Removes every `tickets` key of `value`, at any depth: to-dos carry `tickets: [{workspace, slug, closed}]` in
/// Vigie's answers, which Overlord's contract does not have.
pub fn strip_tickets(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.shift_remove("tickets");
            map.values_mut().for_each(strip_tickets);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_tickets),
        _ => {}
    }
}

/// `request` sent to the configured Vigie; its answer as it came, but for `tickets` removed from a 2xx JSON body when
/// `without_tickets`. Vigie unconfigured or silent is `Error::Unavailable`.
pub async fn forward(
    env: &Env,
    request: &Request<'_>,
    without_tickets: bool,
) -> Result<Forwarded, Error> {
    forward_with(&Vigie::load(env)?, request, without_tickets).await
}

/// [`forward`] through `vigie`.
pub async fn forward_with(
    vigie: &Vigie,
    request: &Request<'_>,
    without_tickets: bool,
) -> Result<Forwarded, Error> {
    let answer = vigie.send(request).await?;
    let mut forwarded = Forwarded {
        status: answer.status,
        body: answer.body,
    };
    if without_tickets
        && (200..300).contains(&forwarded.status)
        && let Ok(mut value) = serde_json::from_str::<Value>(&forwarded.body)
    {
        strip_tickets(&mut value);
        forwarded.body = format!("{}\n", dumps(&value));
    }
    Ok(forwarded)
}

impl Forwarded {
    /// The route's answer: Vigie's status and body, as JSON.
    pub fn into_reply(self) -> Result<Reply, ApiError> {
        let status = StatusCode::from_u16(self.status)
            .map_err(|_| Error::internal(format!("Vigie answered status {}", self.status)))?;
        let mut response = Response::new(Body::from(self.body));
        *response.status_mut() = status;
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        Ok(Reply::raw(response).refused(!status.is_success()))
    }

    /// Vigie's 2xx answer read as the type the route promises; one that does not fit is refused rather than passed on.
    pub fn answer<T: serde::de::DeserializeOwned>(&self) -> Result<T, Error> {
        serde_json::from_str(&self.body)
            .map_err(|why| Error::refused(format!("Vigie answered what does not fit: {why}")))
    }

    /// The route's answer from Vigie's: a refusal passed through as it came, a 2xx read as `T` and answered from it.
    pub fn reply<T: serde::de::DeserializeOwned + crate::api::http::Answer>(
        self,
    ) -> Result<Reply, ApiError> {
        if !self.ok() {
            return self.into_reply();
        }
        crate::api::ok(self.answer::<T>()?)
    }

    /// Whether Vigie took the request: a 2xx.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as JSON, when Vigie took the request and answered JSON.
    pub fn json(&self) -> Option<Value> {
        if self.ok() {
            serde_json::from_str(&self.body).ok()
        } else {
            None
        }
    }
}

/// Who acted, as `Vigie-Caller` names them: the user's web session, their client token and the bearer (their CLI) are
/// [`Caller::User`]; a session's client token is its workspace's main session, or that session.
pub fn caller_of(call: &Call) -> Caller {
    match &call.principal {
        Some(Principal::Child { session, workspace }) => {
            let main = main_name(&call.deps.db(), workspace).is_ok_and(|main| main == *session);
            if main {
                Caller::Main {
                    workspace: workspace.clone(),
                }
            } else {
                Caller::Session {
                    name: session.clone(),
                    workspace: workspace.clone(),
                }
            }
        }
        Some(Principal::Bearer | Principal::User { .. } | Principal::Session { .. }) => {
            Caller::User
        }
        Some(Principal::Condition { .. }) | None => Caller::Service,
    }
}

/// The workspace a route's query names, which must exist: an unknown one is 404, as today.
pub fn workspace(call: &Call, key: &str) -> Result<(), Error> {
    assert_workspace(&call.deps.db(), key).map_err(|e| match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    })
}

/// Who may read the one inbox (§12 D17): the user, their CLI, overlordd, and the sessions of the home workspace
/// (`vigie.home`); any other workspace's session is refused, as it read no to-do before the move.
pub fn inbox_reader(call: &Call) -> Result<(), Error> {
    if let Some(Principal::Child { workspace, .. }) = &call.principal {
        let home = config::home(&call.deps.db(), &call.deps.env)?;
        if *workspace != home {
            return Err(Error::refused(format!(
                "the inbox belongs to {home}'s sessions"
            )));
        }
    }
    Ok(())
}

/// `request` sent as `call`'s caller; Vigie's answer, `tickets` removed when `without_tickets`.
pub async fn send_as(
    call: &Call,
    request: Request<'_>,
    without_tickets: bool,
) -> Result<Forwarded, Error> {
    let caller = caller_of(call);
    let request = Request {
        caller: Some(&caller),
        ..request
    };
    forward(&call.deps.env, &request, without_tickets).await
}

/// The headers an icon's answer keeps: its type, its caching and its etag, and what keeps it from running anything.
const ICON_HEADERS: [HeaderName; 5] = [
    header::CONTENT_TYPE,
    header::CACHE_CONTROL,
    header::ETAG,
    header::X_CONTENT_TYPE_OPTIONS,
    header::CONTENT_SECURITY_POLICY,
];

/// `request` sent as `call`'s caller, Vigie's answer passed through as bytes with [`ICON_HEADERS`]: an icon, or a 304.
pub async fn reply_bytes(call: &Call, request: Request<'_>) -> Result<Reply, ApiError> {
    let caller = caller_of(call);
    let request = Request {
        caller: Some(&caller),
        ..request
    };
    let answer = Vigie::load(&call.deps.env)?.send_bytes(&request).await?;
    let status = StatusCode::from_u16(answer.status)
        .map_err(|_| Error::internal(format!("Vigie answered status {}", answer.status)))?;
    let mut response = Response::new(Body::from(answer.body));
    *response.status_mut() = status;
    for (name, value) in &answer.headers {
        if let Some(kept) = ICON_HEADERS.iter().find(|h| h.as_str() == name)
            && let Ok(value) = HeaderValue::from_str(value)
        {
            response.headers_mut().insert(kept.clone(), value);
        }
    }
    let refused = !status.is_success() && status != StatusCode::NOT_MODIFIED;
    Ok(Reply::raw(response).refused(refused))
}

/// An icon URL of a Vigie answer, `/v1/sources/<source>/icon?v=<sha>`, as overlordd serves it:
/// `/api/sources/<source>/icon?project=<key>&v=<sha>`. Any other URL is left as it is.
pub fn icon_url(url: &str, key: &str) -> Option<String> {
    let rest = url.strip_prefix("/v1/sources/")?;
    let (source, query) = rest.split_once("/icon")?;
    let sha = query
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix("v="))
        .unwrap_or_default();
    Some(format!(
        "/api/sources/{source}/icon?{}",
        urlencode(&[("project", key), ("v", sha)])
    ))
}
