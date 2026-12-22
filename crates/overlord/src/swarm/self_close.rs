//! A ticket that closes itself, on its own loop so a stalled pass elsewhere never holds it back. Only while the
//! workspace's `subjects.auto-close` is on
//! ([`crate::config::stored::auto_close`]); off (the default), nothing closes here: a merge wakes the session through its
//! task-link notice and the session closes its own ticket (`subject close`). Two kinds close here:
//! - a ticket whose every pull request link merged, whose session settled and that has no open ask, task link or card
//!   (`idleness::autoclose`): its work is done. A ticket may open several pull requests, so one merge closes nothing
//!   while another link is open; a card or link still open on it (a release to wait for, a follow-up) keeps it open.
//!   A hold cleared by hand (`blocker clear`: the main session, the user) keeps it open too until its idle session's
//!   activity moves past that clear: the holder takes a turn and sees its hold gone before overlord closes its ticket.
//!   An open `overlord-live` card alone holds nothing: the user's upgrade of overlordd may never come;
//! - a documentalist's ticket, which has no pull request: it closes once its session was idle
//!   `tickets.documentalist_close_after_idle` minutes, read only from what overlord already keeps (its session's
//!   profile and `last_activity_ts`, its merge slots).
//!
//! Both close through [`tickets::close`] then [`TicketHooks::closed`](super::tickets::TicketHooks::closed), as
//! `subject close` does, so every close hook runs.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;

use super::Swarm;
use crate::config::stored::{
    DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING, auto_close,
};
use crate::daemon::Loop;
use crate::daemon::boot::OpenSwarm;
use crate::idleness::autoclose::{self, Holder};
use crate::idleness::wake::{self, Recipient};
use crate::merge::slots::ticket_live_slot_sql;
use crate::store::asks::{handoff_end_unseen, pending_handoff};
use crate::store::stored::stored_int;
use crate::store::tickets::{self, Closed, OPEN_TICKET_SQL};
use crate::store::workspaces::workspace_keys;

/// How often the loop looks: a close lands at most this late after its idle wait ran out.
pub const SELF_CLOSE_TICK_SECONDS: u64 = 30;

/// Who a self-close is by, in the close's `why`.
const CLOSER: &str = "overlord";

/// The open tickets of `key` held by a documentalist session, which opened no pull request and no merge slot, whose
/// session was idle for `idle` seconds (it never acted: since its ticket opened), and which records no stop: no open ask
/// of its session, no open wait or parked card, no open task link.
fn closable_documentalist_sql() -> String {
    format!(
        "SELECT s.slug
           FROM subjects s JOIN sessions a ON a.workspace=s.workspace AND a.name=s.session
          WHERE s.workspace=?1 AND {OPEN_TICKET_SQL} AND a.profile='documentalist'
            AND NOT EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND p.pr IS NOT NULL)
            AND ?2 - MAX(s.created_ts, COALESCE(a.last_activity_ts, 0)) >= ?3
            AND NOT {live_slot}
            AND NOT EXISTS (SELECT 1 FROM asks q WHERE q.session=s.session AND q.state='pending')
            AND NOT EXISTS (SELECT 1 FROM blockers b WHERE b.workspace=s.workspace AND b.slug=s.slug
                              AND b.kind IN ('wait', 'parked') AND b.cleared_ts IS NULL)
            AND NOT EXISTS (SELECT 1 FROM task_deps d WHERE d.workspace=s.workspace AND d.slug=s.slug
                              AND d.resolved_ts IS NULL)
            AND (?4 IS NULL OR s.slug=?4)
          ORDER BY s.slug",
        live_slot = ticket_live_slot_sql()
    )
}

fn documentalist_idle_minutes(db: &Db, key: &str) -> Result<i64, Error> {
    stored_int(
        db,
        key,
        DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING,
        DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES,
    )
}

fn idle_seconds(minutes: i64) -> f64 {
    f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0
}

pub(crate) fn documentalist_candidates(
    db: &Db,
    key: &str,
    now: f64,
) -> Result<Vec<(String, Recipient)>, Error> {
    if !auto_close(db, key)? {
        return Ok(Vec::new());
    }
    let idle = idle_seconds(documentalist_idle_minutes(db, key)?);
    let mut stmt = db.conn().prepare(&closable_documentalist_sql())?;
    let mut out = Vec::new();
    for slug in stmt.query_map(rusqlite::params![key, now, idle, None::<&str>], |r| {
        r.get::<_, String>(0)
    })? {
        let slug = slug?;
        if let Some(recipient) = wake::recipient(db, key, &slug)?
            && !wake::held(db, key, &slug, &recipient, now)?
            && !pending_handoff(db, key, &slug)?
            && !handoff_end_unseen(db, key, &slug, &recipient.session)?
            && !tickets::needs_handoff_close(db, key, &slug)?
        {
            out.push((slug, recipient));
        }
    }
    Ok(out)
}

