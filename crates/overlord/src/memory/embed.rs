//! Local memory embeddings: in-process ONNX, Mimic's HTTP endpoint, or an exact OMP embedding model. When the
//! chosen embedder is unavailable, memory can still search by keywords. The reranker runs locally.

use std::borrow::Cow;
use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::http::{HttpClient, JSON_CONTENT_TYPE};
use overlord_core::json::js_trim;
use overlord_core::{Env, Error, RealExec};
use overlord_db::Db;
use serde_json::{Value, json};

use super::local_model;
use super::query::normalize;
use crate::config::stored::{
    MEMORY_API_MODEL, MEMORY_API_MODEL_DEFAULT, MEMORY_EMBEDDER, MEMORY_EMBEDDERS, MEMORY_RERANK,
    stored_value,
};
use crate::mimic::MimicError;
use crate::mimic::config;
use crate::mimic::gateway::http_error;
use crate::model::gateway;
use crate::rpc::backend::BoxFuture;
use crate::store::stored::{stored_choice, stored_text};
use crate::watcher::call::Transport;

/// One embeddings request's patience.
const API_TIMEOUT: Duration = Duration::from_secs(30);
// A batch of 32 documents can return high-dimensional vectors as decimal JSON.
const API_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;

const MIMIC_PREFIX: &str = "mimic/";

/// Returns the persisted selector for a raw Mimic embedding ID, if it can round-trip unchanged.
pub(crate) fn mimic_embedding_selector(raw: &str) -> Option<Cow<'_, str>> {
    if raw.is_empty() || raw.trim() != raw || js_trim(raw) != raw {
        None
    } else if raw.contains('/') {
        Some(Cow::Owned(format!("{MIMIC_PREFIX}{raw}")))
    } else {
        Some(Cow::Borrowed(raw))
    }
}

/// Returns whether a native embedding ID can be persisted without selecting Mimic instead.
pub(crate) fn is_native_embedding_selector(selector: &str) -> bool {
    selector.trim() == selector
        && js_trim(selector) == selector
        && !selector.starts_with(MIMIC_PREFIX)
        && selector
            .split_once('/')
            .is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty())
}

/// Turns text into unit vectors, every one of an embedder's of one length (384 for BGE small; the API model's own).
pub trait Embedder: Send + Sync + Debug {
    /// What `memory_docs.embedding_model` records: vectors of two models are never compared.
    fn model(&self) -> &str;
    /// One vector per text, in order; `query` marks questions (some models embed those differently from passages).
    fn embed(&self, texts: Vec<String>, query: bool) -> BoxFuture<'_, Vec<Vec<f32>>>;
}

/// Scores how well each doc answers a query, more exactly than a vector distance can.
pub trait Reranker: Send + Sync + Debug {
    /// One score per doc, in order; higher is more relevant.
    fn rerank(&self, query: String, docs: Vec<String>) -> BoxFuture<'_, Vec<f32>>;
    /// Make the model ready for recalls, downloading it if need be: what an index pass does, a recall never does.
    fn prepare(&self) -> BoxFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// BGE small in this process.
pub struct LocalEmbedder {
    env: Env,
}

impl Debug for LocalEmbedder {
    // Not derived: an `Env`'s `Debug` prints every variable it holds.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalEmbedder").finish_non_exhaustive()
    }
}

impl Embedder for LocalEmbedder {
    fn model(&self) -> &'static str {
        "local:bge-small-en-v1.5"
    }

    fn embed(&self, texts: Vec<String>, query: bool) -> BoxFuture<'_, Vec<Vec<f32>>> {
        Box::pin(async move {
            let env = self.env.clone();
            tokio::task::spawn_blocking(move || local_model::embed_blocking(&env, texts, query))
                .await
                .map_err(Error::internal)?
                .map_err(Error::internal)
        })
    }
}

/// Jina reranker v1 turbo in this process.
pub struct LocalReranker {
    env: Env,
}

impl Debug for LocalReranker {
    // Not derived: an `Env`'s `Debug` prints every variable it holds.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalReranker").finish_non_exhaustive()
    }
}

