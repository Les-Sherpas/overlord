//! The tickets weighed against what is observed,
//! without ever writing them. Each pass records every live session's newest activity on its row and its pane read (the
//! pane-gone debounce), nudges a session idle on the ticket it holds once, and keeps one `subject_alerts` row per fact
//! that needs the main session: a stall, a released wait its session never moved on, a session that never started its ticket.
//! A row opens when its fact holds and the same pass clears it, naming why, once the fact is gone; the alert pass
//! (`swarm::alerts`) tells the main session. An idle session holding a ticket it never started is the idle nudge's
//! business (`swarm::idle`), not this pass's. A ticket whose pull requests all merged is still its session's to close:
//! idle on it, its session is nudged and stalls as on any other. A session whose agent the session host stopped
//! restarting (it died at start too often in a row) is told to the main session once, from the same pane reads.
//!
//! Light model mapping (no state, claim, `live` column, PR state or coordinator):
//! - TS's claim is [`started_sql`]: the ticket has a fact of its session's work (a pull request, a wait, a
//!   live merge slot) or its session has been active since it was opened. TS's assignment time is the
//!   ticket's `created_ts`.
//! - A ticket is held (TS `owned`) when it is its session's head (the oldest open one, `store::capacity`) and started,
//!   or when its session's current turn is on it (`turns_on`); a held ticket is what the nudge and the stall weigh.
//! - Dropped with the state machine: `setLive`, `claimByTurn`, the contradictions (`blocked-active`, `done-open-pr`,
//!   `ask-unanswered`, `queued-ready`) and their PR re-read, and `pruneQueue` (no queue table).

use crate::swarm::said::said;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::json::js_trim;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::Swarm;
use super::alerts::{Fact, SubjectAlertKind, open_alert_sql, record_alert};
use super::snapshot::pane_own;
use crate::config::stored::{
    NO_TURN_RED_SECONDS, NO_TURN_RED_SETTING, NO_TURN_SECONDS, NO_TURN_SETTING, STALL_HELD_SECONDS,
    STALL_HELD_SETTING, TICKET_NUDGE_SECONDS, TICKET_NUDGE_SETTING, WAIT_STALL_SECONDS,
    WAIT_STALL_SETTING,
};
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::notice::{Notice, OVERLORD, tell, tell_main};
use crate::session_files::entry::{newest_turn, newest_worktree};
use crate::session_host::{PROGRAM, SessionPane};
use crate::store::sessions::{record_pane_read, set_last_activity};
use crate::store::stored::stored_seconds;
use crate::store::tickets::{HEAD_TICKET_SQL, HELD_OPEN_TICKET_SQL};
use crate::store::workspaces::workspace_keys;
use crate::vocab::{Say, StateKind, TermId, Vocabulary, state_word, vocabulary, word};

/// The five clocks this pass weighs a ticket against, read from the workspace once per pass
/// (`supervisor.stall.held-ticket-seconds`, `supervisor.wait-stall-seconds`, `supervisor.ticket-nudge-seconds`,
/// `supervisor.no-turn-seconds`, `supervisor.no-turn-red-seconds`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clocks {
    /// How long a held ticket may go without any activity (a session write, a commit on its branch, its session
    /// working) before it is a stall. Longer than overlord's CI wait.
    pub(crate) stall: f64,
    /// How long a declared wait may stay open before the ticket is a stall again.
    pub(crate) wait_stall: f64,
    /// The session's own rung before any alert: idle this long on a held ticket, it is mailed its thread once.
    pub(crate) nudge: f64,
    /// A ticket opened this long with nothing from its session since is `assigned-no-turn`.
    pub(crate) no_turn: f64,
    /// The same ticket turns red at this age.
    pub(crate) no_turn_red: f64,
}

