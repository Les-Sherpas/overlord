//! The verbs Vigie runs while Vigie is on (design spec §4.3, §4.8, §5): the leaves of `todo`, `scout` and
//! `notify` keep their definitions in `cli/` and run one forwarder, `POST /v1/verb {argv, stdin}` with the caller's
//! `Vigie-Caller`, `--project` dropped, the answer's stdout, stderr and exit code printed as Vigie returned them; the
//! verbs that need Overlord's own checks first (`todo link|unlink|state|hand-off`) and the schedules and prompts Vigie owns call
//! its routes. Overlord's access classes and gates ran before any of it ([`crate::cli::Registry::run_as`]).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::http::encode_uri_component;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};

use super::client::{Caller, Request, Timeout, Vigie};
use super::config;
use super::forward::{Forwarded, forward_with};
use crate::caller::{Principal, spawned_session};
use crate::cli::{Ctx, Output};
use crate::cron::row::ScheduleRow;
use crate::store::sessions::main_name;

/// The leaves that forward through `/v1/verb`: `todo`'s but `state`, `link`, `unlink` and `hand-off` (which run here and
/// call routes), `scout`'s, `notify` and `notify-sync`.
pub const FORWARDED: [&str; 27] = [
    "todo add",
    "todo list",
    "todo postpone",
    "todo set-title",
    "todo set-state",
    "todo undo",
    "todo reply-draft",
    "todo reply-decide",
    "todo followups",
    "todo followup-draft",
    "todo followup-send",
    "todo followup-accept",
    "todo followup-lookup",
    "todo followup-apply",
    "todo followup-dismiss",
    "todo resolve-chats",
    "todo set-level",
    "todo reset",
    "scout enable",
    "scout disable",
    "scout sources",
    "scout add",
    "scout remove",
    "scout show",
    "scout prefilter-report",
    "notify",
    "notify-sync",
];

/// The longest to-do title, in characters.
pub const TITLE_MAX: usize = 60;

/// The states that close a to-do: one closed by anyone but the link sync stays closed.
pub const CLOSED_STATES: [&str; 4] = ["cancelled", "done", "noise", "stale"];

/// Whether the leaf `path` is a to-do, scout or notification verb: it exists only while Vigie is on.
pub fn is_vigie_leaf(path: &str) -> bool {
    path.starts_with("todo ") || path.starts_with("scout ") || path.starts_with("notify")
}

/// Whether the leaf `path` runs on Vigie.
pub fn forwarded(path: &str) -> bool {
    FORWARDED.contains(&path)
}

/// The leaves whose `--id` names a to-do: a bare id or `todo:<id>` (§5).
const TODO_ID: [&str; 11] = [
    "todo postpone",
    "todo set-title",
    "todo set-state",
    "todo undo",
    "todo hand-off",
    "todo reply-draft",
    "todo followups",
    "todo set-level",
    "todo state",
    "todo link",
    "todo unlink",
];

/// The verbs the inbox's reader gate (§12 D17) refuses a session of another workspace.
const INBOX_READS: [&str; 1] = ["todo list"];

/// A to-do id as a person or a tool writes it: `todo:<id>` is the bare id.
pub fn bare_todo(id: &str) -> &str {
    id.strip_prefix("todo:").unwrap_or(id)
}

/// Whether the leaf `path` takes a to-do's id as `--id`.
pub fn takes_todo_id(path: &str) -> bool {
    TODO_ID.contains(&path)
}

/// `argv` as Vigie runs it: `--project` and its value dropped, a to-do's `todo:` prefix off its `--id`. The leaf's own
/// words come first.
fn vigie_argv(path: &str, argv: &[String]) -> Vec<String> {
    let todo = takes_todo_id(path);
    let mut out: Vec<String> = argv.iter().take(path.split(' ').count()).cloned().collect();
    let mut rest = argv.iter().skip(out.len());
    while let Some(word) = rest.next() {
        if word == "--project" {
            rest.next();
        } else if !word.starts_with("--project=") {
            out.push(match word.strip_prefix("--id=") {
                Some(id) if todo => format!("--id={}", bare_todo(id)),
                _ => word.clone(),
            });
            if todo
                && word == "--id"
                && let Some(id) = rest.next()
            {
                out.push(bare_todo(id).to_owned());
            }
        }
    }
    out
}