impl Reranker for LocalReranker {
    fn prepare(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let env = self.env.clone();
            tokio::task::spawn_blocking(move || local_model::prepare_reranker_blocking(&env))
                .await
                .map_err(Error::internal)?
                .map_err(Error::internal)
        })
    }

    fn rerank(&self, query: String, docs: Vec<String>) -> BoxFuture<'_, Vec<f32>> {
        Box::pin(async move {
            let env = self.env.clone();
            tokio::task::spawn_blocking(move || local_model::rerank_blocking(&env, &query, docs))
                .await
                .map_err(Error::internal)?
                .map_err(Error::internal)
        })
    }
}

/// Mimic's OpenAI-shaped `POST {mimic.url}/v1/embeddings`, as the watcher's call reaches Mimic: `mimic.url` and its key.
pub struct ApiEmbedder {
    env: Env,
    http: Arc<dyn Transport>,
    api_model: String,
    model: String,
}

impl Debug for ApiEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiEmbedder")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl ApiEmbedder {
    /// `api_model` is the raw ID Mimic's route takes. Vectors are recorded under
    /// `mimic:<api_model>`: another id embeds the corpus again, and a recall never compares vectors of two lengths.
    pub fn new(env: Env, http: Arc<dyn Transport>, api_model: &str) -> ApiEmbedder {
        ApiEmbedder {
            env,
            http,
            model: format!("mimic:{api_model}"),
            api_model: api_model.to_owned(),
        }
    }
}

#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "f64 JSON numbers to the f32 vectors store"
)]
fn narrow(x: f64) -> f32 {
    x as f32
}

/// The request body for `texts`, in the `OpenAI` embeddings shape. No `dimensions`: the model's own length is taken.
pub fn api_request(api_model: &str, texts: &[String]) -> Value {
    json!({ "model": api_model, "input": texts })
}

/// The unit vectors of an embeddings answer, in input order (`data[].index`): one per text, none empty, all of one
/// length.
pub fn api_vectors(answer: &Value, expected: usize) -> Result<Vec<Vec<f32>>, String> {
    let data = answer
        .get("data")
        .and_then(Value::as_array)
        .ok_or("the embeddings answer has no data list")?;
    let mut slots: Vec<Option<Vec<f32>>> = vec![None; expected];
    for (position, item) in data.iter().enumerate() {
        let index = item
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .unwrap_or(position);
        let vector: Vec<f32> = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or("an embeddings item has no embedding")?
            .iter()
            .map(|x| {
                x.as_f64()
                    .map(narrow)
                    .ok_or("an embedding holds a non-number")
            })
            .collect::<Result<_, _>>()?;
        if vector.is_empty() {
            return Err("an embedding is empty".to_owned());
        }
        let slot = slots
            .get_mut(index)
            .ok_or("the embeddings answer holds more vectors than texts")?;
        *slot = Some(normalize(vector));
    }
    let vectors = slots
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("the embeddings answer holds fewer vectors than texts")?;
    let length = vectors.first().map_or(0, Vec::len);
    if let Some(other) = vectors.iter().find(|v| v.len() != length) {
        return Err(format!(
            "the embeddings answer holds vectors of {length} and of {} dimensions",
            other.len()
        ));
    }
    Ok(vectors)
}

impl Embedder for ApiEmbedder {
    fn model(&self) -> &str {
        &self.model
    }

    fn embed(&self, texts: Vec<String>, _query: bool) -> BoxFuture<'_, Vec<Vec<f32>>> {
        Box::pin(async move {
            let mimic = config::load(&self.env).map_err(|e| Error::internal(e.report()))?;
            let url = format!("{}/v1/embeddings", mimic.url);
            let authorization = format!("Bearer {}", mimic.key);
            let headers = [
                ("content-type", JSON_CONTENT_TYPE),
                ("authorization", authorization.as_str()),
            ];
            let body = api_request(&self.api_model, &texts).to_string();
            let reply = self
                .http
                .send("POST", &url, &headers, Some(body), API_TIMEOUT)
                .await
                .map_err(|e| {
                    Error::internal(
                        MimicError::Unreachable {
                            url: mimic.url.clone(),
                            why: e.message().to_owned(),
                        }
                        .report(),
                    )
                })?;
            if !reply.ok() {
                return Err(Error::internal(
                    MimicError::Status {
                        url: mimic.url.clone(),
                        status: reply.status,
                        text: http_error(reply.status, &reply.body),
                    }
                    .report(),
                ));
            }
            let answer: Value = serde_json::from_str(&reply.body).map_err(|e| {
                Error::internal(format!(
                    "Mimic at {} answered embeddings that are not JSON: {e}",
                    mimic.url
                ))
            })?;
            api_vectors(&answer, texts.len()).map_err(Error::internal)
        })
    }
}

