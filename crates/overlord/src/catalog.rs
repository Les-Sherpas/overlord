//! The model catalog: the models omp lists (`omp models --json`, run contained) of the providers `<agent
//! dir>/models.yml` names, or the `$OVERLORD_MODEL_CATALOG` file in their place; how a selector resolves to one of
//! them, and the thinking levels each serves. [`load`] reads it, keeping omp's answer `CACHE_TTL` while
//! `models.yml` stays as it is.

mod resolve;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use overlord_core::exec::{Call, Exec};
use overlord_core::json::repr;
use overlord_core::{Env, RealExec};
use serde_json::Value;

use crate::locks::lock;
use crate::model::failure_reason;
use crate::model::thinking::ThinkingLevel;
use crate::models_file::{ProviderConfig, load_providers, models_file};
use crate::omp::{Contained, contained, omp_program};

pub use resolve::{clamp, clamp_to, resolve, resolve_key, split};

/// `$OVERLORD_MODEL_CATALOG` names a file holding `omp models --json`'s output: the catalog [`load`] reads instead of
/// omp's. Tests and the web e2e stack set it.
pub const CATALOG_ENV: &str = "OVERLORD_MODEL_CATALOG";

/// How long `omp models --json` may take.
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);
/// How long one omp listing answers [`load`] while `models.yml` stays as it is.
const CACHE_TTL: Duration = Duration::from_secs(30);

/// One model a provider serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub provider: String,
    pub id: String,
    /// The levels it serves, low to high (`resolve::served_levels`); never `off`, `auto` or `inherit`.
    pub thinking: Vec<ThinkingLevel>,
    /// Whether the provider can force a tool call (`compat.supportsToolChoice`).
    pub supports_tool_choice: bool,
}

impl CatalogEntry {
    /// Model `id` of `provider` with the defaults an entry no listing describes gets: no thinking level, tool choice.
    pub fn new(provider: &str, id: &str) -> CatalogEntry {
        CatalogEntry {
            provider: provider.to_owned(),
            id: id.to_owned(),
            thinking: Vec::new(),
            supports_tool_choice: true,
        }
    }

    /// `provider/id`: the key a selector resolves to.
    pub fn key(&self) -> String {
        format!("{}/{}", self.provider, self.id)
    }
}

/// Why the catalog cannot be read, or a selector resolves to none of its models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// The `$OVERLORD_MODEL_CATALOG` file cannot be read or is no catalog.
    Override { path: String, why: String },
    /// `<agent dir>/models.yml` cannot be read.
    Config(String),
    /// A selector with no provider: a bare id, or nothing.
    NotQualified { selector: String },
    /// A selector no model's key is, nor ends with.
    Unknown { selector: String },
    /// A selector several models' keys end with.
    Ambiguous { selector: String, keys: Vec<String> },
    /// An empty selector, and no model to default to.
    NoModel,
    /// `omp models --json` failed, timed out, or printed no catalog: the text says so, naming omp.
    Unreadable(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CatalogError::Override { path, why } => {
                write!(f, "{path} is not a JSON model catalog: {why}")
            }
            CatalogError::Config(why) | CatalogError::Unreadable(why) => f.write_str(why),
            CatalogError::NotQualified { selector } => write!(
                f,
                "unknown model {}: expect a provider-qualified id",
                repr(selector)
            ),
            CatalogError::Unknown { selector } => {
                write!(f, "unknown model {}: no catalog entry", repr(selector))
            }
            CatalogError::Ambiguous { selector, keys } => write!(
                f,
                "ambiguous model {}: it names {}",
                repr(selector),
                keys.join(", ")
            ),
            CatalogError::NoModel => {
                f.write_str("no model to run: no configured provider serves one")
            }
        }
    }
}

impl std::error::Error for CatalogError {}

/// Every model the configured providers serve, provider by provider in `models.yml`'s order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
}

impl Catalog {
    /// The `provider/id` keys, in catalog order.
    pub fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.entries.iter().map(CatalogEntry::key)
    }

    /// The entry of `provider/id`.
    pub fn entry(&self, provider: &str, id: &str) -> Option<&CatalogEntry> {
        self.entries
            .iter()
            .find(|e| e.provider == provider && e.id == id)
    }
}

/// What one omp listing was read for: `models.yml`'s path, modification time and size, and the omp that ran.
type CacheKey = (PathBuf, SystemTime, u64, String);

/// The last omp listing a [`load_with`] read through it, scoped, when it was read: kept [`CACHE_TTL`] for the same
/// `models.yml` and omp.
#[derive(Debug, Default)]
pub struct CatalogCache(Mutex<Option<(CacheKey, Instant, Catalog)>>);

impl CatalogCache {
    pub const fn new() -> CatalogCache {
        CatalogCache(Mutex::new(None))
    }
}

/// The cache [`load`] reads through: the daemon's one omp, shared by its callers.
static CACHE: CatalogCache = CatalogCache::new();

/// The `$OVERLORD_MODEL_CATALOG` file when set, as [`parse`] reads it. Else, for the providers of `<agent
/// dir>/models.yml` in file order, the models `omp models --json` lists for each (`scoped`); a missing `models.yml`,
/// or one that names no provider, is the empty catalog, and omp does not run. omp's answer is kept `CACHE_TTL` for
/// the same `models.yml` and omp; a failure is not kept.
pub async fn load(env: &Env) -> Result<Catalog, CatalogError> {
    load_with(env, &RealExec::new(env.clone()), &CACHE).await
}

