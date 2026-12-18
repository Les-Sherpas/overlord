//! Ending a Blockers entry (a card or a task link, one `B<n>` sequence) from the web: the user's own hand, from the
//! entry's row. The main session ends any through `blocker_clear`; the sessions end theirs through `subject_block --clear`.

use overlord_core::Error;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, INT_MAX, Json, Path, Query};
use overlord_core::guard::Rule;

use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Params, Reply, Shared, Target, ok, param};
use crate::api::schema::{self, Project};
use crate::config::guard_rule_rows::write_guard_rule;
use crate::guard::rule_grants::{self, NewPass, RuleGrant, Scope, switch_id, switched_on};
use crate::idleness::records::{Clearer, clear_entry};
use crate::notice::{Notice, OVERLORD, tell};
use crate::store::blockers;
use crate::store::blockers::BlockerKind;
use crate::store::workspaces::assert_workspace;

/// A card's path: its row id (`B12` is 12).
#[derive(Debug, Deserialize)]
struct CardId {
    #[serde(deserialize_with = "extract::int::<_, 1, INT_MAX>")]
    id: i64,
}

/// What clearing answers: the entry's id (`B12`), as the snapshot names it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Cleared {
    pub id: String,
    pub cleared: schema::True,
}

fn card_target(params: Params<'_>) -> String {
    format!("blocker B{}", param(params, "id"))
}

/// The body of `POST /blockers/{id}/allow`: how far the refused session may go past the card's rule.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AllowBody {
    pub scope: AllowScope,
}

/// `once`: the refused call, one more time; `minutes`: the rule skipped for the session for 30 minutes; `session`: until
/// the session ends; `forever`: the rule's Settings switch off, for every session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AllowScope {
    Once,
    Minutes,
    Session,
    Forever,
}

/// What allowing answers: the card, and the pass given (null for `forever`, which switches the rule off instead).
#[derive(Debug, Serialize, ToSchema)]
pub struct Allowed {
    pub id: String,
    #[schema(required = true)]
    pub grant: Option<RuleGrant>,
    /// Whether the rule's Settings switch is on now.
    pub rule_on: bool,
}

/// A pass's path: its row id.
#[derive(Debug, Deserialize)]
struct GrantId {
    #[serde(deserialize_with = "extract::int::<_, 1, INT_MAX>")]
    id: i64,
}

/// What revoking a pass answers.
#[derive(Debug, Serialize, ToSchema)]
pub struct Revoked {
    pub id: i64,
    pub revoked: schema::True,
}

fn grant_target(params: Params<'_>) -> String {
    format!("guard grant {}", param(params, "id"))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("blocker.clear", Target::Params(card_target)).on(routes!(blocker_clear)))
        .routes(audited("blocker.allow", Target::Params(card_target)).on(routes!(blocker_allow)))
        .routes(read().on(routes!(guard_grants_list)))
        .routes(
            audited("guard-grant.revoke", Target::Params(grant_target))
                .on(routes!(guard_grant_revoke)),
        )
}

#[utoipa::path(
    post,
    path = "/blockers/{id}/clear",
    tag = "blockers",
    params(("id" = i64, Path, exclusive_minimum = 0), Project),
    responses(
        (status = 200, description = "The card or task link ended", body = Cleared),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace, card or task link", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel, or the entry already ended", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn blocker_clear(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(CardId { id }): Path<CardId>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel clears a card from its row")?;
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    let entry = clear_entry(&db, &key, id, Clearer::User, "user", "cleared", call.now())?;
    ok(Cleared {
        id: entry.id,
        cleared: schema::True,
    })
}

#[utoipa::path(
    post,
    path = "/blockers/{id}/allow",
    tag = "blockers",
    params(("id" = i64, Path, exclusive_minimum = 0), Project),
    request_body(content = AllowBody),
    responses(
        (status = 200, description = "The pass given, or the rule switched off; the refused session is told it may retry", body = Allowed),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace or card", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel, the card is no open rule card, or its rule refuses nothing", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn blocker_allow(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(CardId { id }): Path<CardId>,
    Json(body): Json<AllowBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel lets a session past a guard rule: its click is the approval")?;
    let now = call.now();
    let (allowed, session, told) = {
        let db = call.deps.db();
        assert_workspace(&db, &key)?;
        let row = blockers::get(&db, &key, id)?
            .ok_or_else(|| Error::NotFound(format!("no blocker B{id} in {key}")))?;
        let rule = match (row.kind, Rule::parse(&row.name)) {
            (BlockerKind::Rule, Some(rule)) if row.cleared_ts.is_none() => rule,
            _ => {
                return Err(Error::refused(format!("B{id} is no open refused-call card")).into());
            }
        };
        let call_text = row.target.clone().unwrap_or_default();
        let (grant, told) = match body.scope {
            AllowScope::Forever => {
                write_guard_rule(&db, &key, &switch_id(rule), "off", now)?;
                (
                    None,
                    format!(
                        "The user switched rule `{}` off in Settings: no session's guard checks it any more.",
                        rule.as_str()
                    ),
                )
            }
            scope => {
                let (scope, how) = match scope {
                    AllowScope::Once => (Scope::Once, "for that exact call, once".to_owned()),
                    AllowScope::Minutes => (
                        Scope::Minutes,
                        format!("for {} minutes", rule_grants::PASS_MINUTES),
                    ),
                    _ => (Scope::Session, "until this session ends".to_owned()),
                };
                let pass = NewPass {
                    rule,
                    scope,
                    call: &call_text,
                };
                let grant = rule_grants::grant(&db, &key, &row.raised_by, pass, "user", now)?;
                (
                    Some(grant),
                    format!("The user let you past rule `{}` {how}.", rule.as_str()),
                )
            }
        };
        (
            Allowed {
                id: format!("B{id}"),
                grant,
                rule_on: switched_on(&db, &key, rule)?,
            },
            row.raised_by,
            format!("{told} Retry the refused call: {call_text}"),
        )
    };
    let notice = Notice {
        tag: "guard",
        subject: "refused call allowed",
        from: OVERLORD,
        body: &told,
    };
    if let Err(e) = tell(call.deps.swarm.notify.as_ref(), &session, &notice).await {
        tracing::warn!(
            "B{id}: {session} could not be told its pass: {}",
            e.message()
        );
    }
    ok(allowed)
}

#[utoipa::path(
    get,
    path = "/guard-grants",
    tag = "blockers",
    params(Project),
    responses(
        (status = 200, description = "Every live pass past a guard rule, oldest first", body = Vec<RuleGrant>),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error)
    )
)]
async fn guard_grants_list(
    call: Call,
    Query(Project { project: key }): Query<Project>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    ok(rule_grants::live(&db, &key, None, call.now())?)
}

#[utoipa::path(
    post,
    path = "/guard-grants/{id}/revoke",
    tag = "blockers",
    params(("id" = i64, Path, exclusive_minimum = 0), Project),
    responses(
        (status = 200, description = "The pass ended", body = Revoked),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel, or the pass already ended", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn guard_grant_revoke(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(GrantId { id }): Path<GrantId>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel ends a pass past a guard rule")?;
    let db = call.deps.db();
    assert_workspace(&db, &key)?;
    if !rule_grants::revoke(&db, &key, id, call.now())? {
        return Err(Error::refused(format!("pass {id} has already ended")).into());
    }
    ok(Revoked {
        id,
        revoked: schema::True,
    })
}
