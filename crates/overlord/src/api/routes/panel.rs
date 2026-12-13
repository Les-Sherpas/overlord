//! The panel's actions as API operations: the sessions list, a ticket's lifecycle keys and
//! menu, a todo's triage actions, an alert's dismissal, the processing queue. Each calls the
//! db or swarm function its CLI verb calls, never the verb (whose gate reads the process's own identity), and gates on
//! the principal: a session is the user and passes what their panel passed; the bearer passes what the CLI lets a caller with
//! no workspace identity do.
//!
//! Light ticket model: `POST /tickets/{slug}/pause` and `/start` are not ported (a ticket has no state to pause or
//! start); `deallocate` answers the store's [`Ticket`](crate::store::tickets::Ticket); `investigate` writes its status
//! line into the new ticket's body (a ticket has no status); `/processes` names a session's head ticket (its oldest
//! open one) where TS named the first of its held (`assigned|blocked|paused`) tickets.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use axum::Extension;
use overlord_core::http::encode_uri_component;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::StateDir;
use overlord_core::{Error, RealExec};
use overlord_db::ids::{IdTable, require_id};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use crate::api::ApiDeps;
use crate::api::auth::audit::{AuditEntry, audit};
use crate::api::dismissals::{dismiss, forget_cleared};
use crate::api::extract::{self, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Params, Reply, Shared, Target, ok, param};
use crate::api::reads::session_summaries;
use crate::api::schema::{self, BulkAction, Project, wire_name};
use crate::footprint::ranked_for::{DoorOptions, FootprintDoor, git_root_of};
use crate::pins::{PinView, Store as Pins};
use crate::processes::files::{
    Admit, Untrack, processes_dir, queueing, read_heartbeat, write_admit, write_cancel,
    write_untrack,
};
use crate::processes::host::{alive, known_session};
use crate::processes::load::Ranked;
use crate::processes::measure::HostLoad;
use crate::processes::pass::{PassDeps, ProcessEntry, ProcessesView, RankRequest, process_view};
use crate::processes::pool::{Res, host_capacity};
use crate::store::tickets::{self, NewTicket, TicketRecord};
use crate::store::workspaces::assert_workspace;
use crate::swarm::alerts::current_alerts;
use crate::swarm::aside::{AsideRequest, aside};
use crate::vigie::client::{Request, Timeout};
use crate::vigie::forward::{self};
use crate::vigie::handoff::{HandoffOut, hand_off};

/// Whether a footprint analysis of a repository runs now (TS `deps.footprintRunning`).
pub type FootprintRunning = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// What this group may be handed instead of its production default.
#[derive(Clone, Default)]
pub struct PanelSeams {
    /// The footprint runner's view of its running analyses; `None` reads none running.
    pub footprint_running: Option<FootprintRunning>,
}

impl std::fmt::Debug for PanelSeams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelSeams")
            .field("footprint_running", &self.footprint_running.is_some())
            .finish()
    }
}

/// The status a todo's display cells are cut to, in cells.
const STATUS_CELLS: usize = 60;

/// One character's display cells, as Bun's `stringWidth` counts them: none for controls, combining marks and
/// zero-width characters, two for East Asian wide and fullwidth characters and emoji, one otherwise.
fn char_cells(c: char) -> usize {
    let u = u32::from(c);
    let zero = u < 0x20
        || (0x7F..=0x9F).contains(&u)
        || (0x300..=0x36F).contains(&u)
        || (0x483..=0x489).contains(&u)
        || (0x591..=0x5BD).contains(&u)
        || (0x610..=0x61A).contains(&u)
        || (0x64B..=0x65F).contains(&u)
        || (0x1AB0..=0x1AFF).contains(&u)
        || (0x1DC0..=0x1DFF).contains(&u)
        || (0x200B..=0x200F).contains(&u)
        || (0x2028..=0x202E).contains(&u)
        || (0x2060..=0x2064).contains(&u)
        || (0x20D0..=0x20FF).contains(&u)
        || (0xFE00..=0xFE0F).contains(&u)
        || (0xFE20..=0xFE2F).contains(&u)
        || u == 0xFEFF
        || (0xE0000..=0xE01EF).contains(&u);
    if zero {
        return 0;
    }
    let wide = (0x1100..=0x115F).contains(&u)
        || (0x231A..=0x231B).contains(&u)
        || (0x2329..=0x232A).contains(&u)
        || (0x23E9..=0x23EC).contains(&u)
        || (0x25FD..=0x25FE).contains(&u)
        || (0x2614..=0x2615).contains(&u)
        || (0x2648..=0x2653).contains(&u)
        || (0x26AA..=0x26AB).contains(&u)
        || (0x26BD..=0x26BE).contains(&u)
        || (0x26C4..=0x26C5).contains(&u)
        || (0x26F2..=0x26F5).contains(&u)
        || (0x2705..=0x2705).contains(&u)
        || (0x270A..=0x270B).contains(&u)
        || (0x274C..=0x274C).contains(&u)
        || (0x2753..=0x2757).contains(&u)
        || (0x2795..=0x2797).contains(&u)
        || (0x2B1B..=0x2B1C).contains(&u)
        || (0x2E80..=0x303E).contains(&u)
        || (0x3041..=0x33FF).contains(&u)
        || (0x3400..=0x4DBF).contains(&u)
        || (0x4E00..=0x9FFF).contains(&u)
        || (0xA000..=0xA4CF).contains(&u)
        || (0xA960..=0xA97F).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE10..=0xFE19).contains(&u)
        || (0xFE30..=0xFE6F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0xFFE0..=0xFFE6).contains(&u)
        || (0x1F004..=0x1F004).contains(&u)
        || (0x1F0CF..=0x1F0CF).contains(&u)
        || (0x1F18E..=0x1F18E).contains(&u)
        || (0x1F191..=0x1F19A).contains(&u)
        || (0x1F200..=0x1F251).contains(&u)
        || (0x1F300..=0x1F64F).contains(&u)
        || (0x1F680..=0x1F6FF).contains(&u)
        || (0x1F7E0..=0x1F7EB).contains(&u)
        || (0x1F90C..=0x1F9FF).contains(&u)
        || (0x1FA70..=0x1FAFF).contains(&u)
        || (0x20000..=0x3FFFD).contains(&u);
    if wide { 2 } else { 1 }
}

