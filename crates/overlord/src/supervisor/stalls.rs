//! The supervisor's answers to a ticket that stalls with nobody looking: five checks each pass, none a model call, run
//! from [`super::pass`] on the facts overlord already stores.
//!
//! 1. Dead holder ([`relaunch_dead`]): an open ticket whose session's agent process is gone (its session host no longer
//!    knows its pane, or knows it with no child running) on two passes [`DEAD_CONFIRM_SECONDS`] apart is relaunched on
//!    its session file, as `session_restart --force` does, and told so in its own chat. Dead again within
//!    `supervisor.relaunch-window-minutes` of that relaunch (a failed relaunch counts), it is not relaunched again: one
//!    broken-agent [`DIED_AGAIN_CAUSE`] card opens on its head ticket, and nothing relaunches it while the card is open;
//!    the card ends once its agent runs again. Never relaunched: a session holding a parked ticket (a `parked` card, a
//!    `node-online` wait), the main session, a retired session, a session with no pane yet (its start is
//!    `swarm::start`'s), any session of a stopped workspace; a host that does not answer says nothing.
//! 2. Timeout audit ([`audit_timeouts`]): a ticket with a pull request whose only open waits are `timeout` cards is
//!    read against what it could wait on instead ([`red_facts`]): its open pull requests' gating checks, the push
//!    pipeline of its merges on their base, a release pipeline red on a commit holding one. One red, the timeout cards
//!    end (`cleared_by` overlord) and the holder is woken with the red facts; the same set of facts ends a ticket's
//!    timeout once.
//! 3. Merged, not delivered ([`tell_undelivered`]): a ticket whose every pull request merged, still open
//!    `supervisor.undelivered-minutes` after its last merge with a red push pipeline on its base, wakes its session and
//!    the main session, naming each red check and its failed step, once per (commit, check).
//! 4. Unchecked waits ([`audit_unchecked_waits`]): an open wait card whose condition never runs (`checks == 0` past
//!    [`UNCHECKED_WAIT_SECONDS`], or a scheduled/runnable-probe wait with `next_ts = NULL`) opens a broken-infra
//!    [`UNCHECKED_WAIT_CAUSE`] card on the ticket and notifies the main session once per card so a broken wait never
//!    silently holds a ticket forever.
//! 5. Missing review ([`check_reviews`], after other due pushes): a preparing slot on an idle owner's head ticket
//!    gets one actionable nudge for the exact review target unless a declared wait holds it. If it is still missing
//!    after the stuck threshold, the supervisor reports it once without waking that owner again.
//!
//! Each act is a `supervisor_pushes` row ([`RELAUNCH_KIND`], [`WAIT_AUDIT_KIND`], [`UNDELIVERED_KIND`],
//! [`UNCHECKED_WAIT_KIND`]): what bounds the relaunches and makes the others said once.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::github::CheckState;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::push::{Push, PushDeps, Record, record};
use super::tickets::{LiveState, NUDGE_KIND};
use crate::config::stored::{
    RELAUNCH_WINDOW_MINUTES, RELAUNCH_WINDOW_SETTING, STUCK_MINUTES, STUCK_SETTING,
    UNDELIVERED_MINUTES, UNDELIVERED_SETTING,
};
use crate::daemon::boot::OpenSwarm;
use crate::future::BoxFuture;
use crate::idleness::cases::Case;
use crate::idleness::records::{clear_broken, open_broken};
use crate::locks::lock;
use crate::merge::ci::{gating_checks, is_ignored, slot_ci};
use crate::merge::gh::ignored_checks;
use crate::merge::post_merge::TOLD;
use crate::merge::slots::{self, MERGED_TS_SQL, Slot, SlotState};
use crate::notice::{Notice, OVERLORD, tell, tell_main};
use crate::rpc::Backend;
use crate::sha::short;
use crate::store::asks::{pending_asks, pending_handoff};
use crate::store::blockers::{self, BlockerKind, BlockerRow};
use crate::store::sessions::main_name;
use crate::store::stored::stored_minutes;
use crate::store::task_deps;
use crate::store::task_link_checks::{TrunkCiKind, trunk_of_tasks};
use crate::store::task_links::{LinkRow, LinkState, links_of};
use crate::store::tickets::HEAD_TICKET_SQL;
use crate::swarm::set_model::{SetModelOptions, restart_session};

/// How long a session must read dead, from its first sighting, before it is relaunched: the session host's own
/// restart backoff, a start under way and overlordd's restore after a restart all end well inside it.
pub const DEAD_CONFIRM_SECONDS: f64 = 180.0;
/// The cause of the broken-agent card a session dead again within the relaunch window opens.
pub const DIED_AGAIN_CAUSE: &str = "agent-died-again";
/// The push kind of a relaunch, sent or failed.
pub const RELAUNCH_KIND: &str = "relaunch";
/// The push kind of a timeout wait ended on a red fact.
pub const WAIT_AUDIT_KIND: &str = "wait-audit";
/// The push kind of a merged ticket's red push pipeline told.
pub const UNDELIVERED_KIND: &str = "undelivered";
/// How long an open polled wait card may sit with `checks == 0` before the supervisor flags it as never running
/// (five rounds of the 60 s boot loop).
pub const UNCHECKED_WAIT_SECONDS: f64 = 300.0;
/// The cause of the broken-infra card an unscheduled or never-checked wait opens.
pub const UNCHECKED_WAIT_CAUSE: &str = "wait-never-checked";
/// The push kind of an unchecked-wait alert sent to the main session (recorded under `wait-audit` with a distinct
/// `unchecked:B<id>` mark so it shares the `supervisor_pushes.kind` constraint without a schema migration).
pub const UNCHECKED_WAIT_KIND: &str = WAIT_AUDIT_KIND;

/// Relaunch a session's agent: production's is [`SwarmRelaunch`].
pub trait Relaunch: Send + Sync {
    /// Start `name`'s agent again on its recorded session file and model, as `session_restart --force` does.
    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()>;
}

/// [`Relaunch`] through a swarm opened for each relaunch: `swarm::set_model::restart_session` with `force`.
pub struct SwarmRelaunch(pub OpenSwarm);

impl std::fmt::Debug for SwarmRelaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SwarmRelaunch")
    }
}

impl Relaunch for SwarmRelaunch {
    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let swarm = (self.0)()?;
            let options = SetModelOptions {
                force: true,
                ..SetModelOptions::default()
            };
            restart_session(&swarm, key, name, None, &options).await?;
            Ok(())
        })
    }
}

/// A [`Relaunch`] for tests: records each relaunch as `<key> <name>`, refusing them all when `refuse` is set.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct FakeRelaunch {
    pub calls: Mutex<Vec<String>>,
    pub refuse: bool,
}

#[cfg(test)]
impl FakeRelaunch {
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }
}

#[cfg(test)]
impl Relaunch for FakeRelaunch {
    fn relaunch<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            lock(&self.calls).push(format!("{key} {name}"));
            if self.refuse {
                return Err(Error::refused(format!("{name}: no session recorded")));
            }
            Ok(())
        })
    }
}

/// When each session was first read dead, by `(workspace, session)`: what [`DEAD_CONFIRM_SECONDS`] is counted from.
/// Kept by the supervisor's job handler across passes; an overlordd restart starts it empty, so nothing is relaunched
/// on a restart's first pass.
#[derive(Debug, Default)]
pub struct DeadSeen(Mutex<HashMap<(String, String), f64>>);

