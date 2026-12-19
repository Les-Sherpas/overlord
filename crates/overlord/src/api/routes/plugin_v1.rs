//! `/api/plugin/v1`: the data a plugin screen may read and the one thing it may write, as DTOs of their own (README
//! section 4). Each operation names the permission it needs in `x-overlord-permission` and checks it for the plugin the host
//! names in `x-overlord-plugin` ([`crate::plugins::api::authorize`]) before it reads anything. The DTOs are a contract: a
//! breaking change to one is contract major 2, and CI fails it unless `contract/plugin/v2/` is added.
//!
//! The workspace is the `project` query, as everywhere in the API.

use axum::http::StatusCode;
use overlord_core::clock::DAY_SECONDS;
use overlord_core::state::iso;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Path, Query, RawBody};
use crate::api::gate::{BodyCap, audited, read};
use crate::api::http::{Call, Reply, Shared, Target, ok};
use crate::api::schema::{self, Project};
use crate::lavish::store::{self, ArtifactState};
use crate::lavish::waiting::{LavishSessions, state_file};
use crate::merge::ecluse::{
    EcluseBatch, EcluseCheck, EcluseEjectReason, EcluseEntry, EcluseEntryState, EcluseQueue,
    WorkspaceQueues, workspace_queues,
};
use crate::pins::{PinKind, PinView, Store as Pins, UntilKind};
use crate::plugins::api::{PluginV1Error, V1Failure, authorize};
use crate::plugins::bridge::PluginBridgeErrorCode;
use crate::plugins::permission::{Permission, PermissionKind, TranscriptScope};
use crate::plugins::transcript::TranscriptV1;
use crate::plugins::{files, github, settings, storage};
use crate::store::asks::pending_ask_json;
use crate::store::sessions::{ListOptions, ListScope, list_sessions, main_name, standing_sessions};
use crate::store::workspaces::{assert_workspace, read_workspace};
use crate::swarm::table::table_json;
use crate::vigie::client::Request;
use crate::vigie::forward;

type Answer = Result<Reply, V1Failure>;

/// Done pins stay readable this long after they were marked done.
const DONE_PINS_DAYS: f64 = 7.0;

/// The `x-overlord-permission` of an operation that needs no consent: it acts only on what the plugin is shown
/// (`workspace.read`) or keeps (`storage`, `settings`), so its handler calls [`authorize`] with no
/// [`PermissionKind`]. Every other operation names a `PermissionKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImplicitPermission {
    WorkspaceRead,
    Storage,
    Settings,
    /// `net.fetch`: a call through the egress proxy, held to the user's revocations and secret consents instead.
    NetFetch,
}

impl ImplicitPermission {
    pub const ALL: [ImplicitPermission; 4] = [
        ImplicitPermission::WorkspaceRead,
        ImplicitPermission::Storage,
        ImplicitPermission::Settings,
        ImplicitPermission::NetFetch,
    ];

    /// The permission as `x-overlord-permission` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            ImplicitPermission::WorkspaceRead => "workspace.read",
            ImplicitPermission::Storage => "storage",
            ImplicitPermission::Settings => "settings",
            ImplicitPermission::NetFetch => "net.fetch",
        }
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(workspace_get)))
        .routes(read().on(routes!(sessions_list)))
        .routes(read().on(routes!(tickets_list)))
        .routes(read().on(routes!(ticket_get)))
        .routes(read().on(routes!(pins_list)))
        .routes(audited("plugin.pins.done", Target::Param("id")).on(routes!(pin_done)))
        .routes(audited("plugin.pins.undone", Target::Param("id")).on(routes!(pin_undone)))
        .routes(read().on(routes!(asks_list)))
        .routes(read().on(routes!(todos_list)))
        .routes(read().on(routes!(artifacts_list)))
        .routes(read().on(routes!(storage_keys)))
        .routes(read().on(routes!(storage_get)))
        .routes(
            audited("plugin.storage.set", Target::Fixed("storage"))
                .cap(BodyCap::plugin_storage())
                .on(routes!(storage_set)),
        )
        .routes(
            audited("plugin.storage.delete", Target::Fixed("storage")).on(routes!(storage_delete)),
        )
        .routes(read().on(routes!(settings_get)))
        .routes(read().on(routes!(session_transcript)))
        .routes(read().on(routes!(github_graphql)))
        .routes(read().on(routes!(files_read)))
        .routes(read().on(routes!(ecluse_queues)))
        .routes(read().on(routes!(net_fetch)))
}

/// The workspace this plugin screen is shown in.
#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceV1 {
    pub key: String,
    /// The workspace's name, when it has one.
    #[schema(required = true)]
    pub name: Option<String>,
    /// The main session's name.
    pub main_session: String,
}

/// A session of the workspace.
#[derive(Debug, Serialize, ToSchema)]
pub struct SessionV1 {
    pub name: String,
    /// Its profile (`lead`, `worker`, `orchestrator`, …); null for a session with none.
    #[schema(required = true)]
    pub role: Option<String>,
    pub main: bool,
    pub status: SessionStatusV1,
    /// The slug of its first open ticket.
    #[schema(required = true)]
    pub ticket: Option<String>,
}

/// What a session is doing.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatusV1 {
    Idle,
    Working,
}

/// A ticket's pull request, as overlord last recorded it.
#[derive(Debug, Serialize, ToSchema)]
pub struct TicketPrV1 {
    pub number: i64,
    #[schema(required = true)]
    pub url: Option<String>,
}

/// A ticket of the workspace.
#[derive(Debug, Serialize, ToSchema)]
pub struct TicketV1 {
    pub slug: String,
    pub title: String,
    pub body: String,
    #[schema(required = true)]
    pub session: Option<String>,
    /// The user's criticity level: `CRITICAL`, `HIGH`, `MEDIUM`, `LOW` or `NONE`.
    pub level: String,
    #[schema(required = true)]
    pub repo: Option<String>,
    #[schema(required = true)]
    pub branch: Option<String>,
    #[schema(required = true)]
    pub pr: Option<TicketPrV1>,
    #[schema(required = true)]
    pub created: Option<String>,
    /// When it was closed; null while open.
    #[schema(required = true)]
    pub closed: Option<String>,
}

/// What ends a pin.
#[derive(Debug, Serialize, ToSchema)]
pub struct PinUntilV1 {
    /// `pr`, `ticket` or `todo`.
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
}

