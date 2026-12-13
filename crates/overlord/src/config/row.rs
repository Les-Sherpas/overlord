//! One row of `overlord config get`, as the CLI prints it and the panel reads it, and the
//! settings page's sections and tabs. A row serialises to TS's JSON keys (camelCase, absent fields left out).
//!
//! The reduced product has no `Janitor` section (the nightly sweep is gone).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{AnyOfBuilder, ObjectBuilder, Schema, Type};
use utoipa::{PartialSchema, ToSchema};

use crate::secrets::Scope;
use crate::secrets::inventory::KeyStanding;

/// The page's sections, in the order it draws them. `Panel` holds the panel's own rows (its folds, its interval) and
/// the stored settings only the panel reads, the plugins' kill switch `plugins.enabled` among them. `McpServers`,
/// `Skills`, `Plugins` and `Marketplaces` hold no row: the page draws the agent dir's MCP servers and skills there
/// (`/api/mcp-servers`, `/api/skills`, with the logins of `/api/mcp-auth/*`), omp's plugins (`/api/plugins`) and omp's
/// marketplaces (`/api/plugins/marketplaces`). `Roles` holds what is set per role: each profile's `sessions.mcp.*` and
/// `sessions.skills.*` rows and the model of each role that has one; the page draws each role's prompt stack there
/// (`/api/roles`, `/api/parts`). `TaskPrompts` holds the one-shot prompts that belong to no session (Overlord's and,
/// while Vigie answers, Vigie's), `Voice` the text the `voice` tool serves: both are overridden whole
/// (`prompt_overrides`). `Sessions` holds how the workspace runs its sessions (its name, the pool, the sweeper, the
/// watchers, memory).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, ToSchema)]
pub enum Section {
    Roles,
    #[serde(rename = "Task prompts")]
    TaskPrompts,
    Voice,
    Models,
    Sessions,
    #[serde(rename = "MCP servers")]
    McpServers,
    Skills,
    Plugins,
    Marketplaces,
    /// Vigie can send this section's rows; overlordd never does (the MCP logins are omp's).
    #[serde(rename = "MCP logins")]
    McpLogins,
    Schedules,
    Capacity,
    Merge,
    Backup,
    Secrets,
    Telemetry,
    Vocabulary,
    Upgrade,
    /// Vigie can send this section's rows; overlordd never does (the nightly sweep is gone).
    Janitor,
    Panel,
    Vigie,
    Scouts,
    /// The flags of features still being built, each off until it is ready; drawn last, on its own tab.
    Experimental,
}

impl Section {
    /// `SECTIONS`, in order.
    pub const ALL: [Section; 23] = [
        Section::Roles,
        Section::TaskPrompts,
        Section::Voice,
        Section::Models,
        Section::Sessions,
        Section::McpServers,
        Section::Skills,
        Section::Plugins,
        Section::Marketplaces,
        Section::McpLogins,
        Section::Schedules,
        Section::Capacity,
        Section::Merge,
        Section::Backup,
        Section::Secrets,
        Section::Telemetry,
        Section::Vocabulary,
        Section::Upgrade,
        Section::Janitor,
        Section::Panel,
        Section::Vigie,
        Section::Scouts,
        Section::Experimental,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Section::Roles => "Roles",
            Section::TaskPrompts => "Task prompts",
            Section::Voice => "Voice",
            Section::Models => "Models",
            Section::Sessions => "Sessions",
            Section::McpServers => "MCP servers",
            Section::Skills => "Skills",
            Section::Plugins => "Plugins",
            Section::Marketplaces => "Marketplaces",
            Section::McpLogins => "MCP logins",
            Section::Schedules => "Schedules",
            Section::Capacity => "Capacity",
            Section::Merge => "Merge",
            Section::Backup => "Backup",
            Section::Secrets => "Secrets",
            Section::Telemetry => "Telemetry",
            Section::Vocabulary => "Vocabulary",
            Section::Upgrade => "Upgrade",
            Section::Janitor => "Janitor",
            Section::Panel => "Panel",
            Section::Vigie => "Vigie",
            Section::Scouts => "Scouts",
            Section::Experimental => "Experimental",
        }
    }
}

