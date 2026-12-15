//! `supervisor tickets`, what overlordd pushes tickets
//! forward from. Per open ticket, the facts overlord already holds as ages in seconds, and what is due (a nudge to its
//! session, a word to the main session) once the throttles its own pushes set are applied. `push` words and sends each one from
//! a template, so no model turn and no restart forgets a throttle.
//!
//! Light model mapping (no state, status, `live` column, claim, ETA, READY columns, PR state, ship phase or progress
//! note on the row):
//! - An open ticket is one with a session and no `closed_ts`; TS's claim time is its `created_ts`.
//! - Its session's live state is read from the session host (`rpc::busy::session_state` on its pane): working, idle (its
//!   child settled), or unknown (`None`), where TS read the `live` column reconcile wrote.
//! - READY is its merge slot marked ready or called: the newest slot's head and progress (its newest merge event or its
//!   order). An ordered or preparing slot is work in flight, not READY: its idle session is still nudged. Merged is a
//!   `merged` slot for its newest link's pull request; a merge never silences the idle nudge, since the ticket is its
//!   session's to close, and once every pull request of it merged the nudge says so and names `subject_close`.
//! - Dropped with their columns: the ETA nudge (`nudge-ready`), the done ask (`nudge-done`), the ship wait (`ship`),
//!   the blocked set, and the progress note a nudge quoted. `blocked` names the one reminder to the main session of a
//!   wait on its answer held past `supervisor.main-wait-remind-minutes`.

use std::collections::{BTreeMap, BTreeSet};

use overlord_core::Error;
use overlord_core::github::CiCheck;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

use crate::config::stored::{CI_RED_MINUTES, CI_RED_SETTING, STUCK_MINUTES, STUCK_SETTING};
use crate::config::stored::{
    IDLE_NUDGE_MINUTES, IDLE_NUDGE_SETTING, MAIN_WAIT_REMIND_MINUTES, MAIN_WAIT_REMIND_SETTING,
    NUDGE_WINDOW_MINUTES, NUDGE_WINDOW_SETTING,
};
use crate::merge::ci::slot_ci;
use crate::merge::slots::{SlotState, ready_held_by_policy};
use crate::rpc::Backend;
use crate::rpc::busy::{SessionState, session_state};
use crate::rpc::live::live_sessions;
use crate::rpc::supervisor::LogFn;
use crate::session_files::entry::newest_turn;
use crate::store::sessions::live_session_file_of;
use crate::store::stored::stored_int;
use crate::store::task_links::HAS_OPEN_PR_SQL;
use crate::store::tickets::MERGED_TS_SQL;

/// Nudges a session ignored (no turn since) before the main session is told instead.
pub const IGNORED_MAX: usize = 2;
/// `supervisor.idle-nudge-minutes`'s code default in seconds: what a workspace that stored nothing reads, and what a
/// test weighs its clock against.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of minutes, far below f64's exact range"
)]
pub const IDLE_NUDGE: f64 = IDLE_NUDGE_MINUTES as f64 * 60.0;
/// `supervisor.nudge-window-minutes`'s code default in seconds.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of minutes, far below f64's exact range"
)]
pub const NUDGE_WINDOW: f64 = NUDGE_WINDOW_MINUTES as f64 * 60.0;
/// `supervisor.main-wait-remind-minutes`'s code default in seconds. Every wait on the main session carries a question
/// the main session has not answered (`swarm::waits::require_main_question`).
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of minutes, far below f64's exact range"
)]
pub const MAIN_WAIT_REMIND: f64 = MAIN_WAIT_REMIND_MINUTES as f64 * 60.0;
/// How far back the supervisor's pushes count: older ones throttle nothing.
const PUSH_MEMORY: f64 = 7.0 * 86_400.0;

/// JS `Math.round` to whole seconds: halves round up. Ages and minutes are far inside `i64`.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "ages in seconds, far inside i64's range"
)]
pub(crate) fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

/// What overlord sees of a session's own agent right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveState {
    Working,
    Idle,
}

/// What the session host shows this pass: each running child's session (by pane), and the live state of each ticket
/// session and each reviewer holding a review.
/// A session the host cannot say anything of is absent from `states`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Observed {
    pub sessions: BTreeMap<String, String>,
    pub states: BTreeMap<String, LiveState>,
}

