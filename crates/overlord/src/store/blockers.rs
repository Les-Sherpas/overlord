//! The Blockers cards (spec 2c, 2d, 3, 4a, 4b, `docs/specs/2026-12-17-agent-idleness.md`) and the probes a
//! `wait-<name>` card runs. A card is open while `cleared_ts` is null. Every write publishes
//! [`DaemonEvent::BlockerMoved`].

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};

use crate::daemon::events::{DaemonEvent, publish};

const HANDOFF_WAKE_UNCONFIRMED: &str = "handoff-wake-unconfirmed";
pub(crate) const WAIT_WAKE_FAILED: &str = "wait-wake-failed";

/// `b` is the blocker whose immutable id matches an outbox row, not a task link or a managed handoff.
pub(crate) const ORDINARY_SETTLEMENT: &str =
    "b.kind IN ('wait', 'parked') AND NOT b.tracked_probe_wake AND b.cleared_by='overlord'";

/// An ineligible ordinary delivery is quiet once it no longer matches the open assignment it was for.
pub(crate) const WAIT_WAKE_FAILURE: &str = "w.state IN ('expired', 'unconfirmed', 'ineligible')";

/// Show a failed ordinary settle notification on the assignment it was for, not on its successor.
/// Only a durable B receipt is evidence: old clears with no stamp did not necessarily owe a notice.
pub(crate) fn sync_wait_wake_failures(db: &Db, key: &str, now: f64) -> Result<(), Error> {
    let failures = format!(
        "WITH failures AS (
        SELECT w.workspace, w.slug, CAST(w.card_id AS TEXT) AS target, w.state, w.terminal_ts
          FROM task_link_wakes w
          JOIN blockers b ON b.workspace=w.workspace AND b.slug=w.slug AND b.id=w.card_id
          JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug AND s.session=w.session
          JOIN ticket_assignments a ON a.workspace=w.workspace AND a.slug=w.slug
               AND a.incarnation=w.incarnation AND a.epoch=w.epoch
         WHERE w.workspace=?1 AND s.closed_ts IS NULL AND {WAIT_WAKE_FAILURE} AND {ORDINARY_SETTLEMENT}
    )"
    );
    let changed = db.tx(|conn| -> rusqlite::Result<usize> {
        let retired = conn.execute(
            &format!("{failures}
            UPDATE blockers AS b SET cleared_ts=?3, cleared_by='overlord',
                   outcome='ticket assignment ended or wake receipt expired'
             WHERE b.workspace=?1 AND b.name=?2 AND b.cleared_ts IS NULL AND NOT EXISTS (
                 SELECT 1 FROM failures f WHERE f.slug=b.slug AND f.target=b.target)"),
            (key, WAIT_WAKE_FAILED, now),
        )?;
        let opened = conn.execute(
            &format!("{failures}
            INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
            SELECT f.workspace, f.slug, 'broken-infra', ?2, f.target,
                   CASE f.state WHEN 'expired' THEN
                     printf('B%s ended, but its wake expired before dispatch', f.target)
                   WHEN 'ineligible' THEN
                     printf('B%s ended, but its wake could not be dispatched to this holder', f.target)
                   ELSE printf('B%s ended, but its wake was not confirmed and will not be resent', f.target) END,
                   'overlord', f.terminal_ts
              FROM failures f WHERE NOT EXISTS (
                   SELECT 1 FROM blockers b WHERE b.workspace=f.workspace AND b.slug=f.slug
                     AND b.name=?2 AND b.target=f.target)"),
            (key, WAIT_WAKE_FAILED),
        )?;
        Ok(retired + opened)
    })?;
    if changed != 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

/// One infrastructure alert per failed question dispatch of the current assignment, even if its worker is
/// busy or no longer reachable. Acknowledging a card cannot acknowledge a different question or assignment.
pub(crate) fn sync_handoff_wake_failures(db: &Db, key: &str, now: f64) -> Result<(), Error> {
    let changed = db.tx(|conn| -> rusqlite::Result<usize> {
        let retired = conn.execute(
            "UPDATE blockers AS b SET cleared_ts=?3, cleared_by='overlord', outcome='ticket assignment ended'
               WHERE b.workspace=?1 AND b.name=?2 AND b.cleared_ts IS NULL AND NOT EXISTS (
                 SELECT 1 FROM unconfirmed_handoff_wakes f WHERE f.workspace=b.workspace
                   AND f.slug=b.slug AND CAST(f.ask_id AS TEXT)=b.target)",
            (key, HANDOFF_WAKE_UNCONFIRMED, now),
        )?;
        let opened = conn.execute(
            "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
             SELECT f.workspace, f.slug, 'broken-infra', ?2, CAST(f.ask_id AS TEXT),
               printf('Main received the answer to Q%d, but the ticket holder''s wake was not confirmed', f.ask_id),
               'overlord', f.failed_at
             FROM unconfirmed_handoff_wakes f WHERE f.workspace=?1 AND NOT EXISTS (
               SELECT 1 FROM blockers b WHERE b.workspace=f.workspace AND b.slug=f.slug
                 AND b.name=?2 AND b.target=CAST(f.ask_id AS TEXT))",
            (key, HANDOFF_WAKE_UNCONFIRMED),
        )?;
        Ok(retired + opened)
    })?;
    if changed != 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

/// A failed wake already explains this stop until its exact alert is acknowledged and the worker takes
/// another turn, or new handoff evidence supersedes it. Unrelated activity is not a wake receipt.
pub(crate) fn handoff_wake_explains_stop(
    db: &Db,
    key: &str,
    slug: &str,
    last: f64,
) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM unconfirmed_handoff_wakes f
          WHERE f.workspace=?1 AND f.slug=?2
            AND NOT EXISTS (SELECT 1 FROM blockers b WHERE b.workspace=f.workspace
                  AND b.slug=f.slug AND b.name=?3 AND b.target=CAST(f.ask_id AS TEXT) AND b.cleared_ts<?4)
            AND NOT EXISTS (SELECT 1 FROM asks n WHERE n.handoff_incarnation=f.incarnation
                  AND n.handoff_epoch=f.epoch AND n.answered_ts>f.failed_at
                  AND (n.handoff_sent_ts IS NULL OR n.handoff_wake_accepted_ts IS NOT NULL))
            AND NOT EXISTS (SELECT 1 FROM blockers n WHERE n.workspace=f.workspace AND n.slug=f.slug
                  AND n.tracked_probe_wake AND n.managed_clear_epoch=f.epoch AND n.cleared_ts>f.failed_at))",
        (key, slug, HANDOFF_WAKE_UNCONFIRMED, last),
        |r| r.get(0),
    )?)
}