impl DeadSeen {
    /// When `session` was first read dead, recording `now` when this is the first time.
    fn first(&self, key: &str, session: &str, now: f64) -> f64 {
        *lock(&self.0)
            .entry((key.to_owned(), session.to_owned()))
            .or_insert(now)
    }

    fn forget(&self, key: &str, session: &str) {
        lock(&self.0).remove(&(key.to_owned(), session.to_owned()));
    }
}

/// What the stall checks act through.
#[derive(Clone, Copy)]
pub struct StallSeams<'a> {
    pub relaunch: &'a dyn Relaunch,
    pub dead: &'a DeadSeen,
}

impl std::fmt::Debug for StallSeams<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StallSeams")
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

/// One open ticket held by a session, as the checks read it.
#[derive(Debug, Clone)]
struct Held {
    slug: String,
    id: Option<String>,
    session: String,
    pane: Option<String>,
    /// The session is the main session or retired: never relaunched.
    exempt: bool,
    /// The session is the main session: told once where a worker's ticket also tells the main session.
    main: bool,
    /// Its newest merge, none while none merged.
    merged_ts: Option<f64>,
    cards: Vec<BlockerRow>,
    links: Vec<LinkRow>,
}

impl Held {
    /// The user or the main session parked it, or its node is away: nothing relaunches or wakes it.
    fn parked(&self) -> bool {
        self.cards.iter().any(|c| {
            c.kind == BlockerKind::Parked
                || (c.kind == BlockerKind::Wait
                    && matches!(Case::parse(&c.name), Ok(Case::NodeOnline)))
        })
    }

    /// Its open waits, when every one is a `timeout` card; empty otherwise.
    fn timeout_only(&self) -> Vec<&BlockerRow> {
        let waits: Vec<&BlockerRow> = self
            .cards
            .iter()
            .filter(|c| c.kind == BlockerKind::Wait)
            .collect();
        if waits
            .iter()
            .all(|c| matches!(Case::parse(&c.name), Ok(Case::Timeout)))
        {
            waits
        } else {
            Vec::new()
        }
    }

    /// Every pull request it links merged, at least one.
    fn all_merged(&self) -> bool {
        self.links.iter().any(|l| l.state == LinkState::Merged)
            && !self.links.iter().any(LinkRow::left)
    }
}

/// Workspace `key`'s open tickets held by a session, oldest first (a session's first one is its head), with their
/// cards and links.
fn held(db: &Db, key: &str) -> Result<Vec<Held>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT s.slug, s.id, s.session, a.pane, (a.main = 1 OR a.retired_ts IS NOT NULL), {MERGED_TS_SQL}, a.main = 1
           FROM subjects s JOIN sessions a ON a.workspace=s.workspace AND a.name=s.session
          WHERE s.workspace=?1 AND {}
          ORDER BY s.created_ts, s.slug",
        crate::store::tickets::HELD_OPEN_TICKET_SQL
    ))?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, Option<f64>>(5)?,
                r.get::<_, bool>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(slug, id, session, pane, exempt, merged_ts, main)| {
            Ok(Held {
                cards: blockers::open_of(db, key, &slug)?,
                links: links_of(db, key, &slug)?,
                pane: pane.filter(|p| !p.is_empty()),
                slug,
                id,
                session,
                exempt,
                main,
                merged_ts,
            })
        })
        .collect()
}

/// What the checks run on: the pass's db, workspace, clock and notifier (as [`PushDeps`]), the session host and the
/// seams.
#[derive(Clone, Copy)]
pub struct StallDeps<'a> {
    pub push: PushDeps<'a>,
    pub rpc: &'a dyn Backend,
    pub seams: StallSeams<'a>,
}

impl std::fmt::Debug for StallDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StallDeps")
            .field("key", &self.push.key)
            .field("now", &self.push.now)
            .finish_non_exhaustive()
    }
}

/// Run the checks on workspace `d.push.key`; the pushes they made. A check that fails is logged and the next one
/// runs.
pub async fn check_stalls(d: &StallDeps<'_>) -> Result<Vec<Push>, Error> {
    let tickets = held(&lock(d.push.db), d.push.key)?;
    let mut pushed = Vec::new();
    for (what, out) in [
        ("relaunch", relaunch_dead(d, &tickets).await),
        ("timeout audit", audit_timeouts(d, &tickets).await),
        ("undelivered", tell_undelivered(d, &tickets).await),
        ("unchecked waits", audit_unchecked_waits(d).await),
    ] {
        match out {
            Ok(p) => pushed.extend(p),
            Err(e) => tracing::info!("supervisor pass {}: {what}: {}", d.push.key, e.message()),
        }
    }
    Ok(pushed)
}

const REVIEW_STALLED_KIND: &str = "stalled";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReviewAction {
    Nudge,
    Stall,
}

struct ReviewDue {
    id: Option<String>,
    main: bool,
    pull: String,
    action: ReviewAction,
    mark: String,
    reason: String,
}

/// The engine can open a merge wait for a later ready slot whose `depends` names this preparing slot.
/// That wait is a consequence of this review still being needed, not an instruction to leave the review alone.
fn waits_on_this_review(db: &Db, slot: &Slot, card: &BlockerRow) -> Result<bool, Error> {
    if card.raised_by != OVERLORD || !matches!(Case::parse(&card.name), Ok(Case::PrMerged)) {
        return Ok(false);
    }
    // Unlike a declared `pr-merged` wait, the engine targets the dependent slot's exact GitHub PR.
    let Some((repo, pr)) = card
        .target
        .as_deref()
        .and_then(|url| url.strip_prefix("https://github.com/"))
        .and_then(|path| path.rsplit_once("/pull/"))
    else {
        return Ok(false);
    };
    let Ok(pr) = pr.parse() else {
        return Ok(false);
    };
    Ok(
        slots::slot_of_pr(db, &slot.workspace, repo, pr)?.is_some_and(|dependent| {
            dependent.state == SlotState::Ready
                && dependent.slug == slot.slug
                && dependent.session == slot.session
                && dependent.ordered_ts > slot.ordered_ts
                && dependent.depends.contains(&slot.slot_no)
        }),
    )
}

fn declared_review_hold(db: &Db, slot: &Slot) -> Result<bool, Error> {
    let (key, slug) = (slot.workspace.as_str(), slot.slug.as_str());
    if !pending_asks(db, std::slice::from_ref(&slot.session))?.is_empty()
        || pending_handoff(db, key, slug)?
        || !task_deps::open_of(db, key, slug)?.is_empty()
    {
        return Ok(true);
    }
    for card in blockers::open_of(db, key, slug)? {
        match card.kind {
            BlockerKind::Parked => return Ok(true),
            BlockerKind::Wait if !waits_on_this_review(db, slot, &card)? => return Ok(true),
            _ => {}
        }
    }
    Ok(false)
}

