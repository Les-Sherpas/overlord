//! The reads a close condition (`idleness::probes`) makes through the public API: one ticket, one merge slot, one pull
//! request, one tag, whether a secret is set, one node, a session's latest turn. All GET, all in one workspace
//! (`?project=`); a thing that does not exist is a 404 whose words name it, which a condition script reads as "names
//! nothing that exists". A condition's token (`store::tokens`) reaches these and the other public reads only
//! (`api::session_reads::condition_read_allowed`).

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::{PrChecks, PrState};
use overlord_core::json::repr;
use overlord_core::time::iso;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, INT_MAX, Path, Query};
use crate::api::gate::read;
use crate::api::http::{ApiError, Call, Reply, Shared, ok};
use crate::api::schema::{self, Project};
use crate::idleness::readers::{ChecksVerdict, commit_checks};
use crate::merge::attach::repo_auth;
use crate::merge::gh::call_with;
use crate::merge::slots::slot_of_no;
use crate::node::registry::{self, NodeState};
use crate::secrets::self_service::registry_secret;
use crate::secrets::{Scope, SecretStore};
use crate::session_files::entry::{as_entry, entry_ts, message_of, tail_lines};
use crate::store::sessions::find_session;
use crate::store::tickets::record_of;

/// What the pull-request and tag reads run `gh` through, instead of the real thing.
#[derive(Debug, Default, Clone)]
pub struct ConditionsSeams {
    pub exec: Option<Arc<dyn Exec>>,
}

impl ConditionsSeams {
    fn exec(&self, env: &overlord_core::Env) -> Arc<dyn Exec> {
        self.exec
            .clone()
            .unwrap_or_else(|| Arc::new(overlord_core::RealExec::new(env.clone())))
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(ticket)))
        .routes(read().on(routes!(slot)))
        .routes(read().on(routes!(pull)))
        .routes(read().on(routes!(tag)))
        .routes(read().on(routes!(credential)))
        .routes(read().on(routes!(node)))
        .routes(read().on(routes!(session_turn)))
}

#[derive(Debug, Deserialize)]
struct Slug {
    slug: String,
}

#[derive(Debug, Deserialize)]
struct SlotNo {
    #[serde(deserialize_with = "extract::int::<_, 1, INT_MAX>")]
    number: i64,
}

#[derive(Debug, Deserialize)]
struct SecretPath {
    scope: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct NodeName {
    name: String,
}

/// `GET /pulls`'s query.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct PullQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    /// `https://github.com/<owner>/<name>/pull/<number>`.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    url: String,
}

/// `GET /tags`'s query.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct TagQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    /// `<owner>/<name>`.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    repo: String,
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    tag: String,
}

/// One ticket: whether it is open and when it closed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionTicket {
    pub slug: String,
    pub open: bool,
    /// RFC 3339; null while open.
    #[schema(required = true)]
    pub closed: Option<String>,
    #[schema(required = true)]
    pub session: Option<String>,
}

/// One merge slot, by its order number.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionSlot {
    pub number: i64,
    pub repo: String,
    /// The slot's stored state word: ordered, preparing, ready, called, merged, expired or cancelled.
    pub state: String,
    /// The branch its ticket works on; null when the ticket records none.
    #[schema(required = true)]
    pub branch: Option<String>,
    /// The branch it lands on.
    pub base: String,
    #[schema(required = true)]
    pub pr: Option<i64>,
    #[schema(required = true)]
    pub head: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConditionPullState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConditionPullChecks {
    Passed,
    Failed,
    Pending,
    None,
}

/// One pull request as GitHub has it now.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionPull {
    pub url: String,
    pub state: ConditionPullState,
    pub head: String,
    #[schema(required = true)]
    pub merge_commit: Option<String>,
    pub checks: ConditionPullChecks,
    /// The failing check's name while `checks` is `failed`.
    pub failed: Vec<String>,
}

/// One tag of a repository.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionTag {
    pub repo: String,
    pub tag: String,
    pub exists: bool,
    /// The commit the tag points at.
    #[schema(required = true)]
    pub sha: Option<String>,
}

/// Whether an overlord secret is set: never its value.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionCredential {
    pub scope: String,
    pub name: String,
    pub exists: bool,
}

