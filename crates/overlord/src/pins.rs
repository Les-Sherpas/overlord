//! The main session's pins, what the user will need once the conversation buries it (a link, a command to
//! run, a decision, a step by hand, a document written for the user). The main session writes hers (`overlord pin`); a workspace
//! job keeps its own through [`Store::keep_source_pin`], one open pin per `source`. Every main pin says how it ends: a
//! note on its condition (a pull request merged or closed, a ticket or a todo closed) or its expiry (24 h when it names
//! no condition), a document on its condition, when its file goes, after 7 days, or when another is pinned under the same title or with the same content.
//! A pin added with no condition gets the one it names ([`Store::add_kept`]): a pull request it links or cites, else a
//! ticket it links (an artifact's, a task's) or cites by slug, a document the ticket whose worktree holds it.
//! [`end_due`] ends them; the main session, or the user from the panel, may mark one done sooner. [`Store::open_now`]
//! reads the open ones from live state, so one whose end holds leaves the panel before the pass marks it. A job's pin
//! has no condition and no expiry: its job holds it. Done pins keep their row.

use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::Path;

use overlord_core::Error;
use overlord_core::json::{is_js_space, js_trim, repr, slice_utf16, stringify};
use overlord_core::levels::{Level, level_rank_sql, parse_level};
use overlord_core::state::iso;
use overlord_db::Db;
use overlord_db::ids::next_id;

use crate::config::stored::{
    DOC_TTL_DAYS, DOC_TTL_SETTING, NOTE_TTL_DAYS, NOTE_TTL_SETTING, PR_TTL_DAYS, PR_TTL_SETTING,
};
use crate::store::stored::stored_int;
use rusqlite::{OptionalExtension as _, Row};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::store::tickets::record_of;

/// The longest note `--text` (its Markdown body, optional), in UTF-16 units as TS counts `.length`: newlines allowed.
pub const NOTE_MAX: usize = 1200;
/// The longest pin title (one line of plain text), in UTF-16 units.
pub const TITLE_MAX: usize = 80;
/// The three lifetimes a pin with no `--expires` of its own falls back to (`pins.note-ttl-days`, `pins.doc-ttl-days`,
/// `pins.pr-ttl-days`), in seconds, as one workspace stores them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lifetimes {
    /// How long a note that names no condition lives.
    pub(crate) note: i64,
    /// How long a document pin lives.
    pub(crate) doc: i64,
    /// How long a note ending on a pull request lives: GitHub may never answer for a mistyped or unreachable one.
    pub(crate) pr: i64,
}

impl Lifetimes {
    /// The workspace's three, each falling back to its code default.
    pub(crate) fn read(db: &Db, key: &str) -> Result<Lifetimes, Error> {
        Ok(Lifetimes {
            note: days(db, key, NOTE_TTL_SETTING, NOTE_TTL_DAYS)?,
            doc: days(db, key, DOC_TTL_SETTING, DOC_TTL_DAYS)?,
            pr: days(db, key, PR_TTL_SETTING, PR_TTL_DAYS)?,
        })
    }
}

/// A whole number of days setting, in seconds.
fn days(db: &Db, key: &str, id: &str, fallback: i64) -> Result<i64, Error> {
    stored_int(db, key, id, fallback)?
        .checked_mul(86_400)
        .ok_or_else(|| Error::refused(format!("{id} is too many days")))
}
/// The least time between two GitHub reads of one pin's pull request.
pub const PR_RECHECK_SECONDS: f64 = 300.0;
/// The most pull requests read from GitHub per workspace and round.
pub const PR_BATCH: usize = 8;

const SPAN_MIN: i64 = 60;
const SPAN_MAX: i64 = 30 * 86_400;

/// What ends a note: its pull request merged or closed, its ticket closed, its todo closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Until {
    Pr { repo: String, number: i64 },
    Ticket(String),
    Todo(String),
}

impl Until {
    pub fn kind(&self) -> &'static str {
        match self {
            Until::Pr { .. } => "pr",
            Until::Ticket(_) => "ticket",
            Until::Todo(_) => "todo",
        }
    }

    /// The stored reference: `owner/repo#7`, the ticket's slug, the todo's id.
    pub fn reference(&self) -> String {
        match self {
            Until::Pr { repo, number } => format!("{repo}#{number}"),
            Until::Ticket(slug) => slug.clone(),
            Until::Todo(id) => id.clone(),
        }
    }
}

/// A word of the reference: not empty, no space.
fn word(s: &str) -> Option<&str> {
    (!s.is_empty() && !s.chars().any(is_js_space)).then_some(s)
}

fn positive(digits: &str) -> Option<i64> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| *n > 0)
}

/// `pr:<owner>/<repo>#<n>`, `ticket:<slug>` or `todo:<id>`.
pub fn parse_until(s: &str) -> Result<Until, Error> {
    let pr = |rest: &str| {
        let (repo, number) = rest.split_once('#')?;
        let (owner, name) = repo.split_once('/')?;
        word(owner)?;
        word(name).filter(|n| !n.contains('/'))?;
        Some(Until::Pr {
            repo: repo.to_owned(),
            number: positive(number)?,
        })
    };
    let (kind, rest) = s.split_once(':').unwrap_or((s, ""));
    match kind {
        "pr" => pr(rest),
        "ticket" => word(rest).map(|slug| Until::Ticket(slug.to_owned())),
        "todo" => word(rest).map(|id| Until::Todo(id.to_owned())),
        _ => None,
    }
    .ok_or_else(|| Error::refused("--until is pr:<owner>/<repo>#<n>, ticket:<slug> or todo:<id>"))
}

/// `30m`, `18h`, `7d`: whole seconds, from 1 minute to 30 days.
pub fn parse_span(s: &str) -> Result<i64, Error> {
    let unit = match s.chars().last() {
        Some('m') => Some(60),
        Some('h') => Some(3_600),
        Some('d') => Some(86_400),
        _ => None,
    };
    unit.and_then(|unit| positive(&s[..s.len() - 1])?.checked_mul(unit))
        .filter(|span| (SPAN_MIN..=SPAN_MAX).contains(span))
        .ok_or_else(|| {
            Error::refused("--expires is a duration like 30m, 18h or 7d, from 1m to 30d")
        })
}

/// Which of the main session's three kinds a note is (rule `keep-in-mind`): what the sweeper may do with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepKind {
    /// A decision with a safe default, already taken: nothing to solve.
    Decision,
    /// What only the user can do (a sign-in, a credential, a call): the sweeper closes it once it verified it done.
    UserOnly,
    /// Irreversible or external with no safe default (a deploy, a release, a deletion, money, sending as the user):
    /// it waits for the user's go, and the sweeper never acts on it nor closes it.
    Irreversible,
}