/// Review nudges are remembered for the lifetime of the slot's target, not the general nudge throttle window.
fn review_action(
    db: &Db,
    d: &PushDeps<'_>,
    candidate: &Slot,
    after: f64,
) -> Result<Option<ReviewDue>, Error> {
    // Previous deliveries may have changed the slot. The snapshot only selects candidates, never a notice's target.
    let Some(slot) = slots::slot_of_no(db, d.key, candidate.slot_no)?.filter(|s| {
        s.state == SlotState::Preparing
            && s.hold.is_none()
            && s.slug == candidate.slug
            && s.session == candidate.session
    }) else {
        return Ok(None);
    };
    let Some(pr) = slot.pr else {
        return Ok(None);
    };
    let assignment = db
        .conn()
        .query_row(
            &format!(
                "SELECT s.id, h.main = 1, a.incarnation, a.epoch
                   FROM ticket_assignments a JOIN subjects s USING (workspace, slug)
                   JOIN sessions h ON h.workspace=s.workspace AND h.name=s.session
                  WHERE s.workspace=?1 AND s.slug=?2 AND s.session=?3 AND s.closed_ts IS NULL
                    AND (h.main=1 OR h.retired_ts IS NULL) AND {HEAD_TICKET_SQL}"
            ),
            params![d.key, slot.slug, slot.session],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((id, main, incarnation, epoch)) = assignment else {
        return Ok(None);
    };
    // A failing check on this head takes precedence over review even before its CI nudge is due.
    if slot_ci(db, d.key, slot.slot_no)?.is_some_and(|ci| !ci.red_on(&slot.head_sha).is_empty()) {
        return Ok(None);
    }
    let Some(reason) = slots::review_missing(db, d.key, &slot)? else {
        return Ok(None);
    };
    if declared_review_hold(db, &slot)? {
        return Ok(None);
    }
    let base = slots::review_merge_base(db, &slot)?;
    let mark = format!(
        "review:{incarnation}:{epoch}:{}:{}#{pr}:{}:{}",
        slot.slot_no,
        slot.repo.to_ascii_lowercase(),
        slot.head_sha,
        base.as_deref().unwrap_or("?")
    );
    let nudged = db.conn().query_row(
        "SELECT MIN(ts) FROM supervisor_pushes
          WHERE workspace=?1 AND kind=?2 AND slug=?3 AND mark=?4",
        params![d.key, NUDGE_KIND, slot.slug, mark],
        |r| r.get::<_, Option<f64>>(0),
    )?;
    let action = if let Some(at) = nudged {
        if d.now - at < after || pushed_before(db, d.key, REVIEW_STALLED_KIND, &slot.slug, &mark)? {
            return Ok(None);
        }
        ReviewAction::Stall
    } else {
        ReviewAction::Nudge
    };
    Ok(Some(ReviewDue {
        id,
        main,
        pull: slot.name(),
        action,
        mark,
        reason,
    }))
}

pub(super) async fn check_reviews(
    d: &PushDeps<'_>,
    earlier_pushes: &[Push],
) -> Result<Vec<Push>, Error> {
    if !d.observed.states.values().any(|s| *s == LiveState::Idle) {
        return Ok(Vec::new());
    }
    let (after, slots) = {
        let db = lock(d.db);
        if workspace_stopped(&db, d.key)? {
            return Ok(Vec::new());
        }
        (
            stored_minutes(&db, d.key, STUCK_SETTING, STUCK_MINUTES)?,
            slots::live_slots(&db, d.key)?,
        )
    };
    let mut nudged: BTreeSet<&str> = earlier_pushes
        .iter()
        .filter(|p| p.kind == NUDGE_KIND)
        .map(|p| p.to.as_str())
        .collect();
    let mut pushed = Vec::new();
    for slot in slots.iter().filter(|s| s.state == SlotState::Preparing) {
        if d.observed.states.get(&slot.session) != Some(&LiveState::Idle) {
            continue;
        }
        let due = review_action(&lock(d.db), d, slot, after)?;
        let Some(ReviewDue {
            id,
            main,
            pull,
            action,
            mark,
            reason,
        }) = due
        else {
            continue;
        };
        let lead;
        let (kind, tag, subject, text, to, notify) = match action {
            ReviewAction::Nudge if nudged.insert(slot.session.as_str()) => (
                NUDGE_KIND,
                slot.slug.as_str(),
                format!("needs review: {pull}"),
                format!("{pull}: {reason}."),
                slot.session.as_str(),
                true,
            ),
            ReviewAction::Nudge => continue,
            ReviewAction::Stall => {
                lead = main_name(&lock(d.db), d.key)?;
                (
                    REVIEW_STALLED_KIND,
                    "supervisor",
                    format!("stalled review: {pull}"),
                    format!(
                        "{pull} still needs review after nudging {}: {reason}.",
                        slot.session
                    ),
                    lead.as_str(),
                    !main,
                )
            }
        };
        let notice = Notice {
            tag,
            subject: &subject,
            from: OVERLORD,
            body: &text,
        };
        if notify && let Err(e) = tell(d.notify, to, &notice).await {
            tracing::info!("supervisor: {pull} {subject} not told: {}", e.message());
            continue;
        }
        // An idle main owner is reported in the supervisor pass itself, not woken a second time.
        pushed.push(record(
            d,
            Record {
                id: id.as_deref(),
                kind,
                slug: &slot.slug,
                session: Some(&slot.session),
                mark: &mark,
                text,
            },
            to,
        )?);
    }
    Ok(pushed)
}

// ── 1. dead holders ─────────────────────────────────────────────────────────────────────────────────────────────────

/// What the session host says of a pane's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AgentRead {
    /// Its child runs (a hibernated session reads running).
    Running,
    /// Gone, and why.
    Dead(String),
    /// The host did not answer, or knows the pane with no status: nothing is concluded.
    Unknown,
}

async fn read_agent(rpc: &dyn Backend, pane: &str) -> AgentRead {
    let reply = match rpc.status(pane).await {
        Ok(reply) => reply,
        Err(e) => {
            tracing::info!("supervisor: status {pane}: {}", e.message());
            return AgentRead::Unknown;
        }
    };
    if !reply.known {
        return AgentRead::Dead(format!(
            "the session host no longer knows its pane `{pane}`"
        ));
    }
    match reply.status {
        None => AgentRead::Unknown,
        Some(status) if status.running => AgentRead::Running,
        Some(status) => AgentRead::Dead(status.failed.map_or_else(
            || "its agent process exited".to_owned(),
            |why| {
                format!(
                    "its agent process exited and the session host stopped restarting it: {why}"
                )
            },
        )),
    }
}

/// When overlord last relaunched `session`, if ever.
fn last_relaunch(db: &Db, key: &str, session: &str) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(ts) FROM supervisor_pushes WHERE workspace=?1 AND kind=?2 AND session=?3",
            params![key, RELAUNCH_KIND, session],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

fn workspace_stopped(db: &Db, key: &str) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT stopped_ts IS NOT NULL FROM workspaces WHERE key=?",
            [key],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(true))
}

