//! overlordd's HTTP client of Mimic's gateway: every route is under `mimic.url` and takes `Authorization: Bearer <key>`.
//! The catalog the generated `models.yml` lists (`GET /v1/models`) goes through it; the watcher's Messages call
//! (`watcher/call.rs`) and omp's own calls are the other users of the same address and key. Mimic 1.7.0 and later also
//! serve `/status` and `/requests` here to a gateway key: [`super::reads`] reads them here when Mimic's control API is
//! not on this host.

use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::{HttpClient, Reply, encode_uri_component};
use serde_json::Value;

use super::config::{self, MimicConfig};
use super::error::MimicError;

fn is_embedding(model: &Value) -> bool {
    model
        .get("dimensions")
        .and_then(Value::as_u64)
        .is_some_and(|dimensions| dimensions > 0)
}

/// The Messages API version every Mimic request names.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// How long one page of `GET /v1/models` may take.
pub const MODELS_TIMEOUT: Duration = Duration::from_secs(5);

/// One model Mimic lists, with its window (`max_input_tokens`) and output limit (`max_tokens`) when it says them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub display_name: Option<String>,
    pub max_input_tokens: Option<u64>,
    pub max_tokens: Option<u64>,
}

/// Mimic at its address, with its key. `Debug` leaves the key out.
#[derive(Clone)]
pub struct Gateway {
    config: MimicConfig,
    http: HttpClient,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway")
            .field("url", &self.config.url)
            .finish_non_exhaustive()
    }
}

impl Gateway {
    /// Mimic as `env` configures it: [`MimicError::NotConfigured`] while `mimic.url` or the key is unset.
    pub fn of(env: &Env) -> Result<Gateway, MimicError> {
        Gateway::with(config::load(env)?, env)
    }

    /// Mimic at `config`, whatever `env` configures: setup checks a key before it keeps it.
    pub fn with(config: MimicConfig, env: &Env) -> Result<Gateway, MimicError> {
        let http = HttpClient::new(env).map_err(|e| MimicError::Config(e.message().to_owned()))?;
        Ok(Gateway { config, http })
    }

    pub fn url(&self) -> &str {
        &self.config.url
    }

    /// `method {url}{path}` with the key and `body` as JSON, its reply whatever the status: only the transport fails it.
    pub async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Reply, MimicError> {
        bearer_send(
            &self.http,
            &self.config.url,
            &self.config.key,
            (method, path),
            body,
            timeout,
        )
        .await
    }

    /// `GET {url}{path}` with the key, its body as JSON.
    pub async fn get_json(&self, path: &str, timeout: Duration) -> Result<Value, MimicError> {
        bearer_json(
            &self.http,
            &self.config.url,
            &self.config.key,
            path,
            timeout,
        )
        .await
    }

    /// Chat models from `GET /v1/models`, page after page within [`MODELS_TIMEOUT`] per page.
    /// Rows with positive embedding dimensions belong only to the embedding catalog.
    pub async fn models(&self) -> Result<Vec<ModelInfo>, MimicError> {
        self.list_models(|id, model| {
            if is_embedding(model) {
                return None;
            }
            Some(ModelInfo {
                id: id.to_owned(),
                display_name: model
                    .get("display_name")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                max_input_tokens: model.get("max_input_tokens").and_then(Value::as_u64),
                max_tokens: model.get("max_tokens").and_then(Value::as_u64),
            })
        })
        .await
    }

    /// The exact IDs Mimic advertises with positive embedding dimensions.
    pub(crate) async fn embedding_models(&self) -> Result<Vec<String>, MimicError> {
        self.list_models(|id, model| is_embedding(model).then(|| id.to_owned()))
            .await
    }

    async fn list_models<T>(
        &self,
        select: impl Fn(&str, &Value) -> Option<T>,
    ) -> Result<Vec<T>, MimicError> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let mut path = "/v1/models?limit=1000".to_owned();
            if let Some(after) = &after {
                path.push_str("&after_id=");
                path.push_str(&encode_uri_component(after));
            }
            let page = self.get_json(&path, MODELS_TIMEOUT).await?;
            for model in page
                .get("data")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(id) = model.get("id").and_then(Value::as_str)
                    && let Some(entry) = select(id, model)
                {
                    out.push(entry);
                }
            }
            let more = page.get("has_more").and_then(Value::as_bool) == Some(true);
            let last = page
                .get("last_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            match last {
                Some(last) if more && after.as_deref() != Some(last.as_str()) => after = Some(last),
                _ => return Ok(out),
            }
        }
    }
}

