//! An rpc child's agent events while someone watches it: the frames a watcher gets (`hello`, each
//! event with its sequence, `reset`), and the ring that replays them to a watcher joining late or resuming after a
//! drop.

use std::collections::{HashMap, HashSet};
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// The agent's queued steering and follow-up texts, as `get_state` and `queue_update` carry them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Queue {
    pub steering: Vec<String>,
    #[serde(rename = "followUp")]
    pub follow_up: Vec<String>,
}

/// What a watcher receives, in order: one `hello`, then the child's events with their sequence, until a `reset` says
/// the stream is gone (the child exited, its session changed, or the ring no longer holds where the watcher resumes).
/// `from` is the session file's byte offset every message of the ring was persisted at or after (or will be).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum WatchFrame {
    Hello {
        pid: u32,
        busy: bool,
        queue: Queue,
        session: Option<String>,
        from: u64,
    },
    Event {
        pid: u32,
        seq: u64,
        event: Map<String, Value>,
    },
    Reset {
        reason: String,
    },
}

/// Where a watcher resumes: after event `seq` of child `pid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchCursor {
    pub pid: u32,
    pub seq: u64,
}

/// `<pid>.<seq>`, the SSE id of an event frame.
pub fn encode_watch_cursor(c: WatchCursor) -> String {
    format!("{}.{}", c.pid, c.seq)
}

/// The largest integer a JS number holds exactly (`Number.MAX_SAFE_INTEGER`): TS refuses a sequence past it.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// The cursor an SSE id names; `None` for anything [`encode_watch_cursor`] cannot have written.
pub fn decode_watch_cursor(text: &str) -> Option<WatchCursor> {
    let (pid, seq) = text.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid) || !digits(seq) {
        return None;
    }
    let pid = pid.parse().ok()?;
    let seq = seq.parse().ok().filter(|s| *s <= MAX_SAFE_INTEGER)?;
    Some(WatchCursor { pid, seq })
}

/// Frames one watched child keeps for watchers that join late or resume.
pub const RING_CAP: usize = 20_000;

/// Bytes of frames, as written, one watched child keeps: a joining watcher gets the whole ring at once.
pub const RING_BYTES: usize = 6 * 1024 * 1024;

/// One frame the ring keeps.
#[derive(Debug)]
struct Kept {
    /// Always a [`WatchFrame::Event`]; `None` once a later frame of its tool call stands for it.
    frame: Option<WatchFrame>,
    /// Its length as written; 0 once superseded.
    bytes: usize,
    /// Its sequence.
    seq: u64,
    /// The agent's `messageId` for a message frame; `None` for any other event.
    message: Option<String>,
    /// For a `message_start`: the session file's size when it was seen.
    from: Option<u64>,
}

/// The length of what [`io::Write`] is given.
struct Count(usize);

