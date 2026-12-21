//! The user's terminals in the web panel ([`crate::terminal`]): `POST /terminals` opens one where a ticket, a session or
//! the workspace's main session works; `GET /terminals/{id}/socket` is its WebSocket (binary frames are the shell's
//! bytes both ways, a text frame `{"type":"resize","cols":…,"rows":…}` sets its window); `DELETE /terminals/{id}` ends
//! it. All three are the user's web session's alone, each audited (refusals included); the socket's Origin must be one
//! the web app is served from, as a browser sends any site's WebSocket the session cookie.

use std::path::Path as FsPath;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use overlord_core::Error;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path};
use crate::api::gate::audited;
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::store::sessions::{main_session, read_session};
use crate::store::tickets::{self, open_of_session};
use crate::store::workspaces::{read_workspace, workspace_label};
use crate::terminal::{self, Inbound, OmpCommand, Outbound, Place, ProviderId};

const USER_ONLY: &str = "only the user's web session opens a terminal";

/// Where to open a terminal: the ticket's worktree, else the session's, else (neither named) the main session's home.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TerminalOpenBody {
    /// The workspace's key.
    pub project: String,
    /// A ticket's slug: its worktree, its session and branch.
    #[serde(default)]
    pub ticket: Option<String>,
    /// A session's name: its head ticket's worktree, else where it runs; the main session's is the workspace's home.
    #[serde(default)]
    pub session: Option<String>,
    /// The tab's window, in character cells.
    #[schema(minimum = 1, maximum = 1000)]
    pub cols: u16,
    #[schema(minimum = 1, maximum = 1000)]
    pub rows: u16,
    /// What the shell runs first, staying open after it; none: the shell alone.
    #[serde(default)]
    pub command: Option<TerminalCommand>,
}

/// A program a terminal runs first, from a closed list: overlordd builds its argv (`terminal::OmpCommand`).
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum TerminalCommand {
    /// `omp login [provider]`: omp's provider picker when no provider is named.
    Login {
        #[serde(default)]
        provider: Option<String>,
    },
    /// `omp`, interactive: where the user types `/logout`. A struct variant: serde refuses unknown keys only there.
    Omp {},
    /// `omp -r <session file>`: the place's session's conversation, resumed in omp's terminal UI.
    Resume {},
}

/// An open terminal: its id (the socket's and the close's), the tab's title, and the directory its shell started in.
#[derive(Debug, Serialize, ToSchema)]
pub struct TerminalOpened {
    pub id: String,
    pub title: String,
    pub cwd: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TerminalClosed {
    pub closed: String,
}

/// What a terminal is opened from, as the audit row and a refusal name it.
fn opened_from(body: &TerminalOpenBody) -> String {
    match (&body.ticket, &body.session) {
        (Some(ticket), _) => format!("ticket {ticket}"),
        (None, Some(session)) => format!("session {session}"),
        (None, None) => format!("main {}", body.project),
    }
}

/// The audit target of an open: what it was opened from, and what it runs first.
fn open_target(body: &[u8]) -> String {
    serde_json::from_slice::<TerminalOpenBody>(body).map_or_else(
        |_| String::new(),
        |b| match &b.command {
            None => opened_from(&b),
            Some(TerminalCommand::Login { provider }) => format!(
                "{}: omp login{}",
                opened_from(&b),
                provider
                    .as_deref()
                    .map_or_else(String::new, |p| format!(" {p}"))
            ),
            Some(TerminalCommand::Omp {}) => format!("{}: omp", opened_from(&b)),
            Some(TerminalCommand::Resume {}) => format!("{}: omp resume", opened_from(&b)),
        },
    )
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("terminal.open", Target::Body(open_target)).on(routes!(terminal_open)))
        .routes(audited("terminal.attach", Target::Param("id")).on(routes!(terminal_socket)))
        .routes(audited("terminal.close", Target::Param("id")).on(routes!(terminal_close)))
}

