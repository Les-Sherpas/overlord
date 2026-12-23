//! The models contained OMP lists (`omp models --json`), or the `$OVERLORD_MODEL_CATALOG` file in their place;
//! how a selector resolves to one of them, and the thinking levels each serves.

mod resolve;

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::json::repr;
use overlord_core::{Env, RealExec};
use serde::Deserialize;
use serde_json::Value;

use crate::model::failure_reason;
use crate::omp::{Contained, OVERLAY, contained, omp_program};

pub use resolve::{resolve_key, split};

/// `$OVERLORD_MODEL_CATALOG` replaces `omp models --json`. A synthetic catalog may also supply an `efforts` map;
/// without it the old listing still supplies IDs and OMP supplies their actual picker capabilities.
pub const CATALOG_ENV: &str = "OVERLORD_MODEL_CATALOG";

/// How long a contained OMP catalog subprocess may take.
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);
const PICKER_ID: &str = "overlord-catalog";
const PICKER_COMMAND: &str = "get_model_picker";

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
        }
    }
}

impl std::error::Error for CatalogError {}

/// The available chat models, in the order OMP reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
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
    let (call, _cwd) = catalog_call(env, program, &["models", "--json"], Some(OVERLAY))?;
    catalog_stdout(exec, &call, program).await
}

/// Runs a catalog command outside any workspace with the same contained auth and model configuration.
fn catalog_call(
    env: &Env,
    program: &str,
    args: &[&str],
    config: Option<&str>,
) -> Result<(Call, tempfile::TempDir), String> {
    let tmp = std::path::absolute(env.tmpdir()).map_err(|e| format!("temp root for omp: {e}"))?;
    let cwd = tempfile::Builder::new()
        .prefix("overlord-models-")
        .tempdir_in(&tmp)
        .map_err(|e| format!("a temp dir for omp: {e}"))?;
    let overlay = config
        .map(|config| {
            let path = cwd.path().join("config.yml");
            std::fs::write(&path, config).map_err(|e| format!("a config overlay for omp: {e}"))?;
            Ok::<_, String>(path)
        })
        .transpose()?;
    let overlay = overlay.as_deref().map(std::path::Path::to_string_lossy);
    let Contained { env: vars, unset } = contained(env);
    // OMP stops project discovery at os.tmpdir(); give it the same absolute root.
    let mut call = Call::new(
        [program].into_iter().chain(args.iter().copied()).chain(
            overlay
                .as_deref()
                .into_iter()
                .flat_map(|path| ["--config", path]),
        ),
    )
    .cwd(cwd.path())
    .env_add("TMPDIR", tmp.to_string_lossy())
    .timeout(LOAD_TIMEOUT);
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    Ok((call, cwd))
}

