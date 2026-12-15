//! The Rewind dialog's session tree, built by overlordd. The agent's `get_tree` answers the whole
//! session in one rpc frame, and the agent caps a frame at 1 MiB: a long session (the main session's) gets "RPC
//! response exceeded the transport limit". What the agent has written comes from its session file; what it holds but
//! has not written yet, and its live leaf, from `get_entries` past the file's last entry, a small frame.
//!
//! The answer is flat, depth first, and holds only what the dialog draws: user and assistant messages, each under its
//! nearest drawn ancestor, thinking and pictures dropped, a reply's words and a tool call's arguments cut. Flat, since
//! the API pretty-prints its JSON: a nested chain of hundreds of messages indents quadratically. The leaf is the drawn
//! message it hangs from.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_core::json::{is_js_space, slice_utf16};
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use super::http::ApiError;
use crate::date_parse::date_parse;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::Backend;
use crate::session_files::cursor::{Cursor, read_session};

/// UTF-16 units a reply's words keep: the dialog draws a message's first line, cut at 120.
const REPLY_CUT: usize = 2000;
/// UTF-16 units a tool call's string argument keeps: the dialog draws its first line, cut at 200.
const ARG_CUT: usize = 400;

/// A session file's entry, as far as a tree reads it (TS `zEntry`): the rest is dropped unread.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEntry {
    pub id: String,
    pub kind: String,
    pub parent_id: Option<String>,
    pub timestamp: Option<String>,
    pub target_id: Option<String>,
    pub label: Option<String>,
    pub message: Option<Value>,
}

/// A key zod's `z.string().optional()` reads: absent is `Ok(None)`, a string `Ok(Some)`, anything else `Err`.
fn opt_str(e: &Map<String, Value>, key: &str) -> Result<Option<String>, ()> {
    match e.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(()),
    }
}

/// The entry when it fits `zEntry`; `None` otherwise.
pub fn entry_of(e: &Map<String, Value>) -> Option<SessionEntry> {
    let id = e.get("id")?.as_str()?.to_owned();
    let kind = e.get("type")?.as_str()?.to_owned();
    let parent_id = match e.get("parentId") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return None,
    };
    Some(SessionEntry {
        id,
        kind,
        parent_id,
        timestamp: opt_str(e, "timestamp").ok()?,
        target_id: opt_str(e, "targetId").ok()?,
        label: opt_str(e, "label").ok()?,
        message: e.get("message").cloned(),
    })
}

/// The role of a drawn message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum DrawnRole {
    User,
    Assistant,
}

/// A block a line can draw: words, or a tool call with its string arguments cut.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(tag = "type")]
pub enum DrawnBlock {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "toolCall")]
    ToolCall {
        arguments: Map<String, Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(nullable = false)]
        id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(nullable = false)]
        name: Option<String>,
    },
}

/// A drawn message's content: its words, or its drawable blocks.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(untagged)]
pub enum DrawnContent {
    Text(String),
    Blocks(Vec<DrawnBlock>),
}

/// A drawn message: its role, its agent timestamp, and its content cut to what a line needs.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Drawn {
    pub content: DrawnContent,
    pub role: DrawnRole,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub timestamp: Option<u64>,
}

/// One drawn message: its entry id (what `navigate_tree` takes), its nearest drawn ancestor's, its label.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TreeNode {
    pub id: String,
    pub message: Drawn,
    #[serde(rename = "parentId")]
    #[schema(required = true)]
    pub parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub label: Option<String>,
}

/// The drawn messages, depth first (a parent before its children, siblings oldest first), and the leaf.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SessionTree {
    #[serde(rename = "leafId")]
    #[schema(required = true)]
    pub leaf_id: Option<String>,
    pub nodes: Vec<TreeNode>,
}

/// The entries the session file holds, in order, its header aside; none when the agent has not written the file yet.
pub fn written_entries(path: &Path) -> Result<Vec<SessionEntry>, Error> {
    let mut out = Vec::new();
    let mut at = Cursor::default();
    loop {
        let Some(read) = read_session(path, Some(&at)) else {
            return Ok(out);
        };
        if let Some(reset) = read.reset {
            return Err(Error::refused(format!(
                "the session file was rewritten while it was read ({reset}): try again"
            )));
        }
        out.extend(
            read.entries
                .iter()
                .filter_map(|r| entry_of(&r.entry))
                .filter(|e| e.kind != "session"),
        );
        if read.next.offset == at.offset {
            return Ok(out);
        }
        at = read.next;
    }
}

fn cut(assistant: bool, text: &str) -> String {
    if assistant {
        slice_utf16(text, REPLY_CUT).to_owned()
    } else {
        text.to_owned()
    }
}

