//! The bridge between the web app (the host) and a plugin screen's sandboxed frame: the frames they post to each other
//! over `postMessage`, as types. The JSON Schema generated from them is `contract/plugin/v1/bridge.schema.json` (held to
//! the committed copy by a test) and they are registered in the `OpenAPI` document, so the web's types and zod schemas for
//! them are generated, never hand-written. A frame carries `v: 1` and a `kind`; a frame to the host also carries the
//! `plugin_load_token` of the frame's own URL, which with the sender's window tells the host whose message it is.
//!
//! Contract 1.0: the handshake, the theme, the actions that change the tab or open a link, and the `call` of a permissioned
//! operation of `/api/plugin/v1`. Contract 1.1: the live topics (`subscribe`, `changed`), storage and settings. Contract
//! 1.2: `sessions.transcript`, and the `follow` frame whose answer is the followed session's live `session-event` frames.
//! Contract 1.3: `github.graphql`, and the `reason` a failure may carry beside its code (`missing_scope`).
//! Contract 1.4: `files.read` (a file the plugin's `files.read` permission declares), `artifacts.list`'s
//! `waiting_on_user` and `waiting_since_ts`, the `openArtifact` action, and `links` origins on the host's own loopback
//! (`http://localhost:<port>`, `http://127.0.0.1:<port>`).
//! Contract 1.6: the `cite` action (a row of the screen cited in the main session's composer, under `chat.cite`).
//! Contract 1.7: `ecluse.queues`, the merge queue écluse's queues, under `ecluse.read`.
//! Contract 1.8: the theme's `text_scale`, and the design kit in `_overlord/plugin.css` (the tokens beyond colour, the
//! `ov-*` components the dashboard's own cards draw with).
//! Contract 1.10: `net.fetch`, one HTTPS request through overlordd's egress proxy (no permission).
//! Contract 1.11: the `openSettings` action (Settings → Plugins at the plugin's own settings); `github.graphql` says
//! whose token read ([`PluginGithubToken`]), and a failure's `github` says why a GitHub read failed
//! ([`PluginGithubFailure`]).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::manifest::ContractVersion;
use super::permission::Permission;
use super::transcript::PluginSessionEvent;

/// What a screen asks the host to do, with nothing returned but an acknowledgement.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "a", rename_all = "camelCase", deny_unknown_fields)]
pub enum PluginBridgeAction {
    /// The tab's badge: a count with the words a screen reader says after it, or none.
    SetBadge {
        #[schemars(range(min = 0))]
        #[schema(minimum = 0)]
        count: Option<u32>,
        /// What the count counts, e.g. "pages wait on you".
        label: String,
    },
    /// The tab's sub-title, or none.
    SetSubtitle { text: Option<String> },
    /// Opens `url` in a new browser tab, when its origin is one the plugin's `links` permission names.
    OpenUrl { url: String },
    /// Opens the workspace's artifact `id` in the dock's Artifacts tab (needs `artifacts.read`; contract 1.4).
    OpenArtifact { id: String },
    /// Opens Settings → Plugins at the plugin's own settings, e.g. to fix its board or give it a token (contract 1.11).
    OpenSettings,
    /// Puts a citation of one of the screen's rows in the main session's composer, as the dashboard's own Cite does,
    /// never sending it: its handle is `%<plugin>/<screen>#<ref>` (needs `chat.cite`; contract 1.6).
    Cite {
        /// The row's handle within the screen: letters, digits, `.`, `_`, `:` and `-`.
        #[serde(rename = "ref")]
        #[schemars(regex(pattern = r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$"))]
        #[schema(pattern = r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$")]
        reference: String,
        /// One line naming the row, as the user sees it.
        #[schemars(length(min = 1, max = 300))]
        #[schema(min_length = 1, max_length = 300)]
        title: String,
        /// The row's facts as the user sees them, one per line, quoted under the title.
        #[schemars(length(max = 20))]
        #[schema(max_items = 20)]
        facts: Vec<String>,
    },
}

