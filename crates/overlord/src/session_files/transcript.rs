//! A session's conversation as the UIs show it, parsed from the agent's session file: the one place a UI-facing path
//! parses the agent's format. Who said what, the thinking, one line per tool call and each call's result (cut, never
//! dropped), the main session's asks (`ask`, the form its `ask` tool shows the user) and ticket cards (`card`, the
//! tickets it reports on), whose results are not drawn, and the notices the agent shows: a turn that stopped early, and
//! the injected messages [`notice_shown`] lets through; usage records and hidden messages stay in the file. The paged,
//! cursor-addressed reads the API answers with are `crate::api::transcript`'s; the watcher reads the same entries. A
//! live message from the agent's event stream is drawn by the web client's copy of the mapping
//! (`packages/core/src/chat/fold.ts`), which `tests/fixtures/message-entries.json` keeps in step with
//! [`message_entries`].

use std::ops::Not;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use overlord_core::json::{js_trim, slice_utf16, stringify};
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use super::cursor::ReadEntry;
use super::entry::{Entry, IRC_INCOMING, object_of};
use super::ticket_card::{Card, TICKET_CARD, card_line, card_of};
use crate::date_parse::date_parse;
use crate::lenses::rules::{LENS_SET, QUESTION, chat_lens_call};

/// The main session's `ask` tool: its HTML form, drawn as an answerable card.
pub const ASK: &str = "ask";
/// UTF-16 units an ask's form may hold.
const MAX_FORM: usize = 65_536;

/// Characters a tool line keeps: enough to tell which command or file.
const TOOL_CUT: usize = 200;
/// Characters a tool result keeps: it is folded by default, and a giant log would weigh on every read.
pub const RESULT_CUT: usize = 20_000;
/// The argument that says what a tool call was about, first match wins.
const SUBJECT_ARGS: [&str; 5] = ["command", "path", "pattern", "url", "query"];
/// The injected messages said to the session, shown whatever the harness notices' setting: the user's `/skill`, and
/// another agent's IRC message (overlordd's notices included). Every other is a harness's.
const SAID_NOTICES: [&str; 2] = [SKILL_PROMPT, IRC_INCOMING];
/// The injected message the agent turns `/skill:<name> <args>` into: the skill's whole text, what was typed in
/// `details`.
const SKILL_PROMPT: &str = "skill-prompt";

const BLOB_REF: &str = "blob:sha256:";
/// A server tool's call in an assistant message (Anthropic's `server_tool_use`), drawn as a tool line.
const SERVER_TOOL_USE: &str = "server_tool_use";
/// What the provider's web search answered (`web_search_tool_result`), drawn as its call's result.
const WEB_SEARCH_RESULT: &str = "web_search_tool_result";
/// The web search tool's name.
const WEB_SEARCH: &str = "web_search";

/// What a transcript entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Thinking,
    Tool,
    Result,
    Notice,
    Ask,
    Card,
    /// A chat lens: a `lens_set` call whose lens the chat draws itself, in the lens frame.
    Lens,
    /// A message another agent sent the session over omp's IRC: overlordd's notices, another session's message.
    Irc,
    /// A compaction the agent recorded: a history collapse (`soft`, `remote`, `snapcompact`, `handoff`, `shake`), the
    /// divider the agent's own UI draws. Its fields ride in `compaction`.
    Compaction,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Thinking => "thinking",
            Role::Tool => "tool",
            Role::Result => "result",
            Role::Notice => "notice",
            Role::Ask => "ask",
            Role::Card => "card",
            Role::Lens => "lens",
            Role::Irc => "irc",
            Role::Compaction => "compaction",
        }
    }
}

/// How a compaction ended, as its live events report it. A persisted line records only a committed pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum CompactionOutcome {
    /// It committed.
    Done,
    /// It was cancelled: an abort, or a `session_before_compact` hook.
    Aborted,
    /// There was nothing to compact.
    Skipped,
    /// It failed; `error` says why.
    Failed,
}

/// A compaction a [`Role::Compaction`] entry draws: the method and why it ran, the tokens it moved, the summary it
/// left and its warning. The persisted `compaction` line fills method → tokensAfter; the live event pair fills
/// reason/outcome/error and leaves method and tokensAfter to the line that lands after. `None` on every other entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Compaction {
    /// The method that ran: `soft`, `remote`, `snapcompact`, `handoff` or `shake` (the live `action`, `soft` where the
    /// legacy `context-full` names it). Absent while an automatic pass owns no method yet, and on a legacy line.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub method: Option<String>,
    /// Why it ran: `threshold`, `overflow`, `idle` or `incomplete` for an automatic pass, `manual` for a `/compact`.
    /// Only the live events carry it; a re-read of the session file shows the pass without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub reason: Option<String>,
    /// The `/compact <mode>` subcommand, when one was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub mode: Option<String>,
    /// Context tokens before the pass.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub tokens_before: Option<u64>,
    /// Context tokens after the pass. Only the persisted line carries it: while a pass runs it is unknown, and the
    /// live `result` has no `tokensAfter` — the meter's own reading is the honest signal then.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub tokens_after: Option<u64>,
    /// How it ended; `None` while it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub outcome: Option<CompactionOutcome>,
    /// Why it was skipped or failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub error: Option<String>,
    /// The agent will retry the turn the pass interrupted (`willRetry`).
    #[serde(skip_serializing_if = "Not::not")]
    #[schema(nullable = false)]
    pub will_retry: bool,
    /// The summary the pass left, whole: the line's `summary`, or the live result's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub summary: Option<String>,
    /// A dead-end warning: the pass completed but freed too little for maintenance to continue.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub warning: Option<String>,
    /// An extension wrote the record.
    #[serde(skip_serializing_if = "Not::not")]
    #[schema(nullable = false)]
    pub from_extension: bool,
}