async fn catalog_stdout(exec: &dyn Exec, call: &Call, program: &str) -> Result<String, String> {
    let ran = exec.run_async(call).await;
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

/// Reads the ordered OMP picker choices for each exact model key; a frozen picker row has no choices.
///
/// No running Overlord session is involved. A missing row is an error, not an empty list of choices.
/// For the catalog override, choices must be supplied in its separate `efforts` map.
pub(crate) async fn load_picker_efforts(
    env: &Env,
    model_keys: &[String],
) -> Result<BTreeMap<String, Vec<String>>, CatalogError> {
    load_picker_efforts_with(env, model_keys, &RealExec::new(env.clone())).await
}

async fn load_picker_efforts_with(
    env: &Env,
    model_keys: &[String],
    exec: &dyn Exec,
) -> Result<BTreeMap<String, Vec<String>>, CatalogError> {
    if model_keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let efforts = load_picker_catalog_with(env, exec).await?;
    select_efforts(efforts, model_keys).map_err(|why| picker_error(env, why))
}

/// Reads all exact OMP picker models and their ordered choices in one subprocess.
/// Frozen rows have an empty list. With a catalog override, reads its `efforts` map instead.
pub(crate) async fn load_picker_catalog(
    env: &Env,
) -> Result<BTreeMap<String, Vec<String>>, CatalogError> {
    load_picker_catalog_with(env, &RealExec::new(env.clone())).await
}

async fn load_picker_catalog_with(
    env: &Env,
    exec: &dyn Exec,
) -> Result<BTreeMap<String, Vec<String>>, CatalogError> {
    load_picker_with(env, exec, PickerScope::Full).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerScope {
    Full,
    Bare,
}

/// The OMP picker in the extension-free context used by Mimic's print route.
pub(crate) async fn load_bare_picker_catalog(
    env: &Env,
) -> Result<BTreeMap<String, Vec<String>>, CatalogError> {
    load_picker_with(env, &RealExec::new(env.clone()), PickerScope::Bare).await
}

async fn load_picker_with(
    env: &Env,
    exec: &dyn Exec,
    scope: PickerScope,
) -> Result<BTreeMap<String, Vec<String>>, CatalogError> {
    let efforts = if let Some(path) = env.get(CATALOG_ENV) {
        override_efforts(env, path, exec, scope).await
    } else {
        picker_efforts(env, exec, scope).await
    };
    efforts.map_err(|why| picker_error(env, why))
}

fn picker_error(env: &Env, why: String) -> CatalogError {
    if let Some(path) = env.get(CATALOG_ENV) {
        CatalogError::Override {
            path: path.to_owned(),
            why,
        }
    } else {
        CatalogError::Unreadable(format!("omp {PICKER_COMMAND}: {why}"))
    }
}

async fn picker_efforts(
    env: &Env,
    exec: &dyn Exec,
    scope: PickerScope,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let program = omp_program(env);
    // `enabledModels` is a session cycling scope, not a catalog restriction.
    let config = format!("{OVERLAY}\nenabledModels: []\n");
    // The first two flags match print mode. The full picker keeps extension-provided models.
    let args = [
        "--no-tools",
        "--no-extensions",
        "--mode",
        "rpc",
        "--no-session",
        "--no-ui",
        "--no-lsp",
        "--no-skills",
        "--no-rules",
        "--no-context-files",
    ];
    let args = if scope == PickerScope::Bare {
        &args[..]
    } else {
        &args[2..]
    };
    let (call, _cwd) = catalog_call(env, &program, args, Some(&config))?;
    // OMP's default limit is 100; this limit requests the full picker in one RPC round trip.
    let request = serde_json::json!({"id": PICKER_ID, "type": PICKER_COMMAND, "limit": i32::MAX});
    let stdout = catalog_stdout(exec, &call.stdin(format!("{request}\n")), &program).await?;
    decode_picker(&stdout)
}

#[derive(Deserialize)]
struct PickerResult {
    total: usize,
    rows: Vec<PickerRow>,
}

#[derive(Deserialize)]
struct PickerRow {
    provider: String,
    id: String,
    #[serde(default)]
    thinking: Vec<String>,
}

fn decode_picker(stdout: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut response = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|frame| {
            frame.get("type").and_then(Value::as_str) == Some("response")
                && frame.get("id").and_then(Value::as_str) == Some(PICKER_ID)
                && frame.get("command").and_then(Value::as_str) == Some(PICKER_COMMAND)
        })
        .ok_or_else(|| "no model picker response".to_owned())?;
    if response.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(response
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("model picker refused the request")
            .to_owned());
    }
    let data = response.get_mut("data").ok_or("no model picker data")?;
    let PickerResult { total, rows } =
        serde_json::from_value(Value::take(data)).map_err(|e| e.to_string())?;
    if rows.len() != total {
        return Err(format!(
            "model picker returned {} of {total} rows",
            rows.len()
        ));
    }
    let mut efforts = BTreeMap::new();
    for row in rows {
        let key = format!("{}/{}", row.provider, row.id);
        match efforts.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert(row.thinking);
            }
            Entry::Occupied(slot) if slot.get() != &row.thinking => {
                return Err(format!(
                    "conflicting model picker rows for {}",
                    repr(slot.key())
                ));
            }
            Entry::Occupied(_) => {}
        }
    }
    Ok(efforts)
}

/// Model specs from the same gateway that runs tool-using background requests. The CLI
/// list omits `supportsTools`; `supportsToolChoice` is a different capability.
pub(crate) async fn load_gateway_no_tools(
    env: &Env,
    model_keys: &[String],
) -> Result<Vec<String>, CatalogError> {
    if model_keys.is_empty() {
        return Ok(Vec::new());
    }
    let no_tools = if let Some(path) = env.get(CATALOG_ENV) {
        let read = || -> Result<BTreeSet<String>, String> {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let fixture: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| e.to_string())?;
            Ok(fixture
                .get("no_tools")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect())
        };
        read().map_err(|why| CatalogError::Override {
            path: path.to_owned(),
            why,
        })?
    } else {
        gateway_no_tools(env, &RealExec::new(env.clone()))
            .await
            .map_err(|why| CatalogError::Unreadable(format!("omp /v1/pi/models: {why}")))?
    };
    Ok(model_keys
        .iter()
        .filter(|key| no_tools.contains(*key))
        .cloned()
        .collect())
}