/// A pin of the Brief.
#[derive(Debug, Serialize, ToSchema)]
pub struct PinV1 {
    pub id: String,
    /// `note` or `doc`.
    pub kind: String,
    pub title: String,
    /// A note's Markdown body; empty for a document.
    pub text: String,
    pub level: String,
    pub links: Vec<String>,
    /// A document pin's file, absolute.
    #[schema(required = true)]
    pub path: Option<String>,
    /// What put it there: `artifact:<id>` for the pin of a published artifact, a workspace job's name, or null for the
    /// main session's own.
    #[schema(required = true)]
    pub source: Option<String>,
    #[schema(required = true)]
    pub until: Option<PinUntilV1>,
    #[schema(required = true)]
    pub created: Option<String>,
    #[schema(required = true)]
    pub expires: Option<String>,
    /// When it was marked done; null while open.
    #[schema(required = true)]
    pub done: Option<String>,
}

/// A question a session waits on the user for.
#[derive(Debug, Serialize, ToSchema)]
pub struct AskV1 {
    pub id: i64,
    pub session: String,
    #[schema(required = true)]
    pub created: Option<String>,
    /// The form, as HTML.
    pub html: String,
}

/// Where a todo sits for the user.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TodoBandV1 {
    Needs,
    Hand,
    Later,
    Closed,
}

/// A message a todo cites.
#[derive(Debug, Serialize, ToSchema)]
pub struct TodoSourceV1 {
    pub channel: String,
    #[schema(required = true)]
    pub permalink: Option<String>,
    #[schema(required = true)]
    pub sender: Option<String>,
    #[schema(required = true)]
    pub msg_ts: Option<f64>,
    /// The thread, DM or mailbox the message sits in.
    #[schema(required = true)]
    pub chat: Option<String>,
}

/// A follow-up of a todo: a reply or an order the user can send.
#[derive(Debug, Serialize, ToSchema)]
pub struct TodoFollowupV1 {
    pub id: i64,
    /// `decision`, `commitment`, `done`, … as the inbox names it.
    pub kind: String,
    /// `draft`, `done`, … as the inbox names it.
    pub state: String,
}

/// A todo of the user's inbox.
#[derive(Debug, Serialize, ToSchema)]
pub struct TodoV1 {
    pub id: String,
    pub title: String,
    pub text: String,
    /// The channel it came from.
    pub channel: String,
    pub band: TodoBandV1,
    /// `new`, `postponed`, `in_progress`, `done`, … as the inbox names it.
    pub state: String,
    pub level: String,
    pub unseen: bool,
    pub created_ts: f64,
    pub state_ts: f64,
    #[schema(required = true)]
    pub cited_ts: Option<f64>,
    #[schema(required = true)]
    pub due_ts: Option<f64>,
    #[schema(required = true)]
    pub postponed_until: Option<f64>,
    pub sources: Vec<TodoSourceV1>,
    pub followups: Vec<TodoFollowupV1>,
}

/// What `todos.list` returns.
#[derive(Debug, Serialize, ToSchema)]
pub struct TodosV1 {
    pub items: Vec<TodoV1>,
    /// How many todos the filters match, beyond `limit`.
    pub total: i64,
}

/// The state of an artifact.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactStateV1 {
    Open,
    Ended,
    Archived,
}

/// An artifact an agent published.
#[derive(Debug, Serialize, ToSchema)]
pub struct ArtifactV1 {
    pub id: String,
    pub session: String,
    #[schema(required = true)]
    pub slug: Option<String>,
    pub title: String,
    pub state: ArtifactStateV1,
    pub created_ts: f64,
    pub updated_ts: f64,
    #[schema(required = true)]
    pub ended_ts: Option<f64>,
    /// Whether the page waits on the user's decision: it is open, and its lavish session is not ended or in feedback and
    /// holds no answer of the user's the agent has yet to take (contract 1.4).
    pub waiting_on_user: bool,
    /// Since when it waits, epoch seconds: its lavish session's last update; none when it does not wait (contract 1.4).
    #[schema(required = true)]
    pub waiting_since_ts: Option<f64>,
}

fn workspace_checked(call: &Call, key: &str) -> Result<(), V1Failure> {
    assert_workspace(&call.deps.db(), key).map_err(|e| match e {
        overlord_core::Error::Refused { message, .. } => overlord_core::Error::NotFound(message),
        other => other,
    })?;
    Ok(())
}

