//! The end-of-turn gate: a settled session holding a ticket must leave a record (an ask, a link, a wait or parked card,
//! a derived wait, or, while `subjects.auto-close` is on, every pull request merged). A turn that ended with none opens
//! the broken-agent card
//! `undeclared-stop` once `idleness.gate-grace-seconds` have passed, and each further undeclared stop of that session
//! climbs one rung of the ladder ([`super::ladder`]). A declared stop clears the card, and so does a recovery: the
//! session working again after the card opened or its last rung ran ([`recovered`]), which tells the session once. The
//! next undeclared stop after a recovery reopens the card on the rung the recovered one reached, so a relaunch that
//! loops into a stop still climbs the ladder; a declared stop forgets that rung. Owned by slice G1.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::ladder::{LAST_RUNG, LadderOps, alert_prefix, step};
use super::records::{Covered, clear_broken, covered, main_watch_clear_since, open_broken};
use super::wake;
use crate::config::stored::{GATE_GRACE_SECONDS, GATE_GRACE_SETTING};
use crate::store::asks::handoff_end_since;
use crate::store::blockers::{self, BlockerKind, BlockerRow};
use crate::store::host_alerts;
use crate::store::sessions::{ListOptions, sessions};
use crate::store::stored::stored_seconds;
use crate::store::tickets::{open_of_session, record_of};
use crate::store::workspaces::workspace_keys;
use crate::swarm::Swarm;
use crate::swarm::reconcile::{Live, live_of};
use crate::swarm::waiting_on::needs_review_for_gate;

/// The cause code of the card a gate opens.
pub const UNDECLARED_STOP: &str = "undeclared-stop";

/// What a recovered `undeclared-stop` card's `outcome` starts with: the next undeclared stop carries its rung on.
const RECOVERED: &str = "recovered: ";

/// What a declared stop puts before a recovered card's `outcome`: its rung no longer carries on.
const DECLARED_AFTER: &str = "declared after ";

