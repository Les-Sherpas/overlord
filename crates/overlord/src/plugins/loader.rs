//! The plugins omp has installed that carry an Overlord block. omp owns installing, listing and enabling plugins, so
//! this reads its answer (`omp plugin list --json`) into typed structs, then each plugin root's `plugin.json`.
//!
//! omp versions neither that answer nor its schema, so the shape read here is the one omp 19 prints: a `npm` array and
//! a `marketplace` array. A field this module needs that is missing or of another type is a typed
//! [`PluginListError::Shape`] naming the field, never a silent misread; fields it does not need are ignored, so omp
//! adding one breaks nothing. A plugin whose `plugin.json` is absent or carries no Overlord block is not ours and is
//! not listed.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use overlord_core::Env;
use overlord_core::exec::Exec;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::NAMESPACE;
use super::check::{FolderReport, block_state, check_folder, read_plugin_json};
use super::dev::{DEV_MARKETPLACE, dev_dirs, dev_id};
use super::manifest::{ContractVersion, ManifestIssue, PluginManifestV1};
use crate::skill_sources::Omp;

/// What reading omp's plugin list failed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginListError {
    /// omp did not run, or exited with an error: its words.
    Run(String),
    /// omp printed something that is not JSON.
    NotJson(String),
    /// omp printed JSON of a shape this build does not know: the field, as a path into the answer, and what was wrong.
    Shape { field: String, expected: String },
    /// The `plugins.dev_dirs` setting cannot be read: its words.
    DevDirs(String),
}

impl std::fmt::Display for PluginListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PluginListError::Run(why) => write!(f, "omp plugin list --json: {why}"),
            PluginListError::NotJson(why) => {
                write!(f, "omp plugin list --json did not print JSON: {why}")
            }
            PluginListError::DevDirs(why) => write!(f, "{why}"),
            PluginListError::Shape { field, expected } => write!(
                f,
                "omp plugin list --json has a shape this Overlord does not know: `{field}`: {expected}. \
                 Upgrade Overlord, or report the omp version"
            ),
        }
    }
}

impl std::error::Error for PluginListError {}

/// `omp plugin list --json`. Every field is optional here so that a missing one is reported by name, by [`need`]; a field
/// of another type is reported by `serde_path_to_error` with its path.
#[derive(Debug, Deserialize)]
struct OmpPluginList {
    npm: Option<Vec<OmpNpmPlugin>>,
    marketplace: Option<Vec<OmpMarketplacePlugin>>,
}

/// A plugin installed from npm, git or a local link.
#[derive(Debug, Deserialize)]
struct OmpNpmPlugin {
    name: Option<String>,
    version: Option<String>,
    path: Option<PathBuf>,
    /// Absent reads as enabled.
    enabled: Option<bool>,
}

/// A plugin installed from a marketplace, once per scope it is installed in.
#[derive(Debug, Deserialize)]
struct OmpMarketplacePlugin {
    /// `name@marketplace`.
    id: Option<String>,
    entries: Option<Vec<OmpMarketplaceEntry>>,
}

#[derive(Debug, Deserialize)]
struct OmpMarketplaceEntry {
    scope: Option<String>,
    #[serde(rename = "installPath")]
    install_path: Option<PathBuf>,
    version: Option<String>,
    /// omp's own extension of the registry entry: absent reads as enabled.
    enabled: Option<bool>,
}

/// `value`, or the typed error that names `field` as missing.
fn need<T>(value: Option<T>, field: &str) -> Result<T, PluginListError> {
    value.ok_or_else(|| PluginListError::Shape {
        field: field.to_owned(),
        expected: "required, and missing".to_owned(),
    })
}

/// Where omp installed a plugin from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PluginSource {
    /// A marketplace omp knows by this name: the plugin's id is `<name>@<marketplace>`.
    Marketplace { marketplace: String },
    /// npm, git or a local link: the plugin's id is its package name.
    Npm,
    /// A folder named in `plugins.dev_dirs`: omp does not manage it.
    Dev,
}