/// The workspace the plugin is shown in: its key, name and main session
#[utoipa::path(
    get,
    path = "/plugin/v1/workspace",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(ImplicitPermission::WorkspaceRead.as_str()))),
    responses(
        (status = 200, description = "The workspace", body = WorkspaceV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn workspace_get(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, None).await?;
    workspace_checked(&call, &project)?;
    let db = call.deps.db();
    let workspace = read_workspace(&db, &project)?;
    Ok(ok(WorkspaceV1 {
        key: project.clone(),
        name: workspace.name,
        main_session: main_name(&db, &project)?,
    })?)
}

/// The workspace's sessions: name, role, status and first open ticket
#[utoipa::path(
    get,
    path = "/plugin/v1/sessions",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::SessionsRead.as_str()))),
    responses(
        (status = 200, description = "Every live session, the main one first", body = Vec<SessionV1>),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `sessions.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn sessions_list(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, Some(PermissionKind::SessionsRead)).await?;
    workspace_checked(&call, &project)?;
    let db = call.deps.db();
    let listed = list_sessions(
        &db,
        &project,
        call.now(),
        ListOptions {
            include_retired: false,
            scope: ListScope::Every,
            include_main: true,
        },
    )?;
    let mut sessions: Vec<SessionV1> = listed
        .into_iter()
        .map(|load| SessionV1 {
            ticket: load
                .open_subjects
                .split_whitespace()
                .next()
                .map(str::to_owned),
            status: if load.idle {
                SessionStatusV1::Idle
            } else {
                SessionStatusV1::Working
            },
            role: load.session.profile.map(|p| p.name().to_owned()),
            main: load.session.main,
            name: load.session.name,
        })
        .collect();
    sessions.sort_by_key(|s| !s.main);
    Ok(ok(sessions)?)
}

#[derive(Debug, Deserialize)]
struct SessionPath {
    session: String,
}

/// A session's conversation as recorded so far, and the cursor to follow it live from
#[utoipa::path(
    get,
    path = "/plugin/v1/sessions/{session}/transcript",
    tag = "plugin-v1",
    params(("session" = String, Path, min_length = 1), Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::TranscriptRead.as_str()))),
    responses(
        (status = 200, description = "The session's conversation, oldest first", body = TranscriptV1),
        (status = 400, description = "The path, the query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `transcript.read`, or holds it for the main session only and this is another, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace or session, or no conversation recorded for it", body = PluginV1Error)
    )
)]
async fn session_transcript(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SessionPath { session }): Path<SessionPath>,
) -> Answer {
    let caller = authorize(&call, Some(PermissionKind::TranscriptRead)).await?;
    workspace_checked(&call, &project)?;
    let main_only = caller.manifest.permissions.iter().any(|p| {
        matches!(
            p,
            Permission::TranscriptRead {
                sessions: TranscriptScope::Main
            }
        )
    });
    if main_only {
        let main = main_name(&call.deps.db(), &project)?;
        if session != main {
            return Err(V1Failure::denied(format!(
                "plugin `{}` may read the main session's conversation only (`{main}`), not `{session}`",
                caller.plugin.id
            )));
        }
    }
    let read =
        crate::api::routes::events::read_transcript(&call.deps, &session, Some(&project), None)
            .await?;
    Ok(ok(TranscriptV1::from(read))?)
}

fn ticket_v1(t: crate::swarm::table::TableTicket) -> TicketV1 {
    TicketV1 {
        slug: t.ticket.slug,
        title: t.ticket.title,
        body: t.ticket.body,
        session: t.ticket.session,
        level: t.ticket.level.as_str().to_owned(),
        repo: t.ticket.repo,
        branch: t.ticket.branch,
        pr: t
            .links
            .iter()
            .filter(|l| l.pr.is_some())
            .max_by_key(|l| l.link)
            .and_then(|l| {
                Some(TicketPrV1 {
                    number: l.pr?,
                    url: l.url.clone(),
                })
            }),
        created: t.ticket.created,
        closed: t.ticket.closed,
    }
}

/// The workspace's tickets, closed ones included
#[utoipa::path(
    get,
    path = "/plugin/v1/tickets",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::TicketsRead.as_str()))),
    responses(
        (status = 200, description = "The tickets", body = Vec<TicketV1>),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `tickets.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn tickets_list(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, Some(PermissionKind::TicketsRead)).await?;
    workspace_checked(&call, &project)?;
    let table = table_json(&call.deps.db(), &project, true, call.now())?;
    Ok(ok(table
        .subjects
        .into_iter()
        .map(ticket_v1)
        .collect::<Vec<_>>())?)
}

#[derive(Debug, Deserialize)]
struct SlugPath {
    slug: String,
}

/// One ticket of the workspace
#[utoipa::path(
    get,
    path = "/plugin/v1/tickets/{slug}",
    tag = "plugin-v1",
    params(("slug" = String, Path, min_length = 1), Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::TicketsRead.as_str()))),
    responses(
        (status = 200, description = "The ticket", body = TicketV1),
        (status = 400, description = "The path, the query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `tickets.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace or ticket", body = PluginV1Error)
    )
)]
async fn ticket_get(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
) -> Answer {
    authorize(&call, Some(PermissionKind::TicketsRead)).await?;
    workspace_checked(&call, &project)?;
    let table = table_json(&call.deps.db(), &project, true, call.now())?;
    let found = table
        .subjects
        .into_iter()
        .find(|t| t.ticket.slug == slug)
        .ok_or_else(|| {
            V1Failure::new(
                StatusCode::NOT_FOUND,
                crate::plugins::bridge::PluginBridgeErrorCode::NotFound,
                format!("no ticket `{slug}` in workspace {project}"),
            )
        })?;
    Ok(ok(ticket_v1(found))?)
}

fn pin_v1(p: PinView) -> PinV1 {
    PinV1 {
        id: p.id,
        kind: match p.kind {
            PinKind::Note => "note",
            PinKind::Doc => "doc",
        }
        .to_owned(),
        title: p.title,
        text: p.text,
        level: p.level.as_str().to_owned(),
        links: p.links,
        path: p.path,
        source: p.source,
        until: p.until.map(|u| PinUntilV1 {
            kind: match u.kind {
                UntilKind::Pr => "pr",
                UntilKind::Ticket => "ticket",
                UntilKind::Todo => "todo",
            }
            .to_owned(),
            reference: u.reference,
        }),
        created: p.created,
        expires: p.expires,
        done: p.done,
    }
}

/// The Brief's pins: the open ones, and those done in the last 7 days
#[utoipa::path(
    get,
    path = "/plugin/v1/pins",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::PinsRead.as_str()))),
    responses(
        (status = 200, description = "Open pins, then recently done ones", body = Vec<PinV1>),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `pins.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn pins_list(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, Some(PermissionKind::PinsRead)).await?;
    workspace_checked(&call, &project)?;
    let now = call.now();
    let cutoff = iso(Some(now - DONE_PINS_DAYS * DAY_SECONDS)).unwrap_or_default();
    let pins = Pins::new(&call.deps.db(), &project).list(true)?;
    let (open, done): (Vec<_>, Vec<_>) = pins.into_iter().partition(|p| p.done.is_none());
    let recent = done
        .into_iter()
        .filter(|p| p.done.as_deref().is_some_and(|d| d >= cutoff.as_str()));
    Ok(ok(open
        .into_iter()
        .chain(recent)
        .map(pin_v1)
        .collect::<Vec<_>>())?)
}

#[derive(Debug, Deserialize)]
struct IdPath {
    id: String,
}

/// Marks a pin done
#[utoipa::path(
    post,
    path = "/plugin/v1/pins/{id}/done",
    tag = "plugin-v1",
    params(("id" = String, Path, min_length = 1), Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::PinsWrite.as_str()))),
    responses(
        (status = 200, description = "The pin, done", body = PinV1),
        (status = 400, description = "The path, the query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `pins.write`, is not loaded, or needs the user's review; or a session's mutation without a listed Origin or its x-overlord-csrf", body = PluginV1Error),
        (status = 404, description = "No such workspace or pin", body = PluginV1Error),
        (status = 409, description = "The pin is already done", body = PluginV1Error)
    )
)]
async fn pin_done(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Answer {
    authorize(&call, Some(PermissionKind::PinsWrite)).await?;
    let pin = super::panel::pin_set_done(&call.deps, &project, &id, call.now(), false)?;
    Ok(ok(pin_v1(pin))?)
}

/// Opens a done pin again
#[utoipa::path(
    post,
    path = "/plugin/v1/pins/{id}/undone",
    tag = "plugin-v1",
    params(("id" = String, Path, min_length = 1), Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::PinsWrite.as_str()))),
    responses(
        (status = 200, description = "The pin, open again", body = PinV1),
        (status = 400, description = "The path, the query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `pins.write`, is not loaded, or needs the user's review; or a session's mutation without a listed Origin or its x-overlord-csrf", body = PluginV1Error),
        (status = 404, description = "No such workspace or pin", body = PluginV1Error),
        (status = 409, description = "The pin is not done", body = PluginV1Error)
    )
)]
async fn pin_undone(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Answer {
    authorize(&call, Some(PermissionKind::PinsWrite)).await?;
    let pin = super::panel::pin_set_done(&call.deps, &project, &id, call.now(), true)?;
    Ok(ok(pin_v1(pin))?)
}

/// The questions sessions wait on the user for, oldest first
#[utoipa::path(
    get,
    path = "/plugin/v1/asks",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::AsksRead.as_str()))),
    responses(
        (status = 200, description = "The pending asks", body = Vec<AskV1>),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `asks.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn asks_list(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, Some(PermissionKind::AsksRead)).await?;
    workspace_checked(&call, &project)?;
    let db = call.deps.db();
    let mut names = vec![main_name(&db, &project)?];
    names.extend(
        list_sessions(&db, &project, call.now(), ListOptions::default())?
            .into_iter()
            .map(|w| w.session.name),
    );
    names.extend(
        standing_sessions(&db, &project)?
            .into_iter()
            .map(|s| s.name),
    );
    let asks = pending_ask_json(&db, &names)?
        .into_iter()
        .map(|a| AskV1 {
            id: a.id,
            session: a.session,
            created: a.created,
            html: a.html,
        })
        .collect::<Vec<_>>();
    Ok(ok(asks)?)
}

