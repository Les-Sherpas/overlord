//! The API's reads: the host's workspaces, a workspace's tickets and todos, the panel
//! snapshot, the usage status, one session's status. The transcript read is `routes::events`'.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use overlord_core::Error;
use overlord_core::clock::to_ms;
use overlord_core::http::encode_uri_component;
use overlord_core::state::StateDir;

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, INT_MAX, Path, Query};
use crate::api::gate::read;
use crate::api::http::{ApiError, Call, Reply, Shared, ok};
use crate::api::reads::{AgentCounts, SessionStatusView, agent_counts_json, session_status};
use crate::api::schema::{self, MaybeProject, Project};
use crate::api::{ApiDeps, dismissals};
use crate::locks::lock;
use crate::mimic::Reads;
use crate::mimic::requests::{ServedRequest, last_request};
use crate::mimic::state::MimicState;
use crate::rpc::agent_commands::AgentCommand;
use crate::store::workspaces::{WorkspaceListing, list_workspaces};
use crate::swarm::alerts::{PaneRead, alerts_now};
use crate::swarm::panel_read::{PanelRead, panel_read};
use crate::swarm::table::{TableTicket, table_json};
use crate::usage::status::{MimicApi, MimicRead, StatusReader, UsageStatus};
use crate::vigie::client::Request;
use crate::vigie::forward;

/// What the reads may be handed instead of their production default (TS `readStatus`), and the reader they build once
/// per app.
#[derive(Clone, Default)]
pub struct ReadsSeams {
    /// What the usage status asks of Mimic; default Mimic's `/status` (`crate::mimic::Reads`).
    pub mimic: Option<Arc<dyn MimicRead>>,
    status: Arc<OnceLock<StatusReader>>,
    conversations: Arc<Mutex<HashMap<String, Conversation>>>,
}

/// The omp conversation a session's child runs: its session file and the id omp sends Mimic for it (`get_state`'s
/// `sessionId`). Kept per session so a read asks `get_state`, which carries the whole system prompt and tool list,
/// only when the session file changed.
#[derive(Debug, Clone)]
struct Conversation {
    file: String,
    id: String,
}

impl std::fmt::Debug for ReadsSeams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadsSeams")
            .field("mimic", &self.mimic)
            .finish_non_exhaustive()
    }
}

/// Mimic as this daemon reads it: the test seam, else Mimic's `/status` (`crate::mimic::Reads`).
fn mimic_reader(deps: &ApiDeps) -> Arc<dyn MimicRead> {
    match &deps.seams.reads.mimic {
        Some(mimic) => Arc::clone(mimic),
        None => Arc::new(MimicApi {
            env: deps.env.clone(),
        }),
    }
}

pub(crate) fn status_reader(deps: &ApiDeps) -> &StatusReader {
    deps.seams
        .reads
        .status
        .get_or_init(|| StatusReader::new(mimic_reader(deps)))
}

/// The snapshot: the panel's read and the dismissals still live.
pub(crate) async fn snapshot(deps: &Shared, project: &str) -> Result<Snapshot, ApiError> {
    let at = deps.now();
    let panel = panel_read(&deps.swarm, project, at).await?;
    let dir = StateDir::resolve(&deps.env)?;
    let live: BTreeSet<String> = alerts_now(&deps.swarm, project, at, PaneRead::ReadOnly)
        .await?
        .into_iter()
        .map(|alert| alert.key)
        .collect();
    let open = crate::store::host_alerts::live(&deps.db(), at)?;
    Ok(Snapshot {
        panel,
        dismissed: dismissals::forget_cleared(&dir, project, &live),
        host_alerts: open.iter().map(super::host_alerts::view).collect(),
    })
}

/// The panel's read, plus the dismissals still live and the host's open alerts.
#[derive(Debug, Serialize, ToSchema)]
pub struct Snapshot {
    #[serde(flatten)]
    pub panel: PanelRead,
    pub dismissed: Vec<String>,
    pub host_alerts: Vec<schema::HostAlert>,
}