/// One node as the central knows it.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionNode {
    pub name: String,
    pub enrolled: bool,
    pub online: bool,
    /// The release its last hello named.
    #[schema(required = true)]
    pub version: Option<String>,
}

/// When a session's latest turn started.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConditionSessionTurn {
    pub name: String,
    /// `working`, `asking`, `idle`, `running` (its host does not say whether it works) or `stopped`; null when
    /// overlordd runs no child for it.
    #[schema(required = true)]
    pub status: Option<String>,
    /// RFC 3339: the newest user message in the tail of its session file; null when the tail holds none.
    #[schema(required = true)]
    pub turn_started: Option<String>,
    #[schema(required = true)]
    pub turn_started_ts: Option<f64>,
}

/// A refusal of a read of a thing that is not there is a 404.
fn missing(e: Error) -> Error {
    match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    }
}

#[utoipa::path(
    get,
    path = "/ticket-states/{slug}",
    tag = "conditions",
    params(("slug" = String, Path), Project),
    responses(
        (status = 200, description = "The ticket", body = ConditionTicket),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "No such ticket in the workspace", body = schema::Error)
    )
)]
async fn ticket(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(Slug { slug }): Path<Slug>,
) -> Result<Reply, ApiError> {
    let record = record_of(&call.deps.db(), &project, &slug).map_err(missing)?;
    ok(ConditionTicket {
        slug: record.slug.clone(),
        open: record.is_open(),
        closed: iso(record.closed_ts),
        session: record.session.clone(),
    })
}

#[utoipa::path(
    get,
    path = "/merge/slots/{number}",
    tag = "conditions",
    params(("number" = i64, Path, exclusive_minimum = 0), Project),
    responses(
        (status = 200, description = "The merge slot", body = ConditionSlot),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "No such slot in the workspace", body = schema::Error)
    )
)]
async fn slot(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SlotNo { number }): Path<SlotNo>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    let slot = slot_of_no(&db, &project, number)?
        .ok_or_else(|| Error::NotFound(format!("no merge slot #{number} in {project}")))?;
    let branch = record_of(&db, &project, &slot.slug)
        .ok()
        .and_then(|t| t.branch);
    ok(ConditionSlot {
        number,
        repo: slot.repo.clone(),
        state: slot.state.as_str().to_owned(),
        branch,
        base: slot.base.clone(),
        pr: slot.pr,
        head: Some(slot.head_sha.clone()).filter(|h| !h.is_empty()),
    })
}

/// `(owner/name, number)` of a pull request URL.
fn pull_url(url: &str) -> Option<(String, u64)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, name, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    (pull == "pull" && parts.next().is_none() && plain(owner) && plain(name))
        .then(|| number.parse().ok())
        .flatten()
        .map(|n| (format!("{owner}/{name}"), n))
}

fn gh_gone(e: &Error) -> bool {
    let text = e.message().to_lowercase();
    text.contains("could not resolve") || text.contains("not found") || text.contains("404")
}

#[utoipa::path(
    get,
    path = "/pulls",
    tag = "conditions",
    params(PullQuery),
    responses(
        (status = 200, description = "The pull request as GitHub has it now, read as overlordd reads its own", body = ConditionPull),
        (status = 400, description = "The query does not fit, or the url is not a GitHub pull request", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "GitHub has no such pull request", body = schema::Error)
    )
)]
async fn pull(
    call: Call,
    Query(PullQuery { project, url }): Query<PullQuery>,
) -> Result<Reply, ApiError> {
    let url = url.trim().to_owned();
    let Some((repo, _)) = pull_url(&url) else {
        return Err(ApiError::Invalid(format!(
            "{} is not https://github.com/<owner>/<name>/pull/<number>",
            repr(&url)
        )));
    };
    let s = &call.deps.swarm;
    let exec = call.deps.seams.conditions.exec(&call.deps.env);
    let pr = s.github.url_pr(&exec, &url).await.map_err(|e| {
        if gh_gone(&e) {
            Error::NotFound(format!("GitHub has no pull request {url}"))
        } else {
            e
        }
    })?;
    let (mut state, mut merge_commit) = (pr.state, pr.merge_sha.clone());
    if state == PrState::Closed {
        let trains = crate::merge::train::merged_in_train_commits(&call.deps.db(), &project)?;
        if let Some(commit) = trains.get(&url.to_lowercase()) {
            state = PrState::Merged;
            merge_commit = Some(commit.clone());
        }
    }
    let head = pr.head_sha.clone().unwrap_or_default();
    let mut failed = Vec::new();
    if pr.checks == PrChecks::Fail && !head.is_empty() {
        let auth = repo_auth(&s.db, &exec, &s.github, &project, &repo).await?;
        if let Ok(ChecksVerdict::Failed(name)) =
            commit_checks(exec.as_ref(), auth.env(), &repo, &head).await
        {
            failed.push(name);
        }
    }
    ok(ConditionPull {
        url,
        state: match state {
            PrState::Open => ConditionPullState::Open,
            PrState::Merged => ConditionPullState::Merged,
            PrState::Closed => ConditionPullState::Closed,
        },
        head,
        merge_commit,
        checks: match pr.checks {
            PrChecks::Pass => ConditionPullChecks::Passed,
            PrChecks::Fail => ConditionPullChecks::Failed,
            PrChecks::Pending => ConditionPullChecks::Pending,
            PrChecks::None => ConditionPullChecks::None,
        },
        failed,
    })
}

