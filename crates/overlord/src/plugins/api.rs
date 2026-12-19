//! Who may call `/api/plugin/v1`: the host sends `x-overlord-plugin: <id>` with the user's own session, and this checks the
//! plugin it names (README section 4, step 5). The server refuses a call for a plugin that is not loaded, whose consent is
//! stale, or whose granted permissions lack the operation's kind, with the same `permission_denied` code the host answers
//! a frame with before it fetches anything.

use std::sync::Mutex;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use overlord_core::Error;
use overlord_core::exec::Exec;
use schemars::JsonSchema;
use serde::Serialize;
use utoipa::ToSchema;

use super::bridge::{PluginBridgeErrorCode, PluginBridgeErrorReason, PluginGithubFailure};
use super::grants::{self, Components};
use super::loader::{LoadedPlugin, Loader, PluginState};
use super::manifest::PluginManifestV1;
use super::permission::PermissionKind;
use crate::api::http::{ApiError, Call, Outcome, Principal, json_response};
use crate::locks::lock;

/// The header the host names the calling plugin in.
pub const PLUGIN_HEADER: &str = "x-overlord-plugin";

/// How long omp's list is reused.
const LIST_TTL_SECONDS: f64 = 5.0;

/// omp's plugin list and when it was read.
#[derive(Debug, Default)]
pub struct ListCache(Mutex<Option<(f64, Vec<LoadedPlugin>)>>);

impl ListCache {
    fn get(&self, now: f64) -> Option<Vec<LoadedPlugin>> {
        let held = lock(&self.0);
        held.as_ref()
            .filter(|(at, _)| (0.0..LIST_TTL_SECONDS).contains(&(now - at)))
            .map(|(_, plugins)| plugins.clone())
    }

    /// The last list read, however old: the plugins whose topics the change stream follows.
    pub fn last(&self) -> Vec<LoadedPlugin> {
        let held = lock(&self.0);
        held.as_ref()
            .map_or_else(Vec::new, |(_, plugins)| plugins.clone())
    }

    pub(crate) fn put(&self, now: f64, plugins: &[LoadedPlugin]) {
        *lock(&self.0) = Some((now, plugins.to_vec()));
    }

    /// Forgets the list: the next call reads omp's again, after an install, upgrade or removal changed it.
    pub fn clear(&self) {
        *lock(&self.0) = None;
    }
}

/// A `/api/plugin/v1` answer that failed: the HTTP status, a code to branch on and words for the person. The body is
/// `{error, code}`, and `code` is the bridge's [`PluginBridgeErrorCode`]; `reason` says more when the server knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema, ToSchema)]
pub struct PluginV1Error {
    pub error: String,
    pub code: PluginBridgeErrorCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub reason: Option<PluginBridgeErrorReason>,
    /// Why a GitHub read failed, when it is one (contract 1.10).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, value_type = Option<PluginGithubFailure>)]
    pub github: Option<Box<PluginGithubFailure>>,
}

/// A failure of a plugin-v1 route.
#[derive(Debug, Clone, PartialEq)]
pub struct V1Failure {
    pub status: StatusCode,
    pub body: PluginV1Error,
}

impl V1Failure {
    pub fn new(
        status: StatusCode,
        code: PluginBridgeErrorCode,
        message: impl Into<String>,
    ) -> V1Failure {
        V1Failure {
            status,
            body: PluginV1Error {
                error: message.into(),
                code,
                reason: None,
                github: None,
            },
        }
    }

    /// The failure of a GitHub read, said as `failure`; a missing scope also as contract 1.3's `reason`.
    #[must_use]
    pub fn with_github(mut self, failure: PluginGithubFailure) -> V1Failure {
        if let PluginGithubFailure::MissingScope { granted, .. } = &failure {
            self.body.reason = Some(PluginBridgeErrorReason::MissingScope {
                granted: granted.clone(),
            });
        }
        self.body.github = Some(Box::new(failure));
        self
    }

    pub fn denied(message: impl Into<String>) -> V1Failure {
        V1Failure::new(
            StatusCode::FORBIDDEN,
            PluginBridgeErrorCode::PermissionDenied,
            message,
        )
    }

    pub fn invalid(message: impl Into<String>) -> V1Failure {
        V1Failure::new(
            StatusCode::BAD_REQUEST,
            PluginBridgeErrorCode::InvalidParams,
            message,
        )
    }
}