/// What kind of record a card is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockerKind {
    Wait,
    Parked,
    Rule,
    BrokenInfra,
    BrokenAgent,
}

impl BlockerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BlockerKind::Wait => "wait",
            BlockerKind::Parked => "parked",
            BlockerKind::Rule => "rule",
            BlockerKind::BrokenInfra => "broken-infra",
            BlockerKind::BrokenAgent => "broken-agent",
        }
    }

    pub fn parse(s: &str) -> Option<BlockerKind> {
        [
            BlockerKind::Wait,
            BlockerKind::Parked,
            BlockerKind::Rule,
            BlockerKind::BrokenInfra,
            BlockerKind::BrokenAgent,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
}

/// One `blockers` row.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockerRow {
    pub id: i64,
    pub slug: String,
    pub kind: BlockerKind,
    pub name: String,
    pub target: Option<String>,
    pub prose: String,
    pub detail: Option<String>,
    pub owner: Option<String>,
    pub raised_by: String,
    pub raised_ts: f64,
    pub next_ts: Option<f64>,
    pub every_s: Option<f64>,
    pub checks: i64,
    pub broken_runs: i64,
    pub last_ts: Option<f64>,
    pub rung: i64,
    pub cleared_ts: Option<f64>,
    pub cleared_by: Option<String>,
    pub outcome: Option<String>,
    pub woken_ts: Option<f64>,
    pub(crate) tracked_probe_wake: bool,
}

/// What [`raise`] records.
#[derive(Debug)]
pub struct NewBlocker<'a> {
    pub slug: &'a str,
    pub kind: BlockerKind,
    pub name: &'a str,
    pub target: Option<&'a str>,
    pub prose: &'a str,
    pub detail: Option<&'a str>,
    pub owner: Option<&'a str>,
    pub raised_by: &'a str,
    pub next_ts: Option<f64>,
    pub every_s: Option<f64>,
}

const COLUMNS: &str = "id, slug, kind, name, target, prose, detail, owner, raised_by, raised_ts, next_ts, every_s, \
                       checks, broken_runs, last_ts, rung, cleared_ts, cleared_by, outcome, woken_ts, tracked_probe_wake";