/// One `gh api` read of `path` as `env`: its JSON, or the failure's stderr.
async fn gh_api(
    exec: &dyn Exec,
    env: &[(String, String)],
    path: &str,
) -> Result<Result<Value, String>, Error> {
    let ran = exec.run_async(&call_with(&["gh", "api", path], env)).await;
    if ran.code != 0 {
        return Ok(Err(format!("{} {}", ran.err, ran.out)));
    }
    serde_json::from_str(&ran.out)
        .map(Ok)
        .map_err(|e| Error::internal(format!("gh api {path}: malformed reply: {e}")))
}

fn plain_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    matches!((parts.next(), parts.next(), parts.next()), (Some(o), Some(n), None) if plain(o) && plain(n))
}

#[utoipa::path(
    get,
    path = "/tags",
    tag = "conditions",
    params(TagQuery),
    responses(
        (status = 200, description = "Whether the repository has the tag, and the commit it points at", body = ConditionTag),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "The repository is unknown or unreadable", body = schema::Error)
    )
)]
async fn tag(
    call: Call,
    Query(TagQuery { project, repo, tag }): Query<TagQuery>,
) -> Result<Reply, ApiError> {
    let tag_ok = tag
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '+'))
        && !tag.contains("..");
    if !plain_repo(&repo) || !tag_ok {
        return Err(ApiError::Invalid(format!(
            "{}/{}: the repository is <owner>/<name>, the tag letters, digits and . _ - / +",
            repr(&repo),
            repr(&tag)
        )));
    }
    let s = &call.deps.swarm;
    let exec = call.deps.seams.conditions.exec(&call.deps.env);
    let auth = repo_auth(&s.db, &exec, &s.github, &project, &repo).await?;
    let found = gh_api(
        exec.as_ref(),
        auth.env(),
        &format!("repos/{repo}/git/ref/tags/{tag}"),
    )
    .await?;
    let sha = match found {
        Ok(reference) => {
            let object = reference.get("object");
            let field = |v: Option<&serde_json::Value>, k: &str| -> Option<serde_json::Value> {
                v.and_then(|o| o.get(k)).cloned()
            };
            let mut sha = field(object, "sha")
                .as_ref()
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            if field(object, "type")
                .as_ref()
                .and_then(serde_json::Value::as_str)
                == Some("tag")
                && let Some(tag_sha) = sha.clone()
                && let Ok(annotated) = gh_api(
                    exec.as_ref(),
                    auth.env(),
                    &format!("repos/{repo}/git/tags/{tag_sha}"),
                )
                .await?
            {
                sha = field(annotated.get("object"), "sha")
                    .as_ref()
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .or(sha);
            }
            sha
        }
        Err(why) if why.to_lowercase().contains("not found") || why.contains("404") => {
            if gh_api(exec.as_ref(), auth.env(), &format!("repos/{repo}"))
                .await?
                .is_err()
            {
                return Err(Error::NotFound(format!(
                    "no repository {repo} GitHub lets overlordd read"
                ))
                .into());
            }
            None
        }
        Err(why) => {
            return Err(Error::internal(format!("gh api tags of {repo}: {}", why.trim())).into());
        }
    };
    ok(ConditionTag {
        repo,
        tag,
        exists: sha.is_some(),
        sha,
    })
}

