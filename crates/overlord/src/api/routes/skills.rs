//! Skills as Settings shows them: what a session loads (`GET /skills`: every skill omp lists, turned off ones included,
//! with where each comes from) and skills turned on and off (`POST /skills/enabled`). Adding a skill is omp's own:
//! `npx skills add` into `~/.agents/skills`, `omp plugin marketplace`, `omp skill install`. Sessions started afterwards
//! see a change.

use std::sync::Arc;

use overlord_core::exec::Exec;
use overlord_core::{Env, Error, RealExec};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::{audited, read};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::{skill_source_entries, skill_sources};

/// What the skill routes run omp through, instead of the real thing.
#[derive(Debug, Default, Clone)]
pub struct SkillsSeams {
    pub exec: Option<Arc<dyn Exec>>,
}

impl SkillsSeams {
    pub fn exec(&self, env: &Env) -> Arc<dyn Exec> {
        self.exec
            .clone()
            .unwrap_or_else(|| Arc::new(RealExec::new(env.clone())))
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(skills_read)))
        .routes(audited("skill.enable", Target::Body(names_of)).on(routes!(skills_enabled)))
        .routes(read().on(routes!(skills_dropped_read)))
        .routes(
            audited("skill.dropped.dismiss", Target::Fixed("all"))
                .on(routes!(skills_dropped_dismiss)),
        )
}

/// The audit row's target: the body's `names`, comma-separated.
fn names_of(body: &[u8]) -> String {
    serde_json::from_slice::<schema::SkillsEnabled>(body)
        .map_or_default(|body| body.names.join(","))
}

/// The skills a session loads and the marketplace and cross-agent-folder skills it does not (enabled: false), each with where it comes from
#[utoipa::path(
    get,
    path = "/skills",
    tag = "settings",
    responses(
        (status = 200, description = "Each skill by name", body = schema::Skills),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "omp cannot be run", body = schema::Error)
    )
)]
async fn skills_read(call: Call) -> Result<Reply, ApiError> {
    let env = call.deps.env.clone();
    let exec = call.deps.seams.skills.exec(&env);
    let skills = tokio::task::spawn_blocking(move || skill_sources::states(&env, exec.as_ref()))
        .await
        .map_err(Error::internal)??;
    ok(schema::Skills {
        skills: skills
            .into_iter()
            .map(|s| schema::Skill {
                name: s.name,
                description: s.description,
                source: s.source,
                enabled: s.enabled,
            })
            .collect(),
    })
}

/// Turn skills on or off for the sessions started from now on, through omp's own disabledExtensions (skill:<name>) of Overlord's agent dir; a turned-off skill stays listed with enabled: false
#[utoipa::path(
    post,
    path = "/skills/enabled",
    tag = "settings",
    request_body(content = schema::SkillsEnabled),
    responses(
        (status = 200, description = "The skills are on or off", body = schema::SkillsEnabled),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "omp lists no skill of one of the names", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or refused: no name, or omp cannot be run", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn skills_enabled(
    call: Call,
    Json(body): Json<schema::SkillsEnabled>,
) -> Result<Reply, ApiError> {
    call.user_only(
        "only the user's signed-in panel turns skills on or off: Settings → Integrations → Skills",
    )?;
    let env = call.deps.env.clone();
    let exec = call.deps.seams.skills.exec(&env);
    let schema::SkillsEnabled { names, enabled } = body;
    let set = names.clone();
    tokio::task::spawn_blocking(move || {
        skill_sources::set_enabled(&env, exec.as_ref(), &set, enabled)
    })
    .await
    .map_err(Error::internal)??;
    ok(schema::SkillsEnabled { names, enabled })
}

/// The role skill entries (`@<source>`, `-@<source>`) the boot migration dropped because their source is unknown, until dismissed
#[utoipa::path(
    get,
    path = "/skills/dropped-entries",
    tag = "settings",
    responses(
        (status = 200, description = "Each dropped entry with its workspace and role setting", body = schema::DroppedSkillEntries),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn skills_dropped_read(call: Call) -> Result<Reply, ApiError> {
    let deps = Arc::clone(&call.deps);
    let dropped = tokio::task::spawn_blocking(move || skill_source_entries::dropped(&deps.db()))
        .await
        .map_err(Error::internal)??;
    ok(schema::DroppedSkillEntries {
        entries: dropped
            .into_iter()
            .map(|d| schema::DroppedSkillEntry {
                workspace: d.workspace,
                setting: d.setting,
                entry: d.entry,
            })
            .collect(),
    })
}

/// Forget every dropped skill entry, once the person has seen the warning
#[utoipa::path(
    delete,
    path = "/skills/dropped-entries",
    tag = "settings",
    responses(
        (status = 200, description = "No dropped entry is listed any more", body = schema::DroppedSkillEntries),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn skills_dropped_dismiss(call: Call) -> Result<Reply, ApiError> {
    let deps = Arc::clone(&call.deps);
    tokio::task::spawn_blocking(move || skill_source_entries::dismiss_dropped(&deps.db()))
        .await
        .map_err(Error::internal)??;
    ok(schema::DroppedSkillEntries {
        entries: Vec::new(),
    })
}
