//! Wait completion and its notice are one SQLite decision. A claim starts **one** invocation,
//! not one agent turn: a local fallback can follow a lost IRC receipt, and a remote ACK only means its node queued the
//! command. An interrupted or uncertain claim is never made pending again. The ticket generation fences admission to
//! the call, not the call itself: reassignment cannot take back a transport operation that has already started.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use tokio::task::JoinSet;

use crate::locks::lock;
use crate::notice::{Notice, Notify};
use crate::store::blockers::{ORDINARY_SETTLEMENT, WAIT_WAKE_FAILED, WAIT_WAKE_FAILURE};
use crate::store::sessions::no_record;
use crate::store::tickets::OPEN_TICKET_SQL;
use crate::swarm::Swarm;

/// One hour to start a pending notice; the in-flight window leaves room for the host's own waits (including the
/// 60-second follow-up). Only the background worker imposes a timeout of its own. Expiry never licenses a resend.
const PENDING_SECONDS: f64 = 3600.0;
const CLAIM_SECONDS: f64 = 300.0;
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(180);
/// Release text immediately. Keep the receipt for seven days for diagnosis, or longer while an open assignment's
/// failed ordinary wake is unacknowledged. A terminal decision can never enqueue its B number again.
const RECEIPT_SECONDS: f64 = 7.0 * 24.0 * 3600.0;
const REAP_LIMIT: i64 = 64;
const PARALLEL: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Recipient {
    incarnation: i64,
    epoch: i64,
    pub(crate) session: String,
}

/// Snapshot the assignment of an open ticket. The DB session's liveness is checked separately: auto-close can inspect
/// a gone holder, but must not mistake it for a successor with the same ticket slug or session name.
pub(crate) fn recipient(db: &Db, key: &str, slug: &str) -> Result<Option<Recipient>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT a.incarnation, a.epoch, s.session FROM subjects s
           JOIN ticket_assignments a ON a.workspace=s.workspace AND a.slug=s.slug
          WHERE s.workspace=?1 AND s.slug=?2 AND {OPEN_TICKET_SQL} AND s.session IS NOT NULL"
            ),
            params![key, slug],
            |row| {
                Ok(Recipient {
                    incarnation: row.get(0)?,
                    epoch: row.get(1)?,
                    session: row.get(2)?,
                })
            },
        )
        .optional()?)
}

// RPC and IRC address sessions by name alone. Launches reserve names globally, but legacy rows can share one.
// Do not forward workspace text to a name whose owner the transport cannot disambiguate.
const LIVE: &str = "session.retired_ts IS NULL AND session.gone_ts IS NULL
    AND NOT EXISTS(SELECT 1 FROM sessions other WHERE other.name=session.name COLLATE NOCASE
                   AND (other.workspace<>session.workspace OR other.name<>session.name COLLATE BINARY))";

fn live(db: &Db, key: &str, session: &str) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM sessions session WHERE session.workspace=?1
                  AND session.name=?2 AND {LIVE})"
        ),
        params![key, session],
        |row| row.get(0),
    )?)
}

/// Match an actual ordinary settle decision not yet acknowledged by clearing its infrastructure card. Before projection
/// there is no alert to clear, so absence of the alert does not release the ticket or let the reaper discard the receipt.
fn unacknowledged_ordinary_wake() -> String {
    format!(
        "EXISTS (SELECT 1 FROM blockers b
                 WHERE b.workspace=w.workspace AND b.slug=w.slug AND b.id=w.card_id AND {ORDINARY_SETTLEMENT})
           AND NOT EXISTS (SELECT 1 FROM blockers alert
                 WHERE alert.workspace=w.workspace AND alert.slug=w.slug AND alert.name='{WAIT_WAKE_FAILED}'
                   AND alert.target=CAST(w.card_id AS TEXT) AND alert.cleared_ts IS NOT NULL)"
    )
}

/// Automatic close defers eligible delivery, and for ordinary waits also defers an unsurfaced or unacknowledged
/// failure on this assignment. Explicit close is not fenced. The caller must compare the observed assignment to the
/// current assignment in its final write transaction.
pub(crate) fn held(
    db: &Db,
    key: &str,
    slug: &str,
    recipient: &Recipient,
    now: f64,
) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM task_link_wakes w
                 LEFT JOIN sessions session ON session.workspace=w.workspace AND session.name=w.session
                 WHERE w.workspace=?1 AND w.slug=?2 AND w.incarnation=?3 AND w.epoch=?4 AND w.session=?5
                   AND ((w.deadline>?6 AND session.name IS NOT NULL AND {LIVE}) OR (
                       (w.deadline IS NOT NULL OR {WAIT_WAKE_FAILURE})
                       AND {})))", unacknowledged_ordinary_wake()),
        params![key, slug, recipient.incarnation, recipient.epoch, recipient.session, now],
        |row| row.get(0),
    )?)
}

