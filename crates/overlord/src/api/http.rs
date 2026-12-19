//! The API's request and answer types: a 200 answer (`ok`) and a failure (`problem`), the API's status map
//! ([`ApiError`]), who called ([`Call`], [`Caller`]), and which action a route performs ([`AuditWhat`]). The router,
//! its gate and its audit are [`super::gate`]'s.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use overlord_core::Error;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::json::dumps;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use super::{ApiDeps, schema};

/// The deps every route shares.
pub type Shared = Arc<ApiDeps>;

/// Who called.
#[derive(Debug, Clone, PartialEq)]
pub enum Principal {
    /// The bearer token.
    Bearer,
    /// A client token of the user's (`store::tokens`): what the bearer may, as the user through the client they enrolled.
    User { name: String },
    /// A session, by its client token (`store::tokens`): its verbs, and the allowlisted reads, as that session.
    Child { session: String, workspace: String },
    /// A condition script's token (`store::tokens`): GET on the public API of its workspace; a lens's refresh script's
    /// (`lens` set) also its lens's egress fetch.
    Condition {
        workspace: String,
        lens: Option<String>,
    },
    /// A web session, opened by a Google sign-in.
    Session {
        subject: String,
        csrf: String,
        session_id: String,
        created_ts: f64,
        /// The rotated cookie issued at half-life, set on the answer.
        set_cookies: Vec<String>,
    },
}

/// A refusal the mutation guard answers instead of the route: 403 or 429.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: StatusCode,
    pub error: String,
}

/// Who sent an action: the socket's peer, the workspace the query names, and whether the user's web session
/// sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub ip: Option<String>,
    pub project: Option<String>,
    pub from_web_session: bool,
}

/// What a route fails with, mapped to its HTTP answer.
#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// A status and its words; audited as refused.
    Http(StatusCode, String),
    /// The input does not fit its type: 400, audited as refused.
    Invalid(String),
    /// A core error: not found 404, unavailable 503, any other refusal 409, a crash 500 (audited as an error).
    Core(Error),
}

impl From<Error> for ApiError {
    fn from(e: Error) -> ApiError {
        ApiError::Core(e)
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> ApiError {
        ApiError::Core(Error::internal(e))
    }
}

impl ApiError {
    /// A `HTTPException` of `status`.
    pub fn http(status: StatusCode, message: impl Into<String>) -> ApiError {
        ApiError::Http(status, message.into())
    }

    /// The answer's status.
    pub fn status(&self) -> StatusCode {
        match self {
            ApiError::Http(status, _) => *status,
            ApiError::Invalid(_) => StatusCode::BAD_REQUEST,
            ApiError::Core(Error::NotFound(_)) => StatusCode::NOT_FOUND,
            ApiError::Core(Error::Unavailable(_)) => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Core(Error::Unanswered(_)) => StatusCode::GATEWAY_TIMEOUT,
            ApiError::Core(Error::Internal(_)) => StatusCode::INTERNAL_SERVER_ERROR,
            ApiError::Core(_) => StatusCode::CONFLICT,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            ApiError::Http(_, message) | ApiError::Invalid(message) => message,
            ApiError::Core(e) => e.message(),
        }
    }

    /// Whether the audit row reads `refused` (every failure but a crash) rather than `error`.
    pub fn refused(&self) -> bool {
        !matches!(self, ApiError::Core(Error::Internal(_)))
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = problem(self.status(), self.message());
        response.extensions_mut().insert(Outcome {
            refused: self.refused(),
            error: !self.refused(),
            detail: self.message().to_owned(),
            unaudited: false,
        });
        response
    }
}

/// What the audit row of an answer reads ([`super::gate`]), carried on the answer from the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Audited as refused.
    pub refused: bool,
    /// Audited as an error (a crash), logged.
    pub error: bool,
    pub detail: String,
    /// No audit row unless refused ([`Reply::unaudited`]).
    pub unaudited: bool,
}

/// A route's answer and the audit row's detail.
#[derive(Debug)]
pub struct Reply {
    pub response: Response,
    pub detail: Option<String>,
    /// The answer carries a refusal of its own (a verb's non-zero exit): audited as refused, still answered as is.
    pub refused: bool,
    /// A read the route repeats on a timer (a queued run's wait): its success writes no audit row, its refusal or
    /// error still does.
    pub unaudited: bool,
}

impl Reply {
    /// Any answer as it is: an event stream, a file, a redirect.
    pub fn raw(response: Response) -> Reply {
        Reply {
            response,
            detail: None,
            refused: false,
            unaudited: false,
        }
    }

    /// The audit row's detail.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Reply {
        self.detail = Some(detail.into());
        self
    }

    /// Audited as refused, whatever the status it answers with.
    #[must_use]
    pub fn refused(mut self, refused: bool) -> Reply {
        self.refused = refused;
        self
    }

    /// No audit row when it succeeds ([`Reply::unaudited`]).
    #[must_use]
    pub fn unaudited(mut self, unaudited: bool) -> Reply {
        self.unaudited = unaudited;
        self
    }
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        let mut response = self.response;
        response.extensions_mut().insert(Outcome {
            refused: self.refused,
            error: false,
            detail: self.detail.unwrap_or_default(),
            unaudited: self.unaudited,
        });
        response
    }
}