impl From<ApiError> for V1Failure {
    fn from(e: ApiError) -> V1Failure {
        let code = match e.status() {
            StatusCode::BAD_REQUEST => PluginBridgeErrorCode::InvalidParams,
            StatusCode::NOT_FOUND => PluginBridgeErrorCode::NotFound,
            StatusCode::SERVICE_UNAVAILABLE | StatusCode::CONFLICT => {
                PluginBridgeErrorCode::Unavailable
            }
            StatusCode::FORBIDDEN => PluginBridgeErrorCode::PermissionDenied,
            StatusCode::TOO_MANY_REQUESTS => PluginBridgeErrorCode::RateLimited,
            _ => PluginBridgeErrorCode::Upstream,
        };
        V1Failure::new(e.status(), code, e.message())
    }
}

impl From<Error> for V1Failure {
    fn from(e: Error) -> V1Failure {
        ApiError::from(e).into()
    }
}

impl IntoResponse for V1Failure {
    fn into_response(self) -> Response {
        let value = serde_json::to_value(&self.body).unwrap_or(serde_json::Value::Null);
        let mut response = json_response(self.status, &value);
        response.extensions_mut().insert(Outcome {
            refused: true,
            error: false,
            detail: self.body.error,
            unaudited: false,
        });
        response
    }
}

/// omp's installed plugins with an Overlord block, through the cache, read off the async runtime.
pub async fn installed(
    call: &Call,
    exec: std::sync::Arc<dyn Exec>,
) -> Result<Vec<LoadedPlugin>, V1Failure> {
    let now = call.now();
    if let Some(plugins) = call.deps.plugins.listed.get(now) {
        return Ok(plugins);
    }
    let env = call.deps.env.clone();
    let plugins = tokio::task::spawn_blocking(move || Loader::list(&env, exec.as_ref()))
        .await
        .map_err(Error::internal)?
        .map_err(|e| {
            V1Failure::new(
                StatusCode::CONFLICT,
                PluginBridgeErrorCode::Unavailable,
                e.to_string(),
            )
        })?;
    call.deps.plugins.listed.put(now, &plugins);
    Ok(plugins)
}

/// The plugin a call is for, once its consent holds.
#[derive(Debug, Clone)]
pub struct Caller {
    pub plugin: LoadedPlugin,
    pub manifest: PluginManifestV1,
}

/// What `needs` requires of the plugin `call` names in [`PLUGIN_HEADER`]: it is loaded, enabled, its consent is current and,
/// when `needs` is a kind, its manifest declares it. The user's own session, token or the CLI's bearer may call; a
/// session's client token may not.
pub async fn authorize(call: &Call, needs: Option<PermissionKind>) -> Result<Caller, V1Failure> {
    if matches!(call.principal, Some(Principal::Child { .. })) {
        return Err(V1Failure::denied(
            "a session's token does not call plugin operations",
        ));
    }
    let Some(id) = call.header(PLUGIN_HEADER) else {
        return Err(V1Failure::invalid(format!(
            "send the calling plugin's id in the `{PLUGIN_HEADER}` header"
        )));
    };
    let exec = call.deps.seams.plugins.exec(&call.deps.env);
    let plugins = installed(call, exec).await?;
    let plugin = plugins.into_iter().find(|p| p.id == id).ok_or_else(|| {
        V1Failure::denied(format!(
            "plugin `{id}` is not installed with an Overlord block"
        ))
    })?;
    let PluginState::Ok(manifest) = plugin.state.clone() else {
        return Err(V1Failure::denied(format!(
            "plugin `{id}` has no valid Overlord block"
        )));
    };
    if !plugin.enabled {
        return Err(V1Failure::denied(format!("plugin `{id}` is turned off")));
    }
    if let Some(key) = &call.project {
        let db = call.deps.db();
        if !super::shown::plugins_on(&db, key)? {
            return Err(V1Failure::denied(format!(
                "plugin screens are turned off in workspace {key}"
            )));
        }
        if super::shown::hidden(&db, key)?
            .iter()
            .any(|hidden| hidden == id)
        {
            return Err(V1Failure::denied(format!(
                "plugin `{id}` is hidden in workspace {key}"
            )));
        }
    }
    let components = Components::read(&plugin.root);
    let grant_key = grants::grant_key(&manifest.permissions, &components);
    let stored = grants::stored(&call.deps.db(), id)?;
    let nothing = grants::nothing_to_review(&manifest.permissions, &components);
    if grants::state_of(&grant_key, nothing, stored.as_ref()) != grants::GrantState::Granted {
        return Err(V1Failure::denied(format!(
            "plugin `{id}` needs the user's review: its permissions or components are not allowed yet"
        )));
    }
    if let Some(kind) = needs
        && !manifest.permissions.iter().any(|p| p.kind() == kind)
    {
        tracing::info!("plugin-v1: {id} denied {}", kind.as_str());
        return Err(V1Failure::denied(format!(
            "plugin `{id}` did not declare `{}`: add it to permissions[] and have the user allow it",
            kind.as_str()
        )));
    }
    Ok(Caller { plugin, manifest })
}
