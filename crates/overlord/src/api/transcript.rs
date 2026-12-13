//! A session's conversation as the UIs show it, read from its session file: the one place
//! a UI-facing path parses the agent's format. Who said what, the thinking, one line per tool call and each call's
//! result (cut, never dropped), the main session's asks (`ask`, the form its `ask` tool shows the user) and ticket cards
//! (`card`, the tickets it reports on), whose results are not drawn, and the notices the agent shows: a turn that
//! stopped early, and the injected messages [`notice_shown`] lets through; usage records and hidden messages stay in
//! the file. Reads go through the session cursor (`session_files::cursor`), so a client asks only for what was appended
//! since its last read. A live message from the agent's event stream is drawn by the web client's copy of the
//! mapping (`packages/core/src/chat/fold.ts`), which `tests/fixtures/message-entries.json` keeps in step with
//! [`message_entries`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use overlord_core::json::{js_trim, slice_utf16, stringify};
use overlord_core::ticket_card::{Card, TICKET_CARD, card_line, card_of};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use std::ops::Not;

use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::api::session_tree::LiveBranch;
use crate::date_parse::date_parse;
use crate::session_files::cursor::{
    Cursor, ReadEntry, ReadResult, read_session, read_session_before,
};
use crate::session_files::entry::{Entry, IRC_INCOMING, object_of};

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
    /// A message another agent sent the session over omp's IRC: overlordd's notices, another session's message.
    Irc,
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
            Role::Irc => "irc",
        }
    }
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
    /// The skill a user's `/skill:<name> <args>` invoked; its `text` is the `<args>` typed.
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

/// One transcript read.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Transcript {
    pub entries: Vec<TranscriptEntry>,
    /// Pass back as `after` to read only what came since.
    pub next: String,
    /// Pass back as `before` to read the page above this one; `None` when this page starts at the top of the session
    /// file, and on a read that continues an `after`.
    #[schema(required = true)]
    pub before: Option<String>,
    /// Why the given `after` or `before` was dropped (the file was rewritten under it); `None` when it was used as is.
    #[schema(required = true)]
    pub reset: Option<String>,
    /// Lines of the session file above this read's first line.
    pub above: u64,
    /// Lines of the session file up to `next`: the whole file's, for a read that reached its end.
    pub lines: u64,
    pub session: String,
}

/// A transcript cursor, and how many entries of the session lines after it the client already holds: an SSE `entry`
/// frame's id inside a line that shows several entries (a turn's thinking, text and tool calls), so a stream dropped
/// mid-line resumes at the next entry.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EntryCursor {
    pub offset: u64,
    pub line: u64,
    pub entry: Option<String>,
    /// Entries past the cursor the client holds; 0 for none (TS: absent).
    pub held: usize,
}

impl EntryCursor {
    /// The session cursor alone.
    pub fn cursor(&self) -> Cursor {
        Cursor {
            offset: self.offset,
            line: self.line,
            entry: self.entry.clone(),
        }
    }