/// One plugin omp lists, whatever its `plugin.json` holds.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPlugin {
    /// omp's id: `name@marketplace`, or the package name of an npm plugin.
    pub id: String,
    pub version: String,
    /// The plugin's directory.
    pub root: PathBuf,
    /// omp's enabled flag; absent in omp's answer reads as enabled.
    pub enabled: bool,
    pub source: PluginSource,
}

/// One installed plugin that carries an Overlord block.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPlugin {
    /// omp's id: `name@marketplace`, or the package name of an npm plugin.
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    /// The plugin's directory.
    pub root: PathBuf,
    /// omp's enabled flag.
    pub enabled: bool,
    /// It is a dev folder (`plugins.dev_dirs`), read as it stands rather than installed by omp.
    pub dev: bool,
    pub source: PluginSource,
    pub state: PluginState,
}

/// What checking the plugin's Overlord block found.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginState {
    Ok(PluginManifestV1),
    Invalid(Vec<ManifestIssue>),
    /// It was written for a contract this Overlord does not serve.
    Unsupported(ContractVersion),
}

/// Reads omp's plugin list.
#[derive(Debug)]
pub struct Loader;

impl Loader {
    /// Every plugin omp lists, by id, each once: a marketplace plugin installed in two scopes is its user install.
    pub fn installed(env: &Env, exec: &dyn Exec) -> Result<Vec<InstalledPlugin>, PluginListError> {
        let said = Omp::new(env, exec)
            .ok(&["plugin", "list", "--json"])
            .map_err(|e| PluginListError::Run(e.message().to_owned()))?;
        let mut found = installed(parse_list(&said)?)?;
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found.dedup_by(|a, b| a.id == b.id);
        Ok(found)
    }

    /// Every plugin with an Overlord block, by id: the ones omp installed, and the dev folders.
    pub fn list(env: &Env, exec: &dyn Exec) -> Result<Vec<LoadedPlugin>, PluginListError> {
        let mut plugins: Vec<LoadedPlugin> = Loader::installed(env, exec)?
            .iter()
            .filter_map(load)
            .collect();
        let dirs = dev_dirs(env).map_err(|e| PluginListError::DevDirs(e.message().to_owned()))?;
        let dev = select_dev_folders(dirs, &plugins, |root| {
            let mut report = check_folder(root);
            (report.name.take(), report)
        });
        plugins.extend(dev.into_iter().map(load_dev));
        plugins.sort_by(|a, b| a.id.cmp(&b.id));
        plugins.dedup_by(|a, b| a.id == b.id);
        Ok(plugins)
    }
}

fn parse_list(said: &str) -> Result<OmpPluginList, PluginListError> {
    let mut json = serde_json::Deserializer::from_str(said);
    let list: Result<OmpPluginList, _> = serde_path_to_error::deserialize(&mut json);
    match list {
        Ok(list) => Ok(list),
        Err(e) if e.inner().is_syntax() || e.inner().is_eof() => {
            Err(PluginListError::NotJson(e.inner().to_string()))
        }
        Err(e) => Err(PluginListError::Shape {
            field: e.path().to_string(),
            expected: e.inner().to_string(),
        }),
    }
}

/// Each plugin once: a marketplace plugin installed in two scopes is read from its user install.
fn installed(list: OmpPluginList) -> Result<Vec<InstalledPlugin>, PluginListError> {
    let mut found = Vec::new();
    for (at, plugin) in need(list.npm, "npm")?.into_iter().enumerate() {
        found.push(InstalledPlugin {
            id: need(plugin.name, &format!("npm[{at}].name"))?,
            version: need(plugin.version, &format!("npm[{at}].version"))?,
            root: need(plugin.path, &format!("npm[{at}].path"))?,
            enabled: plugin.enabled.unwrap_or(true),
            source: PluginSource::Npm,
        });
    }
    for (at, plugin) in need(list.marketplace, "marketplace")?
        .into_iter()
        .enumerate()
    {
        let id = need(plugin.id, &format!("marketplace[{at}].id"))?;
        let Some((_, marketplace)) = id.rsplit_once('@') else {
            return Err(PluginListError::Shape {
                field: format!("marketplace[{at}].id"),
                expected: format!("`<name>@<marketplace>`, got `{id}`"),
            });
        };
        let marketplace = marketplace.to_owned();
        let mut entries = Vec::new();
        for (n, entry) in need(plugin.entries, &format!("marketplace[{at}].entries"))?
            .into_iter()
            .enumerate()
        {
            let field = |name: &str| format!("marketplace[{at}].entries[{n}].{name}");
            entries.push((
                need(entry.scope, &field("scope"))?,
                need(entry.install_path, &field("installPath"))?,
                need(entry.version, &field("version"))?,
                entry.enabled.unwrap_or(true),
            ));
        }
        let chosen = entries
            .iter()
            .find(|(scope, ..)| scope == "user")
            .or_else(|| entries.first());
        if let Some((_, root, version, enabled)) = chosen {
            found.push(InstalledPlugin {
                id,
                version: version.clone(),
                root: root.clone(),
                enabled: *enabled,
                source: PluginSource::Marketplace { marketplace },
            });
        }
    }
    Ok(found)
}

