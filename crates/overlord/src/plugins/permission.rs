//! The permissions a plugin declares in its manifest's `permissions[]` (README section 4 and 5). A permission is a tagged
//! value: its `kind` and, for the kinds that reach outside Overlord, the exact scope it covers (owners, paths, origins). The
//! user's consent covers the plugin's whole set, and the set's canonical form ([`canonical`]) is what a grant's key hashes.
//!
//! Three capabilities need no permission, so they have no kind: `workspace.get`, `storage.*` and `settings.get` act only
//! on what the plugin itself is shown or keeps.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which sessions `transcript.read` covers.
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
#[serde(rename_all = "lowercase")]
pub enum TranscriptScope {
    /// The workspace's main session only.
    Main,
    /// Any session of the workspace.
    Any,
}

/// The one value `"any"` of `github.read`'s `owners`: every GitHub account Overlord has.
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
#[serde(rename_all = "lowercase")]
pub enum EveryOwner {
    Any,
}

/// The GitHub owners whose account `github.read` may use: each named one, or every one.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema, ToSchema,
)]
#[serde(untagged)]
pub enum GithubOwners {
    Every(EveryOwner),
    Named(Vec<String>),
}

/// What a plugin may be allowed to do.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema, ToSchema,
)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Permission {
    /// Read the workspace's sessions: their names, roles and status.
    #[serde(rename = "sessions.read")]
    SessionsRead,
    /// Read what a session says and does, live.
    #[serde(rename = "transcript.read")]
    TranscriptRead { sessions: TranscriptScope },
    /// Read the workspace's tickets.
    #[serde(rename = "tickets.read")]
    TicketsRead,
    /// Read the Brief's pins.
    #[serde(rename = "pins.read")]
    PinsRead,
    /// Mark the Brief's pins done, or open again.
    #[serde(rename = "pins.write")]
    PinsWrite,
    /// Read the questions sessions wait on the user for.
    #[serde(rename = "asks.read")]
    AsksRead,
    /// Read the messages the inbox keeps for the user.
    #[serde(rename = "todos.read")]
    TodosRead,
    /// Read the workspace's artifacts.
    #[serde(rename = "artifacts.read")]
    ArtifactsRead,
    /// Read the queues of écluse, the merge queue, for the workspace's `merge.ecluse-repos` (contract 1.7).
    #[serde(rename = "ecluse.read")]
    EcluseRead,
    /// Read what the GitHub account of each owner can read.
    #[serde(rename = "github.read")]
    GithubRead { owners: GithubOwners },
    /// Read these files on the host: absolute or `~/` paths.
    #[serde(rename = "files.read")]
    FilesRead { paths: Vec<String> },
    /// Load content from, and send requests to, these https origins.
    #[serde(rename = "network")]
    Network { origins: Vec<String> },
    /// Open pages on these origins: https ones, or `http://localhost:<port>` and `http://127.0.0.1:<port>` (contract 1.4).
    #[serde(rename = "links")]
    Links { origins: Vec<String> },
    /// Put a citation in the chat composer.
    #[serde(rename = "chat.cite")]
    ChatCite,
}

/// A permission's `kind`, without its scope: what an operation requires.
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
pub enum PermissionKind {
    #[serde(rename = "sessions.read")]
    SessionsRead,
    #[serde(rename = "transcript.read")]
    TranscriptRead,
    #[serde(rename = "tickets.read")]
    TicketsRead,
    #[serde(rename = "pins.read")]
    PinsRead,
    #[serde(rename = "pins.write")]
    PinsWrite,
    #[serde(rename = "asks.read")]
    AsksRead,
    #[serde(rename = "todos.read")]
    TodosRead,
    #[serde(rename = "artifacts.read")]
    ArtifactsRead,
    #[serde(rename = "ecluse.read")]
    EcluseRead,
    #[serde(rename = "github.read")]
    GithubRead,
    #[serde(rename = "files.read")]
    FilesRead,
    #[serde(rename = "network")]
    Network,
    #[serde(rename = "links")]
    Links,
    #[serde(rename = "chat.cite")]
    ChatCite,
}

