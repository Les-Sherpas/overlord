//! The fake agent's scripted turns: played with fixed timing, as the agent streams them under `messageUpdates:
//! "delta"`. Each turn is a user message, then assistant messages, each streaming its text blocks, then
//! its tool calls (arguments streamed as JSON text), each call run and its result written.
//!
//! `On::Prompt` plays the next turn on each prompt; `On::Start` plays them all, forever, from the ready frame on. A
//! tool's `release` path holds the call until that file exists instead of `tool_ms`.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value, json};

/// How often a tool with a `release` file looks for it.
const RELEASE_POLL: Duration = Duration::from_millis(5);

/// A script, every default filled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// Characters per streamed delta (at least 1).
    pub chunk: usize,
    /// Milliseconds after each delta.
    pub every_ms: u64,
    /// Milliseconds a tool without a `release` file runs.
    pub tool_ms: u64,
    /// Milliseconds between two turns played on start.
    pub pause_ms: u64,
    /// When the turns play.
    pub on: On,
    /// The turns, played in order and cyclically (at least one).
    pub turns: Vec<Turn>,
}

/// When a script's turns play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// From the ready frame on, one after another forever, `pause_ms` apart.
    Start,
    /// Each prompt plays the next turn instead of the canned one.
    Prompt,
}

/// One turn: the user's message, then the assistant's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// The user message's text.
    pub user: String,
    /// The assistant messages, in order.
    pub messages: Vec<Assistant>,
}

/// One assistant message: its blocks streamed, then its tool calls streamed, then each call run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assistant {
    /// The text blocks.
    pub blocks: Vec<Block>,
    /// The tool calls.
    pub tools: Vec<Tool>,
}

/// One content block of an assistant message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The block's kind.
    pub kind: BlockKind,
    /// The block's whole text.
    pub text: String,
}

/// A block's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// A text block.
    Text,
}

/// One tool call and what it returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// The tool's name.
    pub name: String,
    /// The call's arguments.
    pub args: Map<String, Value>,
    /// The result's text.
    pub result: String,
    /// The call ends when this file exists (looked for every 5 ms), not after `tool_ms`.
    pub release: Option<PathBuf>,
    /// Its `tool_execution_end` carries a numeric `id`, a frame the supervisor's schema check only relays.
    pub untyped_end: bool,
}

impl Script {
    /// `turns` with every other field at its default (`chunk` 5, 30 ms between deltas, tools 900 ms, turns 4 s apart,
    /// `on` start).
    pub fn new(turns: Vec<Turn>) -> Script {
        Script {
            chunk: 5,
            every_ms: 30,
            tool_ms: 900,
            pause_ms: 4000,
            on: On::Start,
            turns,
        }
    }

    /// Play every turn in order until the process ends, `pause_ms` apart, each ending with `session_settled`.
    pub(super) fn play_forever(&self, io: &dyn Io) {
        while io.alive() {
            for turn in &self.turns {
                self.play_turn(io, turn);
                io.emit(json!({ "type": "session_settled" }));
                io.sleep(Duration::from_millis(self.pause_ms.max(1)));
            }
        }
    }

    /// One turn, `agent_start` to `agent_end`; the caller sends what follows (`session_settled`, a prompt's result).
    pub(super) fn play_turn(&self, io: &dyn Io, turn: &Turn) {
        io.emit(json!({ "type": "agent_start" }));
        whole(
            io,
            &json!({
                "content": [{ "text": turn.user, "type": "text" }],
                "role": "user",
                "timestamp": now_ms(),
            }),
        );
        for one in &turn.messages {
            self.assistant(io, one);
        }
        io.emit(
            json!({ "isTerminal": true, "messages": [], "type": "agent_end", "yielded": true }),
        );
    }

    fn deltas(&self, io: &dyn Io, message_id: &str, index: usize, kind: &str, text: &str) {
        let chars: Vec<char> = text.chars().collect();
        for piece in chars.chunks(self.chunk.max(1)) {
            let delta: String = piece.iter().collect();
            io.emit(update(
                message_id,
                json!({ "contentIndex": index, "delta": delta, "type": format!("{kind}_delta") }),
            ));
            io.sleep(Duration::from_millis(self.every_ms));
        }
    }

    fn block(&self, io: &dyn Io, message_id: &str, index: usize, block: &Block) -> Value {
        let BlockKind::Text = block.kind;
        let done = json!({ "text": block.text, "type": "text" });
        let empty = json!({ "text": "", "type": "text" });
        let kind = "text";
        io.emit(update(
            message_id,
            json!({ "block": empty, "contentIndex": index, "type": format!("{kind}_start") }),
        ));
        self.deltas(io, message_id, index, kind, &block.text);
        io.emit(update(
            message_id,
            json!({ "content": block.text, "contentIndex": index, "type": format!("{kind}_end") }),
        ));
        done
    }