/// What the gate makes of one session's head ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateVerdict {
    /// The session is working.
    Busy,
    /// Something records the stop.
    Declared,
    /// Every pull request merged and `subjects.auto-close` on: a done, autoclose's.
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
    if covered.done_by_merge() {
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
        blockers::sync_handoff_wake_failures(&db, key, now)?;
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

/// A manual clear covers events through its timestamp; the supervisor's own clears do not acknowledge future alerts.
fn cleared_at(db: &Db, key: &str, slug: &str) -> Result<Option<f64>, Error> {
    Ok(db.conn().query_row(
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
    let sampled_at = s.now();
    let Some(route) = wake::sampled_route(&s.db(), key, &h.name, &h.pane, h.home.as_deref())?
    else {
        return Ok(());
    };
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
    let idle = live == Live::Idle;
    let (mut cov, handoff_end, abandoned_watch) = {
        let db = s.db();
        let cov = covered(&db, key, &slug, Some(&h.name), now)?;
        let (end, watch) = if idle && !cov.ask && cov.cards == 0 {
            (
                Some(handoff_end_since(&db, key, &slug, last)?),
                main_watch_clear_since(&db, key, &slug, last, now)?,
            )
        } else {
            (None, None)
        };
        (cov, end, watch)
    };
    if abandoned_watch
        .as_ref()
        .is_some_and(|watch| watch.wake_pending)
    {
        return Ok(());
    }
    // A handoff that ended since the last turn is a new actionable stop. A delivered wake gets
    // ordinary grace from acceptance; a quiet clear or withdrawal gets no new grace.
    let question_stop = handoff_end.as_ref().and_then(|end| end.latest_at);
    let watch_stop = abandoned_watch.as_ref().map_or(last, |watch| {
        watch.wake_accepted_at.unwrap_or(last).max(watch.cleared_at)
    });
    let stop = question_stop.unwrap_or(last).max(watch_stop);
    let answer_grace = handoff_end
        .as_ref()
        .and_then(|end| end.answer_at)
        .unwrap_or(last);
    let watch_grace = abandoned_watch
        .as_ref()
        .and_then(|watch| watch.wake_accepted_at)
        .unwrap_or(last);
    let grace_from = answer_grace.max(watch_grace);
    if question_stop.is_some() || abandoned_watch.is_some() {
        cov.merge_closes = false;
    }
    let settled = idle.then_some(grace_from);
    match verdict(&cov, settled, grace, now) {
        // The hung pass clears `hung` when the session recovers.
        GateVerdict::Busy => recovered(s, ops, key, &slug, &h.name, last, now).await?,
        GateVerdict::Grace => {}
        GateVerdict::Declared | GateVerdict::Done => {
            let db = s.db();
            for cause in [UNDECLARED_STOP, "hung"] {
                clear_broken(&db, key, &slug, cause, now)?;
            }
            forget_carried_rung(&db, key, &slug)?;
        }
        GateVerdict::Undeclared => {
            {
                let db = s.db();
                if clear_explained_stop(&db, key, &slug, last, now)? {
                    return Ok(());
                }
            }
            let card = {
                let db = s.db();
                db.tx(|_| {
                    if wake::idle_sample_superseded(&db, key, &h.name, route, sampled_at, s.now())?
                        || cleared_at(&db, key, &slug)?.is_some_and(|cleared| stop <= cleared)
                    {
                        return Ok(None);
                    }
                    let prose = format!("{} stopped without declaring what it waits on", h.name);
                    let id = open_broken(
                        &db,
                        key,
                        &slug,
                        BlockerKind::BrokenAgent,
                        UNDECLARED_STOP,
                        &prose,
                        None,
                        now,
                    )?;
                    blockers::get(&db, key, id)
                })?
            };
            let Some(card) = card else {
                return Ok(());
            };
            let card = carry_rung(&s.db(), key, card)?;
            // One rung per undeclared stop, including a handoff that ended since the previous rung.
            let new_stop = card.last_ts.is_none_or(|ran| stop > ran);
            if card.rung < LAST_RUNG && new_stop {
                step(s, ops, key, &card, &h.name, now).await?;
            }
        }
    }
    Ok(())
}

fn clear_explained_stop(
    db: &Db,
    key: &str,
    slug: &str,
    last: f64,
    now: f64,
) -> Result<bool, Error> {
    // Missing review is actionable, not a held wait; the supervisor owns its deduplicated nudges.
    if !blockers::handoff_wake_explains_stop(db, key, slug, last)?
        && !needs_review_for_gate(db, key, slug, now)?
    {
        return Ok(false);
    }
    clear_broken(db, key, slug, UNDECLARED_STOP, now)?;
    forget_carried_rung(db, key, slug)?;
    Ok(true)
}

/// A working session past its open `undeclared-stop` card: its newest activity (`last`: a turn, a tool call or its
/// working status, as the reconcile pass read them) is later than the card's opening and its last rung, so the relaunch
/// or the resumed turn took. The card ends with the reason, and the session is told once: a card ends only once.
async fn recovered(
    s: &Swarm,
    ops: &dyn LadderOps,
    key: &str,
    slug: &str,
    name: &str,
    last: f64,
    now: f64,
) -> Result<(), Error> {
    let Some(card) = blockers::open_of(&s.db(), key, slug)?
        .into_iter()
        .find(|c| c.kind == BlockerKind::BrokenAgent && c.name == UNDECLARED_STOP)
    else {
        return Ok(());
    };
    let since = card
        .last_ts
        .map_or(card.raised_ts, |ran| ran.max(card.raised_ts));
    if last <= since {
        return Ok(());
    }
    let reason = format!("{name} is working again");
    let outcome = format!("{RECOVERED}{reason}");
    if !blockers::clear(&s.db(), key, card.id, "overlord", &outcome, now)? {
        return Ok(());
    }
    let body = format!(
        "B{} ({}) ended: {reason}. When you stop, record what you wait on (`question`, `subject_depend`, \
         `subject_block`) or close the ticket: a stop without a record opens it again.",
        card.id, card.prose
    );
    if let Err(e) = ops
        .tell(name, slug, "Your broken-agent card ended", &body)
        .await
    {
        tracing::info!(
            "gate: {key} {name}: not told B{} ended: {}",
            card.id,
            e.message()
        );
    }
    Ok(())
}

/// A freshly opened `undeclared-stop` card (`rung` 0, no rung run) whose ticket's previous one ended on a recovery
/// starts on that card's rung, so the next rung is the one the ladder would have taken had the card stayed open. Capped
/// below the last rung: a session that recovers after the user was told and stops again tells the user again.
fn carry_rung(db: &Db, key: &str, card: BlockerRow) -> Result<BlockerRow, Error> {
    if card.rung != 0 || card.last_ts.is_some() {
        return Ok(card);
    }
    let previous: Option<(i64, Option<String>)> = db
        .conn()
        .query_row(
            "SELECT rung, outcome FROM blockers WHERE workspace=?1 AND slug=?2 AND name=?3 AND id<?4
             ORDER BY id DESC LIMIT 1",
            rusqlite::params![key, card.slug, UNDECLARED_STOP, card.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((rung, _)) = previous
        .filter(|(_, outcome)| outcome.as_deref().is_some_and(|o| o.starts_with(RECOVERED)))
    else {
        return Ok(card);
    };
    let rung = rung.min(LAST_RUNG - 1);
    blockers::set_rung(db, key, card.id, rung)?;
    Ok(BlockerRow { rung, ..card })
}

/// A declared stop: the recovered `undeclared-stop` cards of `slug` no longer carry their rung to the next one.
fn forget_carried_rung(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE blockers SET outcome = ?4 || outcome
          WHERE workspace=?1 AND slug=?2 AND name=?3 AND outcome LIKE ?5",
        rusqlite::params![
            key,
            slug,
            UNDECLARED_STOP,
            DECLARED_AFTER,
            format!("{RECOVERED}%")
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use overlord_db::testdb;

    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::waiting_on::{WaitingKind, waiting_on_one};

    #[test]
    #[expect(
        clippy::unwrap_used,
        reason = "invalid gate fixtures must fail the test"
    )]
    fn actionable_review_clears_a_stale_undeclared_stop_and_forgets_its_rung() {
        let db = testdb();
        let key = "/test/gate-review";
        let slug = "ticket";
        init_workspace(&db, key, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, session, created_ts)
                 VALUES (?1, ?2, 'Ticket', 'Lead', 1)",
                [key, slug],
            )
            .unwrap();
        let old = open_broken(
            &db,
            key,
            slug,
            BlockerKind::BrokenAgent,
            UNDECLARED_STOP,
            "old stop",
            None,
            2.0,
        )
        .unwrap();
        blockers::set_rung(&db, key, old, 2).unwrap();
        blockers::clear(&db, key, old, "overlord", "recovered: working again", 3.0).unwrap();
        let stale = open_broken(
            &db,
            key,
            slug,
            BlockerKind::BrokenAgent,
            UNDECLARED_STOP,
            "new stop",
            None,
            4.0,
        )
        .unwrap();
        assert!(!clear_explained_stop(&db, key, slug, 5.0, 6.0).unwrap());

        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha,
                                         state, ordered_ts, updated_ts)
                 VALUES (?1, 1, 'o/r', 'main', 9, ?2, 'Lead', '1111111111111111111111111111111111111111',
                         'preparing', 7, 7)",
                [key, slug],
            )
            .unwrap();
        let wait = blockers::raise(
            &db,
            key,
            &blockers::NewBlocker {
                slug,
                kind: BlockerKind::Wait,
                name: "timeout",
                target: None,
                prose: "real wait",
                detail: None,
                owner: None,
                raised_by: "Lead",
                next_ts: Some(20.0),
                every_s: None,
            },
            8.0,
        )
        .unwrap()
        .0;
        assert!(!clear_explained_stop(&db, key, slug, 8.0, 9.0).unwrap());
        blockers::clear(&db, key, wait, "overlord", "done", 10.0).unwrap();

        // The usual status still shows the open card; only the gate ignores its own stale incident.
        assert_eq!(
            waiting_on_one(&db, key, slug, 11.0).unwrap().unwrap().kind,
            WaitingKind::Blocker
        );
        assert!(clear_explained_stop(&db, key, slug, 10.0, 11.0).unwrap());
        assert_eq!(
            blockers::get(&db, key, stale).unwrap().unwrap().cleared_ts,
            Some(11.0)
        );
        assert_eq!(
            blockers::get(&db, key, old)
                .unwrap()
                .unwrap()
                .outcome
                .as_deref(),
            Some("declared after recovered: working again")
        );
        assert_eq!(
            waiting_on_one(&db, key, slug, 11.0).unwrap().unwrap().kind,
            WaitingKind::MergeNeedsReview
        );
    }
}