/// Read [`Observed`] from the session host: the live sessions, then the state of every session holding an open ticket or
/// a review. A
/// host that does not answer gives no session and no state.
pub async fn observe(
    db: &std::sync::Mutex<Db>,
    key: &str,
    rpc: &dyn Backend,
) -> Result<Observed, Error> {
    let say: LogFn = std::sync::Arc::new(|line: &str| tracing::info!("{line}"));
    let sessions = live_sessions(rpc, &say).await?;
    let panes: Vec<(String, Option<String>)> = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut stmt = db.conn().prepare(
            "SELECT session, pane FROM (
                SELECT s.session AS session, a.pane AS pane FROM subjects s
                  LEFT JOIN sessions a ON a.workspace=s.workspace AND a.name=s.session
                 WHERE s.workspace=?1 AND s.session IS NOT NULL AND s.closed_ts IS NULL
                UNION
                SELECT q.reviewer, a.pane FROM review_requests q
                  LEFT JOIN sessions a ON a.workspace=q.workspace AND a.name=q.reviewer
                 WHERE q.workspace=?1 AND q.state='assigned' AND q.reviewer IS NOT NULL)
              ORDER BY session",
        )?;
        stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut states = BTreeMap::new();
    for (session, pane) in panes {
        let state =
            match session_state(pane.as_deref().filter(|p| !p.is_empty()), rpc, &say).await? {
                SessionState::Working => LiveState::Working,
                SessionState::Free => LiveState::Idle,
                SessionState::Unknown => continue,
            };
        states.insert(session, state);
    }
    Ok(Observed { sessions, states })
}

/// The kind every nudge push is recorded under ([`DueKind::pushed_kind`]).
pub const NUDGE_KIND: &str = "nudge";

/// What can be due on a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DueKind {
    #[serde(rename = "nudge-idle")]
    NudgeIdle,
    #[serde(rename = "escalate")]
    Escalate,
    #[serde(rename = "stuck")]
    Stuck,
    /// Its session has waited on the main session's answer past `supervisor.main-wait-remind-minutes`.
    #[serde(rename = "blocked")]
    Blocked,
    /// Its pull request's head has been red past `supervisor.ci-red-minutes` with its session idle or waiting: the
    /// session is nudged once, naming the failed checks.
    #[serde(rename = "ci-red-nudge")]
    CiRedNudge,
    /// The nudge changed nothing for as long again: the main session is told once. Its wire name is the bare `ci-red`.
    #[serde(rename = "ci-red")]
    CiRedEscalate,
}

impl DueKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            DueKind::NudgeIdle => "nudge-idle",
            DueKind::Escalate => "escalate",
            DueKind::Stuck => "stuck",
            DueKind::Blocked => "blocked",
            DueKind::CiRedNudge => "ci-red-nudge",
            DueKind::CiRedEscalate => "ci-red",
        }
    }

    /// A nudge goes to the ticket's session; the rest are told to the main session.
    pub const fn nudging(self) -> bool {
        matches!(self, DueKind::NudgeIdle | DueKind::CiRedNudge)
    }

    /// The kind a push of this due is recorded under: [`NUDGE_KIND`] for every nudge (one throttle per session),
    /// else its own name. What the told-once checks read back, so the push is never sent twice.
    pub const fn pushed_kind(self) -> &'static str {
        if self.nudging() {
            NUDGE_KIND
        } else {
            self.as_str()
        }
    }
}