/// A picture sent with a user's message, base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TranscriptImage {
    pub data: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
}

/// A tool line's call, and the call a result answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
}

/// The chat lens a `lens_set` call sets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TranscriptLens {
    pub id: String,
    pub title: String,
}

/// A message a session sent another agent over omp's IRC: a `write` to `agent://<pid>`, with the words it sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IrcSent {
    /// The omp child the message went to; a session holds it while it runs (`pid` of its summary).
    pub pid: u32,
    pub text: String,
}

/// A message a session sent another agent over omp's IRC by name: a `write` to `agent://<name>`, with the words it sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IrcSentNamed {
    /// The agent the message went to, as the sender named it: a session's name, or a subagent's id.
    pub name: String,
    pub text: String,
}

/// Whom a `write` over omp's IRC went to, as its address names it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum IrcSend {
    Pid(IrcSent),
    Name(IrcSentNamed),
}

/// One entry of the conversation. Its fields are declared in the order the web reads them in, so the JSON keys come
/// out in that order too.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TranscriptEntry {
    /// The entry's message's `timestamp` (epoch ms): the agent's own identity of a message, shared by its live events.
    #[schema(required = true)]
    pub at: Option<i64>,
    /// The session entry's id; every entry from one message shares it.
    #[schema(required = true)]
    pub id: Option<String>,
    /// [`entry_key`] of the message it came from; an injected (`custom_message`) one's is `custom_key`.
    #[schema(required = true)]
    pub key: Option<String>,
    /// The entry's own ISO timestamp, as the agent wrote it.
    #[schema(required = true)]
    pub ts: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub call: Option<ToolCall>,
    /// What a ticket card names.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub card: Option<Card>,
    /// The chat lens a [`Role::Lens`] entry draws: its id and title; the lens itself is read from `GET /api/lenses`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub lens: Option<TranscriptLens>,
    /// The compaction a [`Role::Compaction`] entry draws: its method, tokens and summary.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub compaction: Option<Compaction>,
    /// A result that reports its tool failed (`Some` on every result).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub error: Option<bool>,
    pub role: Role,
    /// Who sent an [`Role::Irc`] message: its sender's label (`overlord`, a session's name), else `agent <pid>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub from: Option<String>,
    /// The message a [`Role::Tool`] entry's `write` call sent over IRC, with its recipient's pid: the tool line keeps
    /// only the address, so the words ride here, typed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub sent: Option<IrcSent>,
    /// The message a [`Role::Tool`] entry's `write` call sent over IRC to `agent://<name>`, with that name; `sent`
    /// holds one sent to a pid.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub sent_named: Option<IrcSentNamed>,
    pub text: String,
    /// The skill a user's `/skill:<name>` invoked; its `text` is the whole message typed, `/skill:<name>` where the user
    /// put it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub skill: Option<String>,
    /// The pictures a user's message or a tool's result carries, in order; empty when it has none (then absent).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(nullable = false)]
    pub images: Vec<TranscriptImage>,
    /// A user's message the agent took in while its turn ran (`steering: true` on the message): drawn where it landed.
    #[serde(skip_serializing_if = "Not::not")]
    #[schema(nullable = false)]
    pub steering: bool,
}

#[cfg(test)]
impl TranscriptEntry {
    /// The entry as it is written, for the tests to read.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// UTF-16 units of `text` (JS `length`).
fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// TS `formProblem`: why `html` is not shown as an ask, or `None` when it is. A cheap reading, the same in the
/// extension, the web and here: a `<form>` with at least one named control; the web reads the form itself.
fn form_problem(html: &str) -> Option<String> {
    static NAMED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)<(?:input|select|textarea|card)\b[^>]*\bname\s*=")
            .unwrap_or_else(|e| unreachable!("a fixed pattern: {e}"))
    });
    let h = js_trim(html);
    if h.is_empty() {
        return Some("the form is empty".into());
    }
    if js_len(h) > MAX_FORM {
        return Some(format!("the form is over {MAX_FORM} characters"));
    }
    if !h.to_ascii_lowercase().contains("<form") {
        return Some("the html holds no <form>".into());
    }
    if !NAMED.is_match(h) {
        return Some("the form has no named control".into());
    }
    None
}

/// Whether a displayed injected message (`custom_message`) of `custom_type` shows: every one when `internal` (the
/// workspace's `chat.internal-notices`), else only those said to the session (`SAID_NOTICES`).
pub fn notice_shown(custom_type: Option<&Value>, internal: bool) -> bool {
    internal
        || custom_type
            .and_then(Value::as_str)
            .is_some_and(|t| SAID_NOTICES.contains(&t))
}

/// The agent's identity of a message, the key overlordd joins its live events and its session entries on:
/// `<role>:<timestamp>`, plus `:<toolCallId>` for a tool result. `None` when the message carries no timestamp.
pub fn entry_key(message: Option<&Value>) -> Option<String> {
    message.and_then(object_of).and_then(key_of)
}

/// [`entry_key`] of a message object.
fn key_of(m: &Entry) -> Option<String> {
    let role = m.get("role").and_then(Value::as_str)?;
    let at = m.get("timestamp").filter(|v| v.is_number())?;
    let at = stringify(at);
    match m.get("toolCallId").and_then(Value::as_str) {
        Some(call) if role == "toolResult" => Some(format!("{role}:{at}:{call}")),
        _ => Some(format!("{role}:{at}")),
    }
}