/// Vigie 0.2.1 names the Scouts section `Scout` (`vigie-api` `settings/row.rs`); the rows it answers in it are read as
/// `Scouts`, and overlordd always writes `Scouts`.
const VIGIE_SCOUTS: &str = "Scout";

/// Vigie draws its prompt rows in a section of its own named `Prompts`; overlordd has none, and reads them as
/// [`Section::TaskPrompts`], the section [`crate::vigie::merge`] draws them in.
const VIGIE_PROMPTS: &str = "Prompts";

/// Every section's name, as an unknown one's error lists them; Vigie's `Scout` and `Prompts` are left out.
#[expect(
    clippy::indexing_slicing,
    reason = "a const block cannot iterate; `i` stays below both arrays' length"
)]
const SECTION_NAMES: [&str; Section::ALL.len()] = {
    let mut names = [""; Section::ALL.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = Section::ALL[i].name();
        i += 1;
    }
    names
};

impl<'de> Deserialize<'de> for Section {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Section, D::Error> {
        let name = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
        match name.as_ref() {
            VIGIE_SCOUTS => return Ok(Section::Scouts),
            VIGIE_PROMPTS => return Ok(Section::TaskPrompts),
            _ => {}
        }
        Section::ALL
            .into_iter()
            .find(|section| section.name() == name)
            .ok_or_else(|| serde::de::Error::unknown_variant(&name, &SECTION_NAMES))
    }
}

/// Where a `set` argv takes the new value.
pub const VALUE: &str = "{value}";

/// Where the `secret.key` row's `add` argv takes the new secret's scope and name.
pub const SCOPE: &str = "{scope}";
pub const NAME: &str = "{name}";

/// `config set --id <id> --value VALUE`: the argv of every setting `config set` writes.
pub fn config_set(key: &str, id: &str) -> Vec<String> {
    [
        "config",
        "set",
        "--project",
        key,
        "--id",
        id,
        "--value",
        VALUE,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// `config unset --id <id>`: the argv that gives a setting `config set` writes its default back.
pub fn config_unset(key: &str, id: &str) -> Vec<String> {
    ["config", "unset", "--project", key, "--id", id]
        .map(str::to_owned)
        .to_vec()
}

/// The panel's feature flags (`panel.section.<flag>`): the section-visibility preferences ([`PanelFlag::SECTIONS`], on
/// by default) and the experimental ones ([`PanelFlag::EXPERIMENTAL`], off until the feature is ready). Off hides what
/// the flag covers; `todos` off also pauses every scout. TICKETS has none and always shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelFlag {
    Roles,
    Pins,
    Todos,
    /// The watcher's progress: the Tasks table's Progress column and a task's panel Progress row.
    Progress,
}

impl PanelFlag {
    pub const ALL: [PanelFlag; 4] = [
        PanelFlag::Roles,
        PanelFlag::Pins,
        PanelFlag::Todos,
        PanelFlag::Progress,
    ];

    /// The section-visibility preferences: `Section::Panel` rows, on by default.
    pub const SECTIONS: [PanelFlag; 3] = [PanelFlag::Roles, PanelFlag::Pins, PanelFlag::Todos];

    /// The experimental flags, the progress flag first: `Section::Experimental` rows, off by default.
    pub const EXPERIMENTAL: [PanelFlag; 1] = [PanelFlag::Progress];

    pub const fn name(self) -> &'static str {
        match self {
            PanelFlag::Roles => "roles",
            PanelFlag::Pins => "pins",
            PanelFlag::Todos => "todos",
            PanelFlag::Progress => "progress",
        }
    }

    /// Its settings id: `panel.section.<flag>`.
    pub const fn id(self) -> &'static str {
        match self {
            PanelFlag::Roles => "panel.section.roles",
            PanelFlag::Pins => "panel.section.pins",
            PanelFlag::Todos => "panel.section.todos",
            PanelFlag::Progress => "panel.section.progress",
        }
    }

    /// The section its row is drawn in: the preferences' `Panel`, the experimental flags' `Experimental`.
    pub const fn section(self) -> Section {
        match self {
            PanelFlag::Roles | PanelFlag::Pins | PanelFlag::Todos => Section::Panel,
            PanelFlag::Progress => Section::Experimental,
        }
    }

    /// What the workspace stores nothing for: the preferences on, an experimental flag off until it is ready.
    pub const fn fallback(self) -> &'static str {
        match self {
            PanelFlag::Roles | PanelFlag::Pins | PanelFlag::Todos => "on",
            PanelFlag::Progress => "off",
        }
    }
}

