//! The Memory page: what the workspace's local memory holds (`GET /memory`), listed newest first or ranked by a query
//! through the recall `overlord memory search` runs, and the deletion of a retained row (`POST /memory/{id}/delete`).
//! A row indexed from a ticket, note, pin or transcript is refused: the next index pass would write it again.

use std::sync::Arc;

use overlord_core::Error;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Path, Query};
use crate::api::gate::{audited, read};
use crate::api::schema::{self, MemoryQuery, Project};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok};
use crate::hindsight::bank::VERB_TIMEOUT;
use crate::memory::browse::{self, Filter, PAGE_MAX};
use crate::memory::corpus::Source;
use crate::memory::embed::{embedder_for, reranker_for};
use crate::memory::index::open_db;
use crate::memory::recall::{Hit, Request, Stage};
use crate::memory::store::StoredDoc;
use crate::memory::{Backend, backend, refused_off};
use crate::store::workspaces::assert_workspace;

const PAGE_DEFAULT: i64 = 20;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(memory_read)))
        .routes(audited("memory.delete", Target::Param("id")).on(routes!(memory_delete)))
}

#[derive(Debug, Deserialize)]
struct MemoryPath {
    id: i64,
}

fn sources_of(text: Option<&str>) -> Result<Vec<Source>, ApiError> {
    text.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| {
            Source::ALL
                .into_iter()
                .find(|s| s.as_str() == name)
                .ok_or_else(|| {
                    ApiError::Invalid(format!(
                        "source: {name:?} is none of subject, note, pin, session, retain"
                    ))
                })
        })
        .collect()
}

fn row(doc: &StoredDoc, hit: Option<(usize, &Hit)>) -> schema::MemoryRow {
    let why = browse::undeletable(&doc.source);
    schema::MemoryRow {
        id: doc.id,
        source: doc.source.clone(),
        reference: doc.reference.clone(),
        subject: doc
            .tags
            .iter()
            .find_map(|t| t.strip_prefix("subject:"))
            .map(str::to_owned),
        ts: doc.ts,
        text: doc.text.clone(),
        tags: doc.tags.clone(),
        deletable: why.is_none(),
        undeletable_reason: why.map(str::to_owned),
        rank: hit.map(|(rank, _)| rank),
        lexical: hit
            .and_then(|(_, h)| h.lexical)
            .map(|(rank, score)| schema::MemoryRanking { rank, score }),
        vector: hit
            .and_then(|(_, h)| h.vector)
            .map(|(rank, score)| schema::MemoryRanking {
                rank,
                score: f64::from(score),
            }),
        rrf: hit.map(|(_, h)| h.rrf),
        rerank: hit.and_then(|(_, h)| h.rerank).map(f64::from),
        score: hit.map(|(_, h)| h.score),
    }
}

fn stage_text(stage: &Stage) -> String {
    match stage {
        Stage::Used => "used".to_owned(),
        Stage::Skipped(why) => format!("skipped: {why}"),
    }
}

fn unavailable(backend: schema::MemoryBackendName, reason: &str) -> schema::MemoryPage {
    schema::MemoryPage {
        backend,
        reason: Some(reason.to_owned()),
        query: String::new(),
        docs: 0,
        total: 0,
        vector: None,
        rerank: None,
        rows: Vec::new(),
    }
}

/// The workspace's memory rows: newest first under the source and time filter, or, with a query, its hits ranked by the local index's keyword and meaning search (the scores that ranked each); while `memory.backend` is off or hindsight, the reason there is nothing to list
#[utoipa::path(
    get,
    path = "/memory",
    tag = "memory",
    params(MemoryQuery),
    responses(
        (status = 200, description = "The rows, or why there are none", body = schema::MemoryPage),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn memory_read(call: Call, Query(q): Query<MemoryQuery>) -> Result<Reply, ApiError> {
    let env = call.deps.env.clone();
    let key = q.project.clone();
    let filter = Filter {
        sources: sources_of(q.source.as_deref())?,
        since: q.since,
        until: q.until,
    };
    let limit = usize::try_from(q.limit.unwrap_or(PAGE_DEFAULT))
        .unwrap_or(1)
        .clamp(1, PAGE_MAX);
    let offset = usize::try_from(q.offset.unwrap_or(0)).unwrap_or(0);
    let query = q.q.unwrap_or_default().trim().to_owned();
    let db = open_db(&env)?;
    assert_workspace(&db, &key)?;
    match backend(&db, &key)? {
        Backend::Off => {
            return ok(unavailable(
                schema::MemoryBackendName::Off,
                refused_off().message(),
            ));
        }
        Backend::Hindsight => {
            return ok(unavailable(
                schema::MemoryBackendName::Hindsight,
                "memory.backend is hindsight: the memory lives in the remote Hindsight bank, which this page can neither list nor search. Set it to local to browse the local index",
            ));
        }
        Backend::Local => {}
    }
    let docs: usize = crate::memory::store::counts(&db, &key, None)?
        .iter()
        .map(|c| c.1)
        .sum();
    if query.is_empty() {
        let (found, total) = browse::list(&db, &key, &filter, limit, offset)?;
        let rows: Vec<_> = found.iter().map(|d| row(d, None)).collect();
        return ok(schema::MemoryPage {
            backend: schema::MemoryBackendName::Local,
            reason: None,
            query: String::new(),
            docs,
            total,
            vector: None,
            rerank: None,
            rows,
        });
    }
    let request = Request {
        key: key.clone(),
        query: query.clone(),
        limit,
        embedder: embedder_for(&env, &db, &key),
        reranker: reranker_for(&env, &db, &key),
        deadline: VERB_TIMEOUT,
    };
    let found = browse::find(db, request, &filter, limit).await?;
    let rows: Vec<_> = found
        .hits
        .iter()
        .enumerate()
        .map(|(at, hit)| row(&hit.doc, Some((at + 1, hit))))
        .collect();
    ok(schema::MemoryPage {
        backend: schema::MemoryBackendName::Local,
        reason: None,
        query,
        docs,
        total: rows.len(),
        vector: Some(stage_text(&found.vector)),
        rerank: Some(stage_text(&found.rerank)),
        rows,
    })
}

/// Delete one retained memory row of the workspace and its index entry; a row indexed from a ticket, note, pin or transcript is refused with the reason, since the next index pass would write it again. Only the user's panel deletes
#[utoipa::path(
    post,
    path = "/memory/{id}/delete",
    tag = "memory",
    params(("id" = i64, Path, minimum = 1), Project),
    responses(
        (status = 200, description = "The row is deleted", body = schema::MemoryDeleted),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such row in this workspace", body = schema::Error),
        (status = 409, description = "Refused: a derived row, or not the user's panel", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn memory_delete(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(MemoryPath { id }): Path<MemoryPath>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's panel deletes a memory row")?;
    let deps = Arc::clone(&call.deps);
    tokio::task::spawn_blocking(move || {
        let db = deps.db();
        assert_workspace(&db, &key)?;
        browse::delete(&db, &key, id)
    })
    .await
    .map_err(Error::internal)??;
    ok(schema::MemoryDeleted { id })
}