/// An operation of `/api/plugin/v1` a frame may call, named as the contract names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
pub enum PluginOperation {
    #[serde(rename = "workspace.get")]
    WorkspaceGet,
    #[serde(rename = "sessions.list")]
    SessionsList,
    #[serde(rename = "tickets.list")]
    TicketsList,
    #[serde(rename = "tickets.get")]
    TicketsGet,
    #[serde(rename = "pins.list")]
    PinsList,
    #[serde(rename = "pins.done")]
    PinsDone,
    #[serde(rename = "pins.undone")]
    PinsUndone,
    #[serde(rename = "asks.list")]
    AsksList,
    #[serde(rename = "todos.list")]
    TodosList,
    #[serde(rename = "artifacts.list")]
    ArtifactsList,
    #[serde(rename = "storage.get")]
    StorageGet,
    #[serde(rename = "storage.set")]
    StorageSet,
    #[serde(rename = "storage.delete")]
    StorageDelete,
    #[serde(rename = "storage.list")]
    StorageList,
    #[serde(rename = "settings.get")]
    SettingsGet,
    #[serde(rename = "sessions.transcript")]
    SessionsTranscript,
    #[serde(rename = "github.graphql")]
    GithubGraphql,
    #[serde(rename = "files.read")]
    FilesRead,
    #[serde(rename = "ecluse.queues")]
    EcluseQueues,
    /// One HTTPS request to any public host through overlordd's egress proxy; a secret named by reference is injected
    /// server-side, so its value never reaches the frame (no permission; contract 1.10).
    #[serde(rename = "net.fetch")]
    NetFetch,
}

/// A live signal a screen may subscribe to (README section 6): the reads it makes are stale. A topic carries no data, so
/// the screen reads again through `call`. The topics of one plugin's own storage, settings and files carry no id: the
/// host only ever relays the screen's own.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    Serialize,
    JsonSchema,
    ToSchema,
)]
pub enum PluginTopic {
    /// Tickets, pins and asks moved (needs `tickets.read`, `pins.read` or `asks.read`).
    #[serde(rename = "snapshot")]
    Snapshot,
    /// A session appeared, left, or changed (needs `sessions.read`).
    #[serde(rename = "sessions")]
    Sessions,
    /// A session started or stopped working (needs `sessions.read`).
    #[serde(rename = "session-status")]
    SessionStatus,
    /// The inbox's messages moved (needs `todos.read`).
    #[serde(rename = "todos")]
    Todos,
    /// The workspace's artifacts, or their state, moved (needs `artifacts.read`).
    #[serde(rename = "artifacts")]
    Artifacts,
    /// This plugin's storage or settings moved in this workspace (no permission).
    #[serde(rename = "plugin")]
    Plugin,
    /// A file this plugin may read moved (needs `files.read`).
    #[serde(rename = "plugin-files")]
    PluginFiles,
}

/// The fields of a `KeyboardEvent` the app's shortcuts read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the shape of a KeyboardEvent's modifiers"
)]
pub struct PluginKey {
    pub alt_key: bool,
    pub code: String,
    pub ctrl_key: bool,
    pub key: String,
    pub meta_key: bool,
    pub shift_key: bool,
}

