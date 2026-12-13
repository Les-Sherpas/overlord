//! The daemon's typed event bus: a fact one part of overlordd saw, published so the passes that weigh it run before
//! their round's own wait.
//!
//! The timer stays the backstop, and it is the invariant that makes this safe: an event can only make a pass run
//! *sooner*, never postpone one. The boot loop still runs every pass in [`PASS_ORDER`](super::boot::PASS_ORDER) at
//! [`SNAPSHOT_SECONDS`](super::boot::SNAPSHOT_SECONDS), so a partial round that does nothing costs nothing, and a
//! pass whose event never fires still runs on the clock.
//!
//! Publishing is a typed call: a producer names a [`DaemonEvent`], and the event names the passes it makes due
//! ([`DaemonEvent::passes`]), whether the supervisor's own pass is due ([`DaemonEvent::supervisor`]) and whether the
//! upgrade advise pass is ([`DaemonEvent::upgrade`]). Nothing parses a log line or a rendered message.
//!
//! A burst coalesces twice. The two wakes are `tokio::sync::Notify`, so N events published while a pass runs wake it
//! once more, not N times; and a partial round runs at most once per [`PARTIAL_GAP`](super::boot::PARTIAL_GAP), with
//! the due set kept until it is taken.
//!
//! What is deliberately *not* here: rows whose only event is outside the process. A GitHub webhook has no receiver in
//! overlordd (`POST /api/vigie/events` is Vigie's, HMAC-signed, and carries no GitHub event), the processing queue is
//! a directory read from the session's own process, and "no output for N minutes" is the absence of an event.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use super::Wake;
use super::boot::PassName;

/// How often overlordd drains the cross-process rows [`publish`] appended: the same second as the cron listener's
/// poll, so an event a verb in a session's own process published reaches the passes about as fast as one the
/// supervisor saw itself.
pub const EVENTS_POLL_SECONDS: u64 = 1;

/// A fact one part of overlordd saw happen, published so the passes that weigh it run before their next round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DaemonEvent {
    /// A session's turn ended (omp's `session_settled`): its agent is idle, so its reviewer slot frees up, its nudge
    /// clock starts and a stall clock that was running stops.
    TurnEnded,
    /// A tool call's result arrived (`tool_execution_end`): the call is no longer in flight.
    ToolResult,
    /// A ticket's progress moved: a commit on its branch, a note on it, or a watcher run.
    Progress,
    /// A merge slot's pull request moved: a merge, a push, a check run read, or a close.
    SlotMoved,
    /// A declared wait was declared, held, released or answered.
    WaitMoved,
    /// A review request was assigned, settled or taken back.
    ReviewMoved,
    /// A node linked, unlinked or was seen silent.
    NodeMoved,
    /// A merge call's lease was spent by its merge.
    CallSpent,
    /// The upgrade job reported a result.
    UpgradeMoved,
}