/// The filters of a todos read, each a comma-separated list but `q`.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct TodoFilters {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    /// comma-separated bands: needs, hand, later, closed (stale, postponed, done, cancelled, noise) (default: every band)
    #[param(nullable = false)]
    band: Option<String>,
    /// comma-separated age steps of the cited message (else the todo): today (under a day), week (1-7 days), month (7-30 days), older
    #[param(nullable = false)]
    age: Option<String>,
    /// comma-separated channels (gmail-work, slack, …); a todo with no citation counts by its own channel
    #[param(nullable = false)]
    source: Option<String>,
    /// comma-separated levels: CRITICAL, HIGH, MEDIUM, LOW, NONE
    #[param(nullable = false)]
    level: Option<String>,
    /// comma-separated states: new, `in_progress`, ask, error, done, stale, cancelled, noise, postponed
    #[param(nullable = false)]
    state: Option<String>,
    /// comma-separated: asked (the user accepted what they were asked to take on), made (they said they would do it), no (default: every one)
    #[param(nullable = false)]
    commitment: Option<String>,
    /// words, matched as prefixes over the titles, the texts and the cited messages
    #[param(nullable = false)]
    q: Option<String>,
}

/// A todos page beside its filters: its order and its window.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct PageQuery {
    /// comma-separated keys, `-` for descending (level,-age,state,source,title); default level,-age
    #[param(nullable = false)]
    sort: Option<String>,
    /// rows this page holds, at most 200; 0 reads none and only the totals
    #[serde(
        default = "default_page",
        deserialize_with = "extract::int::<_, 0, 200>"
    )]
    #[param(minimum = 0, maximum = 200, default = 50)]
    limit: i64,
    /// rows to skip in the order asked: page n of `limit` rows is (n - 1) * limit
    #[serde(default, deserialize_with = "extract::int::<_, 0, INT_MAX>")]
    #[param(minimum = 0, default = 0)]
    offset: i64,
    /// the `next_cursor` of the previous page: this page starts right after its last row; bound to the sort and the filters it was read with, and not combined with `offset`
    #[param(nullable = false)]
    cursor: Option<String>,
}

fn default_page() -> i64 {
    50
}

/// A todo read's path and query.
#[derive(Debug, Deserialize)]
struct TodoId {
    id: String,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(tickets)))
        .routes(read().on(routes!(ticket_history)))
        .routes(read().on(routes!(todos)))
        .routes(read().on(routes!(todo_ids)))
        .routes(read().on(routes!(todo)))
        .routes(read().on(routes!(workspaces)))
        .routes(read().on(routes!(snapshot_read)))
        .routes(read().on(routes!(usage_status)))
        .routes(read().on(routes!(agent_counts)))
        .routes(read().on(routes!(mimic)))
        .routes(read().on(routes!(status)))
        .routes(read().on(routes!(session_last_request)))
}

/// `GET /sessions/{id}/last-request`'s answer.
#[derive(Debug, Serialize, ToSchema)]
pub struct LastRequest {
    /// Null when Mimic is not set up, does not serve `/requests`, or logged no request of the conversation yet.
    #[schema(required = true)]
    pub request: Option<ServedRequest>,
}

/// The id omp sends Mimic for `session`'s conversation: the cached one while its child runs the same session file,
/// else `get_state`'s `sessionId`, cached. A session whose child no longer runs leaves the cache.
async fn conversation_id(deps: &ApiDeps, session: &str) -> Result<String, Error> {
    let cache = &deps.seams.reads.conversations;
    let running = deps
        .rpc
        .status(session)
        .await?
        .status
        .filter(|s| s.running)
        .and_then(|s| s.session);
    let Some(file) = running else {
        lock(cache).remove(session);
        return Err(Error::refused(format!("rpc {session} is not running")));
    };
    let held = lock(cache)
        .get(session)
        .filter(|c| c.file == file)
        .map(|c| c.id.clone());
    if let Some(id) = held {
        return Ok(id);
    }
    let state = deps.rpc.command(session, &AgentCommand::GetState).await?;
    let id = state
        .get("sessionId")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::refused(format!("rpc {session}: get_state answered no sessionId")))?
        .to_owned();
    lock(cache).insert(
        session.to_owned(),
        Conversation {
            file,
            id: id.clone(),
        },
    );
    Ok(id)
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/last-request",
    tag = "reads",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The last request Mimic logged for the session's conversation: the model and effort that served it and the provider that answered (with `mimic/auto*`, Mimic's choice)", body = LastRequest),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, its agent did not say its conversation, or Mimic failed to answer", body = schema::Error)
    )
)]
async fn session_last_request(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let session = crate::api::actions::rpc_session(&call.deps, &id, project.as_deref())?;
    let conversation = conversation_id(&call.deps, &session).await?;
    let request = last_request(Reads::of(&call.deps.env), &conversation)
        .await
        .map_err(Error::from)?;
    ok(LastRequest { request })
}

