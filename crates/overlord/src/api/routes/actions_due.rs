//! `GET /actions-due`: the pull requests waiting on the user and the legacy list's lines, each marked probably done once
//! its link is merged or closed (`crate::actions_due`). It answers the last read at once and starts the next one when it
//! is stale; the `actions-due` change-stream topic says when a read finished.

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::actions_due::ActionsDueView;
use crate::actions_due::cache::ReadPlan;
use crate::actions_due::legacy::LEGACY_FILE;
use crate::api::extract::Query;
use crate::api::gate::read;
use crate::api::schema::{self, Project};
use crate::api::{ApiDeps, ApiError, Call, Reply, Shared, ok};
use crate::merge::policy::github_accounts;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(actions_due)))
}

/// The `gh` accounts of `project`'s `github.accounts`, each once, in their order.
fn plan(deps: &ApiDeps, project: &str) -> Result<ReadPlan, ApiError> {
    let mut accounts: Vec<String> = Vec::new();
    for (_, account) in github_accounts(&deps.db(), project)? {
        if !accounts.contains(&account) {
            accounts.push(account);
        }
    }
    Ok(ReadPlan {
        accounts,
        legacy_file: deps.env.home().join(LEGACY_FILE),
    })
}

/// `project`'s view as last read (keyed by its accounts); with `refresh`, a read starts when one is due.
pub(crate) fn actions_due_view(
    deps: &ApiDeps,
    project: &str,
    refresh: bool,
) -> Result<ActionsDueView, ApiError> {
    let plan = plan(deps, project)?;
    let view = deps.actions_due.view(&plan);
    if refresh {
        deps.actions_due.refresh_if_due(plan, deps.now());
    }
    Ok(view)
}

#[utoipa::path(
    get,
    path = "/actions-due",
    tag = "reads",
    params(Project),
    responses(
        (status = 200, description = "The open pull requests that ask the user for a review or are assigned to them, and the lines of the legacy list a-toi.md with the state of the pull request or issue each links to; the last GitHub read, a new one starting when it is stale", body = ActionsDueView),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn actions_due(call: Call, Query(query): Query<Project>) -> Result<Reply, ApiError> {
    ok(actions_due_view(&call.deps, &query.project, true)?)
}
