//! The watchers' table (`watchers`, one row per ticket) and their history (`watcher_history`, one point per meaningful
//! change): the JSON state, the session cursor, the model, the last error and the schedule. A row's `next_run_ts` is
//! the whole schedule — NULL means paused — so a restart resumes every row and no orphan exists. Only the ticket its
//! session is on (`ON_SQL`) is scheduled: a session's file is one conversation, the ticket's it runs, so a run for any
//! other ticket it holds would sum up that one's turns. A Blockers card or a task link does not pause it: a card is
//! what the session declared it waits for, not what it does, and it keeps working under one (rebasing, pushing while
//! CI runs); a run with no new turns is a skip, so an idle session costs no model call. A ticket no session is on
//! (queued, handed back) keeps its last state and reads it flagged `held` until one is on it again, and so does one
//! waiting on a card or link whose session wrote nothing new for [`STALE_INTERVALS`]; a closed ticket reads the final
//! state its close stamped ([`finalize`]), which no run overwrites; a removed ticket takes its row and history.

use std::collections::{HashMap, HashSet};

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::state::{Confidence, TicketState};
use crate::config::stored::stored_value;
use crate::config::stored::{
    WATCHER_HISTORY_DAYS, WATCHER_HISTORY_SETTING, WATCHERS_ENABLED, WATCHERS_INTERVAL,
    WATCHERS_INTERVAL_DEFAULT, WATCHERS_INTERVAL_MIN, WATCHERS_MODEL, WATCHERS_MODEL_DEFAULT,
};
use crate::merge::train::merged_in_train_number;
use crate::store::stored::{ModelValue, model_value_of, stored_int, stored_text};
use crate::store::tickets::{OPEN_TICKET_SQL, head_ticket_sql, held_open_ticket_sql};
use crate::store::workspaces::list_workspaces;

/// How far ahead a claimed row is pushed while its run is in flight: a daemon that dies mid-run resumes it after
/// this, instead of spinning on it.
pub const CLAIM_SECONDS: f64 = 120.0;
/// The pause after a failure grows as `interval * 2^failures`, never past this.
pub const MAX_BACKOFF: f64 = 300.0;
/// The delay a row gets before its first run, so a backfill does not fire every ticket at once.
pub const FIRST_DELAY: f64 = 5.0;
/// The smallest progress change worth a history point.
pub const HISTORY_STEP: f64 = 0.02;
/// A state whose last successful run is older than this many intervals reads stale.
pub const STALE_INTERVALS: f64 = 3.0;

/// A ticket's watcher row, as the store reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct WatcherRow {
    pub slug: String,
    /// The last validated `TicketState` JSON; None until the first successful run.
    pub state: Option<String>,
    /// The session **file** the last run read, not a session's name (F13).
    pub session_file: Option<String>,
    /// The agent cursor, as JSON (`session_files::cursor::Cursor`).
    pub cursor: Option<String>,
    pub model: Option<String>,
    pub error: Option<String>,
    pub failures: i64,
    pub last_run_ts: Option<f64>,
    pub last_ok_ts: Option<f64>,
    pub next_run_ts: Option<f64>,
    pub updated_ts: Option<f64>,
}

/// What the panel and `subject show` read from a row: the last state, whether it is held (the ticket open and either no
/// session on it, or a card or task link it waits on and nothing new from its session for [`STALE_INTERVALS`], so the
/// state is from before and nothing updates it until the session works again), when it last succeeded,
/// the last failure, and whether it reads stale (a session on the ticket, watchers on, a state, and either a failure or
/// no success in three intervals).
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct WatcherOut {
    /// The watcher's own state document, as it wrote it.
    #[schema(required = true)]
    pub state: Option<TicketState>,
    pub held: bool,
    #[schema(required = true)]
    pub last_ok: Option<String>,
    #[schema(required = true)]
    pub error: Option<String>,
    pub stale: bool,
}

impl WatcherRow {
    fn of(r: &rusqlite::Row<'_>) -> rusqlite::Result<WatcherRow> {
        Ok(WatcherRow {
            slug: r.get(0)?,
            state: r.get(1)?,
            session_file: r.get(2)?,
            cursor: r.get(3)?,
            model: r.get(4)?,
            error: r.get(5)?,
            failures: r.get(6)?,
            last_run_ts: r.get(7)?,
            last_ok_ts: r.get(8)?,
            next_run_ts: r.get(9)?,
            updated_ts: r.get(10)?,
        })
    }
}

const COLUMNS: &str = "slug, state, session_file, cursor, model, error, failures, last_run_ts, last_ok_ts, \
     next_run_ts, updated_ts";
/// [`COLUMNS`] qualified for the reads joined with `subjects` (both have a `slug`).
const COLUMNS_W: &str = "w.slug, w.state, w.session_file, w.cursor, w.model, w.error, w.failures, w.last_run_ts, \
     w.last_ok_ts, w.next_run_ts, w.updated_ts";

/// Whether a session is on the ticket `s` (a `subjects` row under that alias), as 0 or 1: open, held, started (no
/// start prompt still waiting in `pending_brief`) and the oldest open ticket of its session (the one it runs, the rest
/// wait behind it: `store::capacity`). An open card or task link leaves it on: its session's turns are still this
/// ticket's, and [`WAITING_SQL`] with the row's last read decides whether it reads held.
const ON_SQL: &str = concat!(
    "CASE WHEN ",
    held_open_ticket_sql!(),
    " AND s.pending_brief IS NULL THEN
       ",
    head_ticket_sql!(),
    "
     ELSE 0 END"
);

/// Whether the ticket `s` waits on an open `wait`/`parked` Blockers card or an unresolved task link, as 0 or 1.
const WAITING_SQL: &str = "(EXISTS (SELECT 1 FROM blockers p
                    WHERE p.workspace = s.workspace AND p.slug = s.slug AND p.kind IN ('wait', 'parked')
                      AND p.cleared_ts IS NULL)
     OR EXISTS (SELECT 1 FROM task_deps d
                 WHERE d.workspace = s.workspace AND d.slug = s.slug AND d.resolved_ts IS NULL))";

/// One ticket's row, or none.
pub fn row(db: &Db, key: &str, slug: &str) -> Result<Option<WatcherRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM watchers WHERE workspace=? AND slug=?"),
            [key, slug],
            WatcherRow::of,
        )
        .optional()?)
}