fn row_of(r: &Row<'_>) -> rusqlite::Result<BlockerRow> {
    let kind: String = r.get(2)?;
    Ok(BlockerRow {
        id: r.get(0)?,
        slug: r.get(1)?,
        kind: BlockerKind::parse(&kind).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                format!("not a blocker kind: {kind}").into(),
            )
        })?,
        name: r.get(3)?,
        target: r.get(4)?,
        prose: r.get(5)?,
        detail: r.get(6)?,
        owner: r.get(7)?,
        raised_by: r.get(8)?,
        raised_ts: r.get(9)?,
        next_ts: r.get(10)?,
        every_s: r.get(11)?,
        checks: r.get(12)?,
        broken_runs: r.get(13)?,
        last_ts: r.get(14)?,
        rung: r.get(15)?,
        cleared_ts: r.get(16)?,
        cleared_by: r.get(17)?,
        outcome: r.get(18)?,
        woken_ts: r.get(19)?,
        tracked_probe_wake: r.get(20)?,
    })
}

pub(crate) const PROVIDER_REFUSAL: &str = "provider-refusal";
pub(crate) const PROVIDER_REFUSAL_PROSE: &str = " ended its turn on a provider refusal (";

/// Provenance of one failed assistant turn, stored as a broken-agent card's internal `target`.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct RefusalTurn<'a> {
    #[serde(borrow)]
    pub session: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    pub entry: std::borrow::Cow<'a, str>,
    pub since: f64,
}

/// The session that actually failed and the earliest time its transcript can prove recovery. Old rows lack a turn
/// identity but name the original session in the supervisor's fixed sentence. An unrecognizable row proves neither.
pub(crate) fn provider_refusal_origin(
    row: &BlockerRow,
) -> Result<Option<(std::borrow::Cow<'_, str>, f64)>, Error> {
    if let Some(target) = row.target.as_deref() {
        let turn: RefusalTurn<'_> = serde_json::from_str(target)?;
        return Ok(Some((turn.session, turn.since)));
    }
    // The full first error line is also stored separately. Ignore markers inside that text, but never guess
    // which marker ends the session name when the header itself has more than one.
    let header = row
        .detail
        .as_deref()
        .and_then(|detail| row.prose.strip_suffix(detail)?.strip_suffix("): "));
    let Some((session, model)) =
        header.and_then(|header| header.split_once(PROVIDER_REFUSAL_PROSE))
    else {
        return Ok(None);
    };
    Ok(
        (!session.is_empty() && !model.contains(PROVIDER_REFUSAL_PROSE))
            .then_some((session.into(), row.raised_ts)),
    )
}

