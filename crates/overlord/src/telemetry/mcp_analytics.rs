//! PostHog MCP Analytics: each `/api/mcp` `tools/call` sent as a `$mcp_tool_call` event to the EU PostHog project
//! whose project token is the perso secret `POSTHOG_PROJECT_TOKEN`, read once at overlordd's start; no token, no
//! capture. `/api/mcp` is hand-rolled JSON-RPC, so this is the SDK's manual API: no analytics argument is added to the
//! tools and the answer goes out as the verb gave it. An event carries the tool, the calling session (its
//! `$session_id`), the timing and the outcome with a failure's redacted text, never the arguments nor the verb's
//! output, which hold tickets, notes and `config set`'s secret values. A refusal is `$mcp_is_error`, not a
//! `$exception`: refusing is a guard's normal answer.

use std::sync::Arc;

use overlord_core::Error;
use posthog::mcp::{
    McpAnalytics, McpOptionsBuilder, StartedToolCall, ToolCallRequest, TransportSession,
};
use rmcp::model::{CallToolResult, ContentBlock, Implementation};

// shortcut: EU only; add a setting when a project of another region is used.
pub const POSTHOG_HOST: &str = "https://eu.i.posthog.com";

/// The analytics `/api/mcp` reports through, and the client whose `shutdown` sends what is still queued. A blank
/// token gives a client that sends nothing.
pub async fn start(token: &str) -> Result<(Arc<McpAnalytics>, Arc<posthog::Client>), Error> {
    let options = McpOptionsBuilder::default()
        .context(false)
        .capture_model(false)
        .conversation_id(false)
        .capture_parameters(false)
        .capture_responses(false)
        .exception_autocapture(false)
        .build()
        .map_err(|e| Error::internal(format!("MCP analytics options: {e}")))?;
    let client = Arc::new(posthog::client((token, POSTHOG_HOST)).await);
    Ok((
        Arc::new(McpAnalytics::new(Arc::clone(&client), options)),
        client,
    ))
}

/// One `tools/call` of `tool` followed from now; `session`, the calling session's name, groups its calls.
pub fn start_call(analytics: &McpAnalytics, tool: &str, session: Option<&str>) -> StartedToolCall {
    let request = ToolCallRequest::new(tool, None)
        .server(Implementation::new("overlord", env!("CARGO_PKG_VERSION")));
    analytics.start_tool_call(match session {
        Some(name) => request.transport_session(TransportSession::Id(name.to_owned())),
        None => request,
    })
}

/// Sends the call's event: `failure`, the text the caller read, when the tool refused, failed or never ran.
pub fn finish_call(call: StartedToolCall, failure: Option<String>) {
    let result = match failure {
        Some(text) => CallToolResult::error(vec![ContentBlock::text(text)]),
        None => CallToolResult::success(Vec::new()),
    };
    // With `conversation_id` off the SDK hands back the result unchanged: the reply is built from the verb's own.
    let _ = call.complete(result);
}
