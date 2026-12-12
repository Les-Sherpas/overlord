//! The MCP servers of `<agent dir>/mcp.json` as Settings lists, adds, removes and disables them. A stdio server is
//! `command` with `args`, `cwd` and `env`; an HTTP server is `url` with `headers`, and a token given at add is the
//! `Authorization: Bearer` header a person wrote; an OAuth server carries no token here (its login is omp's). Every
//! write goes through [`crate::omp::edit_mcp_json`], one at a time with launches. Sessions started after a
//! write see it; a running session keeps the servers it mounted. Values of `env` and `headers` are never read back
//! out: a listing carries their names.

use std::path::Path;

use overlord_core::{Env, Error};
use serde_json::{Map, Value, json};

use crate::mcp_auth::sends_own_authorization;
use crate::omp::{OVERLORD_SERVER, edit_mcp_json};

/// How a server is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Stdio,
    Http,
    Sse,
}

impl Transport {
    pub const fn name(self) -> &'static str {
        match self {
            Transport::Stdio => "stdio",
            Transport::Http => "http",
            Transport::Sse => "sse",
        }
    }
}

/// One entry of `mcpServers`, read for the listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpEntry {
    pub name: String,
    pub transport: Transport,
    /// Overlord's own entry: rewritten at every launch, so it can be neither removed nor disabled.
    pub managed: bool,
    pub enabled: bool,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub env_names: Vec<String>,
    pub header_names: Vec<String>,
    /// A person-written `Authorization` header: the server needs no login.
    pub authorized: bool,
}

/// What an add writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewServer {
    Stdio {
        command: String,
        args: Vec<String>,
        cwd: Option<String>,
        env: Vec<(String, String)>,
    },
    Http {
        url: String,
        headers: Vec<(String, String)>,
        token: Option<String>,
    },
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn keys(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_object)
        .map_or_default(|m| m.keys().cloned().collect())
}

fn entry_of(name: &str, entry: &Map<String, Value>) -> McpEntry {
    let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
    let command = text("command");
    let url = text("url");
    let transport = match (entry.get("type").and_then(Value::as_str), &command, &url) {
        (Some("sse"), _, _) => Transport::Sse,
        (Some("http"), _, _) | (None, None, Some(_)) => Transport::Http,
        _ => Transport::Stdio,
    };
    let authorized = sends_own_authorization(entry);
    McpEntry {
        name: name.to_owned(),
        transport,
        managed: name == OVERLORD_SERVER,
        enabled: entry.get("enabled").and_then(Value::as_bool) != Some(false),
        command,
        args: strings(entry.get("args")),
        cwd: text("cwd"),
        url,
        env_names: keys(entry.get("env")),
        header_names: keys(entry.get("headers")),
        authorized,
    }
}

/// The servers of `<agent_dir>/mcp.json` in the file's order (`mcpServers`, or `servers` while that is empty, as omp
/// reads it). A missing file lists none; a file that is not JSON is refused.
pub fn entries(agent_dir: &Path) -> Result<Vec<McpEntry>, Error> {
    let path = agent_dir.join("mcp.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::internal(format!("{}: {e}", path.display()))),
    };
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| Error::refused(format!("{}: not JSON: {e}", path.display())))?;
    let listed = ["mcpServers", "servers"]
        .iter()
        .filter_map(|key| root.get(*key)?.as_object())
        .find(|servers| !servers.is_empty());
    Ok(listed
        .into_iter()
        .flatten()
        .filter_map(|(name, entry)| Some(entry_of(name, entry.as_object()?)))
        .collect())
}

/// The rule a new server's name follows: it is typed in `sessions.mcp.*` lists and shown in tool names, so it stays
/// a plain token.
pub fn check_name(name: &str) -> Result<(), Error> {
    let plain = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !plain {
        return Err(Error::refused(format!(
            "{name:?} is not a server name: 1 to 64 letters, digits, - _ or ."
        )));
    }
    if name == OVERLORD_SERVER {
        return Err(Error::refused(format!(
            "{OVERLORD_SERVER:?} is Overlord's own server: pick another name"
        )));
    }
    Ok(())
}

fn check_pairs(what: &str, pairs: &[(String, String)]) -> Result<(), Error> {
    for (key, _) in pairs {
        if key.is_empty() || key.contains(char::is_whitespace) || key.contains('=') {
            return Err(Error::refused(format!(
                "{key:?} is not a {what} name: no spaces, no ="
            )));
        }
    }
    Ok(())
}

fn object_of(pairs: &[(String, String)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect(),
    )
}

