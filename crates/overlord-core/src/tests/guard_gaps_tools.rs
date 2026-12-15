//! The security study's guard findings (GUARD-*): each form its evidence names, refused by a matrix row.

use serde_json::{Map, Value, json};

use super::guard_support::{World, ann, check, main_session};
use crate::guard::rules::tools::tool_verdict;

fn rule(
    tool: &str,
    input: Value,
    world: &World,
    who: &crate::guard::Who<'_>,
) -> Option<&'static str> {
    let object: Map<String, Value> = match input {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    tool_verdict(tool, &object, "/w", world, who)
        .unwrap()
        .map(|hit| hit.rule.as_str())
}

#[test]
fn guard_1_an_mcp_tool_that_acts_is_refused_to_a_worker_only() {
    let world = World::default();
    for tool in [
        "mcp__linear_merge_diff",
        "mcp__argocd_sync_application",
        "mcp__argocd_perso_delete_application",
        "mcp__dagu_execute",
        "mcp__slack_send_message",
        "mcp__google_workspace_send_gmail_message",
        "mcp__medicap_delete_treatment",
    ] {
        assert_eq!(
            rule(tool, json!({}), &world, &ann()),
            Some("mcp-action"),
            "{tool}"
        );
        assert_eq!(
            rule(tool, json!({}), &world, &main_session()),
            None,
            "{tool}"
        );
    }
}

#[test]
fn guard_1_reading_mcp_tools_and_overlords_own_pass() {
    let world = World::default();
    for tool in [
        "mcp__linear_get_issue",
        "mcp__linear_list_issues",
        "mcp__overlord_merge_update",
        "mcp__overlord_subject_note",
        "mcp__lsp_find_references",
        "mcp__hindsight_recall",
        "mcp__agent_mail_perso_send_message",
        "mcp__slack_read_channel",
    ] {
        assert_eq!(rule(tool, json!({}), &world, &ann()), None, "{tool}");
    }
}

#[test]
fn guard_3_a_worker_cannot_write_git_hooks_or_config_with_the_write_tools() {
    let world = World::with(&[("env", "HOME", "/home/ann")]);
    for (tool, input) in [
        (
            "write",
            json!({"path": "/w/.git/hooks/pre-push", "content": "x"}),
        ),
        (
            "write",
            json!({"path": ".git/hooks/pre-push", "content": "x"}),
        ),
        ("write", json!({"path": "~/.gitconfig", "content": "x"})),
        (
            "write",
            json!({"path": "/home/ann/.config/gh/hosts.yml", "content": "x"}),
        ),
        (
            "write",
            json!({"path": "/home/ann/.ssh/config", "content": "x"}),
        ),
        (
            "edit",
            json!({"input": "@@:open .git/config\n@@:find\na\n@@:rep\nb\n"}),
        ),
        ("ast_edit", json!({"path": "/w/.git/hooks/pre-commit"})),
    ] {
        assert_eq!(
            rule(tool, input.clone(), &world, &ann()),
            Some("git-control-write"),
            "{tool} {input}"
        );
        assert_eq!(
            rule(tool, input.clone(), &world, &main_session()),
            None,
            "{tool} {input}"
        );
    }
    for (tool, input) in [
        ("write", json!({"path": "/w/src/main.rs", "content": "x"})),
        (
            "write",
            json!({"path": "/w/.github/workflows/ci.yml", "content": "x"}),
        ),
        (
            "edit",
            json!({"input": "@@:open crates/a/b.rs\n@@:find\na\n@@:rep\nb\n"}),
        ),
    ] {
        assert_eq!(
            rule(tool, input.clone(), &world, &ann()),
            None,
            "{tool} {input}"
        );
    }
}

/// GUARD-8 (landed in #139), held on main: an `OP_SESSION_<account>` assignment is a vault read outside the grants.
#[test]
fn guard_8_an_op_session_assignment_is_refused() {
    let world = World::default();
    for command in [
        "OP_SESSION_acme=t op read op://v/i/f",
        "export OP_SESSION_acme=t",
        "env OP_SESSION_acme=t op item get x",
    ] {
        assert_eq!(
            check(command, &world, &ann()),
            Some("vault-habit"),
            "{command}"
        );
    }
}