impl Clocks {
    /// The workspace's five values, each falling back to its code default.
    pub(crate) fn read(db: &Db, key: &str) -> Result<Clocks, Error> {
        Ok(Clocks {
            stall: stored_seconds(db, key, STALL_HELD_SETTING, STALL_HELD_SECONDS)?,
            wait_stall: stored_seconds(db, key, WAIT_STALL_SETTING, WAIT_STALL_SECONDS)?,
            nudge: stored_seconds(db, key, TICKET_NUDGE_SETTING, TICKET_NUDGE_SECONDS)?,
            no_turn: stored_seconds(db, key, NO_TURN_SETTING, NO_TURN_SECONDS)?,
            no_turn_red: stored_seconds(db, key, NO_TURN_RED_SETTING, NO_TURN_RED_SECONDS)?,
        })
    }
}

/// Whether the ticket `s` (an unaliased-to-`s` `subjects` row) was started: a fact of its session's work on record, or
/// its session active since it was opened. TS's claim (`claimed_ts`) and `OWNED_SQL`, which the light row has not.
pub fn started_sql() -> String {
    format!(
        "(EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND p.pr IS NOT NULL)
  OR EXISTS (SELECT 1 FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug AND w.session=s.session)
  OR {live_slot}
  OR EXISTS (SELECT 1 FROM sessions a WHERE a.workspace=s.workspace AND a.name=s.session
             AND a.last_activity_ts >= s.created_ts))",
        live_slot = crate::merge::slots::ticket_live_slot_sql()
    )
}

/// What overlord can see of a session right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Live {
    Working,
    Idle,
    Gone,
}

impl Live {
    const fn as_str(self) -> &'static str {
        match self {
            Live::Working => "working",
            Live::Idle => "idle",
            Live::Gone => "gone",
        }
    }
}

/// Its own agent running and busy, running and quiet, or gone.
fn live_of(pane: Option<&SessionPane>, home: Option<&str>) -> Live {
    match pane {
        Some(p) if p.session.as_deref() == Some(PROGRAM) && pane_own(Some(p), home) => {
            if p.status.as_deref() == Some("working") {
                Live::Working
            } else {
                Live::Idle
            }
        }
        _ => Live::Gone,
    }
}

/// A dated fact and what it was.
#[derive(Debug, Clone, PartialEq)]
struct Dated {
    ts: f64,
    by: String,
}

/// The newest of the dated facts; none when none has a date.
fn newest(facts: &[(Option<f64>, &str)]) -> Option<Dated> {
    let mut best: Option<Dated> = None;
    for (ts, by) in facts {
        if let Some(ts) = ts
            && best.as_ref().is_none_or(|b| *ts > b.ts)
        {
            best = Some(Dated {
                ts: *ts,
                by: (*by).to_owned(),
            });
        }
    }
    best
}

/// What overlord sees of one session this pass.
#[derive(Debug, Clone)]
struct SessionView {
    pane_id: Option<String>,
    live: Live,
    /// Its newest session write, or the session host reporting it working: now.
    active: Option<Dated>,
    session: Option<String>,
    /// Its pane reads gone, but not yet for `GONE_SECONDS`: its tickets are left as they are this pass.
    settling: bool,
}

/// A file's mtime, epoch seconds; none when it is not there.
fn mtime_of(path: &str) -> Option<f64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_secs_f64())
}

/// What one pass reads of the workspace's sessions: each live worker's view, and each session the session host
/// stopped restarting.
#[derive(Debug, Default)]
struct SessionReads {
    views: HashMap<String, SessionView>,
    failed: Vec<FailedSession>,
}