/// `text`'s display cells (Bun's `stringWidth`).
fn string_width(text: &str) -> usize {
    text.chars().map(char_cells).sum()
}

/// `text` cut to at most `cells` display cells, never splitting a character.
fn fit_cells(text: &str, cells: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        used += char_cells(c);
        if used > cells {
            break;
        }
        out.push(c);
    }
    out
}

/// TS turns a store's refusal (an unknown slug or id) into a 404.
fn not_found(e: Error) -> Error {
    match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    }
}

/// The ticket `slug` of workspace `key`; a slug it does not hold is 404.
fn subject_of(deps: &ApiDeps, key: &str, slug: &str) -> Result<TicketRecord, Error> {
    let db = deps.db();
    assert_workspace(&db, key)?;
    tickets::record_of(&db, key, slug).map_err(not_found)
}

/// Mark the pin `id` (or an old id of it) of workspace `key` done, or open it again when `undone`; an id it does not
/// hold is 404, a pin already in that state is the store's refusal.
pub(crate) fn pin_set_done(
    deps: &ApiDeps,
    key: &str,
    id: &str,
    now: f64,
    undone: bool,
) -> Result<PinView, Error> {
    let db = deps.db();
    assert_workspace(&db, key)?;
    let id = require_id(&db, IdTable::Pins, key, id, "pin").map_err(not_found)?;
    let pins = Pins::new(&db, key);
    if undone {
        pins.undone(&id, now)
    } else {
        pins.done(&id, now)
    }
}

/// A ticket's path.
#[derive(Debug, Deserialize)]
struct SlugPath {
    slug: String,
}

/// A todo's, a follow-up's, a pin's or an alert's path.
#[derive(Debug, Deserialize)]
struct IdPath {
    id: String,
}

/// A process's path.
#[derive(Debug, Deserialize)]
struct ProcessPath {
    #[serde(deserialize_with = "extract::process_id")]
    id: String,
}

fn todo_target(params: Params<'_>) -> String {
    format!("todo {}", param(params, "id"))
}

fn followup_target(params: Params<'_>) -> String {
    format!("followup {}", param(params, "id"))
}

fn pin_target(params: Params<'_>) -> String {
    format!("pin {}", param(params, "id"))
}

fn alert_target(params: Params<'_>) -> String {
    format!("alert {}", param(params, "id"))
}

fn state_dir(deps: &ApiDeps) -> Result<StateDir, Error> {
    StateDir::resolve(&deps.env)
}

/// The processing queue's reads, shared by its three routes: the host's capacity, read once (`sysctl` per read would
/// be the page's whole cost), and the footprint door, which reads the ranks overlordd's pass asked for (a page load
/// starts no analysis).
struct ProcessesState {
    capacity: OnceLock<Option<Res>>,
    door: FootprintDoor,
}

/// The heartbeat's count of sessions in a turn, a JS number, as the pool counts them.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the heartbeat's session count is a small non-negative integer; NaN reads 0"
)]
fn sessions_of(count: f64) -> u32 {
    count.max(0.0).min(f64::from(u32::MAX)).floor() as u32
}

impl ProcessesState {
    fn new(deps: &ApiDeps) -> ProcessesState {
        let clock = Arc::clone(&deps.clock);
        let running = deps
            .seams
            .panel
            .footprint_running
            .clone()
            .unwrap_or_else(|| Arc::new(|_: &str| false));
        ProcessesState {
            capacity: OnceLock::new(),
            door: FootprintDoor::new(DoorOptions {
                want: None,
                running,
                now: Arc::new(move || clock.now()),
                root_of: git_root_of(Arc::new(RealExec::new(deps.env.clone()))),
            }),
        }
    }

    /// The processes directory, and this Mac's queue as the next pass would see it.
    fn view(&self, deps: &ApiDeps) -> Result<(PathBuf, ProcessesView), Error> {
        let dir = processes_dir(state_dir(deps)?.path());
        let now = deps.now();
        let at = now * 1000.0;
        let capacity = *self.capacity.get_or_init(|| host_capacity(&deps.env));
        let db = deps.db();
        let known = |workspace: &str, session: &str| known_session(&db, workspace, session);
        let ranked_for =
            |request: RankRequest<'_>| -> Vec<Ranked> { self.door.ranked_for(&db, request) };
        let heartbeat = read_heartbeat(&dir);
        // What the runners see: a pass ran lately with the queue on.
        let enabled = queueing(&dir, at);
        let view = process_view(&PassDeps {
            dir: &dir,
            now_ms: at,
            capacity,
            enabled,
            sessions: heartbeat.as_ref().map_or(0, |h| sessions_of(h.sessions)),
            // The load overlordd's last pass admitted by, so the panel shows the numbers the queue goes by.
            host: heartbeat
                .filter(|_| enabled)
                .map_or(HostLoad::Unsampled, |h| h.host),
            known: &known,
            alive: &alive,
            kill: &|_| {},
            ticket_open: &|_, _| true,
            ranked_for: &ranked_for,
        });
        Ok((dir, view))
    }

