//! Adding a marketplace, installing, turning on or off, upgrading and removing a plugin: each is omp's own command,
//! `omp plugin <verb> … --json`, run through [`Exec`]. Overlord keeps no plugin store of its own (README section 1).
//!
//! omp answers the marketplace commands and the marketplace-path `install`, `uninstall` and `upgrade` in its typed
//! `plugin-marketplace.schema.json` (oh-my-pi `packages/coding-agent/src/cli/`), read by [`run_v1`]: one document with
//! `schemaVersion`, `command` and `ok`, and on `ok: false` an `error` whose `code` is a closed set ([`OmpErrorCode`]).
//! An npm, git or linked plugin keeps omp's older `--json` answers (`{"uninstalled": id}`, `{"upgraded": …}`), and
//! `enable`/`disable` answer `{"enabled": id}`/`{"disabled": id}`. Every answer is read into structs that refuse any other
//! shape; nothing omp prints for a person is parsed.
//!
//! Before a command whose answer is that schema, [`require_plugin_json`] asks omp for it: `omp plugin marketplace list
//! --json` must answer v1. An omp without it (upstream omp of any version, which prints words there) is refused with
//! [`ManageError::NoPluginJson`], naming the Les-Sherpas omp that has it (`plugins=` of omp's row in
//! `packaging/pins.lock`, [`crate::omp::omp_plugins_min`]), before anything changes.

use overlord_core::Env;
use overlord_core::exec::{Exec, Ran};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use super::loader::{InstalledPlugin, Loader, PluginListError, PluginSource, load};
use super::marketplace_token::{GitAuth, Token};
use crate::omp::omp_plugins_min;
use crate::skill_sources::Omp;

/// The longest id or marketplace source handed to omp.
const MAX_ARG: usize = 2048;

/// The `schemaVersion` of omp's `plugin-marketplace.schema.json` this build reads.
pub const MARKETPLACE_SCHEMA_VERSION: u64 = 1;

/// What a plugin action failed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManageError {
    /// The id or source cannot be handed to omp: the rule it breaks.
    Refused(String),
    /// omp has no installed plugin of this id.
    NotInstalled(String),
    /// omp exited non-zero or was stopped without a typed answer: the command, and what it said.
    Failed { command: String, said: String },
    /// omp answered `ok: false`: its code, and its message for a person.
    Omp {
        command: String,
        code: OmpErrorCode,
        message: String,
    },
    /// omp's `plugin marketplace list --json` printed no `schemaVersion`: this omp has no typed plugin answers.
    NoPluginJson,
    /// omp's answer carries no `schemaVersion` (none), or one this build does not read.
    Contract {
        command: String,
        schema_version: Option<String>,
    },
    /// omp printed JSON of a shape this build does not read: the command, and what was wrong.
    Shape { command: String, expected: String },
    /// omp said it was done, yet its plugin list does not show the change.
    NotDone { command: String, found: String },
    /// Reading omp's plugin list failed.
    List(PluginListError),
}

impl std::fmt::Display for ManageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManageError::Refused(why) => f.write_str(why),
            ManageError::NotInstalled(id) => write!(f, "omp has no installed plugin `{id}`"),
            ManageError::Failed { command, said } => write!(f, "{command} failed: {said}"),
            ManageError::Omp {
                command,
                code,
                message,
            } => write!(f, "{command} failed: {message} ({})", code.as_str()),
            ManageError::NoPluginJson => write!(
                f,
                "Settings → Integrations → Marketplaces and Plugins need omp's typed plugin answers \
                 (plugin-marketplace.schema.json v{MARKETPLACE_SCHEMA_VERSION}), which `omp plugin marketplace list \
                 --json` did not print: install the Les-Sherpas build of omp, {} or later",
                omp_plugins_min()
            ),
            ManageError::Contract {
                command,
                schema_version: None,
            } => write!(
                f,
                "{command} printed no schemaVersion: Settings → Integrations → Marketplaces and Plugins read omp's \
                 plugin-marketplace.schema.json v{MARKETPLACE_SCHEMA_VERSION}, answered from omp {}: upgrade omp \
                 (`omp update`)",
                omp_plugins_min()
            ),
            ManageError::Contract {
                command,
                schema_version: Some(found),
            } => write!(
                f,
                "{command} printed schemaVersion {found}, and this Overlord reads plugin-marketplace.schema.json \
                 v{MARKETPLACE_SCHEMA_VERSION} (omp {} and later releases of it): upgrade Overlord",
                omp_plugins_min()
            ),
            ManageError::Shape { command, expected } => write!(
                f,
                "{command} printed an answer this Overlord does not read: {expected}. Upgrade Overlord, or report \
                 the omp version"
            ),
            ManageError::NotDone { command, found } => {
                write!(f, "{command} said it was done, but {found}")
            }
            ManageError::List(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ManageError {}

impl From<PluginListError> for ManageError {
    fn from(e: PluginListError) -> ManageError {
        ManageError::List(e)
    }
}

/// `error.code` of omp's `plugin-marketplace.schema.json` v1: a closed set, a new code comes with a new schemaVersion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OmpErrorCode {
    InvalidArgument,
    MarketplaceNotFound,
    MarketplaceAlreadyExists,
    MarketplaceRenamed,
    MarketplaceSourceUnavailable,
    PluginNotFound,
    PluginAlreadyInstalled,
    PluginNotInstalled,
    PluginIdInvalid,
    PluginAmbiguous,
    ScopeAmbiguous,
    OperationFailed,
}

