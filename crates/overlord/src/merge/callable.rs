//! A slot the orchestrator can call now tells it so. The orchestrator acts on notices, and marking a slot ready sends
//! none, so the slots pass ([`super::pass`]) runs [`tell_callable`] after each workspace's settles: a slot is callable
//! when the plan lists it callable ([`plan`]: ready, `merge.auto-merge` not `no`, its dependencies merged, no ready or called slot
//! of its base ahead of it touching its areas), its review lets it merge (approved, or a low-risk head
//! that merges before its verdict), and the checks on its head that gate a call ([`super::gh::call_checks`], less the
//! `merge.ignored-checks` patterns) pass or are none, as GitHub read them this round on the head it holds.
//!
//! Each step happens once per (slot, head), logged in `merge_event` with the head as detail once its notice reached the
//! orchestrator or, failing it, the main session, so a restart repeats none, a notice nobody took is sent again next
//! round, and a head that moves starts them over:
//! - [`TOLD`]: the orchestrator hears "slot N is ready to call" the first round the slot is callable on that head,
//!   whether it was ready first and its review or checks caught up, or the other way round;
//! - [`NUDGED`]: still uncalled `merge.callable-nudge-seconds` later while its base holds no call, the orchestrator is
//!   nudged;
//! - [`PINNED`]: still uncalled `merge.callable-pin-seconds` later, a Keep in mind pin (source [`PIN_SOURCE_PREFIX`]`<slot>`)
//!   tells the main session; it is marked done once the slot is no longer a callable one left uncalled.
//!
//! The idle time counts from the later of the slot's [`TOLD`] and the last call of its base that ended: time spent
//! behind another slot's call is not idle.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use overlord_core::github::{PrChecks, RollupItem};
use overlord_core::levels::Level;
use overlord_core::{Error, Exec};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::ci::{admission_ci, slot_ci, verdict_over};
use super::ecluse::{Lane, Lanes};
use super::policy::{AutoMerge, auto_merge};
use super::sequenced::Sequenced;
use super::slots::{
    ReviewState, Slot, SlotState, Verdict, approved, counted_verdict, deploy_effect, event,
    event_logged, live_slots, low_risk_head, minutes, plan, review_gate, review_state, slot_of_no,
    tell_orchestrator,
};
use crate::config::stored::{
    CALLABLE_NUDGE_SECONDS, CALLABLE_NUDGE_SETTING, CALLABLE_PIN_SECONDS, CALLABLE_PIN_SETTING,
};
use crate::pins::{PinInput, Store as Pins, fit_title};
use crate::sha::short;
use crate::store::sessions::orchestrator_name;
use crate::store::stored::stored_seconds;
use crate::swarm::Swarm;

/// The orchestrator was told the slot is callable on the head the event names.
pub const TOLD: &str = "callable-told";
/// The orchestrator was nudged about the slot left uncalled on that head.
pub const NUDGED: &str = "callable-nudged";
/// The main session's Keep in mind pin was raised about the slot left uncalled on that head.
pub const PINNED: &str = "callable-pinned";
/// `merge.auto-merge` is `ask`: the user was asked, by a HIGH pin, whether the slot may be called on that head.
pub const ASKED: &str = "callable-asked";

/// A callable slot's two idle windows (`merge.callable-nudge-seconds`, `merge.callable-pin-seconds`), read once
/// per pass.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CallableClocks {
    /// Idle time after which a callable slot's orchestrator is nudged.
    pub(crate) nudge: f64,
    /// Idle time after which the main session gets a Keep in mind pin.
    pub(crate) pin: f64,
}

impl CallableClocks {
    pub(crate) fn read(db: &Db, key: &str) -> Result<CallableClocks, Error> {
        Ok(CallableClocks {
            nudge: stored_seconds(db, key, CALLABLE_NUDGE_SETTING, CALLABLE_NUDGE_SECONDS)?,
            pin: stored_seconds(db, key, CALLABLE_PIN_SETTING, CALLABLE_PIN_SECONDS)?,
        })
    }
}