struct OmpEmbedder {
    env: Env,
    selector: String,
    namespace: String,
}

impl Debug for OmpEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OmpEmbedder")
            .field("selector", &self.selector)
            .finish_non_exhaustive()
    }
}

impl Embedder for OmpEmbedder {
    fn model(&self) -> &str {
        &self.namespace
    }

    fn embed(&self, texts: Vec<String>, _query: bool) -> BoxFuture<'_, Vec<Vec<f32>>> {
        Box::pin(async move {
            let count = texts.len();
            let request = api_request(&self.selector, &texts);
            let exec = RealExec::new(self.env.clone());
            let reply = gateway::infer(
                &exec,
                &self.env,
                gateway::Route::Embeddings,
                &request,
                API_TIMEOUT,
                API_OUTPUT_LIMIT,
            )
            .await
            .map_err(Error::internal)?;
            if reply.status != 200 {
                return Err(Error::internal(reply.diagnostic()));
            }
            if reply.body.get("model").and_then(Value::as_str) != Some(self.selector.as_str()) {
                return Err(Error::internal(
                    "OMP embeddings answered with a different model",
                ));
            }
            api_vectors(&reply.body, count).map_err(Error::internal)
        })
    }
}

/// The embedder workspace `key`'s `memory.embedder` names, or why there is none.
pub fn embedder_for(env: &Env, db: &Db, key: &str) -> Result<Arc<dyn Embedder>, String> {
    embedder_with_http(env, db, key, || {
        Ok(Arc::new(
            HttpClient::new(env).map_err(|e| e.message().to_owned())?,
        ))
    })
}

fn embedder_with_http(
    env: &Env,
    db: &Db,
    key: &str,
    http: impl FnOnce() -> Result<Arc<dyn Transport>, String>,
) -> Result<Arc<dyn Embedder>, String> {
    let choice = stored_choice(db, key, MEMORY_EMBEDDER, MEMORY_EMBEDDERS, "local")
        .map_err(|e| e.message().to_owned())?;
    match choice {
        "off" => Err(format!("{MEMORY_EMBEDDER} is off")),
        "api" => {
            let stored = stored_text(db, key, MEMORY_API_MODEL, MEMORY_API_MODEL_DEFAULT)
                .map_err(|e| e.message().to_owned())?;
            let selected = match stored.trim() {
                "" => MEMORY_API_MODEL_DEFAULT,
                model => model,
            };
            let mimic_id = selected
                .strip_prefix(MIMIC_PREFIX)
                .or_else(|| (!selected.contains('/')).then_some(selected));
            if let Some(id) = mimic_id {
                if id.is_empty() {
                    return Err(format!("{MEMORY_API_MODEL} must name a model"));
                }
                config::load(env).map_err(|e| e.report())?;
                return Ok(Arc::new(ApiEmbedder::new(env.clone(), http()?, id)));
            }
            if !is_native_embedding_selector(selected) {
                return Err(format!("{MEMORY_API_MODEL} must name a model"));
            }
            Ok(Arc::new(OmpEmbedder {
                env: env.clone(),
                namespace: format!("omp:{selected}"),
                selector: selected.to_owned(),
            }))
        }
        _ => {
            local_model::availability(env)?;
            Ok(Arc::new(LocalEmbedder { env: env.clone() }))
        }
    }
}