/// What is due on a ticket; `mark` is what the push records, so the same one is never due twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Due {
    pub kind: DueKind,
    pub mark: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Nudges {
    pub ignored: usize,
    pub last_s: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pr {
    pub number: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MergeSlot {
    pub note: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ready {
    pub age_s: i64,
    pub sha: Option<String>,
}

/// A ticket's pull request head whose checks failed and none still runs: what the supervisor nudges about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiRedFact {
    pub head: String,
    /// Seconds since the head was first read red.
    pub red_s: i64,
    pub checks: Vec<CiCheck>,
}

/// One open ticket's facts, in TS's key order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ticket {
    pub due: Vec<Due>,
    /// Seconds since the session's last turn or claim, while it is idle; null otherwise.
    pub idle_s: Option<i64>,
    pub live: Option<LiveState>,
    /// The session's nudges, whatever the ticket: the newest one's age, and how many it ignored.
    pub nudges: Nudges,
    pub pr: Option<Pr>,
    /// Its merge slot, ready or called: the state and note that say where it stands.
    pub merge: Option<MergeSlot>,
    /// Its READY (a slot ready or called) and the head it holds on, until the pull request is merged.
    pub ready: Option<Ready>,
    /// Its id (`overlord_db::ids`), the name every surface shows; the slug stays the key the verbs take.
    pub id: Option<String>,
    pub slug: String,
    pub title: String,
    /// A wait its session declared, still open: nothing is due on it.
    pub waiting: bool,
    /// Seconds its session has waited on the main session's answer (an open `main` wait); null otherwise.
    pub main_wait_s: Option<i64>,
    pub session: String,
    /// Its pull request merged and no other pull request or merge slot of it is open: what is left is its session's
    /// next step or its `subject_close`. Never on the wire.
    #[serde(skip)]
    pub all_merged: bool,
    /// Its head's failed checks once no check still runs; never on the wire.
    #[serde(skip)]
    pub ci_red: Option<CiRedFact>,
}

impl Ticket {
    /// Its id as every push line starts: JS's `${id}`, `null` for a row from before ids.
    pub fn id_text(&self) -> &str {
        self.id.as_deref().unwrap_or("null")
    }
}

/// Every open ticket with a session, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tickets {
    pub tickets: Vec<Ticket>,
}

/// How far a ticket's pull requests merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Merged {
    /// Its pull request (its newest link's) has not merged.
    No,
    /// Its pull request merged; another pull request or merge slot of it is still open.
    Pr,
    /// Its pull request merged and nothing else of it is open ([`Ticket::all_merged`]).
    Every,
}

/// One open ticket's row.
#[derive(Debug, Clone)]
struct Row {
    id: Option<String>,
    slug: String,
    title: String,
    session: String,
    created_ts: f64,
    /// Its newest link's pull request number.
    pr: Option<i64>,
    waiting: bool,
    wait_released_ts: Option<f64>,
    main_wait_ts: Option<f64>,
    /// The newest live slot's (`ready` or `called`) state and note.
    merge_state: Option<String>,
    merge_note: Option<String>,
    /// The newest live slot's number (`ready` or `called`), the one [`crate::merge::slots::ready_held_by_policy`] reads.
    merge_slot_no: Option<i64>,
    ready_sha: Option<String>,
    ready_ts: Option<f64>,
    merged: Merged,
    /// Whether its session is a documentalist.
    documentalist: bool,
    /// A review of it is queued or under way: the wait is the reviewer's, never the ticket's to be stuck on.
    reviewing: bool,
    ci_red: Option<CiRedRow>,
}

/// The newest live slot of a ticket whose head is red with nothing still running, as the slot pass recorded it.
#[derive(Debug, Clone)]
struct CiRedRow {
    head: String,
    since: f64,
    checks: Vec<CiCheck>,
}

/// One of the supervisor's recent pushes.
#[derive(Debug, Clone)]
struct PushRow {
    kind: String,
    session: Option<String>,
    mark: String,
    ts: f64,
}

/// What a row is read against: the clock, the stuck threshold, its session's live state and newest activity, and the
/// recent pushes.
struct Reading<'a> {
    now: f64,
    stuck: f64,
    /// `supervisor.ci-red-minutes`, in seconds.
    ci_red: f64,
    /// `supervisor.idle-nudge-minutes`, in seconds.
    idle_nudge: f64,
    /// `supervisor.nudge-window-minutes`, in seconds.
    nudge_window: f64,
    /// `supervisor.main-wait-remind-minutes`, in seconds.
    main_wait_remind: f64,
    live: Option<LiveState>,
    activity: Option<f64>,
    pushes: &'a [PushRow],
    /// The workspace's ready slots whose call `merge.auto-merge` holds by policy: held by design, never a stall. Read
    /// once per pass from the same place a call reads it (`merge::slots::ready_held_by_policy`).
    held: &'a BTreeSet<i64>,
}

