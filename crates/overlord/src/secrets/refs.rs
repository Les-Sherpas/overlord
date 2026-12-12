//! Which MCP servers read which secret, from `<agent dir>/mcp-secret-refs.json`: names only, `name: "*"` for a server
//! given a whole scope. Absent or unreadable, the MCP consumers are unknown, never "none".

use std::path::PathBuf;

use overlord_core::Env;
use serde::Deserialize;

use super::Scope;

/// How an MCP server receives a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Header,
    Env,
    Oauth,
}

impl Via {
    pub const fn name(self) -> &'static str {
        match self {
            Via::Header => "header",
            Via::Env => "env",
            Via::Oauth => "oauth",
        }
    }
}

/// One server's use of one secret, or of its whole scope (`name` `*`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Ref {
    pub server: String,
    pub scope: Scope,
    pub name: String,
    pub via: Via,
}

pub fn refs_path(env: &Env) -> PathBuf {
    overlord_core::version::agent_dir(env).join("mcp-secret-refs.json")
}

/// The refs, or none when the file is absent or not of `Ref`'s shape.
pub fn read_refs(env: &Env) -> Option<Vec<Ref>> {
    let text = std::fs::read_to_string(refs_path(env)).ok()?;
    serde_json::from_str(&text).ok()
}
