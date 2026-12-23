//! The agent's commands on one session, over rpc: the model picker and a model switch, the
//! thinking level, a compaction, a new conversation, the slash commands it lists, its session tree and a move in it, and the files and folders a
//! prompt can name. Each is one allowlisted command (`rpc::agent_commands`) answered with the agent's `data`, but the
//! tree, which overlordd builds from the session file (`api::session_tree`); the mutations are audited.
//!
//! The slow `set_model`, `compact` and `navigate_tree` need no timeout lifted: the axum listener sets no idle timeout,
//! so a slow answer is already waited for.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{self, PathBuf};

use frizbee::{Config, Matcher};
use overlord_core::exec::{Call as ExecCall, Exec as _};
use overlord_core::json::repr;
use overlord_core::state::StateDir;
use overlord_core::{Error, RealExec};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::actions::{refuse_bearer_to_main, rpc_session};
use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{Guard, audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema::{self, MaybeProject, wire_name};
use crate::api::session_tree::rewind_tree;
use crate::api::system_prompt::{OverlordTexts, SessionSystemPrompt, label_system_prompt};
use crate::model::thinking::ThinkingLevel;
use crate::profile::Role;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::Backend;
use crate::rpc::supervisor::configured_thinking;
use crate::store::overrides::{drop_override, override_of};
use crate::store::sessions::{find_session, set_session_file, write_model};
use crate::swarm::brief::session_prompt_path;
use crate::swarm::panes::{brief_dir, session_home};
use crate::swarm::set_model::lock_model;

/// The most files `GET /files` answers.
const MAX_FILES: usize = 50;
/// How deep the walk outside a git repo goes, the home's own entries being depth 1.
const WALK_DEPTH: usize = 4;

fn audit(verb: &'static str) -> Guard {
    audited(verb, Target::Param("id"))
}

/// The model picker's query: the workspace, the typed text and how many rows.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ModelsQuery {
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    project: Option<String>,
    #[param(nullable = false)]
    query: Option<String>,
    #[serde(default, deserialize_with = "extract::opt_int::<_, 1, 500>")]
    #[param(exclusive_minimum = 0, maximum = 500, nullable = false)]
    limit: Option<i64>,
}

/// The file picker's query: the workspace and the typed text.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct FilesQuery {
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    project: Option<String>,
    #[serde(default)]
    #[param(default = "", nullable = false)]
    q: String,
}

/// Every file git knows in `cwd`, tracked or untracked and not ignored; `None` outside a work tree or without git.
async fn git_files(env: &overlord_core::Env, cwd: &path::Path) -> Option<Vec<String>> {
    let exec = RealExec::new(env.clone());
    let call = ExecCall::new([
        "git",
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ])
    .cwd(cwd);
    let ran = exec.run_async(&call).await;
    if ran.code != 0 || ran.timed_out || ran.aborted {
        return None;
    }
    Some(
        ran.out
            .split('\0')
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// The files under `dir` (`rel` from the home), to [`WALK_DEPTH`], past dot-directories and `node_modules`.
fn walk(dir: &path::Path, rel: &str, depth: usize, files: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() {
            files.push(path);
        } else if kind.is_dir()
            && depth < WALK_DEPTH
            && !name.starts_with('.')
            && name != "node_modules"
        {
            walk(&dir.join(&name), &path, depth + 1, files);
        }
    }
}

/// `files` and every folder holding one, a folder written with a trailing `/` (`src/`), each once.
fn with_folders(files: Vec<String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        for (at, _) in file.match_indices('/') {
            let folder = &file[..=at];
            if !seen.contains(folder) {
                seen.insert(folder.to_owned());
                out.push(folder.to_owned());
            }
        }
        if seen.insert(file.clone()) {
            out.push(file);
        }
    }
    out
}

/// How many folders deep an entry sits, a folder's own trailing `/` not counted: `a.ts` and `src/` are 0, `src/a.ts` 1.
fn depth_of(entry: &str) -> usize {
    entry.trim_end_matches('/').matches('/').count()
}

