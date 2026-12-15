//! `GET /sessions/{id}/events`, an rpc session's agent events as Server-Sent Events, joined to its
//! session read so that each message reaches the client once, either from `/transcript` or from this stream.
//!
//! The join is list-then-watch over one position, the session file's byte offset. The client read the transcript up
//! to cursor C. overlordd opens the watch first (live events queue, the running turn's tail first), then reads the
//! file. Every message persisted at or past C goes out as an `entry` frame, and every frame of one of those is dropped.
//! A message not in the file yet streams live as `agent` frames. The agent may write a message's line before or after
//! its `message_end` reaches us (it persists alongside the fan-out), so the test is the file's content, by message key
//! ([`entry_key`]), never the order of the two. A message the client drew from its transcript (before C) it skips
//! itself, by the same key.
//!
//! Each `agent` frame's id carries the file cursor the stream reached with the event's ([`EventId`]): a resume the
//! session host's tail serves continues from the event; one it does not (the turn moved on, the child restarted) is a
//! join again from that file cursor, never a `reset`.

use std::collections::HashSet;
use std::convert::Infallible;
use std::fmt;
use std::path::Path;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse as _, Response};
use overlord_core::Error;
use overlord_core::json::stringify;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::sync::mpsc::{self, Receiver, Sender, error::TrySendError};
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use super::schema::{HelloType, OverlordHello, OverlordReset, ResetType, SessionEventOverlordData};
use super::transcript::{
    EntryCursor, TranscriptEntry, blob_dir, decode_cursor, encode_cursor, entries_of, entry_key,
    fits_unwritten, notice_shown, read_key,
};
use crate::rpc::backend::{Backend, WatchStream};
use crate::rpc::watch::{WatchCursor, WatchFrame, decode_watch_cursor, encode_watch_cursor};
use crate::session_files::cursor::read_session;
use crate::session_files::entry::object_of;

/// Between SSE comments, so neither side's idle timer closes a quiet stream.
pub const HEARTBEAT: Duration = Duration::from_secs(15);
/// SSE messages a client may leave unread before its stream is ended.
const MAX_BACKLOG: usize = 50_000;
/// Bytes of SSE data a client may leave unread before its stream is ended: one frame can be a megabyte.
const MAX_BACKLOG_BYTES: usize = 8 * 1024 * 1024;

/// Where a client asks to start: after a transcript read (the join), after an event (a resume), or from now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventsFrom {
    Transcript(EntryCursor),
    Event(EventId),
    Now,
}

/// An `agent` frame's id: the event, and the file cursor its stream had reached (what the client holds of the
/// session file), so that a resume the tail cannot serve reads the file from there. A stream started from now has
/// none: a resume the tail cannot serve is a `reset` then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventId {
    pub watch: WatchCursor,
    pub file: Option<EntryCursor>,
}

/// `<pid>.<seq>`, then `/<transcript cursor>` when there is a file cursor: [`agent_id`] of an [`EventId`].
#[cfg(test)]
pub fn encode_event_id(id: &EventId) -> String {
    agent_id(id.watch, id.file.as_ref().map(encode_cursor).as_deref())
}

/// An `agent` frame's id: `<pid>.<seq>`, then `/<file>` when there is a file cursor, already encoded.
fn agent_id(watch: WatchCursor, file: Option<&str>) -> String {
    let watch = encode_watch_cursor(watch);
    match file {
        Some(file) => format!("{watch}/{file}"),
        None => watch,
    }
}

/// The id `text` names; `None` for anything [`agent_id`] cannot have written.
pub fn decode_event_id(text: &str) -> Option<EventId> {
    let (watch, file) = match text.split_once('/') {
        Some((watch, file)) => (watch, Some(decode_cursor(file)?)),
        None => (text, None),
    };
    Some(EventId {
        watch: decode_watch_cursor(watch)?,
        file,
    })
}