/// Relaunch each session holding an open ticket whose agent read dead for [`DEAD_CONFIRM_SECONDS`]; see the module doc.
async fn relaunch_dead(d: &StallDeps<'_>, tickets: &[Held]) -> Result<Vec<Push>, Error> {
    let (key, now) = (d.push.key, d.push.now);
    if workspace_stopped(&lock(d.push.db), key)? {
        return Ok(Vec::new());
    }
    let mut by_session: BTreeMap<&str, Vec<&Held>> = BTreeMap::new();
    for t in tickets {
        by_session.entry(t.session.as_str()).or_default().push(t);
    }
    let mut pushed = Vec::new();
    for (session, held) in by_session {
        let Some(head) = held.first() else {
            continue;
        };
        let Some(pane) = head.pane.as_deref() else {
            continue;
        };
        if head.exempt || held.iter().any(|t| t.parked()) {
            d.seams.dead.forget(key, session);
            continue;
        }
        let why = match read_agent(d.rpc, pane).await {
            AgentRead::Dead(why) => why,
            AgentRead::Unknown => continue,
            AgentRead::Running => {
                d.seams.dead.forget(key, session);
                let db = lock(d.push.db);
                for t in &held {
                    clear_broken(&db, key, &t.slug, DIED_AGAIN_CAUSE, now)?;
                }
                continue;
            }
        };
        // The death counts from its first sighting: the confirmation delay never shortens the relaunch window.
        let died = d.seams.dead.first(key, session, now);
        if now - died < DEAD_CONFIRM_SECONDS {
            continue;
        }
        if held.iter().any(|t| {
            t.cards
                .iter()
                .any(|c| c.kind == BlockerKind::BrokenAgent && c.name == DIED_AGAIN_CAUSE)
        }) {
            continue;
        }
        let window = stored_minutes(
            &lock(d.push.db),
            key,
            RELAUNCH_WINDOW_SETTING,
            RELAUNCH_WINDOW_MINUTES,
        )?;
        let last = last_relaunch(&lock(d.push.db), key, session)?;
        if let Some(last) = last
            && died - last < window
        {
            let prose = format!(
                "{session}'s agent is gone again ({why}), {} min after overlord relaunched it at {}: overlord stops \
                 relaunching it. Find why it dies (its session file's tail), then restart it by hand (`session_restart`).",
                minutes(died - last),
                iso(Some(last)).unwrap_or_default()
            );
            open_broken(
                &lock(d.push.db),
                key,
                &head.slug,
                BlockerKind::BrokenAgent,
                DIED_AGAIN_CAUSE,
                &prose,
                Some(&why),
                now,
            )?;
            d.seams.dead.forget(key, session);
            continue;
        }
        d.seams.dead.forget(key, session);
        pushed.push(relaunch_one(d, head, &why).await?);
    }
    Ok(pushed)
}

/// Relaunch `head`'s session, record it (a failure too: it bounds the next try), and tell the session in its own chat.
async fn relaunch_one(d: &StallDeps<'_>, head: &Held, why: &str) -> Result<Push, Error> {
    let session = head.session.as_str();
    let outcome = d.seams.relaunch.relaunch(d.push.key, session).await;
    let text = match &outcome {
        Ok(()) => format!("{session} relaunched: {why}"),
        Err(e) => format!("{session} not relaunched ({why}): {}", e.message()),
    };
    let push = record(
        &d.push,
        Record {
            id: head.id.as_deref(),
            kind: RELAUNCH_KIND,
            slug: &head.slug,
            session: Some(session),
            mark: why,
            text,
        },
        session,
    )?;
    match outcome {
        Ok(()) => {
            let body = format!(
                "Your agent process was gone ({why}), with your task still open: overlord relaunched it on your session \
                 file. Take your next step, or record your stop (a question, a wait, a close). Dead again within \
                 `supervisor.relaunch-window-minutes`, you are not relaunched: a broken-agent card opens instead."
            );
            let notice = Notice {
                tag: &head.slug,
                subject: "relaunched: your agent had died",
                from: OVERLORD,
                body: &body,
            };
            if let Err(e) = tell(d.push.notify, session, &notice).await {
                tracing::info!(
                    "supervisor: {session} relaunched, not told: {}",
                    e.message()
                );
            }
        }
        Err(e) => tracing::info!("supervisor: {session} not relaunched: {}", e.message()),
    }
    Ok(push)
}

#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a few minutes, far inside i64"
)]
fn minutes(seconds: f64) -> i64 {
    (seconds / 60.0).round() as i64
}

// ── 2. timeout audit ────────────────────────────────────────────────────────────────────────────────────────────────

/// A red fact a ticket could wait on: `mark` its stable key, `line` what a notice says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedFact {
    pub mark: String,
    pub line: String,
}

/// `repo`#`base` of link `link_id` among `links`.
fn base_of(links: &[LinkRow], link_id: i64) -> Option<&LinkRow> {
    links.iter().find(|l| l.link_id == link_id)
}

/// The red push pipeline checks of `t`'s merged links on their base: `merge.ignored-checks` left out.
fn push_reds(db: &Db, key: &str, t: &Held, ignored: &[String]) -> Result<Vec<RedFact>, Error> {
    let trunk = trunk_of_tasks(db, key, std::slice::from_ref(&t.slug))?;
    let mut reds = Vec::new();
    for (link_id, kinds) in &trunk {
        let Some(link) = base_of(&t.links, *link_id) else {
            continue;
        };
        for k in kinds.iter().filter(|k| k.kind == TrunkCiKind::Main) {
            for c in k
                .checks
                .iter()
                .filter(|c| c.state == CheckState::Fail && !is_ignored(ignored, &c.check.name))
            {
                let step = c.step.as_deref().map_or_else(
                    || "its failed step was not read".to_owned(),
                    |s| format!("failed step `{s}`"),
                );
                reds.push(RedFact {
                    mark: format!("push {} {}", k.sha, c.check.name),
                    line: format!(
                        "push pipeline on {}@{} ({}, after #{}): `{}` red, {step}: {}",
                        link.repo,
                        link.base,
                        short(&k.sha),
                        link.pr.unwrap_or_default(),
                        c.check.name,
                        c.check.url
                    ),
                });
            }
        }
    }
    reds.sort_by(|a, b| a.mark.cmp(&b.mark));
    Ok(reds)
}

/// The red gating checks of `t`'s open pull requests' heads.
fn pr_reds(db: &Db, key: &str, t: &Held) -> Result<Vec<RedFact>, Error> {
    let mut reds = Vec::new();
    for link in t.links.iter().filter(|l| l.left()) {
        let (Some(pr), Some((head, checks))) = (link.pr, gating_checks(db, key, link.link_id)?)
        else {
            continue;
        };
        for c in checks.iter().filter(|c| c.state == CheckState::Fail) {
            let step = c
                .step
                .as_deref()
                .map_or_else(String::new, |s| format!(", failed step `{s}`"));
            reds.push(RedFact {
                mark: format!("pr {} {}", head, c.check.name),
                line: format!(
                    "pull request {}#{pr} ({}): `{}` red{step}: {}",
                    link.repo,
                    short(&head),
                    c.check.name,
                    c.check.url
                ),
            });
        }
    }
    Ok(reds)
}

/// The release pipelines told red on a commit holding one of `t`'s merges since `since` (`merge::post_merge`'s
/// [`TOLD`] events of its slots, `<sha> tag <check>`).
fn tag_reds(db: &Db, key: &str, slug: &str, since: f64) -> Result<Vec<RedFact>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT q.repo, e.detail FROM merge_event e
           JOIN merge_slot q ON q.workspace=e.workspace AND q.slot_no=e.slot_no
          WHERE e.workspace=?1 AND q.slug=?2 AND e.kind=?3 AND e.ts>=?4
          ORDER BY e.ts",
    )?;
    let rows = stmt
        .query_map(params![key, slug, TOLD, since], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut seen = BTreeSet::new();
    Ok(rows
        .into_iter()
        .filter_map(|(repo, detail)| {
            let detail = detail?;
            let (sha, rest) = detail.split_once(' ')?;
            let check = rest.strip_prefix("tag ")?;
            seen.insert(format!("tag {sha} {check}")).then(|| RedFact {
                mark: format!("tag {sha} {check}"),
                line: format!("release pipeline on {repo} ({}): `{check}` red", short(sha)),
            })
        })
        .collect())
}