/// The facts both the due rules and the view derive from a row.
struct Derived {
    idle: Option<i64>,
    last_nudge: Option<f64>,
    ignored: usize,
    ready: Option<Ready>,
    /// The ready slot's call is held by `merge.auto-merge` (the policy, not a stall): the stuck rule leaves it be.
    ready_held_by_policy: bool,
}

fn latest(ts: &[Option<f64>]) -> Option<f64> {
    ts.iter().flatten().copied().reduce(f64::max)
}

fn age(now: f64, ts: Option<f64>) -> Option<i64> {
    ts.map(|t| js_round(now - t))
}

/// Whether a push of `kind` was already recorded for `mark`.
fn told(pushes: &[PushRow], kind: DueKind, mark: &str) -> bool {
    pushes
        .iter()
        .any(|p| p.kind == kind.pushed_kind() && p.mark == mark)
}

fn derive(r: &Row, reading: &Reading<'_>) -> Derived {
    let nudges: Vec<&PushRow> = reading
        .pushes
        .iter()
        .filter(|p| p.kind == NUDGE_KIND && p.session.as_deref() == Some(r.session.as_str()))
        .collect();
    Derived {
        idle: if reading.live == Some(LiveState::Idle) {
            age(
                reading.now,
                latest(&[reading.activity, Some(r.created_ts), r.wait_released_ts]),
            )
        } else {
            None
        },
        ignored: nudges
            .iter()
            .filter(|p| reading.activity.is_none_or(|a| p.ts > a))
            .count(),
        last_nudge: latest(&nudges.iter().map(|p| Some(p.ts)).collect::<Vec<_>>()),
        ready: match r.ready_ts {
            Some(ts) if r.merged == Merged::No => Some(Ready {
                age_s: js_round(reading.now - ts),
                sha: r.ready_sha.clone(),
            }),
            _ => None,
        },
        ready_held_by_policy: r.merge_slot_no.is_some_and(|no| reading.held.contains(&no)),
    }
}

fn nudge_window_open(derived: &Derived, reading: &Reading<'_>) -> bool {
    derived
        .last_nudge
        .is_none_or(|t| reading.now - t >= reading.nudge_window)
}

/// The idle nudge due on a ticket, if any: an open wait or a waiting READY silences it; a merged pull request does not,
/// the ticket being its session's to close. A documentalist's ticket has no pull request to nudge it toward: it idles
/// while the user reads and answers.
fn nudge_wanted(r: &Row, derived: &Derived, reading: &Reading<'_>) -> bool {
    !r.documentalist
        && !r.waiting
        && reading.live == Some(LiveState::Idle)
        && derived
            .idle
            .is_some_and(|i| i >= js_round(reading.idle_nudge))
        && r.ready_ts.is_none()
}

/// The wanted nudge, or once the session ignored enough of them, a word to the main session instead.
fn nudge_due(r: &Row, derived: &Derived, reading: &Reading<'_>) -> Option<Due> {
    if !nudge_wanted(r, derived, reading) {
        return None;
    }
    if derived.ignored >= IGNORED_MAX {
        let mark = format!(
            "{}@{}",
            r.session,
            iso(reading.activity).unwrap_or_else(|| "never".to_owned())
        );
        return (!told(reading.pushes, DueKind::Escalate, &mark)).then_some(Due {
            kind: DueKind::Escalate,
            mark,
        });
    }
    nudge_window_open(derived, reading).then(|| Due {
        kind: DueKind::NudgeIdle,
        mark: r.session.clone(),
    })
}

