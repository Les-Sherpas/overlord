//! What covers a stop, and who may end a card. A stop is declared when an open ask, task link, wait or parked card,
//! derived wait or (while `subjects.auto-close` is on) merged pull request covers it ([`covered`]); the cards Overlord
//! itself opens for a broken stop
//! ([`open_broken`], [`clear_broken`]) and the spec's "Who clears" table ([`may_clear`]) live here too.

use overlord_core::Error;
use overlord_core::clock::Clock;
use overlord_core::jobs::USER_SENDER;
use overlord_db::Db;
use rusqlite::Connection;

use super::{autoclose, wake};
use crate::config::stored::auto_close;
use crate::daemon::events::{DaemonEvent, publish};
use crate::notice::Notice;
use crate::store::asks::{pending_asks, pending_handoff};
use crate::store::blockers::{self, BlockerKind, BlockerRow, NewBlocker, WaitGeneration};
use crate::store::sessions::{main_name, read_session};
use crate::store::task_deps;
use crate::store::task_links::{LinkRow, LinkState, links_of};
use crate::store::tickets::{TicketRecord, needs_handoff_close, record_of, require_handoff_close};
use crate::swarm::waiting_on::{WaitingKind, waiting_on_one};

/// Who ends a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clearer<'a> {
    Overlord,
    User,
    Session(&'a str),
}

/// What records a ticket's stop, source by source: one flag or count per source, the shape the gate reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent flag per record source"
)]
pub struct Covered {
    /// The session has an open ask, or main has an open question for this ticket.
    pub ask: bool,
    /// Open task links the ticket holds.
    pub deps: usize,
    /// Open wait and parked cards.
    pub cards: usize,
    /// `waiting_on` derives a wait Overlord opens a card for itself.
    pub derived: bool,
    /// Every pull request link merged, with at least one.
    pub all_merged: bool,
    /// The workspace's `subjects.auto-close` is on: overlord closes a ticket whose every pull request merged, so
    /// [`Self::all_merged`] records the stop. Off, a merged ticket's session still owes its stop a record
    /// (`subject_close`, or a wait for what comes after the merge).
    pub merge_closes: bool,
}

impl Covered {
    /// Overlord's autoclose ends the ticket: every pull request merged and `subjects.auto-close` on.
    pub fn done_by_merge(&self) -> bool {
        self.all_merged && self.merge_closes
    }

    /// Any source records it: `ask || deps > 0 || cards > 0 || derived || done_by_merge()`.
    pub fn declared(&self) -> bool {
        self.ask || self.deps > 0 || self.cards > 0 || self.derived || self.done_by_merge()
    }
}

/// What records `slug`'s stop. `session` is the holder whose own open ask counts. `derived` is true
/// when `waiting_on` gives `CiRunning`, `MergePreparing`, `MergeCall`, `MergeCalled` or `BaseBusy`; never on
/// `MergeNeedsReview`: the slot needs a clean owner review of its current head, not a wait on Overlord.
pub fn covered(
    db: &Db,
    key: &str,
    slug: &str,
    session: Option<&str>,
    now: f64,
) -> Result<Covered, Error> {
    let ask = match session {
        Some(s) => {
            !pending_asks(db, &[s.to_owned()])?.is_empty() || pending_handoff(db, key, slug)?
        }
        None => false,
    };
    let mut cards = 0;
    for card in blockers::open_of(db, key, slug)? {
        if matches!(card.kind, BlockerKind::Wait | BlockerKind::Parked)
            && !attached_ci_wait_superseded(db, key, &card)?
        {
            cards += 1;
        }
    }
    let derived = waiting_on_one(db, key, slug, now)?.is_some_and(|w| {
        matches!(
            w.kind,
            WaitingKind::CiRunning
                | WaitingKind::MergePreparing
                | WaitingKind::MergeCall
                | WaitingKind::MergeCalled
                | WaitingKind::BaseBusy
        )
    });
    let links = links_of(db, key, slug)?;
    let all_merged =
        links.iter().any(|l| l.state == LinkState::Merged) && !links.iter().any(LinkRow::left);
    Ok(Covered {
        ask,
        deps: task_deps::open_of(db, key, slug)?.len(),
        cards,
        derived,
        all_merged,
        merge_closes: crate::config::stored::auto_close(db, key)?
            && !needs_handoff_close(db, key, slug)?,
    })
}