impl OmpErrorCode {
    /// The code as omp prints it.
    pub fn as_str(self) -> &'static str {
        match self {
            OmpErrorCode::InvalidArgument => "INVALID_ARGUMENT",
            OmpErrorCode::MarketplaceNotFound => "MARKETPLACE_NOT_FOUND",
            OmpErrorCode::MarketplaceAlreadyExists => "MARKETPLACE_ALREADY_EXISTS",
            OmpErrorCode::MarketplaceRenamed => "MARKETPLACE_RENAMED",
            OmpErrorCode::MarketplaceSourceUnavailable => "MARKETPLACE_SOURCE_UNAVAILABLE",
            OmpErrorCode::PluginNotFound => "PLUGIN_NOT_FOUND",
            OmpErrorCode::PluginAlreadyInstalled => "PLUGIN_ALREADY_INSTALLED",
            OmpErrorCode::PluginNotInstalled => "PLUGIN_NOT_INSTALLED",
            OmpErrorCode::PluginIdInvalid => "PLUGIN_ID_INVALID",
            OmpErrorCode::PluginAmbiguous => "PLUGIN_AMBIGUOUS",
            OmpErrorCode::ScopeAmbiguous => "SCOPE_AMBIGUOUS",
            OmpErrorCode::OperationFailed => "OPERATION_FAILED",
        }
    }
}

/// What a plugin action did, as omp answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginActionOutcome {
    /// omp knows the marketplace `name` now, from `source` as omp registered it; its plugins install as
    /// `<name>@<marketplace>`.
    MarketplaceAdded { name: String, source: String },
    /// omp already had a marketplace from this source, as `name` from `source`: nothing changed.
    MarketplaceKnown { name: String, source: String },
    /// omp cloned the marketplace `name` again: the plugins its catalog added, removed and changed the version of.
    MarketplaceRefreshed {
        name: String,
        added: Vec<String>,
        removed: Vec<String>,
        updated: Vec<String>,
    },
    /// The plugin is installed at `version`. `overlord`: its `plugin.json` carries an Overlord block, so it is listed
    /// on Settings → Plugins; false, it gives omp's sessions only.
    Installed {
        id: String,
        version: String,
        overlord: bool,
    },
    /// omp loads it again, everywhere it runs.
    Enabled { id: String },
    /// omp no longer loads it, everywhere it runs; running sessions keep it until they restart.
    Disabled { id: String },
    /// omp reinstalled it from its source: `from` and `to` are equal when it was already current.
    Upgraded {
        id: String,
        from: String,
        to: String,
    },
    /// omp removed it.
    Removed { id: String },
}

/// `id` as omp's argument: an id omp lists (`name@marketplace`, an npm name, a scoped `@scope/name`), never a flag.
fn checked_id(id: &str) -> Result<&str, ManageError> {
    let fits = !id.is_empty()
        && id.len() <= MAX_ARG
        && !id.starts_with('-')
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '@'));
    if fits {
        Ok(id)
    } else {
        Err(ManageError::Refused(format!(
            "`{id}` is not a plugin id: letters, digits and . _ - / @, not starting with -"
        )))
    }
}

/// `id` split as `(name, marketplace)`: what `install` takes.
fn marketplace_id(id: &str) -> Result<(&str, &str), ManageError> {
    let id = checked_id(id)?;
    match id.rsplit_once('@') {
        Some((name, marketplace))
            if !name.is_empty() && !name.starts_with('@') && !marketplace.is_empty() =>
        {
            Ok((name, marketplace))
        }
        _ => Err(ManageError::Refused(format!(
            "`{id}` is not `<name>@<marketplace>`: install a plugin from a marketplace omp knows"
        ))),
    }
}