fn stuck_due(r: &Row, derived: &Derived, reading: &Reading<'_>) -> Option<Due> {
    // A review takes as long as it takes (reviews are exempt from the supervisor's waits); its verdict is progress.
    if r.reviewing {
        return None;
    }
    // A ready slot `merge.auto-merge` holds by policy (`no`, or `ask` without the user's approval) is blocked by
    // design: nothing the orchestrator, the session or the user could do now would move it, so it is no stall. The
    // same rule the call reads decides it, so a stall is reported exactly when a call would be allowed.
    if derived.ready_held_by_policy {
        return None;
    }
    // `ready_ts` is the merge slot's last progress (an event, its order, or a review's verdict): a ticket that moves is
    // never stuck.
    let mark = format!(
        "{}@{}@{}",
        r.slug,
        r.ready_sha.as_deref().unwrap_or("?"),
        iso(r.ready_ts).unwrap_or_else(|| "?".to_owned())
    );
    let ready = derived.ready.as_ref()?;
    (ready.age_s >= js_round(reading.stuck) && !told(reading.pushes, DueKind::Stuck, &mark))
        .then_some(Due {
            kind: DueKind::Stuck,
            mark,
        })
}

/// One reminder to the main session of a wait on its answer held past `supervisor.main-wait-remind-minutes`, once per
/// declared wait.
fn blocked_due(r: &Row, reading: &Reading<'_>) -> Option<Due> {
    let since = r.main_wait_ts?;
    let mark = format!(
        "{}@{}",
        r.slug,
        iso(Some(since)).unwrap_or_else(|| "?".to_owned())
    );
    (reading.now - since >= reading.main_wait_remind
        && !told(reading.pushes, DueKind::Blocked, &mark))
    .then_some(Due {
        kind: DueKind::Blocked,
        mark,
    })
}

/// The ci-red nudge, then its one escalation. Due only while the session is idle or waiting: a session that works on a
/// red head is left alone.
fn ci_red_due(r: &Row, reading: &Reading<'_>) -> Option<Due> {
    let ci = r.ci_red.as_ref()?;
    let unattended = r.waiting || reading.live == Some(LiveState::Idle);
    if r.merged != Merged::No || !unattended || reading.now - ci.since < reading.ci_red {
        return None;
    }
    let mark = format!(
        "{}@{}@{}",
        r.slug,
        ci.head,
        iso(Some(ci.since)).unwrap_or_else(|| "?".to_owned())
    );
    let nudge_mark = format!("ci-red:{mark}");
    let Some(nudged) = reading
        .pushes
        .iter()
        .find(|p| p.kind == NUDGE_KIND && p.mark == nudge_mark)
    else {
        return Some(Due {
            kind: DueKind::CiRedNudge,
            mark: nudge_mark,
        });
    };
    (reading.now - nudged.ts >= reading.ci_red
        && !told(reading.pushes, DueKind::CiRedEscalate, &mark))
    .then_some(Due {
        kind: DueKind::CiRedEscalate,
        mark,
    })
}

