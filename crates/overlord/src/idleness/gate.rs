//! The end-of-turn gate: a settled session holding a ticket must leave a record (an ask, a link, a wait or parked card,
//! a derived wait, or every pull request merged). A turn that ended with none opens the broken-agent card
//! `undeclared-stop` once `idleness.gate-grace-seconds` have passed, and each further undeclared stop of that session
//! climbs one rung of the ladder ([`super::ladder`]). A declared stop clears the card. Owned by slice G1.

use overlord_core::Error;
use rusqlite::OptionalExtension as _;

use super::ladder::{LAST_RUNG, LadderOps, alert_prefix, step};
use super::records::{Covered, clear_broken, covered, open_broken};
use crate::config::stored::{GATE_GRACE_SECONDS, GATE_GRACE_SETTING};
use crate::store::blockers::{self, BlockerKind};
use crate::store::host_alerts;
use crate::store::sessions::{ListOptions, sessions};
use crate::store::stored::stored_seconds;
use crate::store::tickets::{open_of_session, record_of};
use crate::store::workspaces::workspace_keys;
use crate::swarm::Swarm;
use crate::swarm::reconcile::{Live, live_of};

/// The cause code of the card a gate opens.
pub const UNDECLARED_STOP: &str = "undeclared-stop";

/// What the gate makes of one session's head ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateVerdict {
    /// The session is working.
    Busy,
    /// Something records the stop.
    Declared,
    /// Every pull request merged: a done, autoclose's.
    Done,
    /// Nothing declared yet, within the grace.
    Grace,
    /// Nothing declared, past the grace.
    Undeclared,
}

/// Pure: `settled_since` is when the session last settled; `None` is working.
pub fn verdict(
    covered: &Covered,
    settled_since: Option<f64>,
    grace_s: f64,
    now: f64,
) -> GateVerdict {
    let Some(since) = settled_since else {
        return GateVerdict::Busy;
    };
    if covered.all_merged {
        GateVerdict::Done
    } else if covered.declared() {
        GateVerdict::Declared
    } else if now - since < grace_s {
        GateVerdict::Grace
    } else {
        GateVerdict::Undeclared
    }
}

/// Every workspace's gate, from the reconcile pass; one workspace's failure is a log line.
pub async fn gate_all(s: &Swarm, ops: &dyn LadderOps, now: f64) {
    let keys = match workspace_keys(&s.db()) {
        Ok(keys) => keys,
        Err(e) => {
            tracing::info!("gate: workspaces unreadable: {}", e.message());
            return;
        }
    };
    for key in keys {
        if let Err(e) = gate_workspace(s, ops, &key, now).await {
            tracing::info!("gate: {key}: {}", e.message());
        }
    }
}

/// One ticket-holding session as the gate reads it.
struct Held {
    name: String,
    pane: String,
    home: Option<String>,
    last_activity: Option<f64>,
}

async fn gate_workspace(s: &Swarm, ops: &dyn LadderOps, key: &str, now: f64) -> Result<(), Error> {
    let (grace, held) = {
        let db = s.db();
        let grace = stored_seconds(&db, key, GATE_GRACE_SETTING, GATE_GRACE_SECONDS)?;
        let held: Vec<Held> = sessions(&db, key, ListOptions::default())?
            .into_iter()
            .filter(|a| {
                a.profile
                    .is_some_and(crate::profile::Profile::is_ticket_session)
            })
            .filter_map(|a| {
                Some(Held {
                    pane: a.pane.filter(|p| !p.is_empty())?,
                    name: a.name,
                    home: a.home,
                    last_activity: a.last_activity_ts,
                })
            })
            .collect();
        (grace, held)
    };
    for h in held {
        if let Err(e) = gate_session(s, ops, key, &h, grace, now).await {
            tracing::info!("gate: {key} {}: {}", h.name, e.message());
        }
    }
    clear_lapsed_alerts(s, key, now)
}

/// The rung-3 host alerts of `key` whose card is no longer open, however it ended (the gate, a closed ticket, the main
/// session or the user): cleared, so the panel never names a card that is gone.
fn clear_lapsed_alerts(s: &Swarm, key: &str, now: f64) -> Result<(), Error> {
    let db = s.db();
    let prefix = alert_prefix(key);
    for alert in host_alerts::live(&db, now)? {
        let Some(id) = alert
            .key
            .strip_prefix(&prefix)
            .and_then(|id| id.parse::<i64>().ok())
        else {
            continue;
        };
        let open = blockers::get(&db, key, id)?.is_some_and(|card| card.cleared_ts.is_none());
        if !open {
            host_alerts::clear(&db, &alert.key)?;
        }
    }
    Ok(())
}