/// Record a refused turn only once, even after its card or ticket is gone. A legacy card can be bound when its exact
/// sentence matches and it was raised no earlier than the turn.
pub(crate) fn raise_provider_refusal(
    db: &Db,
    key: &str,
    slug: &str,
    turn: &RefusalTurn<'_>,
    prose: &str,
    detail: &str,
    now: f64,
) -> Result<(), Error> {
    let target = serde_json::to_string(turn)?;
    let fresh = db.tx(|conn| -> Result<bool, Error> {
        let new_turn = conn.execute(
            "INSERT INTO provider_refusal_turns (workspace, session, entry, occurred_ts) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT DO NOTHING",
            params![key, turn.session.as_ref(), turn.entry.as_ref(), turn.since],
        )?;
        if new_turn == 0 {
            return Ok(false);
        }
        let legacy = conn.execute(
            "UPDATE blockers SET target=?1 WHERE id=(
                SELECT id FROM blockers WHERE workspace=?2 AND slug=?3 AND kind='broken-agent'
                  AND name=?4 AND target IS NULL AND prose=?5 AND raised_ts>=?6
                ORDER BY cleared_ts IS NOT NULL, raised_ts, id LIMIT 1
            )",
            params![target, key, slug, PROVIDER_REFUSAL, prose, turn.since],
        )?;
        if legacy > 0 {
            return Ok(false);
        }
        insert(
            conn,
            key,
            &NewBlocker {
                slug,
                kind: BlockerKind::BrokenAgent,
                name: PROVIDER_REFUSAL,
                target: Some(&target),
                prose,
                detail: Some(detail),
                owner: None,
                raised_by: "overlord",
                next_ts: None,
                every_s: None,
            },
            now,
        )?;
        Ok(true)
    })?;
    if fresh {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

/// Raise a card. Idempotent on an open `(slug, kind, name, target)`: the open card's id comes back with `false`.
pub fn raise(db: &Db, key: &str, b: &NewBlocker<'_>, now: f64) -> Result<(i64, bool), Error> {
    raise_checked(db, key, b, None, now)
}

/// A declaration with asynchronous preflight cannot persist for a closed or reassigned ticket.
pub(crate) fn raise_for_generation(
    db: &Db,
    key: &str,
    b: &NewBlocker<'_>,
    generation: &WaitGeneration,
    now: f64,
) -> Result<(i64, bool), Error> {
    raise_checked(db, key, b, Some(generation), now)
}

fn raise_checked(
    db: &Db,
    key: &str,
    b: &NewBlocker<'_>,
    generation: Option<&WaitGeneration>,
    now: f64,
) -> Result<(i64, bool), Error> {
    let (id, fresh, promoted) = db.atomically(|| -> Result<(i64, bool, bool), Error> {
        let conn = db.conn();
        if let Some(expected) = generation
            && wait_generation(db, key, b.slug)?.as_ref() != Some(expected)
        {
            return Err(Error::refused("ticket assignment changed before its wait was recorded"));
        }
        let open: Option<i64> = conn
            .query_row(
                "SELECT id FROM blockers WHERE workspace=?1 AND slug=?2 AND kind=?3 AND name=?4 AND target IS ?5
                 AND cleared_ts IS NULL",
                params![key, b.slug, b.kind.as_str(), b.name, b.target],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = open {
            // An explicit PR wait follows the PR; don't silently reuse an automatic card pinned to its old head.
            let promoted = b.kind == BlockerKind::Wait && b.name == "pr-checks-done"
                && b.raised_by != crate::notice::OVERLORD
                && conn.execute(
                    "UPDATE blockers SET prose=?1, detail=?2, owner=?3, raised_by=?4
                      WHERE workspace=?5 AND id=?6 AND raised_by='overlord' AND detail IS NOT NULL",
                    params![b.prose, b.detail, b.owner, b.raised_by, key, id],
                )? > 0;
            return Ok((id, false, promoted));
        }
        if matches!(b.kind, BlockerKind::Wait | BlockerKind::Parked)
            && b.name == crate::conditions::watch::TICKET_CLOSED_CARD
            && let Some(target) = crate::conditions::watch::ticket_closed_target(b.target)
        {
            super::task_deps::check_watched_ticket(conn, key, b.slug, &target)?;
        }
        Ok((insert(conn, key, b, now)?, true, false))
    })?;
    if fresh || promoted {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok((id, fresh))
}

fn insert(
    conn: &rusqlite::Connection,
    key: &str,
    b: &NewBlocker<'_>,
    now: f64,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO blockers (workspace, slug, kind, name, target, prose, detail, owner, raised_by, raised_ts,
                               next_ts, every_s, tracked_probe_wake)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
            ?3 IN ('wait','parked') AND ?4 LIKE 'probe:%' AND EXISTS (
                SELECT 1 FROM sessions WHERE workspace=?1 AND main=1 AND name IN (?8,?9)))",
        params![
            key,
            b.slug,
            b.kind.as_str(),
            b.name,
            b.target,
            b.prose,
            b.detail,
            b.owner,
            b.raised_by,
            now,
            b.next_ts,
            b.every_s
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// The next `B<n>`, taken from the `blockers` id sequence for a row of another table (a task link): AUTOINCREMENT hands
/// a new card max(seq, max(id)) + 1, so the number is never a card's. Call it inside the write transaction.
pub fn next_card_id(conn: &rusqlite::Connection) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO sqlite_sequence (name, seq) SELECT 'blockers', 0
         WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'blockers')",
        [],
    )?;
    conn.query_row(
        "UPDATE sqlite_sequence SET seq = max(seq, (SELECT ifnull(max(id), 0) FROM blockers)) + 1
         WHERE name = 'blockers' RETURNING seq",
        [],
        |r| r.get(0),
    )
}

/// End an open card: who ended it and how. False when it was not open.
pub fn clear(
    db: &Db,
    key: &str,
    id: i64,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<bool, Error> {
    let n = db.tx(|conn| clear_on(conn, key, id, by, outcome, now))?;
    if n > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(n > 0)
}

/// The exact open assignment an evaluator started from, including a ticket with no holder.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WaitGeneration {
    incarnation: i64,
    epoch: i64,
}

pub(crate) fn wait_generation(
    db: &Db,
    key: &str,
    slug: &str,
) -> Result<Option<WaitGeneration>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT a.incarnation, a.epoch FROM subjects s JOIN ticket_assignments a USING (workspace, slug)
               WHERE s.workspace=?1 AND s.slug=?2 AND s.closed_ts IS NULL",
            (key, slug),
            |r| {
                Ok(WaitGeneration {
                    incarnation: r.get(0)?,
                    epoch: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// End a card within the caller's transaction; the caller publishes after committing.
pub(crate) fn clear_on(
    conn: &rusqlite::Connection,
    key: &str,
    id: i64,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<usize, rusqlite::Error> {
    conn.execute(
        "UPDATE blockers SET cleared_ts=?3, cleared_by=?4, outcome=?5,
             managed_clear_epoch=CASE WHEN tracked_probe_wake THEN (
                SELECT epoch FROM ticket_assignments a WHERE a.workspace=?1 AND a.slug=blockers.slug) END
         WHERE workspace=?1 AND id=?2 AND cleared_ts IS NULL",
        params![key, id, now, by, outcome],
    )
}

/// One card, open or ended.
pub fn get(db: &Db, key: &str, id: i64) -> Result<Option<BlockerRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM blockers WHERE workspace=? AND id=?"),
            params![key, id],
            row_of,
        )
        .optional()?)
}

fn open(db: &Db, filter: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<BlockerRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM blockers WHERE workspace=?1 AND cleared_ts IS NULL {filter} ORDER BY raised_ts, id"
    ))?;
    Ok(stmt
        .query_map(args, row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The open cards of one task, oldest first.
pub fn open_of(db: &Db, key: &str, slug: &str) -> Result<Vec<BlockerRow>, Error> {
    open(db, "AND slug=?2", &[&key, &slug])
}

/// Every open card of the workspace, oldest first.
pub fn open_all(db: &Db, key: &str) -> Result<Vec<BlockerRow>, Error> {
    open(db, "", &[&key])
}

pub(crate) fn open_named_waits(db: &Db, key: &str, name: &str) -> Result<Vec<BlockerRow>, Error> {
    open(db, "AND kind='wait' AND name=?2", &[&key, &name])
}

/// Run one UPDATE; publish only when it changed a row.
fn update(db: &Db, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<(), Error> {
    if db.tx(|conn| conn.execute(sql, args))? > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

/// A probe ran: when it runs next, its totals and its last output.
#[allow(clippy::too_many_arguments)]
pub fn record_probe_run(
    db: &Db,
    key: &str,
    id: i64,
    next_ts: f64,
    checks: i64,
    broken_runs: i64,
    detail: Option<&str>,
    now: f64,
) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET next_ts=?3, checks=?4, broken_runs=?5, detail=?6, last_ts=?7
         WHERE workspace=?1 AND id=?2",
        &[&key, &id, &next_ts, &checks, &broken_runs, &detail, &now],
    )
}

/// Record one engine evaluation of an open built-in wait card: bump its `checks` count, stamp `last_ts`, and record
/// when the engine will look again (`next_ts`, `None` for cards checked on every round). Never publishes
/// `BlockerMoved`: a check that kept the card open is not a state transition, and publishing it would re-trigger the
/// `blockers` pass in a loop.
pub fn record_check(
    db: &Db,
    key: &str,
    id: i64,
    checks: i64,
    next_ts: Option<f64>,
    now: f64,
) -> Result<(), Error> {
    db.tx(|conn| {
        conn.execute(
            "UPDATE blockers SET checks=?3, next_ts=?4, last_ts=?5
             WHERE workspace=?1 AND id=?2 AND cleared_ts IS NULL",
            params![key, id, checks, next_ts, now],
        )
    })?;
    Ok(())
}

/// When to look at the card again; none stops the looking.
pub fn set_next(db: &Db, key: &str, id: i64, next_ts: Option<f64>) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET next_ts=?3 WHERE workspace=?1 AND id=?2",
        &[&key, &id, &next_ts],
    )
}

/// The broken-agent ladder step the card reached.
pub fn set_rung(db: &Db, key: &str, id: i64, rung: i64) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET rung=?3 WHERE workspace=?1 AND id=?2",
        &[&key, &id, &rung],
    )
}