/// The panel's refresh interval (`panel.interval`) when the workspace stores none, in ms.
pub const PANEL_INTERVAL_DEFAULT: i64 = 3000;

/// What the usage bar says about the next reset (`panel.usage-reset`): `absolute`, the share of the week left then
/// (`30% in 4h 15m`); `delta`, what that reset gives back (`+14% in 4h 15m`).
pub const USAGE_RESETS: &[&str] = &["absolute", "delta"];
pub const USAGE_RESET_DEFAULT: &str = "absolute";

/// A choice of a `submenu` row, its value, its label, and what it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SettingOption {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub description: Option<String>,
    pub label: String,
    pub value: String,
}

/// The scout sources whose chats or channels an allowlist row picks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AllowlistSource {
    Whatsapp,
    Imessage,
    Slack,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands a reference"
)]
fn is_false(b: &bool) -> bool {
    !*b
}

/// What a role-access row lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AccessKind {
    Mcp,
    Skills,
}

/// What a `model` row enforces on the answers it asks the model for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Enforce {
    Tool,
}

/// A boolean that is `true` when present.
fn only_true() -> utoipa::openapi::schema::Object {
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::Type::Boolean)
        .enum_values(Some([true]))
        .build()
}

/// How the page edits a row. `switch`: Enter/Space flip it. `enum`: Enter/Space cycle
/// `values`. `submenu`: Enter opens `options`. `text`: an inline field (`secret` masks it; `mono` marks a path, url,
/// id, model or command). `number`: a whole number from `min`. `model`: a picker over the models, `off` the value
/// an explicit Off entry writes. `action`: Enter runs it. `secret`: a sealed secret. `allowlist`: a scout's chats as
/// chips over a search of `source`'s list. `access`: the names of `kind` (MCP servers or skills) a role starts with, as
/// chips over a search of the installed ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Control {
    Switch,
    Enum {
        values: Vec<String>,
    },
    Submenu {
        options: Vec<SettingOption>,
    },
    Text {
        #[serde(default, skip_serializing_if = "is_false")]
        #[schema(schema_with = only_true, nullable = false)]
        secret: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        #[schema(schema_with = only_true, nullable = false)]
        mono: bool,
    },
    Number {
        min: i64,
    },
    Model {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(nullable = false)]
        off: Option<String>,
        // `tool`: the row's answers need a schema-forced tool call (a provider without `tool_choice` is offered,
        // marked "validated after the call").
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(inline, nullable = false)]
        enforce: Option<Enforce>,
    },
    Action {
        label: String,
    },
    Secret,
    Allowlist {
        source: AllowlistSource,
    },
    Access {
        kind: AccessKind,
    },
    /// A default system prompt: the page shows its state and opens an editor over `Setting.prompt`.
    Prompt,
}

impl Control {
    /// A plain text field.
    pub const fn text() -> Control {
        Control::Text {
            secret: false,
            mono: false,
        }
    }

    /// The text control, `mono` when the id names a path, url, id, model or command.
    pub fn text_for(id: &str) -> Control {
        let lower = id.to_ascii_lowercase();
        let mono = [
            "path", "dir", "url", "endpoint", "host", "command", "model", "id",
        ]
        .iter()
        .any(|end| lower.ends_with(end));
        Control::Text {
            secret: false,
            mono,
        }
    }
}

/// Shown only while row `id`'s value is `is`, or is not `isNot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct When {
    pub id: String,
    #[serde(flatten)]
    pub test: WhenTest,
}