/// `value` as an SSE message's data, spelled as JS's `JSON.stringify` spells it.
pub fn data_of(value: &impl Serialize) -> String {
    stringify(&serde_json::to_value(value).unwrap_or(Value::Null))
}

/// One SSE message: its event (`overlord`, `entry` or `agent`), the id a client resumes from, its JSON data.
fn sse_event(event: &str, id: Option<&str>, data: String) -> Event {
    let framed = match id {
        Some(id) => Event::default().id(id),
        None => Event::default(),
    };
    framed.event(event).data(data)
}

/// An SSE message waiting for its client, and the bytes of data it holds against [`MAX_BACKLOG_BYTES`].
struct Queued {
    event: Event,
    size: usize,
}

/// An `entry` frame: the transcript entry (keyed by the message it came from) and the id a client resumes from.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryFrame {
    pub entry: TranscriptEntry,
    pub id: String,
}

/// What a join reads of the session past its cursor: the `entry` frames, and the keys of the messages they came from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JoinRead {
    pub frames: Vec<EntryFrame>,
    pub keys: Vec<String>,
}

/// The session read a join needs: the `entry` frames past `cursor` (each with the cursor after it), and the keys of
/// the messages read. A file not there yet holds nothing, which a cursor at its start fits. `None` when `cursor` no
/// longer fits the file (it was rewritten, or is gone).
///
/// One session line can show several entries (a turn's thinking, text and tool calls). Each gets its own id: the
/// line's last, the cursor after the line; any other, the cursor before the line with the entries already sent, so a
/// client whose stream dropped mid-line resumes at the next entry. A `cursor` holding entries leaves them out. Harness
/// notices are sent only when `internal` ([`notice_shown`]).
pub fn join_read(session: &Path, cursor: &EntryCursor, internal: bool) -> Option<JoinRead> {
    if !session.exists() {
        return fits_unwritten(Some(cursor)).then(JoinRead::default);
    }
    let (frames, keys) = frames_from(session, cursor, internal)?;
    Some(JoinRead { frames, keys })
}

/// The entries past `cursor`, each with the id a client resumes from, and the keys of the messages read; `None` when
/// the cursor no longer fits the file or the session was rewritten under it.
fn frames_from(
    session: &Path,
    cursor: &EntryCursor,
    internal: bool,
) -> Option<(Vec<EntryFrame>, Vec<String>)> {
    let mut frames = Vec::new();
    let mut keys = Vec::new();
    let blobs = blob_dir(session);
    let mut at = cursor.cursor();
    // After the last line whose entries the client all holds, and how many of the next lines' it holds past it.
    let mut done = cursor.cursor();
    let mut held = cursor.held;
    loop {
        let read = read_session(session, Some(&at))?;
        if read.reset.is_some() {
            return None;
        }
        for r in &read.entries {
            let key = read_key(r);
            if let Some(key) = &key {
                keys.push(key.clone());
            }
            let entries = entries_of(r, &blobs, internal);
            let count = entries.len();
            for (i, mut entry) in entries.into_iter().enumerate() {
                if i < held {
                    continue;
                }
                let id = if i + 1 == count {
                    encode_cursor(&EntryCursor::of(&r.after, 0))
                } else {
                    encode_cursor(&EntryCursor::of(&done, i + 1))
                };
                entry.key.clone_from(&key);
                frames.push(EntryFrame { entry, id });
            }
            held = held.saturating_sub(count);
            if held == 0 {
                done = r.after.clone();
            }
        }
        if read.next.offset <= at.offset {
            break;
        }
        at = read.next;
    }
    Some((frames, keys))
}

/// Which agent frames a joined stream drops:
/// - every frame of a message in `persisted`: the client has it from the `entry` frames the join read sent;
/// - the updates of a message whose start this stream never saw (`orphans`: a delta cannot apply to a block it never
///   saw begin; its `message_end` carries it whole).
///
/// A resume the tail served (`orphans` false, no persisted keys) drops nothing: the client saw everything before it.
#[derive(Debug, Clone, Default)]
pub struct JoinFilter {
    persisted: HashSet<String>,
    orphans: bool,
    started: HashSet<String>,
    skipped: HashSet<String>,
}

