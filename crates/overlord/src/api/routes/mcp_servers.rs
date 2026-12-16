//! The MCP servers of `<agent dir>/mcp.json` as Settings manages them: the list with each server's state (`GET
//! /mcp-servers`), an add (`POST /mcp-servers`), a removal and an enable or disable (`POST /mcp-servers/remove`,
//! `/mcp-servers/enabled`). The writes are `crate::mcp_servers`; sessions started afterwards mount the new set, a running
//! session keeps what it mounted. Logins are omp's (`/mcp-auth/*`).

use overlord_core::Error;
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::{audited, read};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::mcp_auth::{LoginState, LoginView, Standing};
use crate::mcp_servers::{McpEntry, NewServer, Transport, add, entries, remove, set_enabled};
use overlord_core::version::agent_dir;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(mcp_servers_read)))
        .routes(audited("mcp-server.add", Target::Body(name_of)).on(routes!(mcp_server_add)))
        .routes(audited("mcp-server.remove", Target::Body(name_of)).on(routes!(mcp_server_remove)))
        .routes(audited("mcp-server.enable", Target::Body(name_of)).on(routes!(mcp_server_enabled)))
}

/// The audit row's target: the body's `name`.
fn name_of(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|body| body.get("name")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The server as the page shows it, with where it stands: `standing` is omp's last answer on it, for an HTTP server, and
/// `login` the login omp runs for it (a failed one is left out once the server is mounted: a later login took).
fn view(
    entry: &McpEntry,
    standing: Option<&Standing>,
    login: Option<LoginView>,
) -> schema::McpServer {
    let probed = standing.map(|s| &s.server);
    let (state, error) = if entry.managed {
        (schema::McpServerState::Mounted, None)
    } else if !entry.enabled {
        (schema::McpServerState::Disabled, None)
    } else if let Some(probed) = probed {
        match probed.state {
            LoginState::NeedsLogin => (schema::McpServerState::NeedsLogin, None),
            LoginState::Checking => (schema::McpServerState::Checking, None),
            LoginState::Error => (schema::McpServerState::Error, probed.error.clone()),
            LoginState::None | LoginState::Connected => (schema::McpServerState::Mounted, None),
        }
    } else if entry.transport == Transport::Stdio && entry.command.is_none() {
        (
            schema::McpServerState::Error,
            Some("the entry has neither a command nor a url".to_owned()),
        )
    } else {
        (schema::McpServerState::Mounted, None)
    };
    let login = match login {
        Some(LoginView::Failed { .. }) if matches!(state, schema::McpServerState::Mounted) => None,
        Some(LoginView::Waiting { url, paste, since }) => {
            Some(schema::McpServerLogin::Waiting { url, paste, since })
        }
        Some(LoginView::Failed { error, since }) => {
            Some(schema::McpServerLogin::Failed { error, since })
        }
        None => None,
    };
    schema::McpServer {
        name: entry.name.clone(),
        transport: match entry.transport {
            Transport::Stdio => schema::McpServerTransport::Stdio,
            Transport::Http => schema::McpServerTransport::Http,
            Transport::Sse => schema::McpServerTransport::Sse,
        },
        managed: entry.managed,
        enabled: entry.enabled,
        state,
        command: entry.command.clone(),
        args: entry.args.clone(),
        cwd: entry.cwd.clone(),
        url: entry.url.clone(),
        env_names: entry.env_names.clone(),
        header_names: entry.header_names.clone(),
        loginable: entry.transport == Transport::Http && !entry.managed && !entry.authorized,
        error,
        checking: standing.is_some_and(|s| s.checking),
        tools: standing.and_then(|s| s.tools),
        checked_at: standing.and_then(|s| s.checked_at),
        login,
    }
}

/// Every server of the agent dir's mcp.json, overlord's own included, with its state, answered at once from the file and from what omp last said of each HTTP server: disabled, needs a login, could not be asked, checking (omp has not answered yet) or mounted. A server whose answer is missing or old is asked of omp in the background, each alone and bounded, and the `mcp-auth` change topic moves when one answers
#[utoipa::path(
    get,
    path = "/mcp-servers",
    tag = "settings",
    responses(
        (status = 200, description = "Each server, in mcp.json's order", body = schema::McpServers),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "mcp.json is not JSON", body = schema::Error)
    )
)]
async fn mcp_servers_read(call: Call) -> Result<Reply, ApiError> {
    let env = call.deps.env.clone();
    let probes = std::sync::Arc::clone(&call.deps.mcp_probes);
    let logins = std::sync::Arc::clone(&call.deps.mcp_logins);
    let servers = tokio::task::spawn_blocking(move || -> Result<Vec<schema::McpServer>, Error> {
        let listed = entries(&agent_dir(&env))?;
        let standings = probes.standing(&env);
        Ok(listed
            .into_iter()
            .map(|entry| {
                view(
                    &entry,
                    standings.iter().find(|s| s.server.name == entry.name),
                    logins.view(&entry.name),
                )
            })
            .collect())
    })
    .await
    .map_err(Error::internal)??;
    ok(schema::McpServers { servers })
}

