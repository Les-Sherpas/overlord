//! `POST /api/mcp`: a session's overlord verbs as MCP tools (Streamable HTTP, JSON answers only, stateless). One
//! JSON-RPC message per request: `initialize`, `ping`, `tools/list` (the caller's role's tools, `cli::tools`) and
//! `tools/call`, which builds the verb's argv and runs it as the session through the dispatcher `POST /api/verb` uses:
//! its access class and its gates decide, and the tool's text is the verb's stdout. A notification answers 202. `GET`
//! and `DELETE` answer 405 (`Allow: POST`): the server holds no session to end and opens no server-to-client stream.
//! Audited as `mcp.call`, target the tool; the other JSON-RPC methods write no row. Each `tools/call` is also reported
//! to PostHog MCP Analytics while it is on (`telemetry::mcp_analytics`). omp reaches it through the
//! `overlord` entry of `mcp.json` (`crate::omp::managed_entry`).

use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use serde_json::{Map, Value};

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::RawBody;
use crate::api::gate::{BodyCap, audited};
use crate::api::http::{ApiError, ok};
use crate::api::{Call, Principal, Reply, Shared, Target, schema};
use crate::caller;
use crate::cli::tools::{Built, ListedTool, Tool, for_session, tools};
use crate::cli::{Inputs, Invocation};
use crate::profile::Role;
use crate::telemetry::mcp_analytics;

/// The MCP revisions this server answers in; an `initialize` asking another gets the first.
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(
            audited("mcp.call", Target::Body(tool_of))
                .cap(BodyCap::verb())
                .on(routes!(answer)),
        )
        .route("/mcp", get(no_stream).delete(no_stream))
}

/// Streamable HTTP's other two methods: the optional `GET` stream omp opens after `initialize`, and the `DELETE` that
/// ends a session. This server keeps no session and sends nothing unasked, which the transport has it say with a 405.
async fn no_stream() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    response
}

/// The audit row's target: the tool a `tools/call` names, else the method.
fn tool_of(body: &[u8]) -> String {
    let message: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let method = message.get("method").and_then(Value::as_str);
    if let Some(name) = message
        .pointer("/params/name")
        .and_then(Value::as_str)
        .filter(|_| method == Some("tools/call"))
    {
        return name.to_owned();
    }
    method.unwrap_or_default().to_owned()
}

fn rpc(id: &Value, result: schema::McpResult) -> Result<Reply, ApiError> {
    ok(schema::McpAnswer {
        jsonrpc: "2.0".to_owned(),
        id: id.clone(),
        result: Some(result),
        error: None,
    })
}

/// JSON-RPC 2.0 reserved error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;

fn rpc_error(id: &Value, code: i64, message: &str) -> Result<Reply, ApiError> {
    ok(schema::McpAnswer {
        jsonrpc: "2.0".to_owned(),
        id: id.clone(),
        result: None,
        error: Some(schema::McpAnswerError {
            code,
            message: message.to_owned(),
        }),
    })
}

/// A tool's answer the model reads: `text` blocks, `isError` when the verb refused or failed.
fn tool_result(texts: &[String], is_error: bool) -> schema::McpResult {
    schema::McpResult::Called(schema::McpToolResult {
        content: texts
            .iter()
            .map(|t| schema::McpText {
                kind: schema::McpTextKind::Text,
                text: t.clone(),
            })
            .collect(),
        is_error,
    })
}

/// The session a token proves, with its workspace; none for any other caller.
fn token_session(call: &Call) -> Option<(String, String)> {
    match &call.principal {
        Some(Principal::Child { session, workspace }) => Some((session.clone(), workspace.clone())),
        _ => None,
    }
}

/// Whether `session` runs on a node (its node-only tools are its own). Asked once per request, of the session host.
fn on_node(call: &Call, session: Option<&str>) -> bool {
    session.is_some_and(|session| call.deps.rpc.node_of(session).is_some())
}

