//! A session's conversation as the API pages it: [`Transcript`], one read of the session file after a cursor, the page
//! above one, or its latest page, kept to the active branch of the conversation. Reads go through the session cursor
//! (`session_files::cursor`), so a client asks only for what was appended since its last read; the entries themselves
//! are parsed by `session_files::transcript`, whose entry type and parse the API's modules reach through this one.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::api::session_tree::LiveBranch;
use crate::session_files::cursor::{
    Cursor, ReadEntry, ReadResult, read_session, read_session_before,
};
use crate::session_files::transcript::digits;
pub use crate::session_files::transcript::{
    RESULT_CUT, Role, TranscriptEntry, blob_dir, entries_of, entry_key, message_entries,
    notice_shown, read_key,
};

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