    /// `entry` as the page draws it, with the ticket it holds.
    fn entry_view(
        &self,
        deps: &ApiDeps,
        entry: ProcessEntry,
        ticket: Option<schema::ProcessEntryTicket>,
    ) -> schema::ProcessEntry {
        let footprint = self.door.status_of(&deps.db(), &entry.cwd);
        schema::ProcessEntry {
            id: entry.id,
            session: entry.session,
            workspace: entry.workspace,
            ticket,
            command: entry.command,
            cwd: entry.cwd,
            load: entry.load,
            load_by: entry.load_by,
            footprint,
            running: entry.running,
            position: entry.position,
            since: entry.since,
            service: entry.service,
            untracked_by: entry.untracked_by,
        }
    }

    /// The entry `id`, running or queued; 404 when none is.
    fn find(&self, deps: &ApiDeps, id: &str) -> Result<(PathBuf, ProcessEntry), Error> {
        let (dir, view) = self.view(deps)?;
        let entry = view
            .entries
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| Error::NotFound(format!("no process {id} is running or queued")))?;
        Ok((dir, entry))
    }
}

/// A session's head ticket in `workspace`; none for none (or an unreadable workspace).
fn held_ticket(
    deps: &ApiDeps,
    workspace: &str,
    session: &str,
) -> Option<schema::ProcessEntryTicket> {
    tickets::open_of_session(&deps.db(), workspace, session)
        .ok()?
        .into_iter()
        .next()
        .map(|t| schema::ProcessEntryTicket {
            slug: t.slug,
            id: t.id,
            title: t.title,
        })
}

/// The processing queue's reads, built on its first request from the deps it answers with.
#[derive(Clone, Default)]
pub(crate) struct Processes(Arc<OnceLock<ProcessesState>>);

