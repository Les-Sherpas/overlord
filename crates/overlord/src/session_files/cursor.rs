//! Reading a session file incrementally, from a cursor: the byte offset after the
//! last whole line consumed, the number of lines before it (so provenance can cite `file:line`), and that line's
//! entry id.
//!
//! The agent appends one JSON line per event and rewrites only its first line (the title, padded so its length holds),
//! so an offset stays valid while the file grows. A file shorter than the offset, or whose line before the offset no
//! longer carries the recorded id, was rewritten under us: the read restarts from the tail window, as on a first
//! sight, and says so. A line still being written (no trailing newline yet) is left for the next read.
//!
//! A line can outgrow any window: the agent writes a provider refusal as one line of several megabytes. Whatever window
//! a read opens, it runs to the end of the line it cuts, however far that is, or every later read stops in front of it.

use std::fs::File;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::entry::{Entry, as_entry, read_at};

/// Where a read resumes; `watchers.cursor` stores one as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Cursor {
    /// The byte offset just after the last whole line consumed.
    pub offset: u64,
    /// Lines before `offset`.
    pub line: u64,
    /// The id of the entry on the last line consumed; `None` when it had none.
    pub entry: Option<String>,
}

/// One entry read.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadEntry {
    /// 1-based line number in the file.
    pub line: u64,
    pub id: Option<String>,
    pub entry: Entry,
    /// The cursor just after this line: where a read that stops here resumes.
    pub after: Cursor,
}

/// What one read found.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadResult {
    pub entries: Vec<ReadEntry>,
    /// Where the next read starts: after the last whole line read, even one that was not JSON.
    pub next: Cursor,
    /// Why the recorded cursor was dropped; `None` when it was used as is (or there was none).
    pub reset: Option<String>,
    /// Where the read began: the cursor it was given, or the tail window's start when it had none or dropped it.
    pub start: Cursor,
}

/// How far back a first read of a session starts: its recent history, never hours of a long-lived main session.
pub const FIRST_WINDOW: u64 = 1024 * 1024;
/// At most this many bytes read from one file per pass, the rest being the next pass's; a longer first line is read
/// whole.
pub const MAX_READ: u64 = 4 * 1024 * 1024;
/// How far back the cursor's own line is looked for when checking its id.
const CHECK_BACK: u64 = 64 * 1024;
const NL: u8 = b'\n';

/// A buffer length as a file offset.
fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Lines before `offset`, counted in chunks so a first read of a large file does not hold it in memory.
#[expect(
    clippy::naive_bytecount,
    reason = "a newline count per pass; not worth the bytecount dependency"
)]
fn lines_before(file: &File, offset: u64) -> io::Result<u64> {
    let mut n = 0;
    let mut at = 0;
    while at < offset {
        let chunk = read_at(file, at, MAX_READ.min(offset - at))?;
        n += len64(chunk.iter().filter(|&&b| b == NL).count());
        at += MAX_READ;
    }
    Ok(n)
}