/// The `mcp.json` entry `server` makes, refused when a field cannot work.
fn entry_for(server: &NewServer) -> Result<Value, Error> {
    match server {
        NewServer::Stdio {
            command,
            args,
            cwd,
            env,
        } => {
            if command.trim().is_empty() {
                return Err(Error::refused("a stdio server needs a command"));
            }
            check_pairs("environment variable", env)?;
            let mut entry = Map::new();
            entry.insert("command".into(), json!(command.trim()));
            if !args.is_empty() {
                entry.insert("args".into(), json!(args));
            }
            if let Some(cwd) = cwd.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                entry.insert("cwd".into(), json!(cwd));
            }
            if !env.is_empty() {
                entry.insert("env".into(), object_of(env));
            }
            Ok(Value::Object(entry))
        }
        NewServer::Http {
            url,
            headers,
            token,
        } => {
            let url = url.trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err(Error::refused(format!(
                    "{url:?} is not a server URL: it starts with http:// or https://"
                )));
            }
            check_pairs("header", headers)?;
            let mut all = headers.clone();
            if let Some(token) = token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                if all
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                {
                    return Err(Error::refused(
                        "give a token or an Authorization header, not both",
                    ));
                }
                all.push(("Authorization".to_owned(), format!("Bearer {token}")));
            }
            let mut entry = Map::new();
            entry.insert("type".into(), json!("http"));
            entry.insert("url".into(), json!(url));
            if !all.is_empty() {
                entry.insert("headers".into(), object_of(&all));
            }
            Ok(Value::Object(entry))
        }
    }
}

/// Add `server` under `name`: refused for a bad name or field, and for a name `mcp.json` already lists.
pub fn add(env: &Env, name: &str, server: &NewServer) -> Result<(), Error> {
    check_name(name)?;
    let entry = entry_for(server)?;
    edit_mcp_json(env, |root| {
        let servers = servers_of(root)?;
        if servers.contains_key(name) {
            return Err(Error::refused(format!(
                "mcp.json already has a server named {name:?}: remove it first or pick another name"
            )));
        }
        servers.insert(name.to_owned(), entry);
        Ok(())
    })
}

fn servers_of(root: &mut Map<String, Value>) -> Result<&mut Map<String, Value>, Error> {
    root.get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Error::internal("mcp.json lost its mcpServers object"))
}

/// Remove the server `name` from `mcp.json`; the login omp keeps for its URL stays in omp's store. Overlord's own entry is
/// refused.
pub fn remove(env: &Env, name: &str) -> Result<(), Error> {
    if name == OVERLORD_SERVER {
        return Err(Error::refused(format!(
            "{OVERLORD_SERVER:?} is Overlord's own server: it cannot be removed"
        )));
    }
    edit_mcp_json(env, |root| {
        servers_of(root)?
            .remove(name)
            .map(drop)
            .ok_or_else(|| Error::NotFound(format!("mcp.json has no server named {name:?}")))
    })
}