impl io::Write for Count {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The `toolCallId` of a `tool_execution_update` or `tool_execution_end`, and whether it is the update. The agent's
/// update carries the call's whole output so far, and its end the final one: either stands for every update before it.
fn tool_call_of(event: &Map<String, Value>) -> Option<(&str, bool)> {
    let update = match event.get("type").and_then(Value::as_str) {
        Some("tool_execution_update") => true,
        Some("tool_execution_end") => false,
        _ => return None,
    };
    let call = event.get("toolCallId").and_then(Value::as_str)?;
    Some((call, update))
}

/// The `messageId` of a message lifecycle frame, which the agent stamps on its start, updates and end.
fn message_id_of(event: &Map<String, Value>) -> Option<String> {
    let lifecycle = matches!(
        event.get("type").and_then(Value::as_str),
        Some("message_start" | "message_update" | "message_end")
    );
    if !lifecycle {
        return None;
    }
    event
        .get("messageId")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The frames of one child since its first watcher came, at most `cap` of them and [`RING_BYTES`] as written. Every
/// message the ring holds has its `message_start` in it, or began before the subscription; either way the agent
/// persists it at or after `from()`. Trimming drops whole messages, so that stays true, and a resume behind a trimmed
/// frame is refused. A tool call's update is dropped once a later update or its end is kept: a resume behind it gets
/// the later one, which holds all it did.
#[derive(Debug)]
pub struct EventRing {
    pid: u32,
    cap: usize,
    kept: Vec<Kept>,
    /// The bytes of what `kept` still holds.
    bytes: usize,
    seq: u64,
    /// The highest sequence trimmed away: a resume at or before it would miss frames.
    lost: u64,
    /// The bound for what the ring holds when no `message_start` of it is older: the file size at subscribe or trim.
    floor: u64,
    /// Messages a trim dropped: their later frames still go to the watchers that saw them start, but the ring keeps
    /// none, since the agent may have persisted them before the new floor (it writes the file alongside `message_end`,
    /// not after it).
    gone: HashSet<String>,
    /// Each running tool call's update the ring keeps, by its sequence.
    updates: HashMap<String, u64>,
}

impl EventRing {
    /// The ring of child `pid`, whose session file is `size` bytes now, keeping at most `cap` frames.
    pub fn new(pid: u32, size: u64, cap: usize) -> EventRing {
        EventRing {
            pid,
            cap,
            kept: Vec::new(),
            bytes: 0,
            seq: 0,
            lost: 0,
            floor: size,
            gone: HashSet::new(),
            updates: HashMap::new(),
        }
    }

    /// The child it numbers events of.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The sequence of the last event pushed (0 before any).
    #[cfg(test)]
    fn seq(&self) -> u64 {
        self.seq
    }

    /// Number one event of the child, and keep it unless its message was trimmed (then a resume before it is
    /// refused). `size` reads the session file's size, asked only for a `message_start` and a trim.
    pub fn push(&mut self, event: Map<String, Value>, size: &mut dyn FnMut() -> u64) -> WatchFrame {
        self.seq += 1;
        let seq = self.seq;
        let message = message_id_of(&event);
        let starts = event.get("type").and_then(Value::as_str) == Some("message_start");
        if let Some((call, update)) = tool_call_of(&event) {
            let before = if update {
                self.updates.insert(call.to_owned(), seq)
            } else {
                self.updates.remove(call)
            };
            if let Some(before) = before {
                self.supersede(before);
            }
        }
        let frame = WatchFrame::Event {
            pid: self.pid,
            seq,
            event,
        };
        if message.as_ref().is_some_and(|m| self.gone.contains(m)) {
            self.lost = seq;
            return frame;
        }
        let mut count = Count(0);
        // Writing to a counter cannot fail, and a frame's JSON always writes.
        let _ = serde_json::to_writer(&mut count, &frame);
        self.bytes += count.0;
        self.kept.push(Kept {
            frame: Some(frame.clone()),
            bytes: count.0,
            seq,
            message,
            from: starts.then(&mut *size),
        });
        if self.kept.len() > self.cap {
            // Superseded updates hold no frame: they go before the cap counts what the ring keeps.
            self.kept.retain(|k| k.frame.is_some());
        }
        if self.kept.len() > self.cap || self.bytes > RING_BYTES {
            self.trim(size());
        }
        frame
    }

    /// Drop the frame `seq` names, if the ring still keeps it: a later frame of its tool call stands for it.
    fn supersede(&mut self, seq: u64) {
        if let Ok(at) = self.kept.binary_search_by_key(&seq, |k| k.seq)
            && let Some(k) = self.kept.get_mut(at)
        {
            k.frame = None;
            self.bytes -= std::mem::take(&mut k.bytes);
        }
    }

    /// The session offset every message of the ring is persisted at or after.
    pub fn from(&self) -> u64 {
        self.kept
            .iter()
            .filter_map(|k| k.from)
            .fold(self.floor, u64::min)
    }

    /// The frames after `seq` (all of them for `None`); `None` when frames after it were trimmed away, or `seq` is
    /// past the last one.
    pub fn after(&self, seq: Option<u64>) -> Option<Vec<WatchFrame>> {
        let Some(seq) = seq else {
            return Some(self.kept.iter().filter_map(|k| k.frame.clone()).collect());
        };
        if seq < self.lost || seq > self.seq {
            return None;
        }
        Some(
            self.kept
                .iter()
                .filter(|k| k.seq > seq)
                .filter_map(|k| k.frame.clone())
                .collect(),
        )
    }

    /// Drop the oldest tenth (past `cap`), or enough of the oldest that the rest fits nine tenths of [`RING_BYTES`]
    /// (past it), then every message whose start is gone with it (or never was in the ring): a message the ring keeps
    /// must still be persisted at or after `from()`, and the new floor is the file's size now.
    fn trim(&mut self, size: u64) {
        let by_count = if self.kept.len() > self.cap {
            (self.cap / 10).max(1)
        } else {
            0
        };
        let mut over = self.bytes.saturating_sub(RING_BYTES / 10 * 9);
        let by_bytes = self
            .kept
            .iter()
            .take_while(|k| {
                let more = over > 0;
                over = over.saturating_sub(k.bytes);
                more
            })
            .count();
        let cut = by_count.max(by_bytes).min(self.kept.len());
        let dropped: Vec<Kept> = self.kept.drain(..cut).collect();
        let orphaned: Vec<bool> = {
            let started: HashSet<&str> = self
                .kept
                .iter()
                .filter(|k| k.from.is_some())
                .filter_map(|k| k.message.as_deref())
                .collect();
            self.kept
                .iter()
                .map(|k| k.message.as_deref().is_some_and(|m| !started.contains(m)))
                .collect()
        };
        let mut rest = Vec::with_capacity(self.kept.len());
        let mut orphans = Vec::new();
        for (k, orphan) in std::mem::take(&mut self.kept).into_iter().zip(orphaned) {
            if orphan {
                orphans.push(k);
            } else {
                rest.push(k);
            }
        }
        for k in dropped.into_iter().chain(orphans) {
            self.lost = self.lost.max(k.seq);
            self.bytes -= k.bytes;
            if let Some(message) = k.message {
                self.gone.insert(message);
            }
        }
        self.kept = rest;
        self.floor = size;
        let kept = &self.kept;
        self.updates
            .retain(|_, seq| kept.binary_search_by_key(seq, |k| k.seq).is_ok());
    }
}

/// The TS watch suite's "the ring" block (the rest of that suite is the supervisor's and the socket's), plus the
/// cursor and frame wire.
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(value: &Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn start(id: &str) -> Map<String, Value> {
        event(
            &json!({ "message": { "role": "assistant", "timestamp": 1 }, "messageId": id, "type": "message_start" }),
        )
    }

    fn update(id: &str) -> Map<String, Value> {
        event(&json!({ "messageId": id, "type": "message_update" }))
    }

    fn seqs(frames: &[WatchFrame]) -> Vec<u64> {
        frames
            .iter()
            .map(|f| match f {
                WatchFrame::Event { seq, .. } => *seq,
                other => panic!("not an event: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn bounds_what_it_keeps_by_the_oldest_message_start_it_holds() {
        let mut size = 100;
        let mut ring = EventRing::new(7, size, 50);
        ring.push(event(&json!({ "type": "agent_start" })), &mut || size);
        size = 120;
        ring.push(start("m1"), &mut || size);
        assert_eq!(ring.from(), 100);
        assert_eq!(seqs(&ring.after(None).unwrap()), [1, 2]);
        assert_eq!(seqs(&ring.after(Some(1)).unwrap()), [2]);
        assert_eq!(ring.after(Some(5)), None);
        assert_eq!(ring.pid(), 7);
        assert_eq!(ring.seq(), 2);
    }

    #[test]
    fn trims_whole_messages_a_message_whose_start_went_is_never_kept_again_and_a_resume_behind_it_is_refused()
     {
        let mut size = 0;
        let mut ring = EventRing::new(7, size, 10);
        ring.push(start("old"), &mut || size);
        for _ in 0..8 {
            ring.push(update("old"), &mut || size);
        }
        size = 500;
        ring.push(start("new"), &mut || size);
        ring.push(update("new"), &mut || size); // the 11th frame: a trim drops "old" whole
        ring.push(update("old"), &mut || size);
        let kept = ring.after(None).unwrap();
        let ids: Vec<&Value> = kept
            .iter()
            .map(|f| match f {
                WatchFrame::Event { event, .. } => &event["messageId"],
                other => panic!("not an event: {other:?}"),
            })
            .collect();
        assert_eq!(ids, [&json!("new"), &json!("new")]);
        assert_eq!(ring.from(), 500);
        assert_eq!(ring.after(Some(3)), None);
        // Frame 12 (an update of the trimmed message) was not kept: a resume at 11 would miss it.
        assert_eq!(ring.after(Some(11)), None);
        assert_eq!(ring.after(Some(12)), Some(Vec::new()));
    }

    #[test]
    fn a_cursor_reads_back_as_written_and_nothing_else_reads() {
        let c = WatchCursor { pid: 12, seq: 34 };
        assert_eq!(encode_watch_cursor(c), "12.34");
        assert_eq!(decode_watch_cursor("12.34"), Some(c));
        for text in [
            "12.",
            "a.1",
            "-1.2",
            "1.2.3",
            ".1",
            "1",
            "",
            "4294967296.1",
            "1.9007199254740992",
        ] {
            assert_eq!(decode_watch_cursor(text), None, "{text}");
        }
        assert_eq!(
            decode_watch_cursor("4294967295.9007199254740991"),
            Some(WatchCursor {
                pid: u32::MAX,
                seq: MAX_SAFE_INTEGER
            })
        );
    }

    #[test]
    fn frames_carry_their_type_on_the_wire() {
        let reset: WatchFrame = serde_json::from_str(r#"{"type":"reset","reason":"x"}"#).unwrap();
        assert_eq!(
            reset,
            WatchFrame::Reset {
                reason: "x".to_owned()
            }
        );
        assert_eq!(
            serde_json::to_string(&reset).unwrap(),
            r#"{"type":"reset","reason":"x"}"#
        );
        let hello = WatchFrame::Hello {
            pid: 7,
            busy: false,
            queue: Queue::default(),
            session: None,
            from: 3,
        };
        assert_eq!(
            serde_json::to_value(&hello).unwrap(),
            json!({ "type": "hello", "pid": 7, "busy": false, "queue": { "steering": [], "followUp": [] }, "session": null, "from": 3 })
        );
        let event: WatchFrame = serde_json::from_str(
            r#"{"type":"event","pid":7,"seq":1,"event":{"type":"agent_start"}}"#,
        )
        .unwrap();
        assert!(matches!(event, WatchFrame::Event { seq: 1, .. }));
    }

    fn tool(kind: &str, call: &str, text: &str) -> Map<String, Value> {
        event(&json!({
            "type": kind,
            "toolCallId": call,
            "toolName": "bash",
            "partialResult": { "content": [{ "type": "text", "text": text }] },
        }))
    }

    #[test]
    fn keeps_only_the_latest_update_of_a_tool_call_and_none_once_it_ends() {
        let mut ring = EventRing::new(7, 0, 50);
        ring.push(tool("tool_execution_start", "a", ""), &mut || 0);
        ring.push(tool("tool_execution_update", "a", "1"), &mut || 0);
        ring.push(tool("tool_execution_update", "b", "1"), &mut || 0);
        ring.push(tool("tool_execution_update", "a", "12"), &mut || 0);
        // Each update carries the call's whole output so far: the latest stands for the ones before it.
        assert_eq!(seqs(&ring.after(None).unwrap()), [1, 3, 4]);
        // A watcher that saw the first update resumes onto the latest.
        assert_eq!(seqs(&ring.after(Some(2)).unwrap()), [3, 4]);
        ring.push(tool("tool_execution_end", "a", "123"), &mut || 0);
        assert_eq!(seqs(&ring.after(None).unwrap()), [1, 3, 5]);
    }

    #[test]
    fn superseded_updates_take_no_place_in_the_cap() {
        let mut ring = EventRing::new(7, 0, 10);
        ring.push(start("m"), &mut || 0);
        for i in 0..20 {
            ring.push(
                tool("tool_execution_update", "a", &i.to_string()),
                &mut || 0,
            );
        }
        // Two frames stand: no trim, so the message keeps its start and a resume anywhere is served.
        assert_eq!(seqs(&ring.after(None).unwrap()), [1, 21]);
        assert_eq!(seqs(&ring.after(Some(1)).unwrap()), [21]);
    }
}