/// An open card's sentence and detail, as what it waits on changed; the panel is told only when they did.
pub fn set_text(
    db: &Db,
    key: &str,
    id: i64,
    prose: &str,
    detail: Option<&str>,
) -> Result<(), Error> {
    let n = db.tx(|conn| {
        conn.execute(
            "UPDATE blockers SET prose=?3, detail=?4
             WHERE workspace=?1 AND id=?2 AND cleared_ts IS NULL AND (prose IS NOT ?3 OR detail IS NOT ?4)",
            params![key, id, prose, detail],
        )
    })?;
    if n > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

/// The holder was told the card ended. A no-op on an open card.
pub fn mark_woken(db: &Db, key: &str, id: i64, now: f64) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET woken_ts=?3 WHERE workspace=?1 AND id=?2 AND cleared_ts IS NOT NULL",
        &[&key, &id, &now],
    )
}

/// The cards a one-time step cleared with `by` as their `cleared_by` (a data migration) that no pass has woken yet: the
/// engine tells each holder once, then marks it woken. A migration cannot reach a session itself.
pub fn cleared_by_unwoken(db: &Db, key: &str, by: &str) -> Result<Vec<BlockerRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM blockers
         WHERE workspace=?1 AND cleared_by=?2 AND cleared_ts IS NOT NULL AND woken_ts IS NULL ORDER BY id"
    ))?;
    Ok(stmt
        .query_map(params![key, by], row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Where a custom condition stands with its review: only an `accepted` one runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeState {
    Pending,
    Accepted,
    Rejected,
}

impl ProbeState {
    pub fn as_str(self) -> &'static str {
        match self {
            ProbeState::Pending => "pending",
            ProbeState::Accepted => "accepted",
            ProbeState::Rejected => "rejected",
        }
    }

    fn parse(s: &str) -> ProbeState {
        match s {
            "accepted" => ProbeState::Accepted,
            "rejected" => ProbeState::Rejected,
            _ => ProbeState::Pending,
        }
    }
}

/// What a stored probe's script is for: a close condition cards watch, or a lens's refresh (its stdout is the
/// item's HTML). Both are reviewed alike before they run; only a condition is named by a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbePurpose {
    Condition,
    Lens,
}

