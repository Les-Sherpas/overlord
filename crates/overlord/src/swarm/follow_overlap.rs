//! What a continuation (`dispatch --follows <slug>`) must not take twice: a check the still-open predecessor says it
//! owns or waits on. The new brief is compared with the predecessor's notes, and overlord tells the dispatcher (in the
//! dispatch's answer) and the predecessor's session (once), so two tickets never own the same check.

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;

use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::store::notes::notes_of;
use crate::store::tickets::record_of;

/// A note line is about ownership or a wait when it contains one of these (case-insensitive).
const OWNERSHIP_MARKERS: &[&str] = &[
    "owns",
    "owner",
    "waiting on",
    "waits on",
    "to-do",
    "todo",
    "left open",
    "still to",
];

/// Words of four letters or more that say nothing about which check a line is about: the markers' own words,
/// auxiliaries and connectives.
const STOPWORDS: &[&str] = &[
    "owns", "owner", "waiting", "waits", "left", "open", "still", "todo", "that", "this", "with",
    "from", "have", "will", "they", "them", "then", "than", "there", "which", "when", "what",
    "into", "over", "only", "also", "must", "should", "ticket", "note", "does", "done", "each",
    "your",
];

/// The fewest significant words a note line and a brief line share to overlap, when no strong token is shared.
const MIN_SHARED_WORDS: usize = 2;

/// One note line of the predecessor and the line of the new brief it overlaps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overlap {
    pub note: String,
    pub brief_line: String,
}

/// What a dispatch with `follows` learned about the ticket it follows, to answer and to tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Continuation {
    /// The predecessor's session when it is open and has one: the one to tell.
    pub session: Option<String>,
    /// Empty for a closed predecessor.
    pub overlaps: Vec<Overlap>,
}

/// The predecessor `follows`' session and the overlaps between its notes and `brief`. A closed predecessor owns
/// nothing: no session, no overlaps.
pub fn continuation(db: &Db, key: &str, follows: &str, brief: &str) -> Result<Continuation, Error> {
    let ticket = record_of(db, key, follows)?;
    if !ticket.is_open() {
        return Ok(Continuation {
            session: None,
            overlaps: Vec::new(),
        });
    }
    let notes: Vec<String> = notes_of(db, key, follows)?
        .into_iter()
        .map(|n| n.text)
        .collect();
    Ok(Continuation {
        session: ticket.session,
        overlaps: overlaps(&notes, brief),
    })
}

/// The ownership or wait lines of `notes` that share a topic with a line of `brief`: one overlap per note line, with
/// the first brief line it shares a topic with.
pub fn overlaps(notes: &[String], brief: &str) -> Vec<Overlap> {
    let brief_lines: Vec<(&str, Words)> = brief
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| (l, Words::of(l)))
        .collect();
    let mut found = Vec::new();
    for line in notes.iter().flat_map(|n| n.lines()).map(str::trim) {
        let lower = line.to_lowercase();
        if !OWNERSHIP_MARKERS.iter().any(|m| lower.contains(m)) {
            continue;
        }
        let words = Words::of(line);
        if let Some((brief_line, _)) = brief_lines.iter().find(|(_, b)| words.overlaps(b)) {
            found.push(Overlap {
                note: line.to_owned(),
                brief_line: (*brief_line).to_owned(),
            });
        }
    }
    found
}

/// The warning sentence the dispatcher reads when `overlaps` is not empty.
pub fn warning(follows: &str, overlaps: &[Overlap]) -> Option<String> {
    (!overlaps.is_empty()).then(|| {
        format!(
            "{follows} is still open and its notes say it owns or waits on {} thing(s) this brief repeats: name in the brief what {follows} still owns and take only the rest, or two tickets will own the same check",
            overlaps.len()
        )
    })
}

/// Tell the open predecessor's `session` once that `new_slug` follows it, with the overlapping lines if any.
pub async fn tell_predecessor(
    notify: &dyn Notify,
    session: &str,
    old_slug: &str,
    new_slug: &str,
    overlaps: &[Overlap],
) -> Result<(), Error> {
    let subject = format!(
        "{new_slug} follows this ticket: say in a note what you still own; it owns the rest"
    );
    let body = overlaps
        .iter()
        .map(|o| {
            format!(
                "- your note \"{}\" overlaps its brief line \"{}\"",
                o.note, o.brief_line
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let notice = Notice {
        tag: old_slug,
        subject: &subject,
        from: OVERLORD,
        body: &body,
    };
    tell(notify, session, &notice).await
}

/// The significant words and the strong tokens (URL, pull request reference, slug) of one line, lowercased.
struct Words {
    words: BTreeSet<String>,
    strong: BTreeSet<String>,
}

impl Words {
    fn of(line: &str) -> Words {
        let lower = line.to_lowercase();
        let strong = lower
            .split_whitespace()
            .map(|t| t.trim_matches(|c: char| ",;:.()[]<>\"'`".contains(c)))
            .filter(|t| is_strong(t))
            .map(str::to_owned)
            .collect();
        let words = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 4 && !STOPWORDS.contains(w))
            .map(str::to_owned)
            .collect();
        Words { words, strong }
    }

    fn overlaps(&self, other: &Words) -> bool {
        self.strong.intersection(&other.strong).next().is_some()
            || self.words.intersection(&other.words).count() >= MIN_SHARED_WORDS
    }
}

/// A URL, a pull request reference (`#12`, `owner/repo#12`) or a slug (`recordings-to-gcs`: lowercase words joined by
/// hyphens): one shared token names the same thing.
fn is_strong(token: &str) -> bool {
    if token.starts_with("http://") || token.starts_with("https://") {
        return true;
    }
    if let Some((_, number)) = token.rsplit_once('#') {
        return !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
    }
    token != "to-do"
        && token.len() >= 6
        && token.contains('-')
        && !token.starts_with('-')
        && !token.ends_with('-')
        && token
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn notes(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn a_note_line_without_an_ownership_marker_never_overlaps() {
        let found = overlaps(
            &notes(&["Ran the edu proof of the recordings upload"]),
            "Run the edu proof of the recordings upload",
        );
        assert_eq!(found, Vec::new());
    }

    #[test]
    fn two_shared_significant_words_overlap_and_one_does_not() {
        let owned = notes(&["This ticket owns the edu proof of the upload."]);
        let two = overlaps(&owned, "Do the edu proof\nOther: upload proof checks");
        assert_eq!(two.len(), 1, "{two:?}");
        assert_eq!(
            two.first().map(|o| o.brief_line.as_str()),
            Some("Other: upload proof checks")
        );
        assert_eq!(
            overlaps(&owned, "Prove it on edu, nothing about uploads"),
            Vec::new()
        );
    }

    #[test]
    fn a_shared_slug_or_pull_request_reference_overlaps_alone() {
        let found = overlaps(
            &notes(&["Waiting on #451 to merge", "todo: see recordings-to-gcs"]),
            "Rebase after #451.\nThen read recordings-to-gcs.",
        );
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn the_markers_own_words_do_not_count_as_a_shared_topic() {
        let found = overlaps(
            &notes(&["still to do: waiting on owner"]),
            "Waiting on the owner, still to do it",
        );
        assert_eq!(found, Vec::new());
    }
}
