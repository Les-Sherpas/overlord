//! The `ticket_history` table (step 54): a ticket's append-only story. A row is never updated (a trigger refuses it)
//! and is stored once per `(workspace, slug, source)`, so a replay of the same fact is a no-op. Step 54 also fills it
//! from what the db held before: notes, watcher history, waits, merge events, reviews, creation, start and close.

use overlord_core::ticket_history::{
    Kind, NewEntry, SummaryState, Tier, merge_event_entry, note_entry, review_entry, summary_entry,
    wait_declared_entry, wait_released_entry,
};
use rusqlite::{Connection, params};
use serde_json::Value;

pub const TABLE: &str = "CREATE TABLE ticket_history (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        slug TEXT NOT NULL,
        ts REAL NOT NULL,
        kind TEXT NOT NULL,
        tier TEXT NOT NULL CHECK (tier IN ('milestone','routine')),
        text TEXT NOT NULL,
        detail TEXT,
        author TEXT,
        data TEXT,
        source TEXT NOT NULL,
        UNIQUE (workspace, slug, source)
    );
    CREATE INDEX ticket_history_by_ticket ON ticket_history (workspace, slug, ts DESC, id DESC);
    CREATE TRIGGER ticket_history_is_append_only BEFORE UPDATE ON ticket_history
    BEGIN SELECT RAISE(ABORT, 'ticket_history is append-only: an entry is never updated'); END;";

/// Append `entry` to the ticket's history; false when its `source` is already there.
pub fn insert(
    conn: &Connection,
    workspace: &str,
    slug: &str,
    entry: &NewEntry,
) -> rusqlite::Result<bool> {
    let data = entry.data.as_ref().map(Value::to_string);
    let rows = conn.execute(
        "INSERT OR IGNORE INTO ticket_history (workspace, slug, ts, kind, tier, text, detail, author, data, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            workspace,
            slug,
            entry.ts,
            entry.kind.as_str(),
            entry.tier.as_str(),
            entry.text,
            entry.detail,
            entry.author,
            data,
            entry.source
        ],
    )?;
    Ok(rows == 1)
}

fn state_of(text: &str) -> Option<(String, String, f64)> {
    let v: Value = serde_json::from_str(text).ok()?;
    Some((
        v.get("current_status")?.as_str()?.to_owned(),
        v.get("summary")?.as_str()?.to_owned(),
        v.get("progress").and_then(Value::as_f64).unwrap_or(0.0),
    ))
}

/// An entry with the ticket it belongs to: `(workspace, slug, entry)`.
type Placed = (String, String, NewEntry);