pub(crate) fn attached_ci_scope(card: &BlockerRow) -> Option<(i64, &str)> {
    attached_ci_scope_fields(
        card.kind,
        &card.name,
        card.raised_by == crate::notice::OVERLORD,
        card.detail.as_deref(),
    )
}

pub(crate) fn attached_ci_scope_fields<'a>(
    kind: BlockerKind,
    name: &str,
    raised_by_overlord: bool,
    detail: Option<&'a str>,
) -> Option<(i64, &'a str)> {
    if kind != BlockerKind::Wait || name != "pr-checks-done" || !raised_by_overlord {
        return None;
    }
    let (slot, head) = detail?.split_once(':')?;
    Some((slot.parse().ok()?, head))
}

/// An automatically derived CI card for an attached head holds only while that same slot/head is current.
pub(crate) fn attached_ci_wait_superseded(
    db: &Db,
    key: &str,
    card: &BlockerRow,
) -> Result<bool, Error> {
    let Some(scope) = attached_ci_scope(card) else {
        return Ok(false);
    };
    attached_ci_scope_superseded(db, key, scope)
}

pub(crate) fn attached_ci_scope_superseded(
    db: &Db,
    key: &str,
    (slot_no, head): (i64, &str),
) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT NOT EXISTS (
            SELECT 1 FROM merge_slot s JOIN task_links l
              ON l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.pr=s.pr AND l.repo=lower(s.repo)
             WHERE s.workspace=?1 AND s.slot_no=?2 AND s.head_sha=?3
               AND s.state<>'cancelled' AND (l.checks_head IS NULL OR l.checks_head=?3)
        )",
        (key, slot_no, head),
        |row| row.get(0),
    )?)
}

/// A terminal probe with a tracked wake; only its exact holder assignment can inherit the stop or wake.
pub(crate) struct ManagedWatchClear {
    pub cleared_at: f64,
    pub wake_pending: bool,
    pub wake_accepted_at: Option<f64>,
}

pub(crate) fn main_watch_clear_since(
    db: &Db,
    key: &str,
    slug: &str,
    since: f64,
    now: f64,
) -> Result<Option<ManagedWatchClear>, Error> {
    let (cleared_at, wake_pending, wake_accepted_at) = db.conn().query_row(
        "WITH clears AS (
           SELECT b.cleared_ts, w.deadline>?4 AS wake_pending,
                  CASE WHEN b.woken_incarnation=a.incarnation AND b.woken_epoch=a.epoch
                       THEN b.woken_ts END AS accepted_at
             FROM blockers b
             JOIN ticket_assignments a ON a.workspace=b.workspace AND a.slug=b.slug AND a.epoch=b.managed_clear_epoch
             LEFT JOIN task_link_wakes w ON w.card_id=b.id AND w.workspace=b.workspace
               AND w.incarnation=a.incarnation AND w.epoch=a.epoch
            WHERE b.workspace=?1 AND b.slug=?2 AND b.cleared_ts IS NOT NULL
              AND b.tracked_probe_wake
         )
         SELECT MAX(cleared_ts), COALESCE(MAX(wake_pending), 0), MAX(accepted_at)
           FROM clears WHERE cleared_ts>=?3 OR accepted_at>=?3 OR wake_pending",
        (key, slug, since, now),
        |r| Ok((r.get::<_, Option<f64>>(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(cleared_at.map(|cleared_at| ManagedWatchClear {
        cleared_at,
        wake_pending,
        wake_accepted_at,
    }))
}

/// Open the broken-infra or broken-agent card `cause` on `slug`, raised by Overlord. Idempotent on
/// `(slug, kind, cause)`: the open card's id comes back.
#[allow(
    clippy::too_many_arguments,
    reason = "the contract the gate, the ladder and the infra cards call (docs/plans/2026-12-17-agent-idleness.md)"
)]
pub fn open_broken(
    db: &Db,
    key: &str,
    slug: &str,
    kind: BlockerKind,
    cause: &str,
    prose: &str,
    detail: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    if !matches!(kind, BlockerKind::BrokenInfra | BlockerKind::BrokenAgent) {
        return Err(Error::internal(format!(
            "open_broken opens broken-infra and broken-agent cards, not {}",
            kind.as_str()
        )));
    }
    let (id, _) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind,
            name: cause,
            target: None,
            prose,
            detail,
            owner: None,
            raised_by: "overlord",
            next_ts: None,
            every_s: None,
        },
        now,
    )?;
    Ok(id)
}