async fn gateway_no_tools(env: &Env, exec: &dyn Exec) -> Result<BTreeSet<String>, String> {
    gateway_model_keys(env, exec, |model| {
        model.get("supportsTools").and_then(Value::as_bool) == Some(false)
    })
    .await
}

/// Native embedding models available to the exact OMP gateway under Overlord's auth.
pub(crate) async fn load_native_embedding_models(
    env: &Env,
) -> Result<BTreeSet<String>, CatalogError> {
    let embedding = |model: &Value| model.get("kind").and_then(Value::as_str) == Some("embedding");
    if let Some(path) = env.get(CATALOG_ENV) {
        let read = || -> Result<BTreeSet<String>, String> {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let fixture: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let models = fixture
                .get("models")
                .and_then(Value::as_array)
                .ok_or("no models array")?;
            Ok(select_model_keys(models, embedding))
        };
        return read().map_err(|why| CatalogError::Override {
            path: path.to_owned(),
            why,
        });
    }
    gateway_model_keys(env, &RealExec::new(env.clone()), embedding)
        .await
        .map_err(|why| CatalogError::Unreadable(format!("omp /v1/pi/models: {why}")))
}

async fn gateway_model_keys(
    env: &Env,
    exec: &dyn Exec,
    select: impl Fn(&Value) -> bool,
) -> Result<BTreeSet<String>, String> {
    let program = omp_program(env);
    let (call, _cwd) = catalog_call(env, &program, &["auth-gateway", "stdio"], None)?;
    let request = serde_json::json!({"id": 1, "path": "/v1/pi/models", "method": "GET"});
    let stdout = catalog_stdout(exec, &call.stdin(format!("{request}\n")), &program).await?;
    let frame = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(1))
        .ok_or("no model specs response")?;
    let models = frame
        .get("status")
        .filter(|status| **status == 200)
        .and_then(|_| frame.pointer("/body/models"))
        .and_then(Value::as_array)
        .ok_or("no model specs in OMP response")?;
    Ok(select_model_keys(models, select))
}

fn select_model_keys(models: &[Value], select: impl Fn(&Value) -> bool) -> BTreeSet<String> {
    models
        .iter()
        .filter(|model| select(model))
        .filter_map(|m| {
            let provider = m.get("provider")?.as_str()?;
            let id = m.get("id")?.as_str()?;
            Some(format!("{provider}/{id}"))
        })
        .collect()
}

async fn override_efforts(
    env: &Env,
    path: &str,
    exec: &dyn Exec,
    scope: PickerScope,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    #[derive(Deserialize)]
    struct Override {
        efforts: Option<BTreeMap<String, Vec<String>>>,
        bare_efforts: Option<BTreeMap<String, Vec<String>>>,
    }

    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let Override {
        efforts,
        bare_efforts,
    } = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let efforts = if scope == PickerScope::Bare {
        bare_efforts.or(efforts)
    } else {
        efforts
    };
    if let Some(efforts) = efforts {
        return Ok(efforts);
    }
    let keys: BTreeSet<_> = parse(&text)?.iter().map(CatalogEntry::key).collect();
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut available = picker_efforts(env, exec, scope).await?;
    if scope == PickerScope::Bare {
        available.retain(|key, _| keys.contains(key));
        Ok(available)
    } else {
        select_efforts(available, &keys)
    }
}

fn select_efforts<'a>(
    mut available: BTreeMap<String, Vec<String>>,
    model_keys: impl IntoIterator<Item = &'a String>,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut selected = BTreeMap::new();
    for key in model_keys {
        if let Some((key, levels)) = available.remove_entry(key) {
            selected.insert(key, levels);
        } else if !selected.contains_key(key) {
            return Err(format!("no model picker row for {}", repr(key)));
        }
    }
    Ok(selected)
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