impl DaemonEvent {
    /// The name this event travels under ([`publish`] and [`drain`]), one per variant.
    pub const fn name(self) -> &'static str {
        match self {
            DaemonEvent::TurnEnded => "turn_ended",
            DaemonEvent::ToolResult => "tool_result",
            DaemonEvent::Progress => "progress",
            DaemonEvent::SlotMoved => "slot_moved",
            DaemonEvent::WaitMoved => "wait_moved",
            DaemonEvent::ReviewMoved => "review_moved",
            DaemonEvent::NodeMoved => "node_moved",
            DaemonEvent::CallSpent => "call_spent",
            DaemonEvent::UpgradeMoved => "upgrade_moved",
        }
    }

    /// The event `name` travels as, or `None` for a row written by a release that knows an event this one does not.
    pub fn from_name(name: &str) -> Option<DaemonEvent> {
        [
            DaemonEvent::TurnEnded,
            DaemonEvent::ToolResult,
            DaemonEvent::Progress,
            DaemonEvent::SlotMoved,
            DaemonEvent::WaitMoved,
            DaemonEvent::ReviewMoved,
            DaemonEvent::NodeMoved,
            DaemonEvent::CallSpent,
            DaemonEvent::UpgradeMoved,
        ]
        .into_iter()
        .find(|e| e.name() == name)
    }

    /// The passes this event makes due. The boot loop runs those in `PASS_ORDER` at its next partial round; a pass
    /// absent here still runs at the round's own wait.
    pub const fn passes(self) -> &'static [PassName] {
        match self {
            DaemonEvent::TurnEnded => &[
                PassName::Wake,
                PassName::Hung,
                PassName::Reconcile,
                PassName::Reviewers,
                PassName::Tickets,
            ],
            DaemonEvent::ToolResult => &[PassName::Hung],
            DaemonEvent::Progress => &[PassName::Reconcile, PassName::Tickets],
            DaemonEvent::SlotMoved => &[
                PassName::Prs,
                PassName::Reviewers,
                PassName::Orchestrator,
                PassName::Sweeper,
                PassName::Tickets,
            ],
            DaemonEvent::WaitMoved => &[PassName::Waits, PassName::Reconcile, PassName::Tickets],
            DaemonEvent::ReviewMoved => &[PassName::Reviewers, PassName::Tickets],
            DaemonEvent::NodeMoved => &[PassName::Nodes, PassName::Waits],
            DaemonEvent::CallSpent => &[PassName::Orchestrator, PassName::Tickets],
            DaemonEvent::UpgradeMoved => &[],
        }
    }

    /// Whether the supervisor's own pass (`supervisor.pass`, a job) is due: the rows it weighs — the idle nudges, the
    /// no-turn tickets, the stuck merges, the held reviews — are all ages over a fact this event just moved.
    pub const fn supervisor(self) -> bool {
        matches!(
            self,
            DaemonEvent::TurnEnded
                | DaemonEvent::Progress
                | DaemonEvent::SlotMoved
                | DaemonEvent::WaitMoved
                | DaemonEvent::ReviewMoved
                | DaemonEvent::CallSpent
        )
    }

    /// Whether the upgrade advise pass is due: the job's own result is the event that settles its handoff.
    pub const fn upgrade(self) -> bool {
        matches!(self, DaemonEvent::UpgradeMoved)
    }

    /// Whether the sweeper's own pass is due (`sweeper.pass`, a job): the row it weighs
    /// ([`SWEEPER_RECHECK_MINUTES`](crate::config::stored::SWEEPER_RECHECK_MINUTES)) is an age over a closed pull
    /// request or a merged commit, which is a slot event.
    pub const fn sweeper(self) -> bool {
        matches!(self, DaemonEvent::SlotMoved | DaemonEvent::CallSpent)
    }
}

/// What the bus holds between two rounds: the passes an event made due, and the two job passes an event made due.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Due {
    pub passes: BTreeSet<PassName>,
    pub supervisor: bool,
    pub upgrade: bool,
    pub sweeper: bool,
}

impl Due {
    /// Whether nothing at all is due.
    pub fn is_empty(&self) -> bool {
        self.passes.is_empty() && !self.supervisor && !self.upgrade && !self.sweeper
    }
}

/// The daemon's event bus. One value per daemon, shared by every producer; a test that builds its own publishes into
/// nothing, which is the same as no event having happened.
#[derive(Debug)]
pub struct DaemonEvents {
    due: Mutex<Due>,
    /// The boot loop's wake: a pass is due.
    passes: Wake,
    /// The job passes' wake: the supervisor's or the upgrade advise's pass is due.
    jobs: Wake,
    /// The loops outside the boot loop that weigh a turn end (the self-close loop, whose documentalist idle clock
    /// starts there): woken by [`DaemonEvent::TurnEnded`] alone, so a session that settles runs them at once.
    turns: Wake,
}

impl DaemonEvents {
    pub fn new() -> Arc<DaemonEvents> {
        Arc::new(DaemonEvents {
            due: Mutex::new(Due::default()),
            passes: Wake::new(),
            jobs: Wake::new(),
            turns: Wake::new(),
        })
    }

