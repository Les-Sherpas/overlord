//! Session tools, as the agent (omp or Overlord's own) calls them or as they are typed into bash.
//!
//! A `github` tool's `pr_push` or `pr_create` passes once its protected-branch check does. A tool input's object keys
//! are a `serde_json::Map` in insertion order, an integer-like key included.

use serde_json::{Map, Value};

use crate::guard::{Hit, Probe, ProbeError, Rule, Who};
use crate::json::js_trim;

use super::channels::{host_barred, host_files, names_host_file};
use super::git::github_slug;
use super::http::protected_set;
use super::writes::{controls_git, outside_main};

/// MCP servers (the `<server>` of `mcp__<server>_<tool>`) whose tools every session may call: overlord's own verbs
/// (their access is the role's), code intelligence, memory and agent mail.
const OPEN_MCP_SERVERS: [&str; 5] = [
    "overlord",
    "lsp",
    "hindsight",
    "agent_mail",
    "agent_mail_perso",
];

/// The words of an MCP tool's name that make it act outside the ticket's work.
const MCP_ACTION_WORDS: [&str; 32] = [
    "merge",
    "deploy",
    "sync",
    "execute",
    "exec",
    "send",
    "delete",
    "remove",
    "destroy",
    "publish",
    "approve",
    "apply",
    "run",
    "start",
    "stop",
    "restart",
    "kill",
    "revoke",
    "transfer",
    "force",
    "release",
    "dispatch",
    "enqueue",
    "schedule",
    "submit",
    "invoke",
    "call",
    "promote",
    "rollback",
    "uninstall",
    "actuate",
    "write",
];

/// Whether the MCP tool `tool` (`mcp__<server>_<tool>`) is one a non-main session may not call: not of an
/// [`OPEN_MCP_SERVERS`] server, and a word of its name is one of [`MCP_ACTION_WORDS`].
pub(crate) fn mcp_acts(tool: &str) -> bool {
    let Some(rest) = tool.strip_prefix("mcp__") else {
        return false;
    };
    if OPEN_MCP_SERVERS.iter().any(|server| {
        rest.strip_prefix(server)
            .is_some_and(|r| r.starts_with('_'))
    }) {
        return false;
    }
    rest.split('_').any(|word| MCP_ACTION_WORDS.contains(&word))
}

/// The session tools the rules read when typed as bash commands, each with the fields its bare operands bind to:
/// omp's tool-command CLI binds a tool's required scalar fields in schema order. An `mcp__*` command binds none.
pub(crate) const TOOL_COMMANDS: [(&str, &[&str]); 4] = [
    ("ast_edit", &[]),
    ("edit", &["input"]),
    ("github", &["op"]),
    ("write", &["path", "content"]),
];

/// A tool command's input as omp's tool-command CLI builds it from argv: `--flag value` and `--flag=value` (dashes
/// read as underscores), a bare `--flag` as true and `--no-flag` as false, `-j`/`--json` objects merged, then the
/// operands bound in order to `positional`.
pub fn tool_input(args: &[String], positional: &[&str]) -> Map<String, Value> {
    let mut input = Map::new();
    let mut operands: Vec<String> = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            operands.extend(args.iter().skip(i + 1).cloned());
            break;
        }
        if a == "-j" || a == "--json" {
            i += 1;
            if let Some(parsed) = json_object(args.get(i).map_or("", String::as_str)) {
                for (key, value) in parsed {
                    input.insert(key, value);
                }
            }
        } else if let Some(flag) = a.strip_prefix("--").filter(|f| !f.is_empty()) {
            let (name, value) = match flag.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (flag, None),
            };
            let name = name.replace('-', "_");
            let next = args.get(i + 1);
            if let Some(value) = value {
                input.insert(name, Value::String(value.to_owned()));
            } else if let Some(negated) = name.strip_prefix("no_") {
                input.insert(negated.to_owned(), Value::Bool(false));
            } else if let Some(next) = next.filter(|n| !n.starts_with('-')) {
                input.insert(name, Value::String(next.clone()));
                i += 1;
            } else {
                input.insert(name, Value::Bool(true));
            }
        } else {
            operands.push(a.clone());
        }
        i += 1;
    }
    for (name, value) in positional.iter().zip(operands) {
        if !input.contains_key(*name) {
            input.insert((*name).to_owned(), Value::String(value));
        }
    }
    input
}