/// Who acted, as `Vigie-Caller` names them: the user and overlordd's own scripts are [`Caller::User`] and
/// [`Caller::Service`]; a session is its
/// workspace's main session or itself. A caller that only claims a session (a spawn-time name nothing proves) is
/// refused.
pub fn caller_of(env: &Env, db: &Db, principal: Option<&Principal>) -> Result<Caller, Error> {
    Ok(match principal {
        Some(Principal::Session { name, workspace }) => {
            if main_name(db, workspace).is_ok_and(|main| main == *name) {
                Caller::Main {
                    workspace: workspace.clone(),
                }
            } else {
                Caller::Session {
                    name: name.clone(),
                    workspace: workspace.clone(),
                }
            }
        }
        Some(Principal::User) => Caller::User,
        Some(Principal::System) => Caller::Service,
        None => match spawned_session(env) {
            Some(session) => {
                return Err(Error::refused(format!(
                    "{session} is not proven here: a session's verbs run through overlordd, with the token its spawn gave it (OVERLORD_TOKEN)"
                )));
            }
            None => Caller::User,
        },
    })
}

/// The caller of `ctx`'s verb.
pub fn caller_in(ctx: &Ctx) -> Result<Caller, Error> {
    caller_of(&ctx.env, ctx.db()?, ctx.principal.as_ref())
}

/// What a Vigie answer that took nothing is, in the words it gave: 404 not found, 4xx a refusal, 503 unavailable.
pub fn failure(answer: &Forwarded) -> Error {
    let message = serde_json::from_str::<Value>(&answer.body)
        .ok()
        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| answer.body.trim().to_owned());
    match answer.status {
        404 => Error::NotFound(message),
        400..=499 => Error::refused(message),
        503 => Error::Unavailable(message),
        status => Error::internal(format!("Vigie answered {status}: {message}")),
    }
}

/// Vigie's JSON answer to `request`, `tickets` removed when `without_tickets`; anything else is its failure.
async fn json_of(env: &Env, request: &Request<'_>, without_tickets: bool) -> Result<Value, Error> {
    let answer = forward_with(&Vigie::load(env)?, request, without_tickets).await?;
    if !answer.ok() {
        return Err(failure(&answer));
    }
    serde_json::from_str(&answer.body).map_err(|e| Error::internal(format!("Vigie's answer: {e}")))
}

/// The verbs whose answer Vigie writes in the user's voice: Overlord sends it with the request, as `voice`.
const DRAFTS: [&str; 3] = [
    "todo reply-draft",
    "todo followup-draft",
    "todo followup-accept",
];

/// The verb `ctx` runs, run by Vigie: its argv without `--project`, and the stdin the client read.
pub async fn forward(mut ctx: Ctx, path: &str) -> Result<Output, Error> {
    if let Some(Principal::Session { workspace, .. }) = &ctx.principal
        && INBOX_READS.contains(&path)
    {
        let home = config::home(ctx.db()?, &ctx.env)?;
        if *workspace != home {
            return Err(Error::refused(format!(
                "the inbox belongs to {home}'s sessions"
            )));
        }
    }
    let caller = caller_in(&ctx)?;
    crate::cli::gate_forwarded(&mut ctx, path)?;
    let stdin = ctx
        .inputs
        .remote
        .then_some(ctx.inputs.stdin.as_deref())
        .flatten()
        .map(|bytes| STANDARD.encode(bytes));
    let mut body = serde_json::Map::new();
    body.insert("argv".to_owned(), json!(vigie_argv(path, &ctx.argv)));
    body.insert("stdin".to_owned(), json!(stdin));
    if DRAFTS.contains(&path) {
        body.insert(
            "voice".to_owned(),
            json!(crate::prompts::voice::text(ctx.db()?)?),
        );
    }
    let body = Value::Object(body);
    let timeout = if path.starts_with("todo reply-") || path.starts_with("todo followup-") {
        Timeout::Model
    } else {
        Timeout::Verb
    };
    let request = Request {
        caller: Some(&caller),
        body: Some(body.to_string()),
        ..Request::new("POST", "/verb", timeout)
    };
    let ran = json_of(&ctx.env, &request, false).await?;
    let text = |name: &str| ran.get(name).and_then(Value::as_str).unwrap_or_default();
    let code = ran
        .get("code")
        .and_then(Value::as_i64)
        .and_then(|code| i32::try_from(code).ok())
        .ok_or_else(|| Error::internal("Vigie's verb answer carries no exit code"))?;
    Ok(Output::Raw {
        out: text("stdout").to_owned(),
        err: text("stderr").to_owned(),
        code,
    })
}

/// A to-do as the workspace `key` sees it: `GET /v1/todos/{id}?viewer=<key>`, `tickets` removed.
pub async fn todo(env: &Env, caller: &Caller, key: &str, id: &str) -> Result<Value, Error> {
    let path = format!("/todos/{}", encode_uri_component(id));
    let query = [("viewer", key)];
    let request = Request {
        query: &query,
        caller: Some(caller),
        ..Request::get(&path)
    };
    json_of(env, &request, true).await
}

