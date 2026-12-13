//! One session's events as Server-Sent Events, joined to its transcript read; and the
//! transcript read itself, `GET /sessions/{id}/transcript`, which the join starts from.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::json::repr;

use crate::api::auth::sessions::live_session;
use crate::api::events::{Alive, EventsOptions, events_from, open_events};
use crate::api::session_tree::live_branch;
use crate::api::transcript::{
    EntryCursor, Transcript, decode_cursor, read_transcript_file, transcript_before, transcript_of,
};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Path, Query};
use crate::api::gate::read;
use crate::api::{ApiError, Call, Principal, Reply, Shared, ok, schema};
use crate::config::panel::internal_notices;
use crate::rpc::watch::decode_watch_cursor;
use crate::store::sessions::session_file_of;
use crate::store::sessions::{Session, find_session};

/// TS `eventsAfter`'s refinement, in `z.prettifyError`'s words.
const EVENTS_AFTER: &str =
    "after is neither a transcript cursor nor an event id this API handed out";
/// TS `TranscriptQuery`'s refinement of `after`.
const TRANSCRIPT_AFTER: &str = "after is not a cursor this API handed out";
/// `before`'s refinement: a transcript's `before`, never with `after`.
const TRANSCRIPT_BEFORE: &str = "before is not a cursor this API handed out";
const TRANSCRIPT_BOTH: &str = "before and after cannot be given together";

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(session_transcript)))
        .routes(read().on(routes!(session_events)))
}

/// A transcript read's query: the session's workspace when the name is not enough, and the cursor to read after, or
/// the `before` of a page whose page above to read.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct TranscriptQuery {
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    project: Option<String>,
    #[param(nullable = false)]
    after: Option<String>,
    #[param(nullable = false)]
    before: Option<String>,
}

/// An event stream's query: the session's workspace, and where it starts.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct EventsQuery {
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    project: Option<String>,
    #[param(nullable = false)]
    after: Option<schema::EventsAfter>,
}

/// A zod refinement that failed: at the query's `after`, or at the root (a bare header value).
fn refused_after(message: &str, at_query: bool) -> ApiError {
    refused_at(message, at_query.then_some("after"))
}

/// A zod refinement that failed, at the query's `field` or at the root.
fn refused_at(message: &str, field: Option<&str>) -> ApiError {
    ApiError::Invalid(match field {
        Some(field) => format!("✖ {message}\n  → at {field}"),
        None => format!("✖ {message}"),
    })
}

/// A session's stream lives as long as its session: each heartbeat follows the id through its rotations, and the
/// stream ends once the session is revoked or expired. A bearer's has nothing to check.
pub(crate) fn session_alive(deps: &Shared, principal: Option<&Principal>) -> Option<Alive> {
    let Some(Principal::Session { session_id, .. }) = principal else {
        return None;
    };
    deps.web.as_ref()?;
    let deps = Arc::clone(deps);
    let mut id = Some(session_id.clone());
    Some(Box::new(move || {
        id = id.as_deref().and_then(|current| {
            let now = deps.now();
            live_session(&deps.db(), current, now).ok().flatten()
        });
        id.is_some()
    }))
}

#[utoipa::path(
    get,
    path = "/sessions/{id}/events",
    tag = "events",
    params(("id" = String, Path), EventsQuery),
    responses(
        (status = 200, description = "The session's events, joined to the transcript read the cursor names", body = schema::SessionEvent, content_type = "text/event-stream"),
        (status = 400, description = "The cursor or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The session host refused it", body = schema::Error),
        (status = 503, description = "The session's child cannot be watched", body = schema::Error)
    )
)]
async fn session_events(
    call: Call,
    Query(EventsQuery { project, after }): Query<EventsQuery>,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let query_after = after.as_ref().map(|after| after.0.as_str());
    let valid = |text: &str| decode_watch_cursor(text).is_some() || decode_cursor(text).is_some();
    if query_after.is_some_and(|a| !valid(a)) {
        return Err(refused_after(EVENTS_AFTER, true));
    }
    // `Last-Event-ID` is how an EventSource resumes: the same cursor as `after`, and it wins.
    let header = call.header("last-event-id");
    if header.is_some_and(|h| !valid(h)) {
        return Err(refused_after(EVENTS_AFTER, false));
    }
    let given = header.or(query_after);
    let rec = {
        let db = call.deps.db();
        let Some(rec) = find_session(&db, &id, project.as_deref())? else {
            return Err(Error::NotFound(format!("no session {}", repr(&id))).into());
        };
        rec
    };
    let start = events_from(given)?;
    let internal = internal_notices(&call.deps.db(), &rec.workspace)?;
    let options = EventsOptions {
        alive: session_alive(&call.deps, call.principal.as_ref()),
        internal_notices: internal,
        ..EventsOptions::default()
    };
    let open = open_events(call.deps.rpc.as_ref(), &rec.name, start, options).await?;
    Ok(Reply::raw(open.response().await))
}

