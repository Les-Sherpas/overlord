//! What the user consents to, and when it must be asked again (README section 5). A grant is one row per plugin, keyed by
//! the sha256 of its canonical permission set and the omp components its package gives sessions. A plugin's screens load
//! only while its current key is the granted one: an upgrade that changes the permissions, a skill or an MCP server is
//! "needs review" again, and one that changes only frame code is not.
//!
//! The components are what omp loads from an Agent Plugins package into sessions, unsandboxed: each `skills/<name>/SKILL.md`
//! and each server of `mcp.json`. Overlord reads them from the package to name them in the consent dialog, and never loads
//! them: that is omp's.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::permission::{Permission, canonical};
use crate::digest::sha256_hex;

/// How an MCP server of the package is reached.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum McpTransport {
    /// omp starts `command` as a child process of the session.
    Stdio,
    StreamableHttp,
    Sse,
}

/// One MCP server the package gives sessions: its name, and what omp runs or connects to.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema, ToSchema,
)]
pub struct McpServerComponent {
    pub name: String,
    pub transport: McpTransport,
    /// The executable of a stdio server; absent for an HTTP one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub command: Option<String>,
    /// A stdio server's arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// An HTTP server's URL; absent for a stdio one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub url: Option<String>,
}

/// What a package gives omp's sessions, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
pub struct Components {
    /// The names of its skills, sorted.
    pub skills: Vec<String>,
    /// Its MCP servers, sorted by name.
    pub mcp_servers: Vec<McpServerComponent>,
}

impl Components {
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty() && self.mcp_servers.is_empty()
    }

    /// The components of the package at `root`: the skill directories that hold a `SKILL.md`, and the servers of
    /// `mcp.json` that parse as one of omp's three transports (omp skips the others, as this does). A missing file is no
    /// component; an `mcp.json` that is not a JSON object with `mcpServers` gives none, as omp disables it.
    pub fn read(root: &Path) -> Components {
        let mut skills: Vec<String> = std::fs::read_dir(root.join("skills"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().join("SKILL.md").is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        skills.sort();
        let mcp_servers = std::fs::read(root.join("mcp.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<McpFile>(&bytes).ok())
            .map_or_default(|file| {
                file.mcp_servers
                    .into_iter()
                    .filter_map(|(name, entry)| entry.component(name))
                    .collect()
            });
        Components {
            skills,
            mcp_servers,
        }
    }
}

/// `mcp.json`, as far as consent reads it.
#[derive(Debug, Deserialize)]
struct McpFile {
    #[serde(rename = "mcpServers", default)]
    mcp_servers: BTreeMap<String, serde_json::Value>,
}

/// One server entry of `mcp.json`: omp's `type` picks the shape, and a field this does not name is not consent's concern.
#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum McpEntry {
    #[serde(rename = "stdio")]
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
    #[serde(rename = "streamable-http")]
    StreamableHttp { url: String },
    #[serde(rename = "sse")]
    Sse { url: String },
}

trait AsComponent {
    fn component(self, name: String) -> Option<McpServerComponent>;
}

impl AsComponent for serde_json::Value {
    fn component(self, name: String) -> Option<McpServerComponent> {
        let entry: McpEntry = serde_json::from_value(self).ok()?;
        Some(match entry {
            McpEntry::Stdio { command, args } => McpServerComponent {
                name,
                transport: McpTransport::Stdio,
                command: Some(command),
                args,
                url: None,
            },
            McpEntry::StreamableHttp { url } => McpServerComponent {
                name,
                transport: McpTransport::StreamableHttp,
                command: None,
                args: Vec::new(),
                url: Some(url),
            },
            McpEntry::Sse { url } => McpServerComponent {
                name,
                transport: McpTransport::Sse,
                command: None,
                args: Vec::new(),
                url: Some(url),
            },
        })
    }
}

/// What a grant's key hashes.
#[derive(Serialize)]
struct KeyInput<'a> {
    permissions: &'a [Permission],
    components: &'a Components,
}

/// The key of a permission set and components: sha256 of their canonical JSON, as 64 lowercase hex digits. The order a
/// manifest lists permissions in, and their scopes' order, do not change it.
pub fn grant_key(permissions: &[Permission], components: &Components) -> String {
    let permissions = canonical(permissions);
    let input = KeyInput {
        permissions: &permissions,
        components,
    };
    // Plain strings, numbers and sequences always serialize.
    let json = serde_json::to_vec(&input).unwrap_or_default();
    sha256_hex(&json)
}

/// Whether consent is moot: no permission and no component, so there is nothing to show and nothing to allow.
pub fn nothing_to_review(permissions: &[Permission], components: &Components) -> bool {
    permissions.is_empty() && components.is_empty()
}

/// Whether a plugin's screens may load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GrantState {
    /// The user allowed this permission set and these components, or there is nothing to allow.
    Granted,
    /// Never allowed, or changed since: the screens show "Needs your review".
    NeedsReview,
}

/// A stored grant: the key the user allowed.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub plugin_id: String,
    pub key_sha256: String,
    pub granted_ts: f64,
}

/// `plugin_id`'s stored grant.
pub fn stored(db: &Db, plugin_id: &str) -> Result<Option<Grant>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT plugin_id, key_sha256, granted_ts FROM plugin_grants WHERE plugin_id = ?",
            [plugin_id],
            |row| {
                Ok(Grant {
                    plugin_id: row.get(0)?,
                    key_sha256: row.get(1)?,
                    granted_ts: row.get(2)?,
                })
            },
        )
        .optional()?)
}

/// Records that the user allowed `key` for `plugin_id`, replacing any earlier grant of that plugin.
pub fn allow(db: &Db, plugin_id: &str, key: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO plugin_grants (plugin_id, key_sha256, granted_ts) VALUES (?1, ?2, ?3)
         ON CONFLICT (plugin_id) DO UPDATE SET key_sha256 = excluded.key_sha256, granted_ts = excluded.granted_ts",
        rusqlite::params![plugin_id, key, now],
    )?;
    Ok(())
}

/// Drops `plugin_id`'s grant; true when it had one.
pub fn forget(db: &Db, plugin_id: &str) -> Result<bool, Error> {
    Ok(db
        .conn()
        .execute("DELETE FROM plugin_grants WHERE plugin_id = ?", [plugin_id])?
        > 0)
}

/// Where a plugin stands: granted when there is nothing to review, or the stored grant is its current key.
pub fn state_of(key: &str, nothing: bool, stored: Option<&Grant>) -> GrantState {
    if nothing || stored.is_some_and(|grant| grant.key_sha256 == key) {
        GrantState::Granted
    } else {
        GrantState::NeedsReview
    }
}
