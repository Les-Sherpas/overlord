//! The panel's actions as API operations: the sessions list, a ticket's lifecycle keys and
//! menu, a todo's triage actions, an alert's dismissal, the processing queue. Each calls the
//! db or swarm function its CLI verb calls, never the verb (whose gate reads the process's own identity), and gates on
//! the principal: a session is the user and passes what their panel passed; the bearer passes what the CLI lets a caller with
//! no workspace identity do.
//!
//! Light ticket model: `POST /tickets/{slug}/pause` and `/start` are not ported (a ticket has no state to pause or
//! start); `deallocate` answers the store's [`Ticket`](crate::store::tickets::Ticket); `investigate` writes its status
//! line into the new ticket's body (a ticket has no status); `/processes` names a session's head ticket (its oldest
//! open one).

mod alerts;
mod cells;
mod followups;
mod pins;
mod processes;
mod projects;
mod ticket_from_message;
mod tickets;
mod todos;

use std::sync::Arc;

use axum::Extension;
use overlord_core::exec::Exec;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error, RealExec};
use serde::Deserialize;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use crate::api::ApiDeps;
use crate::api::extract::Query;
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Params, Reply, Shared, Target, ok, param};
use crate::api::reads::session_summaries;
use crate::api::schema::{self, Project};

pub(crate) use pins::pin_set_done;
pub(crate) use processes::{Processes, processes_view};

/// Whether a footprint analysis of a repository runs now.
pub type FootprintRunning = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// What this group may be handed instead of its production default.
#[derive(Clone, Default)]
pub struct PanelSeams {
    /// The footprint runner's view of its running analyses; `None` reads none running.
    pub footprint_running: Option<FootprintRunning>,
    /// What a ticket started from a message runs its git and gh reads through; `None` runs the real ones.
    pub exec: Option<Arc<dyn Exec>>,
}

impl PanelSeams {
    pub fn exec(&self, env: &Env) -> Arc<dyn Exec> {
        self.exec
            .clone()
            .unwrap_or_else(|| Arc::new(RealExec::new(env.clone())))
    }
}

impl std::fmt::Debug for PanelSeams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelSeams")
            .field("footprint_running", &self.footprint_running.is_some())
            .field("exec", &self.exec.is_some())
            .finish()
    }
}

/// A store's refusal (an unknown slug or id) as a 404.
fn not_found(e: Error) -> Error {
    match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    }
}

/// A todo's, a follow-up's, a pin's or an alert's path.
#[derive(Debug, Deserialize)]
struct IdPath {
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

pub fn router() -> OpenApiRouter<Shared> {
    let processes = Extension(Processes::default());
    OpenApiRouter::new()
        .routes(read().on(routes!(sessions)))
        .routes(
            audited("ticket.deallocate", Target::Param("slug"))
                .on(routes!(tickets::ticket_deallocate)),
        )
        .routes(audited("ticket.delete", Target::Param("slug")).on(routes!(tickets::ticket_delete)))
        .routes(audited("ticket.aside", Target::Param("slug")).on(routes!(tickets::ticket_aside)))
        .routes(
            audited("ticket.project", Target::Param("slug")).on(routes!(tickets::ticket_project)),
        )
        .routes(
            audited("project.rename", Target::Param("key")).on(routes!(projects::project_rename)),
        )
        .routes(
            audited("tickets.from_message", Target::Param("id"))
                .on(routes!(ticket_from_message::ticket_from_message)),
        )
        .routes(audited("todo.state", Target::Params(todo_target)).on(routes!(todos::todo_state)))
        .routes(audited("todo.level", Target::Params(todo_target)).on(routes!(todos::todo_level)))
        .routes(
            audited("todo.postpone", Target::Params(todo_target)).on(routes!(todos::todo_postpone)),
        )
        .routes(audited("todo.undo", Target::Params(todo_target)).on(routes!(todos::todo_undo)))
        .routes(audited("todo.send", Target::Fixed("todo")).on(routes!(todos::todo_send)))
        .routes(audited("todo.bulk", Target::Fixed("todos")).on(routes!(todos::todos_bulk)))
        .routes(
            audited("todo.investigate", Target::Params(todo_target))
                .on(routes!(todos::todo_investigate)),
        )
        .routes(
            audited("todo.hand-off", Target::Params(todo_target)).on(routes!(todos::todo_hand_off)),
        )
        .routes(audited("todo.seen", Target::Fixed("todos")).on(routes!(todos::todos_seen)))
        .routes(
            audited("followup.draft", Target::Params(followup_target))
                .on(routes!(followups::followup_draft)),
        )
        .routes(
            audited("followup.send", Target::Params(followup_target))
                .on(routes!(followups::followup_send)),
        )
        .routes(
            audited("followup.accept", Target::Params(followup_target))
                .on(routes!(followups::followup_accept)),
        )
        .routes(
            audited("followup.lookup", Target::Params(followup_target))
                .on(routes!(followups::followup_lookup)),
        )
        .routes(
            audited("followup.apply", Target::Params(followup_target))
                .on(routes!(followups::followup_apply)),
        )
        .routes(
            audited("followup.dismiss", Target::Params(followup_target))
                .on(routes!(followups::followup_dismiss)),
        )
        .routes(audited("pin.done", Target::Params(pin_target)).on(routes!(pins::pin_mark_done)))
        .routes(
            audited("pin.undone", Target::Params(pin_target)).on(routes!(pins::pin_mark_undone)),
        )
        .routes(
            audited("alert.dismiss", Target::Params(alert_target))
                .on(routes!(alerts::alert_dismiss)),
        )
        .routes(read().on(routes!(processes::processes_read).layer(processes.clone())))
        .routes(
            audited("processes.cancel", Target::Param("id"))
                .on(routes!(processes::process_cancel).layer(processes.clone())),
        )
        .routes(
            audited("processes.untrack", Target::Param("id"))
                .on(routes!(processes::process_untrack).layer(processes.clone())),
        )
        .routes(
            audited("processes.force", Target::Param("id"))
                .on(routes!(processes::process_force).layer(processes)),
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