impl KeepKind {
    pub const ALL: [KeepKind; 3] = [
        KeepKind::Decision,
        KeepKind::UserOnly,
        KeepKind::Irreversible,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            KeepKind::Decision => "decision",
            KeepKind::UserOnly => "user-only",
            KeepKind::Irreversible => "irreversible",
        }
    }

    pub fn parse(s: &str) -> Result<KeepKind, Error> {
        KeepKind::ALL
            .into_iter()
            .find(|k| k.name() == s)
            .ok_or_else(|| {
                Error::refused(format!(
                    "--keep-kind {} is none of decision, user-only, irreversible",
                    repr(s)
                ))
            })
    }
}

/// What a pin is: a note, or a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PinKind {
    Note,
    Doc,
}

impl PinKind {
    /// The kind a stored `pins.kind` names.
    fn parse(id: &str, kind: &str) -> Result<PinKind, Error> {
        match kind {
            "note" => Ok(PinKind::Note),
            "doc" => Ok(PinKind::Doc),
            _ => Err(Error::internal(format!("pin {id}: kind {kind}"))),
        }
    }
}

/// What ends a pin, as its kind: a pull request, a ticket or a todo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum UntilKind {
    Pr,
    Ticket,
    Todo,
}

impl UntilKind {
    /// The kind a stored `pins.until_kind` names.
    fn parse(id: &str, kind: &str) -> Result<UntilKind, Error> {
        match kind {
            "pr" => Ok(UntilKind::Pr),
            "ticket" => Ok(UntilKind::Ticket),
            "todo" => Ok(UntilKind::Todo),
            _ => Err(Error::internal(format!("pin {id}: until {kind}"))),
        }
    }

    /// The word the stored column and the sweeper's lines use.
    pub fn as_str(self) -> &'static str {
        match self {
            UntilKind::Pr => "pr",
            UntilKind::Ticket => "ticket",
            UntilKind::Todo => "todo",
        }
    }
}

/// A pin's condition as the panel reads it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct UntilView {
    pub kind: UntilKind,
    #[serde(rename = "ref")]
    pub reference: String,
}

/// A pin as the CLI and the panel read it, keys in alphabetical order.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct PinView {
    #[schema(required = true)]
    pub cmd: Option<String>,
    #[schema(required = true)]
    pub created: Option<String>,
    #[schema(required = true)]
    pub done: Option<String>,
    /// The evidence the sweeper recorded when it closed the note on a condition it verified; null otherwise.
    #[schema(required = true)]
    pub evidence: Option<String>,
    #[schema(required = true)]
    pub expires: Option<String>,
    pub id: String,
    /// `decision`, `user-only` or `irreversible` (rule `keep-in-mind`); null when the main session named none, and for a
    /// job's pin or a document.
    #[schema(required = true)]
    pub keep_kind: Option<String>,
    /// `note` or `doc`.
    pub kind: PinKind,
    pub level: Level,
    pub links: Vec<String>,
    /// A document pin's file, absolute.
    #[schema(required = true)]
    pub path: Option<String>,
    /// The session that closed the note on verified evidence (the sweeper); null for any other end.
    #[schema(required = true)]
    pub resolved_by: Option<String>,
    /// The workspace job holding the pin; null for the main session's.
    #[schema(required = true)]
    pub source: Option<String>,
    /// A note's optional Markdown body; empty for a document.
    pub text: String,
    /// One line of plain text: what the panel shows while the note is collapsed; a document's name.
    pub title: String,
    #[schema(required = true)]
    pub until: Option<UntilView>,
    #[schema(required = true)]
    pub updated: Option<String>,
}

/// What a pin says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinInput {
    pub title: String,
    /// A note's Markdown body; empty for none, and for a document.
    pub text: String,
    pub links: Vec<String>,
    pub cmd: Option<String>,
    pub level: Level,
    pub until: Option<Until>,
    /// Seconds from now to its expiry.
    pub expires_in: Option<i64>,
    /// A document pin's file: absolute and canonical, checked by the caller.
    pub doc: Option<String>,
}

/// An edit: each field given replaces its value; `links` given replaces the whole list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinChange {
    pub title: Option<String>,
    pub text: Option<String>,
    pub links: Option<Vec<String>>,
    /// None keeps the command; `Some(None)` drops it.
    #[allow(
        clippy::option_option,
        reason = "keep, drop or set: three cases, as TS's undefined/null/string"
    )]
    pub cmd: Option<Option<String>>,
    pub level: Option<Level>,
    /// None keeps the condition; `Some(None)` drops it.
    #[allow(
        clippy::option_option,
        reason = "keep, drop or set: three cases, as `cmd`"
    )]
    pub until: Option<Option<Until>>,
    /// Renews the expiry: this many seconds from now.
    pub expires_in: Option<i64>,
}

/// What `keep_source_pin` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptAction {
    Added,
    Edited,
    Unchanged,
    Done,
    None,
    Dismissed,
}

impl KeptAction {
    pub fn name(self) -> &'static str {
        match self {
            KeptAction::Added => "added",
            KeptAction::Edited => "edited",
            KeptAction::Unchanged => "unchanged",
            KeptAction::Done => "done",
            KeptAction::None => "none",
            KeptAction::Dismissed => "dismissed",
        }
    }
}

/// `keep_source_pin`'s outcome: what it did, and to which pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPin {
    pub action: KeptAction,
    pub id: Option<String>,
}

/// A pull request GitHub is due to be asked about, for the pin it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRead {
    pub id: String,
    pub repo: String,
    pub number: i64,
}

/// A pin [`end_due`] ended, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub id: String,
    pub why: String,
}

/// A `pins` row.
struct PinRow {
    id: String,
    text: String,
    title: String,
    links: String,
    cmd: Option<String>,
    level: String,
    created_ts: f64,
    updated_ts: f64,
    done_ts: Option<f64>,
    kind: String,
    until_kind: Option<String>,
    until_ref: Option<String>,
    expires_ts: Option<f64>,
    path: Option<String>,
    source: Option<String>,
    keep_kind: Option<String>,
    resolved_by: Option<String>,
    evidence: Option<String>,
    end_reason: Option<String>,
}

const COLUMNS: &str = "id, text, links, cmd, level, created_ts, updated_ts, done_ts, kind, until_kind, until_ref, \
                       expires_ts, path, source, title, keep_kind, resolved_by, evidence, end_reason";

fn pin_row(r: &Row<'_>) -> rusqlite::Result<PinRow> {
    Ok(PinRow {
        id: r.get(0)?,
        text: r.get(1)?,
        links: r.get(2)?,
        cmd: r.get(3)?,
        level: r.get(4)?,
        created_ts: r.get(5)?,
        updated_ts: r.get(6)?,
        done_ts: r.get(7)?,
        kind: r.get(8)?,
        until_kind: r.get(9)?,
        until_ref: r.get(10)?,
        expires_ts: r.get(11)?,
        path: r.get(12)?,
        source: r.get(13)?,
        title: r.get(14)?,
        keep_kind: r.get(15)?,
        resolved_by: r.get(16)?,
        evidence: r.get(17)?,
        end_reason: r.get(18)?,
    })
}