/// The source of a slot's Keep in mind pin, followed by its number.
pub const PIN_SOURCE_PREFIX: &str = "merge-uncalled:";

/// The events that end a call: the base is free from their time on.
const CALL_ENDED: [&str; 5] = [
    "merged",
    "expired",
    "revoked",
    "cancelled",
    "closed-outside",
];

/// What this round read of a slot's pull request: the head GitHub shows, its branch, the checks on it that gate a call,
/// and what the round's check of its sequenced paths found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadRead {
    pub head: String,
    pub branch: String,
    pub checks: PrChecks,
    /// The head's whole rollup and the workspace's `merge.ignored-checks`: an écluse lane judges them on its own
    /// admission checks, never on écluse's check run (`ci::admission_ci`).
    pub rollup: Vec<RollupItem>,
    pub ignored: Vec<String>,
    pub sequenced: Sequenced,
}

/// Tell the workspace's orchestrator of each slot that became callable, nudge it about one left uncalled, raise the main
/// session's pin past that, and mark done the pins of slots no longer waiting; a slot of a repository écluse lands is
/// labelled or queued there instead ([`super::ecluse`]), écluse's label comes off a slot no longer callable, and a
/// `changes` verdict on such a slot's head is posted to GitHub. `read` holds this round's read of each slot's pull
/// request: a slot GitHub could not be read for is left for the next round; `lanes` the pass's reads of each
/// repository's lane. Every failure is logged.
pub async fn tell_callable(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    read: &BTreeMap<i64, HeadRead>,
    now: f64,
) {
    let clocks = match CallableClocks::read(&s.db(), key) {
        Ok(clocks) => clocks,
        Err(e) => {
            tracing::info!("overlordd: slots {key}: callable clocks: {}", e.message());
            return;
        }
    };
    let planned = plan(&s.db(), key, now);
    let callable = match planned {
        Ok(plan) => plan.callable,
        Err(e) => {
            tracing::info!("overlordd: slots {key}: callable: {}", e.message());
            return;
        }
    };
    let mut waiting_pins = BTreeSet::new();
    let mut keep_labels = BTreeSet::new();
    for slot_no in callable {
        let one = Callable {
            slot_no,
            read: read.get(&slot_no),
            now,
            clocks,
        };
        match tell_one(s, exec, lanes, key, &one, &mut keep_labels).await {
            Ok(true) => {
                waiting_pins.insert(pin_source(slot_no));
            }
            Ok(false) => {}
            Err(e) => tracing::info!(
                "overlordd: slots {key}: #{slot_no}: callable: {}",
                e.message()
            ),
        }
    }
    if let Err(e) = close_pins(&s.db(), key, &waiting_pins, now) {
        tracing::info!("overlordd: slots {key}: uncalled pins: {}", e.message());
    }
    super::ecluse::withdraw_labels(s, exec, lanes, key, &keep_labels, now).await;
    post_changes_verdicts(s, exec, lanes, key).await;
}