/// [`load`] with `exec` running `omp models --json`, its answers kept in `cache`: a cache holds one runner's answers,
/// so a caller with its own `exec` passes its own cache.
pub async fn load_with(
    env: &Env,
    exec: &dyn Exec,
    cache: &CatalogCache,
) -> Result<Catalog, CatalogError> {
    if let Some(path) = env.get(CATALOG_ENV) {
        return read_override(path);
    }
    let path = models_file(env);
    let meta = match std::fs::metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Catalog::default()),
        Err(e) => {
            return Err(CatalogError::Config(format!(
                "{} cannot be read: {e}",
                path.display()
            )));
        }
    };
    let program = omp_program(env);
    let key: Option<CacheKey> = meta
        .modified()
        .ok()
        .map(|modified| (path, modified, meta.len(), program.clone()));
    if let Some(key) = &key
        && let Some((cached, at, catalog)) = &*lock(&cache.0)
        && cached == key
        && at.elapsed() < CACHE_TTL
    {
        return Ok(catalog.clone());
    }
    let providers =
        load_providers(env).map_err(|e| CatalogError::Config(e.message().to_owned()))?;
    if providers.is_empty() {
        return Ok(Catalog::default());
    }
    let listed = list(env, exec, &program)
        .await
        .and_then(|text| parse(&text))
        .map_err(|why| CatalogError::Unreadable(format!("omp models --json: {why}")))?;
    let catalog = Catalog {
        entries: scoped(&listed, &providers),
    };
    if let Some(key) = key {
        *lock(&cache.0) = Some((key, Instant::now(), catalog.clone()));
    }
    Ok(catalog)
}

/// omp's listing, for each provider of `providers` in order, kept as `models.yml` says: a provider that declares
/// `models:` keeps the declared ids omp lists; else one with `discovery:` keeps all omp lists for it; else none. omp's
/// built-ins (`apple/on-device`) and providers `models.yml` does not name are dropped.
fn scoped(listed: &[CatalogEntry], providers: &[ProviderConfig]) -> Vec<CatalogEntry> {
    let mut out = Vec::new();
    for provider in providers {
        let keeps = |id: &str| {
            if provider.models.is_empty() {
                provider.discovery
            } else {
                provider.models.iter().any(|m| m.id == id)
            }
        };
        out.extend(
            listed
                .iter()
                .filter(|e| e.provider == provider.name && keeps(&e.id))
                .cloned(),
        );
    }
    out
}

/// `omp models --json`'s stdout, run contained ([`contained`]) in a temp dir of its own so omp's project discovery
/// finds nothing, within [`LOAD_TIMEOUT`]; else why not.
async fn list(env: &Env, exec: &dyn Exec, program: &str) -> Result<String, String> {
    let cwd = tempfile::Builder::new()
        .prefix("overlord-models-")
        .tempdir_in(env.tmpdir())
        .map_err(|e| format!("a temp dir for omp: {e}"))?;
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new([program, "models", "--json"])
        .cwd(cwd.path())
        .timeout(LOAD_TIMEOUT);
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    let ran = exec.run_async(&call).await;
    if ran.timed_out {
        return Err(format!("omp did not answer within {LOAD_TIMEOUT:?}"));
    }
    if ran.program_missing() {
        return Err(crate::omp::omp_not_found(program));
    }
    if ran.code == 0 {
        return Ok(ran.out);
    }
    Err(failure_reason(&ran.err, ran.code))
}

/// The override file's entries, or the refusal naming the file and what is wrong with it.
fn read_override(path: &str) -> Result<Catalog, CatalogError> {
    let refused = |why: String| CatalogError::Override {
        path: path.to_owned(),
        why,
    };
    let text = std::fs::read_to_string(path).map_err(|e| refused(e.to_string()))?;
    Ok(Catalog {
        entries: parse(&text).map_err(refused)?,
    })
}

/// `omp models --json`'s output, `{"models":[{provider, id, kind?, thinking: [levels] | null, compat:
/// {supportsToolChoice?} | null, …}]}`, as entries. An entry of another `kind` than `chat`, or without a `provider` or
/// an `id` string, is skipped, and so is a level that is not one's exact name; `off`, `auto` and `inherit` are never
/// served levels. `compat` null, or without `supportsToolChoice`, can force a tool call. Text that is not JSON, or
/// holds no `models` array, is refused, saying why.
pub fn parse(text: &str) -> Result<Vec<CatalogEntry>, String> {
    let raw: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let Some(models) = raw.get("models").and_then(Value::as_array) else {
        return Err("no `models` array".to_owned());
    };
    Ok(models
        .iter()
        .filter(|m| m.get("kind").is_none_or(|kind| kind == "chat"))
        .filter_map(|m| {
            let mut entry = CatalogEntry::new(m.get("provider")?.as_str()?, m.get("id")?.as_str()?);
            entry.thinking = m
                .get("thinking")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|level| {
                    let name = level.as_str()?;
                    ThinkingLevel::parse(name).filter(|l| {
                        l.name() == name
                            && !matches!(
                                l,
                                ThinkingLevel::Off | ThinkingLevel::Auto | ThinkingLevel::Inherit
                            )
                    })
                })
                .collect();
            entry.supports_tool_choice = m
                .pointer("/compat/supportsToolChoice")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            Some(entry)
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests;
