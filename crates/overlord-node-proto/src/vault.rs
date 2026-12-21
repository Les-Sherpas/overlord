//! Vault windows held by a vault node (design art-kteplztg): the central asks a node that advertises
//! `vault:<provider>` and [`CAPABILITY_UNLOCK`] in its `load` to open a provider's window (`unlock`: Touch ID on that
//! machine, or an SSH login there), to close it (`lock`), to find items through it (`find`, refs only) and to read
//! refs into values (`read`). The node answers each `vault` with one `vault_result` naming its `request`, and tells
//! the central unprompted when a window opens from an SSH login or closes by itself.
//!
//! A `create` makes one item through the open window, after its own approval on the node (design decisions in
//! `vault-write-tool`): the node checks the title is new, the user approves on the Mac with Touch ID, and the node pipes
//! the item to the CLI's stdin.
//!
//! What never travels: the master password and the vault session token stay on the node. A credential value travels
//! in two frames only, held in memory on both sides: [`VaultAnswer::Resolved`] from node to central, and a captured
//! value in [`VaultCall::Create`]'s fields from central to node.
//!
//! Obsolete shapes: per-session grants (the `grant`, `search`, `resolve` and `revoke` calls, the `granted`, `revoked`
//! and `closed` answers, `load.grants` and their refusal codes) are gone since the vault cutover. Their shapes stay in
//! overlord-node/1 only so that this major still accepts every frame it accepted before (a removal is a new major):
//! the central never sends them, and a node refuses each with `unavailable`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How long the node waits for a two-step code before it refuses `timed_out`.
pub const PROMPT_WITHIN_S: u32 = 120;
/// The shortest obsolete grant, in seconds: the bound overlord-node/1's schema keeps.
pub const GRANT_MIN_S: u32 = 5 * 60;
/// The longest obsolete grant, in seconds.
pub const GRANT_MAX_S: u32 = 6 * 3600;
/// The most items an obsolete grant named.
pub const GRANT_ITEMS_MAX: usize = 16;
/// The most refs one `read` names.
pub const RESOLVE_REFS_MAX: usize = 32;
/// The most items a `found` answer lists.
pub const SEARCH_ITEMS_MAX: usize = 10;

/// The shortest unlock window, in seconds: thirty minutes.
pub const WINDOW_MIN_S: u32 = 30 * 60;
/// The longest unlock window, in seconds: six hours.
pub const WINDOW_MAX_S: u32 = 6 * 3600;
/// How long the node waits for Touch ID, then for the password sheet, before it refuses `timed_out`.
pub const UNLOCK_WITHIN_S: u32 = 180;
/// The capability a node advertises when it answers the window calls ([`VaultCall::Unlock`], [`VaultCall::Lock`],
/// [`VaultCall::Find`], [`VaultCall::Read`]). The central refuses those calls to a node without it, `node_too_old`.
pub const CAPABILITY_UNLOCK: &str = "vault-unlock";
/// The capability a node advertises when it answers [`VaultCall::Create`]: a biometric vault node whose Mac's helper
/// draws the write approval. The central refuses a create to a node without it, `node_too_old`.
pub const CAPABILITY_CREATE: &str = "vault-create";
/// The most fields one created item holds.
pub const CREATE_FIELDS_MAX: usize = 8;
/// The most tags a create names besides the ones the node always adds.
pub const CREATE_TAGS_MAX: usize = 8;
/// How long the node waits for the user's write approval (the dialog, then Touch ID) before it refuses `timed_out`.
pub const APPROVE_WITHIN_S: u32 = 180;
/// The tag every item a vault node creates carries.
pub const CREATED_TAG: &str = "created-by-overlord";

/// How a vault node opens a window: by itself on the central's `unlock` (Touch ID or the Mac's password sheet), or
/// only from an SSH login on its own machine (the central's fallback, which never receives `unlock`). Advertised as
/// `authenticate:<how>` beside `vault:<provider>`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Authenticate {
    Biometric,
    Ssh,
}

impl Authenticate {
    pub const ALL: [Authenticate; 2] = [Authenticate::Biometric, Authenticate::Ssh];

    pub const fn as_str(self) -> &'static str {
        match self {
            Authenticate::Biometric => "biometric",
            Authenticate::Ssh => "ssh",
        }
    }

    /// `authenticate:biometric`, `authenticate:ssh`.
    pub fn capability(self) -> String {
        format!("authenticate:{}", self.as_str())
    }

    /// The way `capabilities` advertise, if any: the first in [`Authenticate::ALL`]'s order.
    pub fn of_capabilities(capabilities: &[String]) -> Option<Authenticate> {
        Authenticate::ALL
            .into_iter()
            .find(|how| capabilities.iter().any(|c| *c == how.capability()))
    }
}

