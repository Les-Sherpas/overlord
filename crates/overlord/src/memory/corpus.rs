//! What the local memory indexes: the workspace's own records, curated, never every event. A ticket's title and brief
//! (what was asked), its notes (what the session did, checked and decided, the close's summary among them), the open
//! Keep in mind pins (decisions the main session took), and, behind `memory.sessions`, the text of each message in the
//! workspace's session transcripts. Not indexed: what git, the ticket table or the merge queue already answer, and no
//! per-close "subject X was completed" outcome, Hindsight's noise.
//!
//! Each record becomes one or more [`Doc`]s, chunked to [`CHUNK_CHARS`] so one embedding covers one passage: the
//! embedder reads at most 512 tokens and a whole brief would blur into one vector.

use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_db::Db;
use serde_json::Value;

use crate::session_files::entry::{as_entry, content_of, entry_ts, message_of};

/// The longest chunk, in characters: ~300 tokens, well inside the embedder's 512.
pub const CHUNK_CHARS: usize = 500;
/// A transcript message shorter than this says too little to recall ("ok", "done").
pub const SESSION_MESSAGE_MIN: usize = 80;

/// Where a doc came from (`memory_docs.source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// A ticket's title and brief.
    Subject,
    /// A ticket note.
    Note,
    /// A Keep in mind pin.
    Pin,
    /// A session transcript's message.
    Session,
    /// An item a session retained (`memory retain`).
    Retain,
}

impl Source {
    pub const ALL: [Source; 5] = [
        Source::Subject,
        Source::Note,
        Source::Pin,
        Source::Session,
        Source::Retain,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Source::Subject => "subject",
            Source::Note => "note",
            Source::Pin => "pin",
            Source::Session => "session",
            Source::Retain => "retain",
        }
    }
}

/// One chunk to index: its source, its key within the source (`ref`), its text, tags and time.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub source: Source,
    pub reference: String,
    pub text: String,
    pub tags: Vec<String>,
    pub ts: f64,
}

/// `text` cut into chunks of at most `max` characters: paragraphs (blank-line separated) packed whole while they fit,
/// a longer paragraph cut at its last space before `max`, else hard at `max`. Whitespace-only text gives none.
pub fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for paragraph in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        let fits = current.chars().count() + 2 + paragraph.chars().count() <= max;
        if !current.is_empty() && !fits {
            out.push(std::mem::take(&mut current));
        }
        if paragraph.chars().count() <= max {
            if !current.is_empty() {
                current.push_str("\n\n");
            }
            current.push_str(paragraph);
            continue;
        }
        let mut rest = paragraph;
        while rest.chars().count() > max {
            let hard = rest.char_indices().nth(max).map_or(rest.len(), |(i, _)| i);
            let cut = rest
                .get(..hard)
                .and_then(|head| head.rfind(char::is_whitespace))
                .filter(|at| *at > 0)
                .unwrap_or(hard);
            let (head, tail) = rest.split_at(cut);
            out.push(head.trim_end().to_owned());
            rest = tail.trim_start();
        }
        rest.clone_into(&mut current);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The docs of one record: each chunk of `body` headed by `head` (so a chunk alone still says what it is about), keyed
/// `<reference>#<n>`.
fn record(
    source: Source,
    reference: &str,
    head: &str,
    body: &str,
    tags: &[String],
    ts: f64,
) -> Vec<Doc> {
    let room = CHUNK_CHARS
        .saturating_sub(head.chars().count() + 1)
        .max(200);
    let parts = chunks(body, room);
    let parts = if parts.is_empty() {
        vec![String::new()]
    } else {
        parts
    };
    parts
        .into_iter()
        .enumerate()
        .map(|(n, part)| Doc {
            source,
            reference: format!("{reference}#{n}"),
            text: if part.is_empty() {
                head.to_owned()
            } else {
                format!("{head}\n{part}")
            },
            tags: tags.to_vec(),
            ts,
        })
        .collect()
}