    fn call(&self, io: &dyn Io, message_id: &str, index: usize, tool: &Tool, id: &str) -> Value {
        let call =
            json!({ "arguments": tool.args, "id": id, "name": tool.name, "type": "toolCall" });
        io.emit(update(
            message_id,
            json!({
                "block": { "arguments": "", "id": id, "name": tool.name, "type": "toolCall" },
                "contentIndex": index,
                "type": "toolcall_start",
            }),
        ));
        let args = Value::Object(tool.args.clone()).to_string();
        self.deltas(io, message_id, index, "toolcall", &args);
        io.emit(update(
            message_id,
            json!({ "contentIndex": index, "toolCall": call, "type": "toolcall_end" }),
        ));
        call
    }

    /// The tool runs (until its release file exists, else `tool_ms`), then its result.
    fn run(&self, io: &dyn Io, tool: &Tool, id: &str) {
        io.emit(json!({
            "args": tool.args,
            "toolCallId": id,
            "toolName": tool.name,
            "type": "tool_execution_start",
        }));
        match &tool.release {
            Some(release) => {
                while !release.exists() && io.alive() {
                    io.sleep(RELEASE_POLL);
                }
            }
            None => io.sleep(Duration::from_millis(self.tool_ms)),
        }
        let content = json!([{ "text": tool.result, "type": "text" }]);
        let mut end = json!({
            "isError": false,
            "result": { "content": content },
            "toolCallId": id,
            "toolName": tool.name,
            "type": "tool_execution_end",
        });
        if tool.untyped_end {
            end["id"] = json!(1);
        }
        io.emit(end);
        whole(
            io,
            &json!({
                "content": content,
                "isError": false,
                "role": "toolResult",
                "timestamp": now_ms(),
                "toolCallId": id,
                "toolName": tool.name,
            }),
        );
    }

    fn assistant(&self, io: &dyn Io, one: &Assistant) {
        let message_id = format!("msg-{}", io.next_message());
        let timestamp = now_ms();
        io.emit(json!({
            "message": { "content": [], "role": "assistant", "timestamp": timestamp },
            "messageId": message_id,
            "type": "message_start",
        }));
        let mut content = Vec::new();
        for block in &one.blocks {
            let done = self.block(io, &message_id, content.len(), block);
            content.push(done);
        }
        let ids: Vec<String> = one
            .tools
            .iter()
            .map(|_| format!("call-{}", io.next_message()))
            .collect();
        for (tool, id) in one.tools.iter().zip(&ids) {
            let call = self.call(io, &message_id, content.len(), tool, id);
            content.push(call);
        }
        let stop = if one.tools.is_empty() {
            "stop"
        } else {
            "toolUse"
        };
        let last = json!({
            "content": content,
            "role": "assistant",
            "stopReason": stop,
            "timestamp": timestamp,
        });
        io.emit(json!({ "message": last, "messageId": message_id, "type": "message_end" }));
        for (tool, id) in one.tools.iter().zip(&ids) {
            self.run(io, tool, id);
        }
    }
}

/// What the player needs from the fake: a session event out (dropped when the host's filter leaves it out), the next
/// message number (shared with the prompted turns, so ids never repeat), whether the process still lives, and a sleep
/// that ends with it.
pub(super) trait Io {
    fn emit(&self, frame: Value);
    fn next_message(&self) -> u64;
    fn alive(&self) -> bool;
    fn sleep(&self, wait: Duration);
}

/// A `message_update` frame carrying `event`.
pub(super) fn update(message_id: &str, event: Value) -> Value {
    let mut frame = Map::new();
    frame.insert("assistantMessageEvent".to_owned(), event);
    frame.insert("message".to_owned(), json!({ "role": "assistant" }));
    frame.insert("messageId".to_owned(), Value::from(message_id));
    frame.insert("type".to_owned(), Value::from("message_update"));
    Value::Object(frame)
}

/// Milliseconds since the epoch, as `Date.now()`.
pub(super) fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// One message as the agent brackets it: start, end.
fn whole(io: &dyn Io, message: &Value) {
    let message_id = format!("msg-{}", io.next_message());
    io.emit(json!({ "message": message, "messageId": message_id, "type": "message_start" }));
    io.emit(json!({ "message": message, "messageId": message_id, "type": "message_end" }));
}