    /// `cursor` holding `held` entries past it.
    pub fn of(cursor: &Cursor, held: usize) -> EntryCursor {
        EntryCursor {
            offset: cursor.offset,
            line: cursor.line,
            entry: cursor.entry.clone(),
            held,
        }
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

/// What a cursor's entry id escapes: a line break would end the SSE `id:` line it rides in, and `%` is the escape.
const ESCAPED: &AsciiSet = &CONTROLS.add(b'%');

/// A cursor as the API hands it out: `offset:line:entry`, or `offset:line.held:entry` when it holds entries past it.
/// The entry id is the session file's, percent-encoded where it holds a control character or a `%`.
pub fn encode_cursor(c: &EntryCursor) -> String {
    let held = if c.held == 0 {
        String::new()
    } else {
        format!(".{}", c.held)
    };
    format!(
        "{}:{}{held}:{}",
        c.offset,
        c.line,
        utf8_percent_encode(c.entry.as_deref().unwrap_or(""), ESCAPED)
    )
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The cursor an `after` names; `None` for anything [`encode_cursor`] cannot have written.
pub fn decode_cursor(text: &str) -> Option<EntryCursor> {
    let (offset, rest) = text.split_once(':')?;
    let (line, entry) = rest.split_once(':')?;
    let (line, held) = match line.split_once('.') {
        Some((line, held)) => {
            if !digits(held) || held.starts_with('0') {
                return None;
            }
            (line, held.parse().ok()?)
        }
        None => (line, 0),
    };
    if !digits(offset) || !digits(line) {
        return None;
    }
    Some(EntryCursor {
        offset: offset.parse().ok()?,
        line: line.parse().ok()?,
        entry: match entry {
            "" => None,
            entry => Some(percent_decode_str(entry).decode_utf8().ok()?.into_owned()),
        },
        held,
    })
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

/// A call the chat draws as its own entry, an ask or a ticket card, in place of its tool line.
fn shown_of(block: &Entry, base: &Base) -> Option<TranscriptEntry> {
    let call_id = string_of(block, "id");
    if let Some(html) = ask_of(block) {
        let mut e = base.entry(Role::Ask, html);
        e.call = Some(call(call_id, ASK));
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

/// A tool result, except a shown ask's or ticket card's that went through.
fn result_entries(m: &Entry, base: &Base, blobs: &Path) -> Vec<TranscriptEntry> {
    let tool = m.get("toolName").and_then(Value::as_str);
    let failed = m.get("isError") == Some(&Value::Bool(true));
    // A shown ask's or card's result says nothing the user needs: its card replaces it. A refused one stays, as a failed
    // call.
    if matches!(tool, Some(ASK | TICKET_CARD)) && !failed {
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
        Some("custom_message") => {
            // What the agent shows of an injected message; `display: false` ones stay hidden, as in the agent.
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
                    // The user's `/skill:<name> <args>`: what they typed, never the skill's text the agent sends in
                    // its place.
                    let mut said = base().entry(Role::User, field("args").unwrap_or("").to_owned());
                    said.skill = field("name").map(str::to_owned);
                    return vec![said];
                }
                Some(IRC_INCOMING) => {
                    // Another agent's message (overlordd's notices included): its words and who sent them, never the
                    // agent's wrapper around them; one whose details hold no words shows its text as a notice, as in
                    // the web's `messageEntries`.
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
        Some("message") => e
            .get("message")
            .and_then(object_of)
            .map_or_else(Vec::new, |m| {
                message_entries(m, read.id.as_deref(), ts, blobs)
            }),
        _ => Vec::new(),
    }
}

/// Whether `cursor` fits a session file the agent has not written yet: the agent names the file when the session starts
/// but writes it only after the first prompt, so until then the conversation is empty and only the start of the file
/// fits it.
pub fn fits_unwritten(cursor: Option<&EntryCursor>) -> bool {
    cursor.is_none_or(|c| c.offset == 0 && c.held == 0)
}

/// The session file's lines after `after` (its tail window without one); `None` when it cannot be read.
pub fn read_transcript_file(session: &str, after: Option<&EntryCursor>) -> Option<ReadResult> {
    read_session(Path::new(session), after.map(EntryCursor::cursor).as_ref())
}

/// Every line of the file, as one read; `None` when it cannot be read.
fn read_whole_file(session: &str) -> Option<ReadResult> {
    let path = Path::new(session);
    let mut at = Cursor::default();
    let mut whole = read_session(path, Some(&at))?;
    while whole.next.offset != at.offset && whole.reset.is_none() {
        at = whole.next.clone();
        let Some(more) = read_session(path, Some(&at)) else {
            break;
        };
        whole.entries.extend(more.entries);
        whole.next = more.next;
        whole.reset = more.reset;
    }
    Some(whole)
}

/// The entries on the path from the conversation's root to its leaf.
enum Branch {
    /// The ids on it among the lines read, and the first of its entries above them (`None` once it reached the root).
    On {
        path: HashSet<String>,
        above: Option<String>,
    },
    /// The leaf is not among the lines read: it lies before a tail window.
    LeafOutside,
    /// A line without `parentId`: a file that does not record a tree, read as one straight conversation.
    Straight,
}

/// The branch the conversation is on: the live leaf when the agent said it, else the leaf the file's last line leaves
/// (its `activeLeafId` when it has one, else its own id), walked up through `parentId`.
fn active_branch(read: &ReadResult, live: Option<&LiveBranch>) -> Branch {
    let Some(mut parents) = parents_of(read) else {
        return Branch::Straight;
    };
    let file_leaf = read
        .entries
        .iter()
        .rev()
        .find(|line| line.id.is_some() && !is_header(line))
        .and_then(|line| match line.entry.get("activeLeafId") {
            Some(Value::String(leaf)) => Some(leaf.as_str()),
            Some(Value::Null) => None,
            _ => line.id.as_deref(),
        });
    if let Some(live) = live {
        for (id, parent) in &live.held {
            parents.insert(id, parent.as_deref());
        }
    }
    let leaf = live.map_or(file_leaf, |l| l.leaf.as_deref());
    if leaf.is_some_and(|id| !parents.contains_key(id)) {
        return Branch::LeafOutside;
    }
    let (path, above) = walk_up(&parents, leaf);
    Branch::On { path, above }
}

/// The file's header line (`type: "session"`), which sits outside the conversation's tree.
fn is_header(line: &ReadEntry) -> bool {
    line.entry.get("type").and_then(Value::as_str) == Some("session")
}

/// Each line's parent among `read`'s lines, by id; `None` when a line has no `parentId`: a file that does not record a
/// tree.
fn parents_of(read: &ReadResult) -> Option<HashMap<&str, Option<&str>>> {
    let mut parents = HashMap::new();
    for line in &read.entries {
        let Some(id) = line.id.as_deref() else {
            continue;
        };
        if is_header(line) {
            continue;
        }
        match line.entry.get("parentId") {
            Some(Value::String(parent)) => parents.insert(id, Some(parent.as_str())),
            Some(Value::Null) => parents.insert(id, None),
            _ => return None,
        };
    }
    Some(parents)
}

/// The branch from `leaf` up through `parents`: the ids on it that `parents` holds, and the first id it reaches that
/// `parents` does not hold (`None` once it reached the root).
fn walk_up(
    parents: &HashMap<&str, Option<&str>>,
    leaf: Option<&str>,
) -> (HashSet<String>, Option<String>) {
    let mut path = HashSet::new();
    let mut at = leaf;
    while let Some(id) = at {
        let Some(parent) = parents.get(id) else {
            return (path, Some(id.to_owned()));
        };
        if !path.insert(id.to_owned()) {
            break;
        }
        at = *parent;
    }
    (path, None)
}

/// `read` with only the lines of `path` (and the lines without an id, the header among them).
fn keep_on(mut read: ReadResult, path: &HashSet<String>) -> ReadResult {
    read.entries
        .retain(|line| line.id.as_deref().is_none_or(|id| path.contains(id)) || is_header(line));
    read
}

/// `read` without the lines of branches the conversation left: a rewind keeps them in the file, the conversation does
/// not show them. A leaf before the tail window reads the whole file to find its branch. With the branch's first entry
/// above the lines read, where the page above them picks it up.
fn on_active_branch(
    session: &str,
    read: ReadResult,
    live: Option<&LiveBranch>,
) -> (ReadResult, Option<String>) {
    let (read, path, above) = match active_branch(&read, live) {
        Branch::Straight => return (read, None),
        Branch::On { path, above } => (read, path, above),
        Branch::LeafOutside => {
            let Some(whole) = read_whole_file(session) else {
                return (read, None);
            };
            match active_branch(&whole, live) {
                Branch::On { path, above } => (whole, path, above),
                Branch::LeafOutside | Branch::Straight => return (read, None),
            }
        }
    };
    (keep_on(read, &path), above)
}

/// `read`, a page above lines already read, with only the lines of the branch that runs up from `seed` (the branch's
/// first entry above the later page); every line when there is no seed (the root was reached, or the file records no
/// tree). With the branch's first entry above this page.
fn on_branch_from(read: ReadResult, seed: Option<&str>) -> (ReadResult, Option<String>) {
    let Some(seed) = seed else {
        return (read, None);
    };
    let Some((path, above)) = parents_of(&read).map(|parents| walk_up(&parents, Some(seed))) else {
        return (read, None);
    };
    (keep_on(read, &path), above)
}

/// The cursor a client passes back as `before` for the page above a read that started at `start`, carrying the branch
/// entry that page continues from; `None` at the top of the file.
fn page_above(start: &Cursor, above: Option<String>) -> Option<String> {
    (start.offset > 0).then(|| {
        encode_cursor(&EntryCursor {
            offset: start.offset,
            line: start.line,
            entry: above,
            held: 0,
        })
    })
}

/// The entries `read`'s lines draw.
fn drawn(session: &str, read: &ReadResult, internal: bool) -> Vec<TranscriptEntry> {
    let blobs = blob_dir(Path::new(session));
    read.entries
        .iter()
        .flat_map(|r| entries_of(r, &blobs, internal))
        .collect()
}

/// A transcript answer of `entries`, which `read` drew.
fn answer(
    session: &str,
    read: ReadResult,
    entries: Vec<TranscriptEntry>,
    before: Option<String>,
) -> Transcript {
    Transcript {
        entries,
        next: encode_cursor(&EntryCursor::of(&read.next, 0)),
        before,
        reset: read.reset,
        above: read.start.line,
        lines: read.next.line,
        session: session.to_owned(),
    }
}

/// The answer for a session file that cannot be read: an empty conversation, reset when `at` named a place in it.
fn unreadable(session: &str, at: Option<&EntryCursor>) -> Transcript {
    Transcript {
        entries: Vec::new(),
        next: encode_cursor(&EntryCursor::default()),
        before: None,
        reset: (!fits_unwritten(at)).then(|| "the session file is gone".to_owned()),
        above: 0,
        lines: 0,
        session: session.to_owned(),
    }
}

/// The page of the session's conversation that ends where `before` (a `before` this API handed out) starts, on the
/// branch the later pages are on: the [`FIRST_WINDOW`] of the file above it, or as many more as it takes to find an
/// entry to draw (a page of a branch the conversation left draws nothing). A `before` the file no longer fits reads
/// nothing and says why in `reset`. Harness notices show only when `internal`.
///
/// [`FIRST_WINDOW`]: crate::session_files::cursor::FIRST_WINDOW
pub fn transcript_before(session: &str, before: &EntryCursor, internal: bool) -> Transcript {
    let path = Path::new(session);
    let mut end = before.cursor();
    let mut seed = before.entry.clone();
    loop {
        let Some(read) = read_session_before(path, &end) else {
            return unreadable(session, Some(before));
        };
        if read.reset.is_some() {
            return answer(session, read, Vec::new(), None);
        }
        let (read, above) = on_branch_from(read, seed.as_deref());
        let entries = drawn(session, &read, internal);
        if !entries.is_empty() || read.start.offset == 0 {
            let before = page_above(&read.start, above);
            return answer(session, read, entries, before);
        }
        end = read.start.clone();
        seed = above;
    }
}

/// The session's entries after `after`, or its recent tail without one, on the branch its file leaves
/// ([`transcript_of`]). The entries `after` holds are left out, unless the file was rewritten under it.
pub fn transcript(session: &str, after: Option<&EntryCursor>, internal: bool) -> Transcript {
    transcript_of(
        session,
        after,
        internal,
        read_transcript_file(session, after),
        None,
    )
}

/// A transcript from `read` (what [`read_transcript_file`] read), or an empty conversation when it is `None`: reset
/// when `after` named a place in a file that is gone. A read without `after` (or whose `after` the file no longer fits)
/// keeps only the branch the conversation is on, the one `live` names or else the file's last leaf, and says where the
/// page above it starts; an incremental read holds what the agent appended since, which is on it. Harness notices show
/// only when `internal`.
pub fn transcript_of(
    session: &str,
    after: Option<&EntryCursor>,
    internal: bool,
    read: Option<ReadResult>,
    live: Option<&LiveBranch>,
) -> Transcript {
    let Some(read) = read else {
        return unreadable(session, after);
    };
    let continued = after.filter(|_| read.reset.is_none());
    if let Some(after) = continued {
        let mut entries = drawn(session, &read, internal);
        entries.drain(..after.held.min(entries.len()));
        return answer(session, read, entries, None);
    }
    let (read, above) = on_active_branch(session, read, live);
    let entries = drawn(session, &read, internal);
    let before = page_above(&read.start, above);
    answer(session, read, entries, before)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::{Cursor, ReadEntry, entries_of, form_problem, message_entries, object_of};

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
}
