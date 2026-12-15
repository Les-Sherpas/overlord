//! Vault grants held by a node (docs/specs/2026-12-06-privileged-access.md): the central asks a node that advertises
//! `vault:<provider>` in its `load` to open a grant (the user approves with Touch ID on that machine), to search the
//! vault for references, to resolve references into values, and to revoke a grant. The node answers each `vault` with
//! one `vault_result` naming its `request`, and tells the central unprompted when a grant closes.
//!
//! What never travels: the master password and the vault session token stay on the node. A credential value travels
//! in one frame only, [`VaultAnswer::Resolved`], from node to central, held in memory on both sides.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The shortest grant, in seconds: one hour.
pub const GRANT_MIN_S: u32 = 3600;
/// The longest grant, in seconds: six hours.
pub const GRANT_MAX_S: u32 = 6 * 3600;
/// How long the node waits for the user's approval (and for a password prompt) before it refuses `timed_out`.
pub const APPROVAL_WITHIN_S: u32 = 120;
/// The most refs one `resolve` names.
pub const RESOLVE_REFS_MAX: usize = 32;
/// The most items a `found` answer lists.
pub const SEARCH_ITEMS_MAX: usize = 10;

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

/// An open grant, as the node reports it in `load` and `granted`: no secret in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GrantInfo {
    /// The node's id for the grant (a ULID).
    pub grant: String,
    pub provider: Provider,
    /// The session that asked for it.
    pub session: String,
    /// Why, as the session said it.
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
    /// Open a grant: the user approves on the node, the node signs in. One of the provider already open is answered
    /// as it is, `reused`.
    Grant {
        provider: Provider,
        #[schemars(range(min = GRANT_MIN_S, max = GRANT_MAX_S))]
        duration_s: u32,
        /// Why, shown to the user: 1 to 200 characters.
        #[schemars(length(min = 1, max = 200))]
        reason: String,
        /// The session that asks, shown to the user.
        session: String,
    },
    /// Find items whose title matches `query`: refs only, never a value.
    Search { grant: String, query: String },
    /// The values `refs` name (`op://…`, `bw://<id>/<field>`), each of the grant's provider.
    Resolve {
        grant: String,
        #[schemars(length(min = 1, max = RESOLVE_REFS_MAX))]
        refs: Vec<String>,
    },
    /// Close the grant now.
    Revoke { grant: String },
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
}

impl ClosedWhy {
    pub const fn as_str(self) -> &'static str {
        match self {
            ClosedWhy::Expired => "expired",
            ClosedWhy::Failed => "failed",
            ClosedWhy::Stopped => "stopped",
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
    /// The grant named is not open on this node.
    NoGrant,
    /// A ref is malformed, of another provider, or names nothing the vault holds.
    BadRef,
    /// Another approval waits on the user already.
    Busy,
    /// The call does not fit (a duration out of range, an empty reason).
    Invalid,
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
            VaultRefusal::Busy => "busy",
            VaultRefusal::Invalid => "invalid",
        }
    }
}
