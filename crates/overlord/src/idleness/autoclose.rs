//! Autoclose: a ticket whose every pull request link merged, whose session settled and that has no open ask, task link
//! or card closes itself (`done-autoclose`, docs/specs/2026-12-17-agent-idleness.md, "Overlord writes"). Owned by
//! slice G2. [`SelfCloseLoop`](crate::swarm::self_close::SelfCloseLoop) finds the candidates and reads whether the
//! session settled; the close here is the same as `subject close`'s, so the caller runs the close hooks on it.
//!
//! A hold ended by hand (a wait or parked card, or a task link, cleared by the main session, the user or anyone but
//! overlord's own engine and the holder itself) leaves its holder unaware that its hold is gone. Until the holder's
//! session takes a turn after that clear ([`hold_end_unseen`]), the ticket is not done. Main-managed handoff wakes are
//! different: neither a transport receipt nor later generic activity proves the holder handled the result. Those
//! require `subject close` on the notified assignment, even if its holder later goes away.
//!
//! An open `overlord-live` wait card (a commit live only once the user upgrades overlordd) never holds a merged ticket
//! open on its own ([`nothing_holds`]); the hand-clear turn gate still applies.

use overlord_core::Error;
use overlord_db::Db;

use super::cases::Case;
use super::records::covered;
use super::wake::{self, Recipient};
use crate::config::stored::auto_close;
use crate::store::asks::handoff_end_unseen;
use crate::store::blockers::{self, BlockerKind};
use crate::store::sessions::read_session;
use crate::store::tickets::{self, Closed, OPEN_TICKET_SQL};

/// Who the close is by; also what overlord's own engine records as a card's `cleared_by`.
const CLOSER: &str = "overlord";
/// What the close records.
const WHY: &str = "every PR merged";

/// Whether nothing open holds `slug`, held by `session`: at least one pull request link, every one merged, and no ask
/// of `session`, task link, wait or parked card, or derived wait open. An open `overlord-live` wait card is no hold
/// here: the commit it waits for goes live only when the user upgrades overlordd, which may never come within the
/// ticket's life, so a merged ticket whose only open card is one closes as if it had none (the gate, through
/// [`covered`], still reads it as a declared wait). What `blocker clear` reads, after its clear, to warn that it ended
/// the ticket's last hold.
pub fn nothing_holds(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    now: f64,
) -> Result<bool, Error> {
    let c = covered(db, key, slug, Some(session), now)?;
    if !c.all_merged
        || c.ask
        || c.deps > 0
        || c.derived
        || tickets::needs_handoff_close(db, key, slug)?
    {
        return Ok(false);
    }
    if c.cards == 0 {
        return Ok(true);
    }
    let overlord_live = Case::OverlordLive.name();
    Ok(blockers::open_of(db, key, slug)?.iter().all(|card| {
        !matches!(card.kind, BlockerKind::Wait | BlockerKind::Parked)
            || (card.kind == BlockerKind::Wait && card.name == overlord_live)
    }))
}

/// When `slug`'s latest hold ended by hand, if ever: the latest `cleared_ts` of its wait and parked cards cleared by
/// someone other than overlord's engine (`cleared_by` `overlord`) and `session` itself, and the latest `resolved_ts`
/// of its task links dropped by someone (the main session, the user) rather than by the engine, which records
/// `ticket-closed`, `done:<slug>` or `unmerged:<slug>` as `resolved_by`.
fn last_hand_clear(db: &Db, key: &str, slug: &str, session: &str) -> Result<Option<f64>, Error> {
    Ok(db.conn().query_row(
        "SELECT MAX(ts) FROM (
           SELECT b.cleared_ts AS ts FROM blockers b
            WHERE b.workspace=?1 AND b.slug=?2 AND b.kind IN ('wait', 'parked') AND b.cleared_ts IS NOT NULL
              AND b.cleared_by NOT IN (?3, ?4)
              AND (NOT b.tracked_probe_wake OR EXISTS (
                  SELECT 1 FROM ticket_assignments a WHERE a.workspace=?1 AND a.slug=?2 AND a.epoch=b.managed_clear_epoch))
           UNION ALL
           SELECT resolved_ts FROM task_deps
            WHERE workspace=?1 AND slug=?2 AND resolved_ts IS NOT NULL AND resolved_by <> ?4
              AND resolved_by <> 'ticket-closed' AND resolved_by NOT LIKE 'done:%' AND resolved_by NOT LIKE 'unmerged:%')",
        rusqlite::params![key, slug, CLOSER, session],
        |r| r.get(0),
    )?)
}

/// Whether an ordinary clear or abandoned question still needs the holder's next turn.
fn hold_end_unseen(db: &Db, key: &str, slug: &str, session: &str) -> Result<bool, Error> {
    let active = read_session(db, key, session)?.and_then(|s| s.last_activity_ts);
    Ok(
        last_hand_clear(db, key, slug, session)?.is_some_and(|t| active.is_none_or(|a| a <= t))
            || handoff_end_unseen(db, key, slug, session)?,
    )
}

/// What the self-close pass read of a ticket's session on the session host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// Working, starting, restarting, or the host could not answer: nothing settles.
    Busy,
    /// Its agent is idle.
    Idle,
    /// The host knows no such home: nobody is left to take a turn.
    Gone,
}

/// Candidates and their exact assignments, to which the asynchronous host read will apply.
pub(crate) fn candidates(db: &Db, key: &str, now: f64) -> Result<Vec<(String, Recipient)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT s.slug FROM subjects s
          WHERE s.workspace=?1 AND {OPEN_TICKET_SQL} AND s.session IS NOT NULL
            AND EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND p.pr IS NOT NULL)
          ORDER BY s.slug"
    ))?;
    let mut out = Vec::new();
    for slug in stmt.query_map([key], |r| r.get::<_, String>(0))? {
        let slug = slug?;
        let Some(recipient) = wake::recipient(db, key, &slug)? else {
            continue;
        };
        if nothing_holds(db, key, &slug, &recipient.session, now)?
            && !wake::held(db, key, &slug, &recipient, now)?
        {
            out.push((slug, recipient));
        }
    }
    Ok(out)
}

/// Close `slug` by "overlord", why "every PR merged", when it is done: [`nothing_holds`] it and its session `holder`
/// settled. An idle holder must also have taken a turn since the latest ordinary manual clear
/// ([`hold_end_unseen`]); a gone holder never takes one. Defer a pending or in-flight wake, or an unacknowledged
/// ordinary wake failure, on this assignment. Transport acceptance itself is not evidence of a turn.
/// `None` when it stays open. The close hooks are the caller's to run on what comes back.
pub(crate) fn autoclose(
    db: &Db,
    key: &str,
    slug: &str,
    recipient: &Recipient,
    holder: Holder,
    now: f64,
) -> Result<Option<Closed>, Error> {
    if holder == Holder::Busy {
        return Ok(None);
    }
    db.tx(|_| {
        if !auto_close(db, key)?
            || wake::recipient(db, key, slug)?.as_ref() != Some(recipient)
            || !nothing_holds(db, key, slug, &recipient.session, now)?
            || wake::held(db, key, slug, recipient, now)?
            || (holder == Holder::Idle && hold_end_unseen(db, key, slug, &recipient.session)?)
        {
            return Ok(None);
        }
        Ok(Some(tickets::close(db, key, slug, CLOSER, WHY, now)?))
    })
}