/// The session `name` (in `key` when given), or 404.
fn record_of(deps: &Shared, name: &str, key: Option<&str>) -> Result<Session, Error> {
    find_session(&deps.db(), name, key)?.ok_or_else(|| {
        let within = key.map_or_else(String::new, |k| format!(" in {}", repr(k)));
        Error::NotFound(format!("no session {}{within}", repr(name)))
    })
}

/// The session `name`'s record, its session file and whether its workspace shows internal notices: the session its host
/// reports, else the one its workspace last recorded for it (a stopped session's transcript still reads); 404 without
/// either.
pub(crate) async fn transcript_source(
    deps: &Shared,
    name: &str,
    key: Option<&str>,
) -> Result<(Session, String, bool), ApiError> {
    let rec = record_of(deps, name, key)?;
    // A session its host runs no child for reads its recorded session.
    let reply = deps.rpc.status(&rec.name).await?;
    let live = if reply.known {
        reply.status.and_then(|s| s.session)
    } else {
        None
    };
    let (session, internal) = {
        let db = deps.db();
        let session = match live {
            Some(session) => Some(session),
            None => session_file_of(&db, &rec.workspace, &rec.name)?,
        };
        (session, internal_notices(&db, &rec.workspace)?)
    };
    let Some(session) = session else {
        return Err(Error::NotFound(format!("no session recorded for {}", repr(name))).into());
    };
    Ok((rec, session, internal))
}

/// The session's transcript after `after`, or the page above `before` ([`transcript_source`]).
#[utoipa::path(
    get,
    path = "/sessions/{id}/transcript",
    tag = "reads",
    params(("id" = String, Path), TranscriptQuery),
    responses(
        (status = 200, description = "The session's transcript after the given cursor, its latest page without one, or the page above `before`", body = crate::api::transcript::Transcript),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such session, or no session recorded for it", body = schema::Error)
    )
)]
async fn session_transcript(
    call: Call,
    Query(TranscriptQuery {
        project,
        after,
        before,
    }): Query<TranscriptQuery>,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    let after = match after.as_deref() {
        Some(text) => {
            Some(decode_cursor(text).ok_or_else(|| refused_after(TRANSCRIPT_AFTER, true))?)
        }
        None => None,
    };
    let before = match before.as_deref() {
        Some(text) => Some(
            decode_cursor(text)
                .filter(|c| c.held == 0)
                .ok_or_else(|| refused_at(TRANSCRIPT_BEFORE, Some("before")))?,
        ),
        None => None,
    };
    if let Some(before) = before {
        if after.is_some() {
            return Err(refused_at(TRANSCRIPT_BOTH, None));
        }
        let (_, session, internal) =
            transcript_source(&call.deps, &name, project.as_deref()).await?;
        let page =
            tokio::task::spawn_blocking(move || transcript_before(&session, &before, internal))
                .await
                .map_err(Error::internal)?;
        return ok(page);
    }
    ok(read_transcript(&call.deps, &name, project.as_deref(), after.as_ref()).await?)
}

/// The session `name`'s transcript after `after` ([`transcript_source`]), on the branch its conversation is on.
pub(crate) async fn read_transcript(
    deps: &Shared,
    name: &str,
    key: Option<&str>,
    after: Option<&EntryCursor>,
) -> Result<Transcript, ApiError> {
    let (record, session, internal) = transcript_source(deps, name, key).await?;
    let read = read_transcript_file(&session, after);
    // The leaf a rewind moved lives in the agent only; the file names the branch it was on.
    let live = match (&read, after) {
        (Some(read), None) => {
            let since = read.entries.iter().rev().find_map(|line| line.id.clone());
            live_branch(deps.rpc.as_ref(), &record.name, since).await
        }
        _ => None,
    };
    Ok(transcript_of(
        &session,
        after,
        internal,
        read,
        live.as_ref(),
    ))
}
