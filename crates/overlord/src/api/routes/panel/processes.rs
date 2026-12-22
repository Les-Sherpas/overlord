//! The processing queue: its read and the cancel, untrack and force keys of one entry.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use axum::Extension;
use overlord_core::clock::to_ms;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::{Error, RealExec};
use serde::{Deserialize, Serialize};

use super::state_dir;
use crate::api::ApiDeps;
use crate::api::extract::{self, Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, Project};
use crate::footprint::ranked_for::{DoorOptions, FootprintDoor, git_root_of};
use crate::processes::files::{
    Admit, QueuedRemoval, Untrack, processes_dir, queueing, read_heartbeat, remove_queued,
    write_admit, write_cancel, write_untrack,
};
use crate::processes::host::{alive, known_session};
use crate::processes::load::Ranked;
use crate::processes::measure::HostLoad;
use crate::processes::pass::{PassDeps, ProcessEntry, ProcessesView, RankRequest, process_view};
use crate::processes::pool::{Res, host_capacity};
use crate::store::tickets;
use crate::store::workspaces::assert_workspace;

/// A process's path.
#[derive(Debug, Deserialize)]
pub(super) struct ProcessPath {
    #[serde(deserialize_with = "extract::process_id")]
    id: String,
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
        let at = to_ms(now);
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
pub(super) async fn processes_read(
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
pub(super) async fn process_cancel(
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

#[derive(Serialize, utoipa::ToSchema)]
pub(super) struct RemovedQueuedProcess {
    ok: bool,
}

#[utoipa::path(
    post,
    path = "/processes/{id}/remove-queued",
    tag = "panel",
    params(("id" = String, Path, pattern = r"^[A-Za-z0-9._-]{1,128}$"), Project),
    responses(
        (status = 200, description = "Removed before admission; the command won't start", body = RemovedQueuedProcess),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such process is queued", body = schema::Error),
        (status = 409, description = "The workspace is unknown, a panel user session is required, the process is already admitted or is a standing service, or this runner does not support queued-only removal", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn process_remove_queued(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(ProcessPath { id }): Path<ProcessPath>,
) -> Result<Reply, ApiError> {
    assert_workspace(&call.deps.db(), &key)?;
    call.user_only(
        "only the user's panel removes a queued process; sessions abort their own requests",
    )?;
    let dir = processes_dir(state_dir(&call.deps)?.path());
    let process = id.clone();
    let removal = tokio::task::spawn_blocking(move || remove_queued(&dir, &process))
        .await
        .map_err(Error::internal)?
        .map_err(Error::internal)?;
    match removal {
        QueuedRemoval::Removed => ok(RemovedQueuedProcess { ok: true }),
        QueuedRemoval::Started => Err(Error::refused(
            "This process is not waiting in the queue. It was not stopped.",
        )
        .into()),
        QueuedRemoval::Unsupported => Err(Error::refused(
            "This runner does not support removal before admission. It was not stopped.",
        )
        .into()),
        QueuedRemoval::Gone => Err(Error::NotFound(format!("no process {id} is queued")).into()),
    }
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
pub(super) async fn process_untrack(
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
    let at = to_ms(call.now());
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
pub(super) async fn process_force(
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
    let at = to_ms(call.now());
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
    let process = id.clone();
    let admitted = tokio::task::spawn_blocking(move || write_admit(&dir, &process, &admit))
        .await
        .map_err(Error::internal)?
        .map_err(Error::internal)?;
    if !admitted {
        return Err(Error::refused(format!("{id} is no longer waiting")).into());
    }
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