impl ProbePurpose {
    pub fn as_str(self) -> &'static str {
        match self {
            ProbePurpose::Condition => "condition",
            ProbePurpose::Lens => "lens",
        }
    }

    fn parse(s: &str) -> ProbePurpose {
        if s == "lens" {
            ProbePurpose::Lens
        } else {
            ProbePurpose::Condition
        }
    }
}

/// A stored custom condition, or a lens's refresh script ([`ProbePurpose`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeRow {
    pub name: String,
    pub purpose: ProbePurpose,
    pub title: String,
    pub description: String,
    pub script: String,
    /// The names of the arguments a card gives it; the script reads each as `COND_<NAME>`.
    pub params: Vec<String>,
    pub state: ProbeState,
    /// Why the reviewer rejected it.
    pub reasons: Option<String>,
    pub created_by: String,
}

/// A custom condition a session proposes.
#[derive(Debug, Clone, Copy)]
pub struct NewProbe<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub description: &'a str,
    pub script: &'a str,
    pub params: &'a [String],
}

/// Store a proposed probe as `pending`. The same name with the same script is a no-op; the same name with another
/// script is refused, naming what the stored one is for.
pub fn put_probe(db: &Db, key: &str, new: &NewProbe<'_>, by: &str, now: f64) -> Result<(), Error> {
    let params_json = serde_json::to_string(new.params)
        .map_err(|e| Error::refused(format!("probe params are not storable: {e}")))?;
    // Read and insert in one write transaction: two agents storing the same name cannot both see none.
    db.tx(|conn| -> Result<(), Error> {
        if let Some(stored) = probe(db, key, new.name)? {
            if stored.script == new.script {
                return Ok(());
            }
            return Err(Error::refused(format!(
                "a condition named {} exists (\"{}\") with another script: use it by that name without --script, or pick a different name",
                new.name, stored.description
            )));
        }
        conn.execute(
            "INSERT INTO probes (workspace, name, title, description, script, params, state, created_by, created_ts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?8)",
            params![key, new.name, new.title, new.description, new.script, params_json, by, now],
        )?;
        Ok(())
    })
}

const PROBE_COLUMNS: &str =
    "name, title, description, script, params, state, reasons, created_by, purpose";

fn probe_of(r: &Row<'_>) -> rusqlite::Result<ProbeRow> {
    let params: String = r.get(4)?;
    let state: String = r.get(5)?;
    let purpose: String = r.get(8)?;
    Ok(ProbeRow {
        name: r.get(0)?,
        purpose: ProbePurpose::parse(&purpose),
        title: r.get(1)?,
        description: r.get(2)?,
        script: r.get(3)?,
        params: serde_json::from_str(&params).unwrap_or_default(),
        state: ProbeState::parse(&state),
        reasons: r.get(6)?,
        created_by: r.get(7)?,
    })
}

/// The probe named `name`.
pub fn probe(db: &Db, key: &str, name: &str) -> Result<Option<ProbeRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {PROBE_COLUMNS} FROM probes WHERE workspace=? AND name=?"),
            params![key, name],
            probe_of,
        )
        .optional()?)
}

/// Every probe still awaiting its review, oldest first.
pub fn pending_probes(db: &Db, key: &str) -> Result<Vec<ProbeRow>, Error> {
    let conn = db.conn();
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROBE_COLUMNS} FROM probes WHERE workspace=? AND state='pending' ORDER BY created_ts, name"
    ))?;
    let rows = stmt.query_map(params![key], probe_of)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The `pending` probes the main session has not been asked to review yet, oldest first.