/// The workspace's tickets, ticket notes and open Keep in mind pins, as docs.
pub fn record_docs(db: &Db, key: &str) -> Result<Vec<Doc>, Error> {
    let mut docs = Vec::new();
    let mut subjects = db
        .conn()
        .prepare("SELECT slug, title, body, created_ts FROM subjects WHERE workspace=? ORDER BY created_ts, slug")?;
    let rows = subjects.query_map([key], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })?;
    for row in rows {
        let (slug, title, body, ts) = row?;
        let tags = vec![format!("subject:{slug}")];
        docs.extend(record(
            Source::Subject,
            &slug,
            &format!("[{slug}] {title}"),
            &body,
            &tags,
            ts,
        ));
    }
    let mut notes = db.conn().prepare(
        "SELECT id, slug, session, text, ts FROM subject_notes WHERE workspace=? ORDER BY id",
    )?;
    let rows = notes.query_map([key], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, f64>(4)?,
        ))
    })?;
    for row in rows {
        let (id, slug, session, text, ts) = row?;
        let tags = vec![format!("subject:{slug}"), format!("session:{session}")];
        docs.extend(record(
            Source::Note,
            &id.to_string(),
            &format!("[{slug}] note by {session}:"),
            &text,
            &tags,
            ts,
        ));
    }
    let mut pins = db.conn().prepare(
        "SELECT id, CASE WHEN text = '' THEN title ELSE title || char(10) || text END, created_ts FROM pins WHERE workspace=? AND kind='note' AND source IS NULL AND done_ts IS NULL ORDER BY created_ts, id",
    )?;
    let rows = pins.query_map([key], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })?;
    for row in rows {
        let (id, text, ts) = row?;
        let tags = vec!["kind:keep-in-mind".to_owned()];
        docs.extend(record(Source::Pin, &id, "Keep in mind:", &text, &tags, ts));
    }
    Ok(docs)
}

/// The transcripts of the workspace's sessions that still exist: the file each of its sessions recorded
/// (`sessions.session_file`), sorted. A transcript is only ever the workspace's own: it is named by its own session. A
/// retired session's transcript stays in the corpus: the conversation is what a recall is for, and the corpus is
/// bounded by age through the session-doc cap ([`super::store::prune`]), not by who is still running.
pub fn session_files(db: &Db, key: &str) -> Result<Vec<PathBuf>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT session_file FROM sessions WHERE workspace=? AND session_file IS NOT NULL ORDER BY session_file",
    )?;
    let paths = stmt
        .query_map([key], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(paths
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect())
}

/// The ref prefix of every doc of one transcript: its file name.
pub fn session_prefix(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    format!("{name}:")
}

/// Where a dispatch's prompt starts the block of recalled facts (`memory::hooks`, `hindsight::hooks`), which closes it.
const RECALLED_BLOCK: &str = "\n\n## Workspace memory (";

/// `text` without the recalled facts a dispatch appended to it: indexing them again would feed a recall its own
/// earlier answers.
fn without_recalled_block(text: &str) -> &str {
    text.find(RECALLED_BLOCK)
        .map_or(text, |at| text.get(..at).unwrap_or(text))
}

/// One message's text: its `text` blocks joined.
fn message_text(entry: &serde_json::Map<String, Value>) -> Option<(String, String)> {
    if entry.get("type").and_then(Value::as_str) != Some("message") {
        return None;
    }
    let message = message_of(entry);
    let role = message.get("role").and_then(Value::as_str)?;
    if role != "user" && role != "assistant" {
        return None;
    }
    let text = match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        _ => content_of(message)
            .into_iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    Some((role.to_owned(), text))
}