/// Which recorded route an asynchronous pane status read is observing.
pub(crate) fn sampled_route(
    db: &Db,
    key: &str,
    session: &str,
    pane: &str,
    home: Option<&str>,
) -> Result<Option<i64>, Error> {
    Ok(db.conn().query_row(
        "SELECT r.id FROM session_route_generations r
           JOIN sessions s ON s.workspace=r.workspace AND s.name=r.session
          WHERE r.workspace=?1 AND r.session=?2 AND s.pane=?3 AND s.home IS ?4 AND s.retired_ts IS NULL",
        params![key, session, pane, home],
        |r| r.get(0),
    ).optional()?)
}

/// Can a possibly stale idle sample admit a watchdog action? Once a send is admitted, only its addressed
/// route and original claim cutoff matter here; transfer cannot undo its effect on that route.
pub(crate) fn idle_sample_superseded(
    db: &Db,
    key: &str,
    session: &str,
    route: i64,
    sampled_at: f64,
    now: f64,
) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        &format!(
            "SELECT NOT EXISTS(SELECT 1 FROM session_route_generations r
                               JOIN sessions s ON s.workspace=r.workspace AND s.name=r.session
                               WHERE r.workspace=?1 AND r.session=?2 AND r.id=?3 AND s.retired_ts IS NULL)
                 OR EXISTS(SELECT 1 FROM task_link_wakes w
               WHERE w.workspace=?1 AND w.session=?2 AND (
                 (w.observe_route=?3 AND w.observe_until>?5 AND (
                   w.state='claimed' OR (w.state IN ('accepted', 'unconfirmed')
                     AND w.terminal_ts BETWEEN ?4 AND ?5)))
                 OR (w.observe_route IS NULL AND w.deadline>?5 AND EXISTS (
                   SELECT 1 FROM blockers b
                   JOIN subjects s ON s.workspace=b.workspace AND s.slug=b.slug AND s.session=w.session
                   JOIN ticket_assignments a ON a.workspace=w.workspace AND a.slug=w.slug
                             AND a.incarnation=w.incarnation AND a.epoch=w.epoch
                   JOIN sessions session ON session.workspace=w.workspace AND session.name=w.session
                   WHERE b.workspace=w.workspace AND b.slug=w.slug AND b.id=w.card_id
                     AND {ORDINARY_SETTLEMENT} AND {OPEN_TICKET_SQL} AND {LIVE}
                 ))
               ))"
        ),
        params![key, session, route, sampled_at, now],
        |r| r.get(0),
    )?)
}

#[derive(Clone, Copy)]
pub(crate) enum Dispatch<'a> {
    Queue,
    /// Presently unaddressable holders still get an ordinary decision: claim rechecks and can surface non-delivery.
    OrdinaryWait,
    /// A verb with a host can take the only claim in its clear transaction, before the pass could race its `told`.
    Inline(&'a dyn Clock),
}

/// B id and the immutable lease deadline fence completion. B ids never repeat and the row only goes pending→claimed
/// once, so no worker can hold an earlier claim to the same decision. There is deliberately no reclaim operation.
#[derive(Debug)]
pub(crate) struct Claim {
    card_id: i64,
    key: String,
    session: String,
    text: String,
    deadline: f64,
}

/// Called inside the transaction that just ended this exact B id. Quiet/self clears do not produce a wake.
#[expect(
    clippy::too_many_arguments,
    reason = "the already-authorized decision, its notice and dispatch policy"
)]
pub(crate) fn enqueue(
    db: &Db,
    key: &str,
    slug: &str,
    card_id: i64,
    by: &str,
    notice: &Notice<'_>,
    dispatch: Dispatch<'_>,
    now: f64,
) -> Result<Option<Claim>, Error> {
    let Some(to) = recipient(db, key, slug)? else {
        return Ok(None);
    };
    let eligible = match dispatch {
        Dispatch::OrdinaryWait => no_record(db, key, &to.session)?.is_none(),
        _ => to.session != by && live(db, key, &to.session)?,
    };
    if !eligible {
        return Ok(None);
    }
    let text = notice.text();
    let (state, deadline) = match dispatch {
        Dispatch::Queue | Dispatch::OrdinaryWait => ("pending", now + PENDING_SECONDS),
        Dispatch::Inline(clock) => ("claimed", clock.now() + CLAIM_SECONDS),
    };
    db.conn().execute(
        "INSERT INTO task_link_wakes (card_id, workspace, slug, incarnation, epoch, session, state, deadline, text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![card_id, key, slug, to.incarnation, to.epoch, to.session, state, deadline, text],
    )?;
    Ok(matches!(dispatch, Dispatch::Inline(_)).then(|| Claim {
        card_id,
        key: key.to_owned(),
        session: to.session,
        text,
        deadline,
    }))
}

#[cfg(test)]
pub(crate) fn claim(db: &Db, card_id: i64, clock: &dyn Clock) -> Result<Option<Claim>, Error> {
    claim_pending(db, card_id, clock).map(|(claim, _)| claim)
}