/// Post each `changes` verdict counted on the head of a live slot écluse lands to GitHub, as overlordd's App's request
/// for changes on that head (once per head, [`super::ecluse::post_changes`]). Failures are logged.
async fn post_changes_verdicts(s: &Swarm, exec: &Arc<dyn Exec>, lanes: &mut Lanes, key: &str) {
    let slots = match live_slots(&s.db(), key) {
        Ok(slots) => slots,
        Err(e) => {
            tracing::info!("overlordd: slots {key}: changes verdicts: {}", e.message());
            return;
        }
    };
    for t in slots {
        let changes = match counted_verdict(&s.db(), key, &t) {
            Ok(Some(v)) if v.verdict == Verdict::Changes => v.note,
            Ok(_) => continue,
            Err(e) => {
                tracing::info!(
                    "overlordd: slots {key}: {}: verdict: {}",
                    t.label(),
                    e.message()
                );
                continue;
            }
        };
        let posted = match lanes.of(&s.db, exec, &s.github, key, &t).await {
            Ok(lane) if lane.is_ecluse() => {
                super::ecluse::post_changes(s, exec, &t, &changes).await
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = posted {
            tracing::info!(
                "overlordd: slots {key}: {}: changes verdict to GitHub: {}",
                t.label(),
                e.message()
            );
        }
    }
}

/// One slot the plan lists callable, as the round sees it.
struct Callable<'a> {
    slot_no: i64,
    read: Option<&'a HeadRead>,
    now: f64,
    clocks: CallableClocks,
}

/// One slot the plan lists callable: told, nudged or pinned as its time says, or labelled or queued in écluse. True
/// while its pin should stay open (it was pinned on its head and still waits uncalled on a base with no call). A slot
/// of the label lane whose label may stay joins `keep_labels`; so does one whose lane cannot be read this pass, whose
/// label nothing touches until it can.
async fn tell_one(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    one: &Callable<'_>,
    keep_labels: &mut BTreeSet<i64>,
) -> Result<bool, Error> {
    let Callable {
        slot_no,
        read,
        now,
        clocks,
    } = *one;
    let Some(t) = slot_of_no(&s.db(), key, slot_no)? else {
        return Ok(false);
    };
    let lane = match lanes.of(&s.db, exec, &s.github, key, &t).await {
        Ok(lane) => lane,
        Err(e) => {
            keep_labels.insert(slot_no);
            return Err(e);
        }
    };
    let review = review_lets_merge(&s.db(), key, &t, &lane)?;
    if matches!(lane, Lane::Label(_)) && review.is_some() {
        keep_labels.insert(slot_no);
    }
    let pinned = event_logged(&s.db(), key, slot_no, PINNED, &t.head_sha)?;
    let base_busy = base_has_call(&s.db(), key, &t)?;
    let awaiting = auto_merge(&s.db(), key)? == AutoMerge::Ask && !approved(&s.db(), key, &t)?;
    let asked = awaiting && event_logged(&s.db(), key, slot_no, ASKED, &t.head_sha)?;
    let keep_pin = (pinned && !base_busy) || asked;
    let Some(read) = read.filter(|r| r.head == t.head_sha) else {
        return Ok(keep_pin);
    };
    // An écluse lane admits a head on its admission checks, not écluse's own check run, and a `ci_override` on this
    // head covers the red checks it names.
    let checks = match lane.admission() {
        Some(admission) => {
            let covered = slot_ci(&s.db(), key, slot_no)?
                .map_or_else(Vec::new, |c| c.covered_on(&t.head_sha).to_vec());
            verdict_over(
                &admission_ci(&read.rollup, &read.ignored, admission),
                &covered,
            )
        }
        None => read.checks,
    };
    let green = match checks {
        PrChecks::Pass => "green",
        PrChecks::None => "no checks",
        PrChecks::Pending | PrChecks::Fail => return Ok(false),
    };
    let Some(review) = review else {
        return Ok(false);
    };
    let why = format!("{review}, {green} on {}", short(&t.head_sha));
    if awaiting {
        return ask_user(s, &t, &why, &lane, now).await;
    }
    match &lane {
        Lane::Label(file) => {
            super::ecluse::label(s, exec, &t, file, &read.branch, &read.sequenced, now).await?;
            return Ok(false);
        }
        Lane::Post => {
            super::ecluse::enqueue(s, exec, &t, now).await?;
            return Ok(false);
        }
        Lane::Land => {}
    }
    let Some(told_ts) = event_ts(&s.db(), key, slot_no, TOLD, &t.head_sha)? else {
        let body = format!(
            "slot {} ({}) is ready to call: {why}. Call it (`merge_call` with `slot`: {slot_no}).",
            t.label(),
            t.name()
        );
        if tell(s, &t, &body, "callable").await {
            event(&s.db(), key, slot_no, now, TOLD, &t.head_sha)?;
        }
        return Ok(false);
    };
    if base_busy {
        return Ok(false);
    }
    let since = base_freed_ts(&s.db(), key, &t)?.map_or(told_ts, |freed| freed.max(told_ts));
    let idle = now - since;
    if idle >= clocks.nudge && !event_logged(&s.db(), key, slot_no, NUDGED, &t.head_sha)? {
        let body = format!(
            "slot {} ({}) has been ready to call for {} minutes and its base holds no call: {why}. Call it now \
             (`merge_call` with `slot`: {slot_no}).",
            t.label(),
            t.name(),
            minutes(idle)
        );
        if tell(s, &t, &body, "uncalled").await {
            event(&s.db(), key, slot_no, now, NUDGED, &t.head_sha)?;
        }
    }
    if idle >= clocks.pin && !pinned {
        event(&s.db(), key, slot_no, now, PINNED, &t.head_sha)?;
        let orchestrator = orchestrator_name(&s.db(), key)?;
        let pin = uncalled_pin(&t, &why, orchestrator.as_deref(), idle);
        Pins::new(&s.db(), key).keep_source_pin(&pin_source(slot_no), now, Some(&pin))?;
        return Ok(true);
    }
    Ok(keep_pin)
}

/// `merge.auto-merge` is `ask` and the user has not approved this callable slot: raise the HIGH pin that asks them (once
/// per head) and tell the orchestrator to wait for the approval. True while the pin should stay open.
async fn ask_user(s: &Swarm, slot: &Slot, why: &str, lane: &Lane, now: f64) -> Result<bool, Error> {
    let key = &slot.workspace;
    if !event_logged(&s.db(), key, slot.slot_no, ASKED, &slot.head_sha)? {
        let effect = deploy_effect(&s.db(), key, slot)?;
        let pin = ask_pin(slot, why, effect);
        Pins::new(&s.db(), key).keep_source_pin(&pin_source(slot.slot_no), now, Some(&pin))?;
        event(&s.db(), key, slot.slot_no, now, ASKED, &slot.head_sha)?;
        let then = if lane.is_ecluse() {
            "overlordd hands it to écluse once they approved it; nobody calls it"
        } else {
            "you are told once they approved it, then call it. Do not call it before"
        };
        let body = format!(
            "slot {} ({}) is ready to call: {why}. merge.auto-merge is ask: overlord asked the user (a HIGH note naming \
             its pull request, base {} and {effect}); {then}.",
            slot.label(),
            slot.name(),
            slot.base
        );
        tell(s, slot, &body, "ask").await;
    }
    Ok(true)
}

/// The HIGH note that asks the user whether the slot may be called: its pull request, base and deploy effect, and the
/// command that approves it.
fn ask_pin(slot: &Slot, why: &str, effect: &str) -> PinInput {
    let pr = slot.pr.unwrap_or_default();
    PinInput {
        title: fit_title(
            &format!("Call merge slot {} ({})?", slot.label(), slot.name()),
            "Call a merge slot?",
        ),
        text: format!(
            "- {} into `{}`: {why}\n- {effect}\n- approve the call: `overlord merge approve --slot {}`",
            slot.name(),
            slot.base,
            slot.slot_no
        ),
        links: vec![format!("https://github.com/{}/pull/{pr}", slot.repo)],
        cmd: Some(format!("overlord merge approve --slot {}", slot.slot_no)),
        level: Level::High,
        until: None,
        expires_in: None,
        doc: None,
    }
}

/// Why the slot's review lets it merge now, for the notice; `None` while it does not. In an écluse lane only an approving
/// verdict does: écluse admits a head GitHub counts approved, and overlordd approves only what its review approved.
fn review_lets_merge(
    db: &Db,
    key: &str,
    slot: &Slot,
    lane: &Lane,
) -> Result<Option<&'static str>, Error> {
    let gate = review_gate(db, key, &slot.repo)?;
    Ok(match review_state(db, key, slot, gate)? {
        ReviewState::Approved => Some("approved"),
        ReviewState::Pending if !lane.is_ecluse() && low_risk_head(db, key, slot)? => {
            Some("low-risk, so it merges before its review")
        }
        ReviewState::Pending | ReviewState::Changes => None,
    })
}