/// The workspace's watcher settings, as a run reads them: on/off and the interval in seconds (never below the
/// minimum, whatever a hand-written row says).
pub fn settings(db: &Db, key: &str) -> Result<(bool, i64), Error> {
    let enabled = stored_value(db, key, WATCHERS_ENABLED)? == "on";
    let interval = stored_int(db, key, WATCHERS_INTERVAL, WATCHERS_INTERVAL_DEFAULT)?
        .max(WATCHERS_INTERVAL_MIN);
    Ok((enabled, interval))
}

/// The model the watchers call (`watchers.model`), else the built-in default; an empty row is the default too.
pub fn model(db: &Db, key: &str) -> Result<String, Error> {
    let stored = stored_text(db, key, WATCHERS_MODEL, WATCHERS_MODEL_DEFAULT)?;
    Ok(if stored.is_empty() {
        WATCHERS_MODEL_DEFAULT.to_owned()
    } else {
        stored
    })
}

/// Read the selector and its optional picker witness from the same row snapshot.
pub(super) fn model_for_run(db: &Db, key: &str) -> Result<ModelValue, Error> {
    Ok(match model_value_of(db, key, WATCHERS_MODEL)? {
        Some(row) if row.choice.is_some() || !row.value.is_empty() => row,
        _ => ModelValue {
            value: WATCHERS_MODEL_DEFAULT.to_owned(),
            choice: None,
        },
    })
}

/// The workspace's watchers as Roles & jobs reads them, beside each ticket's own [`WatcherOut`]: the model they call,
/// whether they run, and how often.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct WatchersView {
    /// `watchers.model`, else the built-in default.
    pub model: String,
    /// `watchers.enabled`: off, no watcher runs and each ticket keeps its last state.
    pub enabled: bool,
    /// `watchers.interval` in seconds, never below the minimum.
    pub interval: i64,
}

/// [`WatchersView`] for the workspace `key`.
pub fn watchers_view(db: &Db, key: &str) -> Result<WatchersView, Error> {
    let (enabled, interval) = settings(db, key)?;
    Ok(WatchersView {
        model: model(db, key)?,
        enabled,
        interval,
    })
}

/// Give every open ticket in an enabled workspace a row, and keep each row's schedule to whether a session is on its
/// ticket (`ON_SQL`): a paused row is re-armed once one is (a dispatch's start, a re-assign, the ticket before it
/// closed, the daemon's start), an armed one is paused once none is (queued behind another, unassigned). Idempotent.
pub fn ensure_open(db: &Db, now: f64) -> Result<usize, Error> {
    let mut changed = 0;
    for listing in list_workspaces(db)? {
        let key = listing.key.as_str();
        let (enabled, _) = settings(db, key)?;
        if !enabled {
            continue;
        }
        changed += db.conn().execute(
            &format!(
                "INSERT INTO watchers (workspace, slug, next_run_ts)
                 SELECT s.workspace, s.slug, CASE WHEN {ON_SQL} THEN ?1 END
                   FROM subjects s
                   LEFT JOIN watchers w ON w.workspace = s.workspace AND w.slug = s.slug
                  WHERE s.workspace = ?2 AND {OPEN_TICKET_SQL} AND w.slug IS NULL"
            ),
            rusqlite::params![now + FIRST_DELAY, key],
        )?;
        changed += db.conn().execute(
            &format!(
                "UPDATE watchers SET next_run_ts = ?1
                  WHERE workspace = ?2 AND next_run_ts IS NULL
                    AND EXISTS (SELECT 1 FROM subjects s
                                 WHERE s.workspace = watchers.workspace AND s.slug = watchers.slug AND {ON_SQL})"
            ),
            rusqlite::params![now + FIRST_DELAY, key],
        )?;
        changed += db.conn().execute(
            &format!(
                "UPDATE watchers SET next_run_ts = NULL
                  WHERE workspace = ?1 AND next_run_ts IS NOT NULL
                    AND NOT EXISTS (SELECT 1 FROM subjects s
                                     WHERE s.workspace = watchers.workspace AND s.slug = watchers.slug AND {ON_SQL})"
            ),
            [key],
        )?;
    }
    Ok(changed)
}

/// A watcher row [`claim_due`] took for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    pub workspace: String,
    pub slug: String,
}

/// Claim the rows of enabled workspaces due at `now` whose ticket a session is on (`ON_SQL`), oldest first across
/// every workspace — so a busy one never starves the rest. A claim writes: each row's `next_run_ts` is pushed
/// [`CLAIM_SECONDS`] ahead so no second pass takes it. At most `limit`.
pub fn claim_due(db: &Db, now: f64, limit: usize) -> Result<Vec<Claimed>, Error> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let rows: Vec<(String, String, f64)> = db
        .conn()
        .prepare(&format!(
            "SELECT w.workspace, w.slug, w.next_run_ts FROM watchers w
               JOIN subjects s ON s.workspace = w.workspace AND s.slug = w.slug
              WHERE w.next_run_ts IS NOT NULL AND w.next_run_ts <= ?1 AND {ON_SQL}
              ORDER BY w.next_run_ts, w.workspace, w.slug"
        ))?
        .query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    // A workspace's switch, read once per pass rather than once per row.
    let mut enabled: HashMap<String, bool> = HashMap::new();
    for (key, slug, seen) in rows {
        if out.len() == limit {
            break;
        }
        let on = if let Some(on) = enabled.get(&key) {
            *on
        } else {
            let (on, _) = settings(db, &key)?;
            enabled.insert(key.clone(), on);
            on
        };
        if !on {
            continue;
        }
        let claimed = db.conn().execute(
            "UPDATE watchers SET next_run_ts=?1 WHERE workspace=?2 AND slug=?3 AND next_run_ts=?4",
            rusqlite::params![now + CLAIM_SECONDS, key, slug, seen],
        )?;
        if claimed == 1 {
            out.push(Claimed {
                workspace: key,
                slug,
            });
        }
    }
    Ok(out)
}

/// Where a run read the ticket's session to: its session file and the cursor past the last entry read. `None` writes
/// NULL into the column.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReadTo<'a> {
    pub session: Option<&'a str>,
    pub cursor: Option<&'a str>,
}

