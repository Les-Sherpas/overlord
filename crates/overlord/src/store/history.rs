//! A ticket's history (`ticket_history`): the append-only story the Tasks panel shows newest first. Every writer
//! appends through [`append`]; nothing updates or deletes an entry (a trigger refuses the update). What an entry is,
//! and how a note, a summary revision or a merge event becomes one, is `overlord_core::ticket_history`.

use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_core::ticket_history::NewEntry;
use overlord_db::Db;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

/// The most entries a page holds.
pub const PAGE_MAX: i64 = 200;
/// Entries in a page when the reader names no limit.
pub const PAGE_DEFAULT: i64 = 50;

/// Append one entry to `slug`'s history. An entry whose `source` is already there (the same fact replayed) is skipped.
pub fn append(conn: &Connection, key: &str, slug: &str, entry: &NewEntry) -> Result<(), Error> {
    overlord_db::history::insert(conn, key, slug, entry)?;
    Ok(())
}

/// One entry as the API serves it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct HistoryEntry {
    pub id: i64,
    /// ISO 8601, UTC.
    pub at: String,
    /// `created`, `dispatched`, `note`, `blocked`, `unblocked`, `pr_opened`, `pr_merged`, `review`, `merge_ticket` (a merge slot's events),
    /// `reassigned`, `closed`, `summary`.
    pub kind: String,
    /// `milestone` or `routine`.
    pub tier: String,
    /// One or two lines.
    pub text: String,
    pub detail: Option<String>,
    /// A session's name, or `watcher`; none for overlordd's own events.
    pub by: Option<String>,
    /// Kind-specific facts: a summary's `{patch: {add, del}, progress: [before, after]}`, a block's `{on}`, a pull
    /// request's `{repo, pr}`.
    pub data: Option<Value>,
}

/// A page of a ticket's history, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    /// The `before` that reads the next, older page; none at the very first entry.
    pub next_before: Option<String>,
    /// The newest entry's id, none for an empty history: it changes when something was appended.
    pub head: Option<i64>,
}

/// Drop every **routine** entry past the newest `per_ticket` of its ticket, returning how many went. Milestone entries
/// are never touched, so a ticket's story keeps its start, its notes, its merges and its close; a routine run (a
/// watcher summary revision, a merge-queue event, a wait released) is the churn a long ticket accumulates. The
/// append-only trigger refuses `UPDATE`, so this deletes and nothing else.
pub fn prune_routine(db: &Db, per_ticket: i64) -> Result<usize, Error> {
    Ok(db.conn().execute(
        "DELETE FROM ticket_history WHERE tier='routine' AND id IN (
            SELECT id FROM (
                SELECT id, ROW_NUMBER() OVER (PARTITION BY workspace, slug ORDER BY ts DESC, id DESC) AS rank
                  FROM ticket_history WHERE tier='routine')
             WHERE rank > ?)",
        [per_ticket],
    )?)
}

fn cursor(ts: f64, id: i64) -> String {
    format!("{ts}:{id}")
}

fn parse_cursor(before: &str) -> Result<(f64, i64), Error> {
    let bad = || Error::refused(format!("`before` is not a history cursor: {before:?}"));
    let (ts, id) = before.split_once(':').ok_or_else(bad)?;
    Ok((
        ts.parse::<f64>().map_err(|_| bad())?,
        id.parse::<i64>().map_err(|_| bad())?,
    ))
}

/// `limit` entries of `slug`'s history, newest first, starting after the cursor `before` (the newest entries without
/// one).
pub fn page(
    db: &Db,
    key: &str,
    slug: &str,
    before: Option<&str>,
    limit: i64,
) -> Result<HistoryPage, Error> {
    let limit = limit.clamp(1, PAGE_MAX);
    let take = usize::try_from(limit).unwrap_or(1);
    let (ts, id) = match before {
        Some(b) => parse_cursor(b)?,
        None => (f64::INFINITY, i64::MAX),
    };
    let mut stmt = db.conn().prepare(
        "SELECT id, ts, kind, tier, text, detail, author, data FROM ticket_history
          WHERE workspace=?1 AND slug=?2 AND (ts < ?3 OR (ts = ?3 AND id < ?4))
          ORDER BY ts DESC, id DESC LIMIT ?5",
    )?;
    let mut rows: Vec<(i64, f64, HistoryEntry)> = stmt
        .query_map(rusqlite::params![key, slug, ts, id, limit + 1], |r| {
            let ts: f64 = r.get(1)?;
            let data: Option<String> = r.get(7)?;
            Ok((
                r.get(0)?,
                ts,
                HistoryEntry {
                    id: r.get(0)?,
                    at: iso(Some(ts)).unwrap_or_default(),
                    kind: r.get(2)?,
                    tier: r.get(3)?,
                    text: r.get(4)?,
                    detail: r.get(5)?,
                    by: r.get(6)?,
                    data: data.and_then(|d| serde_json::from_str(&d).ok()),
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > take;
    rows.truncate(take);
    let next_before = rows
        .last()
        .filter(|_| more)
        .map(|(id, ts, _)| cursor(*ts, *id));
    let head = head_of(db, key, slug)?;
    Ok(HistoryPage {
        entries: rows.into_iter().map(|(_, _, e)| e).collect(),
        next_before,
        head,
    })
}

fn head_of(db: &Db, key: &str, slug: &str) -> Result<Option<i64>, Error> {
    Ok(db.conn().query_row(
        "SELECT MAX(id) FROM ticket_history WHERE workspace=?1 AND slug=?2",
        [key, slug],
        |r| r.get(0),
    )?)
}

/// Each ticket's newest entry id, by slug: what the snapshot carries so a panel knows its history moved.
pub fn heads(db: &Db, key: &str) -> Result<HashMap<String, i64>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT slug, MAX(id) FROM ticket_history WHERE workspace=?1 GROUP BY slug")?;
    let rows = stmt
        .query_map([key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(rows)
}

/// The ticket that owns pull request `repo#pr`: the one holding its newest merge slot, else the one that claimed it.
pub fn slug_of_pr(
    conn: &Connection,
    key: &str,
    repo: &str,
    pr: i64,
) -> Result<Option<String>, Error> {
    use rusqlite::OptionalExtension as _;
    Ok(conn
        .query_row(
            "SELECT COALESCE(
                (SELECT q.slug FROM merge_slot q WHERE q.workspace=?1 AND q.repo=lower(?2) AND q.pr=?3
                  ORDER BY q.slot_no DESC LIMIT 1),
                (SELECT p.slug FROM task_links p WHERE p.workspace=?1 AND p.repo=lower(?2) AND p.pr=?3))",
            rusqlite::params![key, repo, pr],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}
