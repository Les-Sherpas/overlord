//! Vault grants held by a node (docs/specs/2026-12-06-privileged-access.md): the central asks a node that advertises
//! `vault:<provider>` in its `load` to open a grant (the user approves with Touch ID on that machine), to search the
//! vault for references, to resolve references into values, and to revoke a grant. The node answers each `vault` with
//! one `vault_result` naming its `request`, and tells the central unprompted when a grant closes.
//!
//! What never travels: the master password and the vault session token stay on the node. A credential value travels
//! in one frame only, [`VaultAnswer::Resolved`], from node to central, held in memory on both sides.
//!
//! A grant belongs to the session that asked for it and covers the items it named: the node answers `search`,
//! `resolve` and `revoke` only for that session, finds only those items and resolves only their refs, at most
//! [`GRANT_REFS_MAX`] over the grant's life.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The shortest grant, in seconds: five minutes.
pub const GRANT_MIN_S: u32 = 5 * 60;
/// A grant's duration when the caller names none, in seconds: fifteen minutes.
pub const GRANT_DEFAULT_S: u32 = 15 * 60;
/// The longest grant, in seconds: six hours.
pub const GRANT_MAX_S: u32 = 6 * 3600;
/// The most items one grant covers.
pub const GRANT_ITEMS_MAX: usize = 16;
/// The longest item a grant names, in characters.
pub const GRANT_ITEM_MAX_CHARS: usize = 200;
/// The most refs one grant resolves over its life; past it, the grant is asked again.
pub const GRANT_REFS_MAX: usize = 256;
/// How long the node waits for the user's approval (and for a password prompt) before it refuses `timed_out`.
pub const APPROVAL_WITHIN_S: u32 = 120;
/// The most refs one `resolve` names.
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

/// A password manager a node can grant access to.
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

    /// The capability a node advertises when it can grant this provider: `vault:1password`, `vault:bitwarden`.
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

/// The problem with a grant's `items`, if any: 1 to [`GRANT_ITEMS_MAX`] of them, each 1 to [`GRANT_ITEM_MAX_CHARS`]
/// characters with no control character. An item is an item's title or id (`GitHub`), or a vault's name or id, `/`,
/// and an item's title or id (`Private/GitHub`).
pub fn items_problem(items: &[String]) -> Option<String> {
    if items.is_empty() || items.len() > GRANT_ITEMS_MAX {
        return Some(format!(
            "{} items; a grant names 1 to {GRANT_ITEMS_MAX}, each an item's title or vault/item",
            items.len()
        ));
    }
    items.iter().find_map(|item| {
        let chars = item.trim().chars().count();
        if chars == 0 || chars > GRANT_ITEM_MAX_CHARS {
            Some(format!(
                "an item of {chars} characters; each is 1 to {GRANT_ITEM_MAX_CHARS}"
            ))
        } else if item.contains(char::is_control) {
            Some("an item holds a control character".to_owned())
        } else {
            None
        }
    })
}

/// The item `item` names, as a grant keeps it: trimmed, and a ref (`op://<vault>/<item>[/<field>…]`,
/// `bw://<id>[/<field>]`) read as the item it is a ref of (`<vault>/<item>`, `<id>`), since a grant covers whole items.
pub fn grant_item(item: &str) -> String {
    let item = item.trim();
    if let Some(rest) = item.strip_prefix("op://") {
        let mut segments = rest.split('/');
        if let (Some(vault), Some(name)) = (segments.next(), segments.next())
            && !vault.trim().is_empty()
            && !name.trim().is_empty()
        {
            return format!("{vault}/{name}");
        }
    } else if let Some(rest) = item.strip_prefix("bw://") {
        let id = rest.split('/').next().unwrap_or_default();
        if !id.trim().is_empty() {
            return id.to_owned();
        }
    }
    item.to_owned()
}

/// `items` as a grant keeps them ([`grant_item`]), each once, ignoring case, in their first order.
pub fn grant_items(items: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(items.len());
    for item in items.iter().map(|item| grant_item(item)) {
        if !kept.iter().any(|k| k.to_lowercase() == item.to_lowercase()) {
            kept.push(item);
        }
    }
    kept
}

/// Whether a grant covering `granted` covers every one of `asked`: each equal to one of `granted`, ignoring case and
/// surrounding spaces.
pub fn items_cover(granted: &[String], asked: &[String]) -> bool {
    asked.iter().all(|asked| {
        granted
            .iter()
            .any(|granted| granted.trim().to_lowercase() == asked.trim().to_lowercase())
    })
}

/// An open grant, as the node reports it in `load` and `granted`: no secret in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GrantInfo {
    /// The node's id for the grant (a ULID).
    pub grant: String,
    pub provider: Provider,
    /// The session that asked for it: the only one the node answers for it.
    pub session: String,
    /// The items it covers, as the session named them; empty from a node predating item scope, whose grant no session
    /// reuses.
    #[serde(default)]
    pub items: Vec<String>,
    /// Why, as the central said it.
    pub reason: String,
    /// When the user approved it (epoch seconds).
    pub opened_ts: f64,
    /// When it closes (epoch seconds).
    pub until_ts: f64,
}

/// `vault`: the central asks the node something of its vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VaultBody {
    /// The central's id for this call; the `vault_result` names it.
    pub request: String,
    pub call: VaultCall,
}