/// Tell the orchestrator `body`, else the main session; true once one of them took it. A failure is logged.
async fn tell(s: &Swarm, slot: &Slot, body: &str, what: &str) -> bool {
    match tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, body).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(
                "overlordd: slots {}: {}: {what}: nobody told: {}",
                slot.workspace,
                slot.label(),
                e.message()
            );
            false
        }
    }
}

fn pin_source(slot_no: i64) -> String {
    format!("{PIN_SOURCE_PREFIX}{slot_no}")
}

/// The main session's pin about a slot left uncalled `idle` seconds.
fn uncalled_pin(slot: &Slot, why: &str, orchestrator: Option<&str>, idle: f64) -> PinInput {
    let pr = slot.pr.unwrap_or_default();
    let who = orchestrator.map_or_else(
        || "no orchestrator runs".to_owned(),
        |o| format!("the orchestrator {o} was told and nudged"),
    );
    PinInput {
        title: fit_title(
            &format!(
                "Merge slot {} uncalled for {} min",
                slot.label(),
                minutes(idle)
            ),
            "Merge slot uncalled",
        ),
        text: format!(
            "- {} is ready to call: {why}\n- its base holds no call; {who}\n- message the orchestrator to call it \
             (`merge_call` with `slot`: {})",
            slot.name(),
            slot.slot_no
        ),
        links: vec![format!("https://github.com/{}/pull/{pr}", slot.repo)],
        cmd: None,
        level: Level::High,
        until: None,
        expires_in: None,
        doc: None,
    }
}