impl JoinFilter {
    pub fn new(persisted: HashSet<String>, orphans: bool) -> JoinFilter {
        JoinFilter {
            persisted,
            orphans,
            started: HashSet::new(),
            skipped: HashSet::new(),
        }
    }

    pub fn keep(&mut self, event: &Map<String, Value>) -> bool {
        let kind = event.get("type").and_then(Value::as_str);
        let lifecycle = matches!(
            kind,
            Some("message_start" | "message_update" | "message_end")
        );
        let Some(id) = event
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|_| lifecycle)
        else {
            return true;
        };
        if self.skipped.contains(id) {
            return false;
        }
        let start = kind == Some("message_start");
        let end = kind == Some("message_end");
        if start || (end && !self.started.contains(id)) {
            if entry_key(event.get("message")).is_some_and(|key| self.persisted.contains(&key)) {
                self.skipped.insert(id.to_owned());
                return false;
            }
            if start {
                self.started.insert(id.to_owned());
            }
            return true;
        }
        end || self.started.contains(id) || !self.orphans
    }
}

/// Whether the stream's caller may still read it (a session not revoked nor expired), asked at each heartbeat.
pub type Alive = Box<dyn FnMut() -> bool + Send>;

/// What a stream's heartbeat checks, and whether it sends harness notices (the session's workspace's
/// `chat.internal-notices`, read when the stream opens).
pub struct EventsOptions {
    pub alive: Option<Alive>,
    /// [`HEARTBEAT`] by default; tests shorten it.
    pub heartbeat: Duration,
    /// Off by default: injected harness messages are neither `entry` frames nor live `agent` frames.
    pub internal_notices: bool,
}

impl Default for EventsOptions {
    fn default() -> Self {
        EventsOptions {
            alive: None,
            heartbeat: HEARTBEAT,
            internal_notices: false,
        }
    }
}

impl fmt::Debug for EventsOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventsOptions")
            .field("alive", &self.alive.is_some())
            .field("heartbeat", &self.heartbeat)
            .field("internal_notices", &self.internal_notices)
            .finish()
    }
}

/// An open watch, ready to be written to a stream: the frames that arrived before [`EventSession::response`] are
/// held for it.
#[derive(Debug)]
pub struct EventSession {
    watch: WatchStream,
    start: EventsFrom,
    options: EventsOptions,
}

/// Open the watch for `session` before returning, so a refusal or an unreachable session host is the route's 409 or 503,
/// never a stream that ends at once.
pub async fn open_events(
    rpc: &dyn Backend,
    session: &str,
    start: EventsFrom,
    options: EventsOptions,
) -> Result<EventSession, Error> {
    let after = match &start {
        EventsFrom::Event(id) => Some(id.watch),
        _ => None,
    };
    let watch = rpc.watch(session, after).await?;
    Ok(EventSession {
        watch,
        start,
        options,
    })
}

/// The next frame if one is already queued; `None` when none is (or the watch is over).
fn ready_frame(watch: &mut WatchStream) -> Option<WatchFrame> {
    let mut next = pin!(tokio::task::unconstrained(watch.next()));
    match next.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(frame) => frame,
        Poll::Pending => None,
    }
}

/// One stream's join state: where it started, what it drops, and the client's end of the pipe.
struct Join {
    start: EventsFrom,
    internal: bool,
    filter: JoinFilter,
    /// The file cursor the client holds, encoded: the last `entry` frame's id, else where it started; `None` for a
    /// stream started from now.
    file: Option<String>,
    /// The live messages of a harness notice this stream does not send, by id: their every frame stays out. Only a
    /// message's start or end carries its `customType`; an update carries its role alone and follows its id.
    hidden: HashSet<String>,
    tx: Sender<Queued>,
    /// The bytes of data queued and not read yet; the client's end takes off what it reads.
    queued: Arc<AtomicUsize>,
    closed: bool,
}