fn json_object(text: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// The rules on one tool call, whether the agent's own call or the tool typed as a command in bash: `github`
/// `pr_push` to a protected branch, and a file of the session host named by `path`.
pub fn tool_verdict(
    tool: &str,
    input: &Map<String, Value>,
    cwd: &str,
    probe: &dyn Probe,
    who: &Who<'_>,
) -> Result<Option<Hit>, ProbeError> {
    if probe.rule_applies(Rule::McpAction) && outside_main(who) && mcp_acts(tool) {
        return Ok(Some(Hit {
            rule: Rule::McpAction,
            matched: tool.to_owned(),
            in_text: false,
        }));
    }
    if probe.rule_applies(Rule::GitControlWrite)
        && outside_main(who)
        && let Some(refused) = git_control_write(tool, input, cwd, probe)?
    {
        return Ok(Some(refused));
    }
    let op = input.get("op").and_then(Value::as_str);
    if probe.rule_applies(Rule::GitPushProtected)
        && tool == "github"
        && (op == Some("pr_push") || op == Some("pr_create"))
    {
        return protected_pr_push(op == Some("pr_push"), input, cwd, probe);
    }
    host_path_reach(tool, input, cwd, probe, who)
}

/// A `write`, `edit` or `ast_edit` naming a path that controls git (hooks, config), for a session outside main.
fn git_control_write(
    tool: &str,
    input: &Map<String, Value>,
    cwd: &str,
    probe: &dyn Probe,
) -> Result<Option<Hit>, ProbeError> {
    if !matches!(tool, "write" | "edit" | "ast_edit") {
        return Ok(None);
    }
    let opened = input
        .get("input")
        .and_then(Value::as_str)
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| line.strip_prefix("@@:open "));
    let given = input
        .get("path")
        .and_then(Value::as_str)
        .into_iter()
        .flat_map(|p| p.split(';'));
    for named in given.chain(opened).map(js_trim) {
        if controls_git(named, cwd, probe)? {
            return Ok(Some(Hit {
                rule: Rule::GitControlWrite,
                matched: format!("{tool} {named}"),
                in_text: false,
            }));
        }
    }
    Ok(None)
}

/// A `github` `pr_push` or `pr_create`: refused for a push to a protected branch. A `pr_create` passes, but its
/// probes still run, so a probe that fails stops the check as for a push.
fn protected_pr_push(
    pushes: bool,
    input: &Map<String, Value>,
    cwd: &str,
    probe: &dyn Probe,
) -> Result<Option<Hit>, ProbeError> {
    let present = |key: &str| input.get(key).filter(|v| !v.is_null());
    let branch = match present("branch").or_else(|| present("head")) {
        Some(Value::String(named)) => Some(named.clone()),
        _ => probe.branch(cwd)?,
    };
    let protected_branch = match &branch {
        Some(branch) => {
            let repo = probe
                .config(cwd, "remote.origin.url")?
                .and_then(|url| github_slug(&url));
            protected_set(probe, cwd, repo.as_deref())?.contains(branch)
        }
        None => false,
    };
    if pushes
        && protected_branch
        && let Some(branch) = branch
    {
        return Ok(Some(Hit {
            rule: Rule::GitPushProtected,
            matched: format!("github pr_push {branch}"),
            in_text: false,
        }));
    }
    Ok(None)
}

