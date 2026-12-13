//! An rpc child's agent events while someone watches it: the frames a watcher gets (`hello`, each event with its
//! sequence, `reset`), and the live tail that replays the running turn to a watcher joining late or resuming after a
//! drop. Everything before the turn is in the session file, which the watcher reads instead.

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
/// the stream is gone (the child exited, or its session changed). `resumed` says the events after the `hello` continue
/// right after the cursor the watcher asked for; false, they are the whole live tail, and what the watcher misses
/// before it is in the session file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum WatchFrame {
    Hello {
        pid: u32,
        busy: bool,
        queue: Queue,
        session: Option<String>,
        resumed: bool,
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

/// `<pid>.<seq>`, the event part of an `agent` frame's SSE id.
pub fn encode_watch_cursor(c: WatchCursor) -> String {
    format!("{}.{}", c.pid, c.seq)
}

/// The largest integer a JS number holds exactly (`Number.MAX_SAFE_INTEGER`): TS refuses a sequence past it.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// The cursor `text` names; `None` for anything [`encode_watch_cursor`] cannot have written.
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

/// The event's `type`.
fn kind_of(event: &Map<String, Value>) -> Option<&str> {
    event.get("type").and_then(Value::as_str)
}

/// The `messageId` of a message lifecycle event, which the agent stamps on its start, updates and end.
fn message_id_of(event: &Map<String, Value>) -> Option<&str> {
    matches!(
        kind_of(event),
        Some("message_start" | "message_update" | "message_end")
    )
    .then(|| event.get("messageId").and_then(Value::as_str))
    .flatten()
}

/// The `toolCallId` of a `tool_execution_update`.
fn tool_update_of(event: &Map<String, Value>) -> Option<&str> {
    (kind_of(event) == Some("tool_execution_update"))
        .then(|| event.get("toolCallId").and_then(Value::as_str))
        .flatten()
}

/// The event of a frame the tail keeps (always a [`WatchFrame::Event`]).
fn event_of(frame: &WatchFrame) -> Option<&Map<String, Value>> {
    match frame {
        WatchFrame::Event { event, .. } => Some(event),
        _ => None,
    }
}

/// The running turn of one watched child, as frames: what the session file does not hold yet, so that a watcher
/// joining mid-turn still gets the deltas of the message streaming now. A turn boundary (`agent_start`, `turn_start`,
/// `agent_end`) starts it again, from that frame: what came before is persisted, and a watcher reads it from the file.
///
/// Within a turn, a message that ended keeps only its `message_end` (which carries it whole), and a tool call keeps
/// its start and its last update or its end (an update carries the call's whole output so far): a frame dropped so is
/// stood for by a later one, so a resume anywhere in the turn is still served. The ended messages of the turn before
/// stay one more turn in `settled`, for a watcher joining while the agent may still be writing them: the join drops
/// those the file already has.
#[derive(Debug)]
pub struct EventTail {
    pid: u32,
    /// The sequence of the last event pushed (0 before any).
    seq: u64,
    /// The sequence just before the last turn boundary: the tail holds every frame after it, or one standing for it.
    since: u64,
    frames: Vec<WatchFrame>,
    /// The `message_end` frames of the turn before.
    settled: Vec<WatchFrame>,
}

impl EventTail {
    /// The tail of child `pid`, from its next event on.
    pub fn new(pid: u32) -> EventTail {
        EventTail {
            pid,
            seq: 0,
            since: 0,
            frames: Vec::new(),
            settled: Vec::new(),
        }
    }

    /// The child it numbers events of.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Number one event of the child and keep what the turn still needs of it; the frame, for the live watchers.
    pub fn push(&mut self, event: Map<String, Value>) -> WatchFrame {
        self.seq += 1;
        let kind = kind_of(&event);
        if matches!(kind, Some("agent_start" | "turn_start" | "agent_end")) {
            self.settled = std::mem::take(&mut self.frames)
                .into_iter()
                .filter(|f| event_of(f).and_then(kind_of) == Some("message_end"))
                .collect();
            self.since = self.seq - 1;
        } else if kind == Some("message_end")
            && let Some(id) = message_id_of(&event)
        {
            self.frames
                .retain(|f| event_of(f).and_then(message_id_of) != Some(id));
        } else if matches!(kind, Some("tool_execution_update" | "tool_execution_end"))
            && let Some(call) = event.get("toolCallId").and_then(Value::as_str)
        {
            self.frames
                .retain(|f| event_of(f).and_then(tool_update_of) != Some(call));
        }
        let frame = self.frame(event);
        self.frames.push(frame.clone());
        frame
    }

    fn frame(&self, event: Map<String, Value>) -> WatchFrame {
        WatchFrame::Event {
            pid: self.pid,
            seq: self.seq,
            event,
        }
    }

    /// What a watcher resuming after event `seq` misses; `None` when the tail no longer holds it all (`seq` is
    /// before the turn's start) or `seq` is past the last event.
    pub fn after(&self, seq: u64) -> Option<Vec<WatchFrame>> {
        (self.since..=self.seq).contains(&seq).then(|| {
            self.frames
                .iter()
                .filter(|f| matches!(f, WatchFrame::Event { seq: s, .. } if *s > seq))
                .cloned()
                .collect()
        })
    }

    /// Everything the tail holds, for a watcher that reads the session file first: the turn before's ended messages,
    /// then the running turn.
    pub fn all(&self) -> Vec<WatchFrame> {
        self.settled.iter().chain(&self.frames).cloned().collect()
    }
}

/// The live tail's rules, plus the cursor and frame wire.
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

    fn kind(t: &str) -> Map<String, Value> {
        event(&json!({ "type": t }))
    }

    fn message(t: &str, id: &str) -> Map<String, Value> {
        event(
            &json!({ "message": { "role": "assistant", "timestamp": 1 }, "messageId": id, "type": t }),
        )
    }

    fn tool(t: &str, call: &str, text: &str) -> Map<String, Value> {
        event(&json!({
            "type": t,
            "toolCallId": call,
            "toolName": "bash",
            "partialResult": { "content": [{ "type": "text", "text": text }] },
        }))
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
    fn keeps_the_deltas_of_the_message_streaming_now_for_a_watcher_joining_mid_turn() {
        let mut tail = EventTail::new(7);
        tail.push(kind("agent_start"));
        tail.push(message("message_start", "m1"));
        tail.push(message("message_update", "m1"));
        tail.push(message("message_update", "m1"));
        assert_eq!(seqs(&tail.all()), [1, 2, 3, 4]);
        assert_eq!(seqs(&tail.after(3).unwrap()), [4]);
        assert_eq!(tail.pid(), 7);
    }

    #[test]
    fn keeps_only_the_end_of_a_message_that_ended_and_still_serves_a_resume_from_inside_it() {
        let mut tail = EventTail::new(7);
        tail.push(kind("turn_start"));
        tail.push(message("message_start", "m1"));
        tail.push(message("message_update", "m1"));
        tail.push(message("message_end", "m1"));
        tail.push(message("message_start", "m2"));
        assert_eq!(seqs(&tail.all()), [1, 4, 5]);
        // A watcher that saw m1 begin gets its end, which carries it whole.
        assert_eq!(seqs(&tail.after(2).unwrap()), [4, 5]);
        assert_eq!(seqs(&tail.after(1).unwrap()), [4, 5]);
    }

    #[test]
    fn keeps_a_tool_calls_start_and_its_last_update_or_its_end() {
        let mut tail = EventTail::new(7);
        tail.push(tool("tool_execution_start", "a", ""));
        tail.push(tool("tool_execution_update", "a", "1"));
        tail.push(tool("tool_execution_update", "b", "x"));
        tail.push(tool("tool_execution_update", "a", "12"));
        assert_eq!(seqs(&tail.all()), [1, 3, 4]);
        assert_eq!(seqs(&tail.after(2).unwrap()), [3, 4]);
        tail.push(tool("tool_execution_end", "a", "123"));
        assert_eq!(seqs(&tail.all()), [1, 3, 5]);
    }

    #[test]
    fn a_turn_boundary_empties_it_keeping_the_turn_befores_ended_messages_one_more_turn_for_a_join_only()
     {
        let mut tail = EventTail::new(7);
        tail.push(kind("turn_start"));
        tail.push(message("message_start", "m1"));
        tail.push(message("message_end", "m1"));
        tail.push(tool("tool_execution_start", "a", ""));
        tail.push(tool("tool_execution_end", "a", "done"));
        tail.push(kind("turn_end"));
        tail.push(kind("turn_start")); // 7
        assert_eq!(seqs(&tail.all()), [3, 7]);
        // A resume that saw the turn before end gets the boundary; one from inside that turn is not served.
        assert_eq!(seqs(&tail.after(6).unwrap()), [7]);
        assert_eq!(tail.after(5), None);
        tail.push(message("message_start", "m2"));
        assert_eq!(seqs(&tail.all()), [3, 7, 8]);
        tail.push(kind("agent_end")); // 9: the ended messages of the turn before go
        assert_eq!(seqs(&tail.all()), [9]);
        tail.push(kind("composer_prediction"));
        assert_eq!(seqs(&tail.after(9).unwrap()), [10]);
    }

    #[test]
    fn refuses_a_resume_past_its_last_event() {
        let mut tail = EventTail::new(7);
        assert_eq!(tail.after(0), Some(Vec::new()));
        tail.push(kind("queue_update"));
        assert_eq!(tail.after(2), None);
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
            resumed: true,
        };
        assert_eq!(
            serde_json::to_value(&hello).unwrap(),
            json!({ "type": "hello", "pid": 7, "busy": false, "queue": { "steering": [], "followUp": [] }, "session": null, "resumed": true })
        );
        let event: WatchFrame = serde_json::from_str(
            r#"{"type":"event","pid":7,"seq":1,"event":{"type":"agent_start"}}"#,
        )
        .unwrap();
        assert!(matches!(event, WatchFrame::Event { seq: 1, .. }));
    }
}