impl Join {
    fn write(&mut self, event: &str, id: Option<&str>, data: &impl Serialize) {
        if self.closed {
            return;
        }
        let data = data_of(data);
        let size = data.len();
        // A client that stopped reading: end the stream rather than hold its backlog (by messages or by bytes); it
        // re-joins on reconnect. One that went away ends it too.
        if self.queued.fetch_add(size, Ordering::Relaxed) + size > MAX_BACKLOG_BYTES {
            self.closed = true;
            return;
        }
        let queued = Queued {
            event: sse_event(event, id, data),
            size,
        };
        if let Err(TrySendError::Full(_) | TrySendError::Closed(_)) = self.tx.try_send(queued) {
            self.closed = true;
        }
    }

    fn overlord(&mut self, data: &SessionEventOverlordData) {
        self.write("overlord", None, data);
    }

    fn unshown(&mut self, event: &Map<String, Value>) -> bool {
        let Some(id) = event.get("messageId").and_then(Value::as_str) else {
            return false;
        };
        if self.hidden.contains(id) {
            return true;
        }
        let custom = event.get("message").and_then(object_of).filter(|m| {
            m.get("role").and_then(Value::as_str) == Some("custom")
                && !notice_shown(m.get("customType"), self.internal)
        });
        if event.get("type").and_then(Value::as_str) != Some("message_update") && custom.is_some() {
            self.hidden.insert(id.to_owned());
            return true;
        }
        false
    }

    /// The stream ends with a `reset` saying `reason`: the client reads the transcript again.
    fn reset(&mut self, reason: String) {
        self.overlord(&SessionEventOverlordData::Reset(OverlordReset {
            reason,
            type_: ResetType::Reset,
        }));
        self.closed = true;
    }

    /// Write what `frame` shows. A join's session read runs on the blocking pool: it reads the file from the client's
    /// cursor to its end, however long that is.
    async fn handle(&mut self, frame: WatchFrame) {
        match frame {
            WatchFrame::Reset { reason } => self.reset(reason),
            WatchFrame::Hello {
                pid,
                busy,
                queue,
                session,
                resumed,
            } => {
                self.overlord(&SessionEventOverlordData::Hello(OverlordHello {
                    busy,
                    pid,
                    queue,
                    type_: HelloType::Hello,
                }));
                let cursor = match &self.start {
                    EventsFrom::Now => return,
                    EventsFrom::Event(_) if resumed => {
                        self.filter = JoinFilter::new(HashSet::new(), false);
                        return;
                    }
                    EventsFrom::Event(EventId { watch, file: None }) => {
                        let reason = format!(
                            "the events after {} are no longer kept: read the transcript again",
                            encode_watch_cursor(*watch)
                        );
                        self.reset(reason);
                        return;
                    }
                    EventsFrom::Event(EventId {
                        file: Some(cursor), ..
                    })
                    | EventsFrom::Transcript(cursor) => cursor.clone(),
                };
                let Some(read) = read_joined(session, cursor, self.internal).await else {
                    self.reset(
                        "the transcript cursor no longer fits the session file: read it again"
                            .to_owned(),
                    );
                    return;
                };
                for f in &read.frames {
                    self.write("entry", Some(&f.id), &f.entry);
                }
                if let Some(last) = read.frames.last() {
                    self.file = Some(last.id.clone());
                }
                self.filter = JoinFilter::new(read.keys.into_iter().collect(), true);
            }
            WatchFrame::Event { pid, seq, event } => {
                if !self.unshown(&event) && self.filter.keep(&event) {
                    let id = agent_id(WatchCursor { pid, seq }, self.file.as_deref());
                    self.write("agent", Some(&id), &event);
                }
            }
        }
    }
}