/// `method {base}{path}` with `Authorization: Bearer <token>` and `body` as JSON, its reply whatever the status. Errors
/// name `base`, never the token.
pub(super) async fn bearer_send(
    http: &HttpClient,
    base: &str,
    token: &str,
    (method, path): (&str, &str),
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Reply, MimicError> {
    let url = format!("{base}{path}");
    let authorization = format!("Bearer {token}");
    let mut headers = vec![
        ("authorization", authorization.as_str()),
        ("accept", "application/json"),
        ("anthropic-version", ANTHROPIC_VERSION),
    ];
    if body.is_some() {
        headers.push(("content-type", "application/json"));
    }
    http.send(
        method,
        &url,
        &headers,
        body.map(Value::to_string),
        Some(timeout),
    )
    .await
    .map_err(|e| MimicError::Unreachable {
        url: base.to_owned(),
        why: e.to_string(),
    })
}

/// `GET {base}{path}` with `Authorization: Bearer <token>`, its body as JSON. Errors name `base`, never the token.
pub(super) async fn bearer_json(
    http: &HttpClient,
    base: &str,
    token: &str,
    path: &str,
    timeout: Duration,
) -> Result<Value, MimicError> {
    let unreachable = |why: String| MimicError::Unreachable {
        url: base.to_owned(),
        why,
    };
    let reply = bearer_send(http, base, token, ("GET", path), None, timeout).await?;
    if !reply.ok() {
        return Err(MimicError::Status {
            url: base.to_owned(),
            status: reply.status,
            text: http_error(reply.status, &reply.body),
        });
    }
    serde_json::from_str(&reply.body)
        .map_err(|e| unreachable(format!("GET {path} answered no JSON: {e}")))
}

/// An HTTP error body (`{"type":"error","error":{"type","message"}}`) as `"<status> <type>: <message>"`; a body of another
/// shape keeps its first 300 characters as the message. A 529 without a type says `overloaded_error`.
pub fn http_error(status: u16, body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let error = parsed.as_ref().map(|v| v.get("error").unwrap_or(v));
    // proxyd's control routes answer `{"error": "<message>"}`.
    let bare = error.and_then(Value::as_str).filter(|s| !s.is_empty());
    let text = |key: &str| {
        error
            .and_then(|e| e.get(key))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let kind = text("type").unwrap_or_else(|| {
        match status {
            529 => "overloaded_error",
            429 => "rate_limit_error",
            s if s >= 500 => "api_error",
            _ => "error",
        }
        .to_owned()
    });
    let message = text("message")
        .or(bare.map(str::to_owned))
        .unwrap_or_else(|| {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                "(no body)".to_owned()
            } else {
                trimmed.chars().take(300).collect()
            }
        });
    format!("{status} {kind}: {message}")
}

/// The longest [`explain_failure`] waits for Mimic.
pub const EXPLAIN_TIMEOUT: Duration = Duration::from_secs(2);

/// What a failed `omp -p` says (`why`: omp's last stderr line, or that it did not answer), unless Mimic is configured and
/// does not answer: then `Mimic unreachable at <url>: …`, the one cause overlord can name better than omp does. Asked
/// only on the failure path, for at most [`EXPLAIN_TIMEOUT`] and never past `remaining`, what is left of the caller's
/// budget: with none left, `why` as it is.
pub async fn explain_failure(env: &Env, why: String, remaining: Duration) -> String {
    let wait = EXPLAIN_TIMEOUT.min(remaining);
    if wait.is_zero() {
        return why;
    }
    let Ok(gateway) = Gateway::of(env) else {
        return why;
    };
    match gateway.get_json("/v1/models?limit=1", wait).await {
        Err(e @ MimicError::Unreachable { .. }) => e.report(),
        _ => why,
    }
}
