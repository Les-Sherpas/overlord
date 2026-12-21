//! The models contained OMP lists (`omp models --json`), or the `$OVERLORD_MODEL_CATALOG` file in their place;
//! how a selector resolves to one of them, and the thinking levels each serves.

mod resolve;

use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::json::repr;
use overlord_core::{Env, RealExec};
use serde_json::Value;

use crate::model::failure_reason;
use crate::omp::{Contained, OVERLAY, contained, omp_program};

pub use resolve::{resolve, resolve_key, split};

/// `$OVERLORD_MODEL_CATALOG` names a file holding `omp models --json`'s output: the catalog [`load`] reads instead of
/// omp's. Tests and the web e2e stack set it.
pub const CATALOG_ENV: &str = "OVERLORD_MODEL_CATALOG";

/// How long `omp models --json` may take.
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);

/// One model a provider serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub provider: String,
    pub id: String,
    /// OMP's served effort names, in catalog order; excludes the control values `off`, `auto` and `inherit`.
    pub thinking: Vec<String>,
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
            CatalogError::Unreadable(why) => f.write_str(why),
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
            CatalogError::NoModel => f.write_str("no model to run: OMP lists no available models"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// The available chat models, in the order OMP reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
}

impl Catalog {
    /// The `provider/id` keys, in catalog order.
    pub fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.entries.iter().map(CatalogEntry::key)
    }
}

/// The `$OVERLORD_MODEL_CATALOG` file when set; otherwise the current contained OMP listing.
pub async fn load(env: &Env) -> Result<Catalog, CatalogError> {
    load_with(env, &RealExec::new(env.clone())).await
}

/// [`load`] with `exec` running `omp models --json`.
async fn load_with(env: &Env, exec: &dyn Exec) -> Result<Catalog, CatalogError> {
    if let Some(path) = env.get(CATALOG_ENV) {
        return read_override(path);
    }
    let entries = list(env, exec, &omp_program(env))
        .await
        .and_then(|text| parse(&text))
        .map_err(|why| CatalogError::Unreadable(format!("omp models --json: {why}")))?;
    Ok(Catalog { entries })
}

/// `omp models --json`'s stdout, run contained and outside any workspace, within [`LOAD_TIMEOUT`].
async fn list(env: &Env, exec: &dyn Exec, program: &str) -> Result<String, String> {
    let tmp = std::path::absolute(env.tmpdir()).map_err(|e| format!("temp root for omp: {e}"))?;
    let cwd = tempfile::Builder::new()
        .prefix("overlord-models-")
        .tempdir_in(&tmp)
        .map_err(|e| format!("a temp dir for omp: {e}"))?;
    let overlay = cwd.path().join("config.yml");
    std::fs::write(&overlay, OVERLAY).map_err(|e| format!("a config overlay for omp: {e}"))?;
    let overlay = overlay.to_string_lossy();
    let Contained { env: vars, unset } = contained(env);
    // OMP stops project discovery at os.tmpdir(); give it the same absolute root.
    let mut call = Call::new([program, "models", "--json", "--config", overlay.as_ref()])
        .cwd(cwd.path())
        .env_add("TMPDIR", tmp.to_string_lossy())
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
/// an `id` string, is skipped. `off`, `auto` and `inherit` are not served levels. Other nonempty level names are
/// passed through as OMP listed them. `compat` null, or without `supportsToolChoice`, can force a tool call. Text
/// that is not JSON, or holds no `models` array, is refused, saying why.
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
                .filter_map(Value::as_str)
                .filter(|name| !matches!(*name, "" | "off" | "auto" | "inherit"))
                .map(str::to_owned)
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