/// What a successful run writes: the new state, where it read to, the model that read it, and its next run.
#[derive(Debug, Clone, Copy)]
pub struct Success<'a> {
    pub state: &'a TicketState,
    pub read: ReadTo<'a>,
    pub model: &'a str,
    pub next: f64,
}

/// A successful run (see [`Success`]). A history point lands when the state moved enough (its first point included).
pub fn record_success(
    db: &Db,
    key: &str,
    slug: &str,
    run: &Success<'_>,
    now: f64,
) -> Result<(), Error> {
    let Success {
        state,
        read: ReadTo { session, cursor },
        model,
        next,
    } = *run;
    let text = serde_json::to_string(state)
        .map_err(|err| Error::refused(format!("watcher state does not serialize: {err}")))?;
    db.tx(|_| -> Result<(), Error> {
        let previous = stored_state(db, key, slug)?;
        let updated = db.conn().execute(
            &format!(
                "UPDATE watchers SET state=?1, session_file=?2, cursor=?3, model=?4, error=NULL, failures=0,
                    last_run_ts=?5, last_ok_ts=?5, next_run_ts=?6, updated_ts=?5
              WHERE workspace=?7 AND slug=?8
                AND EXISTS (SELECT 1 FROM subjects s WHERE s.workspace=watchers.workspace AND s.slug=watchers.slug
                              AND {OPEN_TICKET_SQL})"
            ),
            rusqlite::params![text, session, cursor, model, now, next, key, slug],
        )?;
        // The ticket was removed or closed while this run was in flight: a removed one's row is gone, so a history
        // point would be an orphan; a closed one's state is its close's.
        if updated == 0 {
            return Ok(());
        }
        append_summary_history(db, key, slug, previous.as_ref(), state, now)?;
        let last = last_history_point(db, key, slug)?;
        if moved_enough(last.as_ref(), state) {
            db.conn().execute(
                "INSERT OR REPLACE INTO watcher_history (workspace, slug, ts, state) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![key, slug, now, text],
            )?;
        }
        Ok(())
    })?;
    // A watcher run read the ticket's session and moved its progress: the `reconcile` and `tickets` passes weigh
    // that, so they run now instead of at the round's own wait (`daemon::events`). The event a round writes while it
    // runs is dropped there, so a pass that runs a watcher never re-schedules itself.
    crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::Progress);
    Ok(())
}

