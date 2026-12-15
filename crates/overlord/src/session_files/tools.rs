//! The tool calls a session's tail holds, as omp writes them: an assistant message's `toolCall` parts (`id`, `name`,
//! `arguments`) and the `toolResult` message that answers each (`toolCallId`, `content`, `isError`). A call with no
//! result yet is in flight. The supervisor's stagnation check reads them (`supervisor::stagnation`): what a working
//! session is running, since when, and what the same command did before.

use std::collections::HashMap;
use std::path::Path;

use serde_json::{Map, Value};

use super::entry::{as_entry, content_of, entry_ts, message_of, tail_lines};

/// One tool call of the tail, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Map<String, Value>,
    /// Epoch seconds of the assistant message that made it.
    pub started: f64,
    /// Its answer; `None` while it runs.
    pub result: Option<ToolResult>,
}

/// What a tool call answered.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub ts: f64,
    /// Its text parts, joined by newlines.
    pub text: String,
    pub is_error: bool,
}

impl ToolCall {
    /// A string argument, when it has one.
    pub fn arg(&self, name: &str) -> Option<&str> {
        self.args.get(name).and_then(Value::as_str)
    }
}

fn text_of(message: &Map<String, Value>) -> String {
    content_of(message)
        .into_iter()
        .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every tool call the tail holds, oldest first, each with its result once the tail holds one. A call whose assistant
/// message has no timestamp is skipped; a result whose call fell out of the tail is dropped.
pub fn tool_calls(path: &Path) -> Vec<ToolCall> {
    let mut calls: Vec<ToolCall> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for line in tail_lines(path) {
        let Some(e) = as_entry(&line) else {
            continue;
        };
        if e.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let Some(ts) = entry_ts(&e) else {
            continue;
        };
        let message = message_of(&e);
        match message.get("role").and_then(Value::as_str) {
            Some("assistant") => {
                for p in content_of(message) {
                    if p.get("type").and_then(Value::as_str) != Some("toolCall") {
                        continue;
                    }
                    let (Some(id), Some(name)) = (
                        p.get("id").and_then(Value::as_str),
                        p.get("name").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    by_id.insert(id.to_owned(), calls.len());
                    calls.push(ToolCall {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        args: p
                            .get("arguments")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default(),
                        started: ts,
                        result: None,
                    });
                }
            }
            Some("toolResult") => {
                let Some(at) = message
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .and_then(|id| by_id.get(id))
                else {
                    continue;
                };
                if let Some(call) = calls.get_mut(*at) {
                    call.result = Some(ToolResult {
                        ts,
                        text: text_of(message),
                        is_error: message
                            .get("isError")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    });
                }
            }
            _ => {}
        }
    }
    calls
}

/// The stop reasons that end a turn: the session went idle after it.
const TURN_ENDS: [&str; 4] = ["stop", "error", "aborted", "length"];

/// When the session's current stretch of work began: the first timestamped entry after the last assistant message that
/// ended a turn, or the tail's first timestamped entry when none in the tail did (it has worked longer than the tail
/// reaches). `None` when the tail ends on an ended turn (the session is between turns) or holds no timestamp.
pub fn working_since(path: &Path) -> Option<f64> {
    let entries: Vec<_> = tail_lines(path)
        .iter()
        .filter_map(|l| as_entry(l))
        .collect();
    let ended = entries.iter().rposition(|e| {
        let message = message_of(e);
        message.get("role").and_then(Value::as_str) == Some("assistant")
            && message
                .get("stopReason")
                .and_then(Value::as_str)
                .is_some_and(|r| TURN_ENDS.contains(&r))
    });
    let from = ended.map_or(0, |i| i + 1);
    entries.get(from..)?.iter().find_map(entry_ts)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{tool_calls, working_since};

    fn session(dir: &TempDir, lines: &[Value]) -> PathBuf {
        let path = dir.path().join("s.jsonl");
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(&path, format!("{}\n", text.join("\n"))).unwrap();
        path
    }

    fn ts(stamp: &str) -> f64 {
        overlord_core::state::parse_ts(stamp).unwrap()
    }

    fn call(stamp: &str, id: &str, command: &str) -> Value {
        json!({"type": "message", "timestamp": stamp, "message": {"role": "assistant", "stopReason": "toolUse",
            "content": [{"type": "toolCall", "id": id, "name": "run_process", "arguments": {"command": command}}]}})
    }

    fn result(stamp: &str, id: &str, text: &str) -> Value {
        json!({"type": "message", "timestamp": stamp, "message": {"role": "toolResult", "toolCallId": id,
            "toolName": "run_process", "content": [{"type": "text", "text": text}], "isError": true}})
    }

    #[test]
    fn tool_calls_pairs_each_call_with_its_result_and_leaves_the_running_one_open() {
        let dir = TempDir::new().unwrap();
        let path = session(
            &dir,
            &[
                result("2026-12-08T09:00:00Z", "gone", "from before the tail"),
                call("2026-12-08T09:00:01Z", "a", "cargo test"),
                result(
                    "2026-12-08T09:30:01Z",
                    "a",
                    "running 3 tests\nexit code: 124",
                ),
                call("2026-12-08T09:31:00Z", "b", "cargo test"),
            ],
        );
        let calls = tool_calls(&path);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arg("command"), Some("cargo test"));
        let done = calls[0].result.as_ref().unwrap();
        assert!(done.is_error);
        assert!(done.text.ends_with("exit code: 124"));
        assert!((done.ts - ts("2026-12-08T09:30:01Z")).abs() < 1e-9);
        assert_eq!(calls[1].result, None);
        assert!((calls[1].started - ts("2026-12-08T09:31:00Z")).abs() < 1e-9);
    }

    #[test]
    fn working_since_starts_after_the_last_ended_turn() {
        let dir = TempDir::new().unwrap();
        let stop = json!({"type": "message", "timestamp": "2026-12-08T08:00:00Z",
            "message": {"role": "assistant", "stopReason": "stop", "content": []}});
        let prompt = json!({"type": "message", "timestamp": "2026-12-08T08:10:00Z",
            "message": {"role": "user", "content": []}});
        let path = session(
            &dir,
            &[
                call("2026-12-08T07:00:00Z", "x", "ls"),
                stop.clone(),
                prompt,
                call("2026-12-08T08:11:00Z", "a", "cargo test"),
            ],
        );
        assert_eq!(working_since(&path), Some(ts("2026-12-08T08:10:00Z")));
        let path = session(&dir, &[call("2026-12-08T07:00:00Z", "x", "ls"), stop]);
        assert_eq!(working_since(&path), None);
        let path = session(&dir, &[call("2026-12-08T07:00:00Z", "x", "ls")]);
        assert_eq!(working_since(&path), Some(ts("2026-12-08T07:00:00Z")));
    }
}