impl PermissionKind {
    /// The kind as the manifest and `x-overlord-permission` write it.
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionKind::SessionsRead => "sessions.read",
            PermissionKind::TranscriptRead => "transcript.read",
            PermissionKind::TicketsRead => "tickets.read",
            PermissionKind::PinsRead => "pins.read",
            PermissionKind::PinsWrite => "pins.write",
            PermissionKind::AsksRead => "asks.read",
            PermissionKind::TodosRead => "todos.read",
            PermissionKind::ArtifactsRead => "artifacts.read",
            PermissionKind::EcluseRead => "ecluse.read",
            PermissionKind::GithubRead => "github.read",
            PermissionKind::FilesRead => "files.read",
            PermissionKind::Network => "network",
            PermissionKind::Links => "links",
            PermissionKind::ChatCite => "chat.cite",
        }
    }
}

impl Permission {
    pub fn kind(&self) -> PermissionKind {
        match self {
            Permission::SessionsRead => PermissionKind::SessionsRead,
            Permission::TranscriptRead { .. } => PermissionKind::TranscriptRead,
            Permission::TicketsRead => PermissionKind::TicketsRead,
            Permission::PinsRead => PermissionKind::PinsRead,
            Permission::PinsWrite => PermissionKind::PinsWrite,
            Permission::AsksRead => PermissionKind::AsksRead,
            Permission::TodosRead => PermissionKind::TodosRead,
            Permission::ArtifactsRead => PermissionKind::ArtifactsRead,
            Permission::EcluseRead => PermissionKind::EcluseRead,
            Permission::GithubRead { .. } => PermissionKind::GithubRead,
            Permission::FilesRead { .. } => PermissionKind::FilesRead,
            Permission::Network { .. } => PermissionKind::Network,
            Permission::Links { .. } => PermissionKind::Links,
            Permission::ChatCite => PermissionKind::ChatCite,
        }
    }

    /// The https origins this permission names, when it names any (`network`, `links`).
    pub fn origins(&self) -> &[String] {
        match self {
            Permission::Network { origins } | Permission::Links { origins } => origins,
            _ => &[],
        }
    }
}

fn sorted(items: &[String]) -> Vec<String> {
    items
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// `set` in its canonical form: scopes sorted and without duplicates, then the permissions sorted and without
/// duplicates. Two sets that grant the same things are equal after this, whatever order a manifest wrote them in.
pub fn canonical(set: &[Permission]) -> Vec<Permission> {
    set.iter()
        .map(|permission| match permission {
            Permission::GithubRead {
                owners: GithubOwners::Named(owners),
            } => Permission::GithubRead {
                owners: GithubOwners::Named(sorted(owners)),
            },
            Permission::FilesRead { paths } => Permission::FilesRead {
                paths: sorted(paths),
            },
            Permission::Network { origins } => Permission::Network {
                origins: sorted(origins),
            },
            Permission::Links { origins } => Permission::Links {
                origins: sorted(origins),
            },
            other => other.clone(),
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Whether `origin` is the origin of an https URL: `https://github.com` or `https://host:8443`, not `http://…`, and with no
/// path, query, user information or wildcard.
pub fn is_https_origin(origin: &str) -> bool {
    let Some(host) = origin.strip_prefix("https://") else {
        return false;
    };
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        && !host.starts_with(['.', '-', ':'])
}

/// Whether `origin` may be a `links` origin: an https origin ([`is_https_origin`]), or the host's own loopback over http
/// with a port (`http://localhost:4387`, `http://127.0.0.1:4387`), where a tool of the user's serves its pages.
pub fn is_link_origin(origin: &str) -> bool {
    is_https_origin(origin)
        || ["http://localhost:", "http://127.0.0.1:"]
            .iter()
            .filter_map(|loopback| origin.strip_prefix(loopback))
            .any(|port| port.parse::<u16>().is_ok_and(|p| p > 0) && !port.starts_with('+'))
}
