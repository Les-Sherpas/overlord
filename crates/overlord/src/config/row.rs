//! One row of `overlord config get`, as the CLI prints it and the panel reads it, and the settings page's sections (its
//! groups). A row serialises to TS's JSON keys (camelCase, absent fields left out).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{AnyOfBuilder, ObjectBuilder, Schema, Type};
use utoipa::{PartialSchema, ToSchema};

use crate::secrets::Scope;
use crate::secrets::inventory::KeyStanding;

/// The page's groups, in the order it draws them (the settings inventory's Proposal A, art-bdeauktf); the CLI and the
/// API group rows the same way. Where each row sits inside its group is [`super::layout::LAYOUT`]. The page draws more
/// than rows in some: Roles each role's prompt stack and model (`/api/roles`, `/api/parts`), Integrations the agent
/// dir's MCP servers and skills (`/api/mcp-servers`, `/api/skills`, with the logins of `/api/mcp-auth/*`), omp's plugins
/// (`/api/plugins`) and marketplaces (`/api/plugins/marketplaces`). The 14th group, Personal, is the browser's own and
/// never reaches the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, ToSchema)]
pub enum Section {
    Models,
    Roles,
    Sessions,
    Supervision,
    Merge,
    Security,
    Nodes,
    Memory,
    Automation,
    Integrations,
    Panel,
    Vocabulary,
    Host,
}

impl Section {
    /// Every group, in page order.
    pub const ALL: [Section; 13] = [
        Section::Models,
        Section::Roles,
        Section::Sessions,
        Section::Supervision,
        Section::Merge,
        Section::Security,
        Section::Nodes,
        Section::Memory,
        Section::Automation,
        Section::Integrations,
        Section::Panel,
        Section::Vocabulary,
        Section::Host,
    ];

    /// Its JSON name and the page's entry for it.
    pub const fn name(self) -> &'static str {
        match self {
            Section::Models => "Models",
            Section::Roles => "Roles",
            Section::Sessions => "Sessions",
            Section::Supervision => "Supervision",
            Section::Merge => "Merge",
            Section::Security => "Security",
            Section::Nodes => "Nodes",
            Section::Memory => "Memory",
            Section::Automation => "Automation",
            Section::Integrations => "Integrations",
            Section::Panel => "Panel",
            Section::Vocabulary => "Vocabulary",
            Section::Host => "Host",
        }
    }

    /// The heading its pane draws.
    pub const fn title(self) -> &'static str {
        match self {
            Section::Models => "Models and providers",
            Section::Roles => "Roles: what each session starts with",
            Section::Sessions => "Session pool and lifecycle",
            Section::Supervision => "Supervision: stalls and nudges",
            Section::Merge => "Merging and GitHub",
            Section::Security => "Security, sign-in and secrets",
            Section::Nodes => "Nodes and hosts",
            Section::Memory => "Memory",
            Section::Automation => "Automation, upgrades, backup and telemetry",
            Section::Integrations => "Integrations and plugins",
            Section::Panel => "Panel and workspace display",
            Section::Vocabulary => "Vocabulary",
            Section::Host => "Host runtime and deployment",
        }
    }

    /// Its one-line purpose, under the heading.
    pub const fn lead(self) -> &'static str {
        match self {
            Section::Models => {
                "Which model answers each kind of call, where Mimic lives, and what happens when a provider refuses."
            }
            Section::Roles => {
                "What a session of each role may use (MCP servers, skills, browser), the model it starts on, and what it is told."
            }
            Section::Sessions => {
                "How many sessions run, how long they idle, and how watchers are scheduled."
            }
            Section::Supervision => {
                "When Overlord decides a ticket or session is stuck, and when it nudges or tells the main session."
            }
            Section::Merge => {
                "Who may merge and push, under what condition, as which GitHub account, and what CI counts."
            }
            Section::Security => {
                "Who may sign in, how secrets are sealed and changed, and what a node may run unasked."
            }
            Section::Nodes => {
                "Other machines that run sessions: where work goes, what they replicate, how they approve."
            }
            Section::Memory => "The workspace memory: backend, embeddings, what is indexed.",
            Section::Automation => {
                "What runs by itself, how Overlord upgrades, where backups and telemetry go."
            }
            Section::Integrations => {
                "Vigie, plugins and marketplaces, MCP logins, the server browser, ecluse."
            }
            Section::Panel => "What the panel shows, how long notes live, the dashboard.",
            Section::Vocabulary => "The words the whole workspace speaks.",
            Section::Host => {
                "Paths, ports, daemon limits and container variables an operator sets once."
            }
        }
    }
}