/// Every row of `sql` mapped to the entries it makes, a row of no entry included.
fn placed(
    c: &Connection,
    sql: &str,
    each: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<Vec<Placed>>,
) -> rusqlite::Result<Vec<Placed>> {
    let rows = c
        .prepare(sql)?
        .query_map([], each)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

/// Step 54: create the table and fill it from the older tables.
pub fn create_and_backfill(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(TABLE)?;
    let mut entries = Vec::new();

    entries.extend(placed(
        c,
        "SELECT workspace, slug, created_ts, started_ts, closed_ts, opened_by FROM subjects",
        |r| {
            let (workspace, slug): (String, String) = (r.get(0)?, r.get(1)?);
            let created: f64 = r.get(2)?;
            let started: Option<f64> = r.get(3)?;
            let closed: Option<f64> = r.get(4)?;
            let opened_by: Option<String> = r.get(5)?;
            let mut made = NewEntry::new(
                created,
                Kind::Created,
                Tier::Milestone,
                "Task created.",
                "created",
            );
            if let Some(by) = opened_by.as_deref().filter(|b| !b.is_empty()) {
                made = made.by(by);
            }
            let mut out = vec![made];
            if let Some(ts) = started.filter(|ts| *ts > created) {
                out.push(NewEntry::new(
                    ts,
                    Kind::Dispatched,
                    Tier::Routine,
                    "Started by its session.",
                    "started",
                ));
            }
            if let Some(ts) = closed {
                out.push(NewEntry::new(
                    ts,
                    Kind::Closed,
                    Tier::Milestone,
                    "Task closed.",
                    "closed",
                ));
            }
            Ok(out
                .into_iter()
                .map(|e| (workspace.clone(), slug.clone(), e))
                .collect())
        },
    )?);

    entries.extend(placed(
        c,
        "SELECT id, workspace, slug, session, text, ts FROM subject_notes",
        |r| {
            let id: i64 = r.get(0)?;
            let session: String = r.get(3)?;
            let text: String = r.get(4)?;
            let entry = note_entry(r.get(5)?, &session, &text, format!("note:{id}"));
            Ok(vec![(r.get(1)?, r.get(2)?, entry)])
        },
    )?);

    // Each revision is a patch against the state before it on the same ticket, so the rows read in ticket order.
    let mut last: Option<(String, String, String, String, f64)> = None;
    entries.extend(placed(
        c,
        "SELECT workspace, slug, ts, state FROM watcher_history ORDER BY workspace, slug, ts",
        |r| {
            let (workspace, slug): (String, String) = (r.get(0)?, r.get(1)?);
            let ts: f64 = r.get(2)?;
            let state: String = r.get(3)?;
            let Some((status, summary, progress)) = state_of(&state) else {
                return Ok(vec![]);
            };
            let prev = last
                .as_ref()
                .filter(|(w, s, ..)| *w == workspace && *s == slug)
                .map(|(_, _, status, summary, progress)| SummaryState {
                    status,
                    summary,
                    progress: *progress,
                });
            let next = SummaryState {
                status: &status,
                summary: &summary,
                progress,
            };
            let entry = summary_entry(ts, prev.as_ref(), &next, format!("watcher:{ts}"));
            last = Some((workspace.clone(), slug.clone(), status, summary, progress));
            Ok(entry
                .into_iter()
                .map(|e| (workspace.clone(), slug.clone(), e))
                .collect())
        },
    )?);

    entries.extend(placed(
        c,
        "SELECT workspace, slug, session, kind, target, declared_ts, released_ts, evidence FROM waits",
        |r| {
            let (workspace, slug): (String, String) = (r.get(0)?, r.get(1)?);
            let session: String = r.get(2)?;
            let kind: String = r.get(3)?;
            let target: String = r.get(4)?;
            let declared: f64 = r.get(5)?;
            let released: Option<f64> = r.get(6)?;
            let evidence: Option<String> = r.get(7)?;
            let source = format!("wait:{kind}:{target}:{declared}");
            let mut out = vec![wait_declared_entry(declared, &kind, &target, &session, source.clone())];
            if let Some(ts) = released {
                let why = evidence.as_deref().unwrap_or("");
                out.push(wait_released_entry(ts, &kind, &target, why, format!("{source}:released")));
            }
            Ok(out.into_iter().map(|e| (workspace.clone(), slug.clone(), e)).collect())
        },
    )?);

    entries.extend(placed(
        c,
        "SELECT e.id, e.workspace, e.repo, e.pr, e.ts, e.kind, e.detail,
                COALESCE((SELECT q.slug FROM merge_ticket q WHERE q.workspace=e.workspace AND q.repo=e.repo AND q.pr=e.pr),
                         (SELECT p.slug FROM ticket_prs p WHERE p.workspace=e.workspace AND p.repo=e.repo AND p.pr=e.pr), '')
           FROM merge_event e ORDER BY e.id",
        |r| {
            let id: i64 = r.get(0)?;
            let repo: String = r.get(2)?;
            let kind: String = r.get(5)?;
            let detail: String = r.get(6)?;
            let slug: String = r.get(7)?;
            if slug.is_empty() {
                return Ok(vec![]);
            }
            let entry = merge_event_entry(r.get(4)?, &kind, &detail, &repo, r.get(3)?, format!("merge_event:{id}"));
            let workspace: String = r.get(1)?;
            Ok(entry.into_iter().map(|e| (workspace.clone(), slug.clone(), e)).collect())
        },
    )?);

    entries.extend(placed(
        c,
        "SELECT r.id, r.workspace, r.repo, r.pr, r.verdict, r.note, r.ts,
                COALESCE((SELECT q.slug FROM merge_ticket q WHERE q.workspace=r.workspace AND q.repo=r.repo AND q.pr=r.pr),
                         (SELECT p.slug FROM ticket_prs p WHERE p.workspace=r.workspace AND p.repo=r.repo AND p.pr=r.pr), '')
           FROM merge_reviews r ORDER BY r.id",
        |r| {
            let id: i64 = r.get(0)?;
            let repo: String = r.get(2)?;
            let verdict: String = r.get(4)?;
            let note: String = r.get(5)?;
            let slug: String = r.get(7)?;
            if slug.is_empty() {
                return Ok(vec![]);
            }
            let entry = review_entry(r.get(6)?, &repo, r.get(3)?, &verdict, &note, format!("review:{id}"));
            Ok(vec![(r.get(1)?, slug, entry)])
        },
    )?);

    for (workspace, slug, entry) in &entries {
        insert(c, workspace, slug, entry)?;
    }
    Ok(())
}