/// A message's text blocks joined by a line break, or its content when it is a plain string.
fn texts(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| {
                let b = object_of(block)?;
                if b.get("type").and_then(Value::as_str) != Some("text") {
                    return None;
                }
                b.get("text")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// A tool call's arguments, whether the agent stored them as an object or as a JSON string.
fn args_of(block: &Entry) -> Option<Map<String, Value>> {
    match block.get("arguments")? {
        Value::String(text) => match serde_json::from_str(text) {
            Ok(Value::Object(m)) => Some(m),
            _ => None,
        },
        Value::Object(m) => Some(m.clone()),
        _ => None,
    }
}

/// `text` is one or more ASCII digits.
pub fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The message of a `write` to `agent://<pid>` or `agent://<name>`, omp's IRC: the recipient its `path` addresses and
/// the words of its `content`; `None` for any other call, a subagent of another omp (`agent://<pid>/<id>`), an agent's
/// controls (`agent://<id>/model`), the peer list or an empty message.
fn irc_sent(name: &str, args: Option<&Map<String, Value>>) -> Option<IrcSend> {
    if name != "write" {
        return None;
    }
    let args = args?;
    let to = args.get("path")?.as_str()?.strip_prefix("agent://")?;
    let text = args.get("content")?.as_str()?;
    if js_trim(text).is_empty() {
        return None;
    }
    let text = text.to_owned();
    if digits(to) {
        Some(IrcSend::Pid(IrcSent {
            pid: to.parse().ok()?,
            text,
        }))
    } else if agent_name(to) {
        Some(IrcSend::Name(IrcSentNamed {
            name: to.to_owned(),
            text,
        }))
    } else {
        None
    }
}

/// An agent's name as an `agent://` address writes it: a letter, then letters, digits, `_`, `-` or `.` (a nested
/// subagent's id is dot-qualified); `peers` is the peer list, which takes no message.
fn agent_name(to: &str) -> bool {
    let mut bytes = to.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && to != "peers"
}

/// `bash: bun test`, `read: src/a.ts`: the tool `name` and the first line of what it was given (`args`).
fn tool_line(name: &str, args: Option<&Map<String, Value>>) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let about = SUBJECT_ARGS.iter().find_map(|key| {
        args?
            .get(*key)
            .and_then(Value::as_str)
            .filter(|v| !js_trim(v).is_empty())
    });
    let first = about
        .and_then(|a| js_trim(a).split('\n').next())
        .map_or("", js_trim);
    let text = if first.is_empty() {
        name.to_owned()
    } else {
        format!("{name}: {first}")
    };
    Some(if js_len(&text) <= TOOL_CUT {
        text
    } else {
        format!("{}…", slice_utf16(&text, TOOL_CUT - 1))
    })
}

/// The key of a session line holding a message or an injected one; `None` for any other entry.
pub fn read_key(read: &ReadEntry) -> Option<String> {
    match read.entry.get("type").and_then(Value::as_str) {
        Some("message") => entry_key(read.entry.get("message")),
        Some("custom_message") => custom_key(&read.entry),
        _ => None,
    }
}

/// [`entry_key`] of an injected message's session line: `custom:<timestamp>`, the line's time being the message's own
/// (the agent persists a displayed one with its `timestamp`), so its live frames join it.
fn custom_key(entry: &Entry) -> Option<String> {
    let at = date_ms(entry.get("timestamp").and_then(Value::as_str)?)?;
    Some(format!("custom:{at}"))
}

/// A result's text: its text blocks joined, cut at [`RESULT_CUT`] with the full length said.
fn result_text(content: Option<&Value>) -> String {
    cut_result(texts(content))
}

/// `text` cut at [`RESULT_CUT`] with the full length said.
fn cut_result(text: String) -> String {
    let length = js_len(&text);
    if length <= RESULT_CUT {
        text
    } else {
        format!("{}… ({length} chars)", slice_utf16(&text, RESULT_CUT))
    }
}

/// A web search's result as the call's result: `[1] <title>` and its URL indented below, one per page found; or a
/// failed one saying its `error_code`.
fn search_result(block: &Entry, base: &Base) -> TranscriptEntry {
    let (text, failed) = match block.get("content") {
        Some(Value::Array(found)) => {
            let lines: Vec<String> = found
                .iter()
                .filter_map(object_of)
                .enumerate()
                .map(|(at, page)| {
                    format!(
                        "[{}] {}\n    {}",
                        at + 1,
                        string_of(page, "title"),
                        string_of(page, "url")
                    )
                })
                .collect();
            (lines.join("\n"), false)
        }
        error => (
            error
                .and_then(object_of)
                .map_or("", |e| string_of(e, "error_code"))
                .to_owned(),
            true,
        ),
    };
    let mut e = base.entry(Role::Result, cut_result(text));
    e.call = Some(call(string_of(block, "tool_use_id"), WEB_SEARCH));
    e.error = Some(failed);
    e
}

/// An assistant's words: its text blocks joined by a line break, but when one carries citations, the texts in a row
/// (a cited answer arrives as consecutive fragments of one paragraph) joined as they are.
fn assistant_text(m: &Entry, blocks: &[&Entry]) -> String {
    if !matches!(m.get("content"), Some(Value::Array(_))) {
        return texts(m.get("content"));
    }
    let cited = blocks.iter().any(|b| {
        b.get("type").and_then(Value::as_str) == Some("text")
            && b.get("citations")
                .and_then(Value::as_array)
                .is_some_and(|c| !c.is_empty())
    });
    let mut out = String::new();
    // Whether a text of the current run of text blocks was said.
    let mut in_run = false;
    for b in blocks {
        if b.get("type").and_then(Value::as_str) != Some("text") {
            in_run = false;
            continue;
        }
        let text = string_of(b, "text");
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() && (!cited || !in_run) {
            out.push('\n');
        }
        out.push_str(text);
        in_run = true;
    }
    out
}

/// The agent's blob store, `blobs/` beside `sessions/`: a session file is `<dir>/sessions/<cwd>/<file>.jsonl`.
pub fn blob_dir(session: &Path) -> PathBuf {
    let up = |p: &Path| {
        p.parent()
            .map_or_else(|| p.to_path_buf(), Path::to_path_buf)
    };
    up(&up(&up(session))).join("blobs")
}

fn is_sha256(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A message's pictures, base64. The agent writes a picture's bytes to its blob store and leaves `blob:sha256:<hash>`
/// in the session line; those are read back from `blobs`. A picture whose bytes cannot be read is left out.
fn images(content: Option<&Value>, blobs: &Path) -> Vec<TranscriptImage> {
    let Some(Value::Array(blocks)) = content else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter_map(|block| {
            let b = object_of(block)?;
            if b.get("type").and_then(Value::as_str) != Some("image") {
                return None;
            }
            let data = b.get("data").and_then(Value::as_str)?;
            let mime_type = b.get("mimeType").and_then(Value::as_str)?.to_owned();
            let Some(hash) = data.strip_prefix(BLOB_REF) else {
                return Some(TranscriptImage {
                    data: data.to_owned(),
                    mime_type,
                });
            };
            if !is_sha256(hash) {
                return None;
            }
            let bytes = std::fs::read(blobs.join(hash)).ok()?;
            Some(TranscriptImage {
                data: base64::engine::general_purpose::STANDARD.encode(bytes),
                mime_type,
            })
        })
        .collect()
}

fn is_call(block: &Entry, name: &str) -> bool {
    block.get("type").and_then(Value::as_str) == Some("toolCall")
        && block.get("name").and_then(Value::as_str) == Some(name)
}

/// The form an `ask` call shows; `None` for any other block, or one whose form the tool refused.
fn ask_of(block: &Entry) -> Option<String> {
    if !is_call(block, ASK) {
        return None;
    }
    let args = args_of(block)?;
    let html = args.get("html").and_then(Value::as_str)?;
    form_problem(html)
        .is_none()
        .then(|| js_trim(html).to_owned())
}

/// The card a `ticket_card` call shows; `None` for any other block, or one whose arguments the tool refused.
fn ticket_card_of(block: &Entry) -> Option<Card> {
    if !is_call(block, TICKET_CARD) {
        return None;
    }
    card_of(args_of(block).as_ref())
}

/// What every entry of one message shares.
#[derive(Debug, Clone)]
struct Base {
    at: Option<i64>,
    id: Option<String>,
    key: Option<String>,
    ts: Option<String>,
}

impl Base {
    fn entry(&self, role: Role, text: String) -> TranscriptEntry {
        TranscriptEntry {
            id: self.id.clone(),
            role,
            text,
            ts: self.ts.clone(),
            at: self.at,
            key: self.key.clone(),
            call: None,
            error: None,
            images: Vec::new(),
            card: None,
            lens: None,
            compaction: None,
            skill: None,
            steering: false,
            from: None,
            sent: None,
            sent_named: None,
        }
    }
}

/// The call a tool line or result names.
fn call(id: &str, name: &str) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

/// A call the chat draws as its own entry, an ask, a chat lens or a ticket card, in place of its tool line.
fn shown_of(block: &Entry, base: &Base) -> Option<TranscriptEntry> {
    let call_id = string_of(block, "id");
    if let Some(html) = ask_of(block) {
        let mut e = base.entry(Role::Ask, html);
        e.call = Some(call(call_id, ASK));
        return Some(e);
    }
    if let Some(name) = LENS_SET.into_iter().find(|name| is_call(block, name)) {
        let (id, title) = chat_lens_call(name, &args_of(block)?)?;
        let mut e = base.entry(Role::Lens, title.clone());
        e.call = Some(call(call_id, name));
        e.lens = Some(TranscriptLens { id, title });
        return Some(e);
    }
    let card = ticket_card_of(block)?;
    let mut e = base.entry(Role::Card, card_line(&card));
    e.call = Some(call(call_id, TICKET_CARD));
    e.card = Some(card);
    Some(e)
}

/// A message's content blocks that are objects; none for string content.
fn blocks_of(m: &Entry) -> Vec<&Entry> {
    match m.get("content") {
        Some(Value::Array(blocks)) => blocks.iter().filter_map(object_of).collect(),
        _ => Vec::new(),
    }
}

fn string_of<'a>(b: &'a Entry, key: &str) -> &'a str {
    b.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A tool result, except a shown ask's, chat lens's or ticket card's that went through.
fn result_entries(m: &Entry, base: &Base, blobs: &Path) -> Vec<TranscriptEntry> {
    let tool = m.get("toolName").and_then(Value::as_str);
    let failed = m.get("isError") == Some(&Value::Bool(true));
    // A shown ask's, lens's or card's result says nothing the user needs: what it drew replaces it. A refused one stays,
    // as a failed call.
    if tool.is_some_and(|t| {
        t == ASK || t == TICKET_CARD || LENS_SET.contains(&t) || QUESTION.contains(&t)
    }) && !failed
    {
        return Vec::new();
    }
    let Some(call_id) = m.get("toolCallId").and_then(Value::as_str) else {
        return Vec::new();
    };
    let mut e = base.entry(Role::Result, result_text(m.get("content")));
    e.call = Some(call(call_id, string_of(m, "toolName")));
    e.error = Some(failed);
    // A tool's pictures (a `read` of a screenshot) ride on its result, as a user's do on their message.
    e.images = images(m.get("content"), blobs);
    vec![e]
}

fn user_entries(m: &Entry, base: &Base, blobs: &Path) -> Vec<TranscriptEntry> {
    let text = js_trim(&texts(m.get("content"))).to_owned();
    // A message with images draws its entry even when none could be read back: its live form draws one, which the
    // persisted entry replaces.
    let sent = blocks_of(m)
        .iter()
        .any(|b| b.get("type").and_then(Value::as_str) == Some("image"));
    if text.is_empty() && !sent {
        return Vec::new();
    }
    let mut e = base.entry(Role::User, text);
    e.steering = m.get("steering") == Some(&Value::Bool(true));
    if sent {
        e.images = images(m.get("content"), blobs);
    }
    vec![e]
}

/// An assistant's thinking, then its words (a cited answer's fragments joined as one paragraph), its asks and ticket
/// cards, its other tool calls with the server tools' results, and how it stopped, in that order.
fn assistant_entries(m: &Entry, base: &Base) -> Vec<TranscriptEntry> {
    let blocks = blocks_of(m);
    let mut out = Vec::new();
    for b in &blocks {
        if b.get("type").and_then(Value::as_str) == Some("thinking") {
            let thinking = js_trim(string_of(b, "thinking"));
            if !thinking.is_empty() {
                out.push(base.entry(Role::Thinking, thinking.to_owned()));
            }
        }
    }
    let text = js_trim(&assistant_text(m, &blocks)).to_owned();
    if !text.is_empty() {
        out.push(base.entry(Role::Assistant, text));
    }
    out.extend(blocks.iter().filter_map(|b| shown_of(b, base)));
    // One line per tool call other than a shown ask or ticket card, a server tool's call (its input read as a call's
    // arguments) and its web search result.
    for b in &blocks {
        let mut sent = None;
        let line = match b.get("type").and_then(Value::as_str) {
            Some("toolCall") if shown_of(b, base).is_none() => {
                let args = args_of(b);
                sent = irc_sent(string_of(b, "name"), args.as_ref());
                tool_line(string_of(b, "name"), args.as_ref())
            }
            Some(SERVER_TOOL_USE) => tool_line(
                string_of(b, "name"),
                b.get("input").and_then(Value::as_object),
            ),
            Some(WEB_SEARCH_RESULT) => {
                out.push(search_result(b, base));
                continue;
            }
            _ => continue,
        };
        if let Some(line) = line {
            let mut e = base.entry(Role::Tool, line);
            e.call = Some(call(string_of(b, "id"), string_of(b, "name")));
            match sent {
                Some(IrcSend::Pid(sent)) => e.sent = Some(sent),
                Some(IrcSend::Name(sent)) => e.sent_named = Some(sent),
                None => {}
            }
            out.push(e);
        }
    }
    // A turn that stopped early says so, as the agent's own UI does ("Interrupted by user", a provider error).
    if let Some(stop @ ("aborted" | "error")) = m.get("stopReason").and_then(Value::as_str) {
        let why = js_trim(string_of(m, "errorMessage"));
        let text = if why.is_empty() { stop } else { why };
        out.push(base.entry(Role::Notice, text.to_owned()));
    }
    out
}

/// The entries one agent message draws as: a user's words and pictures; an assistant's thinking, words, asks
/// and ticket cards, and one line per other tool call; a tool result, except a shown ask's or ticket card's.
/// `id` and `ts` are its session entry's (`None` for a live message not written yet); `blobs` is where its pictures'
/// bytes are ([`blob_dir`]).
pub fn message_entries(
    m: &Entry,
    id: Option<&str>,
    ts: Option<&str>,
    blobs: &Path,
) -> Vec<TranscriptEntry> {
    let base = Base {
        at: m.get("timestamp").and_then(Value::as_i64),
        id: id.map(str::to_owned),
        key: key_of(m),
        ts: ts.map(str::to_owned),
    };
    match m.get("role").and_then(Value::as_str) {
        Some("toolResult") => result_entries(m, &base, blobs),
        Some("user") => user_entries(m, &base, blobs),
        Some("assistant") => assistant_entries(m, &base),
        _ => Vec::new(),
    }
}

/// `Date.parse(ts)` in epoch ms; `None` when it is no date.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a clipped `Date.parse` value in ms: whole and far inside i64"
)]
fn date_ms(ts: &str) -> Option<i64> {
    let ms = (date_parse(ts)? * 1000.0).round();
    Some(ms as i64)
}