#[utoipa::path(
    get,
    path = "/tickets",
    tag = "reads",
    params(Project),
    responses(
        (status = 200, description = "The workspace's tickets, done ones included", body = Vec<TableTicket>),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn tickets(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let table = table_json(&call.deps.db(), &project, true, call.now())?;
    ok(table.subjects)
}

/// A ticket's history read: its slug in the path.
#[derive(Debug, Deserialize)]
struct TicketSlug {
    slug: String,
}

/// The window of a history read.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct HistoryQuery {
    /// The cursor an earlier page named (`next_before`): the entries older than it; none reads the newest.
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    before: Option<String>,
    /// Entries this page holds, at most 200
    #[serde(
        default = "default_history_page",
        deserialize_with = "extract::int::<_, 1, 200>"
    )]
    #[param(minimum = 1, maximum = 200, default = 50)]
    limit: i64,
}

fn default_history_page() -> i64 {
    crate::store::history::PAGE_DEFAULT
}

#[utoipa::path(
    get,
    path = "/tickets/{slug}/history",
    tag = "reads",
    params(("slug" = String, Path, min_length = 1), Project, HistoryQuery),
    responses(
        (status = 200, description = "A page of the ticket's history, newest first; `next_before` reads the older page and is absent at the first entry", body = crate::store::history::HistoryPage),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error)
    )
)]
async fn ticket_history(
    call: Call,
    Query(Project { project }): Query<Project>,
    Query(q): Query<HistoryQuery>,
    Path(TicketSlug { slug }): Path<TicketSlug>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    crate::store::tickets::record_of(&db, &project, &slug)?;
    ok(crate::store::history::page(
        &db,
        &project,
        &slug,
        q.before.as_deref(),
        q.limit,
    )?)
}