    /// `event` happened: what it makes due runs before the round's own wait. A burst while a pass runs wakes it once
    /// more, not once per event (`Wake` is a `Notify`).
    pub fn publish(&self, event: DaemonEvent) {
        let (passes, jobs) = {
            let mut due = self.due.lock().unwrap_or_else(PoisonError::into_inner);
            due.passes.extend(event.passes());
            let supervisor = event.supervisor();
            let upgrade = event.upgrade();
            let sweeper = event.sweeper();
            due.supervisor |= supervisor;
            due.upgrade |= upgrade;
            due.sweeper |= sweeper;
            (!due.passes.is_empty(), supervisor || upgrade || sweeper)
        };
        if passes {
            self.passes.wake();
        }
        if jobs {
            self.jobs.wake();
        }
        if event == DaemonEvent::TurnEnded {
            self.turns.wake();
        }
    }

    /// The passes an event made due since the last take, cleared; the job flags are left for [`take_jobs`].
    ///
    /// [`take_jobs`]: DaemonEvents::take_jobs
    pub fn take_passes(&self) -> BTreeSet<PassName> {
        std::mem::take(
            &mut self
                .due
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .passes,
        )
    }

    /// The passes an event made due, without clearing them: a partial round inside
    /// [`PARTIAL_GAP`](super::boot::PARTIAL_GAP) waits rather than run, and must not lose the work.
    pub fn due_passes(&self) -> BTreeSet<PassName> {
        self.due
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .passes
            .clone()
    }

    /// The job passes an event made due, cleared: the supervisor's own pass, the upgrade advise's, the sweeper's.
    pub fn take_jobs(&self) -> (bool, bool, bool) {
        let mut due = self.due.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = (due.supervisor, due.upgrade, due.sweeper);
        due.supervisor = false;
        due.upgrade = false;
        due.sweeper = false;
        taken
    }

    /// The boot loop's wake.
    pub fn passes_wake(&self) -> Wake {
        self.passes.clone()
    }

    /// The job passes' wake.
    pub fn jobs_wake(&self) -> Wake {
        self.jobs.clone()
    }

    /// The wake of the loops that weigh a turn end ([`DaemonEvent::TurnEnded`]).
    pub fn turns_wake(&self) -> Wake {
        self.turns.clone()
    }

    /// Whether anything is due right now: what a test asserts an event did without advancing the clock.
    pub fn pending(&self) -> bool {
        !self
            .due
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }
}

tokio::task_local! {
    /// Set for the whole of one round, on the task running it: what [`publish`] checks. A task-local, not a process
    /// flag, so a verb running on its own task in this same process (overlordd's `POST /api/verb` runs one on
    /// `spawn_blocking`) still publishes: only the round's own writes are its own.
    static IN_ROUND: ();
}

/// Publish `event` for the daemon that runs this process's workspace, from a producer that holds only a db handle
/// (a verb, the merge guard, a watcher run): one row in `daemon_events`, which overlordd's `events` loop drains
/// within [`EVENTS_POLL_SECONDS`]. The row is the transport, as `cron_changes` is the cron listener's.
///
/// **A publish from inside a round is dropped**, and that is the invariant that keeps this from spinning: the passes
/// write the very facts they weigh (a `prs` pass records slot events, a `reviewers` pass settles requests), so an
/// event published by a round would make that round due again a second later, forever. It is not a loss: the round
/// already ran every pass that weighs what it just wrote, and a fact another process published meanwhile reaches the
/// next round, exactly as it did before this bus existed. [`in_round`] is how a round says so.
pub fn publish(db: &Db, event: DaemonEvent) -> Result<(), Error> {
    if IN_ROUND.try_with(|()| ()).is_ok() {
        return Ok(());
    }
    db.conn().execute(
        "INSERT INTO daemon_events (event, published_ts) VALUES (?, ?)",
        params![event.name(), now_ts()],
    )?;
    Ok(())
}

/// Run `round` as a round: every [`publish`] inside it (on this task, and on every future it awaits) is dropped.
pub async fn in_round<F: Future>(round: F) -> F::Output {
    IN_ROUND.scope((), round).await
}

