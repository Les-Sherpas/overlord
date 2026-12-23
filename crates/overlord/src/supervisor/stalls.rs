//! The supervisor's answers to a ticket that stalls with nobody looking: four checks each pass, none a model call, run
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
use crate::config::stored::{
    RELAUNCH_WINDOW_MINUTES, RELAUNCH_WINDOW_SETTING, UNDELIVERED_MINUTES, UNDELIVERED_SETTING,
};
use crate::daemon::boot::OpenSwarm;
use crate::future::BoxFuture;
use crate::idleness::cases::Case;
use crate::idleness::records::{clear_broken, open_broken};
use crate::locks::lock;
use crate::merge::ci::{gating_checks, is_ignored};
use crate::merge::gh::ignored_checks;
use crate::merge::post_merge::TOLD;
use crate::merge::slots::MERGED_TS_SQL;
use crate::notice::{Notice, OVERLORD, tell, tell_main};
use crate::rpc::Backend;
use crate::sha::short;
use crate::store::blockers::{self, BlockerKind, BlockerRow};
use crate::store::stored::stored_minutes;
use crate::store::task_link_checks::{TrunkCiKind, trunk_of_tasks};
use crate::store::task_links::{LinkRow, LinkState, links_of};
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

/// Run the four checks on workspace `d.push.key`; the pushes they made. A check that fails is logged and the next one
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