/// Whether `slug`'s head ticket still waits for its start (`subjects.pending_brief`): the minute pass starts it, so
/// the session has not seen it yet.
fn pending_start(s: &Swarm, key: &str, slug: &str) -> Result<bool, Error> {
    Ok(s.db()
        .conn()
        .query_row(
            "SELECT pending_brief IS NOT NULL FROM subjects WHERE workspace=?1 AND slug=?2",
            [key, slug],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// When the main session or the user last cleared an `undeclared-stop` card of `slug`, if ever: a stop no later than
/// that is the one that card covered, and their clear must not reopen it. Overlord's own clears (a declaration, a
/// closed ticket) never count: a declaration that later lapses leaves the stop undeclared again.
fn cleared_at(s: &Swarm, key: &str, slug: &str) -> Result<Option<f64>, Error> {
    Ok(s.db().conn().query_row(
        "SELECT MAX(cleared_ts) FROM blockers WHERE workspace=?1 AND slug=?2 AND name=?3 AND cleared_ts IS NOT NULL
         AND cleared_by <> 'overlord'",
        [key, slug, UNDECLARED_STOP],
        |r| r.get(0),
    )?)
}

async fn gate_session(
    s: &Swarm,
    ops: &dyn LadderOps,
    key: &str,
    h: &Held,
    grace: f64,
    now: f64,
) -> Result<(), Error> {
    let pane = s.host.status(&h.pane).await.ok().flatten();
    let live = live_of(pane.as_ref(), h.home.as_deref());
    if live == Live::Gone {
        return Ok(());
    }
    let (slug, started) = {
        let db = s.db();
        let Some(head) = open_of_session(&db, key, &h.name)?.into_iter().next() else {
            return Ok(());
        };
        let record = record_of(&db, key, &head.slug)?;
        (head.slug, record.started())
    };
    if pending_start(s, key, &slug)? {
        return Ok(());
    }
    // A session that did nothing since its ticket became its head never took a turn on it: `no-turn` is that case's.
    let Some(last) = h.last_activity.filter(|t| *t >= started) else {
        return Ok(());
    };
    let settled = (live == Live::Idle).then_some(last);
    let cov = covered(&s.db(), key, &slug, Some(&h.name), now)?;
    match verdict(&cov, settled, grace, now) {
        // A working session keeps its cards: the ladder needs `undeclared-stop` open across the turn it provokes, and
        // the hung pass clears `hung` when the session recovers.
        GateVerdict::Busy | GateVerdict::Grace => {}
        GateVerdict::Declared | GateVerdict::Done => {
            let db = s.db();
            for cause in [UNDECLARED_STOP, "hung"] {
                clear_broken(&db, key, &slug, cause, now)?;
            }
        }
        GateVerdict::Undeclared => {
            if cleared_at(s, key, &slug)?.is_some_and(|cleared| last <= cleared) {
                return Ok(());
            }
            let prose = format!("{} stopped without declaring what it waits on", h.name);
            let id = open_broken(
                &s.db(),
                key,
                &slug,
                BlockerKind::BrokenAgent,
                UNDECLARED_STOP,
                &prose,
                None,
                now,
            )?;
            let Some(card) = blockers::get(&s.db(), key, id)? else {
                return Ok(());
            };
            // One rung per undeclared stop: the first at the card's opening, each next on a turn the session took
            // after the previous rung and settled again.
            let new_stop = card.last_ts.is_none_or(|ran| last > ran);
            if card.rung < LAST_RUNG && new_stop {
                step(s, ops, key, &card, &h.name, now).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{GateVerdict, verdict};
    use crate::idleness::records::Covered;

    const GRACE: f64 = 20.0;

    fn declared() -> Covered {
        Covered {
            ask: true,
            ..Covered::default()
        }
    }

    #[test]
    fn working_is_busy_whatever_is_declared() {
        assert_eq!(
            verdict(&Covered::default(), None, GRACE, 100.0),
            GateVerdict::Busy
        );
        assert_eq!(verdict(&declared(), None, GRACE, 100.0), GateVerdict::Busy);
    }

    #[test]
    fn a_merged_ticket_is_done_before_it_is_declared() {
        let merged = Covered {
            all_merged: true,
            ..Covered::default()
        };
        assert_eq!(verdict(&merged, Some(0.0), GRACE, 100.0), GateVerdict::Done);
    }

    #[test]
    fn any_record_is_a_declared_stop_even_inside_the_grace() {
        assert_eq!(
            verdict(&declared(), Some(95.0), GRACE, 100.0),
            GateVerdict::Declared
        );
        let derived = Covered {
            derived: true,
            ..Covered::default()
        };
        assert_eq!(
            verdict(&derived, Some(0.0), GRACE, 100.0),
            GateVerdict::Declared
        );
    }

    #[test]
    fn nothing_declared_waits_out_the_grace_then_is_undeclared() {
        let none = Covered::default();
        assert_eq!(verdict(&none, Some(90.0), GRACE, 100.0), GateVerdict::Grace);
        assert_eq!(
            verdict(&none, Some(80.0), GRACE, 100.0),
            GateVerdict::Undeclared
        );
    }
}
