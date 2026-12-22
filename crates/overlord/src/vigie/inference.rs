//! Paired Vigie can call Overlord's OMP without mounting its agent directory or credentials. This listener is Unix
//! only, in an owner-only directory mounted read-only into Vigie. It exposes inference, not the general gateway.

use std::io::ErrorKind;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, FromRequest, Request as HttpRequest, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use overlord_core::{Env, Error, RealExec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::UnixListener;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::daemon::LOOP_GRACE;
use crate::model::gateway;

const SOCKET_ENV: &str = "OVERLORD_VIGIE_OMP_SOCKET";
const MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOKENS: u64 = 32_000;
const TIMEOUT: Duration = Duration::from_secs(300);
const CALENDAR_TOOLS: [&str; 2] = ["get_events", "manage_event"];

pub(crate) struct Server {
    path: PathBuf,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl Server {
    pub(crate) fn start(env: &Env) -> Result<Option<Self>, Error> {
        let Some(path) = env
            .get(SOCKET_ENV)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
        else {
            return Ok(None);
        };
        let parent = path
            .parent()
            .filter(|_| path.is_absolute())
            .ok_or_else(|| {
                Error::refused(format!(
                    "{SOCKET_ENV} must name an absolute Unix socket path"
                ))
            })?;
        let dir = std::fs::symlink_metadata(parent).map_err(|e| Error::io(parent, &e))?;
        if !dir.is_dir()
            || dir.uid() != rustix::process::geteuid().as_raw()
            || dir.mode() & 0o077 != 0
        {
            return Err(Error::refused(format!(
                "{SOCKET_ENV} must be in a private directory owned by overlordd"
            )));
        }
        // The daemon already holds the session store lease. Remove its old socket after an unclean exit, not a file.
        match std::fs::symlink_metadata(&path) {
            Ok(entry) if entry.file_type().is_socket() && entry.uid() == dir.uid() => {
                std::fs::remove_file(&path).map_err(|e| Error::io(&path, &e))?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&path, &e)),
            Ok(_) => {
                return Err(Error::refused(format!(
                    "{SOCKET_ENV} already names something other than overlordd's socket"
                )));
            }
        }
        let listener = UnixListener::bind(&path).map_err(|e| Error::io(&path, &e))?;
        let stop = CancellationToken::new();
        let app = router(env.clone(), stop.clone());
        let shutdown = stop.clone();
        let task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown.cancelled_owned())
                .await
            {
                tracing::warn!(error = %e, "Vigie inference listener stopped");
            }
        });
        Ok(Some(Self { path, stop, task }))
    }

    pub(crate) async fn shutdown(mut self) {
        self.stop.cancel();
        match timeout(LOOP_GRACE, &mut self.task).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "Vigie inference listener failed"),
            Err(_) => tracing::warn!("Vigie inference listener did not stop within the grace"),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
        if let Err(e) = std::fs::remove_file(&self.path)
            && e.kind() != ErrorKind::NotFound
        {
            tracing::warn!(error = %e, "Vigie inference socket not removed");
        }
    }
}

pub(crate) fn router(env: Env, stop: CancellationToken) -> Router {
    Router::new()
        .route(gateway::Route::Responses.path(), post(infer))
        .layer(DefaultBodyLimit::max(MAX_INPUT_BYTES))
        .with_state(Inference { env, stop })
}

#[derive(Clone)]
struct Inference {
    env: Env,
    stop: CancellationToken,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    model: String,
    input: Value,
    max_output_tokens: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tools: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<String>,
}

fn text_input(content: &Value) -> bool {
    content.is_string()
        || content.as_array().is_some_and(|parts| {
            parts.iter().all(|part| {
                matches!(
                    part.get("type").and_then(Value::as_str),
                    Some("input_text" | "output_text")
                ) && part.get("text").is_some_and(Value::is_string)
            })
        })
}

fn calendar_tool(item: &Value) -> bool {
    item.get("name")
        .and_then(Value::as_str)
        .is_some_and(|name| CALENDAR_TOOLS.contains(&name))
}

fn allowed_item(item: &Value) -> bool {
    match item.get("type").and_then(Value::as_str) {
        None | Some("message") => {
            matches!(
                item.get("role").and_then(Value::as_str),
                Some("user" | "assistant")
            ) && item.get("content").is_some_and(text_input)
        }
        Some("function_call") => calendar_tool(item),
        Some("function_call_output") => item.get("output").is_some_and(Value::is_string),
        Some("reasoning") => true,
        _ => false,
    }
}