/// A marketplace source as omp's argument: `owner/repo`, a git URL or a local path, never a flag.
pub(super) fn checked_source(source: &str) -> Result<&str, ManageError> {
    let source = source.trim();
    if source.is_empty()
        || source.len() > MAX_ARG
        || source.starts_with('-')
        || source.chars().any(char::is_control)
    {
        return Err(ManageError::Refused(format!(
            "`{source}` is not a marketplace source: owner/repo, a git URL or a local path"
        )));
    }
    Ok(source)
}

/// The GitHub repository `source` names, as lowercase `owner/repo`: `owner/repo` itself, or an https, http or ssh git
/// URL whose host is github.com, with or without `.git`. None for a local path or another host (a dotless one like
/// `https://les-sherpas/agent-skills` included), which compare as written.
pub fn github_repo(source: &str) -> Option<String> {
    let lower = source.trim().to_ascii_lowercase();
    let lower = lower.trim_end_matches('/');
    let lower = lower.strip_suffix(".git").unwrap_or(lower);
    let path = if let Some((scheme, rest)) = lower.split_once("://") {
        if !matches!(scheme, "https" | "http" | "ssh") {
            return None;
        }
        let rest = rest.strip_prefix("git@").unwrap_or(rest);
        rest.strip_prefix("github.com/")?
    } else if let Some(rest) = lower.strip_prefix("git@") {
        rest.strip_prefix("github.com:")?
    } else {
        lower
            .strip_prefix("github.com/")
            .or_else(|| lower.strip_prefix("github.com:"))
            .unwrap_or(lower)
    };
    let (owner, repo) = path.split_once('/')?;
    let part = |s: &str| !s.is_empty() && !s.starts_with(['.', '~']) && !s.contains(['/', ':']);
    (part(owner) && part(repo)).then(|| path.to_owned())
}

/// Whether two marketplace sources name the same catalog: the same GitHub repository in any spelling
/// ([`github_repo`]), else the same text bar surrounding blanks and a trailing `/`.
pub fn same_source(a: &str, b: &str) -> bool {
    match (github_repo(a), github_repo(b)) {
        (Some(a), Some(b)) => a == b,
        (None, None) => a.trim().trim_end_matches('/') == b.trim().trim_end_matches('/'),
        _ => false,
    }
}

/// How a command reads to the person: `omp plugin install a@b`.
pub(super) fn command_of(args: &[&str]) -> String {
    format!("omp {}", args.join(" "))
}

/// `args` run through omp, as it ended: a program that is not there, or a run stopped by its time limit or an abort,
/// is the error. With `auth`, omp's git gets the marketplace's token, and what omp says back is masked before anything
/// reads it.
fn spawn(
    env: &Env,
    exec: &dyn Exec,
    args: &[&str],
    auth: Option<&GitAuth>,
) -> Result<Ran, ManageError> {
    let mut ran = Omp::new(env, exec)
        .run(args, auth.map_or(&[], GitAuth::env))
        .map_err(|e| ManageError::Failed {
            command: command_of(args),
            said: e.message().to_owned(),
        })?;
    if let Some(auth) = auth {
        ran.out = auth.mask(&ran.out);
        ran.err = auth.mask(&ran.err);
    }
    if ran.timed_out || ran.aborted {
        return Err(failed(command_of(args), &ran));
    }
    Ok(ran)
}

