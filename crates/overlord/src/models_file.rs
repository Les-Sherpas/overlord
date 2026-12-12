//! The providers `<agent dir>/models.yml` configures, as the model catalog reads them (the file overlordd generates,
//! `crate::mimic::models_yml`): `providers.<name>.{baseUrl, api, apiKey, headers, discovery?, models: […]}`. Values are
//! kept as written; a value resolves only when asked (`resolve_value`).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::version::agent_dir;
use overlord_core::{Env, Error};
use tokio::process::Command;
use yaml_rust2::{Yaml, YamlLoader};

/// How long a `!command` value has to print.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// One provider, its values unresolved. `Debug` leaves the key and header values out: either may be a literal secret.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub name: String,
    /// Without a trailing `/`: requests go to `{base_url}/v1/…`.
    pub base_url: String,
    pub api: String,
    /// As written: a `!command`, the name of an environment variable, or a literal.
    pub api_key: Option<String>,
    /// Header names and values, values as written (resolved like `api_key`).
    pub headers: Vec<(String, String)>,
    pub models: Vec<ModelConfig>,
    /// The provider's block has a `discovery:` key: omp finds its models itself.
    pub discovery: bool,
}

impl std::fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api", &self.api)
            .field("api_key", &self.api_key.as_ref().map(|_| "…"))
            .field(
                "headers",
                &self.headers.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            )
            .field("models", &self.models)
            .field("discovery", &self.discovery)
            .finish()
    }
}

/// One configured model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelConfig {
    pub id: String,
    pub name: Option<String>,
    pub reasoning: Option<bool>,
    pub input: Option<Vec<String>>,
    pub context_window: Option<u64>,
    pub max_tokens: Option<u64>,
    /// `compat.supportsToolChoice`, true unless written false.
    pub supports_tool_choice: bool,
}

/// `<agent dir>/models.yml`.
pub fn models_file(env: &Env) -> PathBuf {
    agent_dir(env).join("models.yml")
}

/// Every provider `<agent dir>/models.yml` defines, in file order, whatever its `api`; none when the file is absent.
/// A file that is not YAML, or a provider without a `baseUrl`, is an error naming the file.
pub fn load_providers(env: &Env) -> Result<Vec<ProviderConfig>, Error> {
    let path = models_file(env);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(Error::refused(format!(
                "{} cannot be read: {e}",
                path.display()
            )));
        }
    };
    parse_providers(&text, &path)
}

/// Held by each writer of `models.yml` from its read to its rename, so no write is lost to another in this process.
static WRITE: Mutex<()> = Mutex::new(());
/// Numbers each temporary file [`commit`] writes.
static TEMP: AtomicU64 = AtomicU64::new(0);

pub(crate) fn writing() -> MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `text` becomes the file at `path`, through a temporary file of its own beside it renamed over it; the temporary
/// file is removed when that fails.
pub(crate) fn commit(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let file = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let n = TEMP.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{file}.{}.{n}.tmp", std::process::id()));
    let done = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// `value` as a double-quoted YAML scalar.
pub(crate) fn yaml_quoted(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

/// The providers of a `models.yml` text (`path` names it in errors).
fn parse_providers(text: &str, path: &Path) -> Result<Vec<ProviderConfig>, Error> {
    let bad = |what: String| Error::refused(format!("{}: {what}", path.display()));
    let docs = YamlLoader::load_from_str(text).map_err(|e| bad(format!("not YAML: {e}")))?;
    let Some(doc) = docs.into_iter().next() else {
        return Ok(Vec::new());
    };
    let Some(providers) = doc["providers"].as_hash() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (name, def) in providers {
        let Some(name) = name.as_str() else { continue };
        let base_url = def["baseUrl"]
            .as_str()
            .ok_or_else(|| bad(format!("provider {name} has no baseUrl")))?;
        let headers = def["headers"].as_hash().map_or_default(|headers| {
            headers
                .iter()
                .filter_map(|(k, v)| Some((k.as_str()?.to_owned(), scalar(v)?)))
                .collect()
        });
        let models = def["models"]
            .as_vec()
            .map_or_default(|models| models.iter().filter_map(model).collect());
        out.push(ProviderConfig {
            name: name.to_owned(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            api: def["api"].as_str().unwrap_or_default().to_owned(),
            api_key: scalar(&def["apiKey"]),
            headers,
            models,
            discovery: !def["discovery"].is_badvalue(),
        });
    }
    Ok(out)
}

/// A string, number or boolean as text; an empty string is no value (`apiKey: ""` is no key).
fn scalar(value: &Yaml) -> Option<String> {
    match value {
        Yaml::String(s) | Yaml::Real(s) => (!s.is_empty()).then(|| s.clone()),
        Yaml::Integer(n) => Some(n.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn model(entry: &Yaml) -> Option<ModelConfig> {
    let count = |key: &str| entry[key].as_i64().and_then(|n| u64::try_from(n).ok());
    Some(ModelConfig {
        id: entry["id"].as_str()?.to_owned(),
        name: entry["name"].as_str().map(str::to_owned),
        reasoning: entry["reasoning"].as_bool(),
        input: entry["input"].as_vec().map(|kinds| {
            kinds
                .iter()
                .filter_map(|k| k.as_str().map(str::to_owned))
                .collect()
        }),
        context_window: count("contextWindow"),
        max_tokens: count("maxTokens"),
        supports_tool_choice: entry["compat"]["supportsToolChoice"]
            .as_bool()
            .unwrap_or(true),
    })
}

/// A config value, resolved: `!command` is that shell command's trimmed stdout (`/bin/sh -c` in `cwd`, the caller's
/// environment, [`COMMAND_TIMEOUT`]), `None` when it fails or prints nothing; else the value of the environment
/// variable it names, when set; else the value itself.
async fn resolve_config_value(value: &str, env: &Env, cwd: &Path) -> Option<String> {
    if let Some(command) = value.strip_prefix('!') {
        return run_command(command.trim(), env, cwd).await;
    }
    Some(env.get(value).unwrap_or(value).to_owned())
}

/// `value` as omp resolves a config value (`!command`, a variable's name, or the literal), run in the agent dir (else the
/// temp dir): the older `mimic` provider's `apiKey`, read once by the upgrade.
pub(crate) async fn resolve_value(value: &str, env: &Env) -> Option<String> {
    let dir = agent_dir(env);
    let cwd = if dir.is_dir() { dir } else { env.tmpdir() };
    resolve_config_value(value, env, &cwd).await
}

async fn run_command(command: &str, env: &Env, cwd: &Path) -> Option<String> {
    let output = Command::new("/bin/sh")
        .args(["-c", command])
        .env_clear()
        .envs(env.vars())
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(COMMAND_TIMEOUT, output)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let out = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