/// The entries `query` names, best first, at most [`MAX_FILES`]. No query: the home's own entries, folders first. `dir/`:
/// that folder's own entries. `dir/text`: the entries under `dir/` fuzzy-matching `text`, else (no such folder) the
/// whole query fuzzy-matches every path. Anything else fuzzy-matches every path.
fn pick_entries(entries: &[String], query: &str) -> Vec<String> {
    let query = query.trim().trim_start_matches("./");
    let (dir, rest) = query.rsplit_once('/').map_or(("", query), |(d, r)| (d, r));
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let under: Vec<&String> = entries
        .iter()
        .filter(|e| e.len() > prefix.len() && e.starts_with(&prefix))
        .collect();
    if query.is_empty() || (rest.is_empty() && !under.is_empty()) {
        let level = prefix.matches('/').count();
        let mut own: Vec<String> = under
            .into_iter()
            .filter(|e| depth_of(e) == level)
            .cloned()
            .collect();
        own.sort_by(|a, b| {
            (!a.ends_with('/'), a.to_lowercase()).cmp(&(!b.ends_with('/'), b.to_lowercase()))
        });
        own.truncate(MAX_FILES);
        return own;
    }
    let (pool, text, strip): (Vec<&String>, &str, usize) = if under.is_empty() {
        (entries.iter().collect(), query, 0)
    } else {
        (under, rest, prefix.len())
    };
    let names: Vec<&str> = pool.iter().filter_map(|e| e.get(strip..)).collect();
    Matcher::from_query(text, &Config::default())
        .match_list(&names)
        .iter()
        .take(MAX_FILES)
        .filter_map(|m| {
            pool.get(usize::try_from(m.index).ok()?)
                .map(|e| (*e).clone())
        })
        .collect()
}

/// The files and folders a prompt may name, relative to `cwd`, best match for `query` first.
async fn home_files(env: &overlord_core::Env, cwd: PathBuf, query: &str) -> Vec<String> {
    let files = match git_files(env, &cwd).await {
        Some(files) => files,
        None => tokio::task::spawn_blocking(move || {
            let mut files = Vec::new();
            walk(&cwd, "", 1, &mut files);
            files
        })
        .await
        .unwrap_or_default(),
    };
    pick_entries(&with_folders(files), query)
}

/// The levels answer's data: `{levels: string[]}`, loose.
fn levels_of(levels: &Value) -> Option<Vec<String>> {
    levels
        .get("levels")?
        .as_array()?
        .iter()
        .map(|level| level.as_str().map(str::to_owned))
        .collect()
}

/// The state answer's data: the session's thinking level and model, `None` when the state does not fit.
fn state_of(state: &Value) -> Option<(Option<String>, Option<schema::Model>)> {
    let o = state.as_object()?;
    let current = match o.get("thinkingLevel") {
        None => None,
        Some(Value::String(level)) => Some(level.clone()),
        Some(_) => return None,
    };
    let model = match o.get("model") {
        None => None,
        Some(Value::Object(m)) => {
            let provider = m.get("provider")?.as_str()?;
            let id = m.get("id")?.as_str()?;
            let name = match m.get("name") {
                None => None,
                Some(Value::String(name)) => Some(name.clone()),
                Some(_) => return None,
            };
            Some(schema::Model {
                ref_: format!("{provider}/{id}"),
                name,
            })
        }
        Some(_) => return None,
    };
    Some((current, model))
}

/// What the agent answered `command`, read as the type the route promises; one that does not fit is the agent's refusal.
fn agent_answer<T: DeserializeOwned>(
    session: &str,
    command: &AgentCommand,
    data: Value,
) -> Result<T, Error> {
    serde_json::from_value(data).map_err(|why| {
        Error::refused(format!(
            "rpc {session}: {} answered what does not fit: {why}",
            command
                .to_json()
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("?")
        ))
    })
}

