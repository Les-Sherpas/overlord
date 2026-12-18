//! The Overlord block of a plugin's `plugin.json` (`extensions["com.les-sherpas.overlord"]`): its type, the JSON Schema
//! generated from it (`contract/plugin/v1/manifest.schema.json`, held to the committed copy by a test), and its check.
//!
//! A block is checked in this order, so each answer names the first thing wrong: its declared contract (a major this
//! build does not serve, or a minor above its own, is [`Checked::Unsupported`] whatever else the block says, since a
//! newer contract may change the shape), then the schema (every violation, with a JSON pointer into `plugin.json`),
//! then the rules a schema cannot say.

use std::collections::HashSet;
use std::sync::LazyLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::permission::{
    GithubOwners, Permission, PermissionKind, is_https_origin, is_link_origin,
};
use super::{CONTRACT_MAJOR, CONTRACT_MINOR, NAMESPACE};

/// The JSON pointer of the Overlord block in `plugin.json`.
pub(super) fn block_pointer() -> String {
    format!("/extensions/{NAMESPACE}")
}

/// The contract version a plugin was written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ContractVersion {
    pub major: u32,
    pub minor: u32,
}

/// The icon names a screen's tab may show: lucide's, kebab-case. The tab strip is outside the sandbox, so a plugin names
/// one of these and never sends markup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum IconName {
    Activity,
    Archive,
    Bell,
    BookOpen,
    Bookmark,
    Bot,
    Calendar,
    ChartBar,
    CircleCheck,
    ClipboardList,
    Clock,
    Code,
    Compass,
    Database,
    FileText,
    Flag,
    Folder,
    GitBranch,
    GitPullRequest,
    Globe,
    Hash,
    Inbox,
    Kanban,
    Layers,
    LayoutDashboard,
    Lightbulb,
    ListChecks,
    ListTodo,
    MessageSquare,
    Newspaper,
    Package,
    Puzzle,
    Search,
    Settings,
    Shield,
    Sparkles,
    SquareTerminal,
    Star,
    Tag,
    Target,
    Timer,
    Users,
    Workflow,
    Zap,
}

/// Where a screen's tab sits: always in the strip, or opened from its **+** menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// Always in the strip, and cannot be closed.
    Resident,
    /// Opened from the strip's **+** menu, and closable.
    Launcher,
}

/// How tall a screen's dashboard card is: the frame under the card's head, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
pub enum CardSize {
    /// 96 px: one figure or a line of text.
    #[serde(rename = "s")]
    S,
    /// 176 px: a small chart or a short list.
    #[serde(rename = "m")]
    M,
    /// 352 px: a list of a dozen rows, each wrapping over a few lines (contract 1.6).
    #[serde(rename = "l")]
    L,
}

/// A screen that also draws as a card of the dashboard (contract 1.5; size `l` 1.6): the same entry, told
/// `surface: "card"` in `init`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardDecl {
    pub size: CardSize,
}

/// One dock screen a plugin adds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenDecl {
    /// Unique within the plugin; the tab's key is `screen:<plugin id>/<screen id>`.
    #[schemars(regex(pattern = r"^[a-z][a-z0-9-]{0,31}$"))]
    pub id: String,
    /// The tab's label.
    #[schemars(length(min = 1, max = 24))]
    pub title: String,
    pub icon: IconName,
    /// The screen's HTML file, relative to the plugin's root and inside its `web/` folder.
    #[schemars(length(min = 1))]
    pub entry: String,
    pub placement: Placement,
    /// The default position among plugin screens, after the core tabs; ties sort by title.
    #[serde(default)]
    pub order: i32,
    /// The screen may take the dock's Full screen.
    #[serde(default)]
    pub fill: bool,
    /// The screen also shows as a card of the dashboard, drawn at this size (contract 1.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardDecl>,
}

/// One choice of a [`SettingDecl::Choice`] setting.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChoiceOption {
    #[schemars(length(min = 1))]
    pub value: String,
    #[schemars(length(min = 1))]
    pub label: String,
}

/// Where Settings finds the values it offers for a [`SettingDecl::Text`] setting (contract 1.9). The field still takes any
/// value that fits the declaration; a suggestion that does not fit it is never offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SettingSuggest {
    /// The GitHub projects (V2) the user's tokens read, as `owner/number`, among the owners the plugin's `github.read`
    /// covers; needs a `github.read` permission.
    GithubProjects,
}