impl PinRow {
    fn until(&self) -> Result<Option<Until>, Error> {
        match (&self.until_kind, &self.until_ref) {
            (Some(kind), Some(reference)) => parse_until(&format!("{kind}:{reference}"))
                .map(Some)
                .map_err(|_| Error::internal(format!("pin {}: until {kind}:{reference}", self.id))),
            _ => Ok(None),
        }
    }
}

/// Why the sweeper may not close `row`; none when it may try. An irreversible note waits for the user's go; a note the
/// main session left unclassed is never closed (its kind 3 status is unknown), and says so in its refusal.
fn unresolvable(row: &PinRow) -> Option<&'static str> {
    if row.kind == "doc" {
        return Some("is a document");
    }
    if row.source.is_some() {
        return Some("is a job's pin: its job ends it");
    }
    match row.keep_kind.as_deref() {
        Some("irreversible") => Some("waits for the user's go (irreversible)"),
        Some("decision") => Some("records a decision already taken: nothing to resolve"),
        None if reads_irreversible(&row.title) => Some("reads as waiting for the user's go"),
        None => Some("has no kind set: the main session must class it first"),
        Some(_) => None,
    }
}

/// Whether a title reads as a kind 3 note: `waiting on you…`, in any case.
pub fn reads_irreversible(title: &str) -> bool {
    js_trim(title).to_lowercase().starts_with("waiting on you")
}

/// Whether the sweeper may check `pin`: an open note of the main session's classed `user-only` ([`Store::resolve`]
/// refuses every other, unclassed ones included).
pub fn sweepable(pin: &PinView) -> bool {
    pin.done.is_none()
        && pin.kind == PinKind::Note
        && pin.source.is_none()
        && pin.keep_kind.as_deref() == Some(KeepKind::UserOnly.name())
}

/// A file's SHA-256; None when it cannot be read (a document pin whose file went ends anyway).
fn content_sha(path: &str) -> Option<[u8; 32]> {
    std::fs::read(path)
        .ok()
        .map(|bytes| Sha256::digest(bytes).into())
}

fn one_line(flag: &str, value: &str) -> Result<String, Error> {
    let v = js_trim(value);
    if v.is_empty() {
        return Err(Error::refused(format!("{flag} is empty")));
    }
    if v.contains(['\r', '\n']) {
        return Err(Error::refused(format!("{flag} is one line: no newline")));
    }
    Ok(v.to_owned())
}

/// `^https?://\S+$`, `\S` being JS's.
fn is_url(link: &str) -> bool {
    link.strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))
        .is_some_and(|rest| !rest.is_empty() && !rest.chars().any(is_js_space))
}

/// A pin's title: one line of plain text, at most [`TITLE_MAX`] units.
fn checked_title(value: &str) -> Result<String, Error> {
    let title = js_trim(value);
    if title.is_empty() {
        return Err(Error::refused(format!(
            "--title is required: one line of plain text, at most {TITLE_MAX} characters"
        )));
    }
    if title.contains(['\r', '\n']) {
        return Err(Error::refused(
            "--title is one line: no newline; put the rest in --text",
        ));
    }
    let length = title.encode_utf16().count();
    if length > TITLE_MAX {
        return Err(Error::refused(format!(
            "--title is {length} characters, {TITLE_MAX} at most; put the rest in --text"
        )));
    }
    Ok(title.to_owned())
}

/// A note's Markdown body, optional: trimmed, `\r\n` and `\r` read as `\n`, at most [`NOTE_MAX`] units. A document has
/// none.
fn checked_body(value: &str, doc: bool) -> Result<String, Error> {
    let text = js_trim(value).replace("\r\n", "\n").replace('\r', "\n");
    if doc && !text.is_empty() {
        return Err(Error::refused("a document has a title only: no --text"));
    }
    let length = text.encode_utf16().count();
    if length > NOTE_MAX {
        return Err(Error::refused(format!(
            "--text is {length} characters, {NOTE_MAX} at most for a note"
        )));
    }
    Ok(text)
}

/// `text` as a pin title for a caller that derives one (an artifact's title, a report's heading): its first line,
/// clipped to [`TITLE_MAX`] units with a closing `…`; `fallback` when nothing is left.
pub fn fit_title(text: &str, fallback: &str) -> String {
    let line = js_trim(text.lines().next().unwrap_or_default());
    if line.is_empty() {
        return fallback.to_owned();
    }
    if line.encode_utf16().count() <= TITLE_MAX {
        return line.to_owned();
    }
    format!("{}…", js_trim(slice_utf16(line, TITLE_MAX - 1)))
}

fn checked(input: &PinInput, doc: bool) -> Result<PinInput, Error> {
    let title = checked_title(&input.title)?;
    let text = checked_body(&input.text, doc)?;
    if let Some(link) = input.links.iter().find(|link| !is_url(link)) {
        return Err(Error::refused(format!(
            "--link {} is not an http(s) URL",
            repr(link)
        )));
    }
    let cmd = match &input.cmd {
        None => None,
        Some(cmd) => Some(one_line("--cmd", cmd)?),
    };
    if input.doc.is_some() && cmd.is_some() {
        return Err(Error::refused("a document pin has no command"));
    }
    Ok(PinInput {
        title,
        text,
        cmd,
        ..input.clone()
    })
}

fn links_json(links: &[String]) -> String {
    stringify(&Value::from(links.to_vec()))
}

fn view(row: PinRow) -> Result<PinView, Error> {
    let links: Vec<String> = serde_json::from_str(&row.links)
        .map_err(|e| Error::internal(format!("pin {}: links: {e}", row.id)))?;
    let until = match (row.until_kind, row.until_ref) {
        (Some(kind), Some(reference)) => Some(UntilView {
            kind: UntilKind::parse(&row.id, &kind)?,
            reference,
        }),
        _ => None,
    };
    let kind = PinKind::parse(&row.id, &row.kind)?;
    Ok(PinView {
        cmd: row.cmd,
        created: iso(Some(row.created_ts)),
        done: iso(row.done_ts),
        evidence: row.evidence,
        expires: iso(row.expires_ts),
        keep_kind: row.keep_kind,
        level: parse_level(&row.level)?,
        id: row.id,
        kind,
        links,
        path: row.path,
        resolved_by: row.resolved_by,
        source: row.source,
        text: row.text,
        title: row.title,
        until,
        updated: iso(Some(row.updated_ts)),
    })
}

/// `seconds` after `now`.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "spans are at most 30 days of seconds: exact in an f64"
)]
fn after(now: f64, seconds: i64) -> f64 {
    now + seconds as f64
}

/// When a pin with no `expires_in` of its own expires, by [`Lifetimes`]: a document after its workspace's document
/// lifetime, a note with no condition after its note lifetime, a pull request's after its pull-request lifetime at
/// most; a note on a ticket or a todo not at all.
fn default_expiry(now: f64, doc: bool, until: Option<&Until>, ttl: Lifetimes) -> Option<f64> {
    match (doc, until) {
        (true, _) => Some(after(now, ttl.doc)),
        (false, None) => Some(after(now, ttl.note)),
        (false, Some(Until::Pr { .. })) => Some(after(now, ttl.pr)),
        (false, Some(_)) => None,
    }
}