/// The row's stored state, parsed; `None` without a row, a state, or a state that no longer parses.
fn stored_state(db: &Db, key: &str, slug: &str) -> Result<Option<TicketState>, Error> {
    let text: Option<String> = db
        .conn()
        .query_row(
            "SELECT state FROM watchers WHERE workspace=?1 AND slug=?2",
            [key, slug],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

/// The ticket's newest `watcher_history` point, parsed; `None` without one or when it no longer parses.
fn last_history_point(db: &Db, key: &str, slug: &str) -> Result<Option<TicketState>, Error> {
    let text: Option<String> = db
        .conn()
        .query_row(
            "SELECT state FROM watcher_history WHERE workspace=?1 AND slug=?2 ORDER BY ts DESC LIMIT 1",
            [key, slug],
            |r| r.get(0),
        )
        .optional()?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

/// The ticket history's summary entry for a move from `previous` to `state`, when the move is worth one.
fn append_summary_history(
    db: &Db,
    key: &str,
    slug: &str,
    previous: Option<&TicketState>,
    state: &TicketState,
    now: f64,
) -> Result<(), Error> {
    fn summary(s: &TicketState) -> overlord_core::ticket_history::SummaryState<'_> {
        overlord_core::ticket_history::SummaryState {
            summary: &s.summary,
            progress: s.progress,
        }
    }
    let prev = previous.map(summary);
    if let Some(entry) = overlord_core::ticket_history::summary_entry(
        now,
        prev.as_ref(),
        &summary(state),
        format!("watcher:{now}"),
    ) {
        crate::store::history::append(db.conn(), key, slug, &entry)?;
    }
    Ok(())
}

/// Whether `state` is worth a `watcher_history` point after the newest one, `last`: the first point, or a progress move
/// of at least [`HISTORY_STEP`].
fn moved_enough(last: Option<&TicketState>, state: &TicketState) -> bool {
    last.is_none_or(|last| (last.progress - state.progress).abs() >= HISTORY_STEP)
}

/// A run that found no new turns: nothing to summarise, the state stays, the cursor advances and the next run is
/// scheduled. A clean skip is a healthy read — `last_ok_ts` moves, so an idle ticket never reads stale — while the
/// last failure stays: only a success clears it.
pub fn record_skip(
    db: &Db,
    key: &str,
    slug: &str,
    read: ReadTo<'_>,
    next: f64,
    now: f64,
) -> Result<(), Error> {
    let ReadTo { session, cursor } = read;
    db.conn().execute(
        "UPDATE watchers SET session_file=?1, cursor=?2, last_run_ts=?3, next_run_ts=?4, last_ok_ts=?3
          WHERE workspace=?5 AND slug=?6",
        rusqlite::params![session, cursor, now, next, key, slug],
    )?;
    Ok(())
}

/// A failed run: the message is kept, the failure count grows, and the next run waits `interval * 2^failures` (at
/// most [`MAX_BACKOFF`]). Returns the new count.
pub fn record_failure(
    db: &Db,
    key: &str,
    slug: &str,
    message: &str,
    interval: i64,
    now: f64,
) -> Result<i64, Error> {
    let failures: i64 = db
        .conn()
        .query_row(
            "SELECT failures FROM watchers WHERE workspace=? AND slug=?",
            [key, slug],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0)
        + 1;
    // Never shorter than a plain interval, even when the interval itself sits past [`MAX_BACKOFF`].
    let wait = (seconds(interval) * 2f64.powi(failures.min(16).try_into().unwrap_or(16)))
        .min(MAX_BACKOFF)
        .max(seconds(interval));
    db.conn().execute(
        "UPDATE watchers SET error=?1, failures=?2, last_run_ts=?3, next_run_ts=?4
          WHERE workspace=?5 AND slug=?6",
        rusqlite::params![message, failures, now, now + wait, key, slug],
    )?;
    Ok(failures)
}

/// Stop a row: its next run cleared, its state and history kept.
pub fn pause(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE watchers SET next_run_ts=NULL WHERE workspace=? AND slug=?",
        [key, slug],
    )?;
    Ok(())
}

/// A closing ticket's final state, at full progress, summed up by the closer's note written with the close, else by how
/// it closed: a pull request of it merged names the one its newest merge landed (the merged slot whose merge event is
/// the newest, as `store::tickets::MERGED_TS_SQL` reads it), any other close its closer. Its history keeps its points.
/// No row (watchers off): nothing to stamp.
pub fn finalize(db: &Db, key: &str, slug: &str, by: &str, now: f64) -> Result<(), Error> {
    if row(db, key, slug)?.is_none() {
        return Ok(());
    }
    let merged = crate::merge::slots::newest_merged_slot(db, key, slug)?;
    let note: Option<String> = db
        .conn()
        .query_row(
            "SELECT text FROM subject_notes WHERE workspace=? AND slug=? AND session=? AND ts=?
              ORDER BY id DESC LIMIT 1",
            rusqlite::params![key, slug, by, now],
            |r| r.get(0),
        )
        .optional()?;
    let train: Option<String> = match merged {
        Some((slot_no, _)) => db
            .conn()
            .query_row(
                "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3
                 ORDER BY id DESC LIMIT 1",
                rusqlite::params![
                    key,
                    slot_no,
                    crate::merge::slots::event_kind::MERGED_IN_TRAIN
                ],
                |r| r.get(0),
            )
            .optional()?,
        None => None,
    }
    .and_then(|detail: String| merged_in_train_number(&detail).map(str::to_owned));
    let said = match (merged.map(|(_, pr)| pr), train) {
        (Some(pr), Some(train)) => format!("PR #{pr} merged in #{train}; closed by {by}."),
        (Some(pr), None) => format!("PR #{pr} merged; closed by {by}."),
        (None, _) => format!("Closed by {by}."),
    };
    let state = TicketState {
        updated_at: iso(Some(now))
            .ok_or_else(|| Error::internal(format!("watcher: no ISO instant for {now}")))?,
        summary: note.unwrap_or(said),
        progress: 1.0,
        remaining: String::new(),
        remaining_minutes: Some(0.0),
        confidence: Confidence {
            value: 1.0,
            reason: "Read from how the ticket closed.".to_owned(),
        },
    };
    let text = serde_json::to_string(&state)
        .map_err(|err| Error::internal(format!("watcher state does not serialize: {err}")))?;
    db.conn().execute(
        "UPDATE watchers SET state=?1, updated_ts=?2 WHERE workspace=?3 AND slug=?4",
        rusqlite::params![text, now, key, slug],
    )?;
    Ok(())
}

/// Forget a row and its history (the ticket is gone).
pub fn forget(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    let write = || -> Result<(), Error> {
        db.conn().execute(
            "DELETE FROM watchers WHERE workspace=? AND slug=?",
            [key, slug],
        )?;
        db.conn().execute(
            "DELETE FROM watcher_history WHERE workspace=? AND slug=?",
            [key, slug],
        )?;
        Ok(())
    };
    if db.in_transaction() {
        write()
    } else {
        db.tx(|_| write())
    }
}

/// Drop every workspace's history points older than its own `watchers.history-days`, each counted separately: one
/// workspace that keeps a month never prunes a second that keeps a day of it.
pub fn prune(db: &Db, now: f64) -> Result<usize, Error> {
    let mut pruned = 0;
    for key in crate::store::workspaces::workspace_keys(db)? {
        pruned += db.conn().execute(
            "DELETE FROM watcher_history WHERE workspace = ?1 AND ts < ?2",
            rusqlite::params![key, now - cutoff(db, &key)?],
        )?;
    }
    Ok(pruned)
}

/// The seconds `watchers.history-days` covers, in `key`'s workspace.
fn cutoff(db: &Db, key: &str) -> Result<f64, Error> {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of days, far below f64's exact range"
    )]
    let days = stored_int(db, key, WATCHER_HISTORY_SETTING, WATCHER_HISTORY_DAYS)? as f64;
    Ok(days * 86_400.0)
}

/// One ticket's reading for the panel and `subject show`: its state, when it last succeeded, its last error, and
/// whether it reads stale. `None` when no row exists.
pub fn view(db: &Db, key: &str, slug: &str, now: f64) -> Result<Option<WatcherOut>, Error> {
    let Some((row, facts)) = db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS_W}, NOT ({OPEN_TICKET_SQL}), {ON_SQL}, coalesce({WAITING_SQL}, 0) FROM watchers w
                   LEFT JOIN subjects s ON s.workspace = w.workspace AND s.slug = w.slug
                  WHERE w.workspace=?1 AND w.slug=?2"
            ),
            [key, slug],
            row_facts,
        )
        .optional()?
    else {
        return Ok(None);
    };
    let (enabled, interval) = settings(db, key)?;
    Ok(Some(out(row, facts, enabled, interval, now)))
}

/// The reading for a list of tickets (the panel's table), one query per workspace rather than one per row.
pub fn for_subjects(
    db: &Db,
    key: &str,
    slugs: &[String],
    now: f64,
) -> Result<HashMap<String, WatcherOut>, Error> {
    let wanted: HashSet<&str> = slugs.iter().map(String::as_str).collect();
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }
    let (enabled, interval) = settings(db, key)?;
    let rows: Vec<(WatcherRow, TicketFacts)> = db
        .conn()
        .prepare(&format!(
            "SELECT {COLUMNS_W}, NOT ({OPEN_TICKET_SQL}), {ON_SQL}, coalesce({WAITING_SQL}, 0) FROM watchers w
               LEFT JOIN subjects s ON s.workspace = w.workspace AND s.slug = w.slug
              WHERE w.workspace=?1"
        ))?
        .query_map([key], row_facts)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|(row, _)| wanted.contains(row.slug.as_str()))
        .map(|(row, facts)| (row.slug.clone(), out(row, facts, enabled, interval, now)))
        .collect())
}

/// What [`out`] reads of a row's ticket beside the row: `closed`, it is; `on`, a session is on it ([`ON_SQL`]);
/// `waiting`, it waits on an open card or task link ([`WAITING_SQL`]).
#[derive(Debug, Clone, Copy)]
struct TicketFacts {
    closed: bool,
    on: bool,
    waiting: bool,
}