/// Add a server to mcp.json: a stdio one (command, args, cwd, env) or an HTTP one (url, headers, a bearer token sent as its Authorization). Sessions started afterwards mount it
#[utoipa::path(
    post,
    path = "/mcp-servers",
    tag = "settings",
    request_body(content = schema::McpServerAdd),
    responses(
        (status = 200, description = "The server is added", body = schema::McpServerName),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or refused: a bad name or field, a name mcp.json already lists", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn mcp_server_add(
    call: Call,
    Json(body): Json<schema::McpServerAdd>,
) -> Result<Reply, ApiError> {
    call.user_only(
        "only the user's signed-in panel adds an MCP server: Settings → Integrations → MCP servers",
    )?;
    let server = match body.transport {
        schema::McpServerAddTransport::Stdio => NewServer::Stdio {
            command: body.command.unwrap_or_default(),
            args: body.args,
            cwd: body.cwd,
            env: body.env.into_iter().collect(),
        },
        schema::McpServerAddTransport::Http => NewServer::Http {
            url: body.url.unwrap_or_default(),
            headers: body.headers.into_iter().collect(),
            token: body.token,
        },
    };
    let env = call.deps.env.clone();
    let name = body.name;
    let added = name.clone();
    tokio::task::spawn_blocking(move || add(&env, &added, &server))
        .await
        .map_err(Error::internal)??;
    ok(schema::McpServerName { name })
}

/// Remove a server from mcp.json, and its stored MCP OAuth login. Overlord's own server is refused. Running sessions keep what they mounted
#[utoipa::path(
    post,
    path = "/mcp-servers/remove",
    tag = "settings",
    request_body(content = schema::McpServerName),
    responses(
        (status = 200, description = "The server is removed", body = schema::McpServerName),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "mcp.json has no server of that name", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or refused: overlord's own server", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn mcp_server_remove(
    call: Call,
    Json(body): Json<schema::McpServerName>,
) -> Result<Reply, ApiError> {
    call.user_only(
        "only the user's signed-in panel removes an MCP server: Settings → Integrations → MCP servers",
    )?;
    let env = call.deps.env.clone();
    let name = body.name;
    let gone = name.clone();
    tokio::task::spawn_blocking(move || remove(&env, &gone))
        .await
        .map_err(Error::internal)??;
    ok(schema::McpServerName { name })
}

