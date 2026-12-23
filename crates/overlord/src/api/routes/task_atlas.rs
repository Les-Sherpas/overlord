//! Owner-web Dependency Atlas: one read-only SQLite snapshot, no probes, provider calls, historical replay or writes.

mod evidence;
mod graph;
mod model;
mod progress;

use std::io::{self, Write};

use axum::body::Body;
use axum::extract::{RawQuery, Request};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use overlord_core::time::iso;
use overlord_db::Db;
use rusqlite::{Transaction, TransactionBehavior};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::gate::read;
use crate::api::http::{ApiError, Call, Principal, Reply, Shared};
use crate::api::schema;
use crate::plugins::api::PLUGIN_HEADER;

use graph::{BuildError, Projection, Visibility};
use model::AtlasResponse;

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_SCOPE_CHARS: usize = 1024;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
struct AtlasScope {
    /// Exact workspace key, never a project within the workspace or a host-wide fallback; at most 1,024 Unicode characters.
    #[param(min_length = 1, max_length = 1024, pattern = r"^[^\u0000]+$")]
    project: String,
}

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(task_atlas)))
}

/// Outside the auth gate so a denied response is private and not cacheable either.
pub(in crate::api) async fn cache_policy(request: Request, next: Next) -> Response {
    let atlas = request.uri().path() == "/tasks/atlas";
    let mut response = next.run(request).await;
    if atlas {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }
    response
}

#[utoipa::path(
    get,
    path = "/tasks/atlas",
    tag = "reads",
    security(("session" = [])),
    description = "CI refs decorate a wait, not topology or settlement. Join only to the same-scope owner reader sample already accepted before this Atlas request started, with matching owner, link, phase and SHA. Main also requires matching nonempty sample_key values in the reference and the owner reader. Version the captured reader sample by receipt, not by value equality: if it is replaced, omit CI until a fresh Atlas read validates the replacement. Never join newer owner data to an earlier Atlas proof, even when the SHA matches. Stale Atlas samples do not authorize actions.",
    params(AtlasScope),
    responses(
        (status = 200, description = "Fresh authorized dependency facts, or a typed over-limit answer without graph data", body = AtlasResponse),
        (status = 400, description = "Malformed workspace scope", body = schema::Error),
        (status = 401, description = "No authenticated session or token", body = schema::Error),
        (status = 403, description = "Only the signed-in owner's web panel can open Atlas", body = schema::Error),
        (status = 404, description = "No such workspace", body = schema::Error),
        (status = 503, description = "Atlas could not read a fresh sample; the server does not replay an old graph", body = schema::Error)
    )
)]
async fn task_atlas(call: Call, RawQuery(query): RawQuery) -> Result<Reply, ApiError> {
    let owner = matches!(
        (&call.principal, &call.deps.web),
        (Some(Principal::Session { subject, .. }), Some(web)) if subject == &web.subject
    );
    if !call.from_web_session() || !owner || call.headers.contains_key(PLUGIN_HEADER) {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            "Atlas is available only in the signed-in owner's web panel",
        ));
    }
    // Unlike the general API query extractor's first-value policy, Atlas refuses ambiguous scope.
    let workspace = workspace_scope(query.as_deref().unwrap_or(""))?;
    let deps = call.deps;
    let bytes = tokio::task::spawn_blocking(move || {
        // The daemon already admitted this database. The guard drops before the sibling reads its snapshot.
        let db = deps.db().open_read_only_sibling()?;
        read_snapshot(
            &db,
            &workspace,
            deps.token.as_bytes(),
            || deps.now(),
            Visibility::OWNER,
        )
    })
    .await
    .map_err(|_| unavailable())?
    .map_err(|e| match e {
        BuildError::UnknownWorkspace => ApiError::http(StatusCode::NOT_FOUND, "No such workspace"),
        BuildError::OverLimit | BuildError::Unavailable => unavailable(),
    })?;
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    Ok(Reply::raw(response))
}

fn workspace_scope(raw: &str) -> Result<String, ApiError> {
    let malformed = || ApiError::Invalid("Malformed workspace scope".to_owned());
    // Form decoding is lossy for invalid UTF-8 by default. Check escapes before decoding so no malformed scope
    // can alias a recorded key, including keys with valid whitespace or the literal replacement character.
    if raw.as_bytes().iter().enumerate().any(|(at, &byte)| {
        byte == b'%'
            && !raw
                .as_bytes()
                .get(at + 1..at + 3)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
    }) || percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .is_err()
    {
        return Err(malformed());
    }
    let AtlasScope { project } = serde_urlencoded::from_str(raw).map_err(|_| malformed())?;
    // JSON Schema maxLength (and the generated validator) counts Unicode characters, not UTF-16 units.
    if project.is_empty()
        || project.chars().take(MAX_SCOPE_CHARS + 1).count() > MAX_SCOPE_CHARS
        || project.contains('\0')
    {
        return Err(malformed());
    }
    Ok(project)
}

fn unavailable() -> ApiError {
    ApiError::http(StatusCode::SERVICE_UNAVAILABLE, "Atlas sample unavailable")
}

fn read_snapshot(
    db: &Db,
    workspace: &str,
    key: &[u8],
    now: impl FnOnce() -> f64,
    visibility: Visibility<'_>,
) -> Result<Vec<u8>, BuildError> {
    if key.is_empty() {
        return Err(BuildError::Unavailable);
    }
    let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Deferred)?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM workspaces WHERE key=?1)",
        [workspace],
        |row| row.get::<_, bool>(0),
    )? {
        return Err(BuildError::UnknownWorkspace);
    }
    let now = now();
    let as_of = iso(Some(now)).ok_or(BuildError::Unavailable)?;
    let mut projection = Projection::new(workspace, key, visibility);
    let observed = projection
        .read_tasks(db)
        .and_then(|()| evidence::read(db, &mut projection, now))
        .and_then(|()| progress::attach(db, workspace, &mut projection))
        .and_then(|()| projection.finish(as_of.clone(), graph::vocab(db, workspace)?));
    let snapshot = match observed {
        Ok(snapshot) => Some(snapshot),
        Err(BuildError::OverLimit) => None,
        Err(error) => return Err(error),
    };
    tx.commit()?;
    if let Some(snapshot) = snapshot {
        match encode(&snapshot, MAX_BODY_BYTES) {
            Ok(bytes) => return Ok(bytes),
            Err(BuildError::OverLimit) => (),
            Err(error) => return Err(error),
        }
    }
    encode(
        &AtlasResponse::OverLimit {
            workspace: workspace.to_owned(),
            as_of,
        },
        MAX_BODY_BYTES,
    )
}

fn encode(response: &AtlasResponse, limit: usize) -> Result<Vec<u8>, BuildError> {
    let mut out = BoundedJson {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut out, response).map_err(|error| {
        if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
            BuildError::OverLimit
        } else {
            BuildError::Unavailable
        }
    })?;
    Ok(out.bytes)
}

struct BoundedJson {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for BoundedJson {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if self.bytes.len() + data.len() > self.bytes.capacity() {
            let capacity = (self.bytes.capacity() * 2)
                .max(self.bytes.len() + data.len())
                .min(self.limit);
            self.bytes.reserve_exact(capacity - self.bytes.len());
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