/// `{id, is}` or `{id, isNot}`: the flattened `test` would document the two keys without the `id` they come with.
impl PartialSchema for When {
    fn schema() -> RefOr<Schema> {
        let branch = |key: &str| {
            Schema::from(
                ObjectBuilder::new()
                    .schema_type(Type::Object)
                    .property("id", ObjectBuilder::new().schema_type(Type::String))
                    .property(key, ObjectBuilder::new().schema_type(Type::String))
                    .required("id")
                    .required(key),
            )
        };
        RefOr::T(Schema::AnyOf(
            AnyOfBuilder::new()
                .description(Some(
                    "Shown only while row `id`'s value is `is`, or is not `isNot`.",
                ))
                .item(branch("is"))
                .item(branch("isNot"))
                .build(),
        ))
    }
}

impl ToSchema for When {
    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((
            <Self as ToSchema>::name().into_owned(),
            <Self as PartialSchema>::schema(),
        ));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhenTest {
    #[serde(rename = "is")]
    Is(String),
    #[serde(rename = "isNot")]
    IsNot(String),
}

impl When {
    pub fn is(id: &str, value: &str) -> When {
        When {
            id: id.to_owned(),
            test: WhenTest::Is(value.to_owned()),
        }
    }

    pub fn is_not(id: &str, value: &str) -> When {
        When {
            id: id.to_owned(),
            test: WhenTest::IsNot(value.to_owned()),
        }
    }
}

/// `live`: the next read sees it. `restart`: something must start again first; the note says what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Applies {
    Live,
    Restart,
}

/// An environment variable in play, set: the row unset falls back to it (`fallback`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct EnvNote {
    pub mode: EnvMode,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EnvMode {
    Fallback,
}

/// An on/off row: its state and the argv for each direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Toggle {
    pub enabled: bool,
    pub off: Vec<String>,
    pub on: Vec<String>,
}

/// One reader of a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct UsedBy {
    /// False: the reader is switched off (its scout is not running, pushes have no server), so nothing waits on it.
    pub active: bool,
    #[schema(inline)]
    pub applies: Applies,
    pub consumer: String,
    pub note: String,
    #[schema(inline)]
    pub via: UsedVia,
}

/// How a consumer reads a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum UsedVia {
    Header,
    Env,
    Oauth,
    Overlord,
}

impl UsedVia {
    pub const fn name(self) -> &'static str {
        match self {
            UsedVia::Header => "header",
            UsedVia::Env => "env",
            UsedVia::Oauth => "oauth",
            UsedVia::Overlord => "overlord",
        }
    }
}

impl std::fmt::Display for UsedVia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// A secret row (`secret.<scope>.<NAME>`): what is known about the value, never the value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Sealed {
    #[schema(inline)]
    pub scope: Scope,
    /// False: referenced by a consumer, never set.
    pub stored: bool,
    #[schema(required = true)]
    pub hint: Option<String>,
    #[schema(required = true, inline)]
    pub set_ts: Option<crate::usage::status::Num>,
    #[schema(required = true, inline)]
    pub rotated_ts: Option<crate::usage::status::Num>,
    #[schema(required = true)]
    pub rotated_by: Option<String>,
    #[schema(required = true, inline)]
    pub last_read_ts: Option<crate::usage::status::Num>,
    #[schema(inline)]
    pub used_by: Vec<UsedBy>,
    /// Servers given the whole scope (`--all`).
    pub scope_wide: Vec<String>,
    /// False: no `mcp-secret-refs.json`, so MCP consumers are unknown.
    pub refs: bool,
}

/// The `secret.key` row's key: the identity file, what values are sealed to, whether one opens the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    pub path: String,
    pub recipient: String,
    // Whether the key opens the stored secrets.
    #[schema(inline)]
    pub state: KeyStanding,
    /// `secret set --scope SCOPE NAME`; the value goes to its stdin.
    pub add: Vec<String>,
}

/// A default system prompt's row (`prompt.<id>`): what the page's editor needs besides the row's `value` (the text that
/// runs) and `default` (the shipped text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PromptInfo {
    /// Whether an override runs in place of the default.
    pub overridden: bool,
    /// An override written against an older default than this release ships.
    pub default_changed: bool,
    // A template reads placeholders, which an override must keep.
    #[schema(inline)]
    pub kind: PromptKind,
    /// The values a template may read, each with what fills it.
    #[schema(inline)]
    pub placeholders: Vec<PromptPlaceholder>,
    /// The workspace's words a template may also read.
    pub words: Vec<String>,
    /// The placeholders an override must keep.
    pub required: Vec<String>,
    #[schema(required = true)]
    pub set_ts: Option<i64>,
}

