//! A todo's triage actions: state, level, postpone, undo, send, investigate, hand-off, seen, and the bulk hand-off
//! with its audit.

use overlord_core::Error;
use overlord_core::http::encode_uri_component;
use serde_json::{Value, json};

use super::IdPath;
use super::cells::{fit_cells, string_width};
use crate::api::auth::audit::{AuditEntry, audit};
use crate::api::extract::{Json, Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, BulkAction, Project, wire_name};
use crate::store::tickets::{self, NewTicket};
use crate::vigie::client::{Request, Timeout};
use crate::vigie::forward;
use crate::vigie::handoff::{HandoffOut, hand_off};

/// The status a todo's display cells are cut to, in cells.
const STATUS_CELLS: usize = 60;

#[utoipa::path(
    post,
    path = "/todos/{id}/state",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::TodoStateBody),
    responses(
        (status = 200, description = "The todo in its new state", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todo_state(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::TodoStateBody>,
) -> Result<Reply, ApiError> {
    let state = wire_name(&body.state);
    let sent = match &body.note {
        Some(note) => json!({ "state": state, "note": note }),
        None => json!({ "state": state }),
    };
    let reply = todo_forwarded(&call, &key, &id, "/state", Some(sent), Timeout::Mutation).await?;
    Ok(reply.detail(state))
}

/// the user's hand on a todo's level, as `overlord todo set-level`: journalled, so Undo takes it back. The audit's detail
/// says the move, `MEDIUM→HIGH`.
#[utoipa::path(
    post,
    path = "/todos/{id}/level",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::TodoLevelBody),
    responses(
        (status = 200, description = "The todo at its new level", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todo_level(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::TodoLevelBody>,
) -> Result<Reply, ApiError> {
    let level = wire_name(&body.level);
    let sent = json!({ "level": level });
    let reply = todo_forwarded(&call, &key, &id, "/level", Some(sent), Timeout::Mutation).await?;
    Ok(reply.detail(format!("→{level}")))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/postpone",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::PostponeBody),
    responses(
        (status = 200, description = "The todo, hidden until its window elapses", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todo_postpone(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
    Json(body): Json<schema::PostponeBody>,
) -> Result<Reply, ApiError> {
    let window = wire_name(&body.window);
    let sent = json!({ "window": window });
    let reply =
        todo_forwarded(&call, &key, &id, "/postpone", Some(sent), Timeout::Mutation).await?;
    Ok(reply.detail(window))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/undo",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The todo back in its state before the last change", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todo_undo(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    todo_forwarded(&call, &key, &id, "/undo", None, Timeout::Mutation).await
}

/// The most ids a bulk hand-off takes: it waits on one notice per id. The other actions take 1000
/// (`schema::BulkBody`).
const BULK_HAND_OFF_MAX: usize = 20;

/// A bulk body's fields, each with the action it belongs to.
fn check_bulk(body: &schema::BulkBody) -> Result<(), ApiError> {
    let field = |action: BulkAction, name: &str, present: bool, field: &str| {
        if body.action == action && !present {
            Err(ApiError::Invalid(format!("action {name} needs {field}")))
        } else if body.action != action && present {
            Err(ApiError::Invalid(format!(
                "{field} goes with action {name} only"
            )))
        } else {
            Ok(())
        }
    };
    field(BulkAction::State, "state", body.state.is_some(), "state")?;
    if body.action != BulkAction::State && body.note.is_some() {
        return Err(ApiError::Invalid(
            "note goes with action state only".to_owned(),
        ));
    }
    field(BulkAction::Level, "level", body.level.is_some(), "level")?;
    field(
        BulkAction::Postpone,
        "postpone",
        body.window.is_some(),
        "window",
    )?;
    if body.action == BulkAction::HandOff && body.ids.len() > BULK_HAND_OFF_MAX {
        return Err(ApiError::Invalid(format!(
            "hand-off takes at most {BULK_HAND_OFF_MAX} ids per call, got {}",
            body.ids.len()
        )));
    }
    Ok(())
}

/// One id's outcome as the audit holds it: its id, whether it was done, the refusal's status (0 when done), and the
/// audit row's detail.
struct Done {
    id: String,
    ok: bool,
    status: u64,
    detail: String,
}

/// The refusal of a Vigie answer that does not fit its type.
fn fits_not(why: &serde_json::Error) -> Error {
    Error::refused(format!("Vigie answered what does not fit: {why}"))
}

/// A bulk hand-off: each id handed to the main session here, a refused one not stopping the others. The answer is the one
/// Vigie's bulk gives: per id, the to-do as it is now or the status and words of the refusal.
async fn bulk_hand_off(call: &Call, key: &str, ids: &[String]) -> Vec<(schema::BulkResult, Done)> {
    let caller = crate::vigie::forward::caller_of(call);
    let swarm = &call.deps.swarm;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        let done = async {
            let out = hand_off(
                &call.deps.env,
                &caller,
                &swarm.db,
                swarm.notify.as_ref(),
                key,
                id,
                call.now(),
            )
            .await?;
            let todo = crate::vigie::verbs::todo(&call.deps.env, &caller, key, &out.todo).await?;
            let todo: schema::Todo = serde_json::from_value(todo).map_err(|why| fits_not(&why))?;
            Ok::<_, Error>((
                schema::BulkResult::Done {
                    id: id.clone(),
                    ok: schema::True,
                    todo,
                },
                Done {
                    id: id.clone(),
                    ok: true,
                    status: 0,
                    detail: out.todo,
                },
            ))
        }
        .await;
        results.push(match done {
            Ok(done) => done,
            Err(e) => {
                let e = ApiError::from(e);
                let (status, error) = (e.status().as_u16(), e.message().to_owned());
                (
                    schema::BulkResult::Refused {
                        id: id.clone(),
                        ok: schema::False,
                        status,
                        error: error.clone(),
                    },
                    Done {
                        id: id.clone(),
                        ok: false,
                        status: u64::from(status),
                        detail: error,
                    },
                )
            }
        });
    }
    results
}

/// The audit detail a forwarded bulk id's own route writes: the state, `→LEVEL`, the window, the id of a hand-off.
fn bulk_detail(body: &schema::BulkBody, id: &str) -> String {
    match body.action {
        BulkAction::State => body.state.as_ref().map_or_default(wire_name),
        BulkAction::Level => format!("→{}", body.level.as_ref().map_or_default(wire_name)),
        BulkAction::Postpone => body.window.as_ref().map_or_default(wire_name),
        BulkAction::HandOff => id.to_owned(),
        BulkAction::Undo => String::new(),
    }
}

/// `body` as Vigie takes it.
fn bulk_sent(body: &schema::BulkBody) -> Value {
    let mut sent = serde_json::Map::new();
    sent.insert("action".into(), json!(wire_name(&body.action)));
    sent.insert("ids".into(), json!(body.ids));
    if let Some(state) = &body.state {
        sent.insert("state".into(), json!(wire_name(state)));
    }
    if let Some(note) = &body.note {
        sent.insert("note".into(), json!(note));
    }
    if let Some(level) = &body.level {
        sent.insert("level".into(), json!(wire_name(level)));
    }
    if let Some(window) = &body.window {
        sent.insert("window".into(), json!(wire_name(window)));
    }
    Value::Object(sent)
}

/// One audit row per id, as the id's own route would have written it: its verb, `todo <id>`, `ok`, or `refused` (`error`
/// for a crash) with the words of the refusal.
fn bulk_audit(call: &Call, action: &str, results: &[Done]) {
    let db = call.deps.db();
    for Done {
        id,
        ok,
        status,
        detail,
    } in results
    {
        audit(
            &db,
            &AuditEntry {
                subject: Some(call.subject()),
                verb: format!("todo.{action}"),
                target: Some(format!("todo {id}")),
                ip: call.ip.clone(),
                outcome: match (*ok, *status) {
                    (true, _) => "ok",
                    (false, 500..) => "error",
                    (false, _) => "refused",
                },
                detail: Some(detail.clone()),
            },
            call.now(),
        );
    }
}

/// One action over several todos at once, for the panel's selection: one call spends one token of the session's action
/// buckets where one call per todo would spend one each. Each id is audited as its own route would audit it, and
/// answered in `ids` order: the todo as it is now, or the status and words its own route would have answered.
#[utoipa::path(
    post,
    path = "/todos/bulk",
    tag = "panel",
    params(Project),
    request_body(content = schema::BulkBody),
    responses(
        (status = 200, description = "Each id's outcome, in ids order: the todo as it is now, or the status and words its own route would have answered", body = schema::BulkResults),
        (status = 400, description = "A bad action, a field that does not go with it, or more ids than the action takes", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todos_bulk(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::BulkBody>,
) -> Result<Reply, ApiError> {
    check_bulk(&body)?;
    forward::workspace(&call, &key)?;
    let action = wire_name(&body.action);
    if body.action == BulkAction::HandOff {
        let (results, done): (Vec<_>, Vec<_>) = bulk_hand_off(&call, &key, &body.ids)
            .await
            .into_iter()
            .unzip();
        bulk_audit(&call, &action, &done);
        return Ok(ok(schema::BulkResults { results })?.unaudited(true));
    }
    let query = [("viewer", key.as_str())];
    let request = Request {
        query: &query,
        body: Some(bulk_sent(&body).to_string()),
        ..Request::new("POST", "/todos/bulk", Timeout::Bulk)
    };
    let forwarded = forward::send_as(&call, request, true).await?;
    if !forwarded.ok() {
        // A refusal of the whole call keeps the route's own `todo.bulk` row.
        return forwarded.into_reply();
    }
    let answer: schema::BulkResults = forwarded.answer()?;
    let done: Vec<Done> = answer
        .results
        .iter()
        .map(|result| match result {
            schema::BulkResult::Done { id, .. } => Done {
                id: id.clone(),
                ok: true,
                status: 0,
                detail: bulk_detail(&body, id),
            },
            schema::BulkResult::Refused {
                id, status, error, ..
            } => Done {
                id: id.clone(),
                ok: false,
                status: u64::from(*status),
                detail: error.clone(),
            },
        })
        .collect();
    bulk_audit(&call, &action, &done);
    // An answer without per-id results keeps the route's own `todo.bulk` row.
    let unaudited = !done.is_empty();
    Ok(ok(answer)?.unaudited(unaudited))
}

#[utoipa::path(
    post,
    path = "/todos/send",
    tag = "panel",
    params(Project),
    request_body(content = schema::TodoSendBody),
    responses(
        (status = 200, description = "The new todo, recorded from the panel", body = schema::Todo),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todo_send(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::TodoSendBody>,
) -> Result<Reply, ApiError> {
    forward::workspace(&call, &key)?;
    let sent = json!({
        "title": body.title,
        "text": body.text,
        "source": "panel",
        "recorded_by": "panel",
    });
    let query = [("viewer", key.as_str())];
    let request = Request {
        query: &query,
        body: Some(sent.to_string()),
        ..Request::new("POST", "/todos", Timeout::Mutation)
    };
    let forwarded = forward::send_as(&call, request, true).await?;
    if !forwarded.ok() {
        return forwarded.into_reply();
    }
    let todo: schema::Todo = forwarded.answer()?;
    let id = todo.id.clone();
    Ok(ok(todo)?.detail(id))
}

#[utoipa::path(
    post,
    path = "/todos/{id}/investigate",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "A ticket investigate-<id> opened on the todo, and the todo in progress", body = schema::Investigating),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer; or the ticket was opened and Vigie did not move the todo (the text says so: set it in progress by hand)", body = schema::Error)
    )
)]
pub(super) async fn todo_investigate(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    investigate(&call, &key, &id).await
}

/// The ticket's status text: the todo's id and its text cut to the status line.
fn investigate_status(id: &str, text: &str) -> String {
    let short = if string_width(text) > STATUS_CELLS {
        format!("{}…", fit_cells(text, STATUS_CELLS))
    } else {
        text.to_owned()
    };
    format!("investigate: {id} — {short}")
}

/// `POST /api/todos/{id}/investigate` (§4.4): the to-do is read from Vigie (404 and every
/// other refusal pass through); the ticket `investigate-<id>` is opened here, a refusal leaving the to-do untouched;
/// then Vigie sets the to-do in progress. A failure of the last step after the first is the 503 that says the ticket is
/// open and the to-do was not moved.
async fn investigate(call: &Call, key: &str, id: &str) -> Result<Reply, ApiError> {
    forward::workspace(call, key)?;
    let path = format!("/todos/{}", encode_uri_component(id));
    let query = [("viewer", key)];
    let read = Request {
        query: &query,
        ..Request::get(&path)
    };
    let read = forward::send_as(call, read, true).await?;
    if !read.ok() {
        return read.into_reply();
    }
    let found: schema::Todo = read.answer()?;
    let (todo_id, todo_text) = (found.id, found.text);
    let slug = format!("investigate-{todo_id}");
    {
        let db = call.deps.db();
        tickets::add(
            &db,
            key,
            &NewTicket {
                slug: &slug,
                title: &todo_text,
                body: &investigate_status(&todo_id, &todo_text),
                ..NewTicket::default()
            },
            call.now(),
        )?;
    }
    let path = format!("/todos/{}/investigate", encode_uri_component(&todo_id));
    let request = Request {
        body: Some(json!({ "workspace": key, "slug": slug }).to_string()),
        ..Request::new("POST", &path, Timeout::Mutation)
    };
    let moved = match forward::send_as(call, request, true).await {
        Ok(answer) if answer.ok() => {
            return answer
                .reply::<schema::Investigating>()
                .map(|reply| reply.detail(slug));
        }
        Ok(answer) => crate::vigie::verbs::failure(&answer).message().to_owned(),
        Err(e) => e.message().to_owned(),
    };
    Err(Error::Unavailable(format!(
        "ticket {slug} opened, todo not moved: {moved}; set it in progress by hand"
    ))
    .into())
}

#[utoipa::path(
    post,
    path = "/todos/{id}/hand-off",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "One notice to the main session, from the user, with the whole finding, then the todo in progress; an undo does not recall the notice, and a hand-off run again after a failed state write tells her again", body = HandoffOut),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such todo", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Overlord did not take the notice; or Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todo_hand_off(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(IdPath { id }): Path<IdPath>,
) -> Result<Reply, ApiError> {
    forward::workspace(&call, &key)?;
    let swarm = &call.deps.swarm;
    let out = hand_off(
        &call.deps.env,
        &crate::vigie::forward::caller_of(&call),
        &swarm.db,
        swarm.notify.as_ref(),
        &key,
        &id,
        call.now(),
    )
    .await?;
    let id = out.todo.clone();
    Ok(ok(out)?.detail(id))
}

#[utoipa::path(
    post,
    path = "/todos/seen",
    tag = "panel",
    params(Project),
    request_body(content = schema::SeenBody),
    responses(
        (status = 200, description = "How many of the todos were marked seen", body = schema::Seen),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 409, description = "Refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
pub(super) async fn todos_seen(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Json(body): Json<schema::SeenBody>,
) -> Result<Reply, ApiError> {
    // Only the user's own panel ever marked a todo seen: no CLI verb does, so no session marks one for them.
    call.user_only("only the user's panel marks a todo seen: no CLI verb does")?;
    forward::workspace(&call, &key)?;
    let request = Request {
        body: Some(json!({ "ids": body.ids }).to_string()),
        ..Request::new("POST", "/todos/seen", Timeout::Mutation)
    };
    forward::send_as(&call, request, false)
        .await?
        .reply::<schema::Seen>()
}

/// A todo's action forwarded to `POST /v1/todos/<id><tail>` once the workspace is known, the workspace as the viewer
/// whose ticket slugs the answer's `subjects` holds; `tickets` removed.
async fn todo_forwarded(
    call: &Call,
    key: &str,
    id: &str,
    tail: &str,
    body: Option<Value>,
    timeout: Timeout,
) -> Result<Reply, ApiError> {
    forward::workspace(call, key)?;
    let path = format!("/todos/{}{tail}", encode_uri_component(id));
    let query = [("viewer", key)];
    let request = Request {
        query: &query,
        body: body.map(|body| body.to_string()),
        ..Request::new("POST", &path, timeout)
    };
    forward::send_as(call, request, true)
        .await?
        .reply::<schema::Todo>()
}