/// `POST /v1/todos/{id}<tail>?viewer=<key>` with `body`: the to-do after it, `tickets` removed.
pub async fn todo_action(
    env: &Env,
    caller: &Caller,
    key: &str,
    id: &str,
    tail: &str,
    body: &Value,
) -> Result<Value, Error> {
    let path = format!("/todos/{}{tail}", encode_uri_component(id));
    let query = [("viewer", key)];
    let request = Request {
        query: &query,
        body: Some(body.to_string()),
        caller: Some(caller),
        ..Request::new("POST", &path, Timeout::Mutation)
    };
    json_of(env, &request, true).await
}

/// The schedules Vigie owns: the scouts' scans, the verdict collector and its own backup.
pub fn owns_schedule(name: &str) -> bool {
    name.starts_with("scout-scan:") || name == "notify-sync" || name.starts_with("vigie.")
}

/// `cron enable|disable|run --name <name>` for a schedule Vigie owns: `POST /v1/schedules/{name}/<action>`, its row.
pub async fn schedule_action(
    env: &Env,
    caller: &Caller,
    name: &str,
    action: &str,
) -> Result<Value, Error> {
    let path = format!("/schedules/{}/{action}", encode_uri_component(name));
    let timeout = if action == "run" {
        Timeout::Verb
    } else {
        Timeout::Mutation
    };
    let request = Request {
        caller: Some(caller),
        ..Request::new("POST", &path, timeout)
    };
    json_of(env, &request, false).await
}

/// One of Vigie's schedule rows as [`ScheduleRow`]; a row that does not fit the contract is logged and left out.
fn schedule_of(row: Value) -> Option<ScheduleRow> {
    serde_json::from_value(row)
        .inspect_err(|e| tracing::warn!("Vigie's schedule row does not fit: {e}"))
        .ok()
}

/// Vigie's schedules, by name; none when Vigie does not answer.
pub async fn schedules(env: &Env, caller: &Caller) -> Result<Option<Vec<ScheduleRow>>, Error> {
    let request = Request {
        caller: Some(caller),
        ..Request::get("/schedules")
    };
    match json_of(env, &request, false).await {
        Ok(Value::Array(rows)) => Ok(Some(rows.into_iter().filter_map(schedule_of).collect())),
        Ok(_) => Err(Error::internal("Vigie's schedules are not a list")),
        Err(Error::Unavailable(why)) => {
            tracing::info!("Vigie's schedules not listed: {why}");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// One of Vigie's prompts: `GET /v1/prompts/{id}`.
pub async fn prompt(env: &Env, caller: &Caller, id: &str) -> Result<Value, Error> {
    let path = format!("/prompts/{}", encode_uri_component(id));
    let request = Request {
        caller: Some(caller),
        ..Request::get(&path)
    };
    json_of(env, &request, false).await
}

/// A prompt's override written (`text`) or taken off (none): `PUT` or `DELETE /v1/prompts/{id}`; the prompt after it.
pub async fn prompt_write(
    env: &Env,
    caller: &Caller,
    id: &str,
    text: Option<&str>,
) -> Result<Value, Error> {
    let path = format!("/prompts/{}", encode_uri_component(id));
    let request = Request {
        caller: Some(caller),
        bytes: text.map(|text| ("text/plain; charset=utf-8", text.as_bytes().to_vec())),
        ..Request::new(
            if text.is_some() { "PUT" } else { "DELETE" },
            &path,
            Timeout::Mutation,
        )
    };
    json_of(env, &request, false).await
}

/// What `id` names in Vigie, to-dos first: `GET /v1/ids/{id}`; none when it names nothing (404).
pub async fn ids(env: &Env, caller: &Caller, id: &str) -> Result<Option<Vec<Value>>, Error> {
    let path = format!("/ids/{}", encode_uri_component(id));
    let request = Request {
        caller: Some(caller),
        ..Request::get(&path)
    };
    let answer = forward_with(&Vigie::load(env)?, &request, false).await?;
    if answer.status == 404 {
        return Ok(None);
    }
    if !answer.ok() {
        return Err(failure(&answer));
    }
    match serde_json::from_str(&answer.body) {
        Ok(Value::Array(hits)) => Ok(Some(hits)),
        _ => Err(Error::internal("Vigie's ids are not a list")),
    }
}

#[cfg(test)]
mod tests {
    use super::vigie_argv;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn the_project_goes_and_a_to_do_s_prefix_with_it() {
        assert_eq!(
            vigie_argv(
                "todo postpone",
                &argv(&[
                    "todo",
                    "postpone",
                    "--project",
                    "/p",
                    "--id",
                    "todo:Ab",
                    "--for=2d"
                ])
            ),
            argv(&["todo", "postpone", "--id", "Ab", "--for=2d"])
        );
        assert_eq!(
            vigie_argv(
                "todo undo",
                &argv(&["todo", "undo", "--project=/p", "--id=todo:Ab"])
            ),
            argv(&["todo", "undo", "--id=Ab"])
        );
    }
}