impl Processes {
    fn get(&self, deps: &ApiDeps) -> &ProcessesState {
        self.0.get_or_init(|| ProcessesState::new(deps))
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    let processes = Extension(Processes::default());
    OpenApiRouter::new()
        .routes(read().on(routes!(sessions)))
        .routes(audited("ticket.deallocate", Target::Param("slug")).on(routes!(ticket_deallocate)))
        .routes(audited("ticket.delete", Target::Param("slug")).on(routes!(ticket_delete)))
        .routes(audited("ticket.aside", Target::Param("slug")).on(routes!(ticket_aside)))
        .routes(audited("todo.state", Target::Params(todo_target)).on(routes!(todo_state)))
        .routes(audited("todo.level", Target::Params(todo_target)).on(routes!(todo_level)))
        .routes(audited("todo.postpone", Target::Params(todo_target)).on(routes!(todo_postpone)))
        .routes(audited("todo.undo", Target::Params(todo_target)).on(routes!(todo_undo)))
        .routes(audited("todo.send", Target::Fixed("todo")).on(routes!(todo_send)))
        .routes(audited("todo.bulk", Target::Fixed("todos")).on(routes!(todos_bulk)))
        .routes(
            audited("todo.investigate", Target::Params(todo_target)).on(routes!(todo_investigate)),
        )
        .routes(audited("todo.hand-off", Target::Params(todo_target)).on(routes!(todo_hand_off)))
        .routes(audited("todo.seen", Target::Fixed("todos")).on(routes!(todos_seen)))
        .routes(
            audited("followup.draft", Target::Params(followup_target)).on(routes!(followup_draft)),
        )
        .routes(
            audited("followup.send", Target::Params(followup_target)).on(routes!(followup_send)),
        )
        .routes(
            audited("followup.accept", Target::Params(followup_target))
                .on(routes!(followup_accept)),
        )
        .routes(
            audited("followup.lookup", Target::Params(followup_target))
                .on(routes!(followup_lookup)),
        )
        .routes(
            audited("followup.apply", Target::Params(followup_target)).on(routes!(followup_apply)),
        )
        .routes(
            audited("followup.dismiss", Target::Params(followup_target))
                .on(routes!(followup_dismiss)),
        )
        .routes(audited("pin.done", Target::Params(pin_target)).on(routes!(pin_mark_done)))
        .routes(audited("pin.undone", Target::Params(pin_target)).on(routes!(pin_mark_undone)))
        .routes(audited("alert.dismiss", Target::Params(alert_target)).on(routes!(alert_dismiss)))
        .routes(read().on(routes!(processes_read).layer(processes.clone())))
        .routes(
            audited("processes.cancel", Target::Param("id"))
                .on(routes!(process_cancel).layer(processes.clone())),
        )
        .routes(
            audited("processes.untrack", Target::Param("id"))
                .on(routes!(process_untrack).layer(processes.clone())),
        )
        .routes(
            audited("processes.force", Target::Param("id"))
                .on(routes!(process_force).layer(processes)),
        )
}

#[utoipa::path(
    get,
    path = "/sessions",
    tag = "panel",
    params(Project),
    responses(
        (status = 200, description = "The workspace's sessions, the main session first, then the workers and bare sessions, then the standing ones; a stopped one reads running false", body = schema::SessionSummaries),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn sessions(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    ok(session_summaries(&call.deps, &project, call.now()).await?)
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/deallocate",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The ticket is queued again, its session cleared", body = tickets::Ticket),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn ticket_deallocate(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    ok(tickets::unassign(
        &call.deps.db(),
        &key,
        &found.slug,
        call.deps.now(),
    )?)
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/delete",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The ticket and its state history are gone", body = tickets::TicketRemoved),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn ticket_delete(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    ok(tickets::remove_deallocating(
        &call.deps.db(),
        &key,
        &found.slug,
        call.deps.now(),
    )?)
}

#[utoipa::path(
    post,
    path = "/tickets/{slug}/aside",
    tag = "panel",
    params(("slug" = String, Path, min_length = 1), Project),
    request_body(content = schema::AsideBody),
    responses(
        (status = 200, description = "Steer went into the session as a steer; rename told the session by notice; close, pause and delete told the main session one `[panel]` line. A repeated click tells again", body = schema::AsideSent),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such ticket", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn ticket_aside(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(SlugPath { slug }): Path<SlugPath>,
    Json(body): Json<schema::AsideBody>,
) -> Result<Reply, ApiError> {
    let found = subject_of(&call.deps, &key, &slug)?;
    let action = wire_name(&body.action);
    let request = AsideRequest {
        key: &key,
        slug: &found.slug,
        action: &action,
        text: body.text.as_deref(),
    };
    let swarm = &call.deps.swarm;
    aside(
        &swarm.db,
        call.deps.rpc.as_ref(),
        swarm.notify.as_ref(),
        &request,
    )
    .await?;
    Ok(ok(schema::AsideSent { sent: schema::True })?.detail(action))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/state",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::TodoStateBody),
    responses(
        (status = 200, description = "The todo in its new state", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_state(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::TodoStateBody>,
) -> Result<Reply, ApiError> {
    let state = wire_name(&body.state);
    let sent = match &body.note {
        Some(note) => json!({ "state": state, "note": note }),
        None => json!({ "state": state }),
    };
    let reply = todo_forwarded(&call, &key, &id, "/state", Some(sent), Timeout::Mutation).await?;
    Ok(reply.detail(state))
}

/// the user's hand on a todo's level, as `overlord todo set-level`: journalled, so Undo takes it back. The audit's detail
/// says the move, `MEDIUM→HIGH`.
#[utoipa::path(
    post,
    path = "/todos/{id}/level",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::TodoLevelBody),
    responses(
        (status = 200, description = "The todo at its new level", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_level(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::TodoLevelBody>,
) -> Result<Reply, ApiError> {
    let level = wire_name(&body.level);
    let sent = json!({ "level": level });
    let reply = todo_forwarded(&call, &key, &id, "/level", Some(sent), Timeout::Mutation).await?;
    Ok(reply.detail(format!("→{level}")))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/postpone",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::PostponeBody),
    responses(
        (status = 200, description = "The todo, hidden until its window elapses", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_postpone(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::PostponeBody>,
) -> Result<Reply, ApiError> {
    let window = wire_name(&body.window);
    let sent = json!({ "window": window });
    let reply =
        todo_forwarded(&call, &key, &id, "/postpone", Some(sent), Timeout::Mutation).await?;
    Ok(reply.detail(window))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/undo",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The todo back in its state before the last change", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_undo(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    todo_forwarded(&call, &key, &id, "/undo", None, Timeout::Mutation).await
}

/// The most ids a bulk hand-off takes: it waits on one notice per id. The other actions take 1000
/// (`schema::BulkBody`).
const BULK_HAND_OFF_MAX: usize = 20;

/// A bulk body's fields, each with the action it belongs to.
fn check_bulk(body: &schema::BulkBody) -> Result<(), ApiError> {
    let field = |action: BulkAction, name: &str, present: bool, field: &str| {
        if body.action == action && !present {
            Err(ApiError::Invalid(format!("action {name} needs {field}")))
        } else if body.action != action && present {
            Err(ApiError::Invalid(format!(
                "{field} goes with action {name} only"
            )))
        } else {
            Ok(())
        }
    };
    field(BulkAction::State, "state", body.state.is_some(), "state")?;
    if body.action != BulkAction::State && body.note.is_some() {
        return Err(ApiError::Invalid(
            "note goes with action state only".to_owned(),
        ));
    }
    field(BulkAction::Level, "level", body.level.is_some(), "level")?;
    field(
        BulkAction::Postpone,
        "postpone",
        body.window.is_some(),
        "window",
    )?;
    if body.action == BulkAction::HandOff && body.ids.len() > BULK_HAND_OFF_MAX {
        return Err(ApiError::Invalid(format!(
            "hand-off takes at most {BULK_HAND_OFF_MAX} ids per call, got {}",
            body.ids.len()
        )));
    }
    Ok(())
}

/// One id's outcome as the audit holds it: its id, whether it was done, the refusal's status (0 when done), and the
/// audit row's detail.
struct Done {
    id: String,
    ok: bool,
    status: u64,
    detail: String,
}

/// The refusal of a Vigie answer that does not fit its type.
fn fits_not(why: &serde_json::Error) -> Error {
    Error::refused(format!("Vigie answered what does not fit: {why}"))
}

/// A bulk hand-off: each id handed to the main session here, a refused one not stopping the others. The answer is the one
/// Vigie's bulk gives: per id, the to-do as it is now or the status and words of the refusal.
async fn bulk_hand_off(call: &Call, key: &str, ids: &[String]) -> Vec<(schema::BulkResult, Done)> {
    let caller = crate::vigie::forward::caller_of(call);
    let swarm = &call.deps.swarm;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        let done = async {
            let out = hand_off(
                &call.deps.env,
                &caller,
                &swarm.db,
                swarm.notify.as_ref(),
                key,
                id,
                call.now(),
            )
            .await?;
            let todo = crate::vigie::verbs::todo(&call.deps.env, &caller, key, &out.todo).await?;
            let todo: schema::Todo = serde_json::from_value(todo).map_err(|why| fits_not(&why))?;
            Ok::<_, Error>((
                schema::BulkResult::Done {
                    id: id.clone(),
                    ok: schema::True,
                    todo,
                },
                Done {
                    id: id.clone(),
                    ok: true,
                    status: 0,
                    detail: out.todo,
                },
            ))
        }
        .await;
        results.push(match done {
            Ok(done) => done,
            Err(e) => {
                let e = ApiError::from(e);
                let (status, error) = (e.status().as_u16(), e.message().to_owned());
                (
                    schema::BulkResult::Refused {
                        id: id.clone(),
                        ok: schema::False,
                        status,
                        error: error.clone(),
                    },
                    Done {
                        id: id.clone(),
                        ok: false,
                        status: u64::from(status),
                        detail: error,
                    },
                )
            }
        });
    }
    results
}

/// The audit detail a forwarded bulk id's own route writes: the state, `→LEVEL`, the window, the id of a hand-off.
fn bulk_detail(body: &schema::BulkBody, id: &str) -> String {
    match body.action {
        BulkAction::State => body.state.as_ref().map_or_default(wire_name),
        BulkAction::Level => format!("→{}", body.level.as_ref().map_or_default(wire_name)),
        BulkAction::Postpone => body.window.as_ref().map_or_default(wire_name),
        BulkAction::HandOff => id.to_owned(),
        BulkAction::Undo => String::new(),
    }
}

/// `body` as Vigie takes it.
fn bulk_sent(body: &schema::BulkBody) -> Value {
    let mut sent = serde_json::Map::new();
    sent.insert("action".into(), json!(wire_name(&body.action)));
    sent.insert("ids".into(), json!(body.ids));
    if let Some(state) = &body.state {
        sent.insert("state".into(), json!(wire_name(state)));
    }
    if let Some(note) = &body.note {
        sent.insert("note".into(), json!(note));
    }
    if let Some(level) = &body.level {
        sent.insert("level".into(), json!(wire_name(level)));
    }
    if let Some(window) = &body.window {
        sent.insert("window".into(), json!(wire_name(window)));
    }
    Value::Object(sent)
}

/// One audit row per id, as the id's own route would have written it: its verb, `todo <id>`, `ok`, or `refused` (`error`
/// for a crash) with the words of the refusal.
fn bulk_audit(call: &Call, action: &str, results: &[Done]) {
    let db = call.deps.db();
    for Done {
        id,
        ok,
        status,
        detail,
    } in results
    {
        audit(
            &db,
            &AuditEntry {
                subject: Some(call.subject()),
                verb: format!("todo.{action}"),
                target: Some(format!("todo {id}")),
                ip: call.ip.clone(),
                outcome: match (*ok, *status) {
                    (true, _) => "ok",
                    (false, 500..) => "error",
                    (false, _) => "refused",
                },
                detail: Some(detail.clone()),
            },
            call.now(),
        );
    }
}

/// One action over several todos at once, for the panel's selection: one call spends one token of the session's action
/// buckets where one call per todo would spend one each. Each id is audited as its own route would audit it, and
/// answered in `ids` order: the todo as it is now, or the status and words its own route would have answered.
#[utoipa::path(
    post,
    path = "/todos/bulk",
    tag = "panel",
    params(Project),
    request_body(content = schema::BulkBody),
    responses(
        (status = 200, description = "Each id's outcome, in ids order: the todo as it is now, or the status and words its own route would have answered", body = schema::BulkResults),
        (status = 400, description = "A bad action, a field that does not go with it, or more ids than the action takes", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todos_bulk(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::BulkBody>,
) -> Result<Reply, ApiError> {
    check_bulk(&body)?;
    forward::workspace(&call, &key)?;
    let action = wire_name(&body.action);
    if body.action == BulkAction::HandOff {
        let (results, done): (Vec<_>, Vec<_>) = bulk_hand_off(&call, &key, &body.ids)
            .await
            .into_iter()
            .unzip();
        bulk_audit(&call, &action, &done);
        return Ok(ok(schema::BulkResults { results })?.unaudited(true));
    }
    let query = [("viewer", key.as_str())];
    let request = Request {
        query: &query,
        body: Some(bulk_sent(&body).to_string()),
        ..Request::new("POST", "/todos/bulk", Timeout::Bulk)
    };
    let forwarded = forward::send_as(&call, request, true).await?;
    if !forwarded.ok() {
        // A refusal of the whole call keeps the route's own `todo.bulk` row.
        return forwarded.into_reply();
    }
    let answer: schema::BulkResults = forwarded.answer()?;
    let done: Vec<Done> = answer
        .results
        .iter()
        .map(|result| match result {
            schema::BulkResult::Done { id, .. } => Done {
                id: id.clone(),
                ok: true,
                status: 0,
                detail: bulk_detail(&body, id),
            },
            schema::BulkResult::Refused {
                id, status, error, ..
            } => Done {
                id: id.clone(),
                ok: false,
                status: u64::from(*status),
                detail: error.clone(),
            },
        })
        .collect();
    bulk_audit(&call, &action, &done);
    // An answer without per-id results keeps the route's own `todo.bulk` row.
    let unaudited = !done.is_empty();
    Ok(ok(answer)?.unaudited(unaudited))
}

#[utoipa::path(
    post,
    path = "/todos/send",
    tag = "panel",
    params(Project),
    request_body(content = schema::TodoSendBody),
    responses(
        (status = 200, description = "The new todo, recorded from the panel", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_send(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::TodoSendBody>,
) -> Result<Reply, ApiError> {
    forward::workspace(&call, &key)?;
    let sent = json!({
        "title": body.title,
        "text": body.text,
        "source": "panel",
        "recorded_by": "panel",
    });
    let query = [("viewer", key.as_str())];
    let request = Request {
        query: &query,
        body: Some(sent.to_string()),
        ..Request::new("POST", "/todos", Timeout::Mutation)
    };
    let forwarded = forward::send_as(&call, request, true).await?;
    if !forwarded.ok() {
        return forwarded.into_reply();
    }
    let todo: schema::Todo = forwarded.answer()?;
    let id = todo.id.clone();
    Ok(ok(todo)?.detail(id))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/investigate",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "A ticket investigate-<id> opened on the todo, and the todo in progress", body = schema::Investigating),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer; or the ticket was opened and Vigie did not move the todo (the text says so: set it in progress by hand)", body = schema::Error)
    )
)]
async fn todo_investigate(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    investigate(&call, &key, &id).await
}

/// The ticket's status text: the todo's id and its text cut to the status line.
fn investigate_status(id: &str, text: &str) -> String {
    let short = if string_width(text) > STATUS_CELLS {
        format!("{}…", fit_cells(text, STATUS_CELLS))
    } else {
        text.to_owned()
    };
    format!("investigate: {id} — {short}")
}

/// `POST /api/todos/{id}/investigate` (§4.4): the to-do is read from Vigie (404 and every
/// other refusal pass through); the ticket `investigate-<id>` is opened here, a refusal leaving the to-do untouched;
/// then Vigie sets the to-do in progress. A failure of the last step after the first is the 503 that says the ticket is
/// open and the to-do was not moved.
async fn investigate(call: &Call, key: &str, id: &str) -> Result<Reply, ApiError> {
    forward::workspace(call, key)?;
    let path = format!("/todos/{}", encode_uri_component(id));
    let query = [("viewer", key)];
    let read = Request {
        query: &query,
        ..Request::get(&path)
    };
    let read = forward::send_as(call, read, true).await?;
    if !read.ok() {
        return read.into_reply();
    }
    let found: schema::Todo = read.answer()?;
    let (todo_id, todo_text) = (found.id, found.text);
    let slug = format!("investigate-{todo_id}");
    {
        let db = call.deps.db();
        tickets::add(
            &db,
            key,
            &NewTicket {
                slug: &slug,
                title: &todo_text,
                body: &investigate_status(&todo_id, &todo_text),
                ..NewTicket::default()
            },
            call.now(),
        )?;
    }
    let path = format!("/todos/{}/investigate", encode_uri_component(&todo_id));
    let request = Request {
        body: Some(json!({ "workspace": key, "slug": slug }).to_string()),
        ..Request::new("POST", &path, Timeout::Mutation)
    };
    let moved = match forward::send_as(call, request, true).await {
        Ok(answer) if answer.ok() => {
            return answer
                .reply::<schema::Investigating>()
                .map(|reply| reply.detail(slug));
        }
        Ok(answer) => crate::vigie::verbs::failure(&answer).message().to_owned(),
        Err(e) => e.message().to_owned(),
    };
    Err(Error::Unavailable(format!(
        "ticket {slug} opened, todo not moved: {moved}; set it in progress by hand"
    ))
    .into())
}

#[utoipa::path(
    post,
    path = "/todos/{id}/hand-off",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "One notice to the main session, from the user, with the whole finding, then the todo in progress; an undo does not recall the notice, and a hand-off run again after a failed state write tells her again", body = HandoffOut),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Overlord did not take the notice; or Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todo_hand_off(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    forward::workspace(&call, &key)?;
    let swarm = &call.deps.swarm;
    let out = hand_off(
        &call.deps.env,
        &crate::vigie::forward::caller_of(&call),
        &swarm.db,
        swarm.notify.as_ref(),
        &key,
        &id,
        call.now(),
    )
    .await?;
    let id = out.todo.clone();
    Ok(ok(out)?.detail(id))
}

#[utoipa::path(
    post,
    path = "/todos/seen",
    tag = "panel",
    params(Project),
    request_body(content = schema::SeenBody),
    responses(
        (status = 200, description = "How many of the todos were marked seen", body = schema::Seen),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn todos_seen(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::SeenBody>,
) -> Result<Reply, ApiError> {
    // Only the user's own panel ever marked a todo seen: no CLI verb does, so no session marks one for them.
    call.user_only("only the user's panel marks a todo seen: no CLI verb does")?;
    forward::workspace(&call, &key)?;
    let request = Request {
        body: Some(json!({ "ids": body.ids }).to_string()),
        ..Request::new("POST", "/todos/seen", Timeout::Mutation)
    };
    forward::send_as(&call, request, false)
        .await?
        .reply::<schema::Seen>()
}

/// A todo's action forwarded to `POST /v1/todos/<id><tail>` once the workspace is known, the workspace as the viewer
/// whose ticket slugs the answer's `subjects` holds; `tickets` removed.
async fn todo_forwarded(
    call: &Call,
    key: &str,
    id: &str,
    tail: &str,
    body: Option<Value>,
    timeout: Timeout,
) -> Result<Reply, ApiError> {
    forward::workspace(call, key)?;
    let path = format!("/todos/{}{tail}", encode_uri_component(id));
    let query = [("viewer", key)];
    let request = Request {
        query: &query,
        body: body.map(|body| body.to_string()),
        ..Request::new("POST", &path, timeout)
    };
    forward::send_as(call, request, true)
        .await?
        .reply::<schema::Todo>()
}

/// What a follow-up's action passes its `overlord todo` verb besides the follow-up.
#[derive(Default)]
struct FollowupArgs {
    answer: Option<String>,
    body: Option<String>,
    comment: Option<String>,
    notify: bool,
}

/// A follow-up's action, as the user.
async fn followup<T: DeserializeOwned + crate::api::http::Answer>(
    call: &Call,
    key: &str,
    id: String,
    verb: &str,
    extra: FollowupArgs,
) -> Result<Reply, ApiError> {
    // Only the user answers in their name or changes their calendar, and only from their panel.
    call.user_only("only the user's panel carries out a todo's follow-up")?;
    followup_forwarded::<T>(call, key, id, verb, extra).await
}

/// A follow-up's action forwarded to `POST /v1/followups/<id>/<action>` (the verb without its `followup-`), its
/// answer, body, comment and notify flag as Vigie's body; drafting, sending and accepting wait on the model.
async fn followup_forwarded<T: DeserializeOwned + crate::api::http::Answer>(
    call: &Call,
    key: &str,
    id: String,
    verb: &str,
    extra: FollowupArgs,
) -> Result<Reply, ApiError> {
    forward::workspace(call, key)?;
    let action = verb.strip_prefix("followup-").unwrap_or(verb);
    let mut body = serde_json::Map::new();
    if let Some(answer) = extra.answer {
        body.insert("answer".into(), json!(answer));
    }
    if let Some(text) = extra.body {
        body.insert("body".into(), json!(text));
    }
    if let Some(comment) = extra.comment {
        body.insert("comment".into(), json!(comment));
    }
    if extra.notify {
        body.insert("notify".into(), json!(true));
    }
    // A draft, and the acknowledgement an accept sends, are written in the user's voice: Overlord pushes it, so Vigie
    // needs no access to Overlord's settings.
    if matches!(action, "draft" | "accept") {
        body.insert(
            "voice".into(),
            json!(crate::prompts::voice::text(&call.deps.db())?),
        );
    }
    let timeout = if matches!(action, "draft" | "send" | "accept") {
        Timeout::Model
    } else {
        Timeout::Mutation
    };
    let path = format!("/followups/{}/{action}", encode_uri_component(&id));
    let request = Request {
        body: matches!(action, "draft" | "send" | "apply" | "accept")
            .then(|| Value::Object(body).to_string()),
        ..Request::new("POST", &path, timeout)
    };
    let forwarded = forward::send_as(call, request, true).await?;
    Ok(forwarded.reply::<T>()?.detail(id))
}

#[utoipa::path(
    post,
    path = "/followups/{id}/draft",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    request_body(content = schema::FollowupAnswerBody),
    responses(
        (status = 200, description = "The follow-up holding the user's drafted answer, in the user's voice; nothing is sent", body = schema::FollowupDraft),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Mimic, a channel or an MCP server does not answer; or Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn followup_draft(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::FollowupAnswerBody>,
) -> Result<Reply, ApiError> {
    let args = FollowupArgs {
        answer: Some(wire_name(&body.answer)),
        comment: body.comment,
        ..FollowupArgs::default()
    };
    followup::<schema::FollowupDraft>(&call, &key, id, "followup-draft", args).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/send",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    request_body(content = schema::FollowupSendBody),
    responses(
        (status = 200, description = "The answer sent on the message's channel (or copied, with why), and the todo closed: done, or cancelled for a refused commitment", body = schema::FollowupAnswered),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Mimic, a channel or an MCP server does not answer; or Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn followup_send(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::FollowupSendBody>,
) -> Result<Reply, ApiError> {
    let args = FollowupArgs {
        answer: Some(wire_name(&body.answer)),
        body: Some(body.body),
        ..FollowupArgs::default()
    };
    followup::<schema::FollowupAnswered>(&call, &key, id, "followup-send", args).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/accept",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    responses(
        (status = 200, description = "the user's short acknowledgement sent on the message's channel (or copied, with why), the todo in progress and flagged committed", body = schema::FollowupAnswered),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Mimic, a channel or an MCP server does not answer; or Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn followup_accept(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    followup::<schema::FollowupAnswered>(
        &call,
        &key,
        id,
        "followup-accept",
        FollowupArgs::default(),
    )
    .await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/lookup",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    responses(
        (status = 200, description = "The follow-up, its order to find the event queued", body = schema::Followup),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn followup_lookup(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    followup::<schema::Followup>(&call, &key, id, "followup-lookup", FollowupArgs::default()).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/apply",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    request_body(content = schema::FollowupApplyBody),
    responses(
        (status = 200, description = "The follow-up, its order to make the change the user confirmed queued", body = schema::Followup),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn followup_apply(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::FollowupApplyBody>,
) -> Result<Reply, ApiError> {
    let args = FollowupArgs {
        notify: body.notify == Some(true),
        ..FollowupArgs::default()
    };
    followup::<schema::Followup>(&call, &key, id, "followup-apply", args).await
}

#[utoipa::path(
    post,
    path = "/followups/{id}/dismiss",
    tag = "panel",
    params(("id" = String, Path, description = "the follow-up's id", min_length = 1), Project),
    responses(
        (status = 200, description = "The follow-up, set aside", body = schema::Followup),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not the user's panel session, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such follow-up", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn followup_dismiss(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    followup::<schema::Followup>(&call, &key, id, "followup-dismiss", FollowupArgs::default()).await
}

#[utoipa::path(
    post,
    path = "/pins/{id}/done",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The pin, marked done", body = PinView),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or pin", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn pin_mark_done(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    // The main session marks its own done from the CLI; from the web, only the user's panel does.
    call.user_only("only the user's panel marks a pin done from the web")?;
    ok(pin_set_done(&call.deps, &key, &id, call.now(), false)?)
}

#[utoipa::path(
    post,
    path = "/pins/{id}/undone",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The pin, open again with its condition and expiry", body = PinView),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or pin", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn pin_mark_undone(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's panel brings a pin back from the web")?;
    ok(pin_set_done(&call.deps, &key, &id, call.now(), true)?)
}

#[utoipa::path(
    post,
    path = "/alerts/{id}/dismiss",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The alert stays hidden until it clears", body = schema::Dismissed),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn alert_dismiss(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    // The panel writes its own dismissals: no CLI verb does.
    call.user_only("only the user's panel dismisses an alert: no CLI verb does")?;
    assert_workspace(&call.deps.db(), &key)?;
    let dir = state_dir(&call.deps)?;
    dismiss(&dir, &key, &id)?;
    let live: BTreeSet<String> = current_alerts(&call.deps.swarm, &key, call.now(), false)
        .await?
        .into_iter()
        .map(|alert| alert.key)
        .collect();
    forget_cleared(&dir, &key, &live);
    ok(schema::Dismissed {
        id,
        dismissed: schema::True,
    })
}

#[utoipa::path(
    get,
    path = "/processes",
    tag = "panel",
    params(Project),
    responses(
        (status = 200, description = "This Mac's processing queue, every workspace's: the pool, then running processes and the queue in admission order", body = schema::ProcessesView),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn processes_read(
    call: Call,
    Extension(processes): Extension<Processes>,
    Query(Project { project: key }): Query<Project>,
) -> Result<Reply, ApiError> {
    ok(processes_view(&call.deps, &processes, &key)?)
}

/// This Mac's queue as `GET /processes` answers it, which the change stream's `processes` topic fingerprints (with a
/// `Processes` of its own).
pub(crate) fn processes_view(
    deps: &ApiDeps,
    processes: &Processes,
    key: &str,
) -> Result<schema::ProcessesView, ApiError> {
    let state = processes.get(deps);
    assert_workspace(&deps.db(), key)?;
    let (_, view) = state.view(deps)?;
    let entries = view
        .entries
        .into_iter()
        .map(|e| {
            // Each session's open ticket: its head.
            let ticket = e
                .session
                .as_deref()
                .and_then(|session| held_ticket(deps, &e.workspace, session));
            state.entry_view(deps, e, ticket)
        })
        .collect();
    Ok(schema::ProcessesView {
        enabled: view.enabled,
        sessions: view.sessions,
        cpu: view.cpu,
        ram: view.ram,
        entries,
        held: view.held,
        source: view.source,
    })
}

#[utoipa::path(
    post,
    path = "/processes/{id}/cancel",
    tag = "panel",
    params(("id" = String, Path, pattern = r"^[A-Za-z0-9._-]{1,128}$"), Project),
    responses(
        (status = 200, description = "The process, told to stop: it leaves the queue once its runner sees it", body = schema::ProcessEntry),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such process", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn process_cancel(
    call: Call,
    Extension(processes): Extension<Processes>,
    Query(Project { project: key }): Query<Project>,
    Path(ProcessPath { id }): Path<ProcessPath>,
) -> Result<Reply, ApiError> {
    let state = processes.get(&call.deps);
    assert_workspace(&call.deps.db(), &key)?;
    call.user_only(
        "only the user's panel cancels a process: a session stops its own by aborting run_process",
    )?;
    let (dir, entry) = state.find(&call.deps, &id)?;
    write_cancel(&dir, &id).map_err(Error::internal)?;
    ok(state.entry_view(&call.deps, entry, None))
}

#[utoipa::path(
    post,
    path = "/processes/{id}/untrack",
    tag = "panel",
    params(("id" = String, Path, pattern = r"^[A-Za-z0-9._-]{1,128}$"), Project),
    responses(
        (status = 200, description = "The process, no longer counted against the pool: a running one keeps running freed of its slot, a queued one is admitted at once without a price", body = schema::ProcessEntry),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such process", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn process_untrack(
    call: Call,
    Extension(processes): Extension<Processes>,
    Query(Project { project: key }): Query<Project>,
    Path(ProcessPath { id }): Path<ProcessPath>,
) -> Result<Reply, ApiError> {
    let state = processes.get(&call.deps);
    assert_workspace(&call.deps.db(), &key)?;
    call.user_only(
        "only the user's panel untracks a process: a session's own processes stay its own",
    )?;
    let (dir, entry) = state.find(&call.deps, &id)?;
    // Stop counting it, without killing it: a running process keeps running freed of its slot, a queued one is
    // admitted at once without a price. The loop's next pass applies the change.
    let at = call.now() * 1000.0;
    write_untrack(
        &dir,
        &id,
        &Untrack {
            at,
            by: USER_PRINCIPAL.to_owned(),
        },
    )
    .map_err(Error::internal)?;
    ok(state.entry_view(
        &call.deps,
        ProcessEntry {
            untracked_by: Some(USER_PRINCIPAL.to_owned()),
            ..entry
        },
        None,
    ))
}

#[utoipa::path(
    post,
    path = "/processes/{id}/force",
    tag = "panel",
    params(("id" = String, Path, pattern = r"^[A-Za-z0-9._-]{1,128}$"), Project),
    responses(
        (status = 200, description = "The process, admitted now over the pool's budget and ahead of the queue: the pool charges it, so the rows behind it wait for that room too", body = schema::ProcessEntry),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such process", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn process_force(
    call: Call,
    Extension(processes): Extension<Processes>,
    Query(Project { project: key }): Query<Project>,
    Path(ProcessPath { id }): Path<ProcessPath>,
) -> Result<Reply, ApiError> {
    let state = processes.get(&call.deps);
    assert_workspace(&call.deps.db(), &key)?;
    call.user_only("only the user's panel forces a process past the queue: no CLI verb does")?;
    let (dir, entry) = state.find(&call.deps, &id)?;
    if entry.running {
        return Err(Error::refused(format!("{id} runs already")).into());
    }
    let at = call.now() * 1000.0;
    let admit = Admit {
        at,
        by: entry.load_by.as_ref().map(|by| Ranked {
            name: by.name.clone(),
            load: entry.load,
            why: by.why.clone(),
            file: by.file.clone(),
        }),
        load: entry.load,
    };
    write_admit(&dir, &id, &admit).map_err(Error::internal)?;
    ok(state.entry_view(
        &call.deps,
        ProcessEntry {
            position: 0,
            running: true,
            since: at,
            ..entry
        },
        None,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::{fit_cells, string_width};

    #[test]
    fn cells_count_wide_characters_twice_and_never_split_one() {
        assert_eq!(string_width("abc"), 3);
        assert_eq!(string_width("日本"), 4);
        assert_eq!(string_width("e\u{301}"), 1);
        assert_eq!(fit_cells("日本語", 5), "日本");
        assert_eq!(fit_cells(&"a".repeat(70), 60), "a".repeat(60));
    }
}