/// The reranker, or why there is none: `memory.rerank` off, or no ONNX Runtime library.
pub fn reranker_for(env: &Env, db: &Db, key: &str) -> Result<Arc<dyn Reranker>, String> {
    let on = stored_value(db, key, MEMORY_RERANK).map_err(|e| e.message().to_owned())?;
    if on == "off" {
        return Err(format!("{MEMORY_RERANK} is off"));
    }
    local_model::availability(env)?;
    Ok(Arc::new(LocalReranker { env: env.clone() }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::memory::test_db;
    use crate::store::stored::store_value;

    fn answer(vectors: &[(u64, usize)]) -> Value {
        let data: Vec<Value> = vectors
            .iter()
            .map(|(index, len)| json!({"index": index, "embedding": vec![0.5; *len]}))
            .collect();
        json!({ "data": data })
    }

    #[test]
    fn the_request_names_the_model_and_asks_for_no_dimension() {
        assert_eq!(
            api_request("potion-base-8M", &["a".to_owned(), "b".to_owned()]),
            json!({"model": "potion-base-8M", "input": ["a", "b"]})
        );
    }

    #[test]
    fn answers_are_put_back_in_input_order_as_unit_vectors_of_the_models_own_length() {
        let reply = json!({"data": [
            {"index": 1, "embedding": [0.0, 2.0]},
            {"index": 0, "embedding": [3.0, 4.0]},
        ]});
        assert_eq!(
            api_vectors(&reply, 2).unwrap(),
            vec![vec![0.6, 0.8], vec![0.0, 1.0]]
        );
        assert_eq!(api_vectors(&answer(&[(0, 256)]), 1).unwrap()[0].len(), 256);
    }

    #[test]
    fn a_wrong_count_a_mixed_dimension_or_a_wrong_shape_is_refused_saying_which() {
        let mixed = api_vectors(&answer(&[(0, 256), (1, 384)]), 2).unwrap_err();
        assert!(mixed.contains("of 256 and of 384 dimensions"), "{mixed}");
        assert!(
            api_vectors(&answer(&[(0, 0)]), 1)
                .unwrap_err()
                .contains("empty")
        );
        assert!(
            api_vectors(&answer(&[(0, 384)]), 2)
                .unwrap_err()
                .contains("fewer")
        );
        assert!(
            api_vectors(&answer(&[(0, 384), (1, 384)]), 1)
                .unwrap_err()
                .contains("more vectors")
        );
        assert!(api_vectors(&json!({}), 1).unwrap_err().contains("no data"));
        assert!(
            api_vectors(&json!({"data": [{"index": 0}]}), 1)
                .unwrap_err()
                .contains("no embedding")
        );
    }

    #[test]
    fn off_and_an_unconfigured_api_leave_no_embedder_and_say_why() {
        let (db, key) = test_db();
        let home = tempfile::tempdir().unwrap();
        let env = Env::for_tests().with("HOME", home.path().to_string_lossy());
        store_value(&db, &key, MEMORY_EMBEDDER, "off", 0.0).unwrap();
        assert!(
            embedder_for(&env, &db, &key)
                .unwrap_err()
                .contains("memory.embedder is off")
        );
        store_value(&db, &key, MEMORY_EMBEDDER, "api", 0.0).unwrap();
        assert!(
            embedder_for(&env, &db, &key)
                .unwrap_err()
                .contains("Mimic is not set up")
        );
        store_value(&db, &key, MEMORY_RERANK, "off", 0.0).unwrap();
        assert!(
            reranker_for(&env, &db, &key)
                .unwrap_err()
                .contains("memory.rerank is off")
        );
    }

    use overlord_core::http::Reply;
    use std::sync::Mutex;

    /// A transport that answers once with `reply` and records the request.
    struct Canned {
        reply: Mutex<Option<Result<Reply, Error>>>,
        seen: Mutex<Vec<(String, String, String)>>,
    }

    impl Transport for Canned {
        fn send<'a>(
            &'a self,
            _method: &'a str,
            url: &'a str,
            headers: &'a [(&'a str, &'a str)],
            body: Option<String>,
            _timeout: Duration,
        ) -> BoxFuture<'a, Reply> {
            let auth = headers
                .iter()
                .find(|(name, _)| *name == "authorization")
                .map_or(String::new(), |(_, v)| (*v).to_owned());
            self.seen
                .lock()
                .unwrap()
                .push((url.to_owned(), auth, body.unwrap_or_default()));
            let reply = self.reply.lock().unwrap().take().unwrap();
            Box::pin(async move { reply })
        }
    }

    fn mimic_env(home: &std::path::Path) -> Env {
        let env = Env::for_tests()
            .with("HOME", home.to_string_lossy())
            .with("OVERLORD_STATE_DIR", home.join("state").to_string_lossy())
            .with("OVERLORD_MIMIC_URL", "http://mimic.test");
        config::write_key(&env, "secret").unwrap();
        env
    }

    #[test]
    fn legacy_and_qualified_mimic_embedding_models_keep_their_vector_namespace() {
        let (db, key) = test_db();
        let home = tempfile::tempdir().unwrap();
        let env = mimic_env(home.path());
        store_value(&db, &key, MEMORY_EMBEDDER, "api", 0.0).unwrap();
        for model in ["", "potion-base-8M", "mimic/potion-base-8M"] {
            store_value(&db, &key, MEMORY_API_MODEL, model, 0.0).unwrap();
            assert_eq!(
                embedder_for(&env, &db, &key).unwrap().model(),
                "mimic:potion-base-8M"
            );
        }
    }

    #[test]
    fn native_and_mimic_catalog_ids_cannot_select_the_wrong_backend() {
        let (db, key) = test_db();
        let home = tempfile::tempdir().unwrap();
        let env = mimic_env(home.path());
        store_value(&db, &key, MEMORY_EMBEDDER, "api", 0.0).unwrap();
        for (raw, expected) in [
            ("potion-base-8M", "potion-base-8M"),
            ("vendor/embed", "mimic/vendor/embed"),
            ("mimic/embed", "mimic/mimic/embed"),
        ] {
            let selector = mimic_embedding_selector(raw).unwrap();
            assert_eq!(selector, expected);
            store_value(&db, &key, MEMORY_API_MODEL, &selector, 0.0).unwrap();
            assert_eq!(
                embedder_for(&env, &db, &key).unwrap().model(),
                format!("mimic:{raw}")
            );
        }

        assert!(is_native_embedding_selector("vendor/embed"));
        assert!(!is_native_embedding_selector("mimic/embed"));
        assert!(mimic_embedding_selector(" ").is_none());
        store_value(&db, &key, MEMORY_API_MODEL, "vendor/embed", 0.0).unwrap();
        assert_eq!(
            embedder_for(&env, &db, &key).unwrap().model(),
            "omp:vendor/embed"
        );
    }

    async fn embed_with(
        selector: &str,
        reply: Result<Reply, Error>,
    ) -> (Result<Vec<Vec<f32>>, Error>, Vec<(String, String, String)>) {
        let home = tempfile::tempdir().unwrap();
        let transport = Arc::new(Canned {
            reply: Mutex::new(Some(reply)),
            seen: Mutex::new(Vec::new()),
        });
        let (db, key) = test_db();
        store_value(&db, &key, MEMORY_EMBEDDER, "api", 0.0).unwrap();
        store_value(&db, &key, MEMORY_API_MODEL, selector, 0.0).unwrap();
        let env = mimic_env(home.path());
        let embedder = embedder_with_http(&env, &db, &key, || Ok(transport.clone())).unwrap();
        let out = embedder
            .embed(vec!["a".to_owned(), "b".to_owned()], true)
            .await;
        let seen = transport.seen.lock().unwrap().clone();
        (out, seen)
    }

    fn reply(status: u16, body: &str) -> Reply {
        Reply {
            status,
            retry_after: None,
            body: body.to_owned(),
        }
    }

    #[tokio::test]
    async fn the_api_embedder_posts_to_mimic_with_its_key_and_reads_the_vectors() {
        let body = answer(&[(0, 384), (1, 384)]).to_string();
        let selector = mimic_embedding_selector("vendor/embed").unwrap();
        let (out, seen) = embed_with(&selector, Ok(reply(200, &body))).await;
        assert_eq!(out.unwrap().len(), 2);
        assert_eq!(seen[0].0, "http://mimic.test/v1/embeddings");
        assert_eq!(seen[0].1, "Bearer secret");
        assert_eq!(
            serde_json::from_str::<Value>(&seen[0].2).unwrap(),
            json!({"model": "vendor/embed", "input": ["a", "b"]})
        );
    }

    #[tokio::test]
    async fn the_api_embedder_says_what_went_wrong_in_mimics_words() {
        let model = "potion-base-8M";
        let (out, _) = embed_with(model, Ok(reply(401, "{}"))).await;
        assert!(out.unwrap_err().message().contains("refused its key"));
        let (out, _) = embed_with(model, Ok(reply(404, "{}"))).await;
        assert!(
            out.unwrap_err()
                .message()
                .contains("Mimic at http://mimic.test answered")
        );
        let (out, _) = embed_with(model, Err(Error::refused("connection refused"))).await;
        assert!(
            out.unwrap_err()
                .message()
                .contains("Mimic unreachable at http://mimic.test")
        );
        let (out, _) = embed_with(model, Ok(reply(200, "not json"))).await;
        assert!(out.unwrap_err().message().contains("not JSON"));
        let (out, _) = embed_with(model, Ok(reply(200, r#"{"data":[]}"#))).await;
        assert!(out.unwrap_err().message().contains("fewer vectors"));
    }
}