/// Take every event published since the last drain, deleting the rows taken. Rows a release this one does not know
/// are dropped, not refused: an older daemon drains what a newer producer wrote rather than stopping on it.
///
/// The whole drain is one transaction, so two overlordd processes (a restart overlapping its predecessor) never take
/// the same row.
pub fn drain(db: &Db) -> Result<Vec<DaemonEvent>, Error> {
    db.atomically(|| -> Result<Vec<DaemonEvent>, Error> {
        let rows: Vec<(i64, String)> = {
            let mut stmt = db
                .conn()
                .prepare("SELECT id, event FROM daemon_events ORDER BY id")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut out = Vec::new();
        for (id, name) in &rows {
            if let Some(event) = DaemonEvent::from_name(name) {
                out.push(event);
            }
            db.conn()
                .execute("DELETE FROM daemon_events WHERE id=?", [id])?;
        }
        Ok(out)
    })
}

/// Epoch seconds, for a row's `published_ts`; the producer's own clock, read for the record alone (no decision reads
/// it: the drain takes every row whatever its time).
fn now_ts() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_end_makes_its_passes_and_the_supervisor_due_and_nothing_else() {
        let events = DaemonEvents::new();
        events.publish(DaemonEvent::TurnEnded);
        assert!(events.pending());
        assert_eq!(
            events.take_passes(),
            BTreeSet::from([
                PassName::Wake,
                PassName::Hung,
                PassName::Reconcile,
                PassName::Reviewers,
                PassName::Tickets,
            ])
        );
        assert_eq!(events.take_jobs(), (true, false, false));
        // Taken once: a second take finds nothing.
        assert!(events.take_passes().is_empty());
        assert_eq!(events.take_jobs(), (false, false, false));
    }

    #[test]
    fn a_burst_of_events_is_one_take_holding_every_pass_it_made_due() {
        let events = DaemonEvents::new();
        events.publish(DaemonEvent::ToolResult);
        events.publish(DaemonEvent::SlotMoved);
        events.publish(DaemonEvent::WaitMoved);
        // The union of the three: the tool result's `hung`, the slot's five, the wait's three.
        assert_eq!(
            events.take_passes(),
            BTreeSet::from([
                PassName::Prs,
                PassName::Reconcile,
                PassName::Hung,
                PassName::Waits,
                PassName::Reviewers,
                PassName::Orchestrator,
                PassName::Sweeper,
                PassName::Tickets,
            ])
        );
    }

    #[test]
    fn the_upgrade_result_is_the_only_event_that_makes_the_advise_pass_due() {
        let events = DaemonEvents::new();
        events.publish(DaemonEvent::UpgradeMoved);
        assert_eq!(events.take_jobs(), (false, true, false));
        assert!(events.take_passes().is_empty());
        assert!(!events.pending());
    }

    #[test]
    fn a_due_set_is_kept_until_it_is_taken() {
        let events = DaemonEvents::new();
        events.publish(DaemonEvent::SlotMoved);
        // Read twice, the same set: a partial round inside `PARTIAL_GAP` waits without losing it.
        assert_eq!(events.due_passes(), events.due_passes());
        assert_eq!(events.due_passes(), events.take_passes());
        // The passes are taken; the job flags are `take_jobs`'s, so the bus is still pending until those are taken.
        assert!(events.pending());
        assert_eq!(events.take_jobs(), (true, false, true));
        assert!(!events.pending());
    }

    #[test]
    fn a_slot_moving_makes_the_sweeper_due_and_a_turn_end_does_not() {
        let events = DaemonEvents::new();
        events.publish(DaemonEvent::SlotMoved);
        assert_eq!(events.take_jobs(), (true, false, true));
        // A turn end weighs the supervisor's pass and nothing the sweeper reads.
        events.publish(DaemonEvent::TurnEnded);
        assert_eq!(events.take_jobs(), (true, false, false));
    }

    #[test]
    fn every_event_round_trips_through_its_travelling_name() {
        for event in [
            DaemonEvent::TurnEnded,
            DaemonEvent::ToolResult,
            DaemonEvent::Progress,
            DaemonEvent::SlotMoved,
            DaemonEvent::WaitMoved,
            DaemonEvent::ReviewMoved,
            DaemonEvent::NodeMoved,
            DaemonEvent::CallSpent,
            DaemonEvent::UpgradeMoved,
        ] {
            assert_eq!(DaemonEvent::from_name(event.name()), Some(event));
        }
        // A row a release this one does not know is dropped, never a panic.
        assert_eq!(DaemonEvent::from_name("a_later_release"), None);
    }
}
