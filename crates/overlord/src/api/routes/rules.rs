//! The session rules every brief is built from, as Settings → Prompts → Rules shows them: the repo's, amended or added by
//! this workspace. The same functions as the `rule` verbs (`swarm::rule_store`, `swarm::rebrief::rebrief_after`): a write
//! rewrites every brief and re-sends it to the sessions holding a ticket. A session never reaches these routes (the gate
//! admits its verbs alone): the main session amends a rule through `rule_set`, the user here.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::template::Values;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{Params, param};
use crate::api::schema::{self, Project};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok};
use crate::store::workspaces::assert_workspace;
use crate::swarm::brief_notice::brief_version;
use crate::swarm::rebrief::{RebriefOut, rebrief_after};
use crate::swarm::rule_store::{
    RULES_PROMPT, RuleState, SetRule, clear_rule, rule_states, rule_values, set_rule,
};

/// A rule's path.
#[derive(Debug, serde::Deserialize)]
struct RuleId {
    id: String,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(rules_read)))
        .routes(read().on(routes!(rule_read)))
        .routes(audited("rule.set", Target::Params(rule_target)).on(routes!(rule_set)))
        .routes(audited("rule.clear", Target::Params(rule_target)).on(routes!(rule_clear)))
}

fn rule_target(params: Params<'_>) -> String {
    param(params, "id").to_owned()
}

fn api_rule(r: &RuleState, values: &Values) -> Result<schema::Rule, Error> {
    Ok(schema::Rule {
        id: r.id.clone(),
        prompt: RULES_PROMPT.to_owned(),
        file: r.file.clone(),
        added: r.added(),
        amended: r.amended(),
        base_moved: r.base_moved,
        text: r.rendered(values)?,
        template: r.template().to_owned(),
        repo: r.repo.clone(),
    })
}

/// The workspace's rule `id`, rendered; 404 when it has none.
fn one_rule(call: &Call, key: &str, id: &str) -> Result<schema::Rule, Error> {
    let db = call.deps.db();
    let rule = rule_states(&db, key)?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| Error::NotFound(format!("`{id}` is no rule of this workspace")))?;
    api_rule(&rule, &rule_values(&db, key)?)
}

fn rebriefed(out: RebriefOut) -> schema::Rebriefed {
    schema::Rebriefed {
        changed: out.changed,
        rebriefed: out.rebriefed,
        pending: out.pending,
        pane_gone: out.pane_gone.into_iter().map(|p| p.name).collect(),
        version: out.version,
    }
}

#[utoipa::path(
    get,
    path = "/rules",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "Every session rule of the brief in the order a session reads them (an added rule after the repo's, before the footer): the repo's, this workspace's amendments over them and the rules it added, each rendered as a session reads it", body = schema::Rules),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace, or a rule does not render", body = schema::Error)
    )
)]
async fn rules_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let deps = Arc::clone(&call.deps);
    let rules = tokio::task::spawn_blocking(move || -> Result<schema::Rules, Error> {
        let db = deps.db();
        assert_workspace(&db, &project)?;
        let values = rule_values(&db, &project)?;
        Ok(schema::Rules {
            rules: rule_states(&db, &project)?
                .iter()
                .map(|r| api_rule(r, &values))
                .collect::<Result<_, _>>()?,
            version: brief_version(&db, &project)?,
        })
    })
    .await
    .map_err(Error::internal)??;
    ok(rules)
}

#[utoipa::path(
    get,
    path = "/rules/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The rule, rendered as a session reads it", body = schema::Rule),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "The workspace has no rule of this id", body = schema::Error),
        (status = 409, description = "No such workspace, or the rule does not render", body = schema::Error)
    )
)]
async fn rule_read(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RuleId { id }): Path<RuleId>,
) -> Result<Reply, ApiError> {
    assert_workspace(&call.deps.db(), &project)?;
    ok(one_rule(&call, &project, &id)?)
}

#[utoipa::path(
    put,
    path = "/rules/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::RuleBody),
    responses(
        (status = 200, description = "The rule as this workspace now has it; every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::RuleWritten),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Refused: no such workspace, an id that is no rule (unless `new`), `new` on an id the repo has, a bad id, empty text, text carrying `<rule>` tags, a template naming a placeholder the brief does not fill, or an id another part of a stack reading the worker's already gives a rule", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn rule_set(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RuleId { id }): Path<RuleId>,
    Json(body): Json<schema::RuleBody>,
) -> Result<Reply, ApiError> {
    assert_workspace(&call.deps.db(), &project)?;
    let now = call.now();
    let (_, out) = rebrief_after(&call.deps.swarm, &project, |db| {
        set_rule(
            db,
            &project,
            &SetRule {
                id: &id,
                text: &body.text,
                added: body.new,
                now,
                by: "user",
            },
        )
    })
    .await?;
    let answer = schema::RuleWritten {
        rule: one_rule(&call, &project, &id)?,
        briefs: rebriefed(out),
    };
    Ok(ok(answer)?.detail(format!("{} bytes", body.text.len())))
}

#[utoipa::path(
    delete,
    path = "/rules/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The amendment is dropped: a repo rule reads the repo's text again, an added rule is gone; every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::RuleCleared),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn rule_clear(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RuleId { id }): Path<RuleId>,
) -> Result<Reply, ApiError> {
    assert_workspace(&call.deps.db(), &project)?;
    let now = call.now();
    let (cleared, out) = rebrief_after(&call.deps.swarm, &project, |db| {
        clear_rule(db, &project, &id, "user", now)
    })
    .await?;
    ok(schema::RuleCleared {
        cleared,
        briefs: rebriefed(out),
    })
}