/// The session's working directory as its host last recorded it.
async fn session_cwd(call: &Call, session: &str) -> Result<Option<String>, ApiError> {
    Ok(call
        .deps
        .rpc
        .status(session)
        .await?
        .status
        .and_then(|s| s.cwd))
}

/// Where `body` asks for a terminal, refused when that place has no directory.
async fn place_of(call: &Call, body: &TerminalOpenBody) -> Result<Place, ApiError> {
    let project = &body.project;
    let (workspace, main) = {
        let db = call.deps.db();
        (read_workspace(&db, project)?, main_session(&db, project)?)
    };
    let label = workspace_label(project, workspace.name.as_deref());
    let place = |cwd: Option<String>, title: String, session: Option<String>, ticket, branch| {
        cwd.map(|cwd| Place {
            cwd,
            title,
            workspace: project.clone(),
            session,
            ticket,
            branch,
        })
    };
    let found = if let Some(slug) = &body.ticket {
        let ticket = tickets::get(&call.deps.db(), project, slug)?;
        let cwd = match (&ticket.worktree, &ticket.session) {
            (Some(worktree), _) => Some(worktree.clone()),
            (None, Some(session)) => session_cwd(call, session).await?,
            (None, None) => None,
        };
        place(
            cwd,
            slug.clone(),
            ticket.session,
            Some(slug.clone()),
            ticket.branch,
        )
    } else if let Some(name) = body.session.as_ref().filter(|s| **s != main.name) {
        if read_session(&call.deps.db(), project, name)?.is_none() {
            return Err(Error::NotFound(format!("no session {name} in {label}")).into());
        }
        let head = open_of_session(&call.deps.db(), project, name)?
            .into_iter()
            .next();
        let cwd = match head.as_ref().and_then(|t| t.worktree.clone()) {
            Some(worktree) => Some(worktree),
            None => session_cwd(call, name).await?,
        };
        let (ticket, branch) = head.map_or((None, None), |t| (Some(t.slug), t.branch));
        place(cwd, name.clone(), Some(name.clone()), ticket, branch)
    } else {
        place(workspace.cwd, label.clone(), Some(main.name), None, None)
    };
    let Some(place) = found else {
        return Err(Error::refused(format!(
            "{} has no worktree or working directory to open a terminal in",
            opened_from(body)
        ))
        .into());
    };
    if !FsPath::new(&place.cwd).is_dir() {
        return Err(Error::refused(format!(
            "{} is not a directory on this host: its worktree is gone",
            place.cwd
        ))
        .into());
    }
    Ok(place)
}

/// The omp command `command` asks for at `place`: a resume takes the session's recorded session file, refused when it has
/// none.
fn omp_command(
    call: &Call,
    project: &str,
    place: &Place,
    command: &TerminalCommand,
) -> Result<OmpCommand, ApiError> {
    Ok(match command {
        TerminalCommand::Login { provider } => OmpCommand::Login {
            provider: provider.as_deref().map(ProviderId::parse).transpose()?,
        },
        TerminalCommand::Omp {} => OmpCommand::Interactive,
        TerminalCommand::Resume {} => {
            let Some(name) = &place.session else {
                return Err(
                    Error::refused(format!("{} has no session to resume", place.title)).into(),
                );
            };
            let session_file = read_session(&call.deps.db(), project, name)?
                .and_then(|s| s.session_file)
                .ok_or_else(|| {
                    Error::refused(format!(
                        "session {name} has no conversation recorded to resume"
                    ))
                })?;
            OmpCommand::Resume { session_file }
        }
    })
}