/// What a `vault` asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VaultCall {
    /// Open a grant: the user approves on the node, the node signs in. One of the provider open already for the same
    /// session, covering every item asked ([`items_cover`]), is answered as it is, `reused`.
    Grant {
        provider: Provider,
        #[schemars(range(min = GRANT_MIN_S, max = GRANT_MAX_S))]
        duration_s: u32,
        /// Why, shown to the user quoted as the central's words: 1 to 200 characters.
        #[schemars(length(min = 1, max = 200))]
        reason: String,
        /// The session that asks, as the central authenticated it: shown to the user, and the only session the grant
        /// answers.
        session: String,
        /// The items the grant covers ([`items_problem`]), shown to the user. None from a central predating item
        /// scope: the node refuses the grant `invalid`.
        #[serde(default)]
        #[schemars(length(min = 1, max = GRANT_ITEMS_MAX))]
        items: Vec<String>,
    },
    /// Find items of the grant whose title matches `query`: refs only, never a value.
    Search {
        grant: String,
        query: String,
        /// The session that calls, as the central authenticated it; none from a central predating session binding,
        /// refused `invalid`.
        #[serde(default)]
        session: Option<String>,
    },
    /// The values `refs` name (`op://…`, `bw://<id>/<field>`), each of the grant's provider and items.
    Resolve {
        grant: String,
        #[schemars(length(min = 1, max = RESOLVE_REFS_MAX))]
        refs: Vec<String>,
        /// As in `search`.
        #[serde(default)]
        session: Option<String>,
    },
    /// Close the grant now.
    Revoke {
        grant: String,
        /// As in `search`: the grant's own session, which the central names too when the user revokes it.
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

impl VaultCall {
    /// The session the call is made for: the asker of a grant, the caller of the others (none from a central
    /// predating session binding).
    pub fn session(&self) -> Option<&str> {
        match self {
            VaultCall::Search { session, .. }
            | VaultCall::Resolve { session, .. }
            | VaultCall::Revoke { session, .. } => session.as_deref(),
            VaultCall::Grant { session, .. }
            | VaultCall::Unlock { session, .. }
            | VaultCall::Lock { session, .. }
            | VaultCall::Find { session, .. }
            | VaultCall::Read { session, .. } => Some(session),
        }
    }

    /// Whether the call is one of the window calls, which only a node advertising [`CAPABILITY_UNLOCK`] answers.
    pub const fn is_window_call(&self) -> bool {
        matches!(
            self,
            VaultCall::Unlock { .. }
                | VaultCall::Lock { .. }
                | VaultCall::Find { .. }
                | VaultCall::Read { .. }
        )
    }
}

/// `vault_result`: the node's answer to a `vault`, or a grant closing by itself (`request` none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VaultResultBody {
    pub request: Option<String>,
    pub answer: VaultAnswer,
}

/// What a `vault_result` says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VaultAnswer {
    Granted {
        grant: GrantInfo,
        /// True when the grant was open already: no prompt was shown.
        reused: bool,
    },
    Found {
        items: Vec<FoundItem>,
    },
    /// The only answer that carries a value: each ref of the `resolve`, in its order.
    Resolved {
        values: Vec<ResolvedRef>,
    },
    Revoked {
        grant: String,
    },
    /// A grant closed without being asked: at its deadline, or its session failed, or the node stopped.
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

/// One item `search` found.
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

/// Why a grant closed by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClosedWhy {
    /// Its deadline came.
    Expired,
    /// Its vault session stopped working (a keepalive failed).
    Failed,
    /// The node daemon stopped.
    Stopped,
    /// It resolved its [`GRANT_REFS_MAX`] refs.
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
    /// The user refused the approval.
    Denied,
    /// The user cancelled the approval or the password prompt.
    Cancelled,
    /// No answer from the user within [`APPROVAL_WITHIN_S`].
    TimedOut,
    /// The node cannot grant this provider now (no CLI, no account, no Touch ID).
    Unavailable,
    /// The vault refused the sign-in.
    SignInFailed,
    /// The grant named is not open on this node for the calling session.
    NoGrant,
    /// A ref is malformed, of another provider, or names nothing the vault holds.
    BadRef,
    /// A ref names an item the grant does not cover.
    OutOfScope,
    /// The resolve would take the grant past its [`GRANT_REFS_MAX`] refs.
    Exhausted,
    /// Another approval waits on the user already.
    Busy,
    /// The call does not fit (a duration out of range, an empty reason, no session or no items).
    Invalid,
    /// A ref names an item the node's blacklist holds (by its resolved id), or one whose ids could not be resolved,
    /// or the blacklist file does not parse: the node refuses every read then.
    Blacklisted,
    /// No window of the provider is open on the node.
    NoWindow,
    /// The unlock needs a new Secure Enclave identity (the enrolled fingers changed) and the password sheet could not
    /// re-seal: the user runs the Mac's vault setup.
    Rekey,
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::grant_item;

    #[test]
    fn a_ref_given_as_a_grant_item_names_its_vault_and_item() {
        for (given, kept) in [
            (
                "op://Loup/AWS - Sherpas - Loup/one-time password",
                "Loup/AWS - Sherpas - Loup",
            ),
            (
                "op://Loup/AWS - Sherpas - Loup/id",
                "Loup/AWS - Sherpas - Loup",
            ),
            ("op://Loup/Flock/master-key", "Loup/Flock"),
            ("op://Loup Shared/Flock", "Loup Shared/Flock"),
            ("op://Private/GitHub/token?attribute=otp", "Private/GitHub"),
            ("bw://bw-gh/password", "bw-gh"),
            ("bw://bw-gh", "bw-gh"),
            ("  GitHub ", "GitHub"),
            ("Work/AWS prod", "Work/AWS prod"),
            ("op://", "op://"),
            ("op://Loup", "op://Loup"),
            ("op:///Flock/id", "op:///Flock/id"),
            ("bw:///password", "bw:///password"),
        ] {
            assert_eq!(grant_item(given), kept, "grant_item({given:?})");
        }
    }
}