/// A block a line can draw from: words, or a tool call with its string arguments cut; none for anything else.
fn block_of(assistant: bool, raw: &Value) -> Option<DrawnBlock> {
    let b = raw.as_object()?;
    let kind = b.get("type")?.as_str()?;
    let text = opt_str(b, "text").ok()?;
    let id = opt_str(b, "id").ok()?;
    let name = opt_str(b, "name").ok()?;
    let arguments = match b.get("arguments") {
        None => None,
        Some(Value::Object(args)) => Some(args),
        Some(_) => return None,
    };
    match (kind, text) {
        ("text", Some(text)) => Some(DrawnBlock::Text {
            text: cut(assistant, &text),
        }),
        ("toolCall", _) => {
            let arguments: Map<String, Value> = arguments
                .into_iter()
                .flatten()
                .filter_map(|(key, v)| {
                    let s = v.as_str()?.trim_start_matches(is_js_space);
                    Some((key.clone(), Value::from(slice_utf16(s, ARG_CUT))))
                })
                .collect();
            Some(DrawnBlock::ToolCall {
                arguments,
                id,
                name,
            })
        }
        _ => None,
    }
}

/// The role a drawn message has: a user's or an assistant's; `None` for any other.
fn role_of(role: &str) -> Option<DrawnRole> {
    match role {
        "user" => Some(DrawnRole::User),
        "assistant" => Some(DrawnRole::Assistant),
        _ => None,
    }
}

/// A message's content as a line draws it: its words cut, or its drawable blocks; `None` when nothing is left to show.
fn content_of(assistant: bool, content: &Value) -> Option<DrawnContent> {
    match content {
        Value::String(s) => {
            let text = cut(assistant, s);
            (!text.is_empty()).then_some(DrawnContent::Text(text))
        }
        Value::Array(blocks) => {
            let drawn: Vec<DrawnBlock> = blocks
                .iter()
                .filter_map(|b| block_of(assistant, b))
                .collect();
            (!drawn.is_empty()).then_some(DrawnContent::Blocks(drawn))
        }
        _ => None,
    }
}

/// The entry as the dialog draws it: a user's or an assistant's message with something to show; `None` otherwise.
fn drawn_of(e: &SessionEntry) -> Option<Drawn> {
    if e.kind != "message" {
        return None;
    }
    let m = e.message.as_ref()?.as_object()?;
    let role = role_of(m.get("role")?.as_str()?)?;
    let timestamp = match m.get("timestamp") {
        None => None,
        Some(Value::Number(n)) => Some(n.as_u64()?),
        Some(_) => return None,
    };
    let content = content_of(role == DrawnRole::Assistant, m.get("content")?)?;
    Some(Drawn {
        content,
        role,
        timestamp,
    })
}

/// `Date.parse(timestamp) || 0`, in seconds: an order, not a time.
fn at(e: &SessionEntry) -> f64 {
    e.timestamp.as_deref().and_then(date_parse).unwrap_or(0.0)
}

/// The drawn messages of `entries` (the agent's journal order), depth first, as the agent builds its tree: a child
/// under its parent, children oldest first, an entry whose parent is missing a root, the last label set on an entry its
/// label. An undrawn entry gives its place to its children; each node's `parentId` is its nearest drawn ancestor.
/// Walked with a stack, never recursion: a long session is a deep chain.
pub fn drawn_tree(entries: Vec<SessionEntry>, leaf: Option<String>) -> SessionTree {
    // A JS `Map`: a repeated id keeps its first place and takes its last value.
    let mut order: Vec<String> = Vec::new();
    let mut by_id: HashMap<String, SessionEntry> = HashMap::new();
    let mut labels: HashMap<String, String> = HashMap::new();
    for e in entries {
        if e.kind == "label"
            && let Some(target) = &e.target_id
        {
            match e.label.as_deref() {
                Some(label) if !label.is_empty() => {
                    labels.insert(target.clone(), label.to_owned());
                }
                _ => {
                    labels.remove(target);
                }
            }
        }
        if !by_id.contains_key(&e.id) {
            order.push(e.id.clone());
        }
        by_id.insert(e.id.clone(), e);
    }
    let entries: Vec<&SessionEntry> = order.iter().filter_map(|id| by_id.get(id)).collect();
    let mut children: HashMap<&str, Vec<&SessionEntry>> = HashMap::new();
    let mut roots: Vec<&SessionEntry> = Vec::new();
    for &e in &entries {
        match e.parent_id.as_deref() {
            Some(parent) if parent != e.id && by_id.contains_key(parent) => {
                children.entry(parent).or_default().push(e);
            }
            _ => roots.push(e),
        }
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| at(a).total_cmp(&at(b)));
    }
    let mut drawn: HashMap<&str, Drawn> = entries
        .iter()
        .filter_map(|e| drawn_of(e).map(|d| (e.id.as_str(), d)))
        .collect();
    let drawn_ids: HashSet<String> = drawn.keys().map(|&id| id.to_owned()).collect();
    let mut nodes = Vec::new();
    let mut stack: Vec<(&SessionEntry, Option<String>)> =
        roots.iter().rev().map(|&e| (e, None)).collect();
    while let Some((e, mut parent)) = stack.pop() {
        if let Some(message) = drawn.remove(e.id.as_str()) {
            nodes.push(TreeNode {
                id: e.id.clone(),
                message,
                parent_id: parent,
                label: labels.get(&e.id).cloned(),
            });
            parent = Some(e.id.clone());
        }
        if let Some(kids) = children.get(e.id.as_str()) {
            stack.extend(kids.iter().rev().map(|&c| (c, parent.clone())));
        }
    }
    SessionTree {
        leaf_id: drawn_leaf(leaf, &by_id, &drawn_ids),
        nodes,
    }
}