/// Enable or disable the server `name`: a disabled one is kept in `mcp.json` with `enabled: false` and no session
/// mounts it.
pub fn set_enabled(env: &Env, name: &str, enabled: bool) -> Result<(), Error> {
    if name == OVERLORD_SERVER {
        return Err(Error::refused(format!(
            "{OVERLORD_SERVER:?} is Overlord's own server: it cannot be disabled"
        )));
    }
    edit_mcp_json(env, |root| {
        let entry = servers_of(root)?
            .get_mut(name)
            .and_then(Value::as_object_mut)
            .ok_or_else(|| Error::NotFound(format!("mcp.json has no server named {name:?}")))?;
        if enabled {
            entry.remove("enabled");
        } else {
            entry.insert("enabled".into(), Value::Bool(false));
        }
        Ok(())
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn env_in(dir: &Path) -> Env {
        Env::empty()
            .with("HOME", dir.join("home").to_string_lossy())
            .with("OVERLORD_AGENT_DIR", dir.join("agent").to_string_lossy())
            .with("OVERLORD_ROOT", dir.join("root").to_string_lossy())
    }

    fn agent(dir: &Path) -> PathBuf {
        dir.join("agent")
    }

    fn stdio(command: &str) -> NewServer {
        NewServer::Stdio {
            command: command.to_owned(),
            args: vec!["-y".to_owned(), "pkg".to_owned()],
            cwd: Some("/work".to_owned()),
            env: vec![("TOKEN".to_owned(), "s3cret".to_owned())],
        }
    }

    #[test]
    fn a_stdio_server_is_listed_with_its_fields_and_only_the_names_of_its_env() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        add(&env, "docs", &stdio("npx")).unwrap();
        let listed = entries(&agent(dir.path())).unwrap();
        let docs = listed.iter().find(|e| e.name == "docs").unwrap();
        assert_eq!(docs.transport, Transport::Stdio);
        assert_eq!(docs.command.as_deref(), Some("npx"));
        assert_eq!(docs.args, ["-y", "pkg"]);
        assert_eq!(docs.cwd.as_deref(), Some("/work"));
        assert_eq!(docs.env_names, ["TOKEN"]);
        assert!(
            listed
                .iter()
                .any(|e| e.managed && e.name == OVERLORD_SERVER)
        );
    }

    #[test]
    fn an_http_token_becomes_the_authorization_header_a_person_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        add(
            &env,
            "api",
            &NewServer::Http {
                url: "https://example.com/mcp".to_owned(),
                headers: vec![("X-Team".to_owned(), "a".to_owned())],
                token: Some(" tok ".to_owned()),
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(agent(dir.path()).join("mcp.json")).unwrap();
        let root: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            root["mcpServers"]["api"]["headers"]["Authorization"],
            "Bearer tok"
        );
        let api = entries(&agent(dir.path()))
            .unwrap()
            .into_iter()
            .find(|e| e.name == "api")
            .unwrap();
        assert!(api.authorized, "a bearer token needs no login");
        assert_eq!(api.header_names, ["X-Team", "Authorization"]);
    }

    #[test]
    fn a_token_next_to_an_authorization_header_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let err = add(
            &env_in(dir.path()),
            "api",
            &NewServer::Http {
                url: "https://example.com".to_owned(),
                headers: vec![("authorization".to_owned(), "Basic x".to_owned())],
                token: Some("tok".to_owned()),
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("not both"), "{err}");
    }

    #[test]
    fn bad_names_and_fields_are_refused_and_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        for name in ["", "two words", "a,b", OVERLORD_SERVER] {
            assert!(add(&env, name, &stdio("x")).is_err(), "{name:?}");
        }
        assert!(add(&env, "ok", &stdio("  ")).is_err());
        assert!(
            add(
                &env,
                "ok",
                &NewServer::Http {
                    url: "ftp://x".to_owned(),
                    headers: vec![],
                    token: None
                }
            )
            .is_err()
        );
        assert!(
            add(
                &env,
                "ok",
                &NewServer::Stdio {
                    command: "x".to_owned(),
                    args: vec![],
                    cwd: None,
                    env: vec![("A=B".to_owned(), "v".to_owned())]
                }
            )
            .is_err()
        );
        assert!(!agent(dir.path()).join("mcp.json").exists());
    }

    #[test]
    fn a_name_already_listed_is_refused_and_the_entry_kept() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        add(&env, "docs", &stdio("one")).unwrap();
        let err = add(&env, "docs", &stdio("two")).unwrap_err();
        assert!(err.to_string().contains("already"), "{err}");
        let docs = entries(&agent(dir.path()))
            .unwrap()
            .into_iter()
            .find(|e| e.name == "docs")
            .unwrap();
        assert_eq!(docs.command.as_deref(), Some("one"));
    }

    #[test]
    fn removing_a_server_takes_its_entry_out_and_an_unknown_name_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        add(&env, "a", &stdio("x")).unwrap();
        add(&env, "b", &stdio("y")).unwrap();
        remove(&env, "a").unwrap();
        let names: Vec<String> = entries(&agent(dir.path()))
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(!names.contains(&"a".to_owned()) && names.contains(&"b".to_owned()));
        assert!(matches!(remove(&env, "a"), Err(Error::NotFound(_))));
    }

    #[test]
    fn the_overlord_entry_can_be_neither_removed_nor_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        add(&env, "docs", &stdio("x")).unwrap();
        assert!(remove(&env, OVERLORD_SERVER).is_err());
        assert!(set_enabled(&env, OVERLORD_SERVER, false).is_err());
    }

    #[test]
    fn disabling_writes_enabled_false_and_enabling_takes_it_out_again() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        add(&env, "docs", &stdio("x")).unwrap();
        set_enabled(&env, "docs", false).unwrap();
        let state = |dir: &Path| {
            entries(&agent(dir))
                .unwrap()
                .into_iter()
                .find(|e| e.name == "docs")
                .unwrap()
                .enabled
        };
        assert!(!state(dir.path()));
        set_enabled(&env, "docs", true).unwrap();
        assert!(state(dir.path()));
        let text = std::fs::read_to_string(agent(dir.path()).join("mcp.json")).unwrap();
        assert!(!text.contains("enabled"), "{text}");
        assert!(matches!(
            set_enabled(&env, "nope", false),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn entries_of_a_missing_file_are_none_and_of_a_file_that_is_not_json_a_refusal() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(entries(&agent(dir.path())).unwrap(), []);
        std::fs::create_dir_all(agent(dir.path())).unwrap();
        std::fs::write(agent(dir.path()).join("mcp.json"), "{").unwrap();
        assert!(entries(&agent(dir.path())).is_err());
    }
}