/// Clear every open broken card `cause` of `slug`, by Overlord. Whether one was open.
pub fn clear_broken(db: &Db, key: &str, slug: &str, cause: &str, now: f64) -> Result<bool, Error> {
    let mut any = false;
    for card in blockers::open_of(db, key, slug)? {
        if matches!(
            card.kind,
            BlockerKind::BrokenInfra | BlockerKind::BrokenAgent
        ) && card.name == cause
        {
            any |= blockers::clear(db, key, card.id, "overlord", "cleared", now)?;
        }
    }
    Ok(any)
}

/// Whether `who` may end `row`: the user and the main session may end any card; Overlord ends what its own proof ends;
/// a wait card also its raiser; a parked card its owner. A rule, broken-infra or broken-agent card is Overlord's and
/// the main session's alone. The refusal names who may.
pub fn may_clear(db: &Db, key: &str, row: &BlockerRow, who: Clearer<'_>) -> Result<(), Error> {
    let name = match who {
        Clearer::User | Clearer::Overlord => return Ok(()),
        Clearer::Session(name) => name,
    };
    if main_name(db, key)? == name {
        return Ok(());
    }
    let allowed = match row.kind {
        BlockerKind::Wait => (row.raised_by == name).then_some(()).ok_or(
            "a wait card is ended by Overlord when its proof ends, by the session that raised it, or by the main session",
        ),
        BlockerKind::Parked => (row.owner.as_deref() == Some(name)).then_some(()).ok_or(
            "a parked card is ended by its owner or by the main session",
        ),
        BlockerKind::Rule => Err("a rule card is ended by the main session"),
        BlockerKind::BrokenInfra => {
            Err("a broken-infra card clears when its fact clears, or by the main session")
        }
        BlockerKind::BrokenAgent => Err(
            "a broken-agent card clears when its session declares what it waits on, or by the main session",
        ),
    };
    allowed.map_err(|why| Error::refused(format!("{name} cannot clear B{}: {why}", row.id)))
}

/// One Blockers entry ended by hand ([`clear_entry`]): its `B<n>`, the ticket it held, and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedEntry {
    pub id: String,
    pub slug: String,
    pub prose: String,
}

/// End the Blockers entry numbered `id`, a card or a task link (both share the `B<n>` sequence), by hand: `by` is
/// recorded as who ended it and `outcome` as why. Refused when there is no such entry, when `who` may not end it
/// ([`may_clear`] for a card; a link is the user's, Overlord's and the main session's to drop), and when it already
/// ended.
pub fn clear_entry(
    db: &Db,
    key: &str,
    id: i64,
    who: Clearer<'_>,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<ClearedEntry, Error> {
    if let Some(row) = blockers::get(db, key, id)? {
        return clear_blocker(db, key, row, who, by, outcome, now);
    }
    let from = if who == Clearer::User {
        USER_SENDER
    } else {
        by
    };
    clear_link_by_id(
        db,
        key,
        id,
        who,
        LinkClear {
            by,
            from,
            outcome: Some(outcome),
            reason: None,
            delivery: LinkDispatch::Panel,
            now,
        },
    )
    .map(|cleared| cleared.entry)
}

pub(crate) fn clear_blocker(
    db: &Db,
    key: &str,
    row: BlockerRow,
    who: Clearer<'_>,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<ClearedEntry, Error> {
    may_clear(db, key, &row, who)?;
    let id = row.id;
    if !blockers::clear(db, key, id, by, outcome, now)? {
        return Err(Error::refused(format!("B{id} has already ended")));
    }
    Ok(ClearedEntry {
        id: format!("B{id}"),
        slug: row.slug,
        prose: row.prose,
    })
}