/// What one session line shows: its message's entries, or a notice; nothing for any other entry. `blobs` is the
/// session's blob store ([`blob_dir`]); `internal` whether harness notices show ([`notice_shown`]).
pub fn entries_of(read: &ReadEntry, blobs: &Path, internal: bool) -> Vec<TranscriptEntry> {
    let e = &read.entry;
    let ts = e.get("timestamp").and_then(Value::as_str);
    match e.get("type").and_then(Value::as_str) {
        Some("custom_message") => custom_message_entries(read, ts, internal),
        Some("compaction") => vec![compaction_entry(read)],
        Some("message") => e
            .get("message")
            .and_then(object_of)
            .map_or_else(Vec::new, |m| {
                message_entries(m, read.id.as_deref(), ts, blobs)
            }),
        _ => Vec::new(),
    }
}

/// The entry a `compaction` session line draws: the method that ran, the tokens before and after, the summary it left
/// and its dead-end warning. The web draws the row from these fields; `text` is the plain one-line fallback another
/// reader (the plugin contract's) shows.
fn compaction_entry(read: &ReadEntry) -> TranscriptEntry {
    let e = &read.entry;
    let method = e
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .map(str::to_owned);
    let tokens_before = e.get("tokensBefore").and_then(Value::as_u64);
    let tokens_after = e.get("tokensAfter").and_then(Value::as_u64);
    let warning = e
        .get("warning")
        .and_then(Value::as_str)
        .filter(|w| !w.is_empty())
        .map(str::to_owned);
    let ts = e.get("timestamp").and_then(Value::as_str);
    TranscriptEntry {
        at: ts.and_then(date_ms),
        id: read.id.clone(),
        key: None,
        ts: ts.map(str::to_owned),
        call: None,
        card: None,
        lens: None,
        compaction: Some(Compaction {
            method: method.clone(),
            reason: None,
            mode: None,
            tokens_before,
            tokens_after,
            outcome: Some(CompactionOutcome::Done),
            error: None,
            will_retry: false,
            summary: e.get("summary").and_then(Value::as_str).map(str::to_owned),
            warning: warning.clone(),
            from_extension: e.get("fromExtension") == Some(&Value::Bool(true)),
        }),
        error: None,
        role: Role::Compaction,
        from: None,
        sent: None,
        sent_named: None,
        text: compaction_line(
            method.as_deref(),
            tokens_before,
            tokens_after,
            warning.is_some(),
        ),
        skill: None,
        images: Vec::new(),
        steering: false,
    }
}