/// A picked row already separates OMP's provider, model ID and effort.
fn selector_from_row(body: &schema::ModelBody) -> Result<(String, Option<&str>), Error> {
    match (&body.provider, &body.model_id) {
        (Some(provider), Some(model_id)) => Ok((
            format!("{provider}/{model_id}"),
            body.thinking_level.as_deref(),
        )),
        _ => Err(Error::refused(
            "set a `model`, or a `provider` and a `modelId`".to_owned(),
        )),
    }
}

/// Find the literal id in the target child's own picker, never in the central's catalog. Picker search is
/// fuzzy, so only an exact row counts.
async fn picker_row(
    rpc: &dyn Backend,
    session: &str,
    selector: &str,
    role: Option<&str>,
) -> Result<Option<Value>, Error> {
    let (provider, id) = selector
        .split_once('/')
        .filter(|(provider, id)| !provider.is_empty() && !id.is_empty())
        .ok_or_else(|| Error::refused(format!("model {}: expect provider/id", repr(selector))))?;
    let command = AgentCommand::GetModelPicker {
        query: Some(role.map_or_else(|| selector.to_owned(), |role| format!("@{role}"))),
        limit: Some(500),
    };
    let data = rpc.command(session, &command).await?;
    let picker = agent_answer::<schema::ModelPicker>(session, &command, data)?;
    Ok(picker.rows.into_iter().find(|row| {
        row.get("provider").and_then(Value::as_str) == Some(provider)
            && row.get("id").and_then(Value::as_str) == Some(id)
            && row.get("role").and_then(Value::as_str) == role
    }))
}

fn picker_offers(row: &Value, effort: &str) -> bool {
    row.get("thinking")
        .and_then(Value::as_array)
        .is_some_and(|levels| levels.iter().any(|level| level.as_str() == Some(effort)))
}

/// A whole selector can be an exact id containing `:` or an id with an `:effort` suffix, in that order.
async fn selector_from_text<'s>(
    rpc: &dyn Backend,
    session: &str,
    text: &'s str,
) -> Result<(&'s str, Option<&'s str>), Error> {
    if picker_row(rpc, session, text, None).await?.is_some() {
        return Ok((text, None));
    }
    if let Some((id, suffix)) = text.rsplit_once(':')
        && !suffix.is_empty()
        && !suffix.contains('/')
        && id.split_once('/').is_some_and(|(_, id)| !id.is_empty())
        && let Some(row) = picker_row(rpc, session, id, None).await?
    {
        let effort = if picker_offers(&row, suffix) {
            suffix
        } else {
            ThinkingLevel::parse(suffix).map_or(suffix, |level| level.name())
        };
        if effort == "inherit" || picker_offers(&row, effort) {
            return Ok((id, Some(effort)));
        }
        return Err(Error::refused(format!(
            "model {} does not offer effort {}",
            repr(id),
            repr(effort)
        )));
    }
    Err(Error::refused(format!(
        "model {} is not in this session's picker",
        repr(text)
    )))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(session_models)))
        .routes(audit("session.model").on(routes!(session_model)))
        .routes(read().on(routes!(session_thinking)))
        .routes(audit("session.thinking").on(routes!(set_thinking)))
        .routes(audit("session.compact").on(routes!(session_compact)))
        .routes(audit("session.new").on(routes!(session_new)))
        .routes(read().on(routes!(session_commands)))
        .routes(read().on(routes!(session_tree)))
        .routes(audit("session.tree.navigate").on(routes!(navigate_tree)))
        .routes(read().on(routes!(session_files)))
        .routes(audit("session.composer-prediction").on(routes!(composer_prediction)))
        .routes(read().on(routes!(session_system_prompt)))
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/models",
    tag = "commands",
    params(("id" = String, Path), ModelsQuery),
    responses(
        (status = 200, description = "The agent's model picker, ranked for `query` as its alt+p picker ranks it", body = schema::ModelPicker),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, or the agent refused the command", body = schema::Error)
    )
)]
async fn session_models(
    call: Call,
    Query(q): Query<ModelsQuery>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let session = rpc_session(&call.deps, &name, q.project.as_deref())?;
    let command = AgentCommand::GetModelPicker {
        query: q.query,
        limit: q.limit.and_then(|n| u64::try_from(n).ok()),
    };
    let data = call.deps.rpc.command(&session, &command).await?;
    ok(agent_answer::<schema::ModelPicker>(
        &session, &command, data,
    )?)
}