pub(crate) fn close_documentalist(
    db: &Db,
    key: &str,
    slug: &str,
    recipient: &Recipient,
    now: f64,
) -> Result<Option<Closed>, Error> {
    db.tx(|_| {
        if !auto_close(db, key)?
            || wake::recipient(db, key, slug)?.as_ref() != Some(recipient)
            || wake::held(db, key, slug, recipient, now)?
            || pending_handoff(db, key, slug)?
            || handoff_end_unseen(db, key, slug, &recipient.session)?
            || tickets::needs_handoff_close(db, key, slug)?
        {
            return Ok(None);
        }
        let minutes = documentalist_idle_minutes(db, key)?;
        let mut stmt = db.conn().prepare(&closable_documentalist_sql())?;
        if !stmt.exists(rusqlite::params![key, now, idle_seconds(minutes), slug])? {
            return Ok(None);
        }
        let why = format!(
            "closed by {CLOSER}: no pull request, and its documentalist session idle for {minutes} min"
        );
        Ok(Some(tickets::close(db, key, slug, CLOSER, &why, now)?))
    })
}

/// Close every ticket of `key` whose pull requests all merged and whose session settled or is gone (`idleness::autoclose`), and
/// every documentalist ticket whose session went idle, then run the close hooks (the main session is told nothing). A
/// hook that fails is logged: the close stands, and the main session reads it on the ticket. Returns the slugs closed:
/// none while `subjects.auto-close` is off.
pub async fn close_pass(swarm: &Swarm, key: &str, now: f64) -> Result<Vec<String>, Error> {
    let mut closed = Vec::new();
    if !auto_close(&swarm.db(), key)? {
        return Ok(closed);
    }
    let done = autoclose::candidates(&swarm.db(), key, now)?;
    for (slug, recipient) in done {
        // Settled: its agent is idle, or gone (the host knows no such home). A host that cannot answer, and an agent whose
        // state is not known yet (starting, restarting), settle nothing.
        let holder = match swarm.host.status(&recipient.session).await {
            Ok(None) => Holder::Gone,
            Ok(Some(pane)) if pane.status.as_deref() == Some("idle") => Holder::Idle,
            Ok(Some(_)) | Err(_) => Holder::Busy,
        };
        let closed_now = autoclose::autoclose(&swarm.db(), key, &slug, &recipient, holder, now)?;
        if let Some(c) = closed_now {
            swarm.tickets.closed(swarm, key, &c).await;
            closed.push(slug);
        }
    }
    let docs = documentalist_candidates(&swarm.db(), key, now)?;
    for (slug, recipient) in docs {
        let closed_now = close_documentalist(&swarm.db(), key, &slug, &recipient, now)?;
        if let Some(c) = closed_now {
            swarm.tickets.closed(swarm, key, &c).await;
            closed.push(slug);
        }
    }
    Ok(closed)
}

/// [`close_pass`] over every workspace, one workspace's failure logged and never another's skip. Returns
/// `<key> <slug>` per ticket closed.
pub async fn close_all(swarm: &Swarm, now: f64) -> Result<Vec<String>, Error> {
    let keys = workspace_keys(&swarm.db())?;
    let mut closed = Vec::new();
    for key in keys {
        match close_pass(swarm, &key, now).await {
            Ok(slugs) => closed.extend(slugs.into_iter().map(|slug| format!("{key} {slug}"))),
            Err(e) => tracing::info!("overlordd: self-close {key}: {}", e.message()),
        }
    }
    Ok(closed)
}

/// The self-close loop, beside the boot loop and off it: a pass every [`SELF_CLOSE_TICK_SECONDS`] on its own swarm, so
/// no other pass's stall delays a close. A failed pass is logged; the next one tries again.
pub struct SelfCloseLoop {
    open_swarm: OpenSwarm,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for SelfCloseLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfCloseLoop")
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

impl SelfCloseLoop {
    pub fn new(open_swarm: OpenSwarm, clock: Arc<dyn Clock>) -> SelfCloseLoop {
        SelfCloseLoop { open_swarm, clock }
    }

    /// One pass: a fresh swarm, every workspace closed, the closes or the failure logged.
    pub async fn once(&self) {
        let result = match (self.open_swarm)() {
            Ok(swarm) => close_all(&swarm, self.clock.now()).await,
            Err(e) => Err(e),
        };
        match result {
            Ok(closed) if closed.is_empty() => {}
            Ok(closed) => tracing::info!("overlordd: self-close: {}", closed.join(", ")),
            Err(e) => tracing::info!("overlordd: self-close: {}", e.message()),
        }
    }
}

impl Loop for SelfCloseLoop {
    fn name(&self) -> &'static str {
        "self-close"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(SELF_CLOSE_TICK_SECONDS)
    }

    fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.once())
    }
}