pub fn unasked_probes(db: &Db, key: &str) -> Result<Vec<ProbeRow>, Error> {
    let conn = db.conn();
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROBE_COLUMNS} FROM probes WHERE workspace=? AND state='pending' AND asked_ts IS NULL
         ORDER BY created_ts, name"
    ))?;
    let rows = stmt.query_map(params![key], probe_of)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Record that the main session was asked to review probe `name`, so it is asked once.
pub fn mark_probe_asked(db: &Db, key: &str, name: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE probes SET asked_ts=?3 WHERE workspace=?1 AND name=?2",
        params![key, name, now],
    )?;
    Ok(())
}

/// Store a lens's refresh script as probe `name` (purpose `lens`): a new or changed script is `pending`
/// again, its earlier verdict gone; the same script keeps its verdict. True when it is pending after the call.
pub fn put_lens_probe(
    db: &Db,
    key: &str,
    new: &NewProbe<'_>,
    by: &str,
    now: f64,
) -> Result<bool, Error> {
    let NewProbe {
        name,
        title,
        description,
        script,
        ..
    } = *new;
    db.atomically(|| -> Result<bool, Error> {
        let conn = db.conn();
        if let Some(stored) = probe(db, key, name)?
            && stored.script == script
        {
            conn.execute(
                "UPDATE probes SET title=?3, description=?4 WHERE workspace=?1 AND name=?2",
                params![key, name, title, description],
            )?;
            return Ok(stored.state == ProbeState::Pending);
        }
        conn.execute(
            "INSERT INTO probes (workspace, name, title, description, script, params, state, purpose, created_by, created_ts)
             VALUES (?1, ?2, ?3, ?4, ?5, '[]', 'pending', 'lens', ?6, ?7)
             ON CONFLICT (workspace, name) DO UPDATE SET title=excluded.title, description=excluded.description,
               script=excluded.script, state='pending', reasons=NULL, reviewed_by=NULL, reviewed_ts=NULL, asked_ts=NULL,
               created_by=excluded.created_by, created_ts=excluded.created_ts",
            params![key, name, title, description, script, by, now],
        )?;
        Ok(true)
    })
}

/// Forget probe `name`.
pub fn remove_probe(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM probes WHERE workspace=?1 AND name=?2",
        params![key, name],
    )?;
    Ok(())
}