/// Claim just before invoking the transport; the flag records an ineligible decision for the next projection pass.
fn claim_pending(db: &Db, card_id: i64, clock: &dyn Clock) -> Result<(Option<Claim>, bool), Error> {
    db.tx(|conn| {
        let now = clock.now();
        let row = conn.query_row(
            "SELECT workspace, slug, incarnation, epoch, session, text
               FROM task_link_wakes WHERE card_id=?1 AND state='pending' AND deadline>?2",
            params![card_id, now],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                Recipient { incarnation: r.get(2)?, epoch: r.get(3)?, session: r.get(4)? }, r.get::<_, String>(5)?)),
        ).optional()?;
        let Some((key, slug, to, text)) = row else { return Ok((None, false)) };
        if recipient(db, &key, &slug)?.as_ref() != Some(&to) || !live(db, &key, &to.session)? {
            conn.execute(
                "UPDATE task_link_wakes SET state='ineligible', deadline=NULL, text=NULL, terminal_ts=?2
                  WHERE card_id=?1",
                params![card_id, now],
            )?;
            return Ok((None, true));
        }
        let deadline = now + CLAIM_SECONDS;
        conn.execute("UPDATE task_link_wakes SET state='claimed', deadline=?2 WHERE card_id=?1", params![card_id, deadline])?;
        Ok((Some(Claim { card_id, key, session: to.session, text, deadline }), false))
    })
}

#[derive(Clone, Copy)]
enum Receipt {
    Accepted { dispatched_at: f64 },
    Ineligible,
    Unconfirmed,
}

