//! `/schedules`: the user's own schedules (`cron::user`), each firing dispatching a ticket, and `/schedules/explain`,
//! a schedule written in words read as cron (`cron::explain`). Every write is the user's panel's: a schedule added here
//! is the user's, enabled as the body says. System rows are refused (409): Settings → Schedules changes them.

use std::sync::Arc;

use overlord_core::{Error, RealExec};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema::{self, Project};
use crate::cron::explain::{CronExplain, explain as explain_text};
use crate::cron::scheduler::FireDeps;
use crate::cron::user::{
    self, Author, RepoLookup, ScheduleChange, ScheduleDraft, ScheduleRole, UserSchedule,
};
use crate::model::{Omp, OneShot};
use crate::session_files::session::SessionModel;
use crate::store::workspaces::assert_workspace;

/// What this group may be handed instead of its production default: the model `explain` asks.
#[derive(Debug, Default, Clone)]
pub struct SchedulesSeams {
    pub model: Option<Arc<dyn OneShot>>,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(schedules_list)))
        .routes(audited("schedule.add", Target::Fixed("schedule")).on(routes!(schedule_add)))
        .routes(audited("schedule.edit", Target::Param("name")).on(routes!(schedule_edit)))
        .routes(audited("schedule.remove", Target::Param("name")).on(routes!(schedule_remove)))
        .routes(audited("schedule.pause", Target::Param("name")).on(routes!(schedule_pause)))
        .routes(audited("schedule.resume", Target::Param("name")).on(routes!(schedule_resume)))
        .routes(audited("schedule.run", Target::Param("name")).on(routes!(schedule_run)))
        .routes(read().on(routes!(schedule_explain)))
}

/// The user's schedules and the roles one can dispatch to.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SchedulesList {
    pub schedules: Vec<UserSchedule>,
    pub roles: Vec<ScheduleRole>,
}

/// A schedule as the panel's form sends it.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UserScheduleInput {
    /// One line, at most 80 characters.
    #[serde(deserialize_with = "extract::text::<_, 1, 80>")]
    #[schema(min_length = 1, max_length = 80)]
    pub title: String,
    /// The schedule's id (`^[a-z0-9][a-z0-9-]{0,39}$`); absent or null: from the title. Ignored by an edit.
    #[serde(default)]
    pub name: Option<String>,
    /// The crontab expression, Europe/Paris, as `/schedules/explain` answered it.
    #[serde(deserialize_with = "extract::text::<_, 1, 500>")]
    #[schema(min_length = 1, max_length = 500)]
    pub schedule: String,
    /// The ticket role: `worker`, `documentalist` or a custom role of the workspace (`roles` of `GET /schedules`).
    pub profile: String,
    /// A legacy `provider/id[:effort]`; omitted or null with no `modelChoice`: the role's model at run time.
    #[serde(default)]
    pub model: Option<String>,
    /// The exact model and effort; an accompanying legacy `model` must label the same choice.
    #[serde(rename = "modelChoice", default, deserialize_with = "extract::present")]
    #[schema(nullable = false)]
    pub model_choice: Option<SessionModel>,
    /// What each run's ticket asks.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub prompt: String,
    /// The clone each run's ticket works in: a path, `owner/name` or a clone's name, as `dispatch --repo` takes it,
    /// stored as the clone's path; absent, null or empty: the workspace's repository (a `worker` schedule needs one).
    #[serde(default)]
    pub repo: Option<String>,
    pub enabled: bool,
}

impl UserScheduleInput {
    fn check_model_choice(&self) -> Result<(), Error> {
        if let (Some(selector), Some(choice)) = (&self.model, &self.model_choice)
            && *selector != choice.label()
        {
            return Err(Error::refused("model does not match modelChoice"));
        }
        Ok(())
    }
}

/// Text to read as a schedule.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CronExplainInput {
    #[serde(deserialize_with = "extract::text::<_, 1, 500>")]
    #[schema(min_length = 1, max_length = 500)]
    pub text: String,
}

/// A run fired now: the schedule and the job it queued.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRunNow {
    pub schedule: UserSchedule,
    pub job: String,
}

/// The schedule removed.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRemoved {
    pub removed: String,
}

#[derive(Debug, Deserialize)]
struct NamePath {
    name: String,
}

/// An unknown workspace is 404 here, as an unknown schedule is.
fn workspace(call: &Call, key: &str) -> Result<(), ApiError> {
    assert_workspace(&call.deps.db(), key).map_err(|e| match e {
        Error::Refused { message, .. } => Error::NotFound(message).into(),
        other => other.into(),
    })
}

const USER_ONLY: &str = "only the user's panel changes a schedule from the web";

#[utoipa::path(
    get,
    path = "/schedules",
    tag = "schedules",
    params(Project),
    responses(
        (status = 200, description = "The user's schedules by name, each with its newest runs, and the roles a schedule dispatches to", body = SchedulesList),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error)
    )
)]
async fn schedules_list(
    call: Call,
    Query(Project { project: key }): Query<Project>,
) -> Result<Reply, ApiError> {
    workspace(&call, &key)?;
    let schedules = user::list(&call.deps.db(), &key)?;
    let roles = user::roles(&call.deps.env, &call.deps.db, &key).await?;
    ok(SchedulesList { schedules, roles })
}