#[utoipa::path(
    get,
    path = "/todos",
    tag = "reads",
    params(TodoFilters, PageQuery),
    responses(
        (status = 200, description = "One page of the filters, with the totals and the counts its headers read", body = schema::TodosPage),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "there is no such workspace", body = schema::Error),
        (status = 409, description = "a session of another workspace than vigie.home's asks: the inbox belongs to the home workspace's sessions", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todos(
    call: Call,
    Query(filters): Query<TodoFilters>,
    Query(q): Query<PageQuery>,
) -> Result<Reply, ApiError> {
    forward::inbox_reader(&call)?;
    forward::workspace(&call, &filters.project)?;
    let (limit, offset) = (q.limit.to_string(), q.offset.to_string());
    let mut query = vigie_filters(&filters);
    if let Some(sort) = &q.sort {
        query.push(("sort", sort));
    }
    query.extend([("limit", limit.as_str()), ("offset", offset.as_str())]);
    if let Some(cursor) = &q.cursor {
        query.push(("cursor", cursor));
    }
    let request = Request {
        query: &query,
        ..Request::get("/todos")
    };
    // A Vigie older than 0.2 has no `next_cursor`: its page is the last one, as the contract says with null.
    forward::send_as(&call, request, true)
        .await?
        .reply::<schema::TodosPage>()
}

/// A todos read's filters as Vigie takes them, the workspace as the `viewer` whose ticket slugs `subjects` holds.
fn vigie_filters(filters: &TodoFilters) -> Vec<(&'static str, &str)> {
    let given = [
        ("band", &filters.band),
        ("age", &filters.age),
        ("source", &filters.source),
        ("level", &filters.level),
        ("state", &filters.state),
        ("commitment", &filters.commitment),
        ("q", &filters.q),
    ];
    let mut query: Vec<(&'static str, &str)> = given
        .into_iter()
        .filter_map(|(name, value)| value.as_deref().map(|value| (name, value)))
        .collect();
    query.push(("viewer", &filters.project));
    query
}

#[utoipa::path(
    get,
    path = "/todos/ids",
    tag = "reads",
    params(TodoFilters),
    responses(
        (status = 200, description = "Every todo the filters match, on every page, by id: what a bulk action over all of them acts on", body = schema::TodoMatches),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "there is no such workspace", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_ids(call: Call, Query(q): Query<TodoFilters>) -> Result<Reply, ApiError> {
    forward::workspace(&call, &q.project)?;
    let query = vigie_filters(&q);
    let request = Request {
        query: &query,
        ..Request::get("/todos/ids")
    };
    forward::send_as(&call, request, false)
        .await?
        .reply::<schema::TodoMatches>()
}

#[utoipa::path(
    get,
    path = "/todos/{id}",
    tag = "reads",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The todo and its follow-ups", body = schema::TodoListed),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(TodoId { id }): Path<TodoId>,
) -> Result<Reply, ApiError> {
    forward::workspace(&call, &project)?;
    let path = format!("/todos/{}", encode_uri_component(&id));
    let query = [("viewer", project.as_str())];
    let request = Request {
        query: &query,
        ..Request::get(&path)
    };
    forward::send_as(&call, request, true)
        .await?
        .reply::<schema::TodoListed>()
}

#[utoipa::path(
    get,
    path = "/workspaces",
    tag = "reads",
    responses(
        (status = 200, description = "Every workspace this host records, by key, with its name when it has one", body = Vec<WorkspaceListing>),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn workspaces(call: Call) -> Result<Reply, ApiError> {
    ok(list_workspaces(&call.deps.db())?)
}

#[utoipa::path(
    get,
    path = "/snapshot",
    tag = "reads",
    params(Project),
    responses(
        (status = 200, description = "The panel's read, plus the subscription usage block", body = Snapshot),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn snapshot_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    ok(snapshot(&call.deps, &project).await?)
}

#[utoipa::path(
    get,
    path = "/usage/status",
    tag = "reads",
    params(Project),
    responses(
        (status = 200, description = "The subscription usage as Mimic's status line reads it: Mimic's own `/status`, or no status when Mimic does not answer", body = UsageStatus),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn usage_status(call: Call, Query(_): Query<Project>) -> Result<Reply, ApiError> {
    // The workspace stays a required query, as the contract says, though Mimic's answer is the host's.
    ok(usage_json(&call.deps).await?)
}

/// `GET /usage/status`'s answer, which the change stream's `usage` topic fingerprints.
pub(crate) async fn usage_json(deps: &ApiDeps) -> Result<UsageStatus, ApiError> {
    let reader = status_reader(deps);
    Ok(reader.read(to_ms(deps.now())).await)
}

#[utoipa::path(
    get,
    path = "/agent-counts",
    tag = "reads",
    params(Project),
    responses(
        (status = 200, description = "Every workspace's sessions, how many of their omp agents run, and how many subagents those agents run now (omp's agent mesh; null when it cannot say)", body = AgentCounts),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn agent_counts(call: Call, Query(_): Query<Project>) -> Result<Reply, ApiError> {
    // The workspace stays a required query, as the usage status's, though the counts are the host's.
    ok(agent_counts_json(&call.deps).await?)
}

/// Mimic as the settings page's card and PR 5's change stream read it.
pub(crate) async fn mimic_state(
    deps: &ApiDeps,
    checked_at_ms: f64,
) -> Result<crate::mimic::state::MimicState, Error> {
    let reader = mimic_reader(deps);
    Ok(crate::mimic::state::read(&deps.env, reader.as_ref(), checked_at_ms).await)
}

/// The Models page's Mimic card: where Mimic is, whether it answers with its key, what it serves.
#[utoipa::path(
    get,
    path = "/mimic",
    tag = "reads",
    params(Project),
    responses(
        (status = 200, description = "Mimic's address, whether it answers with its key, the models it lists, and its own flags", body = MimicState),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn mimic(call: Call, Query(_): Query<Project>) -> Result<Reply, ApiError> {
    // The workspace stays a required query, as for the usage status, though Mimic is the host's.
    ok(mimic_state(&call.deps, to_ms(call.now())).await?)
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/status",
    tag = "reads",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The session as its host reports it now", body = SessionStatusView),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session, or overlordd runs no child for it", body = schema::Error)
    )
)]
async fn status(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    ok(session_status(&call.deps, &id, project.as_deref()).await?)
}
