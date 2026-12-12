//! The local models: BGE small (embeddings) and Jina reranker v1 turbo (cross-encoder rerank), ONNX on the CPU through
//! fastembed, loaded on first use and kept for the process. Weights download once into `<overlord root>/models`, outside
//! the agent dir so backups do not carry them. Only an index pass (`overlord memory init`, the `memory.index` job)
//! downloads: a recall, a dispatch's included, loads a model only once a pass has fetched it ([`ready`]), so it never
//! waits on the network.
//!
//! ONNX Runtime comes in per target: macOS links pyke's prebuilt build; Linux loads Microsoft's `libonnxruntime.so`
//! at run time from `$ORT_DYLIB_PATH`, else `<install dir>/lib/` (pyke's build needs glibc 2.38, which Debian
//! bookworm lacks). Without the library there are no local models ([`availability`] says why), never a panic: the
//! `ort` loader panics on a missing library, so it is only called on a path that exists.
//!
//! A failed load (offline first run, a corrupt cache) is remembered for [`RETRY_AFTER`], so a recall does not retry a
//! download every time. Every call here blocks: run it through `spawn_blocking`.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use fastembed::{
    AutoDevicePolicy, EmbeddingModel, RerankInitOptions, RerankerModel, TextEmbedding,
    TextInitOptions, TextRerank,
};
use overlord_core::Env;
use overlord_core::version::overlord_root;

/// The embedding model's name, as `memory_docs.embedding_model` records it (with its provider prefix).
pub const EMBED_MODEL: &str = "bge-small-en-v1.5";
/// The rerank model's name, for its marker.
pub const RERANK_MODEL: &str = "jina-reranker-v1-turbo-en";
/// BGE's retrieval instruction: queries (not passages) are embedded with it.
const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
/// How long a failed model load is remembered.
const RETRY_AFTER: Duration = Duration::from_secs(300);

/// Where the weights are cached.
pub fn model_dir(env: &Env) -> PathBuf {
    overlord_root(env).join("models")
}

/// The file an index pass writes once `name` loaded: its weights are on disk.
fn ready_marker(env: &Env, name: &str) -> PathBuf {
    model_dir(env).join(format!(".ready-{name}"))
}

/// Whether a pass has downloaded model `name`.
pub fn ready(env: &Env, name: &str) -> bool {
    ready_marker(env, name).is_file()
}

fn mark_ready(env: &Env, name: &str) {
    let marker = ready_marker(env, name);
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&marker, b"") {
        tracing::info!("memory: cannot write {}: {e}", marker.display());
    }
}

/// What a recall that finds model `name` not downloaded answers.
fn not_downloaded(name: &str) -> String {
    format!("the {name} model is not downloaded yet (`overlord memory init` downloads it)")
}

/// The ONNX Runtime library Linux loads: `$ORT_DYLIB_PATH`, else `<install dir>/lib/libonnxruntime.so`.
#[cfg(target_os = "linux")]
fn runtime_library(env: &Env) -> PathBuf {
    env.get("ORT_DYLIB_PATH")
        .filter(|p| !p.is_empty())
        .map_or_else(
            || {
                overlord_core::version::install_dir(env)
                    .join("lib")
                    .join("libonnxruntime.so")
            },
            PathBuf::from,
        )
}

/// Whether local models can run here: `Ok`, or what is missing.
pub fn availability(env: &Env) -> Result<(), String> {
    if env.get("OVERLORD_UNDER_TEST").is_some() {
        return Err("local models do not run under test".to_owned());
    }
    #[cfg(target_os = "linux")]
    {
        let library = runtime_library(env);
        if !library.is_file() {
            return Err(format!(
                "the ONNX Runtime library is not at {} (set ORT_DYLIB_PATH, or use memory.embedder api)",
                library.display()
            ));
        }
    }
    let _ = env;
    Ok(())
}

/// The ONNX Runtime environment over the loaded library (Linux), made once per process and handed to every model:
/// `ort` allows one environment per process. A failure is the same on every call.
#[cfg(target_os = "linux")]
fn runtime(env: &Env) -> Result<ort::environment::Environment, String> {
    static LOADED: std::sync::OnceLock<Result<ort::environment::Environment, String>> =
        std::sync::OnceLock::new();
    LOADED
        .get_or_init(|| {
            availability(env)?;
            let library = runtime_library(env);
            let failed = |e: &dyn std::fmt::Display| {
                format!(
                    "the ONNX Runtime library {} did not load: {e}",
                    library.display()
                )
            };
            let builder = ort::init_from(&library).map_err(|e| failed(&e))?;
            builder.build().map_err(|e| failed(&e))
        })
        .clone()
}