/// The session file read from a join's cursor, on the blocking pool (it reads to the file's end, however long that
/// is); `None` with no session file, or when the cursor no longer fits it.
async fn read_joined(
    session: Option<String>,
    cursor: EntryCursor,
    internal: bool,
) -> Option<JoinRead> {
    let session = session?;
    let reading =
        tokio::task::spawn_blocking(move || join_read(Path::new(&session), &cursor, internal));
    match reading.await {
        Ok(read) => read,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

impl EventSession {
    /// Write the backlog, then every live frame, to the returned pipe, until the session ends: a reset, a client that
    /// stopped reading or went away (the receiver dropped), or a heartbeat that finds `alive` false. The pipe closes
    /// then, and the watch is dropped (unwatched). The backlog is handled before this returns.
    async fn spawn(self) -> Backlog {
        let EventSession {
            mut watch,
            start,
            options,
        } = self;
        let (tx, rx) = mpsc::channel(MAX_BACKLOG);
        let queued = Arc::new(AtomicUsize::new(0));
        let backlog = Backlog {
            rx,
            queued: Arc::clone(&queued),
        };
        let file = match &start {
            EventsFrom::Transcript(cursor) => Some(encode_cursor(cursor)),
            EventsFrom::Event(id) => id.file.as_ref().map(encode_cursor),
            EventsFrom::Now => None,
        };
        let mut join = Join {
            start,
            internal: options.internal_notices,
            filter: JoinFilter::new(HashSet::new(), true),
            file,
            hidden: HashSet::new(),
            tx,
            queued,
            closed: false,
        };
        while let Some(frame) = ready_frame(&mut watch) {
            join.handle(frame).await;
            if join.closed {
                break;
            }
        }
        // A backlog that ended the stream (a reset, a cursor that no longer fits) leaves nothing to keep alive.
        if join.closed {
            return backlog;
        }
        let mut alive = options.alive;
        let period = options.heartbeat;
        tokio::spawn(async move {
            let mut beat = interval_at(Instant::now() + period, period);
            beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
            while !join.closed {
                tokio::select! {
                    biased;
                    frame = watch.next() => match frame {
                        Some(frame) => join.handle(frame).await,
                        None => break,
                    },
                    () = join.tx.closed() => break,
                    _ = beat.tick() => {
                        // Logged out or expired since it opened: the stream ends, and a reconnect meets the gate's 401.
                        if alive.as_mut().is_some_and(|alive| !alive()) {
                            break;
                        }
                        let ping = Queued {
                            event: Event::default().comment("ping"),
                            size: 0,
                        };
                        let _ = join.tx.try_send(ping);
                    }
                }
            }
            drop(watch);
        });
        backlog
    }

    /// The stream as an SSE answer (axum's `Sse`: `text/event-stream`, uncached), its backlog written.
    pub async fn response(self) -> Response {
        Sse::new(self.spawn().await).into_response()
    }
}

/// A stream's client end: each message read takes its bytes off the count its stream is held to.
struct Backlog {
    rx: Receiver<Queued>,
    queued: Arc<AtomicUsize>,
}

impl futures_core::Stream for Backlog {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx).map(|queued| {
            queued.map(|Queued { event, size }| {
                self.queued.fetch_sub(size, Ordering::Relaxed);
                Ok(event)
            })
        })
    }
}

/// The pipe's receiving end as an event stream.
pub(crate) struct Pipe(pub(crate) Receiver<Event>);

impl futures_core::Stream for Pipe {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx).map(|frame| frame.map(Ok))
    }
}

/// `after` or `Last-Event-ID`: a transcript cursor, an event id, or nothing; anything else is refused.
pub fn events_from(given: Option<&str>) -> Result<EventsFrom, Error> {
    let Some(given) = given.filter(|g| !g.is_empty()) else {
        return Ok(EventsFrom::Now);
    };
    if let Some(event) = decode_event_id(given) {
        return Ok(EventsFrom::Event(event));
    }
    if let Some(cursor) = decode_cursor(given) {
        return Ok(EventsFrom::Transcript(cursor));
    }
    Err(Error::refused(format!(
        "after {} is neither a transcript cursor nor an event id",
        stringify(&Value::String(given.to_owned()))
    )))
}