/// Every red fact ticket `t` could wait on, from what overlord stores: its open pull requests' red checks, its merges'
/// red push pipelines, and the release pipelines told red since `since`.
fn reds_of(db: &Db, key: &str, t: &Held, since: f64) -> Result<Vec<RedFact>, Error> {
    let ignored = ignored_checks(db, key)?;
    let mut reds = pr_reds(db, key, t)?;
    reds.extend(push_reds(db, key, t, &ignored)?);
    reds.extend(tag_reds(db, key, &t.slug, since)?);
    Ok(reds)
}

/// Whether a push of `kind` with `mark` was recorded on `slug`.
fn pushed_before(db: &Db, key: &str, kind: &str, slug: &str, mark: &str) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM supervisor_pushes WHERE workspace=?1 AND kind=?2 AND slug=?3 AND mark=?4 LIMIT 1",
            params![key, kind, slug, mark],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// End the timeout-only waits of a ticket with a pull request once a red fact stands; see the module doc.
async fn audit_timeouts(d: &StallDeps<'_>, tickets: &[Held]) -> Result<Vec<Push>, Error> {
    let (key, now) = (d.push.key, d.push.now);
    let mut pushed = Vec::new();
    for t in tickets {
        let waits = t.timeout_only();
        if waits.is_empty() || t.parked() || !t.links.iter().any(|l| l.pr.is_some()) {
            continue;
        }
        let since = waits
            .iter()
            .map(|c| c.raised_ts)
            .fold(f64::INFINITY, f64::min);
        let (reds, mark) = {
            let db = lock(d.push.db);
            let reds = reds_of(&db, key, t, since)?;
            if reds.is_empty() {
                continue;
            }
            let mark = reds
                .iter()
                .map(|r| r.mark.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            if pushed_before(&db, key, WAIT_AUDIT_KIND, &t.slug, &mark)? {
                continue;
            }
            (reds, mark)
        };
        let outcome = format!("red: {}", reds.first().map_or("", |r| r.line.as_str()));
        let mut ended = Vec::new();
        for card in &waits {
            if blockers::clear(&lock(d.push.db), key, card.id, "overlord", &outcome, now)? {
                ended.push(format!("B{}", card.id));
            }
        }
        if ended.is_empty() {
            continue;
        }
        let lines: Vec<String> = reds.iter().map(|r| format!("- {}", r.line)).collect();
        let body = format!(
            "Your timeout wait hid a red fact, so overlord ended it ({}):\n{}\n\nFix what is red and push, or wait on the \
             real signal (`pr-checks-done`, `trunk-checks-done`, `run-done`), never a timeout.",
            ended.join(", "),
            lines.join("\n")
        );
        let subject = format!("{} timeout ended: red", ended.join(" "));
        let notice = Notice {
            tag: &t.slug,
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        // The cards ended either way: the facts stay on the board, and a holder told later reads them there.
        match tell(d.push.notify, &t.session, &notice).await {
            Ok(()) => {
                let db = lock(d.push.db);
                for card in waits
                    .iter()
                    .filter(|c| ended.contains(&format!("B{}", c.id)))
                {
                    blockers::mark_woken(&db, key, card.id, now)?;
                }
            }
            Err(e) => tracing::info!(
                "supervisor: {} timeout audit not told: {}",
                t.slug,
                e.message()
            ),
        }
        pushed.push(record(
            &d.push,
            Record {
                id: t.id.as_deref(),
                kind: WAIT_AUDIT_KIND,
                slug: &t.slug,
                session: Some(&t.session),
                mark: &mark,
                text: outcome,
            },
            &t.session,
        )?);
    }
    Ok(pushed)
}

// ── 3. merged, not delivered ────────────────────────────────────────────────────────────────────────────────────────

/// Wake the session and the main session of each ticket merged and still open past `supervisor.undelivered-minutes`
/// with a red push pipeline on its base, once per (commit, check).
async fn tell_undelivered(d: &StallDeps<'_>, tickets: &[Held]) -> Result<Vec<Push>, Error> {
    let (key, now) = (d.push.key, d.push.now);
    let after = stored_minutes(
        &lock(d.push.db),
        key,
        UNDELIVERED_SETTING,
        UNDELIVERED_MINUTES,
    )?;
    let mut pushed = Vec::new();
    for t in tickets {
        if t.parked() || !t.all_merged() || t.merged_ts.is_none_or(|at| now - at < after) {
            continue;
        }
        let fresh: Vec<RedFact> = {
            let db = lock(d.push.db);
            let ignored = ignored_checks(&db, key)?;
            push_reds(&db, key, t, &ignored)?
                .into_iter()
                .map(|r| {
                    Ok((
                        pushed_before(&db, key, UNDELIVERED_KIND, &t.slug, &r.mark)?,
                        r,
                    ))
                })
                .collect::<Result<Vec<_>, Error>>()?
                .into_iter()
                .filter_map(|(told, r)| (!told).then_some(r))
                .collect()
        };
        if fresh.is_empty() {
            continue;
        }
        let lines: Vec<String> = fresh.iter().map(|r| format!("- {}", r.line)).collect();
        let since = minutes(now - t.merged_ts.unwrap_or(now));
        let session_body = format!(
            "Every pull request of your task merged {since} min ago, and it is not delivered: the push pipeline on its \
             base is red.\n{}\n\nFix it in a new pull request if your change caused it, else tell the main session; then \
             take the delivery's next step (build, deploy, live check) or close the task.",
            lines.join("\n")
        );
        let notice = Notice {
            tag: &t.slug,
            subject: "merged, not delivered: push pipeline red",
            from: OVERLORD,
            body: &session_body,
        };
        if let Err(e) = tell(d.push.notify, &t.session, &notice).await {
            tracing::info!(
                "supervisor: {} undelivered not told: {}",
                t.slug,
                e.message()
            );
            continue;
        }
        let main_body = format!(
            "{} {} merged {since} min ago and is still open with a red push pipeline; {} was woken.\n{}",
            t.id.as_deref().unwrap_or("null"),
            t.slug,
            t.session,
            lines.join("\n")
        );
        let main_subject = format!(
            "undelivered: {} {}",
            t.id.as_deref().unwrap_or("null"),
            t.slug
        );
        let main_notice = Notice {
            tag: "supervisor",
            subject: &main_subject,
            from: OVERLORD,
            body: &main_body,
        };
        if !t.main
            && let Err(e) = tell_main(d.push.notify, d.push.db, key, &main_notice).await
        {
            tracing::info!(
                "supervisor: {} undelivered not told to the main session: {}",
                t.slug,
                e.message()
            );
        }
        for r in fresh {
            pushed.push(record(
                &d.push,
                Record {
                    id: t.id.as_deref(),
                    kind: UNDELIVERED_KIND,
                    slug: &t.slug,
                    session: Some(&t.session),
                    mark: &r.mark,
                    text: r.line,
                },
                &t.session,
            )?);
        }
    }
    Ok(pushed)
}

// ── 4. unchecked waits ──────────────────────────────────────────────────────────────────────────────────────────────

/// Why an open `wait` card (or a `parked` card watching a probe) `c` is flagged as never running, or `None` when it is
/// healthy (scheduled in the future, awaiting review, or checked at least once).
fn unchecked_reason(db: &Db, key: &str, c: &BlockerRow, now: f64) -> Result<Option<String>, Error> {
    let case = match c.kind {
        BlockerKind::Wait => match Case::parse(&c.name) {
            Ok(case) => case,
            Err(_) => {
                return Ok(Some(format!(
                    "B{} has unknown wait case `{}` and cannot be evaluated",
                    c.id, c.name
                )));
            }
        },
        BlockerKind::Parked => match Case::parse(&c.name) {
            Ok(case @ Case::Probe(_)) => case,
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    // Event-backed waits report source availability on their card; a quiet source is not an unrun probe.
    if case.family() == crate::idleness::cases::Family::Event {
        return Ok(None);
    }
    if let Case::Probe(probe_name) = &case {
        let Some(condition) = crate::conditions::watch::lookup(db, key, probe_name)? else {
            return Ok(Some(format!(
                "B{} wait-{probe_name} references missing condition `{probe_name}`",
                c.id
            )));
        };
        if !condition.runnable() {
            // A pending custom probe legitimately has `next_ts = NULL` until the main session reviews it.
            return Ok(None);
        }
    }
    let due_at = if case.requires_next_ts() {
        let Some(due_at) = c.next_ts else {
            return Ok(Some(format!(
                "B{} {} has no `next_ts` and cannot run",
                c.id,
                case.slug()
            )));
        };
        due_at
    } else {
        c.raised_ts
    };
    if c.checks == 0 && now - due_at >= UNCHECKED_WAIT_SECONDS {
        return Ok(Some(format!(
            "B{} {} has checks = 0 at least {}m after its first check was due",
            c.id,
            case.slug(),
            minutes(UNCHECKED_WAIT_SECONDS)
        )));
    }
    Ok(None)
}

/// Flag open wait cards whose condition never runs (`checks == 0` past [`UNCHECKED_WAIT_SECONDS`], or a scheduled/probe
/// wait with `next_ts = NULL`): open a broken-infra [`UNCHECKED_WAIT_CAUSE`] card on the ticket and tell the main
/// session once per card; clear the broken-infra card once every wait on the ticket is healthy again.
async fn audit_unchecked_waits(d: &StallDeps<'_>) -> Result<Vec<Push>, Error> {
    let (key, now) = (d.push.key, d.push.now);
    let notices = {
        let db = lock(d.push.db);
        unchecked_wait_notices(&db, key, now)?
    };
    let mut pushed = Vec::new();
    for UncheckedWaitNotice {
        slug,
        ticket_id,
        session,
        card_id,
        reason,
        mark,
    } in notices
    {
        let subject = format!(
            "unchecked wait: {} {slug} B{card_id}",
            ticket_id.as_deref().unwrap_or("null")
        );
        let body = format!(
            "{reason}.\n\nThe wait card on {slug} is not running and may hold the ticket forever. Inspect it and \
             clear it with `blocker_clear` if needed."
        );
        let notice = Notice {
            tag: "supervisor",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        if let Err(e) = tell_main(d.push.notify, d.push.db, key, &notice).await {
            tracing::info!(
                "supervisor: {slug} unchecked wait B{card_id} not told to main session: {}",
                e.message()
            );
            continue;
        }
        pushed.push(record(
            &d.push,
            Record {
                id: ticket_id.as_deref(),
                kind: UNCHECKED_WAIT_KIND,
                slug: &slug,
                session: session.as_deref(),
                mark: &mark,
                text: reason,
            },
            "main",
        )?);
    }
    Ok(pushed)
}

struct UncheckedWaitNotice {
    slug: String,
    ticket_id: Option<String>,
    session: Option<String>,
    card_id: i64,
    reason: String,
    mark: String,
}

/// Read current cards after the other audits: a wait they just cleared cannot open an incident.
/// Assignment is irrelevant to whether Overlord can run a wait or clear its incident.
fn unchecked_wait_notices(db: &Db, key: &str, now: f64) -> Result<Vec<UncheckedWaitNotice>, Error> {
    let mut by_ticket: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
    for card in blockers::open_all(db, key)? {
        if card.kind == BlockerKind::BrokenInfra && card.name == UNCHECKED_WAIT_CAUSE {
            by_ticket.entry(card.slug).or_default();
        } else if let Some(reason) = unchecked_reason(db, key, &card, now)? {
            by_ticket
                .entry(card.slug)
                .or_default()
                .push((card.id, reason));
        }
    }
    let mut notices = Vec::new();
    let mut ticket = db.conn().prepare(
        "SELECT id, session FROM subjects WHERE workspace=?1 AND slug=?2 AND closed_ts IS NULL",
    )?;
    for (slug, bad) in by_ticket {
        let meta = ticket
            .query_row(params![key, slug], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                ))
            })
            .optional()?;
        let Some((ticket_id, session)) = meta else {
            continue;
        };
        if bad.is_empty() {
            clear_broken(db, key, &slug, UNCHECKED_WAIT_CAUSE, now)?;
            continue;
        }
        let summary = bad
            .iter()
            .map(|(_, why)| why.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        let broken_id = open_broken(
            db,
            key,
            &slug,
            BlockerKind::BrokenInfra,
            UNCHECKED_WAIT_CAUSE,
            &summary,
            None,
            now,
        )?;
        blockers::set_text(db, key, broken_id, &summary, None)?;
        for (card_id, reason) in bad {
            let mark = format!("unchecked:B{card_id}");
            if !pushed_before(db, key, UNCHECKED_WAIT_KIND, &slug, &mark)? {
                notices.push(UncheckedWaitNotice {
                    slug: slug.clone(),
                    ticket_id: ticket_id.clone(),
                    session: session.clone(),
                    card_id,
                    reason,
                    mark,
                });
            }
        }
    }
    Ok(notices)
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use crate::notice::{Notify, RecordingNotify};
    use crate::store::tickets::{NewTicket, add};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::supervisor::push::send_due;
    use crate::supervisor::tickets::Observed;
    use overlord_db::testdb;

    const KEY: &str = "/test/supervisor-review";
    const STUCK: f64 = 15.0 * 60.0;
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const NEW_HEAD: &str = "2222222222222222222222222222222222222222";
    const BASE: &str = "3333333333333333333333333333333333333333";
    const NEW_BASE: &str = "4444444444444444444444444444444444444444";
    const NO_PUSHES: [Push; 0] = [];

    struct Fixture {
        db: Mutex<Db>,
        notify: RecordingNotify,
    }

    impl Fixture {
        #[expect(
            clippy::unwrap_used,
            reason = "a test workspace and ticket must be created"
        )]
        fn new() -> Self {
            let db = testdb();
            init_workspace(&db, KEY, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
            let this = Self {
                db: Mutex::new(db),
                notify: RecordingNotify::default(),
            };
            for worker in ["Owner", "Next"] {
                this.exec(
                    "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('worker', ?1, ?2, 1)",
                    worker,
                );
            }
            add(
                &lock(&this.db),
                KEY,
                &NewTicket {
                    slug: "ticket",
                    title: "Ticket",
                    body: "",
                    session: Some("Owner"),
                    repo: None,
                    worktree: None,
                    branch: None,
                    opened_by: None,
                    project: None,
                    follows: None,
                },
                1.0,
            )
            .unwrap();
            this.exec(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
                 VALUES (?1, 1, 'o/r', 'main', 9, 'ticket', 'Owner', ?2, 'preparing', 1, 1)",
                HEAD,
            );
            this
        }

        #[expect(clippy::unwrap_used, reason = "invalid fixture SQL must fail the test")]
        fn exec(&self, sql: &str, value: &str) {
            lock(&self.db)
                .conn()
                .execute(sql, params![KEY, value])
                .unwrap();
        }

        fn assign(&self, session: &str) {
            self.exec(
                "UPDATE subjects SET session=?2 WHERE workspace=?1 AND slug='ticket'",
                session,
            );
            self.exec(
                "UPDATE merge_slot SET session=?2 WHERE workspace=?1 AND slot_no=1",
                session,
            );
        }

        #[expect(
            clippy::unwrap_used,
            reason = "the fixture slot must have a review target"
        )]
        fn set_target(&self, head: &str, base: &str) {
            lock(&self.db)
                .conn()
                .execute(
                    "INSERT OR REPLACE INTO merge_review_targets (workspace, slot_no, repo, pr, head, base, base_tip, merge_base)
                     VALUES (?1, 1, 'o/r', 9, ?2, 'main', ?3, ?3)",
                    params![KEY, head, base],
                )
                .unwrap();
        }

        #[expect(
            clippy::unwrap_used,
            reason = "the fixture slot must have a recorded review"
        )]
        fn record_clean_review(&self) {
            let db = lock(&self.db);
            let slot = slots::slot_of_no(&db, KEY, 1).unwrap().unwrap();
            slots::test_record_review(
                &db,
                KEY,
                &slot,
                &slots::NewSelfReview {
                    sha: &slot.head_sha,
                    tool: slots::ReviewTool::OmpReview,
                    findings: 0,
                    summary: "Reviewed",
                    session: "Owner",
                },
                3.0,
            )
            .unwrap();
        }

        #[expect(
            clippy::unwrap_used,
            reason = "a failed supervisor pass must fail the test"
        )]
        async fn pass(&self, now: f64, session: &str, state: LiveState) -> Vec<Push> {
            let observed = Observed {
                states: BTreeMap::from([(session.to_owned(), state)]),
                ..Observed::default()
            };
            check_reviews(
                &PushDeps {
                    db: &self.db,
                    key: KEY,
                    now,
                    notify: &self.notify,
                    observed: &observed,
                },
                &[],
            )
            .await
            .unwrap()
        }

        #[expect(
            clippy::unwrap_used,
            reason = "assert that the pass returned exactly one push"
        )]
        async fn one_idle_push(&self, now: f64, session: &str) -> Push {
            let pushes = self.pass(now, session, LiveState::Idle).await;
            let [push] = <[Push; 1]>::try_from(pushes).unwrap();
            push
        }
    }

    #[tokio::test]
    async fn review_nudges_idle_owner_once_then_surfaces_stall_to_lead() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        assert_eq!(fx.pass(10.0, "Owner", LiveState::Working).await, NO_PUSHES);
        fx.exec(
            "UPDATE merge_slot SET hold_reason=?2 WHERE workspace=?1 AND slot_no=1",
            "held deliberately",
        );
        assert_eq!(fx.pass(20.0, "Owner", LiveState::Idle).await, NO_PUSHES);
        fx.exec(
            "UPDATE merge_slot SET hold_reason=NULLIF(?2, '') WHERE workspace=?1 AND slot_no=1",
            "",
        );
        let nudge = fx.one_idle_push(30.0, "Owner").await;
        assert_eq!(nudge.to, "Owner");
        assert!(nudge.text.contains("merge_review"));
        assert_eq!(fx.pass(40.0, "Owner", LiveState::Idle).await, NO_PUSHES);
        let stall = fx.one_idle_push(STUCK + 30.0, "Owner").await;
        assert_eq!(
            (stall.kind.as_str(), stall.to.as_str()),
            ("stalled", "Lead")
        );
        assert_eq!(
            fx.pass(8.0 * 86_400.0, "Owner", LiveState::Idle).await,
            NO_PUSHES
        );
        let sent = lock(&fx.notify.sent);
        assert_eq!(
            sent.iter().map(|(to, _)| to.as_str()).collect::<Vec<_>>(),
            ["Owner", "Lead"]
        );
    }

    #[tokio::test]
    async fn review_watchdog_only_nudges_and_escalates_the_fifo_head() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        // Same creation time as `ticket`: the slug decides which ticket runs first.
        fx.exec(
            "INSERT INTO subjects (workspace, slug, title, session, created_ts)
             VALUES (?1, 'ahead', 'Ahead', ?2, 1)",
            "Owner",
        );
        assert_eq!(fx.pass(10.0, "Owner", LiveState::Idle).await, NO_PUSHES);

        fx.exec(
            "UPDATE subjects SET session=?2 WHERE workspace=?1 AND slug='ahead'",
            "Next",
        );
        assert_eq!(fx.one_idle_push(20.0, "Owner").await.kind, "nudge");

        fx.exec(
            "UPDATE subjects SET session=?2 WHERE workspace=?1 AND slug='ahead'",
            "Owner",
        );
        assert_eq!(
            fx.pass(STUCK + 20.0, "Owner", LiveState::Idle).await,
            NO_PUSHES
        );

        fx.exec(
            "UPDATE subjects SET session=?2 WHERE workspace=?1 AND slug='ahead'",
            "Next",
        );
        let stall = fx.one_idle_push(STUCK + 30.0, "Owner").await;
        assert_eq!(stall.kind, "stalled");
        assert_eq!(stall.to, "Lead");
    }

    #[tokio::test]
    async fn replacement_slot_with_identical_review_target_gets_its_own_nudge() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        assert_eq!(fx.one_idle_push(10.0, "Owner").await.kind, "nudge");
        fx.exec(
            "UPDATE merge_slot SET state=?2 WHERE workspace=?1 AND slot_no=1",
            "cancelled",
        );
        fx.exec(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES (?1, 2, 'o/r', 'main', 9, 'ticket', 'Owner', ?2, 'preparing', 2, 2)",
            HEAD,
        );
        fx.exec(
            "INSERT INTO merge_review_targets (workspace, slot_no, repo, pr, head, base, base_tip, merge_base)
             SELECT workspace, 2, repo, pr, head, base, base_tip, merge_base
               FROM merge_review_targets WHERE workspace=?1 AND slot_no=1 AND head=?2",
            HEAD,
        );
        assert_eq!(fx.one_idle_push(STUCK + 10.0, "Owner").await.kind, "nudge");
    }

    #[tokio::test]
    #[expect(
        clippy::unwrap_used,
        reason = "invalid review fixtures must fail the test"
    )]
    async fn earlier_delivery_cannot_leave_later_review_candidates_stale() {
        #[derive(Debug)]
        struct AdvanceSlots<'a>(&'a Mutex<Db>);

        impl Notify for AdvanceSlots<'_> {
            fn notify<'a>(&'a self, session: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
                Box::pin(async move {
                    assert_eq!(session, "Lead", "must not nudge either stale slot");
                    let db = lock(self.0);
                    db.conn().execute(
                        "UPDATE merge_slot SET state='ready' WHERE workspace=?1 AND slot_no=2",
                        [KEY],
                    )?;
                    db.conn().execute(
                        "UPDATE merge_slot SET hold_reason='do not review yet' WHERE workspace=?1 AND slot_no=3",
                        [KEY],
                    )?;
                    Ok(())
                })
            }
        }

        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        assert_eq!(fx.one_idle_push(10.0, "Owner").await.kind, "nudge");
        fx.exec(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES (?1, 2, 'o/r', 'main', 10, 'ticket', 'Owner', ?2, 'preparing', 2, 2),
                    (?1, 3, 'o/r', 'main', 11, 'ticket', 'Owner', ?2, 'preparing', 3, 3)",
            HEAD,
        );
        let pushes = check_reviews(
            &PushDeps {
                db: &fx.db,
                key: KEY,
                now: STUCK + 10.0,
                notify: &AdvanceSlots(&fx.db),
                observed: &Observed {
                    states: BTreeMap::from([("Owner".to_owned(), LiveState::Idle)]),
                    ..Observed::default()
                },
            },
            &[],
        )
        .await
        .unwrap();
        let [stall] = <[Push; 1]>::try_from(pushes).unwrap();
        assert_eq!(stall.kind, "stalled");
    }

    #[tokio::test]
    async fn a_dependent_merge_watch_does_not_hide_review_but_an_explicit_stop_does() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        fx.exec(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha,
                                     state, ordered_ts, updated_ts, depends)
             VALUES (?1, 2, 'o/r', 'main', 10, 'ticket', 'Owner', ?2, 'ready', 2, 2, '[1]')",
            HEAD,
        );
        fx.exec(
            "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
             VALUES (?1, 'ticket', 'wait', ?2, 'https://github.com/o/r/pull/10',
                     'must land after slot #1', 'overlord', 3)",
            &Case::PrMerged.name(),
        );
        assert_eq!(fx.one_idle_push(10.0, "Owner").await.kind, "nudge");

        fx.exec(
            "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
             VALUES (?1, 'ticket', 'wait', ?2, 'deliberate wait', 'Owner', 11)",
            &Case::PrMerged.name(),
        );
        assert_eq!(
            fx.pass(STUCK + 10.0, "Owner", LiveState::Idle).await,
            NO_PUSHES
        );
    }

    #[tokio::test]
    #[expect(
        clippy::unwrap_used,
        reason = "invalid review fixtures must fail the test"
    )]
    async fn a_distinct_red_slot_and_review_give_the_owner_only_the_ci_nudge_this_pass() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        fx.exec(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES (?1, 2, 'o/r', 'main', 10, 'ticket', 'Owner', ?2, 'preparing', 2, 2)",
            NEW_HEAD,
        );
        fx.exec(
            "INSERT INTO task_links (workspace, slug, repo, base, pr, state, how, slot_no, seen_ts)
             VALUES (?1, ?2, 'o/r', 'main', 10, 'open', 'merge-slot', 2, 2)",
            "ticket",
        );
        crate::merge::ci::record_ci(
            &lock(&fx.db),
            KEY,
            2,
            NEW_HEAD,
            &[overlord_core::github::RollupItem {
                name: Some("linux-rust".to_owned()),
                status: Some("COMPLETED".to_owned()),
                conclusion: Some("FAILURE".to_owned()),
                ..overlord_core::github::RollupItem::default()
            }],
            2.0,
        )
        .unwrap();
        let d = PushDeps {
            db: &fx.db,
            key: KEY,
            now: STUCK,
            notify: &fx.notify,
            observed: &Observed {
                states: BTreeMap::from([("Owner".to_owned(), LiveState::Idle)]),
                ..Observed::default()
            },
        };
        let [ci] = <[Push; 1]>::try_from(send_due(&d).await.unwrap()).unwrap();
        assert!(ci.mark.starts_with("ci-red:"));
        assert_eq!(ci.to, "Owner");
        assert_eq!(check_reviews(&d, &[ci]).await.unwrap(), NO_PUSHES);
        assert_eq!(fx.one_idle_push(STUCK + 60.0, "Owner").await.kind, "nudge");
        let sent = lock(&fx.notify.sent);
        assert_eq!(
            sent.iter().map(|(to, _)| to.as_str()).collect::<Vec<_>>(),
            ["Owner", "Owner"]
        );
    }

    #[tokio::test]
    async fn review_nudge_follows_new_assignment_even_if_original_owner_returns() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        assert_eq!(fx.one_idle_push(10.0, "Owner").await.to, "Owner");
        fx.assign("Next");
        assert_eq!(fx.one_idle_push(20.0, "Next").await.to, "Next");
        fx.assign("Owner");
        assert_eq!(fx.one_idle_push(30.0, "Owner").await.to, "Owner");
        assert_eq!(fx.pass(40.0, "Owner", LiveState::Idle).await, NO_PUSHES);
    }

    #[tokio::test]
    async fn review_nudge_follows_a_new_base_and_head_and_stops_on_ready() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        assert_eq!(fx.one_idle_push(10.0, "Owner").await.kind, "nudge");
        fx.set_target(HEAD, NEW_BASE);
        assert_eq!(fx.one_idle_push(STUCK + 10.0, "Owner").await.kind, "nudge");
        fx.exec(
            "UPDATE merge_slot SET head_sha=?2 WHERE workspace=?1 AND slot_no=1",
            NEW_HEAD,
        );
        fx.set_target(NEW_HEAD, NEW_BASE);
        let head_nudge = fx.one_idle_push(STUCK + 20.0, "Owner").await;
        assert_eq!(head_nudge.kind, "nudge");
        assert!(head_nudge.text.contains("2222222"));
        fx.exec(
            "UPDATE merge_slot SET state=?2 WHERE workspace=?1 AND slot_no=1",
            "ready",
        );
        assert_eq!(
            fx.pass(2.0 * STUCK, "Owner", LiveState::Idle).await,
            NO_PUSHES
        );
    }

    #[tokio::test]
    async fn clean_review_suppresses_nudge_until_its_merge_base_changes() {
        let fx = Fixture::new();
        fx.record_clean_review();
        assert_eq!(fx.pass(10.0, "Owner", LiveState::Idle).await, NO_PUSHES);
        fx.set_target(HEAD, NEW_BASE);
        let nudge = fx.one_idle_push(20.0, "Owner").await;
        assert_eq!(nudge.to, "Owner");
        assert!(nudge.text.contains("merge_review"));
    }

    #[tokio::test]
    async fn main_owner_stall_is_reported_without_a_second_main_wake() {
        let fx = Fixture::new();
        fx.set_target(HEAD, BASE);
        fx.assign("Lead");
        assert_eq!(fx.one_idle_push(10.0, "Lead").await.to, "Lead");
        assert_eq!(fx.one_idle_push(STUCK + 10.0, "Lead").await.kind, "stalled");
        let sent = lock(&fx.notify.sent);
        assert_eq!(
            sent.iter().map(|(to, _)| to.as_str()).collect::<Vec<_>>(),
            ["Lead"]
        );
    }
}