/// A row of [`view`]'s and [`for_subjects`]' query: the watcher's columns, then [`TicketFacts`].
fn row_facts(r: &rusqlite::Row<'_>) -> rusqlite::Result<(WatcherRow, TicketFacts)> {
    Ok((
        WatcherRow::of(r)?,
        TicketFacts {
            closed: r.get(11)?,
            on: r.get(12)?,
            waiting: r.get(13)?,
        },
    ))
}

/// [`view`]'s shape from one row and its ticket's [`TicketFacts`].
fn out(
    row: WatcherRow,
    TicketFacts {
        closed,
        on,
        waiting,
    }: TicketFacts,
    enabled: bool,
    interval: i64,
    now: f64,
) -> WatcherOut {
    let state = row
        .state
        .as_deref()
        .and_then(|text| serde_json::from_str::<TicketState>(text).ok());
    // The session wrote nothing the watcher could read for three intervals: the last run that read new turns
    // (`updated_ts`) is that old and none failed since (a failure means turns it could not sum up: stale, not idle).
    let quiet = row.error.is_none()
        && row
            .updated_ts
            .is_none_or(|ts| now - ts > STALE_INTERVALS * seconds(interval));
    // An open ticket no session is on (queued behind another, handed back) has no watcher running, and one waiting on a
    // card or link whose session went quiet has nothing new to read: its state is the last one from before, which the
    // reader must not take for current progress. A session working under its card keeps it live.
    let held = !closed && state.is_some() && (!on || (waiting && quiet));
    // A paused row (no next run: the switch off) is not late; only a scheduled one a session is on is.
    let behind = !held
        && on
        && enabled
        && row.next_run_ts.is_some()
        && state.is_some()
        && (row.error.is_some()
            || row
                .last_ok_ts
                .is_none_or(|ok| now - ok > STALE_INTERVALS * seconds(interval)));
    WatcherOut {
        state,
        held,
        last_ok: row.last_ok_ts.and_then(|ts| iso(Some(ts))),
        error: row.error,
        stale: behind,
    }
}