fn ticket(r: Row, reading: &Reading<'_>) -> Ticket {
    let derived = derive(&r, reading);
    let due: Vec<Due> = [
        ci_red_due(&r, reading),
        nudge_due(&r, &derived, reading),
        stuck_due(&r, &derived, reading),
        blocked_due(&r, reading),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ticket {
        due,
        idle_s: derived.idle,
        live: reading.live,
        nudges: Nudges {
            ignored: derived.ignored,
            last_s: age(reading.now, derived.last_nudge),
        },
        pr: r.pr.map(|number| Pr { number }),
        merge: r.merge_state.map(|state| MergeSlot {
            note: r.merge_note.unwrap_or_default(),
            state,
        }),
        ready: derived.ready,
        id: r.id,
        slug: r.slug,
        title: r.title,
        waiting: r.waiting,
        main_wait_s: age(reading.now, r.main_wait_ts),
        session: r.session,
        all_merged: r.merged == Merged::Every,
        ci_red: r.ci_red.map(|c| CiRedFact {
            red_s: js_round(reading.now - c.since),
            head: c.head,
            checks: c.checks,
        }),
    }
}

/// The open tickets' rows. A merge slot's progress is its newest merge event (a review asked or answered, a call, a
/// new head) or its order. With one MAX, SQLite takes the bare columns from the row holding it: a slug's newest
/// slot.
fn rows(db: &Db, key: &str) -> Result<Vec<Row>, Error> {
    let called_or_ready = SlotState::sql_list(&[SlotState::Ready, SlotState::Called]);
    let live = SlotState::LIVE_SQL;
    let mut stmt = db.conn().prepare(&format!(
        "WITH q AS (
           SELECT m.slug, MAX(m.updated_ts) AS updated_ts, m.head_sha, m.state, m.note, m.slot_no,
                  MAX(m.ordered_ts, COALESCE((SELECT MAX(e.ts) FROM merge_event e
                    WHERE e.workspace=m.workspace AND e.slot_no=m.slot_no), 0),
                    COALESCE((SELECT MAX(v.closed_ts) FROM review_requests v
                      WHERE v.workspace=m.workspace AND v.slug=m.slug AND v.state='closed'), 0)) AS progress_ts
             FROM merge_slot m
            WHERE m.workspace=?1 AND m.state IN {called_or_ready}
            GROUP BY m.slug)
         SELECT s.id AS id, s.slug AS slug, s.title AS title, s.session AS session, s.created_ts AS created_ts,
                (SELECT l.pr FROM task_links l WHERE l.workspace=s.workspace AND l.slug=s.slug AND l.pr IS NOT NULL
                  ORDER BY l.link_id DESC LIMIT 1) AS pr,
                EXISTS (SELECT 1 FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug AND w.session=s.session
                        AND w.released_ts IS NULL) AS waiting,
                (SELECT MAX(w.released_ts) FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug
                        AND w.session=s.session) AS wait_released_ts,
                (SELECT w.declared_ts FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug
                        AND w.session=s.session AND w.kind='main' AND w.held_ts IS NULL) AS main_wait_ts,
                q.state AS merge_state, q.note AS merge_note, q.head_sha AS ready_sha, q.progress_ts AS ready_ts,
                EXISTS (SELECT 1 FROM task_links p JOIN merge_slot d ON d.workspace=p.workspace AND d.slug=p.slug
                          AND d.pr=p.pr AND d.repo=p.repo AND d.state='merged'
                        WHERE p.link_id=(SELECT MAX(l.link_id) FROM task_links l WHERE l.workspace=s.workspace
                          AND l.slug=s.slug AND l.pr IS NOT NULL)) AS pr_merged,
                EXISTS (SELECT 1 FROM sessions a WHERE a.workspace=s.workspace AND a.name=s.session
                        AND a.profile='documentalist') AS documentalist,
                {MERGED_TS_SQL} IS NOT NULL AND NOT {HAS_OPEN_PR_SQL} AND NOT EXISTS (SELECT 1 FROM merge_slot o
                        WHERE o.workspace=s.workspace AND o.slug=s.slug
                          AND o.state IN {live}) AS every_merged,
                EXISTS (SELECT 1 FROM review_requests v WHERE v.workspace=s.workspace AND v.slug=s.slug
                        AND v.state IN ('waiting','assigned')) AS reviewing,
                q.slot_no AS merge_slot_no
           FROM subjects s LEFT JOIN q ON q.slug = s.slug
          WHERE s.workspace=?1 AND s.session IS NOT NULL AND s.closed_ts IS NULL
          ORDER BY s.created_ts, s.slug"
    ))?;
    let rows = stmt
        .query_map([key], |r| {
            Ok(Row {
                id: r.get("id")?,
                slug: r.get("slug")?,
                title: r.get("title")?,
                session: r.get("session")?,
                created_ts: r.get("created_ts")?,
                pr: r.get("pr")?,
                waiting: r.get("waiting")?,
                wait_released_ts: r.get("wait_released_ts")?,
                main_wait_ts: r.get("main_wait_ts")?,
                merge_state: r.get("merge_state")?,
                merge_note: r.get("merge_note")?,
                ready_sha: r.get("ready_sha")?,
                ready_ts: r.get("ready_ts")?,
                merge_slot_no: r.get("merge_slot_no")?,
                merged: match (
                    r.get::<_, bool>("every_merged")?,
                    r.get::<_, bool>("pr_merged")?,
                ) {
                    (true, _) => Merged::Every,
                    (false, true) => Merged::Pr,
                    (false, false) => Merged::No,
                },
                documentalist: r.get("documentalist")?,
                reviewing: r.get("reviewing")?,
                ci_red: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Each ticket's newest live slot whose head the passes read red (`store::task_link_checks`) with no check still
/// running.
fn ci_red_rows(db: &Db, key: &str) -> Result<BTreeMap<String, CiRedRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT slug, head_sha, slot_no FROM merge_slot
          WHERE workspace=?1 AND state IN {}
          ORDER BY slot_no",
        SlotState::sql_list(&[SlotState::Preparing, SlotState::Ready, SlotState::Expired])
    ))?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = BTreeMap::new();
    for (slug, head, slot_no) in rows {
        let Some(ci) = slot_ci(db, key, slot_no)? else {
            continue;
        };
        let Some(since) = ci.red_since.filter(|_| ci.pending == 0) else {
            continue;
        };
        // Only the checks no override covers: a slot marked ready over them is not nudged about them.
        let checks = ci.red_on(&head);
        if !checks.is_empty() {
            out.insert(
                slug,
                CiRedRow {
                    head,
                    since,
                    checks,
                },
            );
        }
    }
    Ok(out)
}

fn pushes(db: &Db, key: &str, now: f64) -> Result<Vec<PushRow>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT kind, session, mark, ts FROM supervisor_pushes WHERE workspace=? AND ts>=? ORDER BY ts",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![key, now - PUSH_MEMORY], |r| {
            Ok(PushRow {
                kind: r.get(0)?,
                session: r.get(1)?,
                mark: r.get(2)?,
                ts: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The session's newest sign of life: its session's newest turn.
fn activity_of(
    db: &Db,
    key: &str,
    session: &str,
    live: &BTreeMap<String, String>,
) -> Result<Option<f64>, Error> {
    let session_file = live_session_file_of(db, key, session, live)?;
    Ok(session_file.and_then(|s| newest_turn(std::path::Path::new(&s)).map(|t| t.ts)))
}

/// Every open ticket with a session, oldest first, with what is due on it.
pub fn tickets(db: &Db, key: &str, now: f64, observed: &Observed) -> Result<Tickets, Error> {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of minutes, far below f64's exact range"
    )]
    let stuck = stored_int(db, key, STUCK_SETTING, STUCK_MINUTES)? as f64 * 60.0;
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of minutes, far below f64's exact range"
    )]
    let ci_red = stored_int(db, key, CI_RED_SETTING, CI_RED_MINUTES)?.max(1) as f64 * 60.0;
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of minutes, far below f64's exact range"
    )]
    let idle_nudge = stored_int(db, key, IDLE_NUDGE_SETTING, IDLE_NUDGE_MINUTES)? as f64 * 60.0;
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of minutes, far below f64's exact range"
    )]
    let nudge_window =
        stored_int(db, key, NUDGE_WINDOW_SETTING, NUDGE_WINDOW_MINUTES)? as f64 * 60.0;
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a stored number of minutes, far below f64's exact range"
    )]
    let main_wait_remind =
        stored_int(db, key, MAIN_WAIT_REMIND_SETTING, MAIN_WAIT_REMIND_MINUTES)? as f64 * 60.0;
    let mut ci_reds = ci_red_rows(db, key)?;
    let mut rows = rows(db, key)?;
    for r in &mut rows {
        r.ci_red = ci_reds.remove(&r.slug);
    }
    let pushes = pushes(db, key, now)?;
    // The ready slots `merge.auto-merge` holds by policy, read once: the same rule a call refuses on.
    let mut held: BTreeSet<i64> = BTreeSet::new();
    for r in &rows {
        if let Some(no) = r.merge_slot_no
            && ready_held_by_policy(db, key, no)?
        {
            held.insert(no);
        }
    }
    let mut activity: BTreeMap<String, Option<f64>> = BTreeMap::new();
    let sessions: BTreeSet<&str> = rows.iter().map(|r| r.session.as_str()).collect();
    for session in sessions {
        activity.insert(
            session.to_owned(),
            activity_of(db, key, session, &observed.sessions)?,
        );
    }
    let tickets = rows
        .into_iter()
        .map(|r| {
            let reading = Reading {
                now,
                stuck,
                ci_red,
                idle_nudge,
                nudge_window,
                main_wait_remind,
                live: observed.states.get(&r.session).copied(),
                activity: activity.get(&r.session).copied().flatten(),
                pushes: &pushes,
                held: &held,
            };
            ticket(r, &reading)
        })
        .collect();
    Ok(Tickets { tickets })
}