/// How a window was opened: Touch ID, the password typed in the Mac's sheet, or the password typed in an SSH login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Biometric,
    Password,
    Ssh,
}

impl Via {
    pub const fn as_str(self) -> &'static str {
        match self {
            Via::Biometric => "biometric",
            Via::Password => "password",
            Via::Ssh => "ssh",
        }
    }
}

/// An open unlock window, as the node reports it in `load`, `unlocked` and `window_closed`: one per provider per
/// vault node, workspace-wide (any allowed session reads through it), no secret in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WindowInfo {
    pub provider: Provider,
    pub via: Via,
    /// The session whose `unlock_vault` opened it; none when it opened from an SSH login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_by: Option<String>,
    /// Why, as the central said it; none when it opened from an SSH login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When it opened (epoch seconds).
    pub opened_ts: f64,
    /// When it closes (epoch seconds).
    pub until_ts: f64,
}

/// A password manager a vault node opens windows of.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[serde(rename = "1password")]
    OnePassword,
    Bitwarden,
}

impl Provider {
    pub const ALL: [Provider; 2] = [Provider::OnePassword, Provider::Bitwarden];

    pub const fn as_str(self) -> &'static str {
        match self {
            Provider::OnePassword => "1password",
            Provider::Bitwarden => "bitwarden",
        }
    }

    /// The capability a node advertises when it can open this provider: `vault:1password`, `vault:bitwarden`.
    pub fn capability(self) -> String {
        format!("vault:{}", self.as_str())
    }

    /// `1password` or `bitwarden`.
    pub fn parse(text: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.as_str() == text)
    }

    /// The provider a ref names by its scheme: `op://…` 1Password, `bw://…` Bitwarden.
    pub fn of_ref(reference: &str) -> Option<Provider> {
        if reference.starts_with("op://") {
            Some(Provider::OnePassword)
        } else if reference.starts_with("bw://") {
            Some(Provider::Bitwarden)
        } else {
            None
        }
    }
}

/// `vault`: the central asks the node something of its vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VaultBody {
    /// The central's id for this call; the `vault_result` names it.
    pub request: String,
    pub call: VaultCall,
}

/// An obsolete grant, as a node before the vault cutover reported it: no secret in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GrantInfo {
    pub grant: String,
    pub provider: Provider,
    pub session: String,
    #[serde(default)]
    pub items: Vec<String>,
    pub reason: String,
    pub opened_ts: f64,
    pub until_ts: f64,
}

/// What a `vault` asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VaultCall {
    /// Obsolete (module doc): never sent; a node refuses it `unavailable`.
    Grant {
        provider: Provider,
        #[schemars(range(min = GRANT_MIN_S, max = GRANT_MAX_S))]
        duration_s: u32,
        #[schemars(length(min = 1, max = 200))]
        reason: String,
        session: String,
        #[serde(default)]
        #[schemars(length(min = 1, max = GRANT_ITEMS_MAX))]
        items: Vec<String>,
    },
    /// Obsolete (module doc): never sent; a node refuses it `unavailable`.
    Search {
        grant: String,
        query: String,
        #[serde(default)]
        session: Option<String>,
    },
    /// Obsolete (module doc): never sent; a node refuses it `unavailable`.
    Resolve {
        grant: String,
        #[schemars(length(min = 1, max = RESOLVE_REFS_MAX))]
        refs: Vec<String>,
        #[serde(default)]
        session: Option<String>,
    },
    /// Obsolete (module doc): never sent; a node refuses it `unavailable`.
    Revoke {
        grant: String,
        #[serde(default)]
        session: Option<String>,
    },
    /// Open `provider`'s window: Touch ID on the node, the password sheet when Touch ID cannot run, then the node signs
    /// in. A window open already is answered as it is (`reused`, no prompt, its own `until_ts`); an unlock under way
    /// is joined (one prompt per provider). Sent only to a node advertising [`CAPABILITY_UNLOCK`] and
    /// `authenticate:biometric`.
    Unlock {
        provider: Provider,
        #[schemars(range(min = WINDOW_MIN_S, max = WINDOW_MAX_S))]
        duration_s: u32,
        /// Why, shown to the user quoted as the central's words: 1 to 200 characters.
        #[schemars(length(min = 1, max = 200))]
        reason: String,
        /// The session that asks, as the central authenticated it: shown to the user.
        session: String,
    },
    /// Close `provider`'s window now: the node signs out. Answered `locked` whether or not one was open.
    Lock {
        provider: Provider,
        /// Who locks: a session, or `user` from the panel. Kept in the node's log only.
        session: String,
    },
    /// Create one item in `vault` through `provider`'s open window, after its own approval on the node: the dialog
    /// shows the provider, vault, title, category, field labels (never a value), session and ticket, then Touch ID.
    /// Refused `exists` when the vault holds an item of that title (never an overwrite, never a duplicate), `denied`
    /// when the user denies it, `blacklisted` when the blacklist names the vault. A field without a value is pasted by
    /// the user on the node, after the approval. Every created item is tagged [`CREATED_TAG`] and each of `tickets`.
    /// Sent only to a node advertising [`CAPABILITY_CREATE`].
    Create {
        provider: Provider,
        /// The vault (1Password) the item goes in, by name or id.
        vault: String,
        #[schemars(length(min = 1, max = 200))]
        title: String,
        category: ItemCategory,
        #[schemars(length(min = 1, max = CREATE_FIELDS_MAX))]
        fields: Vec<NewField>,
        /// Tags besides [`CREATED_TAG`] and the ticket, which the node adds itself.
        #[serde(default)]
        #[schemars(length(max = CREATE_TAGS_MAX))]
        tags: Vec<String>,
        /// The session that asks, as the central authenticated it: shown to the user.
        session: String,
        /// The open tickets the session holds: shown to the user, each tagged.
        #[serde(default)]
        tickets: Vec<String>,
    },
    /// Find items of `provider`'s open window whose title matches `query`, blacklisted ones left out: refs only.
    Find {
        provider: Provider,
        query: String,
        session: String,
    },
    /// The values `refs` name, through the open window of their provider (each ref of the same one). A ref whose
    /// item resolves to a blacklisted id, or whose ids cannot be resolved, refuses the whole call `blacklisted`.
    Read {
        #[schemars(length(min = 1, max = RESOLVE_REFS_MAX))]
        refs: Vec<String>,
        session: String,
    },
}