/// An interval in seconds, as a measurement (`i64` → `f64`, far inside 2^53).
fn seconds(interval: i64) -> f64 {
    f64::from(i32::try_from(interval).unwrap_or(i32::MAX))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::cast_precision_loss,
        clippy::as_conversions
    )]
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::watcher::state::Confidence;
    use overlord_db::testdb;

    const KEY: &str = "/test/workspace";
    const T0: f64 = 1_800_000_000.0;

    fn workspace() -> Db {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("p0"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        db
    }

    /// A session row (the subjects' foreign key names one), if missing.
    fn session(db: &Db, name: &str) {
        db.conn()
            .execute(
                "INSERT OR IGNORE INTO sessions (profile, workspace, name, created_ts) VALUES ('worker', ?, ?, ?)",
                rusqlite::params![KEY, name, T0],
            )
            .unwrap();
    }

    /// One ticket, open, optionally assigned.
    fn ticket(db: &Db, slug: &str, agent_name: Option<&str>) {
        if let Some(name) = agent_name {
            session(db, name);
        }
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, ?, ?)",
                rusqlite::params![KEY, slug, agent_name, T0],
            )
            .unwrap();
    }

    /// A ticket `name` already holds another before: it waits behind that one.
    fn queued(db: &Db, slug: &str, name: &str) {
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, ?, ?)",
                rusqlite::params![KEY, slug, name, T0 + 1.0],
            )
            .unwrap();
    }

    /// `name` parks `slug` on a wait overlord has not released.
    fn park(db: &Db, slug: &str, name: &str) {
        db.conn()
            .execute(
                "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
                 VALUES (?, ?, 'wait', 'outside-pr-merged', 'o/r#1', 'Waits for o/r#1 to merge', ?, ?)",
                rusqlite::params![KEY, slug, name, T0],
            )
            .unwrap();
    }

    fn release(db: &Db, slug: &str) {
        db.conn()
            .execute(
                "UPDATE blockers SET cleared_ts=? WHERE workspace=? AND slug=?",
                rusqlite::params![T0, KEY, slug],
            )
            .unwrap();
    }

    /// What the watcher wrote `slug` at its last run.
    fn wrote(db: &Db, slug: &str, progress: f64) {
        record_success(
            db,
            KEY,
            slug,
            &Success {
                state: &state(progress),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
    }

    fn progress_read(db: &Db, slug: &str) -> Option<f64> {
        let one = view(db, KEY, slug, T0).unwrap().unwrap().state;
        let listed = for_subjects(db, KEY, &[slug.to_owned()], T0)
            .unwrap()
            .remove(slug)
            .unwrap()
            .state;
        assert_eq!(
            one, listed,
            "the panel's table and `subject show` read the same"
        );
        one.map(|state| state.progress)
    }

    fn state(progress: f64) -> TicketState {
        TicketState {
            updated_at: "2026-12-01T00:00:00Z".to_owned(),
            summary: "Built the watchers.".to_owned(),
            progress,
            remaining: String::new(),
            remaining_minutes: Some(0.0),
            confidence: Confidence {
                value: 0.8,
                reason: "The turn read cleanly.".to_owned(),
            },
        }
    }

    fn disable(db: &Db) {
        db.conn()
            .execute(
                "INSERT INTO settings (workspace, id, value, updated_ts) VALUES (?, 'watchers.enabled', 'off', ?)",
                rusqlite::params![KEY, T0],
            )
            .unwrap();
    }

    #[test]
    fn ensure_creates_one_row_per_open_ticket_and_is_idempotent() {
        let db = workspace();
        ticket(&db, "assigned", Some("Agent A"));
        ticket(&db, "waiting", None);
        session(&db, "Agent A");
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, session, created_ts, closed_ts) VALUES (?, 'closed', 'Agent A', ?, ?)",
                rusqlite::params![KEY, T0, T0],
            )
            .unwrap();
        assert_eq!(ensure_open(&db, T0).unwrap(), 2);
        assert_eq!(ensure_open(&db, T0).unwrap(), 0);
        let assigned = row(&db, KEY, "assigned").unwrap().unwrap();
        assert_eq!(assigned.next_run_ts, Some(T0 + FIRST_DELAY));
        assert_eq!(row(&db, KEY, "waiting").unwrap().unwrap().next_run_ts, None);
        assert!(row(&db, KEY, "closed").unwrap().is_none());
    }

    #[test]
    fn an_unassigned_ticket_rearms_on_assign() {
        let db = workspace();
        ticket(&db, "waiting", None);
        ensure_open(&db, T0).unwrap();
        assert_eq!(row(&db, KEY, "waiting").unwrap().unwrap().next_run_ts, None);
        session(&db, "Agent A");
        db.conn()
            .execute(
                "UPDATE subjects SET session='Agent A' WHERE workspace=? AND slug='waiting'",
                [KEY],
            )
            .unwrap();
        ensure_open(&db, T0 + 10.0).unwrap();
        assert_eq!(
            row(&db, KEY, "waiting").unwrap().unwrap().next_run_ts,
            Some(T0 + 10.0 + FIRST_DELAY)
        );
    }

    #[test]
    fn a_ticket_closed_without_a_pr_reads_in_full_with_its_close_note() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        wrote(&db, "t", 0.5);
        db.tx(|_| {
            crate::store::notes::add_note(&db, KEY, "t", "Lead", "Research published.", T0 + 5.0)?;
            crate::store::tickets::close(&db, KEY, "t", "Lead", "closed by Lead", T0 + 5.0)
        })
        .unwrap();
        assert_eq!(row(&db, KEY, "t").unwrap().unwrap().next_run_ts, None);
        let out = view(&db, KEY, "t", T0 + 5.0).unwrap().unwrap();
        let state = out.state.unwrap();
        assert_eq!(state.progress, 1.0);
        assert_eq!(state.summary, "Research published.");
        assert!(!out.stale);
    }

    /// `slug`'s PR #9 on o/r merged under its merge slot.
    fn merge(db: &Db, slug: &str) {
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?, ?, 'o/r', 9, 'merged', 'branch', 0)",
                [KEY, slug],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
                 VALUES (?1, (SELECT COALESCE(MAX(slot_no), 0) + 1 FROM merge_slot WHERE workspace=?1),
                         'o/r', 'main', 9, ?2, 'Agent A', 'h', 'merged', ?3, ?3)",
                rusqlite::params![KEY, slug, T0],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
                 SELECT workspace, slot_no, ?1, 'merged', 'abc' FROM merge_slot WHERE workspace=?2 AND slug=?3",
                rusqlite::params![T0, KEY, slug],
            )
            .unwrap();
    }

    fn history_count(db: &Db, slug: &str) -> i64 {
        db.conn()
            .query_row(
                "SELECT COUNT(*) FROM watcher_history WHERE workspace=? AND slug=?",
                [KEY, slug],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn a_ticket_that_merged_one_pull_request_then_opened_another_closes_naming_the_one_that_merged()
    {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        merge(&db, "t");
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?, 't', 'o/other', 11, 'open', 'branch', 0)",
                [KEY],
            )
            .unwrap();
        crate::store::tickets::close(&db, KEY, "t", "Agent A", "closed by Agent A", T0 + 35.0)
            .unwrap();
        let closed = view(&db, KEY, "t", T0 + 35.0)
            .unwrap()
            .unwrap()
            .state
            .unwrap();
        assert_eq!(closed.summary, "PR #9 merged; closed by Agent A.");
    }

    #[test]
    fn a_ticket_closing_on_its_merge_after_a_mid_turn_state_reads_its_merge_in_full() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        merge(&db, "t");
        // The session, nudged after the merge, spent a turn wondering why the ticket was still open.
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.95),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 60.0,
            },
            T0 + 30.0,
        )
        .unwrap();
        crate::store::tickets::close(&db, KEY, "t", "Agent A", "closed by Agent A", T0 + 35.0)
            .unwrap();
        let closed = view(&db, KEY, "t", T0 + 35.0)
            .unwrap()
            .unwrap()
            .state
            .unwrap();
        assert_eq!(closed.progress, 1.0);
        assert_eq!(closed.summary, "PR #9 merged; closed by Agent A.");
        assert_eq!(history_count(&db, "t"), 1, "the history stays as it was");
        // A run in flight at the close lands after it: the closed ticket's state stays final.
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.9),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 70.0,
            },
            T0 + 40.0,
        )
        .unwrap();
        let after = view(&db, KEY, "t", T0 + 40.0)
            .unwrap()
            .unwrap()
            .state
            .unwrap();
        assert_eq!(after, closed);
        assert_eq!(history_count(&db, "t"), 1);
    }

    #[test]
    fn deallocating_pauses_and_reassigning_rearms() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        crate::store::tickets::unassign(&db, KEY, "t", T0).unwrap();
        assert_eq!(row(&db, KEY, "t").unwrap().unwrap().next_run_ts, None);
        session(&db, "Agent B");
        crate::store::tickets::assign(&db, KEY, "t", "Agent B", T0).unwrap();
        ensure_open(&db, T0 + 10.0).unwrap();
        assert_eq!(
            row(&db, KEY, "t").unwrap().unwrap().next_run_ts,
            Some(T0 + 10.0 + FIRST_DELAY)
        );
    }

    #[test]
    fn removing_deletes_row_and_history() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.5),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
        assert!(row(&db, KEY, "t").unwrap().is_some());
        crate::store::tickets::remove_deallocating(&db, KEY, "t", T0).unwrap();
        assert!(row(&db, KEY, "t").unwrap().is_none());
        let history: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM watcher_history WHERE workspace=? AND slug='t'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(history, 0);
    }

    #[test]
    fn due_claims_once_and_reschedules() {
        let db = workspace();
        ticket(&db, "a", Some("Agent A"));
        ticket(&db, "b", Some("Agent B"));
        ensure_open(&db, T0).unwrap();
        let first = claim_due(&db, T0 + FIRST_DELAY, 2).unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(claim_due(&db, T0 + FIRST_DELAY, 2).unwrap(), Vec::new());
        let claimed = row(&db, KEY, "a").unwrap().unwrap().next_run_ts.unwrap();
        assert_eq!(claimed, T0 + FIRST_DELAY + CLAIM_SECONDS);
    }

    #[test]
    fn due_skips_a_disabled_workspace() {
        let db = workspace();
        ticket(&db, "a", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        disable(&db);
        assert_eq!(claim_due(&db, T0 + 3_600.0, 2).unwrap(), Vec::new());
        assert_eq!(ensure_open(&db, T0).unwrap(), 0);
    }

    #[test]
    fn a_ticket_queued_behind_its_sessions_current_one_is_not_watched_until_that_one_closes() {
        let db = workspace();
        ticket(&db, "current", Some("Agent A"));
        queued(&db, "behind", "Agent A");
        ensure_open(&db, T0).unwrap();
        assert_eq!(
            claim_due(&db, T0 + 3_600.0, 5).unwrap(),
            vec![Claimed {
                workspace: KEY.to_owned(),
                slug: "current".to_owned()
            }],
            "the session's conversation is the current ticket's: no run reads it for the one behind"
        );
        assert_eq!(row(&db, KEY, "behind").unwrap().unwrap().next_run_ts, None);
        crate::store::tickets::close(&db, KEY, "current", "Lead", "closed", T0).unwrap();
        ensure_open(&db, T0 + 10.0).unwrap();
        assert_eq!(
            row(&db, KEY, "behind").unwrap().unwrap().next_run_ts,
            Some(T0 + 10.0 + FIRST_DELAY)
        );
        assert_eq!(
            claim_due(&db, T0 + 3_600.0, 5).unwrap(),
            vec![Claimed {
                workspace: KEY.to_owned(),
                slug: "behind".to_owned()
            }]
        );
    }

    #[test]
    fn a_ticket_parked_on_a_wait_is_still_watched_and_reads_live_while_its_session_writes() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        park(&db, "t", "Agent A");
        ensure_open(&db, T0 + 1.0).unwrap();
        assert_eq!(
            claim_due(&db, T0 + 3_600.0, 5).unwrap(),
            vec![Claimed {
                workspace: KEY.to_owned(),
                slug: "t".to_owned()
            }],
            "the card is a declaration, not the session's state: its turns are still read"
        );
        wrote(&db, "t", 0.4);
        assert!(
            !view(&db, KEY, "t", T0 + 1.0).unwrap().unwrap().held,
            "a fresh read under the card is live"
        );
        let quiet = view(&db, KEY, "t", T0 + 3_600.0).unwrap().unwrap();
        assert!(quiet.held, "nothing new for an hour under the card: held");
        assert!(!quiet.stale);
        release(&db, "t");
        assert!(
            !view(&db, KEY, "t", T0 + 3_600.0).unwrap().unwrap().held,
            "no card: an idle session's watcher reads its last state as current"
        );
    }

    #[test]
    fn a_ticket_whose_start_still_waits_is_not_watched() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        db.conn()
            .execute(
                "UPDATE subjects SET pending_brief='[t] start' WHERE workspace=? AND slug='t'",
                [KEY],
            )
            .unwrap();
        ensure_open(&db, T0).unwrap();
        assert_eq!(
            claim_due(&db, T0 + 3_600.0, 5).unwrap(),
            Vec::new(),
            "its session still holds the conversation of the ticket before"
        );
        db.conn()
            .execute(
                "UPDATE subjects SET pending_brief=NULL WHERE workspace=? AND slug='t'",
                [KEY],
            )
            .unwrap();
        ensure_open(&db, T0 + 10.0).unwrap();
        assert_eq!(
            claim_due(&db, T0 + 3_600.0, 5).unwrap(),
            vec![Claimed {
                workspace: KEY.to_owned(),
                slug: "t".to_owned()
            }]
        );
    }

    #[test]
    fn a_ticket_no_session_is_on_keeps_its_last_state_and_is_never_stale() {
        let db = workspace();
        ticket(&db, "current", Some("Agent A"));
        queued(&db, "behind", "Agent A");
        ticket(&db, "parked", Some("Agent B"));
        ticket(&db, "handed-back", Some("Agent C"));
        ticket(&db, "never-run", Some("Agent D"));
        ensure_open(&db, T0).unwrap();
        for (slug, progress) in [
            ("current", 0.3),
            ("behind", 0.51),
            ("parked", 0.98),
            ("handed-back", 0.6),
        ] {
            wrote(&db, slug, progress);
        }
        park(&db, "parked", "Agent B");
        park(&db, "never-run", "Agent D");
        crate::store::tickets::unassign(&db, KEY, "handed-back", T0).unwrap();
        ensure_open(&db, T0 + 1.0).unwrap();
        assert_eq!(progress_read(&db, "current"), Some(0.3));
        assert!(!view(&db, KEY, "current", T0).unwrap().unwrap().held);
        for (slug, progress) in [("behind", 0.51), ("parked", 0.98), ("handed-back", 0.6)] {
            assert_eq!(progress_read(&db, slug), Some(progress), "{slug}");
            let late = view(&db, KEY, slug, T0 + 3_600.0).unwrap().unwrap();
            assert!(
                late.held,
                "{slug}: its state is from before nobody was on it"
            );
            assert!(!late.stale, "{slug}: nobody is on it, so nothing is late");
        }
        assert_eq!(progress_read(&db, "never-run"), None);
        assert!(
            !view(&db, KEY, "never-run", T0).unwrap().unwrap().held,
            "no state, nothing held"
        );
        release(&db, "parked");
        assert_eq!(progress_read(&db, "parked"), Some(0.98));
        assert!(!view(&db, KEY, "parked", T0).unwrap().unwrap().held);
        crate::store::tickets::close(&db, KEY, "behind", "Lead", "closed", T0).unwrap();
        assert_eq!(progress_read(&db, "behind"), Some(1.0));
        assert!(
            !view(&db, KEY, "behind", T0).unwrap().unwrap().held,
            "a closed ticket reads its final state, held by nobody"
        );
    }

    /// `watchers.session_file` holds the session **file** the last run read, not the session's name: a watcher
    /// resumes from a file, and a name would silently never match one (`run::tick`'s `resumed`).
    #[test]
    fn the_row_carries_the_session_file_the_last_run_read_not_a_name() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.5),
                read: ReadTo {
                    session: Some("/state/agents/agent-a.jsonl"),
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
        let read = row(&db, KEY, "t").unwrap().unwrap();
        assert_eq!(
            read.session_file.as_deref(),
            Some("/state/agents/agent-a.jsonl"),
            "the row holds the file path the run read"
        );
        // The name a session carries is not what the column holds: it is a path, and nothing matches a bare name.
        assert_ne!(read.session_file.as_deref(), Some("Agent A"));
    }

    #[test]
    fn history_keeps_a_point_per_meaningful_change() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        let record = |state: TicketState, now: f64| {
            record_success(
                &db,
                KEY,
                "t",
                &Success {
                    state: &state,
                    read: ReadTo {
                        session: None,
                        cursor: None,
                    },
                    model: "m",
                    next: now + 30.0,
                },
                now,
            )
            .unwrap();
        };
        let count = || -> i64 {
            db.conn()
                .query_row(
                    "SELECT COUNT(*) FROM watcher_history WHERE workspace=? AND slug='t'",
                    [KEY],
                    |r| r.get(0),
                )
                .unwrap()
        };
        record(state(0.1), T0);
        record(state(0.11), T0 + 10.0); // under the step
        record(state(0.2), T0 + 20.0);
        record(state(0.2), T0 + 30.0);
        assert_eq!(count(), 2);
    }

    #[test]
    fn a_failure_backs_off_and_a_success_clears_it() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        let first = record_failure(&db, KEY, "t", "provider down", 30, T0).unwrap();
        assert_eq!(first, 1);
        let row1 = row(&db, KEY, "t").unwrap().unwrap();
        assert_eq!(row1.next_run_ts, Some(T0 + 60.0));
        assert_eq!(row1.error.as_deref(), Some("provider down"));
        let second = record_failure(&db, KEY, "t", "provider down", 30, T0 + 60.0).unwrap();
        assert_eq!(second, 2);
        assert_eq!(
            row(&db, KEY, "t").unwrap().unwrap().next_run_ts,
            Some(T0 + 60.0 + 120.0)
        );
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.1),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 300.0,
            },
            T0 + 200.0,
        )
        .unwrap();
        let after = row(&db, KEY, "t").unwrap().unwrap();
        assert_eq!(after.error, None);
        assert_eq!(after.failures, 0);
    }

    #[test]
    fn a_clean_skip_is_ok_so_an_idle_ticket_never_reads_stale() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.1),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
        // No new turns: every run is a skip, and each one is a healthy read. Without that, the success at T0 is older
        // than three intervals by T0 + 91 and the idle ticket reads stale.
        record_skip(
            &db,
            KEY,
            "t",
            ReadTo {
                session: None,
                cursor: None,
            },
            T0 + 90.0,
            T0 + 60.0,
        )
        .unwrap();
        record_skip(
            &db,
            KEY,
            "t",
            ReadTo {
                session: None,
                cursor: None,
            },
            T0 + 120.0,
            T0 + 90.0,
        )
        .unwrap();
        let row = view(&db, KEY, "t", T0 + 91.0).unwrap().unwrap();
        assert_eq!(
            row.last_ok.as_deref(),
            Some(iso(Some(T0 + 90.0)).unwrap().as_str())
        );
        assert!(!row.stale, "a skipped run is an ok run");
    }

    #[test]
    fn a_paused_row_is_not_stale() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.1),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
        pause(&db, KEY, "t").unwrap();
        let row = view(&db, KEY, "t", T0 + 3.0 * 30.0 + 1.0).unwrap().unwrap();
        assert!(!row.stale, "a ticket with no schedule is not late");
    }

    #[test]
    fn a_backoff_never_undercuts_an_interval_longer_than_it() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        record_failure(&db, KEY, "t", "provider down", 600, T0).unwrap();
        assert_eq!(
            row(&db, KEY, "t").unwrap().unwrap().next_run_ts,
            Some(T0 + 600.0),
            "600 s interval, 300 s cap: the interval wins"
        );
    }

    #[test]
    fn due_takes_the_oldest_row_across_workspaces() {
        const OTHER: &str = "/test/other";
        let db = workspace();
        init_workspace(
            &db,
            OTHER,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("p1"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        // The workspace listed last holds the oldest due row: a per-workspace pass would take the first one's instead.
        let keys: Vec<String> = list_workspaces(&db)
            .unwrap()
            .into_iter()
            .map(|w| w.key)
            .collect();
        let (first, last) = (keys[0].as_str(), keys[keys.len() - 1].as_str());
        let watcher = |key: &str, slug: &str, at: f64| {
            db.conn()
                .execute(
                    "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('worker', ?, 'Agent', ?)",
                    rusqlite::params![key, T0],
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, 'Agent', ?)",
                    rusqlite::params![key, slug, T0],
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO watchers (workspace, slug, next_run_ts) VALUES (?, ?, ?)",
                    rusqlite::params![key, slug, at],
                )
                .unwrap();
        };
        watcher(first, "late", T0 + 50.0);
        watcher(last, "early", T0 + 10.0);
        assert_eq!(
            claim_due(&db, T0 + 60.0, 1).unwrap(),
            vec![Claimed {
                workspace: last.to_owned(),
                slug: "early".to_owned()
            }]
        );
    }

    #[test]
    fn a_run_landing_after_its_row_is_forgotten_leaves_no_orphan_history() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        forget(&db, KEY, "t").unwrap();
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.1),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
        let history: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM watcher_history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(history, 0);
    }

    #[test]
    fn a_stale_row_reads_state_open_and_a_failure() {
        let db = workspace();
        ticket(&db, "t", Some("Agent A"));
        ensure_open(&db, T0).unwrap();
        assert!(
            view(&db, KEY, "t", T0).unwrap().unwrap().state.is_none(),
            "no state yet"
        );
        record_success(
            &db,
            KEY,
            "t",
            &Success {
                state: &state(0.1),
                read: ReadTo {
                    session: None,
                    cursor: None,
                },
                model: "m",
                next: T0 + 30.0,
            },
            T0,
        )
        .unwrap();
        let fresh = view(&db, KEY, "t", T0 + 10.0).unwrap().unwrap();
        assert!(!fresh.stale);
        let old = view(&db, KEY, "t", T0 + 91.0).unwrap().unwrap();
        assert!(old.stale, "no success in three intervals");
        record_failure(&db, KEY, "t", "model down", 30, T0 + 100.0).unwrap();
        let failed = view(&db, KEY, "t", T0 + 101.0).unwrap().unwrap();
        assert!(failed.stale);
        assert_eq!(failed.error.as_deref(), Some("model down"));
    }
}
