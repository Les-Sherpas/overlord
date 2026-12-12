//! `<agent dir>/mcp.json`, read for the HTTP servers MCP OAuth logs in to: the servers are `mcpServers`, or `servers`
//! when `mcpServers` is absent or empty. An entry with `url` (and no `command`, or `type: "http"`) is a Streamable HTTP
//! server; `enabled: false`, a stdio entry and any other `type` (`sse`) are skipped, and so is `overlord`, Overlord's
//! own server (`crate::omp::managed_entry`), which takes a session's token, never a login. Values are read as written:
//! no `${VAR}` replacement, no `!cmd` header. Logins are omp's (its credential store, its login flow); the only trace
//! of Overlord's earlier token store is the `Authorization: !"${OVERLORD_EXE}" mcp-auth token <server>` header it wrote,
//! which [`strip_legacy_token_headers`] takes out of the file.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// What the header Overlord's token store wrote starts with: `!` (omp ran the rest as a shell command), then the overlord
/// executable as `${OVERLORD_EXE}`, double-quoted.
const LEGACY_TOKEN_HEADER_PREFIX: &str = "!\"${OVERLORD_EXE}\" mcp-auth token ";

fn is_legacy_token_header(value: &str) -> bool {
    value.starts_with(LEGACY_TOKEN_HEADER_PREFIX)
}

/// Take the `Authorization` header Overlord's earlier token store wrote (`overlord mcp-auth token <server>`, a command that
/// no longer exists) out of each entry of `servers`, and the entry's `headers` when that empties them: with it, omp
/// would send no token of its own. An `Authorization` a person wrote stays.
pub fn strip_legacy_token_headers(servers: &mut Map<String, Value>) {
    for entry in servers.values_mut().filter_map(Value::as_object_mut) {
        let Some(headers) = entry.get_mut("headers").and_then(Value::as_object_mut) else {
            continue;
        };
        headers.retain(|name, value| {
            !(name.eq_ignore_ascii_case("authorization")
                && value.as_str().is_some_and(is_legacy_token_header))
        });
        if headers.is_empty() {
            entry.shift_remove("headers");
        }
    }
}

/// An HTTP entry's `oauth` object: the client an MCP OAuth login uses and the port its redirect comes back to
/// (`/api/mcp-auth/login`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct McpOAuth {
    pub client_id: Option<String>,
    pub callback_port: Option<u16>,
}

/// One HTTP server of `mcp.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpServer {
    pub name: String,
    pub url: String,
    /// Whether the entry sends an `Authorization` header a person wrote (not the legacy `mcp-auth token` command), so
    /// it needs no login.
    pub authorized: bool,
    pub oauth: Option<McpOAuth>,
}

/// `<agent_dir>/mcp.json`.
pub fn mcp_config_file(agent_dir: &Path) -> PathBuf {
    agent_dir.join("mcp.json")
}

/// The HTTP servers of `<agent_dir>/mcp.json`, in the file's order. A missing file, a file that is not JSON, and an
/// entry that is no HTTP server are no server.
pub fn http_servers(agent_dir: &Path) -> Vec<HttpServer> {
    let Ok(text) = std::fs::read_to_string(mcp_config_file(agent_dir)) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    ["mcpServers", "servers"]
        .iter()
        .filter_map(|key| parsed.get(*key)?.as_object())
        .find(|servers| !servers.is_empty())
        .into_iter()
        .flatten()
        // Overlord's own server takes the session's token, never a login: it is not the user's to log in to.
        .filter(|(name, _)| name.as_str() != crate::omp::OVERLORD_SERVER)
        .filter_map(|(name, entry)| http_server(name, entry.as_object()?))
        .collect()
}

/// Whether `entry` sends an `Authorization` header a person wrote: any but the legacy token command.
pub fn sends_own_authorization(entry: &Map<String, Value>) -> bool {
    entry
        .get("headers")
        .and_then(Value::as_object)
        .is_some_and(|headers| {
            headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("authorization")
                    && value
                        .as_str()
                        .is_some_and(|value| !is_legacy_token_header(value))
            })
        })
}

/// One entry of `mcpServers`: `None` when disabled or not an HTTP server.
pub(super) fn http_server(name: &str, entry: &Map<String, Value>) -> Option<HttpServer> {
    if entry.get("enabled").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let kind = entry.get("type").and_then(Value::as_str);
    let command = entry.get("command").and_then(Value::as_str);
    let url = entry.get("url").and_then(Value::as_str);
    let ((Some("http"), _, Some(url)) | (None, None, Some(url))) = (kind, command, url) else {
        return None;
    };
    Some(HttpServer {
        name: name.to_owned(),
        url: url.to_owned(),
        authorized: sends_own_authorization(entry),
        oauth: entry.get("oauth").and_then(Value::as_object).map(oauth_of),
    })
}