/// Each live worker of the workspace, its pane read once. Every live session's activity, standing roles' and the main
/// session's too, is recorded on its row, and every one the session host stopped restarting is listed; only workers
/// hold tickets, so only they get a view and the pane-gone debounce.
async fn session_views(s: &Swarm, key: &str, now: f64) -> Result<SessionReads, Error> {
    type SessionRow = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<f64>,
        bool,
        bool,
    );
    let rows: Vec<SessionRow> = {
        let db = s.db();
        let mut stmt = db.conn().prepare(
            "SELECT name, pane, session_file, home, last_activity_ts, profile IS 'worker', main IS 1 FROM sessions
              WHERE workspace=? AND retired_ts IS NULL",
        )?;
        stmt.query_map([key], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut reads = SessionReads::default();
    for (name, pane_id, session, home, last_activity, worker, main) in rows {
        let pane = match pane_id.as_deref().filter(|p| !p.is_empty()) {
            Some(pane) => s.host.status(pane).await.ok().flatten(),
            None => None,
        };
        if let Some(why) = pane.as_ref().and_then(|p| p.failed.clone()) {
            reads.failed.push(FailedSession {
                workspace: key.to_owned(),
                session: name.clone(),
                main,
                why,
            });
        }
        let live = live_of(pane.as_ref(), home.as_deref());
        let turn = session.as_deref().and_then(|file| {
            newest(&[
                (newest_turn(Path::new(file)).map(|t| t.ts), "turn"),
                (mtime_of(file), "turn"),
            ])
        });
        let active = newest(&[
            (turn.map(|t| t.ts), "turn"),
            ((live == Live::Working).then_some(now), "working"),
        ]);
        let db = s.db();
        if let Some(active) = &active
            && active.ts > last_activity.unwrap_or(0.0)
        {
            set_last_activity(&db, key, &name, active.ts)?;
        }
        if !worker {
            continue;
        }
        // Only a pane the session host does not answer for at all is debounced: that is what its restart looks like.
        let gone = record_pane_read(&db, key, &name, pane.is_none(), now)?;
        reads.views.insert(
            name,
            SessionView {
                pane_id,
                live,
                active,
                session,
                settling: pane.is_none() && !gone,
            },
        );
    }
    Ok(reads)
}

/// One ticket as the pass weighs it.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one SQL row's facts, read once"
)]
struct Row {
    slug: String,
    title: String,
    session: Option<String>,
    created_ts: f64,
    worktree: Option<String>,
    closed: bool,
    started: bool,
    /// The session declared a wait whose facts do not all hold yet: no nudge, no stall.
    waiting: bool,
    /// When the current wait was released; the idle clock never starts before it.
    wait_released_ts: Option<f64>,
    /// When the open wait was declared; its ceiling is `WAIT_STALL_SECONDS`.
    wait_since: Option<f64>,
    /// The oldest open ticket of its agent: the one it runs.
    head: bool,
    /// Its merge slot is ready or called: its review, its call and its land are others' work, and a slot that stops
    /// moving is the supervisor's stuck rule's (`supervisor::tickets`), so an idle session here is no stall.
    in_merge: bool,
}

impl Row {
    /// The pass claims it: open, given to a session, and either that session's started head ticket or the one its
    /// turn is on.
    fn held(&self, turn_here: bool) -> bool {
        !self.closed && self.session.is_some() && ((self.head && self.started) || turn_here)
    }

    /// What clears the stall of a ticket the pass does not claim.
    fn unheld_by(&self) -> &'static str {
        if self.closed {
            "closed"
        } else if self.session.is_none() {
            "unassigned"
        } else {
            "queued"
        }
    }
}