/// Whether a default prompt is plain text or a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PromptKind {
    Text,
    Template,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PromptPlaceholder {
    pub name: String,
    pub what: String,
}

/// One row of `config get`. Every row has an editor (`set`, `toggle`, `stdinSet` or `key`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    #[schema(inline)]
    pub applies: Applies,
    /// The message channel a row stands for (`slack`, `gmail-work`, …): a scout's row, whose icon the web app draws
    /// beside it and lets the user change.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub channel: Option<String>,
    #[schema(inline)]
    pub control: Control,
    /// The value it has when nothing is stored, as `value` would show it; none where none exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub default: Option<String>,
    /// What the editor starts from, when not `value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub draft: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(inline, nullable = false)]
    pub env: Option<EnvNote>,
    /// `secret history --scope S NAME --json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub history: Option<Vec<String>>,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(inline, nullable = false)]
    pub key: Option<KeyInfo>,
    pub label: String,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(inline, nullable = false)]
    pub prompt: Option<PromptInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub remove: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(inline, nullable = false)]
    pub sealed: Option<Sealed>,
    #[serde(default, skip_serializing_if = "is_false")]
    #[schema(schema_with = only_true, nullable = false)]
    pub secret: bool,
    #[schema(inline)]
    pub section: Section,
    /// The `overlord` argv (without `overlord`) that sets it, VALUE in place of the new value.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub set: Option<Vec<String>>,
    /// Where it lives: a db column, a file, an env var, a code constant.
    pub source: String,
    /// The argv that sets this secret; the value goes to its stdin.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub stdin_set: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(inline, nullable = false)]
    pub toggle: Option<Toggle>,
    /// The argv that gives the default back; present on every row with a `default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub unset: Option<Vec<String>>,
    /// The current value as text; null on a secret, which is never read, let alone printed.
    #[schema(required = true)]
    pub value: Option<String>,
    /// A callout-level fact, which the web draws as a callout: a change that loses data, cannot be undone, or stops
    /// a feature in a way the field does not make obvious, or a fault to fix now (Vigie not answering). Never what a
    /// bad value obviously breaks. On a prompt row: the shipped default moved under the override, shown as plain text.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(inline, nullable = false)]
    pub when: Option<When>,
    /// The panel writes it through `set_setting`, not through `set`: a main-only verb refuses the
    /// panel's pane. Inserted last, as TS's `{...row, direct: true}`.
    #[serde(default, skip_serializing_if = "is_false")]
    #[schema(schema_with = only_true, nullable = false)]
    pub direct: bool,
}

/// A row as the API answers it: the row, its tab, whether it differs from its default, and whether its `when` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SettingRow {
    #[serde(flatten)]
    pub row: Setting,
    #[schema(inline)]
    pub tab: Tab,
    pub changed: bool,
    pub visible: bool,
}

impl Setting {
    /// A row with its identity and every optional field absent; `value` empty, `note` and `source` empty.
    pub fn new(
        id: &str,
        section: Section,
        label: &str,
        applies: Applies,
        control: Control,
    ) -> Setting {
        Setting {
            applies,
            channel: None,
            control,
            default: None,
            direct: false,
            draft: None,
            env: None,
            history: None,
            id: id.to_owned(),
            key: None,
            label: label.to_owned(),
            note: String::new(),
            prompt: None,
            remove: None,
            sealed: None,
            secret: false,
            section,
            set: None,
            source: String::new(),
            stdin_set: None,
            toggle: None,
            unset: None,
            value: Some(String::new()),
            warning: None,
            when: None,
        }
    }
}