/// The section names of the page before Proposal A, and Vigie's own (`Scout`, `Prompts`; its `OpenAPI` document
/// `crates/overlord/tests/fixtures/vigie-openapi.json` lists them), each read as the group it went to. Vigie still
/// answers them, and [`crate::vigie::merge::place`] redraws its rows anyway; an old name is never written.
pub const LEGACY_SECTIONS: [(&str, Section); 19] = [
    ("Task prompts", Section::Roles),
    ("Prompts", Section::Roles),
    ("Voice", Section::Roles),
    ("MCP servers", Section::Integrations),
    ("Skills", Section::Integrations),
    ("Plugins", Section::Integrations),
    ("Marketplaces", Section::Integrations),
    ("MCP logins", Section::Integrations),
    ("Vigie", Section::Integrations),
    ("Scouts", Section::Integrations),
    ("Scout", Section::Integrations),
    ("Schedules", Section::Automation),
    ("Backup", Section::Automation),
    ("Telemetry", Section::Automation),
    ("Upgrade", Section::Automation),
    ("Janitor", Section::Automation),
    ("Capacity", Section::Supervision),
    ("Secrets", Section::Security),
    ("Experimental", Section::Panel),
];

/// Every section's name, as an unknown one's error lists them; the legacy names are left out.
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
        Section::ALL
            .into_iter()
            .find(|section| section.name() == name)
            .or_else(|| {
                LEGACY_SECTIONS
                    .iter()
                    .find(|(legacy, _)| *legacy == name)
                    .map(|(_, section)| *section)
            })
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
    /// The Tasks page's Graph view: its Table | Graph switch; off draws the Table whatever the URL or stored view says.
    Graph,
    /// The Agentation annotation toolbar: on mounts Agentation in the panel and lets lenses and artifacts be
    /// annotated, every annotation reaching the main session through the `/agentation/{project}/…` proxy
    /// ([`crate::agentation`]); off hides the toolbar and the proxy answers 404.
    Agentation,
}

impl PanelFlag {
    pub const ALL: [PanelFlag; 6] = [
        PanelFlag::Roles,
        PanelFlag::Pins,
        PanelFlag::Todos,
        PanelFlag::Progress,
        PanelFlag::Graph,
        PanelFlag::Agentation,
    ];

    /// The section-visibility preferences: `Section::Panel` rows, on by default.
    pub const SECTIONS: [PanelFlag; 3] = [PanelFlag::Roles, PanelFlag::Pins, PanelFlag::Todos];

    /// The experimental flags, the progress flag first: `Section::Experimental` rows, off by default.
    pub const EXPERIMENTAL: [PanelFlag; 3] =
        [PanelFlag::Progress, PanelFlag::Graph, PanelFlag::Agentation];

    pub const fn name(self) -> &'static str {
        match self {
            PanelFlag::Roles => "roles",
            PanelFlag::Pins => "pins",
            PanelFlag::Todos => "todos",
            PanelFlag::Progress => "progress",
            PanelFlag::Graph => "graph",
            PanelFlag::Agentation => "agentation",
        }
    }

    /// Its settings id: `panel.section.<flag>`.
    pub const fn id(self) -> &'static str {
        match self {
            PanelFlag::Roles => "panel.section.roles",
            PanelFlag::Pins => "panel.section.pins",
            PanelFlag::Todos => "panel.section.todos",
            PanelFlag::Progress => "panel.section.progress",
            PanelFlag::Graph => "panel.section.graph",
            PanelFlag::Agentation => "panel.section.agentation",
        }
    }

    /// What the workspace stores nothing for: the preferences on, an experimental flag off until it is ready.
    pub const fn fallback(self) -> &'static str {
        match self {
            PanelFlag::Roles | PanelFlag::Pins | PanelFlag::Todos => "on",
            PanelFlag::Progress | PanelFlag::Graph | PanelFlag::Agentation => "off",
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

/// One row of `config get`. Every row has an editor (`set`, `toggle`, `stdinSet` or `key`) but a read-only one, set
/// outside the page: its `source` says where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    /// A timer or limit the page folds under its section's Advanced ([`super::layout::Slot::advanced`]).
    #[serde(default, skip_serializing_if = "is_false")]
    #[schema(schema_with = only_true, nullable = false)]
    pub advanced: bool,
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
    /// The small heading the row sits under inside its section (`Voice`, `Task prompts`); none: the section's own list.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub part: Option<String>,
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

/// A row as the API answers it: the row, whether it differs from its default, and whether its `when` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SettingRow {
    #[serde(flatten)]
    pub row: Setting,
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
            advanced: false,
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
            part: None,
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