/// The tickets this pass weighs: every open one with a session, and any with an alert still open (to clear it).
fn tickets_of(db: &Db, key: &str) -> Result<Vec<Row>, Error> {
    let sql = format!(
        "SELECT s.slug, s.title, s.session, s.created_ts, s.worktree,
           s.closed_ts IS NOT NULL, {started},
           EXISTS (SELECT 1 FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug AND w.session=s.session
                   AND w.released_ts IS NULL),
           (SELECT MAX(w.released_ts) FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug
                   AND w.session=s.session),
           (SELECT MIN(w.declared_ts) FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug
                   AND w.session=s.session AND w.released_ts IS NULL),
           {HELD_OPEN_TICKET_SQL} AND {HEAD_TICKET_SQL},
           {called_or_ready_slot}
         FROM subjects s
        WHERE s.workspace=? AND (({HELD_OPEN_TICKET_SQL}) OR {})
        ORDER BY s.slug",
        open_alert_sql(),
        started = started_sql(),
        called_or_ready_slot = crate::merge::slots::ticket_called_or_ready_slot_sql(),
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = stmt
        .query_map([key], |r| {
            Ok(Row {
                slug: r.get(0)?,
                title: r.get(1)?,
                session: r.get(2)?,
                created_ts: r.get(3)?,
                worktree: r.get(4)?,
                closed: r.get(5)?,
                started: r.get(6)?,
                waiting: r.get(7)?,
                wait_released_ts: r.get(8)?,
                wait_since: r.get(9)?,
                head: r.get(10)?,
                in_merge: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The ticket each session in a turn is working on: the open one whose worktree its session's newest tool call names,
/// started or not, else its head when started. A session between turns has none.
fn turns_on(rows: &[Row], views: &HashMap<String, SessionView>) -> HashMap<String, String> {
    let mut on = HashMap::new();
    for (name, view) in views {
        let open: Vec<&Row> = rows
            .iter()
            .filter(|r| !r.closed && r.session.as_deref() == Some(name.as_str()))
            .collect();
        if view.live != Live::Working || open.is_empty() {
            continue;
        }
        let worktrees: Vec<String> = open.iter().filter_map(|r| r.worktree.clone()).collect();
        let dir = view
            .session
            .as_deref()
            .and_then(|file| newest_worktree(Path::new(file), &worktrees));
        let turn = open
            .iter()
            .find(|r| dir.is_some() && r.worktree == dir)
            .or_else(|| open.iter().find(|r| r.head && r.started));
        if let Some(turn) = turn {
            on.insert(name.clone(), turn.slug.clone());
        }
    }
    on
}

/// The newest commit's time on the worktree's branch; none without a worktree, or when git cannot say.
async fn commit_ts(exec: &dyn Exec, worktree: Option<&str>) -> Option<f64> {
    let worktree = worktree?;
    let out = exec
        .run_async(&Call::new([
            "git",
            "-C",
            worktree,
            "log",
            "-1",
            "--format=%ct",
        ]))
        .await;
    let ts: f64 = js_trim(&out.out).parse().ok()?;
    (out.code == 0 && ts.is_finite() && ts > 0.0).then_some(ts)
}

/// A wait buys silence, not forever: past its ceiling the ticket is a stall the main session hears of.
fn held_stall(ticket: &Row, session: &str, now: f64, clocks: Clocks) -> Option<Fact> {
    let since = ticket.wait_since.filter(|_| ticket.waiting)?;
    (now - since >= clocks.wait_stall).then(|| Fact {
        detail: said!(
            "{session}'s wait has been open since {since}",
            session = session,
            since = iso(Some(since)).unwrap_or_default()
        )
        .en(),
        since,
    })
}

/// One held ticket's facts this pass: its stall, or what ended it, and whether its session was nudged.
struct StallClaim {
    stall: Option<Fact>,
    by: String,
    nudged: bool,
}

/// The pass's inputs over one workspace.
struct Ctx<'a> {
    s: &'a Swarm,
    key: &'a str,
    now: f64,
    exec: &'a dyn Exec,
    v: Vocabulary,
    /// The workspace's five stall-and-nudge clocks, read once per pass.
    clocks: Clocks,
}

fn forget_watch(db: &Db, key: &str, session: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM idle_watches WHERE workspace=? AND session=? AND slug=?",
        [key, session, slug],
    )?;
    Ok(())
}

/// An idle session is nudged once past its nudge clock; activity under it forgets the watch. Whether it nudged.
async fn maybe_nudge(
    c: &Ctx<'_>,
    ticket: &Row,
    session: &str,
    idle: f64,
    since: f64,
) -> Result<bool, Error> {
    let nudged = {
        let db = c.s.db();
        let nudged: Option<Option<f64>> = db
            .conn()
            .query_row(
                "SELECT nudged_ts FROM idle_watches WHERE workspace=? AND session=? AND slug=?",
                [c.key, session, ticket.slug.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        if idle < c.clocks.nudge {
            forget_watch(&db, c.key, session, &ticket.slug)?;
            return Ok(false);
        }
        nudged.flatten()
    };
    if nudged.is_some() {
        return Ok(false);
    }
    let body = format!(
        "You are {} with this {} {}: continue it. Message the main session only with a `QUESTION:` or `BLOCKED:` \
         line (brief rule `ask`).",
        state_word(&c.v, StateKind::Live, "idle", None),
        word(&c.v, TermId::Ticket, Say::ONE),
        state_word(&c.v, StateKind::Ticket, "assigned", None)
    );
    let notice = Notice {
        tag: &ticket.slug,
        subject: if ticket.title.is_empty() {
            &ticket.slug
        } else {
            &ticket.title
        },
        from: OVERLORD,
        body: &body,
    };
    if let Err(e) = tell(c.s.notify.as_ref(), session, &notice).await {
        tracing::info!(
            "reconcile: {} {}: {session} not nudged, tried again next pass: {}",
            c.key,
            ticket.slug,
            e.message()
        );
        return Ok(false);
    }
    c.s.db().conn().execute(
        "INSERT INTO idle_watches (workspace, session, slug, nudged_ts) VALUES (?,?,?,?)
         ON CONFLICT(workspace, session, slug) DO UPDATE SET nudged_ts=excluded.nudged_ts",
        rusqlite::params![c.key, session, ticket.slug, c.now],
    )?;
    tracing::info!(
        "reconcile: {} {}: nudged {session}, idle since {}",
        c.key,
        ticket.slug,
        iso(Some(since)).unwrap_or_default()
    );
    Ok(true)
}

/// A held ticket: a working session or one waiting (a wait) clears the idle episode; an idle one is nudged once at
/// its nudge clock, and past its stall clock without any
/// activity it is a stall. A turn on another of its tickets (`turn_here` false) reads idle here: busy, so neither
/// nudged nor stalled by the work.
async fn claim(
    c: &Ctx<'_>,
    ticket: &Row,
    session: &str,
    view: Option<&SessionView>,
    commit: Option<f64>,
) -> Result<StallClaim, Error> {
    let active = view.and_then(|v| v.active.as_ref());
    let last = newest(&[
        (Some(ticket.created_ts), "claim"),
        (
            active.map(|a| a.ts),
            active.map_or("turn", |a| a.by.as_str()),
        ),
        (commit, "commit"),
        (ticket.wait_released_ts, "wait"),
    ])
    .unwrap_or(Dated {
        ts: ticket.created_ts,
        by: "claim".to_owned(),
    });
    let live = view.map_or(Live::Gone, |v| v.live);
    if live == Live::Working || ticket.waiting {
        forget_watch(&c.s.db(), c.key, session, &ticket.slug)?;
        let by = if ticket.waiting { "wait" } else { "working" };
        return Ok(StallClaim {
            stall: held_stall(ticket, session, c.now, c.clocks),
            by: by.to_owned(),
            nudged: false,
        });
    }
    if ticket.in_merge {
        forget_watch(&c.s.db(), c.key, session, &ticket.slug)?;
        return Ok(StallClaim {
            stall: None,
            by: "merge slot".to_owned(),
            nudged: false,
        });
    }
    let idle = c.now - last.ts;
    let nudged = live != Live::Gone && maybe_nudge(c, ticket, session, idle, last.ts).await?;
    let stall = (idle >= c.clocks.stall).then(|| Fact {
        detail: said!(
            "{session} {state} since {since}",
            session = session,
            state = state_word(&c.v, StateKind::Live, live.as_str(), None),
            since = iso(Some(last.ts)).unwrap_or_default()
        )
        .en(),
        since: last.ts,
    });
    Ok(StallClaim {
        stall,
        by: last.by,
        nudged,
    })
}

/// A wait overlord released and its mail should have woken, but the session sits idle and took no turn since.
fn wait_released(
    ticket: &Row,
    held: bool,
    view: Option<&SessionView>,
    now: f64,
    clocks: Clocks,
) -> Option<Fact> {
    let session = ticket.session.as_deref()?;
    let released = ticket.wait_released_ts?;
    let view = view?;
    if ticket.closed
        || !held
        || view.live != Live::Idle
        || view.active.as_ref().map_or(0.0, |a| a.ts) >= released
        || now - released < clocks.nudge
    {
        return None;
    }
    Some(Fact {
        detail: said!(
            "{session} idle since its wait was released at {released}",
            session = session,
            released = iso(Some(released)).unwrap_or_default()
        )
        .en(),
        since: released,
    })
}

/// A ticket its session did nothing on since it was opened: its agent never started, died at launch, or never gets
/// mail. Warn at the no-turn clock, red at the no-turn-red one; its start ends it.
struct NoTurn {
    warn: Option<Fact>,
    red: Option<Fact>,
    by: String,
}

fn no_turn(ticket: &Row, view: Option<&SessionView>, now: f64, clocks: Clocks) -> NoTurn {
    let quiet = |by: &str| NoTurn {
        warn: None,
        red: None,
        by: by.to_owned(),
    };
    if ticket.closed {
        return quiet("closed");
    }
    if ticket.session.is_none() {
        return quiet("unassigned");
    }
    if ticket.started {
        return quiet("started");
    }
    let silent = now - ticket.created_ts;
    if silent < clocks.no_turn {
        return quiet("assignment");
    }
    let last = view.and_then(|v| v.active.as_ref()).map_or_else(
        || said!("no turn on record"),
        |a| said!("last turn {at}", at = iso(Some(a.ts)).unwrap_or_default()),
    );
    let fact = Fact {
        detail: said!(
            "assigned {assigned}; pane {pane} {live}; {last}",
            assigned = iso(Some(ticket.created_ts)).unwrap_or_default(),
            pane = view.and_then(|v| v.pane_id.as_deref()).unwrap_or("none"),
            live = view.map_or(Live::Gone, |v| v.live).as_str()
        )
        .parts("last", vec![last])
        .en(),
        since: ticket.created_ts,
    };
    if silent >= clocks.no_turn_red {
        NoTurn {
            warn: None,
            red: Some(fact),
            by: "red".to_owned(),
        }
    } else {
        NoTurn {
            warn: Some(fact),
            red: None,
            by: "warn".to_owned(),
        }
    }
}

/// A session whose agent the session host stopped restarting, as one pass read it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FailedSession {
    pub workspace: String,
    pub session: String,
    /// It is its workspace's main session, which cannot take a notice of its own failure.
    pub main: bool,
    /// The session host's reason (`SessionStatus::failed`).
    pub why: String,
}

/// What a pass did, as `slug` or `slug:kind` lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcileOutcome {
    /// The held tickets weighed this pass.
    pub live: Vec<String>,
    /// The tickets whose session was nudged this pass, once per idle episode.
    pub nudged: Vec<String>,
    /// `slug:kind` of each alert opened this pass.
    pub opened: Vec<String>,
    /// `slug:kind` of each alert cleared this pass.
    pub cleared: Vec<String>,
    /// Every session the session host stopped restarting, read this pass.
    pub failed: Vec<FailedSession>,
}

/// One ticket's pass: its claim when held, then each alert kind opened or cleared on this pass's facts. A ticket
/// whose session's pane only just went (`settling`) is left as it was.
async fn reconcile_ticket(
    c: &Ctx<'_>,
    ticket: &Row,
    views: &HashMap<String, SessionView>,
    turns: &HashMap<String, String>,
    out: &mut ReconcileOutcome,
) -> Result<(), Error> {
    let view = ticket.session.as_deref().and_then(|a| views.get(a));
    if view.is_some_and(|v| v.settling) {
        return Ok(());
    }
    let turn_here = ticket
        .session
        .as_deref()
        .is_some_and(|a| turns.get(a) == Some(&ticket.slug));
    let held = ticket.held(turn_here);
    let claimed = match ticket.session.as_deref().filter(|_| held) {
        Some(session) => {
            let claimed = claim_held(c, ticket, session, view, turn_here).await?;
            out.live.push(ticket.slug.clone());
            if claimed.nudged {
                out.nudged.push(ticket.slug.clone());
            }
            claimed
        }
        None => StallClaim {
            stall: None,
            by: ticket.unheld_by().to_owned(),
            nudged: false,
        },
    };
    let silent = no_turn(ticket, view, c.now, c.clocks);
    let facts = [
        (SubjectAlertKind::Stall, claimed.stall, claimed.by.as_str()),
        (
            SubjectAlertKind::WaitReleased,
            wait_released(ticket, held, view, c.now, c.clocks),
            claimed.by.as_str(),
        ),
        (
            SubjectAlertKind::AssignedNoTurn,
            silent.warn.clone(),
            silent.by.as_str(),
        ),
        (
            SubjectAlertKind::AssignedNoTurnRed,
            silent.red.clone(),
            silent.by.as_str(),
        ),
    ];
    record_alerts(c, &ticket.slug, facts, out)
}

/// A held ticket's claim: its session's view as this ticket reads it (a turn on another of its tickets reads idle
/// here) and its worktree's newest commit.
async fn claim_held(
    c: &Ctx<'_>,
    ticket: &Row,
    session: &str,
    view: Option<&SessionView>,
    turn_here: bool,
) -> Result<StallClaim, Error> {
    let commit = commit_ts(c.exec, ticket.worktree.as_deref()).await;
    let seen = view.map(|v| SessionView {
        live: if v.live == Live::Working && !turn_here {
            Live::Idle
        } else {
            v.live
        },
        ..v.clone()
    });
    claim(c, ticket, session, seen.as_ref(), commit).await
}

/// Opens or clears each alert kind of ticket `slug` on its fact (`None` clears it, as `cleared_by` says), and lists
/// and logs each that moved, in `facts`' order.
fn record_alerts(
    c: &Ctx<'_>,
    slug: &str,
    facts: [(SubjectAlertKind, Option<Fact>, &str); 4],
    out: &mut ReconcileOutcome,
) -> Result<(), Error> {
    for (kind, fact, cleared_by) in facts {
        let moved = record_alert(
            &c.s.db(),
            c.key,
            slug,
            kind,
            fact.as_ref(),
            c.now,
            cleared_by,
        )?;
        if let Some(moved) = moved {
            let entry = format!("{slug}:{}", kind.as_str());
            match moved {
                super::alerts::Moved::Opened => out.opened.push(entry),
                super::alerts::Moved::Cleared => out.cleared.push(entry),
            }
            let tail =
                fact.map_or_else(|| format!(" ({cleared_by})"), |f| format!(": {}", f.detail));
            tracing::info!(
                "reconcile: {} {slug}: {} {}{tail}",
                c.key,
                kind.as_str(),
                moved.as_str()
            );
        }
    }
    Ok(())
}

/// One workspace's pass: every live session's view, then every weighed ticket; one ticket's failure is a log line.
pub async fn reconcile(s: &Swarm, key: &str, exec: &dyn Exec) -> Result<ReconcileOutcome, Error> {
    let now = s.now();
    let reads = session_views(s, key, now).await?;
    let views = reads.views;
    let (rows, v) = {
        let db = s.db();
        (tickets_of(&db, key)?, vocabulary(&db, key)?)
    };
    let turns = turns_on(&rows, &views);
    let clocks = {
        let db = s.db();
        Clocks::read(&db, key)?
    };
    let c = Ctx {
        s,
        key,
        now,
        exec,
        v,
        clocks,
    };
    let mut out = ReconcileOutcome {
        failed: reads.failed,
        ..ReconcileOutcome::default()
    };
    for row in &rows {
        if let Err(e) = reconcile_ticket(&c, row, &views, &turns, &mut out).await {
            tracing::info!("reconcile: {key} {}: {}", row.slug, e.message());
        }
    }
    Ok(out)
}

/// Every workspace's pass, in the boot loop's order.
pub async fn reconcile_all(s: &Swarm, exec: &dyn Exec) -> Result<ReconcileOutcome, Error> {
    let mut all = ReconcileOutcome::default();
    let keys = workspace_keys(&s.db())?;
    for key in keys {
        let out = reconcile(s, &key, exec).await?;
        all.live.extend(out.live);
        all.nudged.extend(out.nudged);
        all.opened.extend(out.opened);
        all.cleared.extend(out.cleared);
        all.failed.extend(out.failed);
    }
    Ok(all)
}

/// Tell `f`'s main session its agent is not restarted any more; whether it was told.
async fn tell_failed(s: &Swarm, f: &FailedSession) -> bool {
    let subject = format!("{}'s agent keeps dying: not restarted", f.session);
    let body = format!(
        "The session host stopped restarting **{}**: {}.\n\noverlordd's log holds its last stderr lines (`rpc: {} stderr:`). Fix the cause, then restart it with your tool `session_restart`.",
        f.session, f.why, f.session
    );
    let notice = Notice {
        tag: "session-liveness",
        subject: &subject,
        from: OVERLORD,
        body: &body,
    };
    match tell_main(s.notify.as_ref(), &s.db, &f.workspace, &notice).await {
        Ok(()) => true,
        Err(e) => {
            tracing::info!(
                "reconcile: {} {}: failed session not told: {}",
                f.workspace,
                f.session,
                e.message()
            );
            false
        }
    }
}

/// Seconds a failed main session's panel alert outlives the last pass that renewed it: three rounds, so an overlordd
/// that stopped (and the session host's in-memory failed mark with it) does not leave it up.
const MAIN_FAILED_TTL_SECONDS: u32 = 180;

/// The host alert key of `workspace`'s failed main session: one per workspace, in the characters a key allows
/// (`host_alerts::valid_key`) whatever the workspace's path.
fn main_failed_key(workspace: &str) -> String {
    let digest = crate::digest::sha256_hex(workspace.as_bytes());
    format!("main-session-failed.{}", &digest[..16])
}

/// Raise or renew the panel's alert for `f`, a failed main session: the banner every panel draws says it, since the
/// main session cannot read its own notice.
fn show_main_failed(s: &Swarm, f: &FailedSession) -> Result<(), Error> {
    let what = format!(
        "{}, the main session of {}, is not restarted",
        f.session, f.workspace
    );
    let why = format!(
        "The session host stopped restarting it: {}. It takes no work and answers no messages. From the Terminal, \
         overlord restart --model <model> starts it on a fresh session; overlordd's log holds its last stderr lines \
         (rpc: {} stderr:).",
        f.why, f.session
    );
    crate::store::host_alerts::put(
        &s.db(),
        &main_failed_key(&f.workspace),
        &what,
        &why,
        Some(MAIN_FAILED_TTL_SECONDS),
        s.now(),
    )?;
    Ok(())
}

/// The boot loop's `reconcile` pass: `git log` through `exec`. It tells the main session of each failed session once:
/// `told` holds the ones told and still failed, so a session restarted and failed again is told again. A failed main
/// session is tried once and counted told whatever the outcome, its failure on the panel's banner (a host alert renewed
/// each pass, cleared once it runs again) rather than retried and logged every pass. `told` lives as long as overlordd,
/// as the session host's failed mark does.
#[derive(Debug, Clone)]
pub struct ReconcilePass {
    exec: Arc<dyn Exec>,
    told: BTreeSet<FailedSession>,
}

impl ReconcilePass {
    pub fn new(exec: Arc<dyn Exec>) -> ReconcilePass {
        ReconcilePass {
            exec,
            told: BTreeSet::new(),
        }
    }
}

impl Pass for ReconcilePass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let out = reconcile_all(s, self.exec.as_ref()).await?;
            for f in self
                .told
                .iter()
                .filter(|f| f.main && !out.failed.contains(f))
            {
                crate::store::host_alerts::clear(&s.db(), &main_failed_key(&f.workspace))?;
            }
            self.told.retain(|f| out.failed.contains(f));
            for f in out.failed {
                if f.main {
                    show_main_failed(s, &f)?;
                }
                if !self.told.contains(&f) && (tell_failed(s, &f).await || f.main) {
                    self.told.insert(f);
                }
            }
            Ok(())
        })
    }
}
