//! overlordd marks a slot ready itself: each round of the slots pass ([`super::pass`]), a `preparing` slot with its
//! pull request attached, not held (`merge update --hold`) and not riding a train, whose head the round read is the
//! slot's and whose review approves that head ([`review_lets_ready`]), goes through the same gate a session's
//! `merge update --ready` runs ([`super::ready_gate::gate_ready`], never with a `ci_override`) and, passing it, is set
//! ready by the same transition ([`super::slots::auto_ready`]), logged `ready-auto`, and its session is told. A
//! low-risk head of a repository `merge.async_review` covers is readied before its verdict too, outside an écluse lane,
//! as the call accepts it there ([`super::slots::low_risk_head`], `callable::review_lets_merge`). A red or
//! running check, a missing required one, a conflict or a mass deletion keeps it `preparing` until a later round
//! passes; a head that moves drops ready as before, and the new head is judged on its own. Before the round's
//! callable check runs, so an écluse repository's slot gets its label the same round.

use std::sync::Arc;

use overlord_core::github::PrState;
use overlord_core::{Error, Exec};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::ecluse::Lanes;
use super::gh::PrView;
use super::ready_gate::{Checkless, ReadyFacts, gate_ready, not_ready};
use super::slots::{
    ReviewState, Slot, SlotState, auto_ready, low_risk_head, review_gate, review_state, slot_of_no,
    tell_worker,
};
use crate::sha::short;
use crate::swarm::Swarm;

/// What lets overlordd mark a slot ready as far as its review goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadyReview {
    /// An approving verdict that counts on its head (its own, or one carried over a clean rebase).
    Approved,
    /// No verdict yet, on a low-risk head ([`low_risk_head`]): ready only outside an écluse lane, where the call takes
    /// it before its review.
    LowRiskPending,
}

/// What `slot`'s review lets overlordd do: `None` while it must wait for a verdict (or got `changes`).
fn review_lets_ready(db: &Db, key: &str, slot: &Slot) -> Result<Option<ReadyReview>, Error> {
    let gate = review_gate(db, key, &slot.repo)?;
    Ok(match review_state(db, key, slot, gate)? {
        ReviewState::Approved => Some(ReadyReview::Approved),
        ReviewState::Pending if low_risk_head(db, key, slot)? => Some(ReadyReview::LowRiskPending),
        ReviewState::Pending | ReviewState::Changes => None,
    })
}

/// Whether slot `t`, as the round read its pull request (`view`), is one overlordd may try to mark ready now: what
/// the database and the round's read already say, before the gate reads GitHub again. Its checks are held to the
/// gate's own [`not_ready`] on that read, so a slot red or running on it costs no further read.
fn candidate(
    db: &Db,
    key: &str,
    t: &Slot,
    view: &PrView,
    ignored: &[String],
) -> Result<Option<ReadyReview>, Error> {
    if t.state != SlotState::Preparing
        || t.pr.is_none()
        || t.hold.is_some()
        || view.state != PrState::Open
        || view.head != t.head_sha
        || super::train::carrying_slot(db, key, t.slot_no)?.is_some()
        || sent_back_on(db, key, t)?
    {
        return Ok(None);
    }
    let checks_pass = not_ready(&ReadyFacts {
        mergeable: "MERGEABLE",
        rollup: &view.rollup,
        ignored,
        required: &[],
        covered: &[],
        admission: None,
        // A head no check ran on may stand where its repository runs no CI: the gate reads that.
        checkless: Checkless::NoCi,
    })
    .is_none();
    if !checks_pass {
        return Ok(None);
    }
    review_lets_ready(db, key, t)
}

/// Whether the land sent `t` back on its current head (`land::SENT_BACK`, detail `<head> <reason>`). Some of what a land
/// sends back is fixed without a push and no gate reads it (a draft, a squash title, a `changes` verdict on a renumber):
/// readying the same head again would only send it back again, so its session marks it ready once fixed.
fn sent_back_on(db: &Db, key: &str, t: &Slot) -> Result<bool, Error> {
    if t.head_sha.is_empty() {
        return Ok(false);
    }
    // A head is hex, so it holds no `LIKE` wildcard.
    let pattern = format!("{} %", t.head_sha);
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail LIKE ?4",
            rusqlite::params![key, t.slot_no, super::land::SENT_BACK, pattern],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Mark slot `slot_no` ready if its gate passes now on the head the round read (`view`); its session is told. A gate
/// that refuses is logged: the next round tries again. Failures are logged.
#[allow(clippy::too_many_arguments)]
pub async fn ready_if_gate_passes(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    slot_no: i64,
    view: &PrView,
    ignored: &[String],
    now: f64,
) {
    if let Err(e) = ready_one(s, exec, lanes, key, slot_no, view, ignored, now).await {
        tracing::info!(
            "overlordd: slots {key}: #{slot_no}: auto-ready: {}",
            e.message()
        );
    }
}

#[allow(clippy::too_many_arguments)]
async fn ready_one(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    slot_no: i64,
    view: &PrView,
    ignored: &[String],
    now: f64,
) -> Result<(), Error> {
    let (t, review) = {
        let db = s.db();
        let Some(t) = slot_of_no(&db, key, slot_no)? else {
            return Ok(());
        };
        let Some(review) = candidate(&db, key, &t, view, ignored)? else {
            return Ok(());
        };
        (t, review)
    };
    // écluse admits only a head GitHub counts approved, so its lane never takes a head before its verdict.
    if review == ReadyReview::LowRiskPending
        && lanes.of(&s.db, exec, &s.github, key, &t).await?.is_ecluse()
    {
        return Ok(());
    }
    let Some(pass) = gate_ready(&s.db, exec, &s.github, key, &t, &t.head_sha, None).await? else {
        return Ok(());
    };
    if pass.head != t.head_sha {
        return Ok(());
    }
    let Some(ready) = auto_ready(&s.db(), key, slot_no, &t.head_sha, pass.no_ci, now)? else {
        return Ok(());
    };
    tracing::info!(
        "overlordd: slots {key}: {} ready on {} by itself",
        ready.label(),
        short(&ready.head_sha)
    );
    let why = match review {
        ReadyReview::Approved => "approved",
        ReadyReview::LowRiskPending => "low-risk, so it may merge before its review,",
    };
    let checks = if pass.no_ci {
        "no check needed (no CI on this repository)"
    } else {
        "every check green"
    };
    let body = format!(
        "overlord marked slot {} ({}) ready: {why} and {checks} on {}, mergeable. Nothing to do: it is \
         called and landed in turn. To keep it back, `merge_update` with `hold: true` and a `reason`.",
        ready.label(),
        ready.name(),
        short(&ready.head_sha)
    );
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), &ready, None, &body).await {
        tracing::info!(
            "overlordd: slots {key}: {}: auto-ready notice: {}",
            ready.label(),
            e.message()
        );
    }
    Ok(())
}