fn finish(db: &Db, claim: &Claim, clock: &dyn Clock, receipt: Receipt) -> Result<bool, Error> {
    db.tx(|conn| {
        let now = clock.now();
        let (state, dispatched_at) = match (receipt, now < claim.deadline) {
            (Receipt::Accepted { dispatched_at }, true) => ("accepted", Some(dispatched_at)),
            (Receipt::Ineligible, true) => ("ineligible", None),
            _ => ("unconfirmed", None),
        };
        let generation: Option<(i64, i64)> = conn
            .query_row(
                "UPDATE task_link_wakes SET state=?4, deadline=NULL, text=NULL, terminal_ts=?5
              WHERE workspace=?1 AND card_id=?2 AND state='claimed' AND deadline=?3
              RETURNING incarnation, epoch",
                params![claim.key, claim.card_id, claim.deadline, state, now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (Some((incarnation, epoch)), Some(dispatched_at)) = (generation, dispatched_at) else {
            return Ok(false);
        };
        // Transport accepted even if the exact B number or assignment went away before the receipt. Only the
        // notified assignment can owe a turn, and its activity is measured from dispatch, not from this receipt.
        conn.execute(
            "UPDATE task_deps AS d SET woken_ts=?3, woken_incarnation=?4, woken_epoch=?5
              WHERE d.workspace=?1 AND d.card_id=?2 AND d.resolved_ts IS NOT NULL AND EXISTS (
                SELECT 1 FROM ticket_assignments a WHERE a.workspace=d.workspace AND a.slug=d.slug
                  AND a.incarnation=?4 AND a.epoch=?5)",
            params![claim.key, claim.card_id, dispatched_at, incarnation, epoch],
        )?;
        // Managed probe grace begins at acceptance; ordinary wait activity is measured from dispatch.
        // Neither receipt proves that a turn consumed the notice.
        conn.execute(
            "UPDATE blockers AS b SET woken_ts=CASE WHEN b.tracked_probe_wake THEN ?3 ELSE ?6 END,
                    woken_incarnation=?4, woken_epoch=?5
               WHERE b.workspace=?1 AND b.id=?2 AND b.cleared_ts IS NOT NULL
               AND EXISTS (SELECT 1 FROM ticket_assignments a WHERE a.workspace=b.workspace AND a.slug=b.slug
                 AND a.incarnation=?4 AND a.epoch=?5)",
            params![claim.key, claim.card_id, now, incarnation, epoch, dispatched_at],
        )?;
        Ok(true)
    })
}

/// Recheck exact authority immediately before transport and record that an ordinary send may start on this route.
/// Gate admission and this write serialize; neither transport nor watchdog I/O runs with the transaction open.
fn admit(db: &Db, claim: &Claim, clock: &dyn Clock) -> Result<Option<f64>, Error> {
    db.tx(|conn| {
        let now = clock.now();
        let eligible: Option<(i64, bool)> = conn.query_row(
            &format!(
                "SELECT route.id, EXISTS(SELECT 1 FROM blockers b
                   WHERE b.workspace=w.workspace AND b.slug=w.slug AND b.id=w.card_id AND {ORDINARY_SETTLEMENT})
                 FROM task_link_wakes w
                 JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug AND s.session=w.session
                 JOIN ticket_assignments a ON a.workspace=w.workspace AND a.slug=w.slug
                           AND a.incarnation=w.incarnation AND a.epoch=w.epoch
                 JOIN sessions session ON session.workspace=w.workspace AND session.name=w.session
                 JOIN session_route_generations route ON route.workspace=w.workspace AND route.session=w.session
                 WHERE w.card_id=?1 AND w.workspace=?2 AND w.state='claimed'
                   AND w.deadline=?3 AND w.deadline>?4 AND {OPEN_TICKET_SQL} AND {LIVE}"
            ),
            params![claim.card_id, claim.key, claim.deadline, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?;
        let Some((route, ordinary)) = eligible else {
            return Ok(None);
        };
        if ordinary {
            conn.execute(
                "UPDATE task_link_wakes SET observe_route=?2, observe_until=deadline WHERE card_id=?1",
                params![claim.card_id, route],
            )?;
        }
        Ok(Some(now))
    })
}

/// Run the CLI's unchanged transport wait for a committed claim; report only an accepted receipt for this B id.
pub(crate) async fn deliver(
    db: &Mutex<Db>,
    clock: &dyn Clock,
    notify: &dyn Notify,
    claim: Claim,
) -> Result<Option<String>, Error> {
    dispatch(db, clock, notify, claim, false).await
}

async fn dispatch(
    db: &Mutex<Db>,
    clock: &dyn Clock,
    notify: &dyn Notify,
    claim: Claim,
    background: bool,
) -> Result<Option<String>, Error> {
    let dispatched_at = {
        let db = lock(db);
        let Some(dispatched_at) = admit(&db, &claim, clock)? else {
            finish(&db, &claim, clock, Receipt::Ineligible)?;
            if background {
                crate::daemon::events::publish(
                    &db,
                    crate::daemon::events::DaemonEvent::BlockerMoved,
                );
            }
            return Ok(None);
        };
        dispatched_at
    };
    let send = notify.notify(&claim.session, &claim.text);
    let result = if background {
        tokio::select! {
            result = send => result,
            () = clock.sleep(BACKGROUND_TIMEOUT) => Err(Error::Unanswered("background wait notice timed out".to_owned())),
        }
    } else {
        send.await
    };
    if let Err(e) = &result {
        tracing::info!(workspace = %claim.key, card_id = claim.card_id, session = %claim.session,
            error = %e.message(), "wait wake delivery unconfirmed");
    }
    let receipt = if result.is_ok() {
        Receipt::Accepted { dispatched_at }
    } else {
        Receipt::Unconfirmed
    };
    let db = lock(db);
    let accepted = finish(&db, &claim, clock, receipt)?;
    if background {
        crate::daemon::events::publish(&db, crate::daemon::events::DaemonEvent::BlockerMoved);
    }
    Ok(accepted.then_some(claim.session))
}

/// Age out claims even if there is no new work. Keep both updates bounded and discard bodies on terminalization.
fn reap(db: &Db, clock: &dyn Clock) -> Result<(), Error> {
    let now = clock.now();
    let removable = format!(
        "SELECT w.card_id FROM task_link_wakes w WHERE w.terminal_ts<=?1 AND NOT (
            {WAIT_WAKE_FAILURE} AND EXISTS (
              SELECT 1 FROM subjects s
              JOIN ticket_assignments a ON a.workspace=w.workspace AND a.slug=w.slug
                       AND a.incarnation=w.incarnation AND a.epoch=w.epoch
              WHERE s.workspace=w.workspace AND s.slug=w.slug AND s.session=w.session
                AND {OPEN_TICKET_SQL} AND {}
            )
         )",
        unacknowledged_ordinary_wake(),
    );
    let due: bool = db.conn().query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM task_link_wakes WHERE deadline<=?2)
                     OR EXISTS({removable})"
        ),
        params![now - RECEIPT_SECONDS, now],
        |r| r.get(0),
    )?;
    if !due {
        return Ok(());
    }
    db.tx(|conn| {
        let now = clock.now();
        conn.execute(
            "UPDATE task_link_wakes SET state=CASE state WHEN 'claimed' THEN 'unconfirmed' ELSE 'expired' END,
                    deadline=NULL, text=NULL, terminal_ts=?1
              WHERE card_id IN (SELECT card_id FROM task_link_wakes WHERE deadline<=?1
                                ORDER BY deadline LIMIT ?2)",
            params![now, REAP_LIMIT],
        )?;
        conn.execute(
            &format!("DELETE FROM task_link_wakes WHERE card_id IN (
                         {removable} ORDER BY w.terminal_ts LIMIT ?2)"),
            params![now - RECEIPT_SECONDS, REAP_LIMIT],
        )?;
        Ok(())
    })
}

