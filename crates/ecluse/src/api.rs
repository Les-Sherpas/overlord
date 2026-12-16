//! The HTTP API, on `listen` (loopback by default). Every route but `/healthz` needs a bearer token (reads show the
//! titles of private pull requests, and on GKE the API sits behind a public Gateway), made by
//! `ecluse token add <name>` (stored hashed).
//!
//! | Call | Effect |
//! |---|---|
//! | `GET /healthz` | 200 while every queue had a pass that went through in the last five poll intervals, else 503 |
//! | `GET /v1/queues` | each queue: its settings, state, entries in order (each with its queue checks on its candidate, `checks`), its last landings and ejections |
//! | `GET /v1/entries/{id}` | one entry |
//! | `POST /v1/entries` `{repo, base, pr, head_sha, title?, message?, requested_by?}` | admit and queue; 201 with the entry, 200 when it already was, 409 with the reason it cannot be |
//! | `DELETE /v1/entries/{id}?reason=` | take it out (`dequeued`) |

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ci;
use crate::config::{CHECK_NAME, QueueConfig};
use crate::engine::Engine;
use crate::model::{CheckState, CheckStatus, QueueKey, RepoName};

#[derive(Clone)]
pub struct ApiState {
    pub engine: Engine,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub checks: ChecksCache,
}

impl std::fmt::Debug for ApiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiState")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}

pub fn router(state: ApiState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/queues", get(queues))
        .route("/v1/entries", axum::routing::post(enqueue))
        .route("/v1/entries/{id}", get(entry).delete(dequeue))
        .with_state(state)
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": message.into()}))).into_response()
}

fn internal(e: &overlord_core::Error) -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR, e.message())
}

/// The name of the bearer token on the request, or the status and reason to answer.
fn caller(s: &ApiState, headers: &HeaderMap) -> Result<String, (StatusCode, String)> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "a bearer token is required (ecluse token add <name>)".to_owned(),
            )
        })?;
    match s.engine.store().token_name(token.trim()) {
        Ok(Some(name)) => Ok(name),
        Ok(None) => Err((StatusCode::UNAUTHORIZED, "unknown token".to_owned())),
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e.message().to_owned())),
    }
}

async fn healthz(State(s): State<ApiState>) -> Response {
    let now = (s.now)();
    let health = s.engine.health();
    let stale_after = i64::try_from(s.engine.config().poll_seconds * 5).unwrap_or(i64::MAX);
    let mut ok = true;
    let mut queues = Vec::new();
    for q in &s.engine.config().queues {
        let h = health.get(&q.key).cloned().unwrap_or_default();
        let fresh = h.last_ok.is_some_and(|t| now - t <= stale_after);
        ok &= fresh;
        queues.push(
            json!({"queue": q.key.to_string(), "last_ok": h.last_ok, "last_error": h.last_error}),
        );
    }
    let status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(json!({"ok": ok, "queues": queues}))).into_response()
}

/// Every queue as `GET /v1/queues` and `ecluse status --json` show it.
pub fn queues_json(engine: &Engine) -> Result<Value, overlord_core::Error> {
    let health = engine.health();
    let mut out = Vec::new();
    for q in &engine.config().queues {
        let st = engine.store().queue_state(&q.key)?;
        out.push(json!({
            "queue": q.key.to_string(),
            "repo": q.key.repo.to_string(),
            "base": q.key.base,
            "depth": st.depth.unwrap_or(q.depth),
            "configured_depth": q.depth,
            "paused": st.paused,
            "halted": st.halted,
            "reds": st.reds,
            "queue_checks": q.queue_checks,
            "admission_checks": q.admission_checks,
            "label": q.label,
            "health": health.get(&q.key),
            "entries": engine.store().active(&q.key)?,
            "recent": engine.store().recent(&q.key, 20)?,
        }));
    }
    Ok(Value::Array(out))
}

async fn queues(State(s): State<ApiState>, headers: HeaderMap) -> Response {
    if let Err((status, why)) = caller(&s, &headers) {
        return error(status, why);
    }
    let mut v = match queues_json(&s.engine) {
        Ok(v) => v,
        Err(e) => return internal(&e),
    };
    let now = (s.now)();
    let mut shown = Vec::new();
    if let Value::Array(queues) = &mut v {
        for (q, json) in s.engine.config().queues.iter().zip(queues.iter_mut()) {
            let Some(Value::Array(entries)) = json.get_mut("entries") else {
                continue;
            };
            for entry in entries {
                let checks = match entry.get("candidate").and_then(Value::as_str) {
                    Some(candidate) => {
                        shown.push(candidate.to_owned());
                        candidate_checks(&s, q, candidate, now).await
                    }
                    None => Vec::new(),
                };
                entry["checks"] = json!(checks);
            }
        }
    }
    s.checks.retain(&shown);
    Json(v).into_response()
}