enum Slot<T> {
    Empty,
    Ready(T),
    Failed(Instant, String),
}

/// A model loaded on first use and kept, or the failure of its last load until [`RETRY_AFTER`] has passed.
struct Lazy<T>(Mutex<Slot<T>>);

impl<T> Lazy<T> {
    const fn new() -> Lazy<T> {
        Lazy(Mutex::new(Slot::Empty))
    }

    /// Run `run` on the model, loading it first when needed. `gate` is a reason not to load: a model not loaded yet
    /// then answers it, without remembering it as a failure, and so does a slot another thread holds (an index pass
    /// downloading the model): a gated call never waits on the lock.
    fn with<R>(
        &self,
        gate: Option<String>,
        load: impl FnOnce() -> Result<T, String>,
        run: impl FnOnce(&mut T) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut slot = match &gate {
            None => self.0.lock().unwrap_or_else(PoisonError::into_inner),
            Some(why) => match self.0.try_lock() {
                Ok(slot) => slot,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => return Err(why.clone()),
            },
        };
        if let Some(why) = gate
            && !matches!(&*slot, Slot::Ready(_))
        {
            return Err(why);
        }
        if let Slot::Failed(at, why) = &*slot {
            if at.elapsed() < RETRY_AFTER {
                return Err(why.clone());
            }
            *slot = Slot::Empty;
        }
        if matches!(&*slot, Slot::Empty) {
            *slot = match load() {
                Ok(model) => Slot::Ready(model),
                Err(why) => Slot::Failed(Instant::now(), why),
            };
        }
        match &mut *slot {
            Slot::Ready(model) => run(model),
            Slot::Failed(_, why) => Err(why.clone()),
            Slot::Empty => Err("model slot empty".to_owned()),
        }
    }
}

static EMBEDDER: Lazy<TextEmbedding> = Lazy::new();
static RERANKER: Lazy<TextRerank> = Lazy::new();

/// Unit vectors of `texts` (384 dimensions); `query` marks texts that are questions, not passages.
/// Only passages (`query` false), as an index pass embeds them, may download the model.
pub fn embed_blocking(env: &Env, texts: Vec<String>, query: bool) -> Result<Vec<Vec<f32>>, String> {
    let gate = (query && !ready(env, EMBED_MODEL)).then(|| not_downloaded(EMBED_MODEL));
    EMBEDDER.with(
        gate,
        || {
            let options = TextInitOptions::new(EmbeddingModel::BGESmallENV15)
                .with_cache_dir(model_dir(env))
                .with_show_download_progress(false)
                .with_auto_device(AutoDevicePolicy::PreferCPU);
            #[cfg(target_os = "linux")]
            let options = options.with_environment(runtime(env)?);
            let model = TextEmbedding::try_new(options)
                .map_err(|e| format!("the embedding model did not load: {e}"))?;
            mark_ready(env, EMBED_MODEL);
            Ok(model)
        },
        |model| {
            let texts: Vec<String> = if query {
                texts
                    .into_iter()
                    .map(|t| format!("{QUERY_PREFIX}{t}"))
                    .collect()
            } else {
                texts
            };
            let vectors = model
                .embed(texts, Some(32))
                .map_err(|e| format!("embedding failed: {e}"))?;
            Ok(vectors.into_iter().map(super::query::normalize).collect())
        },
    )
}

/// The cross-encoder's score of each of `docs` against `query`, in `docs`' order (higher is more relevant). Never
/// downloads: until [`prepare_reranker_blocking`] has, it answers why not.
pub fn rerank_blocking(env: &Env, query: &str, docs: Vec<String>) -> Result<Vec<f32>, String> {
    rerank_with(env, false, Some((query, docs))).map(Option::unwrap_or_default)
}

/// Download and load the rerank model, so recalls find it ready.
pub fn prepare_reranker_blocking(env: &Env) -> Result<(), String> {
    rerank_with(env, true, None).map(drop)
}