/// One bounded pool for *all* workspaces, owned by the existing `BlockersPass`. The pass never awaits a delivery. Oldest
/// B ids go first globally; new notices cannot overtake them. Slow transports cannot keep a slot longer than the
/// background timeout. Dropping this pool aborts local waiters, not transport effects; the DB reaps their claims.
#[derive(Debug, Default)]
pub(crate) struct DispatchPool {
    deliveries: JoinSet<Result<(), Error>>,
    pass_signal: JoinSet<()>,
}

impl DispatchPool {
    #[cfg(test)]
    #[allow(
        clippy::unwrap_used,
        reason = "a dispatcher failure must fail the test"
    )]
    pub(crate) async fn tick_and_join(&mut self, swarm: &Swarm) {
        self.tick(swarm).unwrap();
        self.join().await;
    }

    #[cfg(test)]
    #[allow(
        clippy::unwrap_used,
        reason = "a dispatcher failure must fail the test"
    )]
    pub(crate) async fn join(&mut self) {
        while let Some(done) = self.deliveries.join_next().await {
            done.unwrap().unwrap();
        }
        while let Some(done) = self.pass_signal.join_next().await {
            done.unwrap();
        }
    }

    pub(crate) fn tick(&mut self, swarm: &Swarm) -> Result<(), Error> {
        reap(&swarm.db(), swarm.clock.as_ref())?;
        self.schedule(swarm)
    }

    /// The pass can fill spare slots again after settlement. Claim before spawning so it cannot schedule the same
    /// decision twice even if the earlier tasks have not started yet.
    pub(crate) fn schedule(&mut self, swarm: &Swarm) -> Result<(), Error> {
        while let Some(done) = self.deliveries.try_join_next() {
            match done {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!(error = %e.message(), "wait wake dispatch failed"),
                Err(e) => tracing::warn!(error = %e, "wait wake dispatcher task failed"),
            }
        }
        let free = PARALLEL.saturating_sub(self.deliveries.len());
        if free == 0 {
            return Ok(());
        }
        let db = swarm.db();
        let clock = swarm.clock.as_ref();
        let mut stmt = db.conn().prepare(
            "SELECT card_id FROM task_link_wakes WHERE state='pending' AND deadline>?1 ORDER BY card_id LIMIT ?2",
        )?;
        // Skipped claims consume the bounded scan, not a worker slot.
        let ids = stmt
            .query_map(params![clock.now(), REAP_LIMIT], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let scan_full = i64::try_from(ids.len()).map_err(Error::internal)? == REAP_LIMIT;
        drop(stmt);
        let mut skipped = false;
        for id in ids {
            if self.deliveries.len() == PARALLEL {
                break;
            }
            let (item, ineligible) = claim_pending(&db, id, clock)?;
            skipped |= ineligible;
            let Some(item) = item else {
                continue;
            };
            let (db, clock, notify) = (
                Arc::clone(&swarm.db),
                Arc::clone(&swarm.clock),
                Arc::clone(&swarm.notify),
            );
            self.deliveries.spawn(async move {
                dispatch(&db, clock.as_ref(), notify.as_ref(), item, true).await?;
                Ok(())
            });
        }
        if skipped || (scan_full && self.deliveries.len() < PARALLEL) {
            // Signal outside the round's task-local suppression: if the last scan found a failure, it needs
            // projection, and a full scan with spare capacity needs another batch. Neither costs a delivery slot.
            while self.pass_signal.try_join_next().is_some() {}
            if self.pass_signal.is_empty() {
                let db = Arc::clone(&swarm.db);
                self.pass_signal.spawn(async move {
                    crate::daemon::events::publish(
                        &lock(&db),
                        crate::daemon::events::DaemonEvent::BlockerMoved,
                    );
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::future::pending;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::Barrier;

    use overlord_core::FakeClock;
    use overlord_testkit::World;

    use super::*;
    use crate::idleness::engine::fixture::{Fixture, KEY, T0};
    use crate::idleness::records;
    use crate::notice::{RecordingNotify, RpcNotify};
    use crate::rpc::backend::BoxFuture;
    use crate::store::task_deps;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    fn seed(db: &Db, key: &str, holder: &str) {
        init_workspace(
            db,
            key,
            &format!("Lead{holder}"),
            T0,
            &WorkspaceFields::default(),
        )
        .unwrap();
        db.conn().execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?1, ?2, 'worker', ?3)",
            params![key, holder, T0],
        ).unwrap();
        db.conn().execute(
            "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?1, 'a', ?2, ?3), (?1, 'b', NULL, ?3)",
            params![key, holder, T0],
        ).unwrap();
    }

    fn panel_clear(db: &Db, key: &str) -> i64 {
        let link = task_deps::declare(db, key, "a", "b", "fixture", "Ann", T0).unwrap();
        records::clear_entry(
            db,
            key,
            link.card_id,
            records::Clearer::User,
            "user",
            "cleared",
            T0,
        )
        .unwrap();
        link.card_id
    }

    fn state(db: &Db, id: i64) -> Option<String> {
        db.conn()
            .query_row(
                "SELECT state FROM task_link_wakes WHERE card_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .unwrap()
    }

    fn woken(db: &Db, id: i64) -> Option<f64> {
        db.conn()
            .query_row(
                "SELECT woken_ts FROM task_deps WHERE card_id=?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[tokio::test]
    async fn manual_wake_recovers_pending_but_never_replays_claimed_and_fences_late_acceptance() {
        let world = World::new();
        let path = overlord_db::path_in(&world.state_dir());
        let open = || Db::open(&path, &world.env).unwrap();
        let clock = FakeClock::new(T0);
        let db = open();
        seed(&db, KEY, "Ann");
        seed(&db, "/other", "Ira");
        let abandoned = panel_clear(&db, KEY);
        let pending = panel_clear(&db, "/other");
        drop(db);

        let start = Barrier::new(2);
        let compete = || {
            let db = open();
            start.wait();
            claim(&db, abandoned, &clock).unwrap()
        };
        let (one, two) = std::thread::scope(|scope| {
            let first = scope.spawn(compete);
            let second = scope.spawn(compete);
            (first.join().unwrap(), second.join().unwrap())
        });
        let abandoned_claim = match (one, two) {
            (Some(item), None) | (None, Some(item)) => item,
            other => panic!("exactly one connection must win the claim: {other:?}"),
        };

        // New dispatcher, no in-memory state. Pending survives; in-flight is not a retry candidate.
        let db = Mutex::new(open());
        let notify = RecordingNotify::default();
        assert!(claim(&lock(&db), abandoned, &clock).unwrap().is_none());
        let item = claim(&lock(&db), pending, &clock).unwrap().unwrap();
        assert_eq!(
            deliver(&db, &clock, &notify, item)
                .await
                .unwrap()
                .as_deref(),
            Some("Ira")
        );
        assert_eq!(woken(&lock(&db), pending), Some(T0));

        let expires = panel_clear(&lock(&db), "/other");
        clock.advance(Duration::from_secs(3601));
        reap(&lock(&db), &clock).unwrap();
        assert_eq!(state(&lock(&db), abandoned).as_deref(), Some("unconfirmed"));
        assert_eq!(state(&lock(&db), expires).as_deref(), Some("expired"));
        assert!(
            !finish(
                &lock(&db),
                &abandoned_claim,
                &clock,
                Receipt::Accepted { dispatched_at: T0 },
            )
            .unwrap()
        );
        assert_eq!(woken(&lock(&db), abandoned), None);
        assert!(claim(&lock(&db), abandoned, &clock).unwrap().is_none());
        assert!(claim(&lock(&db), expires, &clock).unwrap().is_none());
        assert_eq!(lock(&notify.sent).len(), 1);
        assert_eq!(
            lock(&db)
                .conn()
                .query_row(
                    "SELECT count(*) FROM task_link_wakes WHERE text IS NOT NULL",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap(),
            0
        );

        clock.advance(Duration::from_secs(604_801));
        reap(&lock(&db), &clock).unwrap();
        assert_eq!(state(&lock(&db), abandoned), None);
        assert!(claim(&lock(&db), abandoned, &clock).unwrap().is_none());
        let _ = records::clear_entry(
            &lock(&db),
            KEY,
            abandoned,
            records::Clearer::User,
            "user",
            "cleared",
            clock.now(),
        );
        assert_eq!(
            state(&lock(&db), abandoned),
            None,
            "duplicate clear cannot recreate a pruned decision"
        );
    }

    #[tokio::test]
    async fn manual_wake_does_not_follow_assignment_churn_replaced_tickets_or_legacy_duplicate_names()
     {
        let fx = Fixture::new();
        let id = panel_clear(&fx.db(), KEY);
        let old = claim(&fx.db(), id, &fx.clock).unwrap().unwrap();
        fx.db()
            .conn()
            .execute_batch(
                "UPDATE subjects SET session='Bob' WHERE slug='a';
             UPDATE subjects SET session='Ann' WHERE slug='a';",
            )
            .unwrap();
        assert_eq!(
            deliver(&fx.swarm.db, &fx.clock, fx.told.as_ref(), old)
                .await
                .unwrap(),
            None
        );
        assert_eq!(state(&fx.db(), id).as_deref(), Some("ineligible"));

        let id = panel_clear(&fx.db(), KEY);
        fx.db().conn().execute_batch(
            "DELETE FROM subjects WHERE slug='a';
             INSERT INTO subjects (workspace, slug, session, created_ts) SELECT key,'a','Ann',0 FROM workspaces;",
        ).unwrap();
        assert!(claim(&fx.db(), id, &fx.clock).unwrap().is_none());
        assert_eq!(state(&fx.db(), id).as_deref(), Some("ineligible"));

        let id = panel_clear(&fx.db(), KEY);
        seed(&fx.db(), "/legacy", "ann");
        assert!(claim(&fx.db(), id, &fx.clock).unwrap().is_none());
        assert_eq!(state(&fx.db(), id).as_deref(), Some("ineligible"));
        assert_eq!(fx.sent(), Vec::<(String, String)>::new());
    }

    #[test]
    fn manual_wake_does_not_queue_for_an_ambiguous_gone_or_missing_holder() {
        for sql in [
            "INSERT INTO sessions (workspace,name,created_ts) SELECT key,'ann',0 FROM workspaces",
            "UPDATE sessions SET gone_ts=12 WHERE name='Ann'",
            "UPDATE sessions SET retired_ts=12 WHERE name='Ann'",
            "UPDATE subjects SET session=NULL WHERE session='Ann'",
        ] {
            let fx = Fixture::new();
            fx.db().conn().execute(sql, []).unwrap();
            let id = panel_clear(&fx.db(), KEY);
            assert!(
                task_deps::by_card(&fx.db(), KEY, id)
                    .unwrap()
                    .unwrap()
                    .resolved_ts
                    .is_some()
            );
            assert_eq!(state(&fx.db(), id), None, "{sql}");
        }
    }

    #[tokio::test]
    async fn manual_wake_receipt_cannot_stamp_a_redeclared_link() {
        let fx = Fixture::new();
        let old_id = panel_clear(&fx.db(), KEY);
        let old = claim(&fx.db(), old_id, &fx.clock).unwrap().unwrap();
        let new_id = panel_clear(&fx.db(), KEY);
        assert_ne!(old_id, new_id);
        assert_eq!(
            deliver(&fx.swarm.db, &fx.clock, fx.told.as_ref(), old)
                .await
                .unwrap()
                .as_deref(),
            Some("Ann")
        );
        assert_eq!(state(&fx.db(), old_id).as_deref(), Some("accepted"));
        assert_eq!(state(&fx.db(), new_id).as_deref(), Some("pending"));
        assert_eq!(woken(&fx.db(), new_id), None);
    }

    #[derive(Debug)]
    struct SlowNotice(tokio::sync::mpsc::UnboundedSender<String>);

    impl Notify for SlowNotice {
        fn notify<'a>(&'a self, session: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.0.send(session.to_owned()).unwrap();
                if session == "Ann" {
                    pending::<()>().await;
                }
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn manual_wake_pool_is_global_and_a_stalled_workspace_does_not_block_others() {
        let mut fx = Fixture::new();
        let (sent, mut received) = tokio::sync::mpsc::unbounded_channel();
        fx.swarm.notify = Arc::new(SlowNotice(sent));
        let stalled = panel_clear(&fx.db(), KEY);
        for n in 1..=PARALLEL {
            let key = format!("/workspace-{n}");
            seed(&fx.db(), &key, &format!("Worker{n}"));
            panel_clear(&fx.db(), &key);
        }
        let mut pool = DispatchPool::default();
        pool.tick(&fx.swarm).unwrap();
        assert_eq!(pool.deliveries.len(), PARALLEL);
        let mut first = Vec::new();
        for _ in 0..PARALLEL {
            first.push(
                tokio::time::timeout(Duration::from_secs(2), received.recv())
                    .await
                    .unwrap()
                    .unwrap(),
            );
        }
        assert!(first.iter().any(|name| name == "Ann"));
        let last = format!("Worker{PARALLEL}");
        assert!(!first.contains(&last));
        assert_eq!(state(&fx.db(), stalled).as_deref(), Some("claimed"));
        pool.tick(&fx.swarm).unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), received.recv())
                .await
                .unwrap(),
            Some(last)
        );

        // No new work is needed to expire a stalled claim. Even a restarted pass won't invoke it again.
        fx.clock.advance(Duration::from_secs(301));
        drop(pool);
        let mut reboot = DispatchPool::default();
        reboot.tick(&fx.swarm).unwrap();
        assert_eq!(state(&fx.db(), stalled).as_deref(), Some("unconfirmed"));
        assert!(reboot.deliveries.is_empty());
        assert!(received.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_bounded_scan_of_ineligible_rows_requests_another_pass() {
        use crate::daemon::events::{DaemonEvent, drain, in_round};
        use crate::store::sessions::record_pane_read;

        let fx = Fixture::new();
        for _ in 0..REAP_LIMIT {
            panel_clear(&fx.db(), KEY);
        }
        seed(&fx.db(), "/eligible", "Ira");
        let eligible = panel_clear(&fx.db(), "/eligible");
        record_pane_read(&fx.db(), KEY, "Ann", true, T0).unwrap();
        drain(&fx.db()).unwrap();

        let mut pool = DispatchPool::default();
        in_round(async { pool.tick_and_join(&fx.swarm).await }).await;
        assert_eq!(fx.sent(), []);
        assert_eq!(state(&fx.db(), eligible).as_deref(), Some("pending"));
        assert_eq!(drain(&fx.db()).unwrap(), [DaemonEvent::BlockerMoved]);

        in_round(async { pool.tick_and_join(&fx.swarm).await }).await;
        assert_eq!(state(&fx.db(), eligible).as_deref(), Some("accepted"));
        let sent = fx.sent();
        let [(recipient, _)] = sent.as_slice() else {
            panic!("expected one wake: {sent:?}");
        };
        assert_eq!(recipient, "Ira");
    }

    #[tokio::test]
    async fn a_bounded_refill_signal_does_not_take_a_transport_slot() {
        use crate::daemon::events::in_round;
        use crate::store::sessions::record_pane_read;

        let fx = Fixture::new();
        for _ in 0..REAP_LIMIT - i64::try_from(PARALLEL - 1).unwrap() {
            panel_clear(&fx.db(), KEY);
        }
        seed(&fx.db(), "/eligible", "Ira");
        for _ in 1..PARALLEL {
            panel_clear(&fx.db(), "/eligible");
        }
        record_pane_read(&fx.db(), KEY, "Ann", true, T0).unwrap();
        let mut pool = DispatchPool::default();

        in_round(async {
            pool.tick(&fx.swarm).unwrap();
            let last = panel_clear(&fx.db(), "/eligible");
            pool.schedule(&fx.swarm).unwrap();
            assert_eq!(state(&fx.db(), last).as_deref(), Some("claimed"));
            pool.join().await;
            assert_eq!(state(&fx.db(), last).as_deref(), Some("accepted"));
        })
        .await;
        assert_eq!(fx.sent().len(), PARALLEL);
    }

    #[tokio::test]
    async fn manual_wake_real_local_child_reads_follow_up_and_drops_response_no_second_invocation()
    {
        use crate::rpc::on_runtime::OnRuntime;
        use crate::rpc::supervisor::process::OsProcesses;
        use crate::tests::rpc_support::{Fake, SESSION, recorded, spec, supervisor};

        fn notices(fake: &Fake) -> Vec<serde_json::Value> {
            recorded(fake)
                .into_iter()
                .filter(|frame| frame["type"] == "prompt")
                .collect()
        }

        let mut fx = Fixture::new();
        let fake = Fake::new();
        let program = fake.root().join("synthetic-omp");
        // An actual OS child, no provider and no real OMP config. It speaks only ready/get_state/command replies and
        // logs the one notice frame before exiting without an answer. All paths are under the synthetic test world.
        std::fs::write(&program, r#"#!/bin/sh
printf '%s\n' '{"type":"ready","protocolVersion":1,"supportedProtocolVersions":[1],"maxFrameBytes":1048576}'
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$FAKE_AGENT_LOG"
    case "$line" in
        *'"type":"prompt"'*) exit 3 ;;
    esac
    id=$(printf '%s\n' "$line" | /usr/bin/sed 's/.*"id":"\([^"]*\)".*/\1/')
    command=$(printf '%s\n' "$line" | /usr/bin/sed 's/.*"type":"\([^"]*\)".*/\1/')
    printf '{"type":"response","command":"%s","id":"%s","success":true,"data":{"isSettled":true}}\n' "$command" "$id"
done
"#).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fake = fake.with("OVERLORD_OMP", program.to_string_lossy());
        let (sup, _, _) = supervisor(&fake, &fx.clock, |opts| {
            opts.processes = Arc::new(OsProcesses);
        });
        let child = spec(&fake);
        let start = || async {
            tokio::time::timeout(Duration::from_secs(5), sup.start(&child))
                .await
                .unwrap()
                .unwrap();
        };
        start().await;
        seed(&fx.db(), "/local-child", SESSION);
        let id = panel_clear(&fx.db(), "/local-child");
        fx.swarm.notify = Arc::new(RpcNotify::new(Arc::new(OnRuntime::new(
            Arc::new(sup.clone()),
            tokio::runtime::Handle::current(),
        ))));
        let mut pool = DispatchPool::default();
        pool.tick(&fx.swarm).unwrap();
        tokio::time::timeout(Duration::from_secs(5), pool.deliveries.join_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(state(&fx.db(), id).as_deref(), Some("unconfirmed"));
        assert_eq!(woken(&fx.db(), id), None);
        let wire = notices(&fake);
        let [one] = wire.as_slice() else {
            panic!("expected exactly one follow-up: {wire:?}")
        };
        assert!(
            one["message"]
                .as_str()
                .unwrap()
                .contains(&format!("B{id} cleared"))
        );
        sup.stop(SESSION).await.unwrap();
        start().await;
        fx.clock.advance(Duration::from_secs(301));
        let mut fresh = DispatchPool::default();
        fresh.tick(&fx.swarm).unwrap();
        assert!(
            fresh.deliveries.is_empty(),
            "a fresh pass cannot retry an uncertain decision"
        );
        assert_eq!(notices(&fake), wire);
        sup.stop(SESSION).await.unwrap();
    }
}