#[utoipa::path(
    post,
    path = "/terminals",
    tag = "terminals",
    request_body(content = TerminalOpenBody),
    responses(
        (status = 200, description = "The user's login shell started in the place's directory, running the `command` first when one is given; attach to it at /terminals/{id}/socket within two minutes", body = TerminalOpened),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace, ticket or session", body = schema::Error),
        (status = 409, description = "Not the user's web session, no directory to open in, too many terminals open, or the shell did not start", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn terminal_open(call: Call, Json(body): Json<TerminalOpenBody>) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    terminal::check_window(body.cols, body.rows)
        .map_err(|e| ApiError::Invalid(e.message().to_owned()))?;
    let place = place_of(&call, &body).await?;
    let command = body
        .command
        .as_ref()
        .map(|command| omp_command(&call, &body.project, &place, command))
        .transpose()?;
    let title = command
        .as_ref()
        .map_or_else(|| place.title.clone(), |c| c.title(&place));
    let spec = terminal::shell_spec(&call.deps.env, &place, body.cols, body.rows);
    let spec = if let Some(command) = command {
        let env = call.deps.env.clone();
        tokio::task::spawn_blocking(move || spec.with_omp(&env, command))
            .await
            .map_err(Error::internal)??
    } else {
        spec
    };
    let opened = call.deps.terminals.open(&title, &spec)?;
    let detail = format!("{} in {}", opened.id, opened.cwd);
    Ok(ok(TerminalOpened {
        id: opened.id.clone(),
        title: opened.title.clone(),
        cwd: opened.cwd.clone(),
    })?
    .detail(detail))
}

/// The WebSocket's side of [`terminal::Socket`].
struct WsSocket(WebSocket);

impl terminal::Socket for WsSocket {
    async fn recv(&mut self) -> Option<Inbound> {
        loop {
            match self.0.recv().await? {
                Ok(Message::Binary(bytes)) => return Some(Inbound::Input(bytes)),
                Ok(Message::Text(text)) => {
                    if let Some(inbound) = terminal::inbound_text(&text) {
                        return Some(inbound);
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(Message::Ping(_) | Message::Pong(_)) => {}
            }
        }
    }

    async fn send(&mut self, out: Outbound) -> bool {
        let message = match out {
            Outbound::Output(bytes) => Message::Binary(bytes),
            Outbound::Close { code, reason } => Message::Close(Some(CloseFrame {
                code,
                reason: reason.into(),
            })),
        };
        self.0.send(message).await.is_ok()
    }
}

#[utoipa::path(
    get,
    path = "/terminals/{id}/socket",
    tag = "terminals",
    params(("id" = String, Path)),
    responses(
        (status = 101, description = "The terminal's WebSocket: the last output first, then live; binary frames carry the shell's bytes both ways, a text frame {\"type\":\"resize\",\"cols\":n,\"rows\":n} sets its window. Closed with 4000 once the shell ended, 4001 when another tab took it, 4002 when this one fell behind (attach again)"),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "An Origin the web app is not served from", body = schema::Error),
        (status = 404, description = "No such terminal open: it ended", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error),
        (status = 426, description = "Not a WebSocket upgrade", body = schema::Error)
    )
)]
async fn terminal_socket(
    call: Call,
    Path(id): Path<String>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let listed = call
        .header("origin")
        .is_some_and(|origin| call.deps.origins().iter().any(|o| o == origin));
    if !listed {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            "a terminal's socket opens only from the web app's own origin",
        ));
    }
    let Some(terminal) = call.deps.terminals.get(&id) else {
        return Err(Error::NotFound(format!("no terminal {id} is open: it ended")).into());
    };
    let upgrade =
        upgrade.map_err(|e| ApiError::http(StatusCode::UPGRADE_REQUIRED, e.body_text()))?;
    let response = upgrade.on_upgrade(move |socket| async move {
        terminal::serve(&terminal, WsSocket(socket)).await;
    });
    Ok(Reply::raw(response))
}

#[utoipa::path(
    delete,
    path = "/terminals/{id}",
    tag = "terminals",
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "The shell was hung up; it is killed if it has not exited within two seconds", body = TerminalClosed),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such terminal open: it ended", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn terminal_close(call: Call, Path(id): Path<String>) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    if !call.deps.terminals.close(&id) {
        return Err(Error::NotFound(format!("no terminal {id} is open: it ended")).into());
    }
    ok(TerminalClosed { closed: id })
}