/// A transcript's user and assistant messages of at least [`SESSION_MESSAGE_MIN`] characters, as docs keyed
/// `<file name>:<line>#<n>`; tool calls and their results are left out. An unreadable file gives none.
pub fn session_docs(path: &Path) -> Vec<Doc> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let prefix = session_prefix(path);
    let file_tag = format!("session-file:{}", prefix.trim_end_matches(':'));
    let mut docs = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        let Some(entry) = as_entry(line) else {
            continue;
        };
        let Some((role, body)) = message_text(&entry) else {
            continue;
        };
        let body = without_recalled_block(&body);
        if body.trim().chars().count() < SESSION_MESSAGE_MIN {
            continue;
        }
        let ts = entry_ts(&entry).unwrap_or(0.0);
        let tags = vec![file_tag.clone(), format!("role:{role}")];
        docs.extend(record(
            Source::Session,
            &format!("{prefix}{}", line_no + 1),
            &format!("[session {role}]"),
            body,
            &tags,
            ts,
        ));
    }
    docs
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::memory::test_db;

    #[test]
    fn short_paragraphs_pack_into_one_chunk_and_a_long_one_is_cut_at_a_space() {
        assert_eq!(chunks("a b\n\nc d", 20), vec!["a b\n\nc d"]);
        assert_eq!(chunks("one two\n\nthree", 9), vec!["one two", "three"]);
        let cut = chunks("alpha beta gamma delta", 12);
        assert_eq!(cut, vec!["alpha beta", "gamma delta"]);
        assert!(cut.iter().all(|c| c.chars().count() <= 12));
        assert_eq!(chunks("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(chunks(" \n\n ", 10), Vec::<String>::new());
    }

    #[test]
    fn records_give_tickets_notes_and_the_open_main_keep_in_mind_pins_only() {
        let (db, key) = test_db();
        db.conn()
            .execute_batch(
                "INSERT INTO subjects (workspace, slug, title, body, created_ts) VALUES ('/w', 'fix-a', 'Fix A', 'The brief.', 5);
                 INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('/w', 'fix-a', 'Ann', 'Chose retries: 3.', 6);
                 INSERT INTO pins (workspace, id, title, text, level, created_ts, updated_ts, kind, source) VALUES
                   ('/w', 'P1', 'Deploys wait for the user', 'Until the review.', 'NONE', 7, 7, 'note', NULL),
                   ('/w', 'P2', 'Gone', '', 'NONE', 7, 7, 'note', NULL),
                   ('/w', 'P3', 'A job keeps this one', '', 'NONE', 7, 7, 'note', 'job:x'),
                   ('/w', 'D1', 'A report', '', 'NONE', 7, 7, 'doc', NULL);
                 UPDATE pins SET done_ts=8 WHERE id='P2';",
            )
            .unwrap();
        let docs = record_docs(&db, &key).unwrap();
        let shown: Vec<(Source, &str, &str)> = docs
            .iter()
            .map(|d| (d.source, d.reference.as_str(), d.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            vec![
                (Source::Subject, "fix-a#0", "[fix-a] Fix A\nThe brief."),
                (
                    Source::Note,
                    "1#0",
                    "[fix-a] note by Ann:\nChose retries: 3."
                ),
                (
                    Source::Pin,
                    "P1#0",
                    "Keep in mind:\nDeploys wait for the user\nUntil the review."
                ),
            ]
        );
        assert_eq!(docs[1].tags, vec!["subject:fix-a", "session:Ann"]);
        assert_eq!(docs[0].ts, 5.0);
    }

    #[test]
    fn a_transcript_gives_its_long_user_and_assistant_texts_and_skips_tools() {
        let dir = tempfile::tempdir().unwrap();
        let long = "x".repeat(SESSION_MESSAGE_MIN);
        let lines = [
            r#"{"type":"session","cwd":"/wt/a"}"#.to_owned(),
            format!(r#"{{"type":"message","message":{{"role":"user","content":[{{"type":"text","text":"{long}"}}]}}}}"#),
            r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}"#.to_owned(),
            format!(r#"{{"type":"message","message":{{"role":"toolResult","content":[{{"type":"text","text":"{long}"}}]}}}}"#),
            format!(r#"{{"type":"message","message":{{"role":"assistant","content":[{{"type":"toolCall","name":"x"}},{{"type":"text","text":"{long} done"}}]}}}}"#),
            "not json".to_owned(),
        ];
        let path = dir.path().join("1_u.jsonl");
        std::fs::write(&path, lines.join("\n")).unwrap();
        let docs = session_docs(&path);
        let refs: Vec<&str> = docs.iter().map(|d| d.reference.as_str()).collect();
        assert_eq!(refs, vec!["1_u.jsonl:2#0", "1_u.jsonl:5#0"]);
        assert_eq!(docs[1].text, format!("[session assistant]\n{long} done"));
        assert_eq!(docs[0].tags, vec!["session-file:1_u.jsonl", "role:user"]);
        assert_eq!(
            without_recalled_block(
                "the brief\n\n## Workspace memory (local index, …)\n- an old fact"
            ),
            "the brief"
        );
        assert_eq!(session_docs(&dir.path().join("missing.jsonl")).len(), 0);
    }

    #[test]
    fn only_the_transcripts_the_workspace_sessions_recorded_and_that_exist_are_its_own() {
        let (db, key) = test_db();
        let root = tempfile::tempdir().unwrap();
        let (mine, gone) = (
            root.path().join("mine.jsonl"),
            root.path().join("gone.jsonl"),
        );
        std::fs::write(&mine, "").unwrap();
        std::fs::write(root.path().join("other.jsonl"), "").unwrap();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/v', 1, 1)",
                [],
            )
            .unwrap();
        for (workspace, name, file) in [
            ("/w", "Ann", &mine),
            ("/w", "Bob", &gone),
            ("/v", "Cy", &root.path().join("other.jsonl")),
        ] {
            db.conn()
                .execute(
                    "INSERT INTO sessions (workspace, name, profile, session_file, created_ts) VALUES (?, ?, 'worker', ?, 1)",
                    rusqlite::params![workspace, name, file.to_string_lossy()],
                )
                .unwrap();
        }
        assert_eq!(session_files(&db, &key).unwrap(), vec![mine]);
    }
}