/// One setting a plugin declares, which Settings will draw (a later ticket). No secret kind: a plugin never holds a secret.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum SettingDecl {
    Text {
        #[schemars(regex(pattern = r"^[a-z][a-zA-Z0-9_-]{0,31}$"))]
        key: String,
        #[schemars(length(min = 1))]
        title: String,
        #[serde(default)]
        default: Option<String>,
        /// A regular expression the value must match.
        #[serde(default)]
        pattern: Option<String>,
        /// The most characters.
        #[serde(default)]
        max: Option<u32>,
        /// The values Settings offers as the user types (contract 1.9).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suggest: Option<SettingSuggest>,
    },
    Number {
        #[schemars(regex(pattern = r"^[a-z][a-zA-Z0-9_-]{0,31}$"))]
        key: String,
        #[schemars(length(min = 1))]
        title: String,
        #[serde(default)]
        default: Option<f64>,
        min: f64,
        max: f64,
        step: f64,
    },
    Switch {
        #[schemars(regex(pattern = r"^[a-z][a-zA-Z0-9_-]{0,31}$"))]
        key: String,
        #[schemars(length(min = 1))]
        title: String,
        #[serde(default)]
        default: Option<bool>,
    },
    Choice {
        #[schemars(regex(pattern = r"^[a-z][a-zA-Z0-9_-]{0,31}$"))]
        key: String,
        #[schemars(length(min = 1))]
        title: String,
        #[serde(default)]
        default: Option<String>,
        #[schemars(length(min = 1))]
        options: Vec<ChoiceOption>,
    },
}

impl SettingDecl {
    pub fn key(&self) -> &str {
        match self {
            SettingDecl::Text { key, .. }
            | SettingDecl::Number { key, .. }
            | SettingDecl::Switch { key, .. }
            | SettingDecl::Choice { key, .. } => key,
        }
    }
}

/// The Overlord block of a plugin's `plugin.json`, contract 1.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "Overlord plugin manifest, contract 1")]
pub struct PluginManifestV1 {
    pub contract: ContractVersion,
    #[serde(default)]
    pub screens: Vec<ScreenDecl>,
    /// What the plugin asks to be allowed; the user's consent covers the whole set.
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub settings: Vec<SettingDecl>,
}

/// The manifest's JSON Schema, as the contract commits it.
pub fn schema() -> Value {
    serde_json::to_value(schemars::schema_for!(PluginManifestV1)).unwrap_or(Value::Null)
}

/// One thing wrong with a plugin's block: where, in `plugin.json`'s JSON pointer, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestIssue {
    pub pointer: String,
    pub message: String,
}

/// What checking a block found.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    Ok(PluginManifestV1),
    Invalid(Vec<ManifestIssue>),
    /// It declares a contract this build does not serve: a major other than ours, or a minor above ours.
    Unsupported(ContractVersion),
}

static VALIDATOR: LazyLock<Result<jsonschema::Validator, String>> =
    LazyLock::new(|| jsonschema::validator_for(&schema()).map_err(|e| e.to_string()));

fn issue(relative: &str, message: impl Into<String>) -> ManifestIssue {
    ManifestIssue {
        pointer: format!("{}{relative}", block_pointer()),
        message: message.into(),
    }
}

/// The contract a block declares, when it declares two integers.
fn declared_contract(block: &Value) -> Option<ContractVersion> {
    let contract = block.get("contract")?;
    Some(ContractVersion {
        major: u32::try_from(contract.get("major")?.as_u64()?).ok()?,
        minor: u32::try_from(contract.get("minor")?.as_u64()?).ok()?,
    })
}

/// `entry` as a path inside the plugin's `web/` folder, relative to it: `web/index.html` is `index.html`. Only plain
/// components are accepted (no `..`, `.`, empty or absolute one, no backslash), so the result cannot leave the folder.
pub fn web_relative(entry: &str) -> Option<&str> {
    let inside = entry.strip_prefix("web/")?;
    let plain = !inside.is_empty()
        && !inside.contains('\\')
        && inside
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    plain.then_some(inside)
}

/// A path a `files.read` permission names: absolute, or under the home directory, with plain parts (a glob's `*` is allowed
/// in a part, a `..` or an empty part is not).
fn is_declared_path(path: &str) -> bool {
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix('/'));
    rest.is_some_and(|rest| {
        !path.contains(['\\', '\0'])
            && rest
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
    })
}

fn scope_issues(
    at: usize,
    field: &str,
    items: &[String],
    valid: fn(&str) -> bool,
    rule: &str,
) -> Vec<ManifestIssue> {
    let mut found = Vec::new();
    if items.is_empty() {
        found.push(issue(
            &format!("/permissions/{at}/{field}"),
            format!("`{field}` is empty: a permission names what it covers"),
        ));
    }
    for (n, item) in items.iter().enumerate() {
        if !valid(item) {
            found.push(issue(
                &format!("/permissions/{at}/{field}/{n}"),
                format!("`{item}` is not {rule}"),
            ));
        }
    }
    found
}