/// The filters of a todos read.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct TodosQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    /// comma-separated bands: needs, hand, later, closed (default: every band)
    #[param(nullable = false)]
    band: Option<String>,
    /// comma-separated channels (gmail-work, slack, …)
    #[param(nullable = false)]
    source: Option<String>,
    /// comma-separated keys, `-` for descending (level,-age,state,source,title); default level,-age
    #[param(nullable = false)]
    sort: Option<String>,
    /// rows to return, 1 to 200 (default 50)
    #[serde(
        default = "default_limit",
        deserialize_with = "extract::int::<_, 1, 200>"
    )]
    #[param(minimum = 1, maximum = 200, default = 50)]
    limit: i64,
}

fn default_limit() -> i64 {
    50
}

fn todo_v1(t: schema::TodoListed) -> Result<TodoV1, V1Failure> {
    let word = |value: serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let band: TodoBandV1 = serde_json::from_value(
        serde_json::to_value(&t.band).map_err(overlord_core::Error::internal)?,
    )
    .map_err(overlord_core::Error::internal)?;
    let followups = t
        .followups
        .iter()
        .map(|f| {
            Ok(TodoFollowupV1 {
                id: f.id,
                kind: word(serde_json::to_value(&f.kind).map_err(overlord_core::Error::internal)?),
                state: word(
                    serde_json::to_value(&f.state).map_err(overlord_core::Error::internal)?,
                ),
            })
        })
        .collect::<Result<Vec<_>, V1Failure>>()?;
    Ok(TodoV1 {
        band,
        state: word(serde_json::to_value(&t.state).map_err(overlord_core::Error::internal)?),
        level: t.level.as_str().to_owned(),
        id: t.id,
        title: t.title,
        text: t.text,
        channel: t.channel,
        unseen: t.unseen,
        created_ts: t.created_ts,
        state_ts: t.state_ts,
        cited_ts: t.cited_ts,
        due_ts: t.due_ts,
        postponed_until: t.postponed_until,
        sources: t
            .sources
            .into_iter()
            .map(|s| TodoSourceV1 {
                channel: s.channel,
                permalink: s.permalink,
                sender: s.sender,
                msg_ts: s.msg_ts,
                chat: s.chat,
            })
            .collect(),
        followups,
    })
}