/// Enable or disable a server of mcp.json: a disabled one stays listed with enabled: false and no session mounts it. Overlord's own server is refused
#[utoipa::path(
    post,
    path = "/mcp-servers/enabled",
    tag = "settings",
    request_body(content = schema::McpServerEnabled),
    responses(
        (status = 200, description = "The server is enabled or disabled", body = schema::McpServerName),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "mcp.json has no server of that name", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or refused: overlord's own server", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn mcp_server_enabled(
    call: Call,
    Json(body): Json<schema::McpServerEnabled>,
) -> Result<Reply, ApiError> {
    call.user_only(
        "only the user's signed-in panel turns an MCP server on or off: Settings → Integrations → MCP servers",
    )?;
    let env = call.deps.env.clone();
    let name = body.name;
    let target = name.clone();
    tokio::task::spawn_blocking(move || set_enabled(&env, &target, body.enabled))
        .await
        .map_err(Error::internal)??;
    ok(schema::McpServerName { name })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::view;
    use crate::api::schema;
    use crate::mcp_auth::{LoginState, LoginView, ServerState, Standing};
    use crate::mcp_servers::{McpEntry, Transport};

    fn to_json(server: schema::McpServer) -> serde_json::Value {
        serde_json::to_value(server).unwrap()
    }

    fn http(name: &str) -> McpEntry {
        McpEntry {
            name: name.to_owned(),
            transport: Transport::Http,
            managed: false,
            enabled: true,
            command: None,
            args: Vec::new(),
            cwd: None,
            url: Some("https://mcp.slack.com/mcp".to_owned()),
            env_names: Vec::new(),
            header_names: Vec::new(),
            authorized: false,
        }
    }

    fn probed(state: LoginState, error: Option<&str>) -> Standing {
        Standing {
            server: ServerState {
                name: "slack".to_owned(),
                url: "https://mcp.slack.com/mcp".to_owned(),
                state,
                error: error.map(str::to_owned),
            },
            checking: state == LoginState::Checking,
            tools: (state == LoginState::Connected).then_some(33),
            checked_at: (state != LoginState::Checking).then_some(1_000),
        }
    }

    #[test]
    fn the_page_says_login_needed_only_where_omp_was_refused_and_connected_only_where_omp_connected()
     {
        let needs = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::NeedsLogin, None)),
            None,
        ));
        assert_eq!(
            (needs["state"].as_str(), needs["loginable"].as_bool()),
            (Some("needs-login"), Some(true))
        );
        let connected = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::Connected, None)),
            None,
        ));
        assert_eq!(connected["state"], "mounted");
        assert_eq!(connected["tools"], 33);
        let checking = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::Checking, None)),
            None,
        ));
        assert_eq!(
            (checking["state"].as_str(), checking["checking"].as_bool()),
            (Some("checking"), Some(true))
        );
        assert!(checking.get("tools").is_none());
        let broken = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::Error, Some("fetch failed"))),
            None,
        ));
        assert_eq!(
            (broken["state"].as_str(), broken["error"].as_str()),
            (Some("error"), Some("fetch failed"))
        );
        // Nothing of a token is on the page: omp holds it.
        for field in ["loggedIn", "expires", "refreshes"] {
            assert!(needs.get(field).is_none(), "{field}");
        }
        assert!(needs.get("login").is_none());
    }

    #[test]
    fn a_waiting_login_shows_on_its_row_and_a_failed_one_until_the_server_is_mounted() {
        let waiting = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::NeedsLogin, None)),
            Some(LoginView::Waiting {
                url: "https://slack.com/oauth".to_owned(),
                paste: true,
                since: 5,
            }),
        ));
        assert_eq!(
            waiting["login"],
            serde_json::json!({"state": "waiting", "url": "https://slack.com/oauth", "paste": true, "since": 5})
        );
        let failed = || LoginView::Failed {
            error: "OAuth flow timed out".to_owned(),
            since: 6,
        };
        let still_out = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::NeedsLogin, None)),
            Some(failed()),
        ));
        assert_eq!(
            still_out["login"],
            serde_json::json!({"state": "failed", "error": "OAuth flow timed out", "since": 6})
        );
        let since_logged_in = to_json(view(
            &http("slack"),
            Some(&probed(LoginState::Connected, None)),
            Some(failed()),
        ));
        assert!(since_logged_in.get("login").is_none(), "{since_logged_in}");
    }
}
