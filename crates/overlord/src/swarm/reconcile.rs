//! The tickets weighed against what is observed,
//! without ever writing them. Each pass records every live session's newest activity on its row and its pane read (the
//! pane-gone debounce), then keeps the cards that name a broken stop on the ticket (`idleness`): `lost-wake` (4b: a card
//! or link ended and woke its holder, which took no turn since), `no-turn` (4a: a ticket whose session never started)
//! and `host-failed` (4a: the session host stopped restarting the agent). A card opens when its fact holds and the same
//! pass clears it once the fact is gone. The end-of-turn gate ([`crate::idleness::gate`]) runs after the reads, and
//! the 180 s idle nudge and the claim stall it replaces are gone: a stop with no record is a 4b card. A session whose
//! agent the session host stopped restarting (it died at start too often in a row) is also told to the main session
//! once, from the same pane reads.
//!
//! Light model mapping (no state, claim, `live` column, PR state or coordinator):
//! - TS's claim is [`started_sql`]: the ticket has a fact of its session's work (a pull request, a wait, a
//!   live merge slot) or its session has been active since it was opened. TS's assignment time is the
//!   ticket's `created_ts`.
//! - A ticket is held (TS `owned`) when it is its session's head (the oldest open one, `store::capacity`) and started,
//!   or when its session's current turn is on it (`turns_on`).
//! - Dropped with the state machine: `setLive`, `claimByTurn`, the contradictions (`blocked-active`, `done-open-pr`,
//!   `ask-unanswered`, `queued-ready`) and their PR re-read, and `pruneQueue` (no queue table).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::state::iso;
use overlord_db::Db;

use super::Swarm;
use super::alerts::{Fact, SubjectAlertKind, record_alert};
use super::snapshot::pane_own;
use crate::config::stored::{
    NO_TURN_RED_SECONDS, NO_TURN_RED_SETTING, NO_TURN_SECONDS, NO_TURN_SETTING, STALL_HELD_SECONDS,
    STALL_HELD_SETTING, TICKET_NUDGE_SECONDS, TICKET_NUDGE_SETTING, WAIT_STALL_SECONDS,
    WAIT_STALL_SETTING,
};
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::idleness::ladder::SwarmLadder;
use crate::idleness::records::{clear_broken, open_broken};
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::session_files::entry::{newest_turn, newest_worktree};
use crate::session_host::{PROGRAM, SessionPane};
use crate::store::blockers::{self, BlockerKind};
use crate::store::sessions::{record_pane_read, set_last_activity};
use crate::store::stored::stored_seconds;
use crate::store::tickets::{HEAD_TICKET_SQL, HELD_OPEN_TICKET_SQL};
use crate::store::workspaces::workspace_keys;