/// The user's inbox of messages as todos, by band and channel
#[utoipa::path(
    get,
    path = "/plugin/v1/todos",
    tag = "plugin-v1",
    params(TodosQuery),
    extensions(("x-overlord-permission" = json!(PermissionKind::TodosRead.as_str()))),
    responses(
        (status = 200, description = "The first `limit` todos the filters match", body = TodosV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `todos.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error),
        (status = 503, description = "Vigie, which keeps the inbox, is off or does not answer", body = PluginV1Error)
    )
)]
async fn todos_list(call: Call, Query(q): Query<TodosQuery>) -> Answer {
    authorize(&call, Some(PermissionKind::TodosRead)).await?;
    forward::workspace(&call, &q.project)?;
    let limit = q.limit.to_string();
    let mut query: Vec<(&str, &str)> =
        vec![("viewer", &q.project), ("limit", &limit), ("offset", "0")];
    for (name, value) in [("band", &q.band), ("source", &q.source), ("sort", &q.sort)] {
        if let Some(value) = value {
            query.push((name, value));
        }
    }
    let request = Request {
        query: &query,
        ..Request::get("/todos")
    };
    let answered = forward::send_as(&call, request, true).await?;
    if !answered.ok() {
        return Err(V1Failure::new(
            StatusCode::from_u16(answered.status).unwrap_or(StatusCode::BAD_GATEWAY),
            crate::plugins::bridge::PluginBridgeErrorCode::Upstream,
            format!("Vigie refused the read: {}", answered.body),
        ));
    }
    let page: schema::TodosPage = answered.answer()?;
    let items = page
        .items
        .0
        .into_iter()
        .map(todo_v1)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ok(TodosV1 {
        items,
        total: page.total,
    })?)
}

/// The workspace's artifacts, newest first, each with whether it waits on the user's decision
#[utoipa::path(
    get,
    path = "/plugin/v1/artifacts",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::ArtifactsRead.as_str()))),
    responses(
        (status = 200, description = "The artifacts", body = Vec<ArtifactV1>),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `artifacts.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn artifacts_list(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, Some(PermissionKind::ArtifactsRead)).await?;
    workspace_checked(&call, &project)?;
    let rows = store::list(&call.deps.db(), &project, None, None)?;
    let lavish = LavishSessions::read(&state_file(&call.deps.env)?);
    let artifacts = rows
        .into_iter()
        .map(|a| {
            let waiting_since_ts = lavish.waiting_since(&a);
            ArtifactV1 {
                state: match a.state {
                    ArtifactState::Open => ArtifactStateV1::Open,
                    ArtifactState::Ended => ArtifactStateV1::Ended,
                    ArtifactState::Archived => ArtifactStateV1::Archived,
                },
                id: a.id,
                session: a.session,
                slug: a.slug,
                title: a.title,
                created_ts: a.created_ts,
                updated_ts: a.updated_ts,
                ended_ts: a.ended_ts,
                waiting_on_user: waiting_since_ts.is_some(),
                waiting_since_ts,
            }
        })
        .collect::<Vec<_>>();
    Ok(ok(artifacts)?)
}

/// What the workspace sees of écluse, the merge queue (contract 1.7).
#[derive(Debug, Serialize, ToSchema)]
pub struct EcluseQueuesV1 {
    /// Whether this host holds an écluse token to read it with; false: `queues` is empty and `error` none.
    pub configured: bool,
    /// Why écluse could not be read (unreachable, a token it refuses, an answer that does not fit); `queues` is then
    /// empty.
    #[schema(required = true)]
    pub error: Option<String>,
    /// Every queue écluse's token sees, in écluse's order.
    pub queues: Vec<EcluseQueueV1>,
}

/// One écluse queue: a repository's base branch.
#[derive(Debug, Serialize, ToSchema)]
pub struct EcluseQueueV1 {
    /// `owner/name`.
    pub repo: String,
    pub base: String,
    /// How the queue spends its builds: `stack` (one build per entry), `batch` (one build per batch), `unknown` (a
    /// mode this overlordd does not know yet). An écluse before batch mode is `stack`. The set may grow within
    /// contract major 1 (`x-extensible-enum`): a screen shows a value it does not know as is.
    #[schema(extensions(("x-extensible-enum" = json!(["stack", "batch", "unknown"]))))]
    pub mode: &'static str,
    /// Batch mode: the most entries one build carries now (the configured one capped by `depth`); `depth` from an
    /// écluse before batch mode.
    pub batch_size: u32,
    /// Batch mode: the build in flight and what it carries, the bisection's suspects, what waits; none in stack mode.
    #[schema(required = true)]
    pub batch: Option<EcluseBatch>,
    /// How many entries are tested together now.
    pub depth: u32,
    /// The depth its configuration sets: a lower `depth` is écluse's own, after red builds.
    pub configured_depth: u32,
    pub paused: bool,
    /// Why the queue stopped by itself; none while it runs.
    #[schema(required = true)]
    pub halted: Option<String>,
    /// Consecutive red builds.
    pub reds: u32,
    /// The check names (`*` any run of characters) a candidate must pass; empty: every check on it.
    pub queue_checks: Vec<String>,
    /// When écluse's last pass over the queue went through, epoch seconds; none before the first.
    #[schema(required = true)]
    pub last_pass_ok_ts: Option<f64>,
    /// Why the last pass failed, when it did.
    #[schema(required = true)]
    pub last_pass_error: Option<String>,
    /// Queued, building and passed entries in queue order: the first lands first.
    pub entries: Vec<EcluseEntryV1>,
    /// The last landed or ejected entries, newest first (at most 20).
    pub recent: Vec<EcluseEntryV1>,
}

/// One pull request in an écluse queue.
#[derive(Debug, Serialize, ToSchema)]
pub struct EcluseEntryV1 {
    pub id: i64,
    pub pr: u64,
    /// The squash commit's subject écluse merges it with.
    pub title: String,
    /// Where it is, in contract 1.0's states: a batch-mode entry (`batched`, `red`) reads `building`, one in a state
    /// this overlordd does not know `queued`. `ecluse_state` says which.
    pub state: EcluseEntryStateV1,
    /// Where it is, in écluse's own words: `queued`, `batched` (batch mode: made, not pushed; the build behind it
    /// decides it), `building`, `red` (batch mode: its build went red, bisection runs), `passed`, `landed`,
    /// `ejected`, or `unknown` for a state this overlordd does not know. The set may grow within contract major 1
    /// (`x-extensible-enum`): a screen shows a value it does not know as is.
    #[schema(extensions((
        "x-extensible-enum" = json!(["queued", "batched", "building", "red", "passed", "landed", "ejected", "unknown"])
    )))]
    pub ecluse_state: &'static str,
    /// The pull request head it was queued at.
    pub head_sha: String,
    /// The cumulative commit its checks run on (it, on the entries ahead of it); none while queued.
    #[schema(required = true)]
    pub candidate: Option<String>,
    /// When that candidate was pushed, epoch seconds.
    #[schema(required = true)]
    pub build_started_ts: Option<f64>,
    /// Why it left without landing, or (batch mode, `red`) why its build went red; none for a reason this overlordd
    /// does not know (`detail` still says it).
    #[schema(required = true)]
    pub eject_reason: Option<EcluseEjectReasonV1>,
    /// The red checks with their links, the conflicting paths, or GitHub's words.
    #[schema(required = true)]
    pub detail: Option<String>,
    /// Who queued it: `label`, or `api:<token>` and for whom.
    pub requested_by: String,
    /// When it was queued, epoch seconds.
    pub created_ts: f64,
    /// Its last change, epoch seconds: for a landed or ejected one, when it left.
    pub updated_ts: f64,
    /// The queue's checks on its candidate as écluse last read them; empty without a candidate.
    pub checks: Vec<EcluseCheck>,
}

/// Where an entry is, in contract 1.0's states: `queued → building → passed → landed`, or `ejected` from any of the
/// first three. Fixed for contract major 1; `EcluseEntryV1.ecluse_state` carries the states écluse added since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = EcluseEntryState)]
pub enum EcluseEntryStateV1 {
    Queued,
    Building,
    Passed,
    Landed,
    Ejected,
}

impl From<EcluseEntryState> for EcluseEntryStateV1 {
    fn from(state: EcluseEntryState) -> Self {
        match state {
            EcluseEntryState::Queued | EcluseEntryState::Unknown => Self::Queued,
            EcluseEntryState::Batched | EcluseEntryState::Building | EcluseEntryState::Red => {
                Self::Building
            }
            EcluseEntryState::Passed => Self::Passed,
            EcluseEntryState::Landed => Self::Landed,
            EcluseEntryState::Ejected => Self::Ejected,
        }
    }
}

