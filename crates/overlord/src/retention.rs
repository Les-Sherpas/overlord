//! The retention pass: the daily bound on the tables that otherwise grow with the daemon's uptime. Four rules, each
//! deleting only rows nothing reads any more:
//!
//! - `memory_docs` — a workspace's session-transcript docs are capped at [`SESSION_DOCS_MAX`], newest kept. A
//!   transcript is the one unbounded source (77 % of the corpus, and each doc costs a 1 536-byte vector), and the
//!   newest is the conversation a recall wants back. Curated records (`subject`, `note`, `pin`, `retain`) are never
//!   touched, and no rule reads `embedding`.
//! - `web_audit` — rows older than [`AUDIT_DAYS`].
//! - `watcher_history` — rows older than [`HISTORY_DAYS`]: the same 30-day window `watcher::store::prune` applies,
//!   run here too so a host with no watcher loop still gets it.
//! - `ticket_history` — a ticket's routine entries past [`ROUTINE_PER_TICKET`], newest kept. Every milestone entry
//!   stays, so the panel keeps the story's start, its milestone count and its "jump to start".
//!
//! The `artifacts-clean` cron row (`17 4 * * *`) fires the `artifacts.clean` job, which runs this pass beside the
//! artifact clean: one daily maintenance slot, no fifth scheduler, no new `ScheduleSlot`, no new job action. The
//! migration that ships it adds the indexes each rule deletes through, so none of the four scans its table.

use overlord_core::Error;
use overlord_db::Db;

use crate::api::auth::audit;
use crate::memory::index::SESSION_DOCS_MAX;
use crate::memory::store;
use crate::store::history;
use crate::store::workspaces::workspace_keys;
use crate::watcher::store as watcher;

/// The routine entries a ticket's history keeps. At the 95th percentile of the live db's tickets (98 routine entries
/// of 403), so it trims the outliers only — the tickets whose routine runs ran away (262, 238, 236) — and bounds the
/// table at `routine entries per ticket × tickets`, instead of by nothing at all.
pub const ROUTINE_PER_TICKET: i64 = 100;

/// What one pass dropped, per table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    pub memory_docs: usize,
    pub web_audit: usize,
    pub watcher_history: usize,
    pub ticket_history: usize,
}

impl Report {
    /// The counts as the job's JSON reports them.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "memory_docs": self.memory_docs,
            "web_audit": self.web_audit,
            "watcher_history": self.watcher_history,
            "ticket_history": self.ticket_history,
        })
    }
}

/// Run every rule at `now`, newest-first-kept in each. Idempotent: a second pass on the same db at the same `now`
/// drops nothing.
pub fn prune(db: &Db, now: f64) -> Result<Report, Error> {
    let mut report = Report {
        watcher_history: watcher::prune(db, now)?,
        web_audit: audit::prune(db, now)?,
        ticket_history: history::prune_routine(db, ROUTINE_PER_TICKET)?,
        memory_docs: 0,
    };
    for key in workspace_keys(db)? {
        report.memory_docs += store::prune(db, &key, SESSION_DOCS_MAX)?;
    }
    Ok(report)
}