/// Switch the running child in place and record its selection for restart, independently of the role's launch default.
/// A manual switch also ends any temporary provider fallback. Takes a picker row or a whole model selector.
#[utoipa::path(
    post,
    path = "/sessions/{id}/model",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::ModelBody),
    responses(
        (status = 200, description = "The child runs the model, `provider/id[:thinking]`", body = schema::ModelSet),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A bearer caller aimed at a workspace's main session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, or the agent refused the command", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn session_model(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
    Json(body): Json<schema::ModelBody>,
) -> Result<Reply, ApiError> {
    let Some(rec) = find_session(&call.deps.db(), &name, project.as_deref())? else {
        return Err(Error::NotFound(format!("no session {}", repr(&name))).into());
    };
    refuse_bearer_to_main(&call.deps, &rec.name, &call.caller())?;
    let _guard = lock_model(&call.deps.env, &rec.workspace, &rec.name).await?;
    let selector = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    let (picked, thinking) = if let Some(text) = selector {
        let (model, effort) = selector_from_text(call.deps.rpc.as_ref(), &rec.name, text).await?;
        (Cow::Borrowed(model), effort)
    } else {
        let (model, effort) = selector_from_row(&body)?;
        (Cow::Owned(model), effort)
    };
    let role = body.role.as_deref();
    if role.is_some() || (selector.is_none() && thinking.is_some()) {
        // A picker can outlive a provider sign-out or a reconfigured quick role,
        // including a role with no explicit effort. Check its exact live association.
        let row = picker_row(call.deps.rpc.as_ref(), &rec.name, &picked, role).await?;
        let valid = row.as_ref().is_some_and(|row| {
            if role.is_some() {
                row.get("thinkingLevel").and_then(Value::as_str) == thinking
            } else {
                thinking.is_some_and(|level| level == "inherit" || picker_offers(row, level))
            }
        });
        if !valid {
            return Err(Error::refused(format!(
                "model {} no longer offers the selected effort or quick role",
                repr(&picked)
            ))
            .into());
        }
    }
    let applied = call
        .deps
        .rpc
        .set_model(&rec.name, &picked, thinking, role)
        .await?;
    let db = call.deps.db();
    write_model(
        &db,
        &rec.workspace,
        &rec.name,
        Some(&applied.model),
        applied.thinking.as_deref(),
    )?;
    // A model picked by hand ends any temporary provider fallback.
    drop_override(&db, &rec.workspace, &rec.name)?;
    let stored = match applied.thinking {
        Some(level) => format!("{}:{level}", applied.model),
        None => applied.model,
    };
    Ok(ok(schema::ModelSet {
        session: rec.name,
        model: stored.clone(),
    })?
    .detail(stored))
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/thinking",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The levels the live model serves, and the session's current one", body = schema::Thinking),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, or the agent refused the command", body = schema::Error)
    )
)]
async fn session_thinking(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    let rpc = &call.deps.rpc;
    let (levels, state) = tokio::join!(
        rpc.command(&session, &AgentCommand::GetAvailableThinkingLevels),
        rpc.command(&session, &AgentCommand::GetState),
    );
    let Some(levels) = levels_of(&levels?) else {
        return Err(Error::refused(format!(
            "rpc {session}: get_available_thinking_levels answered no levels"
        ))
        .into());
    };
    let (current, model) = state_of(&state?).unwrap_or((None, None));
    ok(schema::Thinking {
        levels,
        current,
        model,
    })
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/thinking",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::ThinkingBody),
    responses(
        (status = 200, description = "The session runs at the level", body = schema::ThinkingSet),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the session is not running, or the agent refused the command", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn set_thinking(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
    Json(body): Json<schema::ThinkingBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat sets the thinking level: no CLI verb does")?;
    let Some(rec) = find_session(&call.deps.db(), &name, project.as_deref())? else {
        return Err(Error::NotFound(format!("no session {}", repr(&name))).into());
    };
    let _guard = lock_model(&call.deps.env, &rec.workspace, &rec.name).await?;
    let command = AgentCommand::SetThinkingLevel {
        level: wire_name(&body.level),
    };
    let rpc = &call.deps.rpc;
    let mut state = rpc.command(&rec.name, &command).await?;
    // Older nodes answer the mutation alone; read the resulting state before storing it.
    if !state.is_object() || state.get("model").is_none() {
        state = rpc.command(&rec.name, &AgentCommand::GetState).await?;
    }
    let Some((Some(level), Some(model))) = state_of(&state) else {
        return Err(Error::refused(format!(
            "rpc {}: get_state did not report the effective model and thinking level",
            rec.name
        ))
        .into());
    };
    let db = call.deps.db();
    // An effort change on a temporary fallback must not pin that provider as the session's own.
    if override_of(&db, &rec.workspace, &rec.name)?.is_none() {
        write_model(
            &db,
            &rec.workspace,
            &rec.name,
            Some(&model.ref_),
            configured_thinking(&state),
        )?;
    }
    Ok(ok(schema::ThinkingSet {
        session: rec.name,
        level: level.clone(),
    })?
    .detail(level))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/compact",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::CompactBody),
    responses(
        (status = 200, description = "The agent's `CompactionResult`, once the compaction ended", body = schema::Compacted),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the session is not running, or the agent refused the command", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn session_compact(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
    Json(body): Json<schema::CompactBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat compacts a session: no CLI verb does")?;
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    let custom = body.custom_instructions;
    let detail = custom.clone().unwrap_or_default();
    let command = AgentCommand::Compact {
        custom_instructions: custom,
    };
    let data = call.deps.rpc.command(&session, &command).await?;
    let out = agent_answer::<schema::Compacted>(&session, &command, data)?;
    Ok(ok(out)?.detail(detail))
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/new",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The child runs a new conversation in place (same process, brief and model; the old session file is its `parentSession`), and the session's recorded file is the new one, so a restart resumes it", body = schema::NewConversation),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the session is not running, runs a turn or holds a form, or the agent refused the switch", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn session_new(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat starts a new conversation: no CLI verb does")?;
    let Some(rec) = find_session(&call.deps.db(), &name, project.as_deref())? else {
        return Err(Error::NotFound(format!("no session {}", repr(&name))).into());
    };
    let session_file = call.deps.rpc.fresh_session(&rec.name).await?;
    // Recorded now, not at the next snapshot pass: a restart between the two would resume the old conversation.
    set_session_file(
        &call.deps.db(),
        &rec.workspace,
        &rec.name,
        Some(&session_file),
    )?;
    Ok(ok(schema::NewConversation {
        session: rec.name,
        session_file: session_file.clone(),
    })?
    .detail(session_file))
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/commands",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The slash commands the session's agent offers", body = schema::Commands),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, or the agent refused the command", body = schema::Error)
    )
)]
async fn session_commands(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    let command = AgentCommand::GetAvailableCommands;
    let data = call.deps.rpc.command(&session, &command).await?;
    ok(agent_answer::<schema::Commands>(&session, &command, data)?)
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/tree",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The session's user and assistant messages, flat and depth first, each under its nearest drawn ancestor, and its leaf (`api::session_tree`)", body = crate::api::session_tree::SessionTree),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, or the agent refused the command", body = schema::Error)
    )
)]
async fn session_tree(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    ok(rewind_tree(call.deps.rpc.as_ref(), &session).await?)
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/tree/navigate",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::NavigateBody),
    responses(
        (status = 200, description = "The leaf moved, or the agent says why it did not", body = schema::Navigated),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the session is not running, or the agent refused the command", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn navigate_tree(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
    Json(body): Json<schema::NavigateBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat moves a session's leaf: no CLI verb does")?;
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    let entry_id = body.entry_id;
    let command = AgentCommand::NavigateTree {
        entry_id: entry_id.clone(),
        summarize: body.summarize,
    };
    let data = call.deps.rpc.command(&session, &command).await?;
    let out = agent_answer::<schema::Navigated>(&session, &command, data)?;
    Ok(ok(out)?.detail(entry_id))
}

/// The agent's choices of a `get_composer_prediction` answer; `None` when it offers none.
fn choices_of(data: &Value) -> Option<Vec<String>> {
    data.get("choices")?
        .as_array()?
        .iter()
        .map(|c| c.as_str().map(str::to_owned))
        .collect()
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/composer-prediction",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::ComposerPredictionBody),
    responses(
        (status = 200, description = "Whether the session's omp offers next-message predictions, and for `subscribe` the current offer. omp requests and bills nothing for an offer until the first `subscribe`; a stock omp, which has no such command, is sent nothing", body = schema::ComposerPrediction),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the session is not running, or the agent refused the command", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn composer_prediction(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
    Json(body): Json<schema::ComposerPredictionBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat shows next-message predictions: no CLI verb does")?;
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    let changes_state = matches!(body.event, schema::ComposerPredictionEvent::Accepted);
    let command = match body.event {
        schema::ComposerPredictionEvent::Subscribe => AgentCommand::GetComposerPrediction,
        schema::ComposerPredictionEvent::Shown => AgentCommand::ComposerPredictionShown,
        schema::ComposerPredictionEvent::Accepted => {
            let rank = body
                .rank
                .and_then(|r| u64::try_from(r).ok())
                .ok_or_else(|| {
                    ApiError::Invalid(
                        "`accepted` needs the `rank` of the inserted choice".to_owned(),
                    )
                })?;
            AgentCommand::ComposerPredictionAccepted { rank }
        }
    };
    let rpc = &call.deps.rpc;
    let supported = rpc
        .status(&session)
        .await?
        .status
        .is_some_and(|s| s.composer_predictions);
    if !supported {
        return Ok(ok(schema::ComposerPrediction {
            supported: false,
            choices: None,
        })?
        .unaudited(!changes_state));
    }
    let data = rpc.command(&session, &command).await?;
    Ok(ok(schema::ComposerPrediction {
        supported: true,
        choices: choices_of(&data),
    })?
    .unaudited(!changes_state))
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/files",
    tag = "commands",
    params(("id" = String, Path), FilesQuery),
    responses(
        (status = 200, description = "Up to 50 files and folders (a folder's path ends in `/`) under the session's home, relative to it, best match for `q` first: git's tracked and unignored files, else a walk four levels deep. No `q`: the home's own entries, folders first; `dir/`: that folder's own entries; `dir/text`: what under `dir/` matches `text`", body = schema::Files),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 503, description = "The session host is unreachable", body = schema::Error)
    )
)]
async fn session_files(
    call: Call,
    Query(FilesQuery { project, q }): Query<FilesQuery>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let session = rpc_session(&call.deps, &name, project.as_deref())?;
    let home = session_home(call.deps.rpc.as_ref(), &session, &call.deps.env).await?;
    let files = home_files(&call.deps.env, home, &q).await;
    ok(schema::Files { files })
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/system-prompt",
    tag = "commands",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The exact system prompt the session's agent holds (`get_state`'s `systemPrompt` blocks and `dumpTools`), every character under a labelled span: omp's own labels when its `get_state` carries `systemPromptSources`, else Overlord's session prompt file and MCP instructions found verbatim and the rest one `unlabelled` span (`api::system_prompt`)", body = SessionSystemPrompt),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session is not running, or the agent's `get_state` carries no system prompt", body = schema::Error)
    )
)]
async fn session_system_prompt(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let session = find_session(&call.deps.db(), &name, project.as_deref())?
        .ok_or_else(|| Error::NotFound(format!("no session {}", repr(&name))))?;
    let brief_path = session_prompt_path(
        &brief_dir(
            &session.workspace,
            StateDir::resolve(&call.deps.env)?.path(),
        ),
        &session.name,
    );
    let brief = match std::fs::read_to_string(&brief_path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(Error::from(e).into()),
    };
    let role = Role::of(session.profile.map(|p| (p, session.main)));
    let state = call
        .deps
        .rpc
        .command(&session.name, &AgentCommand::GetState)
        .await?;
    let labelled = label_system_prompt(
        &state,
        &OverlordTexts {
            brief_path: &brief_path.to_string_lossy(),
            brief: brief.as_deref(),
            mcp_instructions: role.instructions(),
        },
    )
    .map_err(|why| {
        Error::refused(format!(
            "rpc {}: get_state answered no system prompt to label: {why}",
            session.name
        ))
    })?;
    ok(labelled)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::{agent_answer, pick_entries, selector_from_row, with_folders};
    use crate::api::schema;
    use crate::rpc::agent_commands::AgentCommand;

    fn entries() -> Vec<String> {
        with_folders(
            [
                "Makefile",
                "README.md",
                "docker/Dockerfile",
                "src/app/main.ts",
                "src/main.ts",
                "src/lib/util.ts",
            ]
            .map(str::to_owned)
            .to_vec(),
        )
    }

    #[test]
    fn a_path_prefix_filters_by_path_under_the_folder() {
        assert_eq!(
            pick_entries(&entries(), "src/ma"),
            ["src/main.ts", "src/app/main.ts"]
        );
    }

    #[test]
    fn an_unknown_folder_matches_nothing() {
        assert_eq!(pick_entries(&entries(), "nope/"), Vec::<String>::new());
    }

    fn selector(body: serde_json::Value) -> Result<(String, Option<String>), String> {
        selector_from_row(&serde_json::from_value(body).unwrap())
            .map(|(model, level)| (model, level.map(str::to_owned)))
            .map_err(|e| e.message().to_owned())
    }

    #[test]
    fn a_picked_row_needs_its_provider_and_its_id() {
        assert_eq!(
            selector(json!({ "provider": "fake", "modelId": "one", "thinkingLevel": "low" })),
            Ok(("fake/one".to_owned(), Some("low".to_owned())))
        );
        assert_eq!(
            selector(json!({ "model": " ", "provider": "fake", "modelId": "one" })),
            Ok(("fake/one".to_owned(), None))
        );
        let none = Err("set a `model`, or a `provider` and a `modelId`".to_owned());
        assert_eq!(selector(json!({ "provider": "fake" })), none);
        assert_eq!(selector(json!({ "modelId": "one" })), none);
    }

    /// The agent's answer reaches the client whole (the keys the type does not name too); one that does not fit is refused.
    #[test]
    fn an_agent_answer_keeps_its_extra_keys_and_a_misfit_is_refused() {
        let command = AgentCommand::GetModelPicker {
            query: None,
            limit: None,
        };
        let data = json!({ "rows": [], "recent": 0, "total": 2, "future": { "a": 1 } });
        let picker: schema::ModelPicker = agent_answer("s", &command, data.clone()).unwrap();
        assert_eq!(serde_json::to_value(picker).unwrap(), data);
        let err =
            agent_answer::<schema::ModelPicker>("s", &command, json!({ "rows": 1 })).unwrap_err();
        assert!(
            err.message()
                .starts_with("rpc s: get_model_picker answered what does not fit"),
            "{}",
            err.message()
        );
    }
}
