//! The last request Mimic logged for one omp conversation (`GET /requests?session=<id>&limit=1`): the model and effort
//! that served it and the provider that answered, which with `mimic/auto*` are Mimic's choice, not the caller's.
//! Mimic keys its log on the conversation id omp sends as `X-Claude-Code-Session-Id`, which is omp's `get_state`
//! `sessionId` (it differs only after omp's `/fresh` or `/clear`, and a subagent's side request carries
//! `<id>:side:<hex>`).

use std::time::Duration;

use overlord_core::http::encode_uri_component;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::error::MimicError;
use super::reads::Reads;

/// How long the read may take.
const TIMEOUT: Duration = Duration::from_secs(5);

/// One request as Mimic logged it, cut to what serving it says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServedRequest {
    /// When Mimic logged it, ISO 8601.
    pub at: String,
    /// The model the caller asked for (`auto`, `claude-opus-5-5`, …).
    #[schema(required = true)]
    pub caller_model: Option<String>,
    /// The model that served it.
    #[schema(required = true)]
    pub target_model: Option<String>,
    /// The effort it was served at; null when the served model takes none.
    #[schema(required = true)]
    pub target_effort: Option<String>,
    /// `Anthropic` for Mimic's account pool, else the fallback provider that served it.
    #[schema(required = true)]
    pub provider: Option<String>,
    /// The auto router's cohort (`routed`, `control`, `shadow`); null when the router logged no decision.
    #[schema(required = true)]
    pub cohort: Option<String>,
}

/// A `/requests` entry, the fields [`ServedRequest`] keeps.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    at: String,
    #[serde(default)]
    caller_model: Option<String>,
    #[serde(default)]
    target_model: Option<String>,
    #[serde(default)]
    target_effort: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    auto_route: Option<AutoRoute>,
}

#[derive(Debug, Deserialize)]
struct AutoRoute {
    cohort: String,
}

#[derive(Debug, Deserialize)]
struct Page {
    requests: Vec<Entry>,
}

/// The newest request Mimic logged for `conversation`: `None` when it logged none, when Mimic is not set up, and when
/// it does not serve `/requests` (a gateway before Mimic 1.7.0 answers 404).
pub async fn last_request(
    reads: Result<Reads, MimicError>,
    conversation: &str,
) -> Result<Option<ServedRequest>, MimicError> {
    let reads = match reads {
        Ok(reads) => reads,
        Err(MimicError::NotConfigured { .. }) => return Ok(None),
        Err(e) => return Err(e),
    };
    let path = format!(
        "/requests?session={}&limit=1",
        encode_uri_component(conversation)
    );
    let body = match reads.get_json(&path, TIMEOUT).await {
        Ok(body) => body,
        Err(e) if e.status() == Some(404) => return Ok(None),
        Err(e) => return Err(e),
    };
    let page: Page = serde_json::from_value(body).map_err(|why| MimicError::Unreachable {
        url: reads.url().to_owned(),
        why: format!("its /requests answer does not fit: {why}"),
    })?;
    Ok(page.requests.into_iter().next().map(|e| ServedRequest {
        at: e.at,
        caller_model: e.caller_model,
        target_model: e.target_model,
        target_effort: e.target_effort,
        provider: e.provider,
        cohort: e.auto_route.map(|r| r.cohort),
    }))
}