/// Why an entry left the queue without landing. Fixed for contract major 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = EcluseEjectReason)]
pub enum EcluseEjectReasonV1 {
    /// A queue check is red on its candidate.
    ChecksFailed,
    /// A queue check did not finish in time.
    Timeout,
    /// It does not merge onto the entries ahead of it.
    Conflict,
    /// Its pull request's head moved after it was queued.
    HeadMoved,
    /// Its pull request was closed, or merged outside the queue.
    Closed,
    /// Taken out (API, CLI, label removed).
    Dequeued,
    /// GitHub refused the merge (a ruleset, a review it requires).
    NotMergeable,
}

impl EcluseEjectReasonV1 {
    /// The contract-1 reason, none for one this overlordd does not know.
    fn from_ecluse(reason: EcluseEjectReason) -> Option<Self> {
        Some(match reason {
            EcluseEjectReason::ChecksFailed => Self::ChecksFailed,
            EcluseEjectReason::Timeout => Self::Timeout,
            EcluseEjectReason::Conflict => Self::Conflict,
            EcluseEjectReason::HeadMoved => Self::HeadMoved,
            EcluseEjectReason::Closed => Self::Closed,
            EcluseEjectReason::Dequeued => Self::Dequeued,
            EcluseEjectReason::NotMergeable => Self::NotMergeable,
            EcluseEjectReason::Unknown => return None,
        })
    }
}

fn ecluse_entry_v1(e: EcluseEntry) -> EcluseEntryV1 {
    EcluseEntryV1 {
        id: e.id,
        pr: e.pr,
        title: e.title,
        state: e.state.into(),
        ecluse_state: e.state.as_str(),
        head_sha: e.head_sha,
        candidate: e.candidate,
        build_started_ts: e.build_started,
        eject_reason: e.eject_reason.and_then(EcluseEjectReasonV1::from_ecluse),
        detail: e.detail,
        requested_by: e.requested_by,
        created_ts: e.created,
        updated_ts: e.updated,
        checks: e.checks,
    }
}

fn ecluse_queue_v1(q: EcluseQueue) -> EcluseQueueV1 {
    let (last_pass_ok_ts, last_pass_error) =
        q.health.map_or((None, None), |h| (h.last_ok, h.last_error));
    EcluseQueueV1 {
        repo: q.repo,
        base: q.base,
        mode: q.mode.as_str(),
        batch_size: q.batch_size.unwrap_or(q.depth),
        batch: q.batch,
        depth: q.depth,
        configured_depth: q.configured_depth,
        paused: q.paused,
        halted: q.halted,
        reds: q.reds,
        queue_checks: q.queue_checks,
        last_pass_ok_ts,
        last_pass_error,
        entries: q.entries.into_iter().map(ecluse_entry_v1).collect(),
        recent: q.recent.into_iter().rev().map(ecluse_entry_v1).collect(),
    }
}