#[utoipa::path(
    post,
    path = "/schedules",
    tag = "schedules",
    params(Project),
    request_body(content = UserScheduleInput),
    responses(
        (status = 200, description = "The schedule added, enabled as the body says", body = UserSchedule),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: not the user's panel, a taken name, a bad cron or model, a repo that names no clone, a worker schedule with no repo in a workspace that names none", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_add(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<UserScheduleInput>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    workspace(&call, &key)?;
    body.check_model_choice()?;
    let draft = ScheduleDraft {
        title: body.title,
        name: body.name,
        schedule: body.schedule,
        profile: body.profile,
        model: body.model,
        prompt: body.prompt,
        repo: body.repo,
        enabled: body.enabled,
    };
    let exec = RealExec::new(call.deps.env.clone());
    let repos = RepoLookup {
        exec: &exec,
        env: &call.deps.env,
    };
    let added = user::add_with_model_choice(
        &call.deps.db,
        repos,
        &key,
        &draft,
        body.model_choice.as_ref(),
        &Author::User,
        call.now(),
    )
    .await?;
    ok(added)
}

#[utoipa::path(
    put,
    path = "/schedules/{name}",
    tag = "schedules",
    params(("name" = String, Path, min_length = 1), Project),
    request_body(content = UserScheduleInput),
    responses(
        (status = 200, description = "The schedule as changed (its name stays; the body's is ignored)", body = UserSchedule),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or schedule", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: not the user's panel, a system schedule, a bad cron or model, a repo that names no clone, a worker schedule with no repo in a workspace that names none", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_edit(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(NamePath { name }): Path<NamePath>,
    Json(body): Json<UserScheduleInput>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    workspace(&call, &key)?;
    body.check_model_choice()?;
    let change = ScheduleChange {
        title: Some(body.title),
        schedule: Some(body.schedule),
        profile: Some(body.profile),
        model: Some(body.model),
        prompt: Some(body.prompt),
        repo: Some(body.repo),
        enabled: Some(body.enabled),
    };
    let exec = RealExec::new(call.deps.env.clone());
    let repos = RepoLookup {
        exec: &exec,
        env: &call.deps.env,
    };
    let edited = user::edit_with_model_choice(
        &call.deps.db,
        repos,
        &key,
        &name,
        (&change, body.model_choice.as_ref()),
        &Author::User,
        call.now(),
    )
    .await?;
    ok(edited)
}

#[utoipa::path(
    delete,
    path = "/schedules/{name}",
    tag = "schedules",
    params(("name" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The schedule removed, with its runs", body = ScheduleRemoved),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or schedule", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: not the user's panel, a system schedule", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_remove(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(NamePath { name }): Path<NamePath>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    workspace(&call, &key)?;
    let removed = user::remove(&call.deps.db(), &key, &name)?;
    ok(ScheduleRemoved { removed })
}

#[utoipa::path(
    post,
    path = "/schedules/{name}/pause",
    tag = "schedules",
    params(("name" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The schedule, paused", body = UserSchedule),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or schedule", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: not the user's panel, a system schedule", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_pause(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(NamePath { name }): Path<NamePath>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    workspace(&call, &key)?;
    let paused = user::pause(&call.deps.db(), &key, &name, call.now())?;
    ok(paused)
}

#[utoipa::path(
    post,
    path = "/schedules/{name}/resume",
    tag = "schedules",
    params(("name" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The schedule, enabled: an agent's proposal is the user's from now on", body = UserSchedule),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or schedule", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: not the user's panel, a system schedule", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_resume(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(NamePath { name }): Path<NamePath>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    workspace(&call, &key)?;
    let resumed = user::resume(&call.deps.db(), &key, &name, &Author::User, call.now())?;
    ok(resumed)
}

#[utoipa::path(
    post,
    path = "/schedules/{name}/run",
    tag = "schedules",
    params(("name" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The run queued now, outside the schedule: its job dispatches the ticket", body = ScheduleRunNow),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or schedule", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words: not the user's panel, a system schedule, a paused one", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_run(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(NamePath { name }): Path<NamePath>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    workspace(&call, &key)?;
    let deps = FireDeps {
        clock: Arc::clone(&call.deps.clock),
    };
    let (schedule, job) = user::run_now(&call.deps.db, &key, &name, &Author::User, &deps).await?;
    ok(ScheduleRunNow { schedule, job })
}

#[utoipa::path(
    post,
    path = "/schedules/explain",
    tag = "schedules",
    params(Project),
    request_body(content = CronExplainInput),
    responses(
        (status = 200, description = "The text as a crontab expression (kept as is when it already is one, else read by the model), in words, with its next five runs", body = CronExplain),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "The text could not be read as a schedule, or the model's reading is no valid cron", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn schedule_explain(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<CronExplainInput>,
) -> Result<Reply, ApiError> {
    workspace(&call, &key)?;
    let model: Arc<dyn OneShot> = call
        .deps
        .seams
        .schedules
        .model
        .clone()
        .unwrap_or_else(|| Arc::new(Omp));
    let explained = explain_text(
        &call.deps.db,
        &key,
        &body.text,
        model.as_ref(),
        &call.deps.env,
        call.now(),
    )
    .await?;
    ok(explained)
}
