//! overlordd marks a slot ready itself: each round of the slots pass ([`super::pass`]), a `preparing` slot with its
//! pull request attached, not held (`merge update --hold`) and not riding a train, whose head the round read is the
//! slot's and whose newest recorded review of that exact head (overlord's own, `super::head_review`, or its holder's
//! `merge_review`) left no finding open ([`super::slots::self_review_on`]), goes through the same gate a session's
//! `merge update --ready` runs ([`super::ready_gate::gate_ready`], never with a `ci_override`) and, passing it, is set
//! ready by the same transition ([`super::slots::auto_ready`]), logged `ready-auto`, and its session is told. A red or
//! running check, a missing required one, a conflict or a mass deletion keeps it `preparing` until a later round
//! passes; a head that moves drops ready as before, and the new head needs its own review, which overlordd runs.
//! Before the round's callable check runs, so an écluse repository's slot gets its label the same round.

use std::sync::Arc;

use overlord_core::github::PrState;
use overlord_core::{Error, Exec};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::gh::PrView;
use super::ready_gate::{Checkless, ReadyFacts, gate_ready, not_ready};
use super::slots::{Slot, SlotState, auto_ready, self_review_on, slot_of_no, tell_worker};
use crate::sha::short;
use crate::swarm::Swarm;

/// Whether the newest review recorded on `slot`'s current head (overlord's or its holder's) left no finding open.
fn self_reviewed_clean(db: &Db, key: &str, slot: &Slot) -> Result<bool, Error> {
    Ok(self_review_on(db, key, slot)?.is_some_and(|r| r.findings == 0))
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
) -> Result<bool, Error> {
    if t.state != SlotState::Preparing
        || t.pr.is_none()
        || t.hold.is_some()
        || view.state != PrState::Open
        || view.head != t.head_sha
        || super::train::carrying_slot(db, key, t.slot_no)?.is_some()
        || sent_back_on(db, key, t)?
    {
        return Ok(false);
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
        return Ok(false);
    }
    self_reviewed_clean(db, key, t)
}

/// Whether the land sent `t` back on its current head (`land::SENT_BACK`, detail `<head> <reason>`). Some of what a land
/// sends back is fixed without a push and no gate reads it (a draft, a squash title):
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
pub async fn ready_if_gate_passes(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    view: &PrView,
    ignored: &[String],
    now: f64,
) {
    if let Err(e) = ready_one(s, exec, key, slot_no, view, ignored, now).await {
        tracing::info!(
            "overlordd: slots {key}: #{slot_no}: auto-ready: {}",
            e.message()
        );
    }
}

async fn ready_one(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    view: &PrView,
    ignored: &[String],
    now: f64,
) -> Result<(), Error> {
    let t = {
        let db = s.db();
        let Some(t) = slot_of_no(&db, key, slot_no)? else {
            return Ok(());
        };
        if !candidate(&db, key, &t, view, ignored)? {
            return Ok(());
        }
        t
    };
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
    let checks = if pass.no_ci {
        "no check needed (no CI on this repository)"
    } else {
        "every check green"
    };
    let body = format!(
        "overlord marked slot {} ({}) ready: its review left no finding open and {checks} on {}, mergeable. Nothing \
         to do: it is called and landed in turn, and overlord brings its branch up to date itself. Do not rebase or \
         push it unless the change must ship in this pull request: a push sends it back to `preparing`, even \
         mid-land. To keep it back, `merge_update` with `hold: true` and a `reason`.",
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