/// A frame the screen posts to the host.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum PluginBridgeToHost {
    /// The kit runs in the frame: posted once, after the frame's document loaded.
    Ready {
        /// The bridge version: 1.
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        token: String,
    },
    /// A key the frame swallows that the app's own shortcuts need (Escape, the dock's fold): the host plays it again.
    Key {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        token: String,
        key: PluginKey,
    },
    Action {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        token: String,
        /// Echoed in the `result` frame that answers it.
        id: u32,
        action: PluginBridgeAction,
    },
    /// Asks for these topics to be relayed as `changed` frames. The host answers with a `result` of the same `id`: ok when
    /// every topic is one the plugin's grants open, else `permission_denied` and nothing is subscribed. A later `subscribe`
    /// replaces the earlier set.
    Subscribe {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        token: String,
        /// Echoed in the `result` frame that answers it.
        id: u32,
        topics: Vec<PluginTopic>,
    },
    /// An operation of `/api/plugin/v1`. The host refuses it with `permission_denied`, before any request, when the
    /// plugin was not granted the operation's permission; otherwise it answers with the operation's value in `result`.
    Call {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        token: String,
        /// Echoed in the `result` frame that answers it.
        id: u32,
        op: PluginOperation,
        /// The operation's parameters: an object, checked by the host against the operation's schema.
        params: Value,
    },
    /// Follows a session's conversation live from `after`, the `next` of the `sessions.transcript` read it continues.
    /// The host refuses it with `permission_denied` when the plugin was not granted `transcript.read` for that session;
    /// otherwise it answers `result` once the stream is opened, then posts each event as a `session-event` frame until
    /// the screen goes, a `reset` event, or another `follow` of the same session replaces it.
    Follow {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        token: String,
        /// Echoed in the `result` frame that answers it.
        id: u32,
        session: String,
        after: String,
    },
}

/// What the screen is drawn as, which its page may answer with a compact layout (contract 1.5).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum PluginSurface {
    /// A tab of the dock: the full height and width of the panel.
    #[default]
    Tab,
    /// A card of the dashboard, at the height its manifest's `card.size` names.
    Card,
}

/// What the host says of itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginHostInfo {
    pub overlord_version: String,
    /// The contract this host serves.
    pub contract: ContractVersion,
}

/// The workspace a screen is shown in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginWorkspace {
    pub name: String,
}

/// What a screen is told of itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginContext {
    /// The plugin's id, as omp names it.
    pub id: String,
    /// The screen's id in the plugin's manifest.
    pub screen: String,
    pub version: String,
    pub workspace: PluginWorkspace,
}

/// The colour scheme the app draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginScheme {
    Light,
    Dark,
}

/// The two font stacks a frame draws with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginFonts {
    pub sans: String,
    pub mono: String,
}

/// The app's theme as a frame draws it: the scheme, every colour token's resolved value for it (the kit sets each as
/// `--<token>` on the frame's root), the fonts, and the interface text size (contract 1.8).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginThemeTokens {
    pub scheme: PluginScheme,
    pub colours: BTreeMap<String, String>,
    pub fonts: PluginFonts,
    /// Settings → Reading's interface text size, a multiplier (1 is the default): the kit sets it as
    /// `--ui-text-scale`, which every `--text-<step>` reads through `--type-scale`, as the app's own text does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<f64>)]
    pub text_scale: Option<serde_json::Number>,
}

/// Why a host refused or failed a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginBridgeErrorCode {
    PermissionDenied,
    InvalidParams,
    NotFound,
    Unavailable,
    Upstream,
    RateLimited,
    Unsupported,
}

/// What a failure's code alone does not say, when the host knows it (contract 1.3). Closed at its one kind: a new
/// variant would break every client of contract 1, so contract 1.11's GitHub details go in [`PluginGithubFailure`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginBridgeErrorReason {
    /// GitHub refused a field because the account's token lacks a scope (`INSUFFICIENT_SCOPES`). GitHub names the
    /// missing scope only in its prose, so the screen names the scope its own query needs.
    MissingScope {
        /// The scopes the token holds, as GitHub's `X-OAuth-Scopes` lists them; empty when it sent none.
        granted: Vec<String>,
    },
}