async fn entry(State(s): State<ApiState>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    if let Err((status, why)) = caller(&s, &headers) {
        return error(status, why);
    }
    match s.engine.store().entry(id) {
        Ok(Some(e)) => Json(e).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, format!("no entry {id}")),
        Err(e) => internal(&e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnqueueBody {
    repo: String,
    base: String,
    pr: u64,
    head_sha: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    requested_by: String,
}

async fn enqueue(
    State(s): State<ApiState>,
    headers: HeaderMap,
    body: Result<Json<EnqueueBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let name = match caller(&s, &headers) {
        Ok(n) => n,
        Err((status, why)) => return error(status, why),
    };
    let Json(b) = match body {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let repo = match RepoName::parse(&b.repo) {
        Ok(r) => r,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.message()),
    };
    let key = QueueKey { repo, base: b.base };
    let by = if b.requested_by.is_empty() {
        format!("api:{name}")
    } else {
        format!("api:{name} for {}", b.requested_by)
    };
    let now = (s.now)();
    let before = s
        .engine
        .store()
        .active(&key)
        .is_ok_and(|a| a.iter().any(|e| e.pr == b.pr));
    match s
        .engine
        .enqueue(&key, b.pr, &b.head_sha, &b.title, &b.message, &by, now)
        .await
    {
        Ok(Ok(e)) => {
            let status = if before {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (status, Json(e)).into_response()
        }
        Ok(Err(why)) => error(StatusCode::CONFLICT, why),
        Err(e) => internal(&e),
    }
}

#[derive(Debug, Deserialize)]
struct DequeueQuery {
    #[serde(default)]
    reason: String,
}

async fn dequeue(
    State(s): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<DequeueQuery>,
) -> Response {
    let name = match caller(&s, &headers) {
        Ok(n) => n,
        Err((status, why)) => return error(status, why),
    };
    let why = if q.reason.is_empty() {
        format!("dequeued by {name}")
    } else {
        format!("{} ({name})", q.reason)
    };
    match s.engine.dequeue(id, &why, (s.now)()).await {
        Ok(Ok(e)) => Json(e).into_response(),
        Ok(Err(why)) => error(StatusCode::CONFLICT, why),
        Err(e) => internal(&e),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    use super::*;
    use crate::config::Config;
    use crate::github::{BoxFuture, CheckRun, Forge, MergeAnswer};
    use crate::model::{CheckState, Pull};
    use crate::store::Store;

    /// A forge that knows one open pull request, #5 at `h5`, and nothing else; every commit's checks are a pending
    /// `ci/lint`, a green `ci/test` and écluse's own, and `reads` counts the times they were asked.
    struct OnePull {
        reads: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl Forge for OnePull {
        fn git_token<'a>(
            &'a self,
            _: &'a RepoName,
        ) -> BoxFuture<'a, Result<Option<String>, overlord_core::Error>> {
            Box::pin(async { Ok(None) })
        }
        fn open_pulls<'a>(
            &'a self,
            _: &'a RepoName,
            _: &'a str,
        ) -> BoxFuture<'a, Result<Vec<Pull>, overlord_core::Error>> {
            Box::pin(async { Ok(vec![]) })
        }
        fn pull<'a>(
            &'a self,
            _: &'a RepoName,
            n: u64,
        ) -> BoxFuture<'a, Result<Pull, overlord_core::Error>> {
            Box::pin(async move {
                Ok(Pull {
                    number: n,
                    open: true,
                    merged: false,
                    draft: false,
                    head_sha: "h5".into(),
                    base_ref: "main".into(),
                    title: "t".into(),
                    body: String::new(),
                    labels: vec![],
                    merge_commit_sha: None,
                })
            })
        }
        fn checks<'a>(
            &'a self,
            _: &'a RepoName,
            _: &'a str,
        ) -> BoxFuture<'a, Result<Vec<CheckState>, overlord_core::Error>> {
            Box::pin(async { Ok(vec![]) })
        }
        fn merge<'a>(
            &'a self,
            _: &'a RepoName,
            _: u64,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, MergeAnswer> {
            Box::pin(async { MergeAnswer::Failed("no".into()) })
        }
        fn check_run<'a>(
            &'a self,
            _: &'a RepoName,
            _: &'a str,
            _: Option<u64>,
            _: &'a CheckRun,
        ) -> BoxFuture<'a, Result<u64, overlord_core::Error>> {
            Box::pin(async { Ok(1) })
        }
        fn comment<'a>(
            &'a self,
            _: &'a RepoName,
            _: u64,
            _: &'a str,
        ) -> BoxFuture<'a, Result<(), overlord_core::Error>> {
            Box::pin(async { Ok(()) })
        }
        fn remove_label<'a>(
            &'a self,
            _: &'a RepoName,
            _: u64,
            _: &'a str,
        ) -> BoxFuture<'a, Result<(), overlord_core::Error>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn app() -> (Router, Store) {
        let (app, store, _, _) = app_with("[[queue]]\nrepo = \"o/r\"\nbase = \"main\"\n");
        (app, store)
    }

    /// The API over `config`, its store, the forge's count of checks reads, and the clock it reads (settable).
    fn app_with(
        config: &str,
    ) -> (
        Router,
        Store,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicI64>,
    ) {
        let config = Config::parse(config).unwrap();
        let store = Store::in_memory().unwrap();
        store.add_token("overlord", "tok", 0).unwrap();
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let engine = Engine::new(
            Arc::new(config),
            store.clone(),
            Arc::new(OnePull {
                reads: Arc::clone(&reads),
            }),
            std::env::temp_dir(),
        );
        let clock = Arc::new(std::sync::atomic::AtomicI64::new(100));
        let at = Arc::clone(&clock);
        (
            router(ApiState {
                engine,
                now: Arc::new(move || at.load(std::sync::atomic::Ordering::SeqCst)),
                checks: ChecksCache::default(),
            }),
            store,
            reads,
            clock,
        )
    }

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json");
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn writes_need_a_known_token_and_a_queue_takes_a_pull_request_once() {
        let (app, _) = app();
        let body = json!({"repo": "o/r", "base": "main", "pr": 5, "head_sha": "h5", "title": "feat: x (#5)"});
        assert_eq!(
            call(&app, "POST", "/v1/entries", None, body.clone())
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(&app, "POST", "/v1/entries", Some("nope"), body.clone())
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        let (status, e) = call(&app, "POST", "/v1/entries", Some("tok"), body.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            (e["state"].as_str(), e["requested_by"].as_str()),
            (Some("queued"), Some("api:overlord"))
        );
        assert_eq!(
            call(&app, "POST", "/v1/entries", Some("tok"), body).await.0,
            StatusCode::OK
        );
        let stale = json!({"repo": "o/r", "base": "main", "pr": 5, "head_sha": "old"});
        let (status, why) = call(&app, "POST", "/v1/entries", Some("tok"), stale).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(why["error"].as_str().unwrap().contains("queued at h5"));
        assert_eq!(
            call(&app, "GET", "/v1/queues", None, Value::Null).await.0,
            StatusCode::UNAUTHORIZED,
            "reads show private pull requests: they need the token too"
        );
        let (status, queues) = call(&app, "GET", "/v1/queues", Some("tok"), Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(queues[0]["entries"][0]["pr"], 5);
        let id = e["id"].as_i64().unwrap();
        let path = format!("/v1/entries/{id}");
        assert_eq!(
            call(&app, "GET", &path, None, Value::Null).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(&app, "GET", &path, Some("tok"), Value::Null).await.1["pr"],
            5
        );
        assert_eq!(
            call(&app, "GET", "/v1/entries/999", Some("tok"), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn a_bad_body_is_a_400_naming_the_field() {
        let (app, _) = app();
        let (status, why) = call(
            &app,
            "POST",
            "/v1/entries",
            Some("tok"),
            json!({"repo": "o/r"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(why["error"].as_str().unwrap().contains("base"), "{why}");
        let bad_repo = json!({"repo": "nope", "base": "main", "pr": 1, "head_sha": "h"});
        assert_eq!(
            call(&app, "POST", "/v1/entries", Some("tok"), bad_repo)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn health_is_503_until_every_queue_had_a_pass() {
        let (app, _) = app();
        let (status, body) = call(&app, "GET", "/healthz", None, Value::Null).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["queues"][0]["queue"], "o/r#main");
    }
}