/// A tool whose `path` names a file of the session host, for a session barred from them.
fn host_path_reach(
    tool: &str,
    input: &Map<String, Value>,
    cwd: &str,
    probe: &dyn Probe,
    who: &Who<'_>,
) -> Result<Option<Hit>, ProbeError> {
    if probe.rule_applies(Rule::SessionHostReach)
        && let Some(Value::String(path)) = input.get("path")
        && !tool.starts_with("mcp__")
    {
        let files = host_files(probe)?;
        let named = path
            .split(';')
            .find(|p| names_host_file(js_trim(p), cwd, &files));
        if let Some(named) = named
            && host_barred(who)
        {
            return Ok(Some(Hit {
                rule: Rule::SessionHostReach,
                matched: format!("{tool} {named}"),
                in_text: false,
            }));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::super::context::testing::Host;
    use super::{tool_input, tool_verdict};
    use crate::guard::{Rule, Standing, Who};

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn input(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    // TS toolInput(["a", "--no-x", "b"], ["path", "content"]) → {x: false, path: "a", content: "b"};
    // toolInput(["--path", "a", "b"], ["path", "content"]) → {path: "a"}: "b" binds to `path` by its index, set.
    #[test]
    fn builds_a_tool_input_as_omp_does() {
        let got = tool_input(&v(&["a", "--no-x", "b"]), &["path", "content"]);
        assert_eq!(got.keys().collect::<Vec<_>>(), ["x", "path", "content"]);
        assert_eq!(
            Value::Object(got),
            json!({"x": false, "path": "a", "content": "b"})
        );
        assert_eq!(
            Value::Object(tool_input(&v(&["--path", "a", "b"]), &["path", "content"])),
            json!({"path": "a"})
        );
        // toolInput(["--dry-run", "--op=pr_push", "-j", '{"a":1,"op":"x"}', "--", "--y"], ["op"])
        //   → {dry_run: true, op: "x", a: 1}: `--` operands bind, `op` already set.
        let got = tool_input(
            &v(&[
                "--dry-run",
                "--op=pr_push",
                "-j",
                r#"{"a":1,"op":"x"}"#,
                "--",
                "--y",
            ]),
            &["op"],
        );
        assert_eq!(got.keys().collect::<Vec<_>>(), ["dry_run", "op", "a"]);
        assert_eq!(
            Value::Object(got),
            json!({"dry_run": true, "op": "x", "a": 1})
        );
        // toolInput(["--flag", "-x", "--json", "[1]"], []) → {flag: true}: an array is no object.
        assert_eq!(
            Value::Object(tool_input(&v(&["--flag", "-x", "--json", "[1]"]), &[])),
            json!({"flag": true})
        );
    }

    #[test]
    fn reads_a_tool_s_operands_past_a_double_dash() {
        let args: Vec<String> = ["--", "/p", "x"].iter().map(|a| (*a).to_owned()).collect();
        assert_eq!(
            Value::Object(tool_input(&args, &["path", "content"])),
            json!({"path": "/p", "content": "x"})
        );
    }

    #[test]
    fn a_tool_refusal_is_never_text() {
        let ann = Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)));
        let refused = tool_verdict(
            "read",
            &input(json!({"path": "/home/ann/.local/state/overlord/api-token"})),
            "/w",
            &Host,
            &ann,
        );
        assert_eq!(
            refused,
            Ok(Some(crate::guard::Hit {
                rule: Rule::SessionHostReach,
                matched: "read /home/ann/.local/state/overlord/api-token".to_owned(),
                in_text: false,
            }))
        );
    }

    #[test]
    fn judges_a_tool_call() {
        let ann = Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)));
        let verdict = |tool: &str, value: Value| {
            tool_verdict(tool, &input(value), "/w", &Host, &ann)
                .ok()
                .flatten()
                .map(|hit| (hit.rule, hit.matched))
        };
        assert_eq!(
            verdict("github", json!({"op": "pr_push", "branch": "main"})),
            Some((Rule::GitPushProtected, "github pr_push main".to_owned()))
        );
        assert_eq!(
            verdict("github", json!({"op": "pr_create", "branch": "feat"})),
            None
        );
        assert_eq!(
            verdict("github", json!({"op": "pr_create", "branch": "main"})),
            None
        );
        // No branch named: the checkout's, `feat`.
        assert_eq!(verdict("github", json!({"op": "pr_push"})), None);
        assert_eq!(
            verdict(
                "github",
                json!({"op": "pr_push", "branch": null, "head": "master"})
            ),
            Some((Rule::GitPushProtected, "github pr_push master".to_owned()))
        );
        assert_eq!(
            verdict(
                "read",
                json!({"path": "a.txt; ~/x ;.local/state/overlord/api-token"})
            ),
            Some((
                Rule::SessionHostReach,
                "read .local/state/overlord/api-token".to_owned()
            ))
        );
        assert_eq!(
            verdict(
                "read",
                json!({"path": "/home/ann/.local/state/overlord/x/../session-host.sock"})
            ),
            Some((
                Rule::SessionHostReach,
                "read /home/ann/.local/state/overlord/x/../session-host.sock".to_owned()
            ))
        );
        assert_eq!(
            verdict(
                "mcp__x",
                json!({"path": "/home/ann/.local/state/overlord/api-token"})
            ),
            None
        );
        let main_session = Who::new(Some("Lea"), Some(Standing::new(Some("lead"), true)));
        assert_eq!(
            tool_verdict(
                "read",
                &input(json!({"path": "/home/ann/.local/state/overlord/api-token"})),
                "/w",
                &Host,
                &main_session
            ),
            Ok(None)
        );
    }

    // `edit {path, …}` and `write {path, content}` carry their file in a top-level `path`, so the host-file rule reads
    // them as it reads `read`.
    #[test]
    fn judges_an_edit_or_write_by_its_path() {
        let ann = Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)));
        let lea = Who::new(Some("Lea"), Some(Standing::new(Some("lead"), true)));
        let verdict = |who: &Who<'_>, tool: &str, value: &Value| {
            tool_verdict(tool, &input(value.clone()), "/w", &Host, who)
                .ok()
                .flatten()
                .map(|hit| (hit.rule, hit.matched))
        };
        let edit = |path: &str| json!({"path": path, "old_string": "a", "new_string": "b"});
        let write = |path: &str| json!({"path": path, "content": "x"});
        for path in [
            "/home/ann/.local/state/overlord/api-token",
            "/home/ann/.local/state/overlord/session-host.sock",
        ] {
            for (tool, value) in [("edit", edit(path)), ("write", write(path))] {
                assert_eq!(
                    verdict(&ann, tool, &value),
                    Some((Rule::SessionHostReach, format!("{tool} {path}"))),
                    "{tool} {path}"
                );
                assert_eq!(verdict(&lea, tool, &value), None, "{tool} {path}");
            }
        }
        assert_eq!(verdict(&ann, "edit", &edit("/w/src/lib.rs")), None);
        assert_eq!(verdict(&ann, "write", &write("notes.txt")), None);
    }
}