/// A JSON answer: `JSON.stringify(value, undefined, 2)` and a newline, `content-type: application/json`.
pub fn json_response(status: StatusCode, value: &Value) -> Response {
    let mut response = Response::new(Body::from(format!("{}\n", dumps(value))));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

/// What an answer may be: a type utoipa derives a schema from. `ComposeSchema` is the bound utoipa's own derive and
/// containers carry and `serde_json::Value` does not, so an untyped answer (`json!`, a `Value`, a `Vec<Value>`) does not
/// compile: the document, and the web client generated from it, describe the type that is serialized.
pub trait Answer: Serialize + ToSchema + utoipa::__dev::ComposeSchema {}

impl<T: Serialize + ToSchema + utoipa::__dev::ComposeSchema> Answer for T {}

/// The 200 every read and action answers with: a typed value, the type its route's `#[utoipa::path]` names as body.
pub fn ok<T: Answer>(value: T) -> Result<Reply, ApiError> {
    answered(StatusCode::OK, value)
}

/// A typed answer under another status (a 202, a webhook's own status).
pub fn answered<T: Answer>(status: StatusCode, value: T) -> Result<Reply, ApiError> {
    let value = serde_json::to_value(value)?;
    Ok(Reply::raw(json_response(status, &value)))
}

/// A failure as the API writes one: the status, and `{error}` in the CLI's JSON.
pub fn problem(status: StatusCode, error: &str) -> Response {
    let body = schema::Error {
        error: error.to_owned(),
    };
    json_response(status, &serde_json::to_value(body).unwrap_or(Value::Null))
}

/// The path parameters a route matched, decoded, for an audit row's target.
pub type Params<'a> = &'a [(String, String)];

/// How an audit row names its target, even when the input did not fit.
#[derive(Clone, Copy)]
pub enum Target {
    /// The raw (decoded) path parameter, `""` when absent.
    Param(&'static str),
    /// The raw (decoded) query parameter, `""` when absent.
    Query(&'static str),
    /// A fixed text.
    Fixed(&'static str),
    /// Computed from the path parameters.
    Params(fn(Params<'_>) -> String),
    /// Computed from the body as sent (read before the route, within its cap).
    Body(fn(&[u8]) -> String),
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Param(name) => write!(f, "Param({name})"),
            Target::Query(name) => write!(f, "Query({name})"),
            Target::Fixed(text) => write!(f, "Fixed({text})"),
            Target::Params(_) => f.write_str("Params(..)"),
            Target::Body(_) => f.write_str("Body(..)"),
        }
    }
}

/// Which action a route performs.
#[derive(Debug, Clone, Copy)]
pub struct AuditWhat {
    pub verb: &'static str,
    pub target: Target,
}

impl AuditWhat {
    pub fn new(verb: &'static str, target: Target) -> AuditWhat {
        AuditWhat { verb, target }
    }
}

/// The value of `name` in `params`, `""` when absent.
pub fn param<'a>(params: Params<'a>, name: &str) -> &'a str {
    params
        .iter()
        .find(|(k, _)| k == name)
        .map_or("", |(_, v)| v.as_str())
}

/// Who calls, as the gate ([`super::gate`]) read it before the route: the deps, the headers, the socket's peer, the
/// query as sent, and the principal (`None` on the auth routes, which prove it themselves). A route takes it as its
/// first extractor.
#[derive(Debug, Clone)]
pub struct Call {
    pub deps: Shared,
    pub headers: HeaderMap,
    /// The socket's peer, as Bun's `requestIP` gives it.
    pub ip: Option<String>,
    /// The query's non-empty `project`, for [`Call::caller`].
    pub project: Option<String>,
    pub principal: Option<Principal>,
}

impl Call {
    /// The request as the gate reads it, before any principal.
    pub fn of(deps: Shared, parts: &Parts) -> Call {
        let project = super::extract::first_pairs(parts.uri.query())
            .into_iter()
            .find(|(k, v)| k == "project" && !v.is_empty())
            .map(|(_, v)| v);
        Call {
            deps,
            headers: parts.headers.clone(),
            ip: parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip().to_string()),
            project,
            principal: None,
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    pub fn now(&self) -> f64 {
        self.deps.now()
    }

    /// Whether the user's web session sent the request.
    pub fn from_web_session(&self) -> bool {
        matches!(self.principal, Some(Principal::Session { .. }))
    }

    /// The caller: the peer, the query's non-empty `project`, the session flag.
    pub fn caller(&self) -> Caller {
        Caller {
            ip: self.ip.clone(),
            project: self.project.clone(),
            from_web_session: self.from_web_session(),
        }
    }

    /// Only a session passes, the user's own hand; anything else is refused (409) in `refusal`'s words.
    pub fn user_only(&self, refusal: &str) -> Result<(), ApiError> {
        if self.from_web_session() {
            Ok(())
        } else {
            Err(Error::refused(refusal).into())
        }
    }

    /// The subject an audit row names.
    pub fn subject(&self) -> String {
        match &self.principal {
            Some(Principal::Session { subject, .. }) => format!("web:{subject}"),
            Some(Principal::User { name }) => format!("{USER_PRINCIPAL}:{name}"),
            Some(Principal::Child { session, .. }) => format!("session:{session}"),
            Some(Principal::Condition {
                workspace,
                lens: None,
            }) => format!("condition:{workspace}"),
            Some(Principal::Condition {
                workspace,
                lens: Some(lens),
            }) => format!("condition:{workspace}:lens:{lens}"),
            _ => "api".to_owned(),
        }
    }
}

impl FromRequestParts<Shared> for Call {
    type Rejection = std::convert::Infallible;

    /// The gate's reading of the request; a router built without the gate (none in overlordd) reads it afresh.
    fn from_request_parts(
        parts: &mut Parts,
        deps: &Shared,
    ) -> impl Future<Output = Result<Call, Self::Rejection>> + Send {
        std::future::ready(Ok(parts
            .extensions
            .remove::<Call>()
            .unwrap_or_else(|| Call::of(Arc::clone(deps), parts))))
    }
}