/// The entry's non-empty string `id`.
fn id_of(e: Option<&Entry>) -> Option<String> {
    e?.get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// Whether the line ending at `cursor.offset` still carries `cursor.entry`; a line too long to look back over passes.
fn still_there(file: &File, cursor: &Cursor) -> io::Result<bool> {
    let Some(entry) = cursor.entry.as_deref() else {
        return Ok(true);
    };
    if cursor.offset == 0 {
        return Ok(true);
    }
    let from = cursor.offset.saturating_sub(CHECK_BACK);
    let buf = read_at(file, from, cursor.offset - from)?;
    let Some((&last, body)) = buf.split_last() else {
        return Ok(false);
    };
    if last != NL {
        return Ok(false);
    }
    let start = body.iter().rposition(|&b| b == NL);
    if start.is_none() && from > 0 {
        return Ok(true);
    }
    let text = body.get(start.map_or(0, |s| s + 1)..).unwrap_or_default();
    Ok(id_of(as_entry(&String::from_utf8_lossy(text)).as_ref()).as_deref() == Some(entry))
}

/// The offset just after the last newline before `before`; 0 when there is none.
fn line_start(file: &File, before: u64) -> io::Result<u64> {
    let mut to = before;
    while to > 0 {
        let from = to.saturating_sub(MAX_READ);
        let chunk = read_at(file, from, to - from)?;
        if let Some(nl) = chunk.iter().rposition(|&b| b == NL) {
            return Ok(from + len64(nl) + 1);
        }
        to = from;
    }
    Ok(0)
}

/// The offset just after the newline ending the line that holds `from`; `None` when that line has none yet.
fn line_end(file: &File, from: u64, size: u64) -> io::Result<Option<u64>> {
    let mut at = from;
    while at < size {
        let chunk = read_at(file, at, MAX_READ.min(size - at))?;
        if let Some(nl) = chunk.iter().position(|&b| b == NL) {
            return Ok(Some(at + len64(nl) + 1));
        }
        at += MAX_READ;
    }
    Ok(None)
}

/// Where a read with no usable cursor starts: the tail window, moved to the start of a whole line.
fn first_start(file: &File, size: u64) -> io::Result<Cursor> {
    if size <= FIRST_WINDOW {
        return Ok(Cursor::default());
    }
    let offset = line_end(file, size - FIRST_WINDOW, size)?.unwrap_or(size);
    Ok(Cursor {
        offset,
        line: lines_before(file, offset)?,
        entry: None,
    })
}

/// The whole lines after `cursor` (or the tail window without one): at most [`MAX_READ`] bytes of them, or the first
/// alone. `None` when the file cannot be read (missing, most often).
pub fn read_session(path: &Path, cursor: Option<&Cursor>) -> Option<ReadResult> {
    let size = std::fs::metadata(path).ok()?.len();
    let file = File::open(path).ok()?;
    read_open(&file, size, cursor).ok()
}

fn read_open(file: &File, size: u64, cursor: Option<&Cursor>) -> io::Result<ReadResult> {
    let mut reset = None;
    let at = match cursor {
        None => first_start(file, size)?,
        Some(c) if c.offset > size => {
            reset = Some(format!(
                "file shrank below the cursor ({size} < {})",
                c.offset
            ));
            first_start(file, size)?
        }
        Some(c) if still_there(file, c)? => c.clone(),
        Some(c) => {
            reset = Some(format!(
                "entry {} is no longer before byte {}",
                c.entry.as_deref().unwrap_or("?"),
                c.offset
            ));
            first_start(file, size)?
        }
    };
    let mut buf = read_at(
        file,
        at.offset,
        MAX_READ.min(size.saturating_sub(at.offset)),
    )?;
    if !buf.contains(&NL)
        && let Some(whole) = line_end(file, at.offset + len64(buf.len()), size)?
    {
        buf = read_at(file, at.offset, whole - at.offset)?;
    }
    let end = buf.iter().rposition(|&b| b == NL).map_or(0, |end| end + 1);
    let (entries, next) = lines_from(buf.get(..end).unwrap_or_default(), &at);
    Ok(ReadResult {
        entries,
        next,
        reset,
        start: at,
    })
}

/// The whole lines of `buf`, read from the file at `at`, and the cursor after the last of them.
fn lines_from(buf: &[u8], at: &Cursor) -> (Vec<ReadEntry>, Cursor) {
    let mut entries = Vec::new();
    let mut next = at.clone();
    let mut start = 0;
    for piece in buf.split_inclusive(|&b| b == NL) {
        let nl = start + piece.len() - 1;
        let text = String::from_utf8_lossy(piece.get(..piece.len() - 1).unwrap_or_default());
        let entry = if text.trim().is_empty() {
            None
        } else {
            as_entry(&text)
        };
        next = Cursor {
            offset: at.offset + len64(nl) + 1,
            line: next.line + 1,
            entry: id_of(entry.as_ref()),
        };
        if let Some(entry) = entry {
            entries.push(ReadEntry {
                line: next.line,
                id: next.entry.clone(),
                entry,
                after: next.clone(),
            });
        }
        start = nl + 1;
    }
    (entries, next)
}

/// The page of whole lines that ends at `end`, a cursor a read started at: the [`FIRST_WINDOW`] before it, moved to
/// the start of a whole line, or the one line ending there when that line alone is longer. A page that cannot end at
/// `end` (the file shrank below it, or it does not start a line) reads nothing and says why in `reset`. `None` when the
/// file cannot be read.
pub fn read_session_before(path: &Path, end: &Cursor) -> Option<ReadResult> {
    let size = std::fs::metadata(path).ok()?.len();
    let file = File::open(path).ok()?;
    read_open_before(&file, size, end).ok()
}

#[expect(
    clippy::naive_bytecount,
    reason = "a newline count per page; not worth the bytecount dependency"
)]
fn read_open_before(file: &File, size: u64, end: &Cursor) -> io::Result<ReadResult> {
    let misfit = if end.offset > size {
        Some(format!(
            "file shrank below the cursor ({size} < {})",
            end.offset
        ))
    } else if end.offset > 0 && read_at(file, end.offset - 1, 1)? != [NL] {
        Some(format!("byte {} does not start a line", end.offset))
    } else {
        None
    };
    if let Some(reason) = misfit {
        return Ok(ReadResult {
            entries: Vec::new(),
            next: Cursor::default(),
            reset: Some(reason),
            start: Cursor::default(),
        });
    }
    let offset = page_start(file, end.offset)?;
    let buf = read_at(file, offset, end.offset - offset)?;
    let start = Cursor {
        offset,
        line: end
            .line
            .saturating_sub(len64(buf.iter().filter(|&&b| b == NL).count())),
        entry: None,
    };
    let (entries, next) = lines_from(&buf, &start);
    Ok(ReadResult {
        entries,
        next,
        reset: None,
        start,
    })
}