fn oauth_of(object: &Map<String, Value>) -> McpOAuth {
    McpOAuth {
        client_id: object
            .get("clientId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        callback_port: object
            .get("callbackPort")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::{HttpServer, McpOAuth, http_servers, strip_legacy_token_headers};

    fn load(content: &str) -> Vec<HttpServer> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mcp.json"), content).unwrap();
        http_servers(dir.path())
    }

    #[test]
    fn entries_pick_the_http_servers_and_skip_what_is_not_one() {
        let servers = load(
            &json!({"mcpServers": {
                "s": {"command": "srv", "args": ["-x"]},
                "h": {"type": "http", "url": "http://h", "headers": {"A": "!echo a"}, "oauth": {"clientId": "c", "callbackPort": 9}},
                "bare": {"url": "http://b", "headers": {"authorization": "Bearer x"}},
                "off": {"url": "http://off", "enabled": false},
                "old": {"type": "sse", "url": "http://s"},
                "both": {"command": "x", "url": "http://both"},
                "none": {"type": "http"},
            }})
            .to_string(),
        );
        assert_eq!(
            servers,
            [
                HttpServer {
                    name: "h".to_owned(),
                    url: "http://h".to_owned(),
                    authorized: false,
                    oauth: Some(McpOAuth {
                        client_id: Some("c".to_owned()),
                        callback_port: Some(9),
                    }),
                },
                HttpServer {
                    name: "bare".to_owned(),
                    url: "http://b".to_owned(),
                    authorized: true,
                    oauth: None,
                },
            ]
        );
    }

    #[test]
    fn servers_is_read_when_mcp_servers_is_absent_or_empty() {
        let only = load(&json!({"servers": {"a": {"url": "http://a"}}}).to_string());
        assert_eq!(only[0].name, "a");
        let empty =
            load(&json!({"mcpServers": {}, "servers": {"a": {"url": "http://a"}}}).to_string());
        assert_eq!(empty[0].name, "a");
    }

    #[test]
    fn a_missing_file_and_a_broken_one_are_no_server() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(http_servers(dir.path()), []);
        assert_eq!(load("{nope"), []);
    }

    #[test]
    fn overlords_own_entry_is_no_server_to_log_in_to() {
        let servers = load(
            &json!({"mcpServers": {
                "overlord": {"type": "http", "url": "${OVERLORD_URL}/api/mcp",
                             "headers": {"Authorization": "Bearer ${OVERLORD_TOKEN}"}},
                "docs": {"type": "http", "url": "http://d"},
            }})
            .to_string(),
        );
        let names: Vec<&str> = servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["docs"]);
    }

    #[test]
    fn the_legacy_token_header_is_no_authorization_of_the_entrys_own() {
        let servers = load(
            &json!({"mcpServers": {
                "managed": {"type": "http", "url": "http://m", "headers": {"Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token managed"}},
                "theirs": {"type": "http", "url": "http://t", "headers": {"Authorization": "!op read secret"}},
            }})
            .to_string(),
        );
        assert_eq!(
            servers
                .iter()
                .map(|s| (s.name.as_str(), s.authorized))
                .collect::<Vec<_>>(),
            [("managed", false), ("theirs", true)]
        );
    }

    #[test]
    fn the_legacy_token_header_is_taken_out_and_a_persons_authorization_stays() {
        let legacy = "!\"${OVERLORD_EXE}\" mcp-auth token docs";
        let mut servers: Map<String, Value> = serde_json::from_value(json!({
            "docs": {"type": "http", "url": "http://d", "headers": {"authorization": legacy}},
            "twin": {"type": "http", "url": "http://t", "headers": {"Authorization": legacy, "X-Team": "a"}},
            "mine": {"type": "http", "url": "http://m", "headers": {"Authorization": "Bearer mine"}},
            "cmd": {"type": "http", "url": "http://c", "headers": {"Authorization": "!op read x"}},
            "stdio": {"command": "true"},
        }))
        .unwrap();
        strip_legacy_token_headers(&mut servers);
        assert_eq!(servers["docs"].get("headers"), None);
        assert_eq!(servers["twin"]["headers"], json!({"X-Team": "a"}));
        assert_eq!(
            servers["mine"]["headers"],
            json!({"Authorization": "Bearer mine"})
        );
        assert_eq!(
            servers["cmd"]["headers"],
            json!({"Authorization": "!op read x"})
        );
        assert_eq!(servers["stdio"], json!({"command": "true"}));
    }
}