/// The rows `when` keeps, given every row's value; a value in flight (`pending`) counts before the read one.
pub fn visible_rows<'r>(
    rows: &'r [Setting],
    pending: &BTreeMap<String, String>,
) -> Vec<&'r Setting> {
    let value_of = |id: &str| -> &str {
        pending.get(id).map_or_else(
            || {
                rows.iter()
                    .find(|r| r.id == id)
                    .and_then(|r| r.value.as_deref())
                    .unwrap_or("")
            },
            String::as_str,
        )
    };
    rows.iter()
        .filter(|row| match &row.when {
            None => true,
            Some(When { id, test }) => {
                let value = value_of(id);
                match test {
                    WhenTest::Is(is) => value == is,
                    WhenTest::IsNot(not) => value != not,
                }
            }
        })
        .collect()
}

/// Whether the row differs from its default; a secret never does, its value is never read.
pub fn is_changed(row: &Setting) -> bool {
    match (&row.default, &row.value) {
        (Some(default), Some(value)) => value != default,
        _ => false,
    }
}

/// The page's tabs, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    /// Vigie draws its prompt rows on a `prompts` tab of its own; overlordd draws them in Task prompts, on this one.
    #[serde(alias = "prompts")]
    Sessions,
    Tools,
    Automation,
    Merge,
    Security,
    Data,
    Panel,
    /// Vigie 0.2.1 has a `cloud` tab of its own; overlordd draws its rows here.
    #[serde(alias = "cloud")]
    Integrations,
    /// The flags of features still being built: drawn last, so they read as an appendix to the settings.
    Experimental,
}

/// A tab's label, its one-sentence lead and its ordered groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabMeta {
    pub tab: Tab,
    pub label: &'static str,
    pub lead: &'static str,
    pub groups: &'static [Section],
}

/// `TAB_META`, in tab order.
pub const TAB_META: [TabMeta; 9] = [
    TabMeta {
        tab: Tab::Sessions,
        label: "Sessions",
        lead: "What each role's sessions read, start with and run on, the prompts that belong to no session, the other models, and how the workspace runs its sessions.",
        groups: &[
            Section::Roles,
            Section::TaskPrompts,
            Section::Voice,
            Section::Models,
            Section::Sessions,
            Section::Capacity,
        ],
    },
    TabMeta {
        tab: Tab::Tools,
        label: "MCP, skills & plugins",
        lead: "The MCP servers, skills and plugins installed for the workspace's sessions and panel, and the marketplaces they come from. Which of them each role starts with is set under Roles.",
        groups: &[
            Section::McpServers,
            Section::McpLogins,
            Section::Skills,
            Section::Plugins,
            Section::Marketplaces,
        ],
    },
    TabMeta {
        tab: Tab::Automation,
        label: "Automation",
        lead: "What runs by itself: the schedules and self-upgrades.",
        groups: &[Section::Schedules, Section::Upgrade, Section::Janitor],
    },
    TabMeta {
        tab: Tab::Merge,
        label: "Merge",
        lead: "How pull requests merge.",
        groups: &[Section::Merge],
    },
    TabMeta {
        tab: Tab::Security,
        label: "Security",
        lead: "Who may sign in here, and the sealed secrets the workspace's sessions read.",
        groups: &[Section::Secrets],
    },
    TabMeta {
        tab: Tab::Data,
        label: "Data",
        lead: "Where backups go and where telemetry is sent.",
        groups: &[Section::Backup, Section::Telemetry],
    },
    TabMeta {
        tab: Tab::Panel,
        label: "Panel",
        lead: "What the panel shows, and the words the whole workspace speaks.",
        groups: &[Section::Panel, Section::Vocabulary],
    },
    TabMeta {
        tab: Tab::Integrations,
        label: "Integrations",
        lead: "The services overlord works with.",
        groups: &[Section::Vigie, Section::Scouts],
    },
    TabMeta {
        tab: Tab::Experimental,
        label: "Experimental",
        lead: "Features still being built. Each is off until it is ready; turn one on to try it.",
        groups: &[Section::Experimental],
    },
];

/// The tab a section's rows are drawn on.
pub fn tab_of(section: Section) -> Option<Tab> {
    TAB_META
        .iter()
        .find(|meta| meta.groups.contains(&section))
        .map(|meta| meta.tab)
}