/// The plugin's `plugin.json` with an Overlord block, as `(plugin.json, block)`.
fn read_block(root: &Path) -> Option<(Value, Value)> {
    let json = read_plugin_json(root).ok()?;
    let block = json.get("extensions")?.get(NAMESPACE)?.clone();
    Some((json, block))
}

fn text(json: &Value, field: &str) -> Option<String> {
    json.get(field).and_then(Value::as_str).map(str::to_owned)
}

/// `found` as an Overlord plugin; `None` when its `plugin.json` is absent or has no Overlord block.
pub(crate) fn load(found: &InstalledPlugin) -> Option<LoadedPlugin> {
    let (json, block) = read_block(&found.root)?;
    Some(LoadedPlugin {
        name: text(&json, "name").unwrap_or_else(|| {
            found
                .id
                .split_once('@')
                .map_or(found.id.as_str(), |(name, _)| name)
                .to_owned()
        }),
        description: text(&json, "description"),
        id: found.id.clone(),
        version: found.version.clone(),
        root: found.root.clone(),
        enabled: found.enabled,
        dev: false,
        source: found.source.clone(),
        state: block_state(&found.root, &block),
    })
}

/// A dev folder chosen for its ID, with whatever manifest information the caller read.
#[derive(Debug)]
pub(crate) struct DevFolder<T> {
    name: String,
    pub root: PathBuf,
    manifest: T,
}

/// A named installed plugin wins an ID collision; otherwise the first dev folder wins (configured order, then
/// personal). Broken manifests still have an ID: use the manifest name if readable, then the folder name.
pub(crate) fn select_dev_folders<T>(
    dirs: Vec<PathBuf>,
    listed: &[LoadedPlugin],
    mut read: impl FnMut(&Path) -> (Option<String>, T),
) -> BTreeMap<String, DevFolder<T>> {
    let installed: HashSet<_> = listed
        .iter()
        .filter(|plugin| !plugin.dev)
        .map(|plugin| plugin.id.as_str())
        .collect();
    let mut selected = BTreeMap::new();
    for root in dirs {
        let (name, manifest) = read(&root);
        let name = name.unwrap_or_else(|| {
            root.file_name()
                .map_or_else(|| "plugin".to_owned(), |n| n.to_string_lossy().into_owned())
        });
        let id = dev_id(&name);
        if !installed.contains(id.as_str()) {
            selected.entry(id).or_insert(DevFolder {
                name,
                root,
                manifest,
            });
        }
    }
    selected
}

/// Reads identity without checking the manifest schema or the screen files on every stream tick.
pub(crate) fn dev_manifest_name(root: &Path) -> Option<String> {
    text(&read_plugin_json(root).ok()?, "name")
}

/// A selected dev folder is listed even when its manifest is invalid.
fn load_dev((id, folder): (String, DevFolder<FolderReport>)) -> LoadedPlugin {
    let DevFolder {
        name,
        root,
        manifest,
    } = folder;
    LoadedPlugin {
        id,
        name,
        version: manifest
            .version
            .unwrap_or_else(|| DEV_MARKETPLACE.to_owned()),
        description: manifest.description,
        root,
        enabled: true,
        dev: true,
        source: PluginSource::Dev,
        state: manifest.state,
    }
}