/// Why a GitHub read failed, beside the code (contract 1.11): what a screen needs to say what failed, why and what to do.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginGithubFailure {
    /// The token lacks a scope the query needs (`INSUFFICIENT_SCOPES`).
    MissingScope {
        /// The scopes the token holds, as GitHub's `X-OAuth-Scopes` lists them; empty when it sent none.
        granted: Vec<String>,
        /// The scopes GitHub's errors name as needed, each once; empty when its prose names none.
        needed: Vec<String>,
        /// Whose token it was.
        token: PluginGithubToken,
    },
    /// GitHub refused the token itself (HTTP 401): revoked, expired or mistyped.
    BadCredentials {
        /// Whose token it was.
        token: PluginGithubToken,
    },
    /// Overlord holds no GitHub token for the owner: no App installation, no signed-in `gh` account, and the plugin
    /// has none of its own.
    NoToken,
    /// GitHub's quota for the token is spent, or kept for overlord and the sessions, until `reset_ts`.
    RateLimit {
        /// When it resets, whole epoch seconds; none when GitHub did not say.
        reset_ts: Option<i64>,
    },
    /// Overlord's GitHub App is installed on the owner without permissions a plugin's read needs: an owner of the
    /// organisation grants them in the App's settings, or the user gives the plugin its own token.
    AppPermissions {
        /// The App's slug, as its settings URL names it.
        app: String,
        /// The organisation or user the App is installed on.
        owner: String,
        /// Each permission the installation lacks, as `name: level` (`issues: read`, `organization_projects: read`).
        missing: Vec<String>,
    },
}

/// Whose GitHub token a plugin's `github.graphql` call sent (contract 1.11).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginGithubToken {
    /// Overlord's own GitHub App, installed on the owner: `name` is its slug.
    App { name: String },
    /// A `gh` account signed in on Overlord's machine; `name` none for the active account, which nothing names.
    Account {
        #[serde(default)]
        name: Option<String>,
    },
    /// The plugin's own token, from Settings → Plugins.
    Plugin,
}

/// A failed request: a code to branch on and words for the person.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginBridgeError {
    pub code: PluginBridgeErrorCode,
    pub message: String,
    /// Why, beyond the code, when the host knows it (contract 1.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<PluginBridgeErrorReason>,
    /// Why a GitHub read failed, when it is one (contract 1.11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<PluginGithubFailure>,
}

/// A frame the host posts to the screen.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PluginBridgeToFrame {
    /// The answer to `ready`: who and where the screen is, and the theme.
    Init {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        host: PluginHostInfo,
        plugin: PluginContext,
        theme: PluginThemeTokens,
        /// What this frame is drawn as: a dock tab, or a dashboard card (contract 1.5). Absent from a host before 1.5: a tab.
        #[serde(default)]
        surface: PluginSurface,
        /// The kinds of permission the user allowed the plugin, e.g. `sessions.read`.
        grants: Vec<String>,
        /// The same permissions with their exact scopes (owners, paths, origins).
        #[serde(default)]
        permissions: Vec<Permission>,
    },
    /// The app's theme changed.
    Theme {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        theme: PluginThemeTokens,
    },
    /// Topics the screen subscribed to moved: read again what depends on them.
    Changed {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        topics: Vec<PluginTopic>,
    },
    /// The answer to the `action`, `call` or `subscribe` frame of the same `id`: `value` when `ok`, `error` otherwise.
    Result {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        id: u32,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<PluginBridgeError>,
    },
    /// What happened in a session the screen follows.
    SessionEvent {
        #[schemars(range(min = 1, max = 1))]
        #[schema(minimum = 1, maximum = 1)]
        v: u8,
        session: String,
        event: PluginSessionEvent,
    },
}

/// Both directions, for the one schema document the contract commits.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[schemars(title = "Overlord plugin bridge, contract 1")]
pub struct PluginBridge {
    pub to_host: PluginBridgeToHost,
    pub to_frame: PluginBridgeToFrame,
}

/// The bridge's JSON Schema, as the contract commits it.
pub fn schema() -> Value {
    serde_json::to_value(schemars::schema_for!(PluginBridge)).unwrap_or(Value::Null)
}