/// A run that ended without an answer: what it said, stderr first.
fn failed(command: String, ran: &Ran) -> ManageError {
    let said = [ran.err.trim(), ran.out.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .map_or_else(|| format!("exit code {}", ran.code), str::to_owned);
    let said = if ran.timed_out {
        format!("stopped at its time limit; {said}")
    } else {
        said
    };
    ManageError::Failed { command, said }
}

/// `args` run through omp: its stdout on exit 0, else what it said.
fn run(env: &Env, exec: &dyn Exec, args: &[&str]) -> Result<String, ManageError> {
    let ran = spawn(env, exec, args, None)?;
    if ran.code != 0 {
        return Err(failed(command_of(args), &ran));
    }
    Ok(ran.out)
}

/// A `serde_path_to_error` failure as the shape omp's answer missed.
fn shape<E: std::fmt::Display>(command: &str, e: &serde_path_to_error::Error<E>) -> ManageError {
    ManageError::Shape {
        command: command.to_owned(),
        expected: if e.path().to_string() == "." {
            e.inner().to_string()
        } else {
            format!("`{}`: {}", e.path(), e.inner())
        },
    }
}

/// omp's stdout read into `T`, whose fields are the whole answer.
fn parse<T: DeserializeOwned>(command: &str, said: &str) -> Result<T, ManageError> {
    let mut json = serde_json::Deserializer::from_str(said.trim());
    serde_path_to_error::deserialize(&mut json).map_err(|e| shape(command, &e))
}

/// The fields of an answer left once its envelope is read, into `T`, which names them all.
fn fields<T: DeserializeOwned>(command: &str, rest: Map<String, Value>) -> Result<T, ManageError> {
    serde_path_to_error::deserialize(Value::Object(rest)).map_err(|e| shape(command, &e))
}

/// A field of an answer that is not what the command asked for.
fn mismatch(command: &str, field: &str, got: &str, want: &str) -> ManageError {
    ManageError::Shape {
        command: command.to_owned(),
        expected: format!("`{field}` is `{got}`, not `{want}`"),
    }
}

/// `ok: false`'s fields besides the envelope.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OmpFailure {
    error: OmpFailureError,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OmpFailureError {
    code: OmpErrorCode,
    message: String,
}

/// `args` (ending in `--json`) run through omp and read as `plugin-marketplace.schema.json` v1 for `command` (its
/// `command` field, `install`, `marketplace add`, …): `T`, the fields besides `schemaVersion`, `command` and `ok`, when
/// omp answers `ok: true`; [`ManageError::Omp`] when it answers `ok: false` (exit 1, still on stdout).
fn run_v1<T: DeserializeOwned>(
    env: &Env,
    exec: &dyn Exec,
    args: &[&str],
    command: &str,
    auth: Option<&GitAuth>,
) -> Result<T, ManageError> {
    let shown = command_of(args);
    let (ran, ok, doc) = envelope_v1(env, exec, args, command, auth)?;
    match ok {
        false => Err(omp_failure(shown, doc)?),
        true if ran.code == 0 => fields(&shown, doc),
        true => Err(failed(shown, &ran)),
    }
}

/// `ok: false`'s `error` as [`ManageError::Omp`]; an answer of another shape is the error.
fn omp_failure(shown: String, doc: Map<String, Value>) -> Result<ManageError, ManageError> {
    let failure: OmpFailure = fields(&shown, doc)?;
    Ok(ManageError::Omp {
        command: shown,
        code: failure.error.code,
        message: failure.error.message,
    })
}

/// [`run_v1`]'s run and envelope: the run, `ok`, and the fields besides `schemaVersion`, `command` and `ok`.
fn envelope_v1(
    env: &Env,
    exec: &dyn Exec,
    args: &[&str],
    command: &str,
    auth: Option<&GitAuth>,
) -> Result<(Ran, bool, Map<String, Value>), ManageError> {
    let shown = command_of(args);
    let ran = spawn(env, exec, args, auth)?;
    let mut doc = match serde_json::from_str::<Value>(ran.out.trim()) {
        Ok(Value::Object(doc)) => doc,
        _ if ran.code != 0 => return Err(failed(shown, &ran)),
        _ => {
            return Err(ManageError::Contract {
                command: shown,
                schema_version: None,
            });
        }
    };
    match doc.remove("schemaVersion") {
        Some(v) if v.as_u64() == Some(MARKETPLACE_SCHEMA_VERSION) => {}
        None if ran.code != 0 => return Err(failed(shown, &ran)),
        found => {
            return Err(ManageError::Contract {
                command: shown,
                schema_version: found.map(|v| v.to_string()),
            });
        }
    }
    match doc.remove("command") {
        Some(Value::String(said)) if said == command => {}
        said => {
            let got = said.map_or_else(|| "missing".to_owned(), |v| v.to_string());
            return Err(mismatch(&shown, "command", &got, command));
        }
    }
    match doc.remove("ok") {
        Some(Value::Bool(ok)) => Ok((ran, ok, doc)),
        ok => {
            let got = ok.map_or_else(|| "missing".to_owned(), |v| v.to_string());
            Err(mismatch(&shown, "ok", &got, "true or false"))
        }
    }
}

/// The marketplaces omp knows, read as proof that this omp answers `plugin-marketplace.schema.json` v1, before anything
/// runs that changes omp's plugins: a typed capability, not a version number, since only the Les-Sherpas build of omp has
/// it whatever upstream's version.
fn require_plugin_json(env: &Env, exec: &dyn Exec) -> Result<Vec<OmpMarketplace>, ManageError> {
    marketplaces(env, exec).map_err(|e| match e {
        ManageError::Contract {
            schema_version: None,
            ..
        } => ManageError::NoPluginJson,
        other => other,
    })
}

/// One marketplace omp knows (`plugin-marketplace.schema.json` v1, `Marketplace`). The fields no caller reads are named
/// all the same, so a new one is refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OmpMarketplace {
    pub(super) name: String,
    /// As omp registered it: an URL, `owner/repo` or an absolute local path.
    pub(super) source: String,
    #[serde(rename = "sourceType")]
    _source_type: String,
    #[serde(rename = "pluginCount")]
    _plugin_count: Option<u64>,
    #[serde(rename = "addedAt")]
    _added_at: String,
    #[serde(rename = "updatedAt")]
    _updated_at: String,
}

