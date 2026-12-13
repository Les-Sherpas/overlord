//! A ticket that closes itself, on its own loop with no network
//! call before the close, so one stalled pass elsewhere (a GitHub read, the session host asleep) never
//! holds it back. The ticket's session closes it when its work is done (`subject close`), as does the main session;
//! a merged pull request never closes it: a ticket may open several pull requests, in several repositories, and have
//! steps left after a merge (a release, a verification, a follow-up run). An idle session on a merged ticket is nudged
//! toward its next step or `subject close` by the supervisor (`crate::supervisor::tickets`), then the main session is
//! told; nothing closes it for it. The one fallback here is a documentalist's ticket, which has no pull request: it
//! closes once its session was idle `tickets.documentalist_close_after_idle` minutes, read only from what overlord
//! already keeps (its session's profile and `last_activity_ts`, its merge slots). The close goes through
//! [`tickets::close`] then [`TicketHooks::closed`](super::tickets::TicketHooks::closed), as `subject close` does, so
//! every close hook runs.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;

use super::Swarm;
use crate::config::stored::{
    DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING,
};
use crate::daemon::Loop;
use crate::daemon::boot::OpenSwarm;
use crate::daemon::events::DaemonEvents;
use crate::store::stored::stored_int;
use crate::store::tickets;
use crate::store::workspaces::workspace_keys;

/// How often the loop looks: a close lands at most this late after its idle wait ran out.
pub const SELF_CLOSE_TICK_SECONDS: u64 = 30;

/// Who a self-close is by, in the close's `why`.
const CLOSER: &str = "overlord";

/// The open tickets of `key` held by a documentalist session, which opened no pull request and no merge slot, and whose
/// session was idle for `idle` seconds (it never acted: since its ticket opened).
fn closable_documentalist(db: &Db, key: &str, now: f64, idle: f64) -> Result<Vec<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT s.slug
           FROM subjects s JOIN sessions a ON a.workspace=s.workspace AND a.name=s.session
          WHERE s.workspace=?1 AND s.closed_ts IS NULL AND a.profile='documentalist'
            AND NOT EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND p.pr IS NOT NULL)
            AND ?2 - MAX(s.created_ts, COALESCE(a.last_activity_ts, 0)) >= ?3
            AND NOT EXISTS (SELECT 1 FROM merge_slot o WHERE o.workspace=s.workspace AND o.slug=s.slug
                              AND o.state IN ('ordered','preparing','ready','called','expired'))
          ORDER BY s.slug",
    )?;
    let slugs = stmt
        .query_map(rusqlite::params![key, now, idle], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(slugs)
}

/// Close every documentalist ticket of `key` whose session went idle, then run the close hooks (the main session is
/// told nothing). A hook that fails is logged: the close stands, and the main session reads it on the ticket. Returns the
/// slugs closed.
pub async fn close_pass(swarm: &Swarm, key: &str, now: f64) -> Result<Vec<String>, Error> {
    let minutes = stored_int(
        &swarm.db(),
        key,
        DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING,
        DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES,
    )?;
    let idle = f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0;
    let slugs = closable_documentalist(&swarm.db(), key, now, idle)?;
    let mut closed = Vec::with_capacity(slugs.len());
    for slug in slugs {
        let why = format!(
            "closed by {CLOSER}: no pull request, and its documentalist session idle for {minutes} min"
        );
        let done = tickets::close(&swarm.db(), key, &slug, CLOSER, &why, now)?;
        swarm.tickets.closed(swarm, key, &done).await;
        closed.push(slug);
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
    /// The daemon's bus: a session's turn end is when a documentalist's idle clock starts, so the loop runs its
    /// close pass then instead of at [`SELF_CLOSE_TICK_SECONDS`]. `None` (a test): only the timer.
    events: Option<Arc<DaemonEvents>>,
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
        SelfCloseLoop {
            open_swarm,
            clock,
            events: None,
        }
    }

    /// Wake this loop on a turn end, not only on its tick (`daemon::events`).
    #[must_use]
    pub fn with_events(mut self, events: Arc<DaemonEvents>) -> SelfCloseLoop {
        self.events = Some(events);
        self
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

    fn wake(&self) -> Option<crate::daemon::Wake> {
        self.events.as_ref().map(|events| events.turns_wake())
    }

    fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.once())
    }
}
