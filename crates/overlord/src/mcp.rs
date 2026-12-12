//! One MCP HTTP server's url and headers from `<agent dir>/mcp.json` ([`mcp_server`]), which the Hindsight bank client
//! reads: the daemon calls Hindsight outside any session. A `!cmd` header is resolved when the server is read, by
//! [`crate::secrets::command_value`]. omp is the MCP client of every session and one-shot (`omp -p`).

use std::path::{Path, PathBuf};

use overlord_core::{Env, Error, Exec};
use serde_json::{Map, Value};

use crate::secrets::{COMMAND_TIMEOUT, command_value};

/// `mcp.json` in Overlord's agent dir (`<agent dir>/mcp.json`).
pub fn mcp_config_path(env: &Env) -> PathBuf {
    overlord_core::version::agent_dir(env).join("mcp.json")
}

/// One server's url and headers, `!cmd` values resolved, in the config's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

fn is_empty(record: Option<&Map<String, Value>>) -> bool {
    record.is_none_or(Map::is_empty)
}

/// One server out of the config at `path`: `mcpServers` wins unless it is empty, then `servers`. A server without a
/// string `url`, or with a header that is not a string, is no server. A `!cmd` header runs with `OVERLORD_EXE` set to
/// `overlord_exe`, as omp runs it.
pub fn mcp_server(
    name: &str,
    path: &Path,
    exec: &dyn Exec,
    overlord_exe: &str,
) -> Result<Endpoint, Error> {
    let shown = path.display();
    let text =
        std::fs::read_to_string(path).map_err(|e| Error::internal(format!("{shown}: {e}")))?;
    let cfg: Value =
        serde_json::from_str(&text).map_err(|e| Error::internal(format!("{shown}: {e}")))?;
    let record = |key: &str| -> Result<Option<&Map<String, Value>>, Error> {
        match cfg.get(key) {
            None => Ok(None),
            Some(Value::Object(map)) => Ok(Some(map)),
            Some(_) => Err(Error::internal(format!(
                "{shown}: {key}: expected an object"
            ))),
        }
    };
    let main = record("mcpServers")?;
    let servers = if is_empty(main) {
        record("servers")?
    } else {
        main
    };
    let missing = || Error::internal(format!("no '{name}' server with a url in {shown}"));
    let Some(Value::Object(server)) = servers.and_then(|s| s.get(name)) else {
        return Err(missing());
    };
    let Some(Value::String(url)) = server.get("url") else {
        return Err(missing());
    };
    let raw_headers: Vec<(&String, &str)> = match server.get("headers") {
        None => Vec::new(),
        Some(Value::Object(map)) => {
            let mut out = Vec::with_capacity(map.len());
            for (header, value) in map {
                let Value::String(value) = value else {
                    return Err(missing());
                };
                out.push((header, value.as_str()));
            }
            out
        }
        Some(_) => return Err(missing()),
    };
    let mut headers = Vec::with_capacity(raw_headers.len());
    for (header, value) in raw_headers {
        // The reader refuses with `Skipped` (a failing command); an MCP header failing is a transport error.
        let resolved = command_value(
            exec,
            value,
            &format!("header {header}"),
            overlord_exe,
            COMMAND_TIMEOUT,
        )
        .map_err(|e| Error::internal(e.message().to_owned()))?;
        headers.push((header.clone(), resolved));
    }
    Ok(Endpoint {
        url: url.clone(),
        headers,
    })
}
