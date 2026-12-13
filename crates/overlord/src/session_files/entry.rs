//! Reading an agent's session file (the jsonl `snapshot` records in the db): how recent
//! its last turn is (the supervisor's cost guard), what it last said it was doing (the progress note), and whether its
//! tail carries a provider error (the main session's incident alerts).
//!
//! The file belongs to a live agent and grows under us: every line is parsed on its own, and a line cut in half at the
//! read boundary, or not JSON at all, is skipped rather than failing the pass. Only the tail is read: a session that
//! has been running for hours is megabytes, and nothing here needs its start, except [`irc_traffic`].

use overlord_core::json::slice_utf16;
use std::fs::File;
use std::os::unix::fs::FileExt as _;
use std::path::Path;

use overlord_core::state::parse_ts;
use serde_json::{Map, Value};

/// One session line, parsed.
pub type Entry = Map<String, Value>;

/// Bytes of the session tail read per agent: the agent writes one line per event, a turn is a handful of lines.
pub const TAIL_BYTES: u64 = 256 * 1024;
/// At most this many of the tail's lines are kept.
pub const TAIL_LINES: usize = 400;

/// A provider error's text is cut to this many UTF-16 units (TS `slice(0, 300)`).
const MAX_MESSAGE: usize = 300;

/// A session's newest turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// Epoch seconds of the entry's timestamp: an entry without one is never a turn.
    pub ts: f64,
    pub line: String,
}

/// The provider error a session's tail ends on.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderError {
    /// The provider's own words, truncated: what the main session is shown, verbatim.
    pub message: String,
    pub model: Option<String>,
    /// `errorStatus` when the entry carries one (502, 429, …), else an `HTTP <nnn>` the message names.
    pub status: Option<i64>,
    /// Consecutive error entries at the tail with this same message.
    pub retries: u32,
    /// Epoch seconds of the first of those entries.
    pub since: Option<f64>,
}

/// Epoch seconds of the entry's `timestamp`; `None` when it has none (or one that does not parse).
pub fn entry_ts(e: &Entry) -> Option<f64> {
    let text = e
        .get("timestamp")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())?;
    parse_ts(text).ok().filter(|ts| ts.is_finite())
}

/// Up to `length` bytes of `file` from `start`: fewer at the end of the file.
pub(crate) fn read_at(file: &File, start: u64, length: u64) -> std::io::Result<Vec<u8>> {
    let length = usize::try_from(length).map_err(std::io::Error::other)?;
    let mut buf = vec![0; length];
    let mut got = 0;
    while let Some(rest) = buf.get_mut(got..).filter(|rest| !rest.is_empty()) {
        let offset = start.saturating_add(u64::try_from(got).map_err(std::io::Error::other)?);
        match file.read_at(rest, offset) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    buf.truncate(got);
    Ok(buf)
}

/// The last [`TAIL_LINES`] complete lines of a file, oldest first; `[]` for a missing or empty file.
pub fn tail_lines(path: &Path) -> Vec<String> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Vec::new();
    };
    let size = meta.len();
    let want = size.min(TAIL_BYTES);
    if want == 0 {
        return Vec::new();
    }
    let Ok(buf) = File::open(path).and_then(|file| read_at(&file, size - want, want)) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = String::from_utf8_lossy(&buf)
        .split('\n')
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    // A read that started mid-line leaves a fragment first; it is not a whole entry.
    if want < size && !lines.is_empty() {
        lines.remove(0);
    }
    let skip = lines.len().saturating_sub(TAIL_LINES);
    lines.split_off(skip)
}

/// A value as an object entry; `None` for anything else, arrays included.
pub fn object_of(v: &Value) -> Option<&Entry> {
    v.as_object()
}

/// One line as an object entry; `None` for a fragment, a non-object, or anything not JSON.
pub fn as_entry(line: &str) -> Option<Entry> {
    match serde_json::from_str(line) {
        Ok(Value::Object(e)) => Some(e),
        _ => None,
    }
}