/// The kind of item a create makes: 1Password's categories that hold labelled fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemCategory {
    ApiCredential,
    Password,
    Login,
    SecureNote,
    Server,
    Database,
}

impl ItemCategory {
    pub const ALL: [ItemCategory; 6] = [
        ItemCategory::ApiCredential,
        ItemCategory::Password,
        ItemCategory::Login,
        ItemCategory::SecureNote,
        ItemCategory::Server,
        ItemCategory::Database,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ItemCategory::ApiCredential => "api_credential",
            ItemCategory::Password => "password",
            ItemCategory::Login => "login",
            ItemCategory::SecureNote => "secure_note",
            ItemCategory::Server => "server",
            ItemCategory::Database => "database",
        }
    }

    /// `api_credential`, `password`…
    pub fn parse(text: &str) -> Option<ItemCategory> {
        ItemCategory::ALL.into_iter().find(|c| c.as_str() == text)
    }
}

/// The type of a created field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    /// Hidden in the vault's apps: a secret.
    Concealed,
    /// Plain text.
    Text,
    Url,
    Email,
}

impl FieldKind {
    pub const ALL: [FieldKind; 4] = [
        FieldKind::Concealed,
        FieldKind::Text,
        FieldKind::Url,
        FieldKind::Email,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            FieldKind::Concealed => "concealed",
            FieldKind::Text => "text",
            FieldKind::Url => "url",
            FieldKind::Email => "email",
        }
    }

    /// `concealed`, `text`, `url` or `email`.
    pub fn parse(text: &str) -> Option<FieldKind> {
        FieldKind::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

/// One field of an item to create: its label, its type, and its value, or none for the user to paste on the node.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewField {
    #[schemars(length(min = 1, max = 100))]
    pub label: String,
    #[serde(rename = "type")]
    pub kind: FieldKind,
    /// The value, held by the central from a capture; none: the node asks the user to paste it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl std::fmt::Debug for NewField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewField")
            .field("label", &self.label)
            .field("type", &self.kind)
            .field("value", &self.value.as_ref().map(|_| "[secret]"))
            .finish()
    }
}

/// `vault_result`: the node's answer to a `vault`, or a window opening or closing by itself (`request` none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VaultResultBody {
    pub request: Option<String>,
    pub answer: VaultAnswer,
}

/// What a `vault_result` says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VaultAnswer {
    /// Obsolete (module doc): no node sends it.
    Granted {
        grant: GrantInfo,
        reused: bool,
    },
    /// The answer to `find`.
    Found {
        items: Vec<FoundItem>,
    },
    /// The answer to `create`: the item made, with its fields' refs; never a value.
    Created {
        item: FoundItem,
    },
    /// The only answer that carries a value: each ref of the `read`, in its order.
    Resolved {
        values: Vec<ResolvedRef>,
    },
    /// Obsolete (module doc): no node sends it.
    Revoked {
        grant: String,
    },
    /// Obsolete (module doc): no node sends it.
    Closed {
        grant: String,
        why: ClosedWhy,
    },
    Refused {
        code: VaultRefusal,
        detail: String,
    },
    /// `provider`'s window is open: the answer to `unlock` (`reused` when it was open already), or, unprompted
    /// (`request` none), a window an SSH login opened on the node.
    Unlocked {
        window: WindowInfo,
        #[serde(default)]
        reused: bool,
    },
    /// The answer to `lock`: `provider` has no window open on the node now.
    Locked {
        provider: Provider,
    },
    /// A window closed without a `lock`: at its deadline, its session failed, or the node stopped. Unprompted.
    WindowClosed {
        provider: Provider,
        why: ClosedWhy,
    },
}