#[utoipa::path(
    get,
    path = "/credentials/{scope}/{name}",
    tag = "conditions",
    params(("scope" = String, Path), ("name" = String, Path), Project),
    responses(
        (status = 200, description = "Whether the secret is set; its value is never answered", body = ConditionCredential),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "overlord reads no secret of that scope and name", body = schema::Error)
    )
)]
async fn credential(
    call: Call,
    Query(Project { project: _ }): Query<Project>,
    Path(SecretPath { scope, name }): Path<SecretPath>,
) -> Result<Reply, ApiError> {
    let known = Scope::parse(&scope).and_then(|s| registry_secret(s, &name).map(|_| s));
    let Some(scope_of) = known else {
        return Err(Error::NotFound(format!(
            "overlord reads no secret {}/{}",
            repr(&scope),
            repr(&name)
        ))
        .into());
    };
    let exists = {
        let db = call.deps.db();
        SecretStore::new(&db, &call.deps.env)
            .stored_one(scope_of, &name)?
            .is_some()
    };
    ok(ConditionCredential {
        scope,
        name,
        exists,
    })
}

#[utoipa::path(
    get,
    path = "/nodes/{name}",
    tag = "conditions",
    params(("name" = String, Path), Project),
    responses(
        (status = 200, description = "The node", body = ConditionNode),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "No enrolled or pending node of that name (a revoked one is missing)", body = schema::Error)
    )
)]
async fn node(
    call: Call,
    Query(Project { project: _ }): Query<Project>,
    Path(NodeName { name }): Path<NodeName>,
) -> Result<Reply, ApiError> {
    let listed = registry::list(&call.deps.db())?
        .into_iter()
        .find(|n| n.name == name && n.state != NodeState::Revoked)
        .ok_or_else(|| {
            Error::NotFound(format!("no node {} is enrolled or pending", repr(&name)))
        })?;
    let live = call.deps.nodes.node_named(&name);
    ok(ConditionNode {
        name,
        enrolled: listed.state == NodeState::Enrolled,
        online: live.as_ref().is_some_and(|n| n.online),
        version: live.as_ref().and_then(|n| n.version().map(str::to_owned)),
    })
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/turn",
    tag = "conditions",
    params(("id" = String, Path), Project),
    responses(
        (status = 200, description = "When the session's latest turn started", body = ConditionSessionTurn),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A condition token of another workspace", body = schema::Error),
        (status = 404, description = "No such session in the workspace", body = schema::Error)
    )
)]
async fn session_turn(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let rec = find_session(&call.deps.db(), &id, Some(&project))?
        .ok_or_else(|| Error::NotFound(format!("no session {} in {project}", repr(&id))))?;
    let reply = call.deps.rpc.status(&rec.name).await?;
    let status = reply.status.as_ref();
    let word = reply.known.then(|| {
        if !status.is_some_and(|s| s.running) {
            "stopped"
        } else if status.is_some_and(|s| s.asking) {
            "asking"
        } else {
            match crate::api::reads::working_of(status) {
                Some(true) => "working",
                Some(false) => "idle",
                None => "running",
            }
        }
        .to_owned()
    });
    let file = rec
        .session_file
        .clone()
        .or_else(|| status.and_then(|s| s.session.clone()));
    let ts = match file {
        Some(file) => tokio::task::spawn_blocking(move || {
            tail_lines(std::path::Path::new(&file))
                .iter()
                .rev()
                .filter_map(|line| as_entry(line))
                .find(|e| {
                    e.get("type").and_then(Value::as_str) == Some("message")
                        && message_of(e).get("role").and_then(Value::as_str) == Some("user")
                        && entry_ts(e).is_some()
                })
                .and_then(|e| entry_ts(&e))
        })
        .await
        .map_err(Error::internal)?,
        None => None,
    };
    ok(ConditionSessionTurn {
        name: rec.name,
        status: word,
        turn_started: iso(ts),
        turn_started_ts: ts,
    })
}