/// A session's overlord verbs as MCP tools (Streamable HTTP, JSON answers, stateless): one JSON-RPC message per request, initialize, ping, tools/list (the tools of the caller's role, and of a session that runs on a node the ones only it holds) and tools/call (the verb run as the session, its stdout the tool's text). Another caller has no tools.
#[utoipa::path(
    post,
    path = "/mcp",
    tag = "actions",
    responses(
        (status = 200, description = "The JSON-RPC answer", body = schema::McpAnswer),
        (status = 202, description = "A notification: nothing to answer"),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 413, description = "The body is larger than 8 MiB", body = schema::Error)
    )
)]
async fn answer(call: Call, RawBody(body): RawBody) -> Result<Reply, ApiError> {
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return Ok(rpc_error(
            &Value::Null,
            PARSE_ERROR,
            "parse error: the body is no JSON",
        )?
        .unaudited(true));
    };
    let Some(object) = message.as_object() else {
        return Ok(rpc_error(
            &Value::Null,
            INVALID_REQUEST,
            "one JSON-RPC message per request: a batch is not served",
        )?
        .unaudited(true));
    };
    let Some(id) = object.get("id").cloned() else {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::ACCEPTED;
        return Ok(Reply::raw(response).unaudited(true));
    };
    let method = object
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    let session = token_session(&call);
    let role = match &session {
        Some((name, workspace)) => {
            let found = caller::profile_in(&call.deps.db(), workspace, name)?;
            Some(Role::of(found))
        }
        None => None,
    };
    // The custom role it runs (`crate::roles`) narrows its role's tools, and gives it the vault's when it uses it.
    let custom = match &session {
        Some((name, workspace)) => crate::roles::session_role(&call.deps.db(), workspace, name)?,
        None => None,
    };
    let catalogue = tools(&call.deps.env)?;
    match method {
        "initialize" => Ok(rpc(&id, initialized(&params, role))?.unaudited(true)),
        "ping" => Ok(rpc(&id, schema::McpResult::Empty(schema::McpEmpty {}))?.unaudited(true)),
        "tools/list" => {
            let listed = listed_tools(&call, session.as_ref(), role, custom.as_ref(), catalogue)?;
            Ok(rpc(
                &id,
                schema::McpResult::Tools(schema::McpToolList { tools: listed }),
            )?
            .unaudited(true))
        }
        "tools/call" => {
            let answer =
                tracked_call_tool(&call, &params, session, role, custom.as_ref(), catalogue)
                    .await?;
            Ok(rpc(&id, tool_result(&answer.said, answer.failed))?
                .refused(answer.failed)
                .detail(answer.detail))
        }
        _ => {
            Ok(rpc_error(&id, METHOD_NOT_FOUND, &format!("no method `{method}`"))?.unaudited(true))
        }
    }
}

/// `initialize`'s result: the revision asked when this server answers in it, else its first; the role's instructions.
fn initialized(params: &Value, role: Option<Role>) -> schema::McpResult {
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = PROTOCOLS
        .into_iter()
        .find(|p| *p == asked)
        .unwrap_or(PROTOCOLS[0]);
    let instructions = role.map_or(
        "overlord's tools are a workspace session's: this caller is none, so it has none.",
        Role::instructions,
    );
    schema::McpResult::Initialized(schema::McpInitialized {
        protocol_version: version.to_owned(),
        capabilities: schema::McpCapabilities {
            tools: schema::McpEmpty {},
        },
        server_info: schema::McpServerInfo {
            name: "overlord".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        instructions: instructions.to_owned(),
    })
}

/// `tools/list`'s tools: the role's, and the node-only ones when the session runs on a node; none without a role.
fn listed_tools(
    call: &Call,
    session: Option<&(String, String)>,
    role: Option<Role>,
    custom: Option<&crate::roles::CustomRole>,
    catalogue: &[Tool],
) -> Result<Vec<ListedTool>, ApiError> {
    let vigie = crate::vigie::config::enabled(&call.deps.env)?;
    Ok(role.map_or_else(Vec::new, |role| {
        let session = session.map(|(name, _)| name.as_str());
        for_session(catalogue, role, custom, vigie, on_node(call, session))
            .map(Tool::listed)
            .collect()
    }))
}

/// [`call_tool`], reported to MCP Analytics while it is on: the tool, the session, and the failure text when it failed.
async fn tracked_call_tool(
    call: &Call,
    params: &Value,
    session: Option<(String, String)>,
    role: Option<Role>,
    custom: Option<&crate::roles::CustomRole>,
    catalogue: &[Tool],
) -> Result<ToolAnswer, ApiError> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tracked = call.deps.mcp_analytics.as_deref().map(|analytics| {
        mcp_analytics::start_call(analytics, name, session.as_ref().map(|(s, _)| s.as_str()))
    });
    let answered = call_tool(call, params, session, role, custom, catalogue).await;
    if let Some(tracked) = tracked {
        let failure = match &answered {
            Ok(answer) => answer.failed.then(|| answer.said.join("\n")),
            Err(e) => Some(e.message().to_owned()),
        };
        mcp_analytics::finish_call(tracked, failure);
    }
    answered
}