/// Mark done every open uncalled-slot pin whose source is not in `waiting`.
fn close_pins(db: &Db, key: &str, waiting: &BTreeSet<String>, now: f64) -> Result<(), Error> {
    let pins = Pins::new(db, key);
    for pin in pins.list(false)? {
        if let Some(source) = pin
            .source
            .as_deref()
            .filter(|src| src.starts_with(PIN_SOURCE_PREFIX) && !waiting.contains(*src))
        {
            pins.keep_source_pin(source, now, None)?;
        }
    }
    Ok(())
}

/// When the slot's event `kind` with `detail` was first logged.
fn event_ts(
    db: &Db,
    key: &str,
    slot_no: i64,
    kind: &str,
    detail: &str,
) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MIN(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
            params![key, slot_no, kind, detail],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// Whether another slot of `slot`'s base is called now.
fn base_has_call(db: &Db, key: &str, slot: &Slot) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM merge_slot WHERE workspace=?1 AND repo=lower(?2) AND base=?3 AND state=?5
             AND slot_no<>?4 LIMIT 1",
            params![
                key,
                slot.repo,
                slot.base,
                slot.slot_no,
                SlotState::Called.as_str()
            ],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// When the last call of `slot`'s base ended: its merge, expiry, revoke, cancel or close.
fn base_freed_ts(db: &Db, key: &str, slot: &Slot) -> Result<Option<f64>, Error> {
    let kinds = CALL_ENDED
        .iter()
        .map(|k| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(",");
    Ok(db.conn().query_row(
        &format!(
            "SELECT MAX(e.ts) FROM merge_event e JOIN merge_slot s ON s.workspace=e.workspace AND s.slot_no=e.slot_no
             WHERE e.workspace=?1 AND s.repo=lower(?2) AND s.base=?3 AND s.called_ts IS NOT NULL
             AND e.kind IN ({kinds})"
        ),
        params![key, slot.repo, slot.base],
        |r| r.get::<_, Option<f64>>(0),
    )?)
}