/// The main session's verdict on a `pending` probe. False when the probe is not pending (already reviewed, or none).
/// Accepting schedules any open wait/parked card watching it that still has `next_ts = NULL` immediately (`next_ts = now`)
/// so the supervisor never sees a runnable probe card with `next_ts = NULL` between acceptance and `settle_reviews`.
pub fn review_probe(
    db: &Db,
    key: &str,
    name: &str,
    accepted: bool,
    reasons: Option<&str>,
    by: &str,
    now: f64,
) -> Result<bool, Error> {
    let state = if accepted { "accepted" } else { "rejected" };
    let changed = db.tx(|conn| -> Result<usize, Error> {
        let changed = conn.execute(
            "UPDATE probes SET state=?3, reasons=?4, reviewed_by=?5, reviewed_ts=?6
             WHERE workspace=?1 AND name=?2 AND state='pending'",
            params![key, name, state, reasons, by, now],
        )?;
        if changed == 1 && accepted {
            let card_name = format!("probe:{name}");
            conn.execute(
                "UPDATE blockers SET next_ts=?3
                 WHERE workspace=?1 AND name=?2 AND kind IN ('wait','parked')
                   AND cleared_ts IS NULL AND next_ts IS NULL",
                params![key, card_name, now],
            )?;
        }
        Ok(changed)
    })?;
    if changed == 1 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(changed == 1)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;

    const KEY: &str = "/test/blockers";
    const T0: f64 = 1_800_000_000.0;

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, created_ts) VALUES (?, 'a', ?)",
                params![KEY, T0],
            )
            .unwrap();
        db
    }

    fn card<'a>(name: &'a str, target: Option<&'a str>) -> NewBlocker<'a> {
        NewBlocker {
            slug: "a",
            kind: BlockerKind::Wait,
            name,
            target,
            prose: "Waits.",
            detail: None,
            owner: None,
            raised_by: "Ada",
            next_ts: None,
            every_s: None,
        }
    }

    fn spec(script: &str) -> NewProbe<'_> {
        NewProbe {
            name: "skill-published",
            title: "Skill published",
            description: "The skill is out.",
            script,
            params: &[],
        }
    }

    #[test]
    fn raising_an_open_card_twice_returns_its_one_id_and_a_other_target_is_another_card() {
        let db = world();
        let (id, fresh) = raise(&db, KEY, &card("pr-checks-done", None), T0).unwrap();
        assert!(fresh);
        assert_eq!(
            raise(&db, KEY, &card("pr-checks-done", None), T0 + 1.0).unwrap(),
            (id, false)
        );
        let (other, fresh) = raise(
            &db,
            KEY,
            &card("pr-checks-done", Some("https://github.com/o/r/pull/1")),
            T0,
        )
        .unwrap();
        assert!(fresh && other != id);
        assert_eq!(open_of(&db, KEY, "a").unwrap().len(), 2);
    }

    #[test]
    fn clearing_records_who_and_how_drops_the_card_from_the_open_ones_and_frees_the_key() {
        let db = world();
        let (id, _) = raise(&db, KEY, &card("pr-checks-done", None), T0).unwrap();
        assert!(clear(&db, KEY, id, "overlord", "passed", T0 + 9.0).unwrap());
        assert!(!clear(&db, KEY, id, "user", "cleared", T0 + 10.0).unwrap());
        let row = get(&db, KEY, id).unwrap().unwrap();
        assert_eq!(
            (
                row.cleared_by.as_deref(),
                row.outcome.as_deref(),
                row.cleared_ts
            ),
            (Some("overlord"), Some("passed"), Some(T0 + 9.0))
        );
        assert_eq!(open_all(&db, KEY).unwrap().len(), 0);
        let (again, fresh) = raise(&db, KEY, &card("pr-checks-done", None), T0 + 20.0).unwrap();
        assert!(fresh && again != id);
    }

    #[test]
    fn a_probe_run_the_rung_and_the_wake_are_kept_on_the_card() {
        let db = world();
        let (id, _) = raise(&db, KEY, &card("probe:skill-published", None), T0).unwrap();
        record_probe_run(&db, KEY, id, T0 + 300.0, 3, 1, Some("not yet"), T0 + 5.0).unwrap();
        set_rung(&db, KEY, id, 2).unwrap();
        set_next(&db, KEY, id, None).unwrap();
        mark_woken(&db, KEY, id, T0 + 6.0).unwrap();
        assert_eq!(
            get(&db, KEY, id).unwrap().unwrap().woken_ts,
            None,
            "an open card is never woken"
        );
        clear(&db, KEY, id, "overlord", "passed", T0 + 6.0).unwrap();
        mark_woken(&db, KEY, id, T0 + 6.0).unwrap();
        let row = get(&db, KEY, id).unwrap().unwrap();
        assert_eq!((row.checks, row.broken_runs, row.rung), (3, 1, 2));
        assert_eq!(
            (row.detail.as_deref(), row.last_ts, row.next_ts),
            (Some("not yet"), Some(T0 + 5.0), None)
        );
        assert_eq!(row.woken_ts, Some(T0 + 6.0));
    }

    #[test]
    fn a_proposed_probe_is_pending_until_one_verdict_and_a_second_verdict_changes_nothing() {
        let db = world();
        put_probe(&db, KEY, &spec("#!/bin/sh\nexit 1"), "Ada", T0).unwrap();
        let stored = probe(&db, KEY, "skill-published").unwrap().unwrap();
        assert_eq!(
            (stored.state, stored.title.as_str()),
            (ProbeState::Pending, "Skill published")
        );
        assert_eq!(pending_probes(&db, KEY).unwrap().len(), 1);
        assert!(
            review_probe(
                &db,
                KEY,
                "skill-published",
                false,
                Some("writes a file"),
                "Rev",
                T0
            )
            .unwrap()
        );
        assert!(!review_probe(&db, KEY, "skill-published", true, None, "Rev", T0 + 1.0).unwrap());
        let stored = probe(&db, KEY, "skill-published").unwrap().unwrap();
        assert_eq!(stored.state, ProbeState::Rejected);
        assert_eq!(stored.reasons.as_deref(), Some("writes a file"));
        assert_eq!(pending_probes(&db, KEY).unwrap().len(), 0);
    }

    #[test]
    fn a_probe_name_takes_its_own_script_again_and_refuses_another() {
        let db = world();
        put_probe(&db, KEY, &spec("#!/bin/sh\nexit 1"), "Ada", T0).unwrap();
        put_probe(&db, KEY, &spec("#!/bin/sh\nexit 1"), "Bo", T0 + 1.0).unwrap();
        let refused = put_probe(&db, KEY, &spec("#!/bin/sh\nexit 0"), "Bo", T0 + 2.0).unwrap_err();
        assert!(
            refused.message().contains("The skill is out."),
            "{}",
            refused.message()
        );
        assert_eq!(
            probe(&db, KEY, "skill-published")
                .unwrap()
                .unwrap()
                .created_by,
            "Ada"
        );
        assert!(probe(&db, KEY, "nope").unwrap().is_none());
    }
}