/// Whether `repo#number` settled merged or closed by what overlordd already knows: its merge slot, or a ticket's pull
/// request read from GitHub (`task_links`). Then its pin's condition holds without asking GitHub.
fn pr_settled(db: &Db, key: &str, repo: &str, number: i64) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            concat!(
                "SELECT 1 WHERE EXISTS (
               SELECT 1 FROM merge_slot q WHERE q.workspace=?1 AND q.repo=lower(?2) AND q.pr=?3
                 AND ",
                crate::store::task_links::settled_slot_sql!(),
                ")
             OR EXISTS (
               SELECT 1 FROM task_links p WHERE p.workspace=?1 AND p.repo=lower(?2) AND p.pr=?3
                 AND p.state IN ('merged','closed'))"
            ),
            rusqlite::params![key, repo, number],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// The open ticket (of `open`, its slug and worktree) whose worktree holds the document `doc`. The document's path is
/// canonical; a worktree recorded through a link (`/var` on macOS) is read as one.
fn ticket_holding(open: Vec<(String, Option<String>)>, doc: &str) -> Option<String> {
    let holds = |worktree: &str| {
        let canonical = std::fs::canonicalize(worktree).unwrap_or_else(|_| worktree.into());
        Path::new(doc).starts_with(canonical) || Path::new(doc).starts_with(worktree)
    };
    open.into_iter()
        .find(|(_, worktree)| worktree.as_deref().is_some_and(holds))
        .map(|(slug, _)| slug)
}

/// Whether `a` and `b` name the same pull request (the repository in any case).
fn same_pr(a: &Until, b: &Until) -> bool {
    match (a, b) {
        (
            Until::Pr {
                repo: ra,
                number: na,
            },
            Until::Pr {
                repo: rb,
                number: nb,
            },
        ) => ra.eq_ignore_ascii_case(rb) && na == nb,
        _ => false,
    }
}

/// The words of a pin's text a condition may be read from: split on spaces and brackets, outer punctuation trimmed.
fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| is_js_space(c) || "()[]<>\"'`,;".contains(c))
        .map(|w| w.trim_end_matches(['.', ':', '!', '?']))
        .filter(|w| !w.is_empty())
}

/// The pull request a word names: a GitHub link (`https://github.com/<owner>/<repo>/pull/<n>…`) or `<owner>/<repo>#<n>`.
fn pr_of_word(word: &str) -> Option<Until> {
    let reference = match word.strip_prefix("https://github.com/") {
        Some(path) => {
            let mut parts = path.split('/');
            let (owner, repo, pull, tail) =
                (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            let digits = tail.split(|c: char| !c.is_ascii_digit()).next()?;
            (pull == "pull").then(|| format!("{owner}/{repo}#{digits}"))?
        }
        None if word.contains("://") => return None,
        None => word.to_owned(),
    };
    parse_until(&format!("pr:{reference}")).ok()
}

/// The value of query parameter `name` in a link, e.g. `art-1` for `artifact` in `…/sessions/S?artifact=art-1`.
fn query_value<'u>(link: &'u str, name: &str) -> Option<&'u str> {
    let query = link.split_once('?')?.1;
    let query = query.split_once('#').map_or(query, |(q, _)| q);
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        .filter(|v| !v.is_empty())
}

/// Why a pin ended (`pins.end_reason`): `done` marked done, `swept` the sweeper verified it (`evidence` says how),
/// `expired`, `ticket` its ticket closed, `pr` its pull request merged or closed, `todo` its to-do closed, `file` its
/// document went, `artifact` its artifact was answered or ended, `replaced` a newer pin of the same document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PinEnd {
    Done,
    Swept,
    Expired,
    Ticket,
    Pr,
    Todo,
    File,
    Artifact,
    Replaced,
}

impl PinEnd {
    const ALL: [PinEnd; 9] = [
        PinEnd::Done,
        PinEnd::Swept,
        PinEnd::Expired,
        PinEnd::Ticket,
        PinEnd::Pr,
        PinEnd::Todo,
        PinEnd::File,
        PinEnd::Artifact,
        PinEnd::Replaced,
    ];

    /// The word `pins.end_reason` stores and the panel reads.
    pub const fn as_str(self) -> &'static str {
        match self {
            PinEnd::Done => "done",
            PinEnd::Swept => "swept",
            PinEnd::Expired => "expired",
            PinEnd::Ticket => "ticket",
            PinEnd::Pr => "pr",
            PinEnd::Todo => "todo",
            PinEnd::File => "file",
            PinEnd::Artifact => "artifact",
            PinEnd::Replaced => "replaced",
        }
    }

    /// The end a stored `pins.end_reason` names; none for an unknown word.
    fn parse(reason: &str) -> Option<PinEnd> {
        PinEnd::ALL.into_iter().find(|end| end.as_str() == reason)
    }
}

/// The reason [`end_due`]'s `why` records.
fn reason_of_due(why: &str) -> &'static str {
    match why {
        "expired" => "expired",
        "file gone" => "file",
        "ticket closed" => "ticket",
        "todo closed" => "todo",
        _ => "pr",
    }
}

/// Why a pin ended, for the Brief's Done part: the reason recorded as it ended ([`PinEnd`]). A pin that ended before
/// reasons were recorded has its reason read from what its row and its ticket say.
fn ended_why(db: &Db, key: &str, row: &PinRow) -> Result<PinEnd, Error> {
    if let Some(stored) = row.end_reason.as_deref().and_then(PinEnd::parse) {
        return Ok(stored);
    }
    let done = row.done_ts.unwrap_or(f64::INFINITY);
    if row.resolved_by.is_some() {
        return Ok(PinEnd::Swept);
    }
    if row.expires_ts.is_some_and(|ts| ts <= done) {
        return Ok(PinEnd::Expired);
    }
    if row
        .source
        .as_deref()
        .is_some_and(|s| s.starts_with("artifact:"))
    {
        return Ok(PinEnd::Artifact);
    }
    Ok(match row.until()? {
        Some(Until::Ticket(slug)) => match record_of(db, key, &slug) {
            Ok(ticket) if ticket.closed_ts.is_some_and(|ts| ts <= done) => PinEnd::Ticket,
            Ok(_) => PinEnd::Done,
            Err(e) if e.is_refusal() => PinEnd::Ticket,
            Err(e) => return Err(e),
        },
        Some(Until::Pr { repo, number }) if pr_settled(db, key, &repo, number)? => PinEnd::Pr,
        _ if row.kind == "doc" && !row.path.as_deref().is_some_and(|p| Path::new(p).exists()) => {
            PinEnd::File
        }
        _ => PinEnd::Done,
    })
}

/// A pin that ended, and why ([`ended_why`]).
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct EndedPin {
    #[serde(flatten)]
    pub pin: PinView,
    pub ended: PinEnd,
}

/// One workspace's pins.
#[derive(Debug, Clone, Copy)]
pub struct Store<'a> {
    db: &'a Db,
    key: &'a str,
}