/// A non-empty string.
fn str_of(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// The message object of a `type: message` entry, whose runtime fields some entries keep at the top.
pub fn fields(e: &Entry) -> &Entry {
    e.get("message").and_then(object_of).unwrap_or(e)
}

/// Whether the entry (its fields) carries a `stopReason` at all: results and keepalives do not.
fn has_stop_reason(f: &Entry) -> bool {
    f.contains_key("stopReason")
}

/// The provider's error text when the entry ended its turn on one, trimmed.
fn provider_error(f: &Entry) -> Option<String> {
    if f.get("stopReason").and_then(Value::as_str) != Some("error") {
        return None;
    }
    str_of(f.get("errorMessage"))
        .or_else(|| str_of(f.get("error")))
        .map(|msg| msg.trim().to_owned())
}

/// The session's newest turn: its last entry that carries a timestamp.
pub fn newest_turn(path: &Path) -> Option<Turn> {
    tail_lines(path).into_iter().rev().find_map(|line| {
        let ts = as_entry(&line).as_ref().and_then(entry_ts)?;
        Some(Turn { ts, line })
    })
}

/// Whether `c` is a word character of a JS regex (`\w`, ASCII).
fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The status `\bHTTP (\d{3})\b` names in `msg`: the first match's digits; `None` without one.
fn http_status(msg: &str) -> Option<i64> {
    const MAIN: &str = "HTTP ";
    msg.match_indices(MAIN).find_map(|(at, _)| {
        let before = msg.get(..at).and_then(|s| s.chars().next_back());
        if before.is_some_and(word_char) {
            return None;
        }
        let rest = msg.get(at + MAIN.len()..)?;
        let digits = rest
            .get(..3)
            .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
        if rest.get(3..)?.chars().next().is_some_and(word_char) {
            return None;
        }
        digits.parse().ok()
    })
}

/// The entry's `errorStatus` when it is a number, else the `HTTP <nnn>` its message names; `None` for neither (or 0).
fn status_of(f: &Entry, msg: &str) -> Option<i64> {
    if let Some(s) = f.get("errorStatus").filter(|s| s.is_number()) {
        return s.as_i64();
    }
    http_status(msg).filter(|&n| n > 0)
}

/// How many consecutive error entries carrying `message` end at index `from`, and when the first started.
fn run_of(entries: &[Entry], from: usize, message: &str) -> (u32, Option<f64>) {
    let mut retries = 0;
    let mut since = None;
    for e in entries.iter().take(from + 1).rev() {
        let f = fields(e);
        let Some(msg) = provider_error(f) else {
            if has_stop_reason(f) {
                break; // a clean turn ends the run
            }
            continue; // results and keepalives between the errors
        };
        if slice_utf16(&msg, MAX_MESSAGE) != message {
            break;
        }
        retries += 1;
        since = entry_ts(e).or(since);
    }
    (retries, since)
}

/// The provider error the session's tail ends on, or `None`. Tool results and other entries without a `stopReason`
/// are stepped over; a clean end means the session recovered; a last error older than `window` seconds is stale rather
/// than live. `retries` counts the consecutive error entries carrying that same error.
pub fn tail_error(path: &Path, now: f64, window: f64) -> Option<ProviderError> {
    let entries: Vec<Entry> = tail_lines(path)
        .iter()
        .filter_map(|l| as_entry(l))
        .collect();
    // The last entry that ends a turn, either way: a result or keepalive written after an error must not hide it.
    let at = entries.iter().rposition(|e| has_stop_reason(fields(e)))?;
    let last = entries.get(at)?;
    let f = fields(last);
    let raw = provider_error(f)?;
    if entry_ts(last).is_some_and(|ts| now - ts > window) {
        return None;
    }
    let message = slice_utf16(&raw, MAX_MESSAGE);
    let (retries, since) = run_of(&entries, at, message);
    Some(ProviderError {
        message: message.to_owned(),
        model: str_of(f.get("model"))
            .or_else(|| str_of(last.get("model")))
            .map(str::to_owned),
        status: status_of(f, &raw),
        retries,
        since,
    })
}

/// The injected message another agent's IRC message is: its words and sender in `details` (`message`, `fromLabel`,
/// `from`).
pub const IRC_INCOMING: &str = "irc:incoming";

/// One IRC message the session received: when, the sender's label (a session's name, `overlord` for overlordd's
/// notices), and its words.
#[derive(Debug, Clone, PartialEq)]
pub struct IrcMessage {
    pub ts: f64,
    pub from_label: String,
    pub message: String,
}

/// The IRC messages the session's tail received after `since`, oldest first; one without a timestamp or a sender's
/// label is skipped.
pub fn irc_messages_after(path: &Path, since: f64) -> Vec<IrcMessage> {
    tail_lines(path)
        .iter()
        .filter_map(|l| as_entry(l))
        .filter_map(|e| irc_received(&e))
        .filter(|m| m.ts > since)
        .collect()
}

fn irc_received(e: &Entry) -> Option<IrcMessage> {
    if e.get("customType").and_then(Value::as_str) != Some(IRC_INCOMING) {
        return None;
    }
    let ts = entry_ts(e)?;
    let details = e.get("details").and_then(object_of)?;
    Some(IrcMessage {
        ts,
        from_label: str_of(details.get("fromLabel"))?.to_owned(),
        message: details
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
}

/// One message the session sent another agent with omp's `write agent://<pid>` and the mesh delivered: when, and the
/// receiver's label (its session's name).
#[derive(Debug, Clone, PartialEq)]
pub struct IrcSent {
    pub ts: f64,
    pub to_label: String,
}

/// A `write` tool result whose `details.message` is omp's typed send record (`op: send`, `toLabel`, `receipts`), with a
/// receipt saying the receiver's agent has it.
fn irc_sent(e: &Entry) -> Option<IrcSent> {
    let m = fields(e);
    if m.get("role").and_then(Value::as_str) != Some("toolResult")
        || m.get("toolName").and_then(Value::as_str) != Some("write")
        || m.get("isError").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let send = m
        .get("details")
        .and_then(object_of)?
        .get("message")
        .and_then(object_of)?;
    if send.get("op").and_then(Value::as_str) != Some("send") {
        return None;
    }
    let delivered = send
        .get("receipts")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|r| r.get("outcome").and_then(Value::as_str))
        .any(|o| crate::mesh::DELIVERED.contains(&o));
    if !delivered {
        return None;
    }
    Some(IrcSent {
        ts: entry_ts(e)?,
        to_label: str_of(send.get("toLabel"))?.to_owned(),
    })
}

/// Every IRC message a session file holds, received and sent, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IrcTraffic {
    pub received: Vec<IrcMessage>,
    pub sent: Vec<IrcSent>,
}

/// The whole file's [`IrcTraffic`], unlike the tail readers: a question asked before hours of large tool results still
/// counts. Only lines naming an IRC record are parsed; a missing file holds none.
pub fn irc_traffic(path: &Path) -> IrcTraffic {
    use std::io::BufRead as _;
    let mut traffic = IrcTraffic::default();
    let Ok(file) = File::open(path) else {
        return traffic;
    };
    let mut reader = std::io::BufReader::new(file);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        if let Ok(text) = std::str::from_utf8(&line)
            && (text.contains(IRC_INCOMING) || text.contains("toLabel"))
            && let Some(e) = as_entry(text)
        {
            if let Some(m) = irc_received(&e) {
                traffic.received.push(m);
            } else if let Some(s) = irc_sent(&e) {
                traffic.sent.push(s);
            }
        }
        line.clear();
    }
    traffic
}