/// `leaf`, or its nearest ancestor that is drawn; the walk stops at a root, and at an id it has already passed (a
/// parent cycle), which it returns as it is.
fn drawn_leaf(
    leaf: Option<String>,
    by_id: &HashMap<String, SessionEntry>,
    drawn_ids: &HashSet<String>,
) -> Option<String> {
    let mut seen = HashSet::new();
    let mut leaf_id = leaf;
    while let Some(id) = leaf_id.take() {
        if drawn_ids.contains(&id) || seen.contains(&id) {
            leaf_id = Some(id);
            break;
        }
        leaf_id = by_id.get(&id).and_then(|e| e.parent_id.clone());
        seen.insert(id);
    }
    leaf_id
}

/// How zod names a value's type in `received …`.
fn received(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

/// `get_entries`'s answer as TS's `zLive` parses it: its entries and its leaf, or the `ZodError`'s words.
fn live_of(live: &Value) -> Result<(&[Value], Option<String>), ApiError> {
    let Some(o) = live.as_object() else {
        return Err(ApiError::Invalid(format!(
            "✖ Invalid input: expected object, received {}",
            received(Some(live))
        )));
    };
    let mut issues = Vec::new();
    let entries = o.get("entries").and_then(Value::as_array);
    if entries.is_none() {
        issues.push(format!(
            "✖ Invalid input: expected array, received {}\n  → at entries",
            received(o.get("entries"))
        ));
    }
    let leaf = match o.get("leafId") {
        Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        other => {
            issues.push(format!(
                "✖ Invalid input: expected string, received {}\n  → at leafId",
                received(other)
            ));
            None
        }
    };
    match entries {
        Some(entries) if issues.is_empty() => Ok((entries.as_slice(), leaf)),
        _ => Err(ApiError::Invalid(issues.join("\n"))),
    }
}

/// Where the agent's conversation is now, as only the live agent knows it: a rewind moves its leaf without writing a
/// line, so the file alone names the branch it was on before.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveBranch {
    /// The live leaf; `None` when the conversation was rewound before its first message.
    pub leaf: Option<String>,
    /// The id and parent of each entry the agent holds past the file's end: the leaf may be one of them.
    pub held: Vec<(String, Option<String>)>,
}

/// The live leaf of session `name`, with the entries held past entry `since` of its file; `None` when the agent does
/// not answer (a stopped session), so the file's own last leaf stands.
pub async fn live_branch(
    rpc: &dyn Backend,
    name: &str,
    since: Option<String>,
) -> Option<LiveBranch> {
    let live = rpc
        .command(name, &AgentCommand::GetEntries { since })
        .await
        .ok()?;
    let (held, leaf) = live_of(&live).ok()?;
    let held = held
        .iter()
        .filter_map(|raw| raw.as_object().and_then(entry_of))
        .map(|e| (e.id, e.parent_id))
        .collect();
    Some(LiveBranch { leaf, held })
}