/// The five clocks the supervisor settings carry, read from the workspace once per pass
/// (`supervisor.stall.held-ticket-seconds`, `supervisor.wait-stall-seconds`, `supervisor.ticket-nudge-seconds`,
/// `supervisor.no-turn-seconds`, `supervisor.no-turn-red-seconds`). The gate retired the first two's readers; they
/// stay for the settings table until slice R1 retires the settings.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clocks {
    /// Retired: the stall clock the gate replaced.
    #[allow(
        dead_code,
        reason = "read by the settings table until R1 retires its setting"
    )]
    pub(crate) stall: f64,
    /// Retired: the wait ceiling the gate replaced.
    #[allow(
        dead_code,
        reason = "read by the settings table until R1 retires its setting"
    )]
    pub(crate) wait_stall: f64,
    /// A woken holder that took no turn this long after its wake is a `lost-wake` card.
    pub(crate) nudge: f64,
    /// A ticket opened this long with nothing from its session since is `assigned-no-turn`.
    pub(crate) no_turn: f64,
    /// The `no-turn` card's second clock, kept for the settings table.
    #[allow(dead_code, reason = "read by the settings table")]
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
pub(crate) enum Live {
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
pub(crate) fn live_of(pane: Option<&SessionPane>, home: Option<&str>) -> Live {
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
    session: Option<String>,
    created_ts: f64,
    worktree: Option<String>,
    closed: bool,
    started: bool,
    /// When its holder was last woken by an ended wait, card or link; its turn is due after it.
    wake_ts: Option<f64>,
    /// The oldest open ticket of its agent: the one it runs.
    head: bool,
}

impl Row {
    /// The pass claims it: open, given to a session, and either that session's started head ticket or the one its
    /// turn is on.
    fn held(&self, turn_here: bool) -> bool {
        !self.closed && self.session.is_some() && ((self.head && self.started) || turn_here)
    }
}

/// The tickets this pass weighs: every open one with a session, and any with a card of this pass's still open (to
/// clear it).
fn tickets_of(db: &Db, key: &str) -> Result<Vec<Row>, Error> {
    let sql = format!(
        "SELECT s.slug, s.session, s.created_ts, s.worktree,
           s.closed_ts IS NOT NULL, {started},
           MAX(
             COALESCE((SELECT MAX(w.released_ts) FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug
                         AND w.session=s.session), 0),
             COALESCE((SELECT MAX(b.woken_ts) FROM blockers b WHERE b.workspace=s.workspace AND b.slug=s.slug), 0),
             COALESCE((SELECT MAX(d.woken_ts) FROM task_deps d WHERE d.workspace=s.workspace AND d.slug=s.slug), 0)
           ),
           {HELD_OPEN_TICKET_SQL} AND {HEAD_TICKET_SQL}
         FROM subjects s
        WHERE s.workspace=? AND (({HELD_OPEN_TICKET_SQL}) OR EXISTS (
                SELECT 1 FROM blockers c WHERE c.workspace=s.workspace AND c.slug=s.slug AND c.cleared_ts IS NULL
                  AND c.raised_by='overlord')
              OR {})
        ORDER BY s.slug",
        super::alerts::open_alert_sql(),
        started = started_sql(),
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = stmt
        .query_map([key], |r| {
            Ok(Row {
                slug: r.get(0)?,
                session: r.get(1)?,
                created_ts: r.get(2)?,
                worktree: r.get(3)?,
                closed: r.get(4)?,
                started: r.get(5)?,
                wake_ts: r.get::<_, Option<f64>>(6)?.filter(|t| *t > 0.0),
                head: r.get(7)?,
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

/// The pass's inputs over one workspace.
struct Ctx<'a> {
    s: &'a Swarm,
    key: &'a str,
    now: f64,
    /// The workspace's stall-and-nudge clocks, read once per pass.
    clocks: Clocks,
    /// Each session the session host stopped restarting, with its reason.
    failed: HashMap<String, String>,
}

/// A card or link ended and woke its holder (`woken_ts`), but the session sits idle and took no turn since: the wake
/// was lost. The fact behind the `lost-wake` card.
fn lost_wake(
    ticket: &Row,
    held: bool,
    view: Option<&SessionView>,
    now: f64,
    clocks: Clocks,
) -> Option<Fact> {
    let session = ticket.session.as_deref()?;
    let woken = ticket.wake_ts?;
    let view = view?;
    if ticket.closed
        || !held
        || view.live != Live::Idle
        || view.active.as_ref().map_or(0.0, |a| a.ts) >= woken
        || now - woken < clocks.nudge
    {
        return None;
    }
    Some(Fact {
        detail: format!(
            "{session} idle since it was woken at {}",
            iso(Some(woken)).unwrap_or_default()
        ),
        since: woken,
    })
}

/// A head ticket its session did nothing on since it was opened: its agent never started, died at launch, or never
/// gets mail. The fact behind the `no-turn` card, from the no-turn clock on; its start ends it.
fn no_turn(ticket: &Row, view: Option<&SessionView>, now: f64, clocks: Clocks) -> Option<Fact> {
    if ticket.closed || ticket.session.is_none() || !ticket.head || ticket.started {
        return None;
    }
    if now - ticket.created_ts < clocks.no_turn {
        return None;
    }
    let last = view.and_then(|v| v.active.as_ref()).map_or_else(
        || "no turn on record".to_owned(),
        |a| format!("last turn {}", iso(Some(a.ts)).unwrap_or_default()),
    );
    Some(Fact {
        detail: format!(
            "assigned {}; pane {} {}; {last}",
            iso(Some(ticket.created_ts)).unwrap_or_default(),
            view.and_then(|v| v.pane_id.as_deref()).unwrap_or("none"),
            view.map_or(Live::Gone, |v| v.live).as_str()
        ),
        since: ticket.created_ts,
    })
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
    /// `slug:cause` of each card opened this pass.
    pub opened: Vec<String>,
    /// `slug:cause` of each card cleared this pass.
    pub cleared: Vec<String>,
    /// Every session the session host stopped restarting, read this pass.
    pub failed: Vec<FailedSession>,
}

/// One ticket's pass: each card this pass keeps opened or cleared on its fact. A ticket whose session's pane only
/// just went (`settling`) is left as it was.
fn reconcile_ticket(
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
    if held {
        out.live.push(ticket.slug.clone());
    }
    // The alert kinds this pass used to keep: an older db's open row ends here.
    for kind in [
        SubjectAlertKind::Stall,
        SubjectAlertKind::WaitReleased,
        SubjectAlertKind::AssignedNoTurn,
        SubjectAlertKind::AssignedNoTurnRed,
    ] {
        record_alert(&c.s.db(), c.key, &ticket.slug, kind, None, c.now, "gate")?;
    }
    if ticket.closed {
        return clear_closed(c, &ticket.slug, out);
    }
    let session = ticket.session.as_deref().unwrap_or_default();
    let lost = lost_wake(ticket, held, view, c.now, c.clocks);
    keep_card(
        c,
        &ticket.slug,
        BlockerKind::BrokenAgent,
        "lost-wake",
        &format!("{session} never moved on its wake"),
        lost.as_ref(),
        out,
    )?;
    let silent = no_turn(ticket, view, c.now, c.clocks);
    keep_card(
        c,
        &ticket.slug,
        BlockerKind::BrokenInfra,
        "no-turn",
        &format!("{session} never started this ticket"),
        silent.as_ref(),
        out,
    )?;
    let dead = ticket
        .head
        .then(|| c.failed.get(session))
        .flatten()
        .map(|why| Fact {
            detail: why.clone(),
            since: c.now,
        });
    keep_card(
        c,
        &ticket.slug,
        BlockerKind::BrokenInfra,
        "host-failed",
        &format!("{session}'s agent keeps dying: the session host stopped restarting it"),
        dead.as_ref(),
        out,
    )
}

/// Opens the card `cause` of `slug` when its `fact` holds and none is open, clears the open one when it no longer
/// holds, and lists and logs what moved.
fn keep_card(
    c: &Ctx<'_>,
    slug: &str,
    kind: BlockerKind,
    cause: &str,
    prose: &str,
    fact: Option<&Fact>,
    out: &mut ReconcileOutcome,
) -> Result<(), Error> {
    let db = c.s.db();
    let open = blockers::open_of(&db, c.key, slug)?
        .iter()
        .any(|b| b.kind == kind && b.name == cause);
    match (fact, open) {
        (Some(fact), false) => {
            open_broken(
                &db,
                c.key,
                slug,
                kind,
                cause,
                prose,
                Some(&fact.detail),
                c.now,
            )?;
            out.opened.push(format!("{slug}:{cause}"));
            tracing::info!(
                "reconcile: {} {slug}: {cause} opened: {}",
                c.key,
                fact.detail
            );
        }
        (None, true) => {
            clear_broken(&db, c.key, slug, cause, c.now)?;
            out.cleared.push(format!("{slug}:{cause}"));
            tracing::info!("reconcile: {} {slug}: {cause} cleared", c.key);
        }
        _ => {}
    }
    Ok(())
}

/// A closed ticket ends every broken card Overlord opened on it.
fn clear_closed(c: &Ctx<'_>, slug: &str, out: &mut ReconcileOutcome) -> Result<(), Error> {
    let db = c.s.db();
    for card in blockers::open_of(&db, c.key, slug)? {
        if matches!(
            card.kind,
            BlockerKind::BrokenInfra | BlockerKind::BrokenAgent
        ) && blockers::clear(&db, c.key, card.id, "overlord", "closed", c.now)?
        {
            out.cleared.push(format!("{slug}:{}", card.name));
        }
    }
    Ok(())
}

/// One workspace's pass: every live session's view, then every weighed ticket; one ticket's failure is a log line.
pub async fn reconcile(s: &Swarm, key: &str) -> Result<ReconcileOutcome, Error> {
    let now = s.now();
    let reads = session_views(s, key, now).await?;
    let views = reads.views;
    let rows = tickets_of(&s.db(), key)?;
    let turns = turns_on(&rows, &views);
    let clocks = {
        let db = s.db();
        Clocks::read(&db, key)?
    };
    let c = Ctx {
        s,
        key,
        now,
        clocks,
        failed: reads
            .failed
            .iter()
            .map(|f| (f.session.clone(), f.why.clone()))
            .collect(),
    };
    let mut out = ReconcileOutcome {
        failed: reads.failed,
        ..ReconcileOutcome::default()
    };
    for row in &rows {
        if let Err(e) = reconcile_ticket(&c, row, &views, &turns, &mut out) {
            tracing::info!("reconcile: {key} {}: {}", row.slug, e.message());
        }
    }
    Ok(out)
}

/// Every workspace's pass, in the boot loop's order.
pub async fn reconcile_all(s: &Swarm) -> Result<ReconcileOutcome, Error> {
    let mut all = ReconcileOutcome::default();
    let keys = workspace_keys(&s.db())?;
    for key in keys {
        let out = reconcile(s, &key).await?;
        all.live.extend(out.live);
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

/// The boot loop's `reconcile` pass: the reads and cards above, then the end-of-turn gate. It tells the main session of
/// each failed session once:
/// `told` holds the ones told and still failed, so a session restarted and failed again is told again. A failed main
/// session is tried once and counted told whatever the outcome, its failure on the panel's banner (a host alert renewed
/// each pass, cleared once it runs again) rather than retried and logged every pass. `told` lives as long as overlordd,
/// as the session host's failed mark does.
#[derive(Debug, Clone)]
pub struct ReconcilePass {
    #[allow(
        dead_code,
        reason = "the boot wiring still hands it; slice R1 drops it with daemon/compose.rs"
    )]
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
            let out = reconcile_all(s).await?;
            crate::idleness::gate::gate_all(s, &SwarmLadder(s), s.now()).await;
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