/// The objects of a message's `content` array; `[]` when it has none.
pub fn content_of(m: &Entry) -> Vec<&Entry> {
    m.get("content")
        .and_then(Value::as_array)
        .map_or_default(|c| c.iter().filter_map(object_of).collect())
}

/// Every string a tool call's arguments hold, nested ones included (at most 4 levels down).
fn strings(v: &Value, depth: u32, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        _ if depth > 3 => {}
        Value::Array(items) => items.iter().for_each(|x| strings(x, depth + 1, out)),
        Value::Object(map) => map.values().for_each(|x| strings(x, depth + 1, out)),
        _ => {}
    }
}

/// Whether `c` may continue a path name (`[\w.-]`).
fn path_char(c: char) -> bool {
    word_char(c) || c == '.' || c == '-'
}

/// Where `text` names `dir` as a whole path (`dir` or `dir/…`, not `dir-2`); `None` when it does not.
fn path_at(text: &str, dir: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text.get(from..)?.find(dir) {
        let at = from + found;
        let next = text.get(at + dir.len()..).and_then(|s| s.chars().next());
        if !next.is_some_and(path_char) {
            return Some(at);
        }
        from = at
            + text
                .get(at..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
    }
    None
}

/// Which of `worktrees` the session is working in: the one its newest tool call naming any of them names first
/// (`cwd`, `path`, a command's `cd`), reading back from the tail. `None` when no tool call in the tail names one.
pub fn newest_worktree(path: &Path, worktrees: &[String]) -> Option<String> {
    if worktrees.is_empty() {
        return None;
    }
    for line in tail_lines(path).iter().rev() {
        let Some(e) = as_entry(line) else {
            continue;
        };
        if e.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let m = fields(&e);
        if m.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        for p in content_of(m).into_iter().rev() {
            if p.get("type").and_then(Value::as_str) != Some("toolCall") {
                continue;
            }
            let mut texts = Vec::new();
            if let Some(args) = p.get("arguments") {
                strings(args, 0, &mut texts);
            }
            for text in &texts {
                let first = worktrees
                    .iter()
                    .filter_map(|dir| path_at(text, dir).map(|at| (at, dir)))
                    .min_by_key(|&(at, _)| at);
                if let Some((_, dir)) = first {
                    return Some(dir.clone());
                }
            }
        }
    }
    None
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{
        IrcTraffic, ProviderError, TAIL_BYTES, TAIL_LINES, irc_messages_after, irc_traffic,
        newest_turn, newest_worktree, tail_error, tail_lines,
    };

    fn session(dir: &TempDir, lines: &[Value]) -> PathBuf {
        let path = dir.path().join("s.jsonl");
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        let text = format!("{}\n", text.join("\n"));
        std::fs::write(&path, text).unwrap();
        path
    }

    fn ts(stamp: &str) -> f64 {
        overlord_core::state::parse_ts(stamp).unwrap()
    }

    #[test]
    fn tail_lines_drops_the_first_fragment_of_a_mid_file_read_and_keeps_the_last_400() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("s.jsonl");
        assert_eq!(tail_lines(&path), Vec::<String>::new());
        // One line longer than the whole read: the read starts inside it, and its rest is not a line.
        let long = "a".repeat(usize::try_from(TAIL_BYTES).unwrap() + 1024);
        std::fs::write(&path, format!("{long}\nb\nc\n")).unwrap();
        assert_eq!(tail_lines(&path), ["b", "c"]);
        let mut text = String::new();
        for i in 0..1000 {
            writeln!(text, "line {i}").unwrap();
        }
        std::fs::write(&path, text).unwrap();
        let lines = tail_lines(&path);
        assert_eq!(lines.len(), TAIL_LINES);
        assert_eq!(lines[0], "line 600");
        assert_eq!(lines[TAIL_LINES - 1], "line 999");
    }

    #[test]
    fn newest_turn_skips_lines_without_a_timestamp() {
        let dir = TempDir::new().unwrap();
        let stamped =
            json!({"id": "a", "timestamp": "2026-11-23T09:00:00.000Z", "type": "message"});
        let path = session(
            &dir,
            &[stamped.clone(), json!({"id": "b", "type": "custom"})],
        );
        std::fs::write(
            &path,
            format!("{}not json\n", std::fs::read_to_string(&path).unwrap()),
        )
        .unwrap();
        let turn = newest_turn(&path).unwrap();
        assert_eq!(turn.line, stamped.to_string());
        assert!((turn.ts - ts("2026-11-23T09:00:00Z")).abs() < 1e-9);
        assert_eq!(newest_turn(Path::new("/nonexistent/s.jsonl")), None);
    }

    fn error(stamp: &str, message: &str) -> Value {
        json!({
            "message": {"errorMessage": message, "model": "p/m", "role": "assistant", "stopReason": "error"},
            "timestamp": stamp,
            "type": "message",
        })
    }

    #[test]
    fn tail_error_reports_the_status_counts_the_run_and_ignores_stale_or_recovered_tails() {
        let dir = TempDir::new().unwrap();
        let bad = "upstream said HTTP 502 Bad Gateway";
        let result = json!({"message": {"role": "toolResult"}, "type": "message"});
        let path = session(
            &dir,
            &[
                error("2026-11-23T08:59:00Z", "another error"),
                error("2026-11-23T09:00:00Z", bad),
                result.clone(),
                error("2026-11-23T09:01:00Z", bad),
                result,
                json!({"type": "keepalive"}),
            ],
        );
        let now = ts("2026-11-23T09:02:00Z");
        assert_eq!(
            tail_error(&path, now, 600.0),
            Some(ProviderError {
                message: bad.to_owned(),
                model: Some("p/m".to_owned()),
                status: Some(502),
                retries: 2,
                since: Some(ts("2026-11-23T09:00:00Z")),
            })
        );
        assert_eq!(tail_error(&path, now, 30.0), None);
        let clean =
            json!({"message": {"role": "assistant", "stopReason": "stop"}, "type": "message"});
        let path = session(&dir, &[error("2026-11-23T09:01:00Z", bad), clean]);
        assert_eq!(tail_error(&path, now, 600.0), None);
    }

    fn command(text: &str) -> Value {
        json!({
            "message": {"content": [{"arguments": {"command": text}, "type": "toolCall"}], "role": "assistant"},
            "type": "message",
        })
    }

    /// A message the session sent another agent, as omp records `write agent://<pid>`: its result carries the mesh's
    /// typed send record.
    fn sent(stamp: &str, to_label: &str, outcome: &str) -> Value {
        json!({
            "message": {
                "content": [{"text": "Delivered.", "type": "text"}],
                "details": {"message": {
                    "from": "Main", "op": "send", "receipts": [{"outcome": outcome, "to": "4242"}],
                    "to": "4242", "toLabel": to_label,
                }},
                "isError": false,
                "role": "toolResult",
                "toolCallId": "w",
                "toolName": "write",
            },
            "timestamp": stamp,
            "type": "message",
        })
    }

    fn received(stamp: &str, from_label: &str, message: &str) -> Value {
        json!({
            "customType": "irc:incoming",
            "details": {"from": "4242", "fromLabel": from_label, "id": "x", "message": message},
            "timestamp": stamp,
            "type": "custom_message",
        })
    }

    #[test]
    fn irc_traffic_reads_every_message_a_session_received_and_sent_whole_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("s.jsonl");
        assert_eq!(irc_traffic(&path), IrcTraffic::default());
        // A `write` of a file (no send record), an undelivered send and a half-written line read nothing; the question
        // that matters can sit far above the 256 KiB tail, behind large tool results.
        let mut lines = vec![
            received("2026-11-23T09:00:00Z", "Lead", "go ahead"),
            sent("2026-11-23T09:01:00Z", "Lead", "woken"),
            json!({
                "message": {"content": [{"text": "Wrote.", "type": "text"}], "details": {},
                            "role": "toolResult", "toolName": "write"},
                "timestamp": "2026-11-23T09:02:00Z", "type": "message",
            }),
            sent("2026-11-23T09:03:00Z", "Lead", "refused"),
            sent("2026-11-23T09:04:00Z", "Bob", "woken"),
            json!({"type": "message", "timestamp": "2026-11-23T09:05:00Z",
                   "message": {"role": "toolResult", "toolName": "read", "details": {}}}),
        ];
        for i in 0..200 {
            lines.push(json!({
                "message": {"content": [{"text": "x".repeat(4096), "type": "text"}], "role": "toolResult",
                            "toolName": "read"},
                "timestamp": format!("2026-11-23T09:0{}-{i:03}Z", 5 + i % 3), "type": "message",
            }));
        }
        std::fs::write(
            &path,
            format!(
                "{}\n{}",
                lines
                    .iter()
                    .map(Value::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
                "{\"type\":\"mess"
            ),
        )
        .unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > TAIL_BYTES);
        assert_eq!(
            irc_messages_after(&path, 0.0),
            Vec::new(),
            "the tail reader does not reach it: only the whole-file read does"
        );
        let traffic = irc_traffic(&path);
        assert_eq!(
            traffic
                .received
                .iter()
                .map(|m| (m.ts, m.from_label.as_str(), m.message.as_str()))
                .collect::<Vec<_>>(),
            [(ts("2026-11-23T09:00:00Z"), "Lead", "go ahead")],
            "a whole-file read finds it behind the tail"
        );
        assert_eq!(
            traffic
                .sent
                .iter()
                .map(|s| (s.ts, s.to_label.as_str()))
                .collect::<Vec<_>>(),
            [
                (ts("2026-11-23T09:01:00Z"), "Lead"),
                (ts("2026-11-23T09:04:00Z"), "Bob"),
            ],
            "a refused receipt and a plain file write are no message sent"
        );
    }

    #[test]
    fn newest_worktree_names_a_whole_path_only() {
        let dir = TempDir::new().unwrap();
        let a = vec!["/w/a".to_owned()];
        let both = vec!["/w/a".to_owned(), "/w/a-2".to_owned()];
        let path = session(&dir, &[command("cd /w/a && x")]);
        assert_eq!(newest_worktree(&path, &a), Some("/w/a".to_owned()));
        assert_eq!(newest_worktree(&path, &[]), None);
        let path = session(&dir, &[command("cd /w/a-2 && x")]);
        assert_eq!(newest_worktree(&path, &a), None);
        assert_eq!(newest_worktree(&path, &both), Some("/w/a-2".to_owned()));
    }
}