impl Request {
    fn validate(&self) -> Result<(), &'static str> {
        if !self
            .model
            .split_once('/')
            .is_some_and(|(provider, id)| !provider.is_empty() && !id.is_empty())
            || self
                .model
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("choose an exact provider/model selector");
        }
        if !(1..=MAX_TOKENS).contains(&self.max_output_tokens) {
            return Err("max_output_tokens must be between 1 and 32000");
        }
        if self
            .tool_choice
            .as_deref()
            .is_some_and(|choice| choice != "auto")
            || self.tools.len() > CALENDAR_TOOLS.len()
            || !self.tools.iter().all(|tool| {
                tool.get("type").and_then(Value::as_str) == Some("function") && calendar_tool(tool)
            })
        {
            return Err("only automatic Vigie calendar tools are allowed");
        }
        if !self.input.is_string()
            && !self
                .input
                .as_array()
                .is_some_and(|items| items.iter().all(allowed_item))
        {
            return Err("only Vigie text and calendar history are allowed");
        }
        Ok(())
    }
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": {"message": message.into()}}))).into_response()
}

async fn infer(State(state): State<Inference>, request: HttpRequest) -> Response {
    // Cancel both the body read and any gateway child started afterward.
    tokio::select! {
        biased;
        () = state.stop.cancelled() => error(StatusCode::SERVICE_UNAVAILABLE, "Overlord is stopping"),
        response = infer_request(&state.env, request) => response,
    }
}

async fn infer_request(env: &Env, request: HttpRequest) -> Response {
    let request = Json::<Request>::from_request(request, &()).await;
    if let Err(e) = super::config::require_enabled(env) {
        return error(StatusCode::SERVICE_UNAVAILABLE, e.message());
    }
    let Json(request) = match request {
        Ok(request) => request,
        Err(e) => return error(e.status(), "invalid Vigie Responses request"),
    };
    if let Err(why) = request.validate() {
        return error(StatusCode::BAD_REQUEST, why);
    }
    let exec = RealExec::new(env.clone());
    let reply = match gateway::infer(
        &exec,
        env,
        gateway::Route::Responses,
        &request,
        TIMEOUT,
        MAX_OUTPUT_BYTES,
    )
    .await
    {
        Ok(reply) => reply,
        Err(why) => return error(StatusCode::BAD_GATEWAY, why),
    };
    if reply.status != 200 {
        let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::BAD_GATEWAY);
        return error(status, reply.diagnostic());
    }
    if let Err(why) = reply.check_model(&request.model) {
        return error(StatusCode::BAD_GATEWAY, why);
    }
    Json(reply.body).into_response()
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;

    use super::{Env, LOOP_GRACE, SOCKET_ENV, Server, timeout};

    #[tokio::test]
    async fn shutdown_cancels_incomplete_body() -> Result<(), Box<dyn std::error::Error>> {
        const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";
        const STOPPING: &[u8] = b"HTTP/1.1 503 ";

        // Keep the socket path short even when the session's TMPDIR is long.
        let dir = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let path = dir.path().join("vigie.sock");
        let env = Env::empty().with(SOCKET_ENV, path.to_string_lossy());
        let server = Server::start(&env)?.ok_or("Vigie inference socket was not configured")?;

        timeout(LOOP_GRACE, async {
            let mut client = UnixStream::connect(&path).await?;
            client
                .write_all(
                    b"POST /v1/responses HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
                      Content-Length: 16\r\nExpect: 100-continue\r\n\r\n",
                )
                .await?;
            // Hyper acknowledges only when the server starts reading the body.
            let mut ack = [0; CONTINUE.len()];
            client.read_exact(&mut ack).await?;
            assert_eq!(ack, CONTINUE);
            client.write_all(b"{").await?;

            // Leave the client open without sending the rest of the body.
            server.shutdown().await;
            let mut status = [0; STOPPING.len()];
            client.read_exact(&mut status).await?;
            assert_eq!(status, STOPPING);
            Ok::<_, std::io::Error>(())
        })
        .await
        .map_err(|_| "shutdown waited for the rest of the request body")??;
        Ok(())
    }
}