/// What a schema cannot say of `permissions[]`: each kind once, so that consent reads one line per kind, and each scope
/// a value the permission can act on.
fn permission_rules(permissions: &[Permission], issues: &mut Vec<ManifestIssue>) {
    let mut kinds = HashSet::<PermissionKind>::new();
    for (at, permission) in permissions.iter().enumerate() {
        if !kinds.insert(permission.kind()) {
            issues.push(issue(
                &format!("/permissions/{at}/kind"),
                format!(
                    "`{}` is declared twice: list each kind once, with all its scope",
                    permission.kind().as_str()
                ),
            ));
        }
        match permission {
            Permission::GithubRead {
                owners: GithubOwners::Named(owners),
            } => issues.extend(scope_issues(
                at,
                "owners",
                owners,
                |o| !o.is_empty() && !o.contains(['/', ' ']),
                "a GitHub owner (a user or organisation name, without a `/`)",
            )),
            Permission::FilesRead { paths } => issues.extend(scope_issues(
                at,
                "paths",
                paths,
                is_declared_path,
                "an absolute path or one under `~/`, with no `..`",
            )),
            Permission::Network { origins } => issues.extend(scope_issues(
                at,
                "origins",
                origins,
                is_https_origin,
                "an https origin such as `https://github.com`: no path, wildcard or user information",
            )),
            Permission::Links { origins } => issues.extend(scope_issues(
                at,
                "origins",
                origins,
                is_link_origin,
                "an https origin such as `https://github.com`, or `http://localhost:<port>`: no path, wildcard or user information",
            )),
            _ => {}
        }
    }
}

fn rules(manifest: &PluginManifestV1) -> Vec<ManifestIssue> {
    let mut issues = Vec::new();
    let mut seen = HashSet::new();
    for (at, screen) in manifest.screens.iter().enumerate() {
        if !seen.insert(screen.id.as_str()) {
            issues.push(issue(
                &format!("/screens/{at}/id"),
                format!(
                    "`{}` is declared twice: a screen id is unique within its plugin",
                    screen.id
                ),
            ));
        }
        if web_relative(&screen.entry).is_none() {
            issues.push(issue(
                &format!("/screens/{at}/entry"),
                format!(
                    "`{}` is not a file inside web/: write it as `web/<path>` with plain path parts",
                    screen.entry
                ),
            ));
        }
    }
    permission_rules(&manifest.permissions, &mut issues);
    let mut keys = HashSet::new();
    for (at, setting) in manifest.settings.iter().enumerate() {
        if let SettingDecl::Text {
            pattern: Some(pattern),
            ..
        } = setting
            && let Err(e) = regex::Regex::new(pattern)
        {
            issues.push(issue(
                &format!("/settings/{at}/pattern"),
                format!("`{pattern}` is not a regular expression: {e}"),
            ));
        }
        if let SettingDecl::Text {
            suggest: Some(SettingSuggest::GithubProjects),
            ..
        } = setting
            && !manifest
                .permissions
                .iter()
                .any(|p| matches!(p, Permission::GithubRead { .. }))
        {
            issues.push(issue(
                &format!("/settings/{at}/suggest"),
                "`github-projects` lists projects through the plugin's GitHub read: declare a `github.read` permission",
            ));
        }
        if let Some(default) = setting.default_json()
            && let Err(why) = super::settings::stored_text(setting, &default)
        {
            issues.push(issue(
                &format!("/settings/{at}/default"),
                format!("the default does not fit its own declaration: {why}"),
            ));
        }
        if !keys.insert(setting.key()) {
            issues.push(issue(
                &format!("/settings/{at}/key"),
                format!(
                    "`{}` is declared twice: a setting key is unique within its plugin",
                    setting.key()
                ),
            ));
        }
    }
    issues
}

/// Checks `block`, the value of `extensions["com.les-sherpas.overlord"]`.
pub fn check(block: &Value) -> Checked {
    if let Some(contract) = declared_contract(block)
        && (contract.major != CONTRACT_MAJOR || contract.minor > CONTRACT_MINOR)
    {
        return Checked::Unsupported(contract);
    }
    let validator = match &*VALIDATOR {
        Ok(validator) => validator,
        Err(why) => {
            return Checked::Invalid(vec![issue(
                "",
                format!("the manifest schema does not compile: {why}"),
            )]);
        }
    };
    let found: Vec<ManifestIssue> = validator
        .iter_errors(block)
        .map(|e| issue(&e.instance_path().to_string(), e.to_string()))
        .collect();
    if !found.is_empty() {
        return Checked::Invalid(found);
    }
    match serde_json::from_value::<PluginManifestV1>(block.clone()) {
        Ok(manifest) => {
            let broken = rules(&manifest);
            if broken.is_empty() {
                Checked::Ok(manifest)
            } else {
                Checked::Invalid(broken)
            }
        }
        Err(e) => Checked::Invalid(vec![issue("", e.to_string())]),
    }
}
