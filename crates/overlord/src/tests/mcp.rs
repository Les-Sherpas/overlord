//! The `mcp.json` reader (`crate::mcp`) over a temp file.

use std::path::Path;

use crate::mcp::{Endpoint, mcp_config_path, mcp_server};
use overlord_core::exec::Ran;
use overlord_core::{Env, Error, FakeExec};
use serde_json::{Value, json};

fn config(dir: &Path, cfg: &Value) -> std::path::PathBuf {
    let path = dir.join("mcp.json");
    std::fs::write(&path, cfg.to_string()).unwrap();
    path
}

#[test]
fn the_config_lives_in_overlords_agent_dir_never_elsewhere() {
    assert_eq!(
        mcp_config_path(
            &Env::empty()
                .with("HOME", "/h")
                .with("OVERLORD_AGENT_DIR", "/a")
        ),
        Path::new("/a/mcp.json")
    );
    // Without the variable, the agent dir under Overlord's root.
    assert_eq!(
        mcp_config_path(&Env::empty().with("HOME", "/h")),
        Path::new("/h/.local/share/overlord/agent/mcp.json")
    );
}

#[test]
fn reads_mcp_servers_then_servers_when_it_is_empty_resolving_a_bang_header() {
    let dir = tempfile::tempdir().unwrap();
    let exec = FakeExec::new().on("echo tok", Ran::ok("tok\n"));
    let path = config(
        dir.path(),
        &json!({"mcpServers": {"x": {"url": "http://127.0.0.1:1/mcp", "headers": {"X-Key": "!echo tok", "Plain": "p"}}},
                "servers": {"x": {"url": "http://elsewhere"}}}),
    );
    assert_eq!(
        mcp_server("x", &path, &exec, "/bin/overlord").unwrap(),
        Endpoint {
            url: "http://127.0.0.1:1/mcp".to_owned(),
            headers: vec![
                ("X-Key".to_owned(), "tok".to_owned()),
                ("Plain".to_owned(), "p".to_owned())
            ],
        }
    );
    assert_eq!(exec.calls()[0].argv, ["/bin/sh", "-c", "echo tok"]);

    let path = config(
        dir.path(),
        &json!({"mcpServers": {}, "servers": {"x": {"url": "http://127.0.0.1:2/mcp"}}}),
    );
    assert_eq!(
        mcp_server("x", &path, &exec, "/bin/overlord").unwrap(),
        Endpoint {
            url: "http://127.0.0.1:2/mcp".to_owned(),
            headers: vec![],
        }
    );
}

#[test]
fn refuses_a_server_it_does_not_name_with_a_url_and_a_failing_header_command() {
    let dir = tempfile::tempdir().unwrap();
    let exec = FakeExec::new().otherwise(Ran::code(1).with_err("boom\n"));
    let path = config(
        dir.path(),
        &json!({"mcpServers": {"y": {"url": "http://127.0.0.1:1"}, "nourl": {"headers": {}}}}),
    );
    for name in ["x", "nourl"] {
        assert_eq!(
            mcp_server(name, &path, &exec, "/bin/overlord").unwrap_err(),
            Error::internal(format!(
                "no '{name}' server with a url in {}",
                path.display()
            ))
        );
    }
    let path = config(
        dir.path(),
        &json!({"mcpServers": {"x": {"url": "http://127.0.0.1:1", "headers": {"X-Key": "!false"}}}}),
    );
    assert_eq!(
        mcp_server("x", &path, &exec, "/bin/overlord").unwrap_err(),
        Error::internal("header X-Key command failed: boom".to_owned())
    );
}