/// One item `find` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundItem {
    pub provider: Provider,
    /// The vault (1Password) or folder (Bitwarden) it is in, when it has one.
    pub vault: Option<String>,
    pub item: String,
    pub id: String,
    pub fields: Vec<FoundField>,
}

/// One field of a found item: its label, type and ref; never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundField {
    pub label: String,
    /// The vault's own field type (`concealed`, `string`, `password`…).
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
}

/// One resolved ref.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedRef {
    #[serde(rename = "ref")]
    pub reference: String,
    /// The value as text: exact when its bytes are UTF-8; else each invalid sequence replaced by U+FFFD, which only a
    /// central predating `value_base64` reads.
    pub value: String,
    /// The value's exact bytes in standard padded base64, sent only when they are not UTF-8 (a binary file attachment,
    /// a DER certificate): the central takes these over `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_base64: Option<String>,
}

impl std::fmt::Debug for ResolvedRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedRef")
            .field("ref", &self.reference)
            .field("value", &"[secret]")
            .field(
                "value_base64",
                &self.value_base64.as_ref().map(|_| "[secret]"),
            )
            .finish()
    }
}

/// Why a window closed by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClosedWhy {
    /// Its deadline came.
    Expired,
    /// Its vault session stopped working (a keepalive failed).
    Failed,
    /// The node daemon stopped.
    Stopped,
    /// Obsolete (module doc): an old grant's refs ran out.
    Exhausted,
}

impl ClosedWhy {
    pub const fn as_str(self) -> &'static str {
        match self {
            ClosedWhy::Expired => "expired",
            ClosedWhy::Failed => "failed",
            ClosedWhy::Stopped => "stopped",
            ClosedWhy::Exhausted => "exhausted",
        }
    }
}

/// Why the node refused a `vault`. Closed: a central refuses a code it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VaultRefusal {
    /// The user denied a create's approval.
    Denied,
    /// The user cancelled Touch ID, the password sheet or a two-step prompt.
    Cancelled,
    /// No answer from the user in time.
    TimedOut,
    /// The node cannot open this provider now (no CLI, no account, no Touch ID), or opens no window this way.
    Unavailable,
    /// The vault refused the sign-in.
    SignInFailed,
    /// Obsolete (module doc): no such old grant.
    NoGrant,
    /// A ref is malformed, of another provider, or names nothing the vault holds.
    BadRef,
    /// Obsolete (module doc): a ref outside an old grant's items.
    OutOfScope,
    /// Obsolete (module doc): an old grant's refs ran out.
    Exhausted,
    /// Obsolete (module doc): an old grant's prompt was under way.
    Busy,
    /// The call does not fit (a duration out of range, an empty reason, too many refs).
    Invalid,
    /// A ref names an item the node's blacklist holds (by its resolved id), or one whose ids could not be resolved,
    /// or the blacklist file does not parse: the node refuses every read then.
    Blacklisted,
    /// No window of the provider is open on the node.
    NoWindow,
    /// The unlock needs a new Secure Enclave identity (the enrolled fingers changed) and the password sheet could not
    /// re-seal: the user runs the Mac's vault setup.
    Rekey,
    /// A create names a title its vault holds already: the node never overwrites nor duplicates an item.
    Exists,
}

impl VaultRefusal {
    pub const fn as_str(self) -> &'static str {
        match self {
            VaultRefusal::Denied => "denied",
            VaultRefusal::Cancelled => "cancelled",
            VaultRefusal::TimedOut => "timed_out",
            VaultRefusal::Unavailable => "unavailable",
            VaultRefusal::SignInFailed => "sign_in_failed",
            VaultRefusal::NoGrant => "no_grant",
            VaultRefusal::BadRef => "bad_ref",
            VaultRefusal::OutOfScope => "out_of_scope",
            VaultRefusal::Exhausted => "exhausted",
            VaultRefusal::Busy => "busy",
            VaultRefusal::Invalid => "invalid",
            VaultRefusal::Blacklisted => "blacklisted",
            VaultRefusal::NoWindow => "no_window",
            VaultRefusal::Rekey => "rekey",
            VaultRefusal::Exists => "exists",
        }
    }
}