/// The plain one-line fallback a compaction entry's `text` carries: the method that ran and the tokens it moved.
fn compaction_line(
    method: Option<&str>,
    before: Option<u64>,
    after: Option<u64>,
    warned: bool,
) -> String {
    let what = match method {
        Some(method) => format!("Compacted the conversation ({method})"),
        None => "Compacted the conversation".to_owned(),
    };
    let amounts = match (before, after) {
        (Some(before), Some(after)) => format!(": {before} → {after} tokens"),
        (Some(before), None) => format!(": {before} tokens before"),
        _ => String::new(),
    };
    let warn = if warned { " (with a warning)" } else { "" };
    format!("{what}{amounts}{warn}")
}

/// What the agent shows of an injected message (a `custom_message` line, `ts` its timestamp); `display: false` ones stay
/// hidden, as in the agent.
fn custom_message_entries(
    read: &ReadEntry,
    ts: Option<&str>,
    internal: bool,
) -> Vec<TranscriptEntry> {
    let e = &read.entry;
    if e.get("display") != Some(&Value::Bool(true)) {
        return Vec::new();
    }
    let key = custom_key(e);
    let details = e.get("details").and_then(object_of);
    let field = |name: &str| {
        details
            .and_then(|d| d.get(name))
            .and_then(Value::as_str)
            .map(js_trim)
    };
    let base = || Base {
        at: ts.and_then(date_ms),
        id: read.id.clone(),
        key: key.clone(),
        ts: ts.map(str::to_owned),
    };
    match e.get("customType").and_then(Value::as_str) {
        Some(SKILL_PROMPT) => {
            // The user's `/skill:<name>` invocation: what they typed, never the skill's text the agent sends in its place.
            let skill = field("name");
            let mut said = base().entry(
                Role::User,
                skill_typed_text(field("prompt"), skill, field("args")),
            );
            said.skill = skill.map(str::to_owned);
            return vec![said];
        }
        Some(IRC_INCOMING) => {
            // Another agent's message (overlordd's notices included): its words and who sent them, never the agent's
            // wrapper around them; one whose details hold no words shows its text as a notice, as in the web's
            // `messageEntries`.
            if let Some(message) = field("message") {
                let mut said = base().entry(Role::Irc, message.to_owned());
                said.from = Some(field("fromLabel").map_or_else(
                    || format!("agent {}", field("from").unwrap_or("?")),
                    str::to_owned,
                ));
                return vec![said];
            }
        }
        _ => {}
    }
    let content = e.get("content").and_then(Value::as_str).map(js_trim);
    match content {
        Some(text) if notice_shown(e.get("customType"), internal) && !text.is_empty() => {
            vec![TranscriptEntry {
                id: read.id.clone(),
                role: Role::Notice,
                text: text.to_owned(),
                ts: ts.map(str::to_owned),
                at: ts.and_then(date_ms),
                key,
                call: None,
                error: None,
                images: Vec::new(),
                card: None,
                lens: None,
                compaction: None,
                skill: None,
                steering: false,
                from: None,
                sent: None,
                sent_named: None,
            }]
        }
        _ => Vec::new(),
    }
}