/// Where the page ending at `end` starts: [`FIRST_WINDOW`] before it, at the start of the next whole line, or at the
/// start of the line ending at `end` when no other line starts in the window.
fn page_start(file: &File, end: u64) -> io::Result<u64> {
    if end <= FIRST_WINDOW {
        return Ok(0);
    }
    match line_end(file, end - FIRST_WINDOW, end)? {
        Some(at) if at < end => Ok(at),
        _ => line_start(file, end - 1),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! The TS cursor cases (all four): appended lines only, rewrites, long files.

    use std::io::Write as _;
    use std::path::{Path, PathBuf};

    use serde_json::json;
    use tempfile::TempDir;

    use super::{
        Cursor, FIRST_WINDOW, MAX_READ, ReadResult, len64, read_session, read_session_before,
    };

    fn line(id: &str, role: &str, text: &str) -> String {
        json!({
            "id": id,
            "type": "message",
            "timestamp": "2026-11-23T09:00:00.000Z",
            "message": {"role": role, "content": [{"type": "text", "text": text}]},
        })
        .to_string()
    }

    fn setup() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let session = dir.path().join("s.jsonl");
        (dir, session)
    }

    fn append(path: &Path, text: &str) {
        std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    fn ids_lines(read: &ReadResult) -> Vec<(String, u64)> {
        read.entries
            .iter()
            .map(|e| (e.id.clone().unwrap(), e.line))
            .collect()
    }

    fn ids(read: &ReadResult) -> Vec<String> {
        read.entries.iter().map(|e| e.id.clone().unwrap()).collect()
    }

    #[test]
    fn reads_only_what_was_appended_since_the_cursor_and_never_a_half_written_line() {
        let (_dir, session) = setup();
        std::fs::write(
            &session,
            format!(
                "{}\n{}\n",
                line("a", "user", "one"),
                line("b", "assistant", "two")
            ),
        )
        .unwrap();
        let first = read_session(&session, None).unwrap();
        assert_eq!(
            ids_lines(&first),
            [("a".to_owned(), 1), ("b".to_owned(), 2)]
        );
        append(
            &session,
            &format!(
                "{}\n{{\"id\":\"d\",\"type\":\"mess",
                line("c", "user", "three")
            ),
        );
        let second = read_session(&session, Some(&first.next)).unwrap();
        assert_eq!(ids(&second), ["c"]);
        assert_eq!(second.reset, None);
        append(&session, "age\"}\n");
        let third = read_session(&session, Some(&second.next)).unwrap();
        assert_eq!(ids_lines(&third), [("d".to_owned(), 4)]);
    }

    #[test]
    fn starts_over_from_the_tail_when_the_file_was_rewritten_under_the_cursor() {
        let (_dir, session) = setup();
        std::fs::write(
            &session,
            format!(
                "{}\n{}\n",
                line("a", "user", "one"),
                line("b", "user", "two")
            ),
        )
        .unwrap();
        let first = read_session(&session, None).unwrap();
        std::fs::write(
            &session,
            format!(
                "{}\n{}\n",
                line("x", "user", "other"),
                line("y", "user", "file!")
            ),
        )
        .unwrap();
        let again = read_session(&session, Some(&first.next)).unwrap();
        assert!(again.reset.as_ref().unwrap().contains("entry b"));
        assert_eq!(ids(&again), ["x", "y"]);
    }

    #[test]
    fn reads_a_long_sessions_recent_window_first_with_its_true_line_numbers() {
        let (_dir, session) = setup();
        let filler = line("f", "user", &"x".repeat(1000));
        let window = usize::try_from(FIRST_WINDOW).unwrap();
        let count = (window * 3 / 2).div_ceil(filler.len());
        let mut text = vec![filler; count].join("\n");
        text.push('\n');
        text.push_str(&line("z", "user", "last"));
        text.push('\n');
        std::fs::write(&session, text).unwrap();
        let read = read_session(&session, None).unwrap();
        let last = read.entries.last().unwrap();
        assert_eq!(last.id.as_deref(), Some("z"));
        assert_eq!(last.line, u64::try_from(count).unwrap() + 1);
        assert!(read.entries.len() < count);
    }

    #[test]
    fn a_first_read_whose_window_opens_inside_a_long_line_starts_after_that_line_not_at_the_files_end()
     {
        let (_dir, session) = setup();
        let window = usize::try_from(FIRST_WINDOW).unwrap();
        std::fs::write(
            &session,
            format!(
                "{}\n{}\n{}\n",
                line("a", "user", "one"),
                line("b", "assistant", &"x".repeat(2 * window)),
                line("z", "user", "last")
            ),
        )
        .unwrap();
        let read = read_session(&session, None).unwrap();
        assert_eq!(ids_lines(&read), [("z".to_owned(), 3)]);
    }

    #[test]
    fn pages_back_from_the_tail_window_to_the_first_line_each_page_ending_where_the_later_one_starts()
     {
        let (_dir, session) = setup();
        let window = usize::try_from(FIRST_WINDOW).unwrap();
        let filler = line("f0", "user", &"x".repeat(1000));
        let count = (window * 5 / 2).div_ceil(filler.len());
        let lines: Vec<String> = (0..count)
            .map(|i| line(&format!("f{i}"), "user", &"x".repeat(1000)))
            .collect();
        std::fs::write(&session, format!("{}\n", lines.join("\n"))).unwrap();
        let mut page = read_session(&session, None).unwrap();
        let mut pages = 1;
        let mut read = ids_lines(&page);
        while page.start.offset > 0 {
            let earlier = read_session_before(&session, &page.start).unwrap();
            assert_eq!(earlier.reset, None);
            assert_eq!(
                (earlier.next.offset, earlier.next.line),
                (page.start.offset, page.start.line)
            );
            read.splice(0..0, ids_lines(&earlier));
            page = earlier;
            pages += 1;
        }
        let every: Vec<(String, u64)> = (0..count)
            .map(|i| (format!("f{i}"), len64(i + 1)))
            .collect();
        assert_eq!(read, every);
        assert_eq!(pages, 3);
    }

    #[test]
    fn a_page_ending_at_a_line_longer_than_the_window_is_that_line_alone() {
        let (_dir, session) = setup();
        let window = usize::try_from(FIRST_WINDOW).unwrap();
        std::fs::write(
            &session,
            format!(
                "{}\n{}\n{}\n",
                line("a", "user", "one"),
                line("b", "assistant", &"x".repeat(2 * window)),
                line("z", "user", "last")
            ),
        )
        .unwrap();
        let tail = read_session(&session, None).unwrap();
        assert_eq!(ids_lines(&tail), [("z".to_owned(), 3)]);
        let long = read_session_before(&session, &tail.start).unwrap();
        assert_eq!(ids_lines(&long), [("b".to_owned(), 2)]);
        let first = read_session_before(&session, &long.start).unwrap();
        assert_eq!(ids_lines(&first), [("a".to_owned(), 1)]);
        assert_eq!(first.start.offset, 0);
    }

    #[test]
    fn a_page_cannot_end_inside_a_line_or_past_the_end_and_says_why() {
        let (_dir, session) = setup();
        let a = line("a", "user", "one");
        std::fs::write(&session, format!("{a}\n{}\n", line("b", "user", "two"))).unwrap();
        let inside = Cursor {
            offset: 3,
            line: 0,
            entry: None,
        };
        let read = read_session_before(&session, &inside).unwrap();
        assert_eq!(ids(&read), Vec::<String>::new());
        assert_eq!(read.reset.as_deref(), Some("byte 3 does not start a line"));
        let past = Cursor {
            offset: 10_000,
            line: 5,
            entry: None,
        };
        let read = read_session_before(&session, &past).unwrap();
        assert_eq!(ids(&read), Vec::<String>::new());
        assert!(
            read.reset
                .unwrap()
                .starts_with("file shrank below the cursor")
        );
        let after_a = Cursor {
            offset: len64(a.len() + 1),
            line: 1,
            entry: None,
        };
        assert_eq!(
            ids_lines(&read_session_before(&session, &after_a).unwrap()),
            [("a".to_owned(), 1)]
        );
    }

    #[test]
    fn a_line_longer_than_one_read_is_read_alone_and_a_blank_line_only_moves_the_cursor() {
        let (_dir, session) = setup();
        let a = line("a", "user", "one");
        std::fs::write(&session, format!("{a}\n")).unwrap();
        let first = read_session(&session, None).unwrap();
        let big = line(
            "big",
            "user",
            &"x".repeat(usize::try_from(MAX_READ).unwrap()),
        );
        append(
            &session,
            &format!("   \n{big}\n{}\n", line("c", "user", "three")),
        );
        let blank = read_session(&session, Some(&first.next)).unwrap();
        assert_eq!(ids(&blank), Vec::<String>::new());
        assert_eq!(
            (blank.next.offset, blank.next.line),
            (len64(a.len() + 1 + 4), 2)
        );
        let long = read_session(&session, Some(&blank.next)).unwrap();
        assert_eq!(ids_lines(&long), [("big".to_owned(), 3)]);
        assert_eq!(long.next.offset, blank.next.offset + len64(big.len() + 1));
        let after = read_session(&session, Some(&long.next)).unwrap();
        assert_eq!(ids_lines(&after), [("c".to_owned(), 4)]);
    }
}