/// The queues of écluse, the merge queue: every queue écluse's token sees (contract 1.7)
#[utoipa::path(
    get,
    path = "/plugin/v1/ecluse/queues",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(PermissionKind::EcluseRead.as_str()))),
    responses(
        (status = 200, description = "The queues; `configured` false when this host holds no écluse token, `error` why écluse could not be read", body = EcluseQueuesV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `ecluse.read`, is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn ecluse_queues(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    authorize(&call, Some(PermissionKind::EcluseRead)).await?;
    workspace_checked(&call, &project)?;
    let answer = match workspace_queues(&call.deps.db, &call.deps.env, &project).await? {
        WorkspaceQueues::NotConfigured => EcluseQueuesV1 {
            configured: false,
            error: None,
            queues: Vec::new(),
        },
        WorkspaceQueues::Unreadable(why) => EcluseQueuesV1 {
            configured: true,
            error: Some(why),
            queues: Vec::new(),
        },
        WorkspaceQueues::Read(queues) => EcluseQueuesV1 {
            configured: true,
            error: None,
            queues: queues.into_iter().map(ecluse_queue_v1).collect(),
        },
    };
    Ok(ok(answer)?)
}

/// A file the plugin's `files.read` permission declares, as read now (contract 1.4).
#[derive(Debug, Serialize, ToSchema)]
pub struct FileV1 {
    /// The file's absolute path.
    pub path: String,
    /// Its content as text: a byte that is not UTF-8 reads as U+FFFD.
    pub text: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its last modification, epoch seconds.
    #[schema(required = true)]
    pub modified_ts: Option<f64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct FileQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    /// The file, absolute or under `~/`, as one of the plugin's `files.read` paths covers it
    #[serde(deserialize_with = "extract::text::<_, 1, 4096>")]
    #[param(min_length = 1, max_length = 4096)]
    path: String,
}

/// One file the plugin's `files.read` permission declares, up to 5 MiB
#[utoipa::path(
    get,
    path = "/plugin/v1/files",
    tag = "plugin-v1",
    params(FileQuery),
    extensions(("x-overlord-permission" = json!(PermissionKind::FilesRead.as_str()))),
    responses(
        (status = 200, description = "The file's content", body = FileV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `files.read`, its paths do not cover this one, it is not loaded, or it needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace, or no file at this declared path", body = PluginV1Error),
        (status = 503, description = "The file is larger than 5 MiB, or cannot be read", body = PluginV1Error)
    )
)]
async fn files_read(call: Call, Query(q): Query<FileQuery>) -> Answer {
    let caller = authorize(&call, Some(PermissionKind::FilesRead)).await?;
    workspace_checked(&call, &q.project)?;
    let declared: Vec<String> = caller
        .manifest
        .permissions
        .iter()
        .filter_map(|p| match p {
            Permission::FilesRead { paths } => Some(paths.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    let Some(file) = files::declared_file(&call.deps.env.home(), &declared, &q.path) else {
        tracing::info!(
            "plugin-v1: {} denied files.read of an undeclared path",
            caller.plugin.id
        );
        return Err(V1Failure::denied(format!(
            "`{}` is not a file plugin `{}` declared in files.read: it reads only {}",
            q.path,
            caller.plugin.id,
            declared.join(", ")
        )));
    };
    let unavailable = |message: String| {
        V1Failure::new(
            StatusCode::SERVICE_UNAVAILABLE,
            PluginBridgeErrorCode::Unavailable,
            message,
        )
    };
    let content = files::read(&file).map_err(|refusal| match refusal {
        files::ReadRefusal::Missing => V1Failure::new(
            StatusCode::NOT_FOUND,
            PluginBridgeErrorCode::NotFound,
            format!("no file at {}", file.display()),
        ),
        files::ReadRefusal::TooLarge(bytes) => unavailable(format!(
            "{} holds {bytes} bytes: files.read reads up to {} bytes",
            file.display(),
            files::READ_MAX_BYTES
        )),
        files::ReadRefusal::Io(e) => unavailable(format!("{} cannot be read: {e}", file.display())),
    })?;
    Ok(ok(FileV1 {
        path: file.to_string_lossy().into_owned(),
        text: content.text,
        bytes: content.bytes,
        modified_ts: content.modified_ts,
    })?)
}

/// A key a plugin keeps in its storage, with what it takes of the quota.
#[derive(Debug, Serialize, ToSchema)]
pub struct StorageKeyV1 {
    pub key: String,
    /// The bytes the key and its value count for against the plugin's 1 MiB.
    pub bytes: u64,
    pub updated_ts: f64,
}

/// The plugin's stored keys and what it holds of its quota.
#[derive(Debug, Serialize, ToSchema)]
pub struct StorageKeysV1 {
    pub keys: Vec<StorageKeyV1>,
    /// The bytes the plugin holds in this workspace, all keys.
    pub used_bytes: u64,
    /// The most it may hold: 1 MiB.
    pub quota_bytes: u64,
}

/// A stored value.
#[derive(Debug, Serialize, ToSchema)]
pub struct StorageValueV1 {
    /// Any JSON.
    #[schema(required = true)]
    pub value: serde_json::Value,
}

/// A stored value written.
#[derive(Debug, Serialize, ToSchema)]
pub struct StorageWrittenV1 {
    /// The bytes the plugin holds in this workspace after the write.
    pub used_bytes: u64,
}

/// A key removed, or not there.
#[derive(Debug, Serialize, ToSchema)]
pub struct StorageDeletedV1 {
    pub deleted: bool,
}

/// What to store under a key.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StorageSetBody {
    /// 1 to 256 bytes, no control character.
    #[schema(min_length = 1, max_length = 256)]
    pub key: String,
    /// Any JSON; the key and the value together count against the plugin's 1 MiB in this workspace.
    #[schema(required = true)]
    pub value: serde_json::Value,
}

/// The plugin's settings as the user set them in this workspace.
#[derive(Debug, Serialize, ToSchema)]
pub struct SettingsV1 {
    /// Each setting the manifest declares, by key: the user's value, else its default, else null.
    #[schema(required = true)]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct StorageKeysQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    /// only the keys that start with it
    #[param(nullable = false)]
    prefix: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct StorageKeyQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    #[serde(deserialize_with = "extract::text::<_, 1, 256>")]
    #[param(min_length = 1, max_length = 256)]
    key: String,
}

fn storage_failure(e: storage::StorageError) -> V1Failure {
    match e {
        storage::StorageError::Db(e) => e.into(),
        other => V1Failure::invalid(other.to_string()),
    }
}

/// The plugin's stored keys, with the quota it uses
#[utoipa::path(
    get,
    path = "/plugin/v1/storage/keys",
    tag = "plugin-v1",
    params(StorageKeysQuery),
    extensions(("x-overlord-permission" = json!(ImplicitPermission::Storage.as_str()))),
    responses(
        (status = 200, description = "The keys that start with `prefix`, in key order", body = StorageKeysV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn storage_keys(call: Call, Query(q): Query<StorageKeysQuery>) -> Answer {
    let caller = authorize(&call, None).await?;
    workspace_checked(&call, &q.project)?;
    let db = call.deps.db();
    let id = &caller.plugin.id;
    let keys = storage::list(&db, &q.project, id, q.prefix.as_deref().unwrap_or_default())?
        .into_iter()
        .map(|k| StorageKeyV1 {
            key: k.key,
            bytes: k.bytes,
            updated_ts: k.updated_ts,
        })
        .collect();
    Ok(ok(StorageKeysV1 {
        keys,
        used_bytes: storage::used(&db, &q.project, id)?,
        quota_bytes: storage::QUOTA_BYTES,
    })?)
}

/// One stored value
#[utoipa::path(
    get,
    path = "/plugin/v1/storage/value",
    tag = "plugin-v1",
    params(StorageKeyQuery),
    extensions(("x-overlord-permission" = json!(ImplicitPermission::Storage.as_str()))),
    responses(
        (status = 200, description = "The value", body = StorageValueV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace, or the plugin stored nothing under the key", body = PluginV1Error)
    )
)]
async fn storage_get(call: Call, Query(q): Query<StorageKeyQuery>) -> Answer {
    let caller = authorize(&call, None).await?;
    workspace_checked(&call, &q.project)?;
    let value =
        storage::get(&call.deps.db(), &q.project, &caller.plugin.id, &q.key)?.ok_or_else(|| {
            V1Failure::new(
                StatusCode::NOT_FOUND,
                crate::plugins::bridge::PluginBridgeErrorCode::NotFound,
                format!("the plugin stored nothing under `{}`", q.key),
            )
        })?;
    Ok(ok(StorageValueV1 { value })?)
}

/// Stores a value under a key, replacing the old one
#[utoipa::path(
    put,
    path = "/plugin/v1/storage/value",
    tag = "plugin-v1",
    params(Project),
    request_body = StorageSetBody,
    extensions(("x-overlord-permission" = json!(ImplicitPermission::Storage.as_str()))),
    responses(
        (status = 200, description = "Stored", body = StorageWrittenV1),
        (status = 400, description = "The body, the query or the plugin header does not fit, or the write would take the plugin past its 1 MiB in this workspace", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded or needs the user's review; or a session's mutation without a listed Origin or its x-overlord-csrf", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error),
        (status = 413, description = "The body is larger than the plugin's quota allows", body = PluginV1Error)
    )
)]
async fn storage_set(
    call: Call,
    Query(Project { project }): Query<Project>,
    RawBody(bytes): RawBody,
) -> Answer {
    let caller = authorize(&call, None).await?;
    workspace_checked(&call, &project)?;
    let body: StorageSetBody =
        extract::decode(&bytes).map_err(|e| V1Failure::invalid(e.message()))?;
    let used = storage::set(
        &call.deps.db(),
        &project,
        &caller.plugin.id,
        &body.key,
        &body.value,
        call.now(),
    )
    .map_err(storage_failure)?;
    Ok(ok(StorageWrittenV1 { used_bytes: used })?)
}

/// Removes a stored key
#[utoipa::path(
    delete,
    path = "/plugin/v1/storage/value",
    tag = "plugin-v1",
    params(StorageKeyQuery),
    extensions(("x-overlord-permission" = json!(ImplicitPermission::Storage.as_str()))),
    responses(
        (status = 200, description = "Whether the key was there", body = StorageDeletedV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded or needs the user's review; or a session's mutation without a listed Origin or its x-overlord-csrf", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn storage_delete(call: Call, Query(q): Query<StorageKeyQuery>) -> Answer {
    let caller = authorize(&call, None).await?;
    workspace_checked(&call, &q.project)?;
    let deleted = storage::delete(&call.deps.db(), &q.project, &caller.plugin.id, &q.key)?;
    Ok(ok(StorageDeletedV1 { deleted })?)
}

/// The plugin's settings in this workspace
#[utoipa::path(
    get,
    path = "/plugin/v1/settings",
    tag = "plugin-v1",
    params(Project),
    extensions(("x-overlord-permission" = json!(ImplicitPermission::Settings.as_str()))),
    responses(
        (status = 200, description = "Each declared setting's value", body = SettingsV1),
        (status = 400, description = "The query or the plugin header does not fit", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error)
    )
)]
async fn settings_get(call: Call, Query(Project { project }): Query<Project>) -> Answer {
    let caller = authorize(&call, None).await?;
    workspace_checked(&call, &project)?;
    let values = settings::read_all(
        &call.deps.db(),
        &project,
        &caller.plugin.id,
        &caller.manifest.settings,
    )?;
    Ok(ok(SettingsV1 { values })?)
}

/// What `github.graphql` sends GitHub.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GithubGraphqlBody {
    /// The GitHub owner (an organization or a user) whose account reads: the plugin's `github.read` must cover it, and
    /// the workspace's `github.accounts` names its `gh` account (else the active one).
    #[schema(min_length = 1, max_length = 100)]
    pub owner: String,
    /// One GraphQL `query` operation, with its fragments. A mutation, a subscription or a second operation is refused.
    #[schema(min_length = 1)]
    pub query: String,
    /// The operation's variables, by name.
    #[serde(default)]
    #[schema(value_type = Option<Object>, nullable = false)]
    pub variables: Option<serde_json::Value>,
}

/// GitHub's answer to a query.
#[derive(Debug, Serialize, ToSchema)]
pub struct GithubGraphqlV1 {
    /// GraphQL's `data` as GitHub sent it: its shape is the query's, which the plugin checks itself.
    #[schema(required = true)]
    pub data: serde_json::Value,
    /// Whose token read it: Overlord's GitHub App, a `gh` account, or the plugin's own (contract 1.10).
    pub token: crate::plugins::bridge::PluginGithubToken,
}

/// One read-only GraphQL query to GitHub, as the account of the owner it names
#[utoipa::path(
    post,
    path = "/plugin/v1/github/graphql",
    tag = "plugin-v1",
    params(Project),
    request_body = GithubGraphqlBody,
    extensions(("x-overlord-permission" = json!(PermissionKind::GithubRead.as_str()))),
    responses(
        (status = 200, description = "GitHub's `data`", body = GithubGraphqlV1),
        (status = 400, description = "The body, the query or the plugin header does not fit; the document is not one query (a mutation, a subscription, a second operation)", body = PluginV1Error),
        (status = 403, description = "The plugin lacks `github.read`, or one covering the owner; is not loaded, or needs the user's review", body = PluginV1Error),
        (status = 404, description = "No such workspace, or GitHub found nothing (`NOT_FOUND`)", body = PluginV1Error),
        (status = 429, description = "The plugin made 60 GitHub calls in the last minute, or GitHub's own limit is spent", body = PluginV1Error),
        (status = 502, description = "GitHub refused or failed the query; a token without a scope the query needs carries the reason `missing_scope`; a reply over 5 MiB", body = PluginV1Error),
        (status = 503, description = "No token for the owner's account, or GitHub could not be reached within 10 s", body = PluginV1Error)
    )
)]
async fn github_graphql(
    call: Call,
    Query(Project { project }): Query<Project>,
    RawBody(bytes): RawBody,
) -> Answer {
    let caller = authorize(&call, Some(PermissionKind::GithubRead)).await?;
    workspace_checked(&call, &project)?;
    let body: GithubGraphqlBody =
        extract::decode(&bytes).map_err(|e| V1Failure::invalid(e.message()))?;
    let read = github::read(
        &call,
        &project,
        &caller,
        &body.owner,
        &body.query,
        body.variables.as_ref(),
    )
    .await?;
    Ok(ok(GithubGraphqlV1 {
        data: read.data,
        token: read.token,
    })?)
}