/// What the user typed for a skill, each part already trimmed: omp's `prompt` (the whole message, the skill where they
/// put it), else, from an omp that records only the skill and the words around it, `/skill:<name>` leading them.
/// Mirrors `typedText` in `packages/core/src/chat/fold.ts`.
fn skill_typed_text(prompt: Option<&str>, skill: Option<&str>, args: Option<&str>) -> String {
    if let Some(typed) = prompt.filter(|p| !p.is_empty()) {
        return typed.to_owned();
    }
    let words = args.unwrap_or("");
    match skill {
        None => words.to_owned(),
        Some(name) if words.is_empty() => format!("/skill:{name}"),
        Some(name) => format!("/skill:{name} {words}"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::{
        CompactionOutcome, ReadEntry, Role, entries_of, form_problem, message_entries, object_of,
    };
    use crate::session_files::cursor::Cursor;

    /// the user's answer to an ask, steered into a running turn, as the session file writes it: its entry says it was
    /// steered, so the chat draws it where it landed; a prompt's entry says nothing of it.
    #[test]
    fn a_steered_message_says_so() {
        let steered = json!({
            "role": "user",
            "content": [{ "type": "text", "text": "[ask toolu_01] the user answered your ask:\n- Look: Accent" }],
            "steering": true,
            "attribution": "user",
            "timestamp": 1_796_480_255_203_u64,
        });
        let entries = message_entries(
            steered.as_object().unwrap(),
            Some("15f8b45c"),
            None,
            Path::new("/"),
        );
        assert_eq!(
            serde_json::to_value(&entries[0]).unwrap()["steering"],
            json!(true)
        );
        let mut prompted = steered.clone();
        prompted.as_object_mut().unwrap().remove("steering");
        let entries = message_entries(
            prompted.as_object().unwrap(),
            Some("15f8b45c"),
            None,
            Path::new("/"),
        );
        assert_eq!(
            serde_json::to_value(&entries[0]).unwrap().get("steering"),
            None
        );
    }

    /// The ask's rule, row for row as the extension and the web hold it
    /// (`overlord-core/tests/fixtures/lead-rules.json`).
    #[test]
    fn form_problem_rows_are_the_shared_fixtures() {
        let rules: Value = serde_json::from_str(include_str!(
            "../../../overlord-core/tests/fixtures/lead-rules.json"
        ))
        .unwrap();
        for row in rules["form"].as_array().unwrap() {
            let html = row["html"].as_str().unwrap();
            assert_eq!(
                form_problem(html).as_deref(),
                row["problem"].as_str(),
                "{html:?}"
            );
        }
    }

    /// A `lens_set` call (MCP-named or bare) draws a chat lens in place of its tool line exactly when it is a chat lens
    /// with a good id and title; a dashboard lens stays a tool line, and a shown one's result is not drawn.
    #[test]
    fn a_chat_lens_call_draws_a_lens_and_its_result_is_not_drawn() {
        let entries_of_call = |name: &str, args: Value| -> Vec<Value> {
            let m = json!({
                "role": "assistant",
                "content": [{"type": "toolCall", "id": "toolu_9", "name": name, "arguments": args}],
            });
            message_entries(m.as_object().unwrap(), Some("e1"), None, Path::new("/"))
                .iter()
                .map(|e| serde_json::to_value(e).unwrap())
                .collect()
        };
        for name in ["mcp__overlord_lens_set", "lens_set"] {
            let drawn = entries_of_call(
                name,
                json!({"id": "plan", "title": " Plan ", "placement": "chat", "body": "<p>x</p>"}),
            );
            assert_eq!(drawn[0]["role"], json!("lens"), "{name}");
            assert_eq!(drawn[0]["call"], json!({"id": "toolu_9", "name": name}));
            assert_eq!(drawn[0]["lens"], json!({"id": "plan", "title": "Plan"}));
            assert_eq!(drawn[0]["text"], json!("Plan"));
            for refused in [
                json!({"id": "plan", "title": "Plan", "body": "<p>x</p>"}),
                json!({"id": "plan", "title": "Plan", "placement": "dashboard"}),
                json!({"id": "Plan", "title": "Plan", "placement": "chat"}),
                json!({"id": "plan", "title": "  ", "placement": "chat"}),
            ] {
                let drawn = entries_of_call(name, refused.clone());
                assert_eq!(drawn[0]["role"], json!("tool"), "{refused}");
                assert_eq!(drawn[0].get("lens"), None);
            }
            let result = json!({
                "role": "toolResult", "toolCallId": "toolu_9", "toolName": name,
                "content": [{"type": "text", "text": "{}"}],
            });
            let drawn = message_entries(
                result.as_object().unwrap(),
                Some("e2"),
                None,
                Path::new("/"),
            );
            assert_eq!(drawn.len(), 0, "a lens's tool result is not drawn");
            let failed = json!({
                "role": "toolResult", "toolCallId": "toolu_9", "toolName": name, "isError": true,
                "content": [{"type": "text", "text": "refused"}],
            });
            let drawn = message_entries(
                failed.as_object().unwrap(),
                Some("e3"),
                None,
                Path::new("/"),
            );
            assert_eq!(
                drawn.len(),
                1,
                "a refused lens call keeps its failed result"
            );
        }
    }

    /// A `question` call stays a tool line, never a lens; its result that went through is not drawn, a failed one is.
    #[test]
    fn a_question_call_is_a_tool_line_and_its_good_result_is_not_drawn() {
        let call = json!({
            "role": "assistant",
            "content": [{"type": "toolCall", "id": "q1", "name": "question",
                         "arguments": {"id": "ship", "title": "Ship?", "placement": "chat"}}],
        });
        let drawn = message_entries(call.as_object().unwrap(), Some("e1"), None, Path::new("/"));
        assert_eq!(
            serde_json::to_value(&drawn[0]).unwrap()["role"],
            json!("tool")
        );
        let result = |failed: bool| {
            let m = json!({"role": "toolResult", "toolCallId": "q1", "toolName": "question",
                           "isError": failed, "content": [{"type": "text", "text": "{}"}]});
            message_entries(m.as_object().unwrap(), Some("e2"), None, Path::new("/")).len()
        };
        assert_eq!((result(false), result(true)), (0, 1));
    }

    fn custom(details: &Value) -> ReadEntry {
        ReadEntry {
            line: 1,
            id: Some("e1".to_owned()),
            entry: object_of(&json!({
                "type": "custom_message",
                "customType": "irc:incoming",
                "display": true,
                "content": "<irc>\nIncoming IRC message from agent `87701`: …",
                "details": details,
                "timestamp": "2026-12-05T14:46:29.964Z",
            }))
            .unwrap()
            .clone(),
            after: Cursor::default(),
        }
    }

    fn write_call(path: &str, content: &Value) -> Vec<serde_json::Value> {
        let m = json!({
            "role": "assistant",
            "content": [{
                "type": "toolCall",
                "id": "call_1",
                "name": "write",
                "arguments": { "path": path, "content": content },
            }],
            "timestamp": 1_796_480_255_203_u64,
        });
        message_entries(m.as_object().unwrap(), Some("e1"), None, Path::new("/"))
            .iter()
            .map(|e| serde_json::to_value(e).unwrap())
            .collect()
    }

    /// A report to the lead is a `write` to `agent://<pid>`: its tool line keeps the address only, so the words and the
    /// recipient ride on the entry as typed fields.
    #[test]
    fn a_write_to_an_agent_carries_its_words_and_recipient() {
        let entries = write_call("agent://4242", &json!("Done: the login redirect is fixed."));
        assert_eq!(entries[0]["text"], "write: agent://4242");
        assert_eq!(
            entries[0]["sent"],
            json!({ "pid": 4242, "text": "Done: the login redirect is fixed." })
        );
    }

    /// omp's `write` also takes `agent://<name>`: the same message, its recipient named as the sender wrote it.
    #[test]
    fn a_write_to_an_agent_by_name_carries_its_words_and_recipients_name() {
        let entries = write_call("agent://ReviewOverlord52", &json!("Review #58, please."));
        assert_eq!(entries[0]["text"], "write: agent://ReviewOverlord52");
        assert_eq!(
            entries[0]["sent_named"],
            json!({ "name": "ReviewOverlord52", "text": "Review #58, please." })
        );
        assert_eq!(entries[0].get("sent"), None);
        let nested = write_call("agent://Lead.Scout-2_b", &json!("hi"));
        assert_eq!(nested[0]["sent_named"]["name"], "Lead.Scout-2_b");
    }

    #[test]
    fn only_a_write_to_an_agents_own_address_with_words_is_a_message() {
        for (path, content) in [
            ("agent://4242/sub", json!("hi")),
            ("agent://Lead/model", json!("opus")),
            ("agent://peers", json!("hi")),
            ("agent://Lead?progress", json!("hi")),
            ("agent://9a", json!("hi")),
            ("agent://", json!("hi")),
            ("src/a.ts", json!("hi")),
            ("agent://4242", json!("  \n")),
            ("agent://Lead", json!("  \n")),
            ("agent://4242", json!(null)),
        ] {
            let entries = write_call(path, &content);
            assert_eq!(entries[0].get("sent"), None, "{path}");
            assert_eq!(entries[0].get("sent_named"), None, "{path}");
        }
    }

    #[test]
    fn an_irc_message_is_its_words_from_its_sender_even_without_harness_notices() {
        let read = custom(
            &json!({"id": "x", "from": "87701", "fromLabel": "overlord", "message": "[merge] s\nfrom overlord\n"}),
        );
        let entries = entries_of(&read, Path::new("/blobs"), false);
        assert_eq!(entries.len(), 1);
        let json = serde_json::to_value(&entries[0]).unwrap();
        assert_eq!(json["role"], "irc");
        assert_eq!(json["from"], "overlord");
        assert_eq!(json["text"], "[merge] s\nfrom overlord");
    }

    #[test]
    fn an_irc_message_from_an_unnamed_peer_names_its_pid() {
        let read = custom(&json!({"id": "x", "from": "87701", "message": "hi"}));
        let entries = entries_of(&read, Path::new("/blobs"), false);
        assert_eq!(entries[0].from.as_deref(), Some("agent 87701"));
    }

    /// A session line of `type`: a `ReadEntry` with that entry object.
    fn line(entry: &Value) -> ReadEntry {
        ReadEntry {
            after: Cursor::default(),
            entry: object_of(entry).unwrap().clone(),
            id: entry.get("id").and_then(Value::as_str).map(str::to_owned),
            line: 1,
        }
    }

    /// A `compaction` session line draws one entry: the method, the tokens before → after, the summary and the
    /// warning, as the session file records them.
    #[test]
    fn a_compaction_line_draws_its_method_tokens_summary_and_warning() {
        let read = line(&json!({
            "type": "compaction",
            "id": "e1",
            "parentId": "e0",
            "timestamp": "2026-12-05T14:46:29.964Z",
            "summary": "The earlier conversation, summarised.",
            "shortSummary": "earlier",
            "firstKeptEntryId": "e9",
            "tokensBefore": 48_210,
            "tokensAfter": 12_300,
            "method": "snapcompact",
            "warning": "freed too little to continue",
        }));
        let entries = entries_of(&read, Path::new("/blobs"), false);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].role, Role::Compaction);
        let compaction = entries[0].compaction.as_ref().unwrap();
        assert_eq!(compaction.method.as_deref(), Some("snapcompact"));
        assert_eq!(compaction.tokens_before, Some(48_210));
        assert_eq!(compaction.tokens_after, Some(12_300));
        assert_eq!(compaction.outcome, Some(CompactionOutcome::Done));
        assert_eq!(
            compaction.summary.as_deref(),
            Some("The earlier conversation, summarised.")
        );
        assert_eq!(
            compaction.warning.as_deref(),
            Some("freed too little to continue")
        );
        // The one-line fallback another reader shows.
        assert_eq!(
            entries[0].text,
            "Compacted the conversation (snapcompact): 48210 → 12300 tokens (with a warning)"
        );
    }

    /// A legacy compaction line (no method, no `tokensAfter`) still draws, with the fields it has.
    #[test]
    fn a_legacy_compaction_line_draws_what_it_carries() {
        let read = line(&json!({
            "type": "compaction",
            "id": "e2",
            "timestamp": "2026-11-01T00:00:00.000Z",
            "summary": "s",
            "firstKeptEntryId": "e1",
            "tokensBefore": 1_000,
        }));
        let entries = entries_of(&read, Path::new("/blobs"), false);
        let compaction = entries[0].compaction.as_ref().unwrap();
        assert_eq!(compaction.method, None);
        assert_eq!(compaction.tokens_before, Some(1_000));
        assert_eq!(compaction.tokens_after, None);
        assert_eq!(
            entries[0].text,
            "Compacted the conversation: 1000 tokens before"
        );
    }
}