/// End a Main-managed probe and record its actual wake in the same transaction. Quiet panel clears don't call this.
pub(crate) fn clear_managed_watch(
    db: &Db,
    key: &str,
    row: &BlockerRow,
    who: Clearer<'_>,
    clear: LinkClear<'_>,
) -> Result<Option<ClearedLink>, Error> {
    if !row.tracked_probe_wake {
        return Ok(None);
    }
    may_clear(db, key, row, who)?;
    publish_clear_transaction(db, |conn| {
        if blockers::clear_on(
            conn,
            key,
            row.id,
            clear.by,
            clear.outcome.unwrap_or("cleared"),
            clear.now,
        )? == 0
        {
            return Ok(None);
        }
        let entry = ClearedEntry {
            id: format!("B{}", row.id),
            slug: row.slug.clone(),
            prose: row.prose.clone(),
        };
        Ok(Some(prepare_notice(db, key, row.id, entry, clear, true)?))
    })
}

pub(crate) enum WaitSettlement {
    Stale,
    Cleared,
    Inline(wake::Claim),
}

/// Terminal settlement and its exact notification decision commit together. Managed probes still take the
/// inline claim and opt out of autoclose; ordinary waits leave a pending decision for the durable dispatcher.
#[expect(
    clippy::too_many_arguments,
    reason = "exact card, evaluated assignment and rendered result"
)]
pub(crate) fn settle_wait(
    db: &Db,
    key: &str,
    row: &BlockerRow,
    evaluated: &WaitGeneration,
    outcome: &str,
    notice: &Notice<'_>,
    clock: &dyn Clock,
    now: f64,
) -> Result<WaitSettlement, Error> {
    let settled = db.tx(|conn| -> Result<_, Error> {
        if attached_ci_scope(row).is_some() {
            let same_scope = blockers::get(db, key, row.id)?.is_some_and(|current| {
                current.raised_by == row.raised_by && current.detail == row.detail
            });
            if !same_scope
                || attached_ci_wait_superseded(db, key, row)? != (outcome == "head-moved")
            {
                return Ok(WaitSettlement::Stale);
            }
        }
        if blockers::wait_generation(db, key, &row.slug)?.as_ref() != Some(evaluated)
            || blockers::clear_on(conn, key, row.id, "overlord", outcome, now)? == 0
        {
            return Ok(WaitSettlement::Stale);
        }
        let dispatch = if row.tracked_probe_wake {
            require_handoff_close(db, key, &row.slug)?;
            wake::Dispatch::Inline(clock)
        } else {
            wake::Dispatch::OrdinaryWait
        };
        let claim = wake::enqueue(
            db,
            key,
            &row.slug,
            row.id,
            "overlord",
            notice,
            dispatch,
            clock.now(),
        )?;
        Ok(claim.map_or(WaitSettlement::Cleared, WaitSettlement::Inline))
    })?;
    if !matches!(settled, WaitSettlement::Stale) {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(settled)
}

/// The warning is about the ticket after the clear, even when nobody can be told.
pub(crate) fn hand_clear_last_hold(
    db: &Db,
    key: &str,
    record: &TicketRecord,
    hold: bool,
    now: f64,
) -> Result<bool, Error> {
    match record.session.as_deref() {
        Some(session) if hold && record.is_open() && auto_close(db, key)? => {
            autoclose::nothing_holds(db, key, &record.slug, session, now)
        }
        _ => Ok(false),
    }
}

/// The legacy synchronous clear only needs a verb host when it would have told a live holder.
pub(crate) fn live_other_holder(
    db: &Db,
    key: &str,
    holder: Option<String>,
    by: &str,
) -> Result<Option<String>, Error> {
    match holder.filter(|s| s.as_str() != by) {
        Some(s) => Ok(read_session(db, key, &s)?
            .is_some_and(|r| r.retired_ts.is_none() && r.gone_ts.is_none())
            .then_some(s)),
        None => Ok(None),
    }
}

#[derive(Debug)]
pub(crate) struct ClearMessage {
    subject: String,
    body: String,
}

impl ClearMessage {
    pub(crate) fn new(
        id: &str,
        prose: &str,
        from: &str,
        reason: Option<&str>,
        last_hold: bool,
    ) -> Self {
        let closes = if last_hold {
            " It was your ticket's last hold and every pull request merged: if you end this turn with nothing declared, \
             overlord closes your ticket."
        } else {
            ""
        };
        let (separator, why) = reason.map_or(("", ""), |r| (": ", r));
        Self {
            subject: format!("{id} cleared by {from}"),
            body: format!(
                "{from} cleared {id} ({prose}){separator}{why}\n\nIf your ticket still waits on it, declare it again (`subject_block` or \
                 `subject_depend`), then end your turn; otherwise go on with your work.{closes}"
            ),
        }
    }

    pub(crate) fn notice<'a>(&'a self, tag: &'a str, from: &'a str) -> Notice<'a> {
        Notice {
            tag,
            subject: &self.subject,
            from,
            body: &self.body,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LinkDispatch<'a> {
    Panel,
    Cli(Option<&'a dyn Clock>),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LinkClear<'a> {
    pub by: &'a str,
    pub from: &'a str,
    pub outcome: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub delivery: LinkDispatch<'a>,
    pub now: f64,
}

#[derive(Debug)]
pub(crate) struct LinkDelivery {
    pub claim: Option<wake::Claim>,
    pub unavailable: bool,
    pub last_hold: bool,
}

#[derive(Debug)]
pub(crate) struct ClearedLink {
    pub entry: ClearedEntry,
    pub delivery: LinkDelivery,
}

fn publish_clear_transaction(
    db: &Db,
    clear: impl FnOnce(&Connection) -> Result<Option<ClearedLink>, Error>,
) -> Result<Option<ClearedLink>, Error> {
    let cleared = db.tx(clear)?;
    if cleared.is_some() {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(cleared)
}

pub(crate) fn clear_link_by_id(
    db: &Db,
    key: &str,
    id: i64,
    who: Clearer<'_>,
    clear: LinkClear<'_>,
) -> Result<ClearedLink, Error> {
    publish_clear_transaction(db, |conn| {
        let dep = task_deps::by_card(db, key, id)?
            .ok_or_else(|| Error::NotFound(format!("no blocker B{id} in {key}")))?;
        if let Clearer::Session(name) = who
            && main_name(db, key)? != name
        {
            return Err(Error::refused(format!(
                "{name} cannot clear B{id}: a task link is ended when the task it waits on closes, or by the main session"
            )));
        }
        end_link(db, conn, key, dep, clear)
    })?
    .ok_or_else(|| Error::refused(format!("B{id} has already ended")))
}

/// `authorize` resolves the original subject CLI actor under the same write lock as the pair lookup and clear.
pub(crate) fn clear_link_by_pair(
    db: &Db,
    key: &str,
    (slug, on): (&str, &str),
    delivery: LinkDispatch<'_>,
    now: f64,
    authorize: impl FnOnce() -> Result<String, Error>,
) -> Result<Option<LinkDelivery>, Error> {
    publish_clear_transaction(db, |conn| {
        let by = authorize()?;
        let Some(dep) = task_deps::open_pair(conn, key, slug, on)? else {
            return Ok(None);
        };
        end_link(
            db,
            conn,
            key,
            dep,
            LinkClear {
                by: &by,
                from: &by,
                outcome: None,
                reason: None,
                delivery,
                now,
            },
        )
    })
    .map(|cleared| cleared.map(|cleared| cleared.delivery))
}

fn end_link(
    db: &Db,
    conn: &Connection,
    key: &str,
    dep: task_deps::DepRow,
    clear: LinkClear<'_>,
) -> Result<Option<ClearedLink>, Error> {
    let id = dep.card_id;
    if !task_deps::clear_card_on(conn, key, id, clear.by, clear.outcome, clear.now)? {
        return Ok(None);
    }
    let entry = ClearedEntry {
        id: format!("B{id}"),
        prose: format!("Waits on {}: {}", dep.on_slug, dep.reason),
        slug: dep.slug,
    };
    prepare_notice(db, key, id, entry, clear, false).map(Some)
}

fn prepare_notice(
    db: &Db,
    key: &str,
    id: i64,
    entry: ClearedEntry,
    clear: LinkClear<'_>,
    managed: bool,
) -> Result<ClearedLink, Error> {
    let record = record_of(db, key, &entry.slug)?;
    let explicit = managed
        && record.is_open()
        && record
            .session
            .as_deref()
            .is_some_and(|holder| holder != clear.by);
    if explicit {
        require_handoff_close(db, key, &entry.slug)?;
    }
    let last_hold = hand_clear_last_hold(db, key, &record, true, clear.now)?;
    let unavailable = matches!(clear.delivery, LinkDispatch::Cli(None))
        && live_other_holder(db, key, record.session, clear.by)?.is_some();
    let dispatch = match clear.delivery {
        LinkDispatch::Cli(Some(clock)) => wake::Dispatch::Inline(clock),
        LinkDispatch::Panel | LinkDispatch::Cli(None) => wake::Dispatch::Queue,
    };
    let mut message =
        ClearMessage::new(&entry.id, &entry.prose, clear.from, clear.reason, last_hold);
    if explicit {
        message.body.push_str("\n\nWhen the ticket is done, close it with `subject_close`; it won't close automatically.");
    }
    let claim = wake::enqueue(
        db,
        key,
        &entry.slug,
        id,
        clear.by,
        &message.notice(&entry.slug, clear.from),
        dispatch,
        clear.now,
    )?;
    Ok(ClearedLink {
        entry,
        delivery: LinkDelivery {
            claim,
            unavailable,
            last_hold,
        },
    })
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
    use crate::store::asks::{Ask, add_ask};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;
    use rusqlite::params;

    const KEY: &str = "/test/records";
    const T0: f64 = 1_800_000_000.0;

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        for name in ["Ann", "Bob"] {
            db.conn()
                .execute(
                    "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, ?, 'worker', ?)",
                    params![KEY, name, T0],
                )
                .unwrap();
        }
        for (slug, session) in [("a", "Ann"), ("b", "Bob")] {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, ?, ?)",
                    params![KEY, slug, session, T0],
                )
                .unwrap();
        }
        db
    }

    fn card(
        db: &Db,
        kind: BlockerKind,
        name: &str,
        raised_by: &str,
        owner: Option<&str>,
    ) -> BlockerRow {
        let (id, _) = blockers::raise(
            db,
            KEY,
            &NewBlocker {
                slug: "a",
                kind,
                name,
                target: None,
                prose: "p",
                detail: None,
                owner,
                raised_by,
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap();
        blockers::get(db, KEY, id).unwrap().unwrap()
    }

    #[test]
    fn covered_counts_each_source_and_a_ticket_with_none_is_not_declared() {
        let db = world();
        let none = covered(&db, KEY, "a", Some("Ann"), T0).unwrap();
        assert_eq!(none, Covered::default());
        assert!(!none.declared());

        add_ask(
            &db,
            &Ask {
                session: "Ann",
                pid: 1,
                request: "r",
                html: "<form></form>",
            },
            T0,
        )
        .unwrap();
        let ask = covered(&db, KEY, "a", Some("Ann"), T0).unwrap();
        assert!(ask.ask && ask.declared());
        assert!(!covered(&db, KEY, "b", Some("Bob"), T0).unwrap().ask);

        task_deps::declare(&db, KEY, "a", "b", "b ships it", "Ann", T0).unwrap();
        assert_eq!(covered(&db, KEY, "a", None, T0).unwrap().deps, 1);

        card(&db, BlockerKind::Wait, "pr-merged", "Ann", None);
        card(&db, BlockerKind::Parked, "parked", "Ann", Some("user"));
        card(&db, BlockerKind::Rule, "no-push", "overlord", None);
        card(
            &db,
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "overlord",
            None,
        );
        let c = covered(&db, KEY, "a", None, T0).unwrap();
        assert_eq!(
            c.cards, 2,
            "a rule and a broken card record nothing the agent declared"
        );
    }

    fn link(db: &Db, state: &str, pr: i64) -> i64 {
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'a', 'o/r', ?2, ?3, 'branch', 0)",
                params![KEY, pr, state],
            )
            .unwrap();
        db.conn().last_insert_rowid()
    }

    #[test]
    fn a_ticket_whose_every_link_merged_is_declared_and_one_with_a_link_left_is_not() {
        let db = world();
        link(&db, "merged", 1);
        assert!(covered(&db, KEY, "a", None, T0).unwrap().all_merged);
        link(&db, "open", 2);
        assert!(!covered(&db, KEY, "a", None, T0).unwrap().all_merged);
    }

    #[test]
    fn a_ticket_waiting_on_its_checks_is_covered_by_the_derived_wait() {
        use crate::store::task_link_checks::record;
        use overlord_core::github::{CheckRead, CheckState, CiCheck};
        let db = world();
        let id = link(&db, "open", 1);
        assert!(!covered(&db, KEY, "a", Some("Ann"), T0).unwrap().derived);
        let read = CheckRead {
            check: CiCheck {
                name: "ci".to_owned(),
                url: String::new(),
            },
            state: CheckState::Pending,
            queued: false,
            started: None,
            finished: None,
        };
        record(
            &db,
            KEY,
            id,
            "1111111111111111111111111111111111111111",
            &[read],
            T0,
        )
        .unwrap();
        let c = covered(&db, KEY, "a", Some("Ann"), T0 + 1.0).unwrap();
        assert!(c.derived && c.declared(), "{c:?}");
    }

    #[test]
    fn a_green_preparing_slot_without_owner_review_is_not_covered_by_a_legacy_job() {
        use crate::tests::slot_support::{ReadySlot, ready_slot};
        const SHA: &str = "1111111111111111111111111111111111111111";
        let db = world();
        let slot = ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: "o/r",
                base: "main",
                pr: 10,
                slug: "a",
                session: "Ann",
                head: SHA,
            },
            T0,
        );
        db.conn()
            .execute(
                "UPDATE merge_slot SET state='preparing' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot.slot_no],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO merge_head_reviews (workspace, repo, pr, sha, slot_no, state, due_ts, queued_ts)
                 VALUES (?1, 'o/r', 10, ?2, ?3, 'running', ?4, ?4)",
                params![KEY, SHA, slot.slot_no, T0],
            )
            .unwrap();
        let stop = covered(&db, KEY, "a", Some("Ann"), T0 + 1.0).unwrap();
        assert!(!stop.derived && !stop.declared(), "{stop:?}");
    }

    #[test]
    fn broken_cards_open_once_per_cause_and_clear_by_cause() {
        let db = world();
        let id = open_broken(
            &db,
            KEY,
            "a",
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "Stopped.",
            None,
            T0,
        )
        .unwrap();
        assert_eq!(
            open_broken(
                &db,
                KEY,
                "a",
                BlockerKind::BrokenAgent,
                "undeclared-stop",
                "Again.",
                None,
                T0 + 1.0
            )
            .unwrap(),
            id
        );
        assert!(open_broken(&db, KEY, "a", BlockerKind::Wait, "x", "p", None, T0).is_err());
        assert!(!clear_broken(&db, KEY, "a", "hung", T0).unwrap());
        assert!(clear_broken(&db, KEY, "a", "undeclared-stop", T0 + 2.0).unwrap());
        let row = blockers::get(&db, KEY, id).unwrap().unwrap();
        assert_eq!(row.cleared_by.as_deref(), Some("overlord"));
        assert_eq!(blockers::open_of(&db, KEY, "a").unwrap().len(), 0);
    }

    #[test]
    fn who_may_clear_follows_the_table_row_by_row() {
        let db = world();
        let wait = card(&db, BlockerKind::Wait, "pr-merged", "Ann", None);
        let parked = card(&db, BlockerKind::Parked, "parked", "Ann", Some("Bob"));
        let rule = card(&db, BlockerKind::Rule, "no-push", "overlord", None);
        let infra = card(&db, BlockerKind::BrokenInfra, "pane-gone", "overlord", None);
        let agent = card(
            &db,
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "overlord",
            None,
        );
        let ok = |row: &BlockerRow, who| may_clear(&db, KEY, row, who).is_ok();
        for row in [&wait, &parked, &rule, &infra, &agent] {
            assert!(ok(row, Clearer::User));
            assert!(ok(row, Clearer::Overlord));
            assert!(
                ok(row, Clearer::Session("Lead")),
                "the main session clears any card"
            );
        }
        assert!(
            ok(&wait, Clearer::Session("Ann")),
            "the raiser ends its wait"
        );
        assert!(
            !ok(&wait, Clearer::Session("Bob")),
            "another session does not"
        );
        assert!(
            ok(&parked, Clearer::Session("Bob")),
            "the owner ends a parked card"
        );
        assert!(!ok(&parked, Clearer::Session("Ann")), "not even its raiser");
        for row in [&rule, &infra, &agent] {
            assert!(!ok(row, Clearer::Session("Ann")));
        }
        let refused = may_clear(&db, KEY, &wait, Clearer::Session("Bob")).unwrap_err();
        assert!(
            refused.message().contains("Bob cannot clear B"),
            "{}",
            refused.message()
        );
    }
}