/// The session's drawn session tree: its file read here, the rest and the live leaf from the agent past the file's end.
pub async fn rewind_tree(rpc: &dyn Backend, name: &str) -> Result<SessionTree, ApiError> {
    let session = rpc.status(name).await?.status.and_then(|s| s.session);
    let mut written = match session {
        None => Vec::new(),
        Some(path) => {
            let path = PathBuf::from(path);
            tokio::task::spawn_blocking(move || written_entries(&path))
                .await
                .map_err(Error::internal)??
        }
    };
    let since = written.last().map(|e| e.id.clone());
    let live = rpc
        .command(name, &AgentCommand::GetEntries { since })
        .await?;
    let (held, leaf) = live_of(&live)?;
    written.extend(
        held.iter()
            .filter_map(|raw| raw.as_object().and_then(entry_of)),
    );
    Ok(drawn_tree(written, leaf))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use serde_json::json;

    use super::*;

    fn entry(v: &Value) -> SessionEntry {
        entry_of(v.as_object().unwrap()).unwrap()
    }

    #[test]
    fn an_undrawn_entry_gives_its_place_to_its_children_and_the_leaf_climbs_to_a_drawn_one() {
        let entries = vec![
            entry(&json!({"id": "u", "type": "message", "parentId": null,
                "message": {"role": "user", "content": "hi"}})),
            entry(&json!({"id": "r", "type": "message", "parentId": "u",
                "message": {"role": "toolResult", "content": "x"}})),
            entry(&json!({"id": "a", "type": "message", "parentId": "r",
                "message": {"role": "assistant", "timestamp": 5,
                    "content": [{"type": "thinking", "thinking": "t"}, {"type": "text", "text": "yo"}]}})),
            entry(&json!({"id": "m", "type": "model_usage", "parentId": "a"})),
        ];
        let tree = drawn_tree(entries, Some("m".into()));
        assert_eq!(
            serde_json::to_value(&tree).unwrap(),
            json!({"leafId": "a", "nodes": [
                {"id": "u", "message": {"content": "hi", "role": "user"}, "parentId": null},
                {"id": "a", "message": {"content": [{"text": "yo", "type": "text"}], "role": "assistant",
                    "timestamp": 5}, "parentId": "u"},
            ]})
        );
    }

    #[test]
    fn a_message_with_nothing_to_show_or_a_timestamp_that_is_no_number_is_not_drawn() {
        let message = |id: &str, parent: &str, message: Value| {
            entry(&json!({"id": id, "type": "message", "parentId": parent, "message": message}))
        };
        let entries = vec![
            entry(
                &json!({"id": "u", "type": "message", "message": {"role": "user", "content": "q"}}),
            ),
            message("e", "u", json!({"role": "assistant", "content": ""})),
            message(
                "i",
                "e",
                json!({"role": "assistant", "content": [{"type": "image", "data": "x"}]}),
            ),
            message(
                "t",
                "i",
                json!({"role": "assistant", "timestamp": "x", "content": "late"}),
            ),
            message("n", "t", json!({"role": "assistant"})),
            message("a", "n", json!({"role": "assistant", "content": "ok"})),
        ];
        let tree = drawn_tree(entries, Some("a".into()));
        assert_eq!(
            serde_json::to_value(&tree).unwrap(),
            json!({"leafId": "a", "nodes": [
                {"id": "u", "message": {"content": "q", "role": "user"}, "parentId": null},
                {"id": "a", "message": {"content": "ok", "role": "assistant"}, "parentId": "u"},
            ]})
        );
    }

    #[test]
    fn an_entry_whose_parent_or_timestamp_is_no_string_does_not_fit() {
        let fits = |v: Value| entry_of(v.as_object().unwrap()).is_some();
        assert!(fits(
            json!({"id": "a", "type": "message", "parentId": "u", "timestamp": "2026-01-01T00:00:00Z"})
        ));
        assert!(fits(
            json!({"id": "a", "type": "message", "parentId": null})
        ));
        assert!(!fits(json!({"id": "a", "type": "message", "parentId": 3})));
        assert!(!fits(json!({"id": "a", "type": "message", "timestamp": 3})));
    }

    #[test]
    fn a_label_cleared_is_gone_and_a_cycle_ends_the_leaf_walk() {
        let entries = vec![
            entry(
                &json!({"id": "u", "type": "message", "message": {"role": "user", "content": "q"}}),
            ),
            entry(&json!({"id": "l1", "type": "label", "targetId": "u", "label": "one"})),
            entry(&json!({"id": "l2", "type": "label", "targetId": "u", "label": ""})),
            entry(&json!({"id": "x", "type": "custom", "parentId": "y"})),
            entry(&json!({"id": "y", "type": "custom", "parentId": "x"})),
        ];
        let tree = drawn_tree(entries, Some("x".into()));
        assert_eq!(tree.leaf_id.as_deref(), Some("x"));
        assert_eq!(tree.nodes.len(), 1);
        assert_eq!(tree.nodes[0].label, None);
    }

    #[test]
    fn a_tool_call_keeps_its_string_arguments_trimmed_and_cut() {
        let long = format!("  {}", "z".repeat(500));
        let block = block_of(
            true,
            &json!({"type": "toolCall", "id": "c", "name": "bash",
                "arguments": {"command": long, "n": 3}}),
        )
        .unwrap();
        let block = serde_json::to_value(block).unwrap();
        assert_eq!(block["arguments"]["command"].as_str().unwrap().len(), 400);
        assert_eq!(block["arguments"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn a_live_answer_without_entries_is_a_zod_error() {
        let e = live_of(&json!({"leafId": 3})).unwrap_err();
        assert_eq!(
            e.message(),
            "✖ Invalid input: expected array, received undefined\n  → at entries\n✖ Invalid input: expected string, received number\n  → at leafId"
        );
    }
}