/// A `tools/call`'s answer: the text blocks the model reads, whether the verb refused or failed, the audit row's detail.
struct ToolAnswer {
    said: Vec<String>,
    failed: bool,
    detail: String,
}

/// The tool a `tools/call` names and the verb it builds from its arguments, for `session` of `role`; else why the
/// call is refused, in the words the model reads. `on_node` is asked only of a node-only tool.
fn pick_tool<'c>(
    params: &Value,
    session: &str,
    role: Role,
    custom: Option<&crate::roles::CustomRole>,
    catalogue: &'c [Tool],
    vigie: bool,
    on_node: impl FnOnce() -> bool,
) -> Result<(&'c Tool, Built), String> {
    let name = params["name"].as_str().unwrap_or_default();
    let Some(tool) = catalogue
        .iter()
        .find(|t| t.name == name && (vigie || !crate::vigie::verbs::is_vigie_leaf(t.path)))
    else {
        return Err(format!("no tool `{name}`"));
    };
    if tool.node_only && !on_node() {
        return Err(format!(
            "`{name}` is a session's that runs on a node, and {session} runs on the central: a machine change is asked \
             where the machine is, by the session placed on it"
        ));
    }
    if !crate::cli::tools::holds(tool, role, custom) {
        let role_name = custom.map_or(role.name(), |c| c.name.as_str());
        return Err(format!(
            "`{name}` is not a {role_name}'s tool (you are {session})"
        ));
    }
    let empty = Map::new();
    let args = match &params["arguments"] {
        Value::Object(args) => args,
        Value::Null => &empty,
        _ => return Err(format!("`{name}`'s arguments are an object")),
    };
    let built = tool.build(args, session)?;
    Ok((tool, built))
}

async fn call_tool(
    call: &Call,
    params: &Value,
    session: Option<(String, String)>,
    role: Option<Role>,
    custom: Option<&crate::roles::CustomRole>,
    catalogue: &[Tool],
) -> Result<ToolAnswer, ApiError> {
    let refuse = |why: String| {
        Ok(ToolAnswer {
            said: vec![why.clone()],
            failed: true,
            detail: why,
        })
    };
    let (Some((session, workspace)), Some(role)) = (session, role) else {
        return refuse("overlord's tools are a workspace session's, by its token".to_owned());
    };
    let vigie = crate::vigie::config::enabled(&call.deps.env)?;
    let (tool, built) = match pick_tool(params, &session, role, custom, catalogue, vigie, || {
        on_node(call, Some(&session))
    }) {
        Ok(picked) => picked,
        Err(why) => return refuse(why),
    };
    let invocation = Invocation {
        principal: Some(caller::Principal::Session {
            name: session,
            workspace,
        }),
        inputs: Inputs {
            remote: true,
            stdin: built.stdin,
            ..Inputs::default()
        },
        hand: crate::approvals::Hand::Token,
        ..Invocation::default()
    };
    let verbs = Arc::clone(&call.deps.verbs);
    let words = built.argv;
    let ran = tokio::task::spawn_blocking(move || verbs.run_for(&words, invocation))
        .await
        .map_err(overlord_core::Error::internal)??;
    let failed = ran.code != 0;
    let speak = |text: &str| {
        if failed {
            tool.in_tool_terms(catalogue, text)
        } else {
            text.to_owned()
        }
    };
    let mut said = vec![speak(&ran.stdout)];
    if !ran.stderr.is_empty() {
        said.push(speak(&ran.stderr));
    }
    Ok(ToolAnswer {
        said,
        failed,
        detail: format!("exit {}", ran.code),
    })
}