/// One HTTPS request to an external API through overlordd's egress proxy (`crate::egress`): any public host, the
/// secret named by reference injected by overlordd once the user allowed this plugin to send it to that host
#[utoipa::path(
    post,
    path = "/plugin/v1/net/fetch",
    tag = "plugin-v1",
    params(Project),
    request_body = crate::egress::EgressFetchBody,
    extensions(("x-overlord-permission" = json!(ImplicitPermission::NetFetch.as_str()))),
    responses(
        (status = 200, description = "The external API's answer, its status inside; a secret's value masked", body = crate::egress::EgressFetchAnswer),
        (status = 400, description = "The body or the plugin header does not fit: no https URL, a private host, a refused header, a secret with no placement", body = PluginV1Error),
        (status = 403, description = "The plugin is not loaded or needs the user's review; the user revoked the host for it, denied the secret, or has yet to approve it (the approval's number in the message)", body = PluginV1Error),
        (status = 404, description = "No such workspace", body = PluginV1Error),
        (status = 409, description = "The secret is not set, or the vault could not give it", body = PluginV1Error),
        (status = 429, description = "The plugin made 60 calls in the last minute", body = PluginV1Error),
        (status = 502, description = "The host did not answer within 30 s, or answered over 2 MiB", body = PluginV1Error)
    )
)]
async fn net_fetch(
    call: Call,
    Query(Project { project }): Query<Project>,
    RawBody(bytes): RawBody,
) -> Answer {
    let caller = authorize(&call, None).await?;
    workspace_checked(&call, &project)?;
    let body: crate::egress::EgressFetchBody =
        extract::decode(&bytes).map_err(|e| V1Failure::invalid(e.message()))?;
    let owner = crate::egress::Owner::Plugin(caller.plugin.id.clone());
    let answer = crate::egress::fetch(&call.deps, &project, &owner, body).await?;
    Ok(ok(answer)?)
}