/// One plugin a marketplace's cached catalog offers (`plugin-marketplace.schema.json` v1, `Discover.plugins`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OmpCatalogPlugin {
    pub(super) name: String,
    pub(super) marketplace: String,
    pub(super) version: Option<String>,
    pub(super) description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Discovered {
    /// The marketplace asked for; null when every marketplace was listed, as here.
    #[serde(rename = "marketplace")]
    _marketplace: Option<String>,
    plugins: Vec<OmpCatalogPlugin>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarketplaceListed {
    marketplaces: Vec<OmpMarketplace>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarketplaceAdded {
    marketplace: OmpMarketplace,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarketplaceRemoved {
    removed: String,
}

/// `marketplace update`'s answer (`MarketplaceUpdate`): one result per marketplace named, `ok` false when one failed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarketplaceUpdated {
    results: Vec<MarketplaceUpdateResult>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarketplaceUpdateResult {
    name: String,
    status: UpdateStatus,
    changes: Option<CatalogChanges>,
    error: Option<OmpFailureError>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum UpdateStatus {
    Updated,
    Failed,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogChanges {
    added: Vec<String>,
    removed: Vec<String>,
    updated: Vec<CatalogChange>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogChange {
    name: String,
    #[serde(rename = "from")]
    _from: Option<String>,
    #[serde(rename = "to")]
    _to: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OmpScope {
    User,
    Project,
}

/// `install`'s answer (`Install`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Installed {
    #[serde(rename = "dryRun")]
    dry_run: bool,
    plugin: String,
    marketplace: String,
    #[serde(rename = "scope")]
    _scope: OmpScope,
    #[serde(rename = "from")]
    _from: Option<String>,
    #[serde(rename = "to")]
    _to: Option<String>,
    #[serde(rename = "installPath")]
    _install_path: Option<String>,
}

/// `uninstall`'s answer (`Uninstall`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Uninstalled {
    #[serde(rename = "dryRun")]
    dry_run: bool,
    plugin: String,
    #[serde(rename = "removed")]
    _removed: Vec<UninstalledFrom>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UninstalledFrom {
    #[serde(rename = "scope")]
    _scope: OmpScope,
    #[serde(rename = "version")]
    _version: Option<String>,
}

/// `upgrade`'s answer (`Upgrade`): one row per scope reinstalled.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Upgraded {
    #[serde(rename = "dryRun")]
    dry_run: bool,
    upgrades: Vec<UpgradedRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpgradedRow {
    plugin: String,
    #[serde(rename = "scope")]
    _scope: OmpScope,
    #[serde(rename = "from")]
    _from: Option<String>,
    to: Option<String>,
    #[serde(rename = "change")]
    _change: Option<VersionChange>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum VersionChange {
    Upgrade,
    Reinstall,
    Downgrade,
}

/// `omp plugin uninstall <npm name> --dry-run --json`, an npm, git or linked plugin's preview (no schemaVersion).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NpmUninstallPreview {
    #[serde(rename = "dryRun")]
    dry_run: bool,
    action: String,
    plugin: String,
    source: String,
}

/// `omp plugin uninstall <npm name> --json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NpmUninstalled {
    uninstalled: String,
}

/// `omp plugin upgrade <npm name> --json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NpmUpgraded {
    upgraded: String,
    #[serde(rename = "from")]
    _from: Option<String>,
    to: String,
    #[serde(rename = "changed")]
    _changed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Enabled {
    enabled: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disabled {
    disabled: String,
}

/// The installed plugin of `id`, from omp's list now.
fn find(env: &Env, exec: &dyn Exec, id: &str) -> Result<Option<InstalledPlugin>, ManageError> {
    Ok(Loader::installed(env, exec)?
        .into_iter()
        .find(|p| p.id == id))
}

/// A dev folder is Overlord's reading of a folder, not omp's install.
fn dev_folder(id: &str) -> ManageError {
    ManageError::Refused(format!(
        "`{id}` is a dev folder, which omp does not manage: remove it from `plugins.dev_dirs`, or delete its folder \
         in the personal plugin workspace"
    ))
}

/// The marketplaces omp knows: `omp plugin marketplace list --json`.
pub(super) fn marketplaces(env: &Env, exec: &dyn Exec) -> Result<Vec<OmpMarketplace>, ManageError> {
    let args = ["plugin", "marketplace", "list", "--json"];
    let listed: MarketplaceListed = run_v1(env, exec, &args, "marketplace list", None)?;
    Ok(listed.marketplaces)
}

/// The git credential for `token` on the marketplace omp knows as `marketplace`, read off omp's list; none without a
/// token.
fn auth_for(
    env: &Env,
    exec: &dyn Exec,
    marketplace: &str,
    token: Option<&Token>,
) -> Result<Option<GitAuth>, ManageError> {
    let Some(token) = token else {
        return Ok(None);
    };
    let known = marketplaces(env, exec)?;
    let found = known
        .iter()
        .find(|m| m.name == marketplace)
        .ok_or_else(|| ManageError::Refused(format!("omp knows no marketplace `{marketplace}`")))?;
    GitAuth::new(&found.source, token).map(Some)
}

/// A clone omp failed without a token: says the marketplace has none, the usual reason a private one is refused.
fn without_token(e: ManageError, marketplace: &str) -> ManageError {
    let hint = format!(
        ". `{marketplace}` has no token: if its repository is private, pick the secret holding a token that can read it"
    );
    match e {
        ManageError::Failed { command, said } => ManageError::Failed {
            command,
            said: format!("{said}{hint}"),
        },
        ManageError::Omp {
            command,
            code,
            message,
        } => ManageError::Omp {
            command,
            code,
            message: format!("{message}{hint}"),
        },
        other => other,
    }
}

/// Every plugin of every marketplace omp knows, from their cached catalogs: `omp plugin discover --json`.
pub(super) fn discover(env: &Env, exec: &dyn Exec) -> Result<Vec<OmpCatalogPlugin>, ManageError> {
    let args = ["plugin", "discover", "--json"];
    let discovered: Discovered = run_v1(env, exec, &args, "discover", None)?;
    Ok(discovered.plugins)
}

/// `omp plugin marketplace add <source> --json`, git given `token` for the source when there is one; the outcome's name
/// and source are the ones omp registered. A source omp already has ([`same_source`]) is no error: omp answers
/// `MARKETPLACE_ALREADY_EXISTS`, and the outcome names the marketplace it has. The same name from another source stays
/// omp's refusal.
pub fn add_marketplace(
    env: &Env,
    exec: &dyn Exec,
    source: &str,
    token: Option<&Token>,
) -> Result<PluginActionOutcome, ManageError> {
    let source = checked_source(source)?;
    let auth = token.map(|t| GitAuth::new(source, t)).transpose()?;
    require_plugin_json(env, exec)?;
    let args = ["plugin", "marketplace", "add", source, "--json"];
    match run_v1::<MarketplaceAdded>(env, exec, &args, "marketplace add", auth.as_ref()) {
        Ok(added) => Ok(PluginActionOutcome::MarketplaceAdded {
            name: added.marketplace.name,
            source: added.marketplace.source,
        }),
        Err(
            refused @ ManageError::Omp {
                code: OmpErrorCode::MarketplaceAlreadyExists,
                ..
            },
        ) => match marketplaces(env, exec)?
            .into_iter()
            .find(|m| same_source(&m.source, source))
        {
            Some(known) => Ok(PluginActionOutcome::MarketplaceKnown {
                name: known.name,
                source: known.source,
            }),
            None => Err(refused),
        },
        Err(e) if auth.is_none() => Err(without_token(e, source)),
        Err(e) => Err(e),
    }
}

/// `omp plugin marketplace update <name> --json`: omp clones the marketplace again, git given `token` when there is one.
/// omp answers a failed clone as a result of its own (`status: failed`, its `error`), read as [`ManageError::Omp`].
pub fn refresh_marketplace(
    env: &Env,
    exec: &dyn Exec,
    name: &str,
    token: Option<&Token>,
) -> Result<PluginActionOutcome, ManageError> {
    let name = checked_id(name)?;
    require_plugin_json(env, exec)?;
    let auth = auth_for(env, exec, name, token)?;
    let args = ["plugin", "marketplace", "update", name, "--json"];
    let shown = command_of(&args);
    let no_token = |e: ManageError| match token {
        Some(_) => e,
        None => without_token(e, name),
    };
    let (ran, ok, doc) = envelope_v1(env, exec, &args, "marketplace update", auth.as_ref())?;
    if !ok && doc.contains_key("error") {
        return Err(no_token(omp_failure(shown, doc)?));
    }
    let answer: MarketplaceUpdated = fields(&shown, doc)?;
    let mut results = answer.results.into_iter();
    let result = match (results.next(), results.next()) {
        (Some(result), None) if result.name == name => result,
        (Some(result), None) => {
            return Err(mismatch(&shown, "results[0].name", &result.name, name));
        }
        _ => {
            return Err(ManageError::Shape {
                command: shown,
                expected: format!("one result, for `{name}`"),
            });
        }
    };
    match (result.status, result.changes, result.error) {
        (UpdateStatus::Updated, Some(changes), None) if ok && ran.code == 0 => {
            Ok(PluginActionOutcome::MarketplaceRefreshed {
                name: result.name,
                added: changes.added,
                removed: changes.removed,
                updated: changes.updated.into_iter().map(|c| c.name).collect(),
            })
        }
        (UpdateStatus::Failed, None, Some(error)) if !ok => Err(no_token(ManageError::Omp {
            command: shown,
            code: error.code,
            message: error.message,
        })),
        _ => Err(ManageError::Shape {
            command: shown,
            expected: "`ok` true with an updated result and its changes, or false with a failed result and its \
                       error"
                .to_owned(),
        }),
    }
}

/// `omp plugin marketplace remove <name> --json`: omp forgets the marketplace and keeps the plugins installed from it.
pub(super) fn remove_marketplace(
    env: &Env,
    exec: &dyn Exec,
    name: &str,
) -> Result<(), ManageError> {
    let args = ["plugin", "marketplace", "remove", name, "--json"];
    let removed: MarketplaceRemoved = run_v1(env, exec, &args, "marketplace remove", None)?;
    if removed.removed != name {
        return Err(mismatch(
            &command_of(&args),
            "removed",
            &removed.removed,
            name,
        ));
    }
    Ok(())
}

/// `omp plugin install <name@marketplace> --json`, once omp's marketplace list has that marketplace: omp reads any
/// other `<a>@<b>` as the npm package `a` at version `b`. git gets `token`, the marketplace's, for what omp clones from
/// it. Then the plugin as omp lists it, which says whether it carries an Overlord block.
pub fn install(
    env: &Env,
    exec: &dyn Exec,
    id: &str,
    token: Option<&Token>,
) -> Result<PluginActionOutcome, ManageError> {
    let (_, marketplace) = marketplace_id(id)?;
    let known = require_plugin_json(env, exec)?;
    let Some(found) = known.iter().find(|m| m.name == marketplace) else {
        return Err(ManageError::Refused(format!(
            "omp knows no marketplace `{marketplace}`: add it first, then install `{id}`"
        )));
    };
    let auth = token.map(|t| GitAuth::new(&found.source, t)).transpose()?;
    let args = ["plugin", "install", id, "--json"];
    let command = command_of(&args);
    let answer: Installed = run_v1(env, exec, &args, "install", auth.as_ref())?;
    if answer.dry_run {
        return Err(mismatch(&command, "dryRun", "true", "false"));
    }
    if answer.plugin != id {
        return Err(mismatch(&command, "plugin", &answer.plugin, id));
    }
    if answer.marketplace != marketplace {
        return Err(mismatch(
            &command,
            "marketplace",
            &answer.marketplace,
            marketplace,
        ));
    }
    let found = find(env, exec, id)?.ok_or_else(|| ManageError::NotDone {
        command,
        found: format!("omp's plugin list has no `{id}`"),
    })?;
    Ok(PluginActionOutcome::Installed {
        overlord: load(&found).is_some(),
        id: found.id,
        version: found.version,
    })
}

/// `omp plugin enable|disable <id> --json`: omp answers `{"enabled": id}` or `{"disabled": id}`; the list then shows the
/// flag.
pub fn set_enabled(
    env: &Env,
    exec: &dyn Exec,
    id: &str,
    enabled: bool,
) -> Result<PluginActionOutcome, ManageError> {
    let id = checked_id(id)?;
    if find(env, exec, id)?.is_none() {
        return Err(ManageError::NotInstalled(id.to_owned()));
    }
    let verb = if enabled { "enable" } else { "disable" };
    let args = ["plugin", verb, id, "--json"];
    let command = command_of(&args);
    let said = run(env, exec, &args)?;
    let named = if enabled {
        parse::<Enabled>(&command, &said)?.enabled
    } else {
        parse::<Disabled>(&command, &said)?.disabled
    };
    if named != id {
        return Err(mismatch(
            &command,
            if enabled { "enabled" } else { "disabled" },
            &named,
            id,
        ));
    }
    match find(env, exec, id)? {
        Some(found) if found.enabled == enabled => Ok(if enabled {
            PluginActionOutcome::Enabled { id: id.to_owned() }
        } else {
            PluginActionOutcome::Disabled { id: id.to_owned() }
        }),
        Some(_) => Err(ManageError::NotDone {
            command,
            found: format!(
                "omp's plugin list shows `{id}` still {}",
                if enabled { "off" } else { "on" }
            ),
        }),
        None => Err(ManageError::NotDone {
            command,
            found: format!("omp's plugin list no longer has `{id}`"),
        }),
    }
}

/// `omp plugin upgrade <id> --json`: omp reinstalls it from its source, git given `token`, its marketplace's, for what
/// omp clones. `from` is the version omp listed before, `to` the one omp answers it reinstalled.
pub fn upgrade(
    env: &Env,
    exec: &dyn Exec,
    id: &str,
    token: Option<&Token>,
) -> Result<PluginActionOutcome, ManageError> {
    let id = checked_id(id)?;
    let before = find(env, exec, id)?.ok_or_else(|| ManageError::NotInstalled(id.to_owned()))?;
    let args = ["plugin", "upgrade", id, "--json"];
    let command = command_of(&args);
    let to = match &before.source {
        PluginSource::Dev => return Err(dev_folder(id)),
        PluginSource::Marketplace { marketplace } => {
            require_plugin_json(env, exec)?;
            let auth = auth_for(env, exec, marketplace, token)?;
            let answer: Upgraded = run_v1(env, exec, &args, "upgrade", auth.as_ref())?;
            if answer.dry_run {
                return Err(mismatch(&command, "dryRun", "true", "false"));
            }
            if let Some(other) = answer.upgrades.iter().find(|row| row.plugin != id) {
                return Err(mismatch(&command, "upgrades[].plugin", &other.plugin, id));
            }
            let Some(row) = answer.upgrades.into_iter().next() else {
                return Err(ManageError::NotDone {
                    command,
                    found: "its answer lists no reinstalled scope".to_owned(),
                });
            };
            row.to
                .ok_or_else(|| mismatch(&command, "upgrades[0].to", "null", "a version"))?
        }
        PluginSource::Npm => {
            let answer: NpmUpgraded = parse(&command, &run(env, exec, &args)?)?;
            if answer.upgraded != id {
                return Err(mismatch(&command, "upgraded", &answer.upgraded, id));
            }
            answer.to
        }
    };
    Ok(PluginActionOutcome::Upgraded {
        id: id.to_owned(),
        from: before.version,
        to,
    })
}

/// `omp plugin uninstall <id> --json`. A marketplace plugin's id is exact, so omp removes that one and answers which
/// installs went. An npm plugin's name could also be the bare name of a marketplace plugin, which omp would remove
/// instead: its `--dry-run --json` preview must name it, from npm, first.
pub fn uninstall(env: &Env, exec: &dyn Exec, id: &str) -> Result<PluginActionOutcome, ManageError> {
    let id = checked_id(id)?;
    let found = find(env, exec, id)?.ok_or_else(|| ManageError::NotInstalled(id.to_owned()))?;
    let args = ["plugin", "uninstall", id, "--json"];
    let command = command_of(&args);
    match found.source {
        PluginSource::Dev => return Err(dev_folder(id)),
        PluginSource::Marketplace { .. } => {
            require_plugin_json(env, exec)?;
            let answer: Uninstalled = run_v1(env, exec, &args, "uninstall", None)?;
            if answer.dry_run {
                return Err(mismatch(&command, "dryRun", "true", "false"));
            }
            if answer.plugin != id {
                return Err(mismatch(&command, "plugin", &answer.plugin, id));
            }
        }
        PluginSource::Npm => {
            let preview_args = ["plugin", "uninstall", id, "--dry-run", "--json"];
            let preview_command = command_of(&preview_args);
            let preview: NpmUninstallPreview =
                parse(&preview_command, &run(env, exec, &preview_args)?)?;
            for (field, got, want) in [
                (
                    "dryRun",
                    if preview.dry_run { "true" } else { "false" },
                    "true",
                ),
                ("action", preview.action.as_str(), "uninstall"),
                ("plugin", preview.plugin.as_str(), id),
                ("source", preview.source.as_str(), "npm"),
            ] {
                if got != want {
                    return Err(mismatch(&preview_command, field, got, want));
                }
            }
            let answer: NpmUninstalled = parse(&command, &run(env, exec, &args)?)?;
            if answer.uninstalled != id {
                return Err(mismatch(&command, "uninstalled", &answer.uninstalled, id));
            }
        }
    }
    Ok(PluginActionOutcome::Removed { id: id.to_owned() })
}