fn rerank_with(
    env: &Env,
    download: bool,
    job: Option<(&str, Vec<String>)>,
) -> Result<Option<Vec<f32>>, String> {
    let gate = (!download && !ready(env, RERANK_MODEL)).then(|| not_downloaded(RERANK_MODEL));
    RERANKER.with(
        gate,
        || {
            let options = RerankInitOptions::new(RerankerModel::JINARerankerV1TurboEn)
                .with_cache_dir(model_dir(env))
                .with_show_download_progress(false)
                .with_auto_device(AutoDevicePolicy::PreferCPU);
            #[cfg(target_os = "linux")]
            let options = options.with_environment(runtime(env)?);
            let model = TextRerank::try_new(options)
                .map_err(|e| format!("the rerank model did not load: {e}"))?;
            mark_ready(env, RERANK_MODEL);
            Ok(model)
        },
        |model| {
            let Some((query, docs)) = job else {
                return Ok(None);
            };
            let count = docs.len();
            let refs: Vec<&str> = docs.iter().map(String::as_str).collect();
            let ranked = model
                .rerank(query, refs, false, Some(16))
                .map_err(|e| format!("rerank failed: {e}"))?;
            let mut scores = vec![f32::MIN; count];
            for hit in ranked {
                if let Some(slot) = scores.get_mut(hit.index) {
                    *slot = hit.score;
                }
            }
            Ok(Some(scores))
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_failed_load_is_remembered_and_not_retried_at_once() {
        let slot: Lazy<u8> = Lazy::new();
        let mut loads = 0;
        let first = slot.with(
            None,
            || {
                loads += 1;
                Err("offline".to_owned())
            },
            |_| Ok(()),
        );
        assert_eq!(first, Err("offline".to_owned()));
        let second = slot.with(
            None,
            || {
                loads += 1;
                Ok(1)
            },
            |_| Ok(()),
        );
        assert_eq!(second, Err("offline".to_owned()));
        assert_eq!(loads, 1);
    }

    #[test]
    fn a_loaded_model_is_kept_and_reused() {
        let slot: Lazy<u8> = Lazy::new();
        assert_eq!(slot.with(None, || Ok(7), |m| Ok(*m)), Ok(7));
        assert_eq!(
            slot.with(
                None,
                || Err("never loaded again".to_owned()),
                |m| Ok(*m + 1)
            ),
            Ok(8)
        );
    }

    #[test]
    fn a_gated_call_does_not_wait_for_a_slot_another_thread_holds() {
        let slot: Lazy<u8> = Lazy::new();
        let held = slot.0.lock().unwrap();
        let gated = std::thread::scope(|scope| {
            scope
                .spawn(|| slot.with(Some("downloading".to_owned()), || Ok(1), |m| Ok(*m)))
                .join()
                .unwrap()
        });
        drop(held);
        assert_eq!(gated, Err("downloading".to_owned()));
    }

    #[test]
    fn a_gate_refuses_a_load_without_remembering_it_and_lets_a_loaded_model_run() {
        let slot: Lazy<u8> = Lazy::new();
        let gated = slot.with(Some("not downloaded".to_owned()), || Ok(1), |m| Ok(*m));
        assert_eq!(gated, Err("not downloaded".to_owned()));
        assert_eq!(
            slot.with(None, || Ok(5), |m| Ok(*m)),
            Ok(5),
            "the refusal was not a remembered failure"
        );
        assert_eq!(
            slot.with(Some("ignored".to_owned()), || Ok(9), |m| Ok(*m)),
            Ok(5)
        );
    }

    #[test]
    fn models_are_cached_under_the_overlord_root_beside_the_agent_dir() {
        let env = Env::empty().with("OVERLORD_ROOT", "/r");
        assert_eq!(model_dir(&env), PathBuf::from("/r/models"));
    }

    #[test]
    fn a_test_process_never_loads_a_local_model() {
        let env = Env::empty().with("OVERLORD_UNDER_TEST", "1");
        assert_eq!(
            availability(&env),
            Err("local models do not run under test".to_owned())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn without_the_runtime_library_local_models_are_unavailable_and_say_why() {
        let env = Env::empty().with("ORT_DYLIB_PATH", "/nonexistent/libonnxruntime.so");
        let why = availability(&env).unwrap_err();
        assert!(why.contains("/nonexistent/libonnxruntime.so"), "{why}");
    }
}