impl<'a> Store<'a> {
    pub fn new(db: &'a Db, key: &'a str) -> Store<'a> {
        Store { db, key }
    }

    /// The workspace's three pin lifetimes, read where a pin is added or re-expired.
    fn lifetimes(&self) -> Result<Lifetimes, Error> {
        Lifetimes::read(self.db, self.key)
    }

    fn row_where(&self, filter: &str, param: &str) -> Result<Option<PinRow>, Error> {
        Ok(self
            .db
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM pins WHERE workspace=? AND {filter}"),
                [self.key, param],
                pin_row,
            )
            .optional()?)
    }

    fn row_of(&self, id: &str) -> Result<PinRow, Error> {
        self.row_where("id=?", id)?
            .ok_or_else(|| Error::internal(format!("pin {id} disappeared")))
    }

    /// The condition as stored: a ticket by its slug, refused when unknown; a pull request as given; a todo as given,
    /// since the caller asked Vigie ([`crate::vigie::verbs::todo`]) and holds its canonical id.
    fn canonical(&self, until: &Until) -> Result<Until, Error> {
        Ok(match until {
            Until::Pr { .. } => until.clone(),
            Until::Ticket(slug) => Until::Ticket(record_of(self.db, self.key, slug)?.slug),
            Until::Todo(id) => Until::Todo(id.clone()),
        })
    }

    /// The condition a main pin that names none ends on, read from what it points at; none when it points at nothing
    /// open or at several things of the deciding kind. A document: the open ticket whose worktree holds its file. A
    /// note: the one pull request it links or cites (`owner/repo#n`) that has not settled, else the one open ticket
    /// it links (an artifact's, `?artifact=`; a task's, `?task=`) or cites by its slug (`ticket:<slug>` or the
    /// hyphenated slug alone).
    fn inferred(&self, p: &PinInput) -> Result<Option<Until>, Error> {
        let mut stmt = self.db.conn().prepare(
            "SELECT slug, worktree FROM subjects WHERE workspace=? AND closed_ts IS NULL ORDER BY created_ts, slug",
        )?;
        let open = stmt
            .query_map([self.key], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if let Some(doc) = &p.doc {
            return Ok(ticket_holding(open, doc).map(Until::Ticket));
        }
        let is_open = |slug: &str| open.iter().any(|(s, _)| s == slug);
        let mut prs: Vec<Until> = Vec::new();
        let mut tickets: Vec<String> = Vec::new();
        let words = p
            .links
            .iter()
            .map(String::as_str)
            .chain(words_of(&p.title))
            .chain(words_of(&p.text));
        for word in words {
            if let Some(pr) = pr_of_word(word) {
                if !prs.iter().any(|seen| same_pr(seen, &pr)) {
                    prs.push(pr);
                }
                continue;
            }
            if let Some(slug) = self.slug_of_word(word)?.filter(|s| is_open(s))
                && !tickets.contains(&slug)
            {
                tickets.push(slug);
            }
        }
        let mut unsettled = Vec::new();
        for pr in prs {
            if let Until::Pr { repo, number } = &pr
                && !pr_settled(self.db, self.key, repo, *number)?
            {
                unsettled.push(pr);
            }
        }
        Ok(match (unsettled.as_slice(), tickets.as_slice()) {
            ([pr], _) => Some(pr.clone()),
            ([], [slug]) => Some(Until::Ticket(slug.clone())),
            _ => None,
        })
    }

    /// The ticket slug a word of a note names, open or not: a link's artifact's ticket (`?artifact=`) or task
    /// (`?task=`), else `ticket:<slug>` or a hyphenated word read as a slug.
    fn slug_of_word(&self, word: &str) -> Result<Option<String>, Error> {
        if !word.contains("://") {
            return Ok(
                Some(word.strip_prefix("ticket:").unwrap_or(word).to_owned())
                    .filter(|s| s.contains('-')),
            );
        }
        Ok(
            match (query_value(word, "artifact"), query_value(word, "task")) {
                (Some(id), _) => {
                    crate::lavish::store::get(self.db, self.key, id)?.and_then(|a| a.slug)
                }
                (None, Some(slug)) => Some(slug.to_owned()),
                (None, None) => None,
            },
        )
    }

    /// Insert one pin; the caller holds the transaction `next_id` needs.
    fn insert(
        &self,
        now: f64,
        p: &PinInput,
        source: Option<&str>,
        expires_ts: Option<f64>,
    ) -> Result<String, Error> {
        let id = next_id(self.db, self.key)?;
        self.db.conn().execute(
            "INSERT INTO pins (workspace, id, title, text, links, cmd, level, created_ts, updated_ts, source, kind,
                               until_kind, until_ref, expires_ts, path)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                self.key,
                id,
                p.title,
                p.text,
                links_json(&p.links),
                p.cmd,
                p.level.as_str(),
                now,
                now,
                source,
                if p.doc.is_some() { "doc" } else { "note" },
                p.until.as_ref().map(Until::kind),
                p.until.as_ref().map(Until::reference),
                expires_ts,
                p.doc,
            ],
        )?;
        Ok(id)
    }

    fn rewrite(&self, id: &str, now: f64, p: &PinInput) -> Result<(), Error> {
        self.db.conn().execute(
            "UPDATE pins SET title=?, text=?, links=?, cmd=?, level=?, updated_ts=? WHERE workspace=? AND id=?",
            rusqlite::params![
                p.title,
                p.text,
                links_json(&p.links),
                p.cmd,
                p.level.as_str(),
                now,
                self.key,
                id
            ],
        )?;
        Ok(())
    }

    /// Mark `id` done for `reason` (a [`PinEnd`] word) unless something else already did: false when it was done.
    fn close(&self, id: &str, now: f64, reason: &str) -> Result<bool, Error> {
        let changed = self.db.conn().execute(
            "UPDATE pins SET done_ts=?, updated_ts=?, end_reason=? WHERE workspace=? AND id=? AND done_ts IS NULL",
            rusqlite::params![now, now, reason, self.key, id],
        )?;
        Ok(changed > 0)
    }

    /// Pin one thing (the main session's: no source). A note expires after `expires_in`, else after a day unless it names a
    /// condition, a pull request after 30 days at most; a document after `expires_in` or 7 days, and it replaces the
    /// open document of the same title or the same content.
    pub fn add(&self, now: f64, input: &PinInput) -> Result<PinView, Error> {
        self.add_kept(now, input, None)
    }

    /// [`Store::add`] of a note of `keep_kind` (none for a document).
    pub fn add_kept(
        &self,
        now: f64,
        input: &PinInput,
        keep_kind: Option<KeepKind>,
    ) -> Result<PinView, Error> {
        if keep_kind.is_some() && input.doc.is_some() {
            return Err(Error::refused("a document has no --keep-kind"));
        }
        let mut p = checked(input, input.doc.is_some())?;
        let id = self.db.tx(|_| -> Result<String, Error> {
            p.until = match &p.until {
                Some(u) => Some(self.canonical(u)?),
                None => self.inferred(&p)?,
            };
            let expires_ts = match p.expires_in {
                Some(span) => Some(after(now, span)),
                None => default_expiry(now, p.doc.is_some(), p.until.as_ref(), self.lifetimes()?),
            };
            if let Some(doc) = &p.doc {
                self.db.conn().execute(
                    "UPDATE pins SET done_ts=?1, updated_ts=?1, end_reason='replaced'
                      WHERE workspace=?2 AND kind='doc' AND source IS NULL AND done_ts IS NULL AND title=?3",
                    rusqlite::params![now, self.key, p.title],
                )?;
                for twin in self.same_documents(doc)? {
                    self.close(&twin.id, now, "replaced")?;
                }
            }
            let id = self.insert(now, &p, None, expires_ts)?;
            if let Some(kind) = keep_kind {
                self.db.conn().execute(
                    "UPDATE pins SET keep_kind=? WHERE workspace=? AND id=?",
                    rusqlite::params![kind.name(), self.key, id],
                )?;
            }
            Ok(id)
        })?;
        view(self.row_of(&id)?)
    }

    /// Set an open note's kind (rule `keep-in-mind`). Refused for a done pin, a document and a job's pin.
    pub fn set_keep_kind(&self, id: &str, now: f64, kind: KeepKind) -> Result<PinView, Error> {
        let row = self.row_of(id)?;
        if row.done_ts.is_some() {
            return Err(Error::refused(format!("pin {id} is done")));
        }
        if row.kind == "doc" || row.source.is_some() {
            return Err(Error::refused(format!(
                "pin {id} is a document or a job's pin: it has no --keep-kind"
            )));
        }
        self.db.conn().execute(
            "UPDATE pins SET keep_kind=?, updated_ts=? WHERE workspace=? AND id=?",
            rusqlite::params![kind.name(), now, self.key, id],
        )?;
        view(self.row_of(id)?)
    }

    /// Close an open note whose end condition `by` (the sweeper) verified, recording `evidence` on it. Refused for an
    /// irreversible note (it waits for the user's go, whatever the evidence), for one that reads as one (its title says
    /// `waiting on you`), for an unclassed note, a decision, a document and a job's pin, for empty evidence, and for a pin already done.
    pub fn resolve(&self, id: &str, now: f64, by: &str, evidence: &str) -> Result<PinView, Error> {
        let evidence = js_trim(evidence);
        if evidence.is_empty() {
            return Err(Error::refused(
                "--evidence is required: what you checked and what it showed, e.g. the pull request it waits on reads MERGED",
            ));
        }
        let length = evidence.encode_utf16().count();
        if length > NOTE_MAX {
            return Err(Error::refused(format!(
                "--evidence is {length} characters, {NOTE_MAX} at most"
            )));
        }
        self.db.tx(|_| -> Result<(), Error> {
            let row = self.row_of(id)?;
            if row.done_ts.is_some() {
                return Err(Error::refused(format!("pin {id} is already done")));
            }
            if let Some(why) = unresolvable(&row) {
                return Err(Error::refused(format!(
                    "pin {id} {why}: leave it to the user"
                )));
            }
            self.db.conn().execute(
                "UPDATE pins SET done_ts=?1, updated_ts=?1, resolved_by=?2, evidence=?3, end_reason='swept'
                  WHERE workspace=?4 AND id=?5 AND done_ts IS NULL",
                rusqlite::params![now, by, evidence, self.key, id],
            )?;
            Ok(())
        })?;
        view(self.row_of(id)?)
    }

    /// Hold the one open pin of `source` at `want`: added, rewritten, or marked done when `want` is none. A pin the user
    /// or the main session marked done stays done while `want` says the same thing (its text, which carries the sha and the
    /// count): a dismissed advice comes back only once it changes. A job's pin is a note with no condition and no
    /// expiry.
    pub fn keep_source_pin(
        &self,
        source: &str,
        now: f64,
        want: Option<&PinInput>,
    ) -> Result<KeptPin, Error> {
        let p = want.map(|w| checked(w, false)).transpose()?;
        self.db.tx(|_| -> Result<KeptPin, Error> {
            let kept = |action, id: &str| KeptPin {
                action,
                id: Some(id.to_owned()),
            };
            if let Some(open) = self.row_where("source=? AND done_ts IS NULL", source)? {
                let Some(p) = &p else {
                    let reason = if source.starts_with("artifact:") { "artifact" } else { "done" };
                    self.close(&open.id, now, reason)?;
                    return Ok(kept(KeptAction::Done, &open.id));
                };
                let id = open.id.clone();
                let old = view(open)?;
                if old.title == p.title
                    && old.text == p.text
                    && old.cmd == p.cmd
                    && old.level == p.level
                    && old.links == p.links
                {
                    return Ok(kept(KeptAction::Unchanged, &id));
                }
                self.rewrite(&id, now, p)?;
                return Ok(kept(KeptAction::Edited, &id));
            }
            let Some(p) = &p else {
                return Ok(KeptPin {
                    action: KeptAction::None,
                    id: None,
                });
            };
            let closed = self
                .db
                .conn()
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM pins WHERE workspace=? AND source=? AND done_ts IS NOT NULL
                         ORDER BY done_ts DESC, rowid DESC LIMIT 1"
                    ),
                    [self.key, source],
                    pin_row,
                )
                .optional()?;
            // The text says what it wants, sha and count included; comparing it alone keeps the handoff's own
            // null-command rows (requested, landed) from reading as a dismissal of a later failure pin.
            if let Some(closed) = closed.filter(|c| c.title == p.title && c.text == p.text) {
                return Ok(kept(KeptAction::Dismissed, &closed.id));
            }
            let job_pin = PinInput {
                until: None,
                expires_in: None,
                doc: None,
                ..p.clone()
            };
            let id = self.insert(now, &job_pin, Some(source), None)?;
            Ok(kept(KeptAction::Added, &id))
        })
    }

    /// Rewrite an open pin. Dropping its condition gives a note with no expiry a day to live, naming a pull request
    /// gives it 30 days at most; `expires_in` renews the expiry from now. A document is pinned again rather than
    /// pointed elsewhere: its command and links are refused, its condition may change. The pin is read inside the
    /// write, so one the pins pass ends meanwhile is refused, not rewritten.
    pub fn edit(&self, id: &str, now: f64, change: &PinChange) -> Result<PinView, Error> {
        self.db.tx(|_| -> Result<(), Error> {
            let row = self.row_of(id)?;
            if row.done_ts.is_some() {
                return Err(Error::refused(format!("pin {id} is done")));
            }
            if row.kind == "doc" && (change.cmd.is_some() || change.links.is_some()) {
                return Err(Error::refused(format!(
                    "pin {id} is a document: pin it again instead"
                )));
            }
            let old_until = row.until()?;
            let old_expires = row.expires_ts;
            let doc = row.kind == "doc";
            let old = view(row)?;
            let p = checked(
                &PinInput {
                    cmd: change.cmd.clone().unwrap_or(old.cmd),
                    level: change.level.unwrap_or(old.level),
                    links: change.links.clone().unwrap_or(old.links),
                    title: change.title.clone().unwrap_or(old.title),
                    text: change.text.clone().unwrap_or(old.text),
                    until: None,
                    expires_in: None,
                    doc: None,
                },
                doc,
            )?;
            let until = match &change.until {
                None => old_until,
                Some(None) => None,
                Some(Some(u)) => Some(self.canonical(u)?),
            };
            let expires_ts = match (change.expires_in, &change.until, old_expires) {
                (Some(span), _, _) => Some(after(now, span)),
                (None, Some(set), None) => default_expiry(now, false, set.as_ref(), self.lifetimes()?),
                (None, _, _) => old_expires,
            };
            self.rewrite(id, now, &p)?;
            self.db.conn().execute(
                "UPDATE pins SET until_kind=?, until_ref=?, expires_ts=? WHERE workspace=? AND id=?",
                rusqlite::params![
                    until.as_ref().map(Until::kind),
                    until.as_ref().map(Until::reference),
                    expires_ts,
                    self.key,
                    id
                ],
            )?;
            Ok(())
        })?;
        view(self.row_of(id)?)
    }

    /// Mark an open pin done. One the pins pass ended first keeps its time and is refused here.
    pub fn done(&self, id: &str, now: f64) -> Result<PinView, Error> {
        self.row_of(id)?;
        if !self.close(id, now, "done")? {
            return Err(Error::refused(format!("pin {id} is already done")));
        }
        view(self.row_of(id)?)
    }

    /// Open a done pin again, its condition and expiry as they were. Refused when it is open or expired, when its job
    /// holds another open pin, or when the same document (its title or its content) was pinned since.
    pub fn undone(&self, id: &str, now: f64) -> Result<PinView, Error> {
        self.db.tx(|_| -> Result<(), Error> {
            let row = self.row_of(id)?;
            if row.done_ts.is_none() {
                return Err(Error::refused(format!("pin {id} is not done")));
            }
            if row.expires_ts.is_some_and(|ts| ts <= now) {
                return Err(Error::refused(format!(
                    "pin {id} has expired: pin it again"
                )));
            }
            if let Some(source) = &row.source
                && let Some(open) = self.row_where("source=? AND done_ts IS NULL", source)?
            {
                return Err(Error::refused(format!(
                    "pin {id}: its job holds {} open",
                    open.id
                )));
            }
            if row.kind == "doc" {
                let same_title = open_main_pins(
                    self.db,
                    "AND kind='doc' AND title=?2 ORDER BY rowid",
                    [self.key, row.title.as_str()],
                )?;
                let same = match same_title.into_iter().next() {
                    Some(open) => Some(open),
                    None => match &row.path {
                        Some(path) => self.same_documents(path)?.into_iter().next(),
                        None => None,
                    },
                };
                if let Some(open) = same {
                    return Err(Error::refused(format!(
                        "pin {id}: {} pins the same document",
                        open.id
                    )));
                }
            }
            self.db.conn().execute(
                "UPDATE pins SET done_ts=NULL, updated_ts=?, resolved_by=NULL, evidence=NULL, told_ts=NULL, end_reason=NULL
                  WHERE workspace=? AND id=?",
                rusqlite::params![now, self.key, id],
            )?;
            Ok(())
        })?;
        view(self.row_of(id)?)
    }

    /// The open main document pins whose file holds the same bytes as `path` (their SHA-256), whatever their title
    /// or the copy they point at: the same document pinned twice. None when `path` cannot be read.
    fn same_documents(&self, path: &str) -> Result<Vec<PinRow>, Error> {
        let Some(want) = content_sha(path) else {
            return Ok(Vec::new());
        };
        Ok(
            open_main_pins(self.db, "AND kind='doc' ORDER BY rowid", [self.key])?
                .into_iter()
                .filter(|row| row.path.as_deref().and_then(content_sha) == Some(want))
                .collect(),
        )
    }

    /// The notes the sweeper closed whose resolution nobody was told of yet, oldest first.
    pub fn resolved_untold(&self) -> Result<Vec<PinView>, Error> {
        let mut stmt = self.db.conn().prepare(&format!(
            "SELECT {COLUMNS} FROM pins WHERE workspace=? AND resolved_by IS NOT NULL AND told_ts IS NULL
             ORDER BY done_ts, rowid"
        ))?;
        let rows = stmt
            .query_map([self.key], pin_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(view).collect()
    }

    /// The main session's pins and the artifacts' that ended in the last `within` seconds and nobody reopened, newest
    /// first, at most `limit`, each with why it ended ([`EndedPin`]). A workspace job's pin is left out: its job
    /// holds it, and it comes and goes with its job's state.
    pub fn ended_since(&self, now: f64, within: f64, limit: usize) -> Result<Vec<EndedPin>, Error> {
        let mut stmt = self.db.conn().prepare(&format!(
            "SELECT {COLUMNS} FROM pins
              WHERE workspace=? AND done_ts IS NOT NULL AND done_ts>=?
                AND (source IS NULL OR source LIKE 'artifact:%')
              ORDER BY done_ts DESC, rowid DESC LIMIT ?"
        ))?;
        let rows = stmt
            .query_map(
                rusqlite::params![
                    self.key,
                    now - within,
                    i64::try_from(limit).unwrap_or(i64::MAX)
                ],
                pin_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|row| {
                let ended = ended_why(self.db, self.key, &row)?;
                Ok(EndedPin {
                    pin: view(row)?,
                    ended,
                })
            })
            .collect()
    }

    /// Record that the resolutions of `ids` were told: each is told once.
    pub fn mark_told(&self, ids: &[String], now: f64) -> Result<(), Error> {
        for id in ids {
            self.db.conn().execute(
                "UPDATE pins SET told_ts=? WHERE workspace=? AND id=? AND told_ts IS NULL",
                rusqlite::params![now, self.key, id],
            )?;
        }
        Ok(())
    }

    /// The open document pin already showing `path`'s content, if any.
    pub fn same_document(&self, path: &str) -> Result<Option<PinView>, Error> {
        self.same_documents(path)?
            .into_iter()
            .next()
            .map(view)
            .transpose()
    }

    fn rows(&self, all: bool) -> Result<Vec<PinRow>, Error> {
        let mut stmt = self.db.conn().prepare(&format!(
            "SELECT {COLUMNS} FROM pins WHERE workspace=? {}
             ORDER BY {}, created_ts DESC, rowid DESC",
            if all { "" } else { "AND done_ts IS NULL" },
            level_rank_sql("level")
        ))?;
        let rows = stmt
            .query_map([self.key], pin_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The workspace's pins, most urgent first, then newest; done ones too with `all`.
    pub fn list(&self, all: bool) -> Result<Vec<PinView>, Error> {
        self.rows(all)?.into_iter().map(view).collect()
    }

    /// What is still to do at `now`: [`Store::list`]'s open pins but the main session's whose end already holds by
    /// what overlordd knows (expired, document gone, ticket closed, pull request settled), which the pins pass marks
    /// done on its next round. A pin waiting on GitHub's word or Vigie's stays until that pass reads it.
    pub fn open_now(&self, now: f64) -> Result<Vec<PinView>, Error> {
        let unread = HashMap::<String, Option<bool>>::new();
        let todos = TodoReads::new();
        let mut open = Vec::new();
        for row in self.rows(false)? {
            if row.source.is_none()
                && why_due(self.db, self.key, now, &row, &unread, &todos)?.is_some()
            {
                continue;
            }
            open.push(view(row)?);
        }
        Ok(open)
    }
}

/// The open main pins of the workspace bound to `?1`, `extra` filtering and ordering them.
fn open_main_pins(
    db: &Db,
    extra: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<PinRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM pins WHERE workspace=?1 AND source IS NULL AND done_ts IS NULL {extra}"
    ))?;
    let rows = stmt
        .query_map(params, pin_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The pull requests GitHub is due to be asked about: open, unexpired main pins ending on one whose merge slot has
/// not settled, not read in the last [`PR_RECHECK_SECONDS`]; the longest unread first, at most [`PR_BATCH`].
pub fn pr_reads_due(db: &Db, key: &str, now: f64) -> Result<Vec<PrRead>, Error> {
    let rows = open_main_pins(
        db,
        &format!(
            "AND until_kind='pr' AND (expires_ts IS NULL OR expires_ts > ?2)
               AND (checked_ts IS NULL OR ?2 - checked_ts >= {PR_RECHECK_SECONDS:?})
             ORDER BY checked_ts IS NOT NULL, checked_ts, rowid"
        ),
        rusqlite::params![key, now],
    )?;
    let mut due = Vec::new();
    for row in rows {
        let Some(Until::Pr { repo, number }) = row.until()? else {
            continue;
        };
        if pr_settled(db, key, &repo, number)? {
            continue;
        }
        due.push(PrRead {
            id: row.id,
            repo,
            number,
        });
        if due.len() == PR_BATCH {
            break;
        }
    }
    Ok(due)
}

/// The to-dos Vigie is due to be asked about: each distinct one an open, unexpired main pin of workspace `key` waits
/// on, in id order.
pub fn todo_reads_due(db: &Db, key: &str, now: f64) -> Result<Vec<String>, Error> {
    let rows = open_main_pins(
        db,
        "AND until_kind='todo' AND (expires_ts IS NULL OR expires_ts > ?2) ORDER BY id",
        rusqlite::params![key, now],
    )?;
    let mut due: Vec<String> = Vec::new();
    for row in rows {
        if let Some(Until::Todo(id)) = row.until()?
            && !due.contains(&id)
        {
            due.push(id);
        }
    }
    Ok(due)
}

/// What Vigie said of the to-dos [`todo_reads_due`] named, by id: `true` closed or unknown to Vigie, `false` still
/// open. A to-do it could not say anything of is absent, and its pin is left for the next pass.
pub type TodoReads = std::collections::BTreeMap<String, bool>;

/// Why an open main pin ends now, if it does. `todos` is what Vigie said of its to-dos.
fn why_due<S: BuildHasher>(
    db: &Db,
    key: &str,
    now: f64,
    row: &PinRow,
    reads: &HashMap<String, Option<bool>, S>,
    todos: &TodoReads,
) -> Result<Option<&'static str>, Error> {
    if row.expires_ts.is_some_and(|ts| ts <= now) {
        return Ok(Some("expired"));
    }
    if row.kind == "doc" && !row.path.as_deref().is_some_and(|p| Path::new(p).exists()) {
        return Ok(Some("file gone"));
    }
    Ok(match row.until()? {
        None => None,
        Some(Until::Ticket(slug)) => match record_of(db, key, &slug) {
            Ok(ticket) => ticket.closed_ts.is_some().then_some("ticket closed"),
            Err(e) if e.is_refusal() => Some("ticket closed"),
            Err(e) => return Err(e),
        },
        Some(Until::Todo(id)) => (todos.get(&id) == Some(&true)).then_some("todo closed"),
        Some(Until::Pr { repo, number }) => (pr_settled(db, key, &repo, number)?
            || reads.get(&row.id) == Some(&Some(true)))
        .then_some("pull request done"),
    })
}

/// End every open main pin whose condition holds, whose expiry passed or whose document is gone, as `pin done`
/// would: `done_ts` set, the row kept. `reads` holds the GitHub reads [`pr_reads_due`] asked for, by pin: `Some(true)`
/// merged or closed, `Some(false)` open, None unread; a pin read and kept is not read again for
/// [`PR_RECHECK_SECONDS`]. A pin marked done meanwhile keeps its time. Returns the pins ended, in id order.
pub fn end_due<S: BuildHasher>(
    db: &Db,
    key: &str,
    now: f64,
    reads: &HashMap<String, Option<bool>, S>,
) -> Result<Vec<Due>, Error> {
    end_due_with(db, key, now, reads, &TodoReads::new())
}

/// [`end_due`] with what Vigie said of the to-dos ([`TodoReads`]).
pub fn end_due_with<S: BuildHasher>(
    db: &Db,
    key: &str,
    now: f64,
    reads: &HashMap<String, Option<bool>, S>,
    todos: &TodoReads,
) -> Result<Vec<Due>, Error> {
    let mut ended = Vec::new();
    for row in open_main_pins(db, "ORDER BY id", [key])? {
        let Some(why) = why_due(db, key, now, &row, reads, todos)? else {
            if reads.contains_key(&row.id) {
                db.conn().execute(
                    "UPDATE pins SET checked_ts=? WHERE workspace=? AND id=?",
                    rusqlite::params![now, key, row.id],
                )?;
            }
            continue;
        };
        let changed = db.conn().execute(
            "UPDATE pins SET done_ts=?1, updated_ts=?1, end_reason=?4 WHERE workspace=?2 AND id=?3 AND done_ts IS NULL",
            rusqlite::params![now, key, row.id, reason_of_due(why)],
        )?;
        if changed == 1 {
            ended.push(Due {
                id: row.id,
                why: why.to_owned(),
            });
        }
    }
    Ok(ended)
}

/// End every open main pin `until todo:<todo_id>`, in every workspace, as [`end_due`] ends one whose to-do closed
/// (`todo.closed`, §3.3). Returns `(workspace, pin id)` of each, in order.
pub fn end_todo(
    conn: &rusqlite::Connection,
    todo_id: &str,
    now: f64,
) -> Result<Vec<(String, String)>, Error> {
    let waiting: Vec<(String, String)> = conn
        .prepare(
            "SELECT workspace, id FROM pins
              WHERE until_kind='todo' AND until_ref=? AND source IS NULL AND done_ts IS NULL
              ORDER BY workspace, id",
        )?
        .query_map([todo_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut ended = Vec::new();
    for (workspace, id) in waiting {
        let changed = conn.execute(
            "UPDATE pins SET done_ts=?1, updated_ts=?1, end_reason='todo' WHERE workspace=?2 AND id=?3 AND done_ts IS NULL",
            rusqlite::params![now, workspace, id],
        )?;
        if changed == 1 {
            ended.push((workspace, id));
        }
    }
    Ok(ended)
}
