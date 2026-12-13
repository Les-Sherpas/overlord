//! MCP logins, which are omp's: the HTTP servers of `<agent dir>/mcp.json` and where each stands as omp itself connects it
//! (`GET /mcp-auth/servers`, the one `overlord mcp-auth status` reads; Settings reads `GET /mcp-servers`), a login
//! started for one (`POST /mcp-auth/login`: omp's own `mcp_reauth`, which answers its authorization URL at once and goes
//! on in the background), and the redirect a browser on another machine could not bring back to omp's listener, pasted
//! back (`POST /mcp-auth/redirect`, relayed to that listener). omp stores the tokens in its credential store and renews
//! them when it connects; overlordd holds none. Once a login completes, every running session is told `/mcp reload` so
//! a server it mounted without a token connects with the new one.

use std::path::PathBuf;

use axum::http::StatusCode;
use overlord_core::version::agent_dir;
use overlord_core::{Env, Error};
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::{audited, read};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::mcp_auth::{
    HttpServer, RelayRefusal, http_servers, mcp_config_file, reload_limit, reload_sessions,
};

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(mcp_servers)))
        .routes(audited("mcp-auth.login", Target::Body(server_of)).on(routes!(mcp_login)))
        .routes(
            audited("mcp-auth.redirect", Target::Body(server_of)).on(routes!(mcp_login_redirect)),
        )
}

/// The HTTP MCP servers of the agent dir's mcp.json and where each stands, as omp connects it: no login to do (an entry sending an Authorization of its own), connected (omp renews an expiring token before it connects), needs a login (omp was refused with an authentication challenge: never logged in, expired, revoked), or an error asking it
#[utoipa::path(
    get,
    path = "/mcp-auth/servers",
    tag = "settings",
    responses(
        (status = 200, description = "Each HTTP server, in mcp.json's order", body = schema::McpLoginServers),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn mcp_servers(call: Call) -> Result<Reply, ApiError> {
    ok(schema::McpLoginServers {
        servers: call.deps.mcp_probes.servers(&call.deps.env).await,
    })
}

/// Start omp's login to a server of mcp.json (its typed `mcp_reauth`): the authorization URL to open in a browser, answered as soon as omp has it; the login goes on in the background and its state shows on the server's row of `GET /mcp-servers` (waiting, or failed with omp's words). The redirect comes back to omp's own listener, `http://localhost:<oauth.callbackPort>/callback` (omp's default port without one), on the machine overlordd runs on: a browser there reaches it, one elsewhere ends on a page that does not load, whose address goes to `POST /mcp-auth/redirect`. omp stores the tokens, and every running session is told `/mcp reload` once it has. A new login to the same server cancels the one waiting
#[utoipa::path(
    post,
    path = "/mcp-auth/login",
    tag = "settings",
    request_body(content = schema::McpLoginBody),
    responses(
        (status = 200, description = "The authorization URL to open", body = schema::McpLoginStarted),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "mcp.json has no HTTP server of that name", body = schema::Error),
        (status = 409, description = "The entry sends an Authorization of its own: a login would not be used", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "omp could not start the login: discovery, its own refusal", body = schema::Error)
    )
)]
async fn mcp_login(call: Call, Json(body): Json<schema::McpLoginBody>) -> Result<Reply, ApiError> {
    let env = &call.deps.env;
    let server = named(env, &body.server)?;
    if server.authorized {
        return Err(ApiError::http(
            StatusCode::CONFLICT,
            format!(
                "{} sends an Authorization header of its own: a login would not be used",
                server.name
            ),
        ));
    }
    let host = std::sync::Arc::clone(&call.deps.swarm.host);
    let (probes, name) = (
        std::sync::Arc::clone(&call.deps.mcp_probes),
        server.name.clone(),
    );
    let limit = call.deps.env.clone();
    let url = call
        .deps
        .mcp_logins
        .start(env, &server.name, move |connected| {
            tracing::info!("overlordd: omp logged in to {name}");
            probes.logged_in(&name, connected);
            tokio::spawn(async move {
                match reload_limit(&limit) {
                    Ok(limit) => {
                        reload_sessions(host, &format!("the {name} login"), limit).await;
                    }
                    Err(e) => tracing::info!("overlordd: mcp reload after {name}: {}", e.message()),
                }
            });
        })
        .await
        .map_err(|e| match e {
            Error::Refused { .. } => {
                ApiError::http(StatusCode::BAD_GATEWAY, e.message().to_owned())
            }
            other => ApiError::from(other),
        })?;
    ok(schema::McpLoginStarted {
        server: server.name,
        url,
    })
}

/// Finish a login omp waits for with the address a browser on another machine ended on (omp's redirect, `http://localhost:<port>/callback?code=…&state=…`, which that browser could not reach): its query goes to omp's own listener on this machine, at the redirect URI omp's authorization URL names, once its `state` is this login's. omp then exchanges the code and ends the login as when the browser reaches it; the end shows on the server's row
#[utoipa::path(
    post,
    path = "/mcp-auth/redirect",
    tag = "settings",
    request_body(content = schema::McpLoginRedirectBody),
    responses(
        (status = 200, description = "omp's listener took the address: the login now ends in the background", body = schema::McpLoginRelayed),
        (status = 400, description = "The body does not fit, or the address is not this login's redirect", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No login to that server is waiting, or its redirect does not come back to this machine", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 502, description = "omp's listener did not take the address", body = schema::Error)
    )
)]
async fn mcp_login_redirect(
    call: Call,
    Json(body): Json<schema::McpLoginRedirectBody>,
) -> Result<Reply, ApiError> {
    call.deps
        .mcp_logins
        .relay(&call.deps.env, &body.server, &body.address)
        .await
        .map_err(|refusal| {
            let status = match refusal {
                RelayRefusal::BadAddress(_) => StatusCode::BAD_REQUEST,
                RelayRefusal::NotWaiting(_) | RelayRefusal::NotLoopback(_) => StatusCode::CONFLICT,
                RelayRefusal::Listener(_) => StatusCode::BAD_GATEWAY,
            };
            ApiError::http(status, refusal.message().to_owned())
        })?;
    ok(schema::McpLoginRelayed {
        server: body.server,
    })
}

/// The audit row's target: the body's `server`.
fn server_of(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|body| body.get("server")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The HTTP server of `mcp.json` the body's `server` names.
fn named(env: &Env, name: &str) -> Result<HttpServer, ApiError> {
    http_servers(&agent_dir(env))
        .into_iter()
        .find(|server| server.name == name)
        .ok_or_else(|| {
            ApiError::http(
                StatusCode::NOT_FOUND,
                format!("mcp.json has no HTTP server named {name:?}"),
            )
        })
}

/// What the change stream's `mcp-auth` topic reads: `mcp.json`'s bytes and `McpProbes::generation`, which a completed
/// login and each kept answer of omp move (omp stores its tokens in its own database, a file this does not read).
pub(crate) fn login_files(env: &Env) -> [PathBuf; 1] {
    [mcp_config_file(&agent_dir(env))]
}
