//! A slot the orchestrator can call now tells it so. The orchestrator acts on notices, and marking a slot ready sends
//! none, so the slots pass ([`super::pass`]) runs [`tell_callable`] after each workspace's settles: a slot is callable
//! when the plan lists it callable ([`plan`]: ready, `merge.auto-merge` not `no`, its dependencies merged, no ready or called slot
//! of its base ahead of it touching its areas; a slot is ready only with a clean review on its head), and the checks on
//! its head that gate a call ([`super::gh::call_checks`], less the
//! `merge.ignored-checks` patterns) pass or are none, as GitHub read them this round on the head it holds.
//!
//! Each step happens once per (slot, head), logged in `merge_event` with the head as detail once its notice reached the
//! orchestrator or, failing it, the main session, so a restart repeats none, a notice nobody took is sent again next
//! round, and a head that moves starts them over:
//! - [`TOLD`]: the orchestrator hears "slot N is ready to call" the first round the slot is callable on that head,
//!   whether it was ready first and its checks caught up, or the other way round;
//! - [`NUDGED`]: still uncalled `merge.callable-nudge-seconds` later while its base holds no call, the orchestrator is
//!   nudged;
//! - [`ASKED`]: `merge.auto-merge` asks for the slot and the user has not approved it: the main session raises a `go`
//!   question ([`question_id`], `merge-call-<slot>`) whose Go answer reaches it as `[ask merge-call-<slot>]`, on which
//!   it runs `overlord merge approve --slot <slot>`; the question is withdrawn once the slot no longer waits for it.
//!
//! The idle time counts from the later of the slot's [`TOLD`] and the last call of its base that ended: time spent
//! behind another slot's call is not idle.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use overlord_core::github::{PrChecks, RollupItem};
use overlord_core::{Error, Exec};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::ci::{admission_ci, slot_ci, verdict_over};
use super::ecluse::{Lane, Lanes};
use super::policy::{AutoMerge, auto_merge, auto_merge_for};
use super::sequenced::Sequenced;
use super::slots::{
    Slot, SlotState, approved, deploy_effect, event, event_kind::OWNER_REVIEW_REQUIRED, minutes,
    plan, slot_of_no, tell_orchestrator,
};
use crate::config::stored::{CALLABLE_NUDGE_SECONDS, CALLABLE_NUDGE_SETTING};
use crate::lenses::questions::{Question, QuestionKind};
use crate::sha::short;
use crate::store::asks::{AskKind, pending_asks, withdraw_question};
use crate::store::sessions::recorded_main_name;
use crate::store::stored::stored_seconds;
use crate::swarm::Swarm;

/// The orchestrator was told the slot is callable on the head the event names.
pub const TOLD: &str = "callable-told";
/// The orchestrator was nudged about the slot left uncalled on that head.
pub const NUDGED: &str = "callable-nudged";
/// `merge.auto-merge` asks for the slot (`ask`, or `deploys-ask` on a repository that deploys): the user was asked, by
/// the main session's `go` question, whether the slot may be called on that head.
pub const ASKED: &str = "callable-asked";

/// The id of a slot's approval question, followed by its number.
pub const QUESTION_PREFIX: &str = "merge-call-";

/// `merge.callable-nudge-seconds`: the idle time after which a callable slot's orchestrator is nudged, read once per
/// pass.
pub(crate) fn nudge_seconds(db: &Db, key: &str) -> Result<f64, Error> {
    stored_seconds(db, key, CALLABLE_NUDGE_SETTING, CALLABLE_NUDGE_SECONDS)
}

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

/// Tell the workspace's orchestrator of each slot that became callable and nudge it about one left uncalled, ask the user
/// through the main session about a slot `merge.auto-merge` asks for, and withdraw the questions of slots no longer
/// waiting for an approval; a slot of a repository écluse lands is
/// labelled or queued there instead ([`super::ecluse`]), and écluse's label comes off a slot no longer ready on its
/// labelled head. `read` holds this round's read of each slot's pull request: a slot GitHub could not be read for is
/// left for the next round; `lanes` the pass's reads of each repository's lane. Every failure is logged.
pub async fn tell_callable(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    read: &BTreeMap<i64, HeadRead>,
    now: f64,
) {
    let nudge = match nudge_seconds(&s.db(), key) {
        Ok(nudge) => nudge,
        Err(e) => {
            tracing::info!("overlordd: slots {key}: callable nudge: {}", e.message());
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
    let mut asking = BTreeSet::new();
    for slot_no in callable {
        let one = Callable {
            slot_no,
            read: read.get(&slot_no),
            now,
            nudge,
        };
        match tell_one(s, exec, lanes, key, &one).await {
            Ok(true) => {
                asking.insert(question_id(slot_no));
            }
            Ok(false) => {}
            // A slot this round could not read keeps whatever question it has: its head's ASKED is logged, so a
            // question withdrawn now would never be asked again.
            Err(e) => {
                asking.insert(question_id(slot_no));
                tracing::info!(
                    "overlordd: slots {key}: #{slot_no}: callable: {}",
                    e.message()
                );
            }
        }
    }
    if let Err(e) = withdraw_questions(&s.db(), key, &asking, now) {
        tracing::info!(
            "overlordd: slots {key}: approval questions: {}",
            e.message()
        );
    }
    super::ecluse::withdraw_labels(s, exec, lanes, key, now).await;
}

/// One slot the plan lists callable, as the round sees it.
struct Callable<'a> {
    slot_no: i64,
    read: Option<&'a HeadRead>,
    now: f64,
    nudge: f64,
}

/// One slot the plan lists callable: told or nudged as its time says, asked about, or labelled or queued in écluse.
/// True while its approval question should stay open (the user was asked on its head and has not approved it).
async fn tell_one(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    one: &Callable<'_>,
) -> Result<bool, Error> {
    let Callable {
        slot_no,
        read,
        now,
        nudge,
    } = *one;
    let Some(t) = slot_of_no(&s.db(), key, slot_no)? else {
        return Ok(false);
    };
    let (lane, permit) = lanes.of(&s.db, exec, &s.github, key, &t, now).await?;
    let awaiting =
        auto_merge_for(&s.db(), key, &t.repo)? == AutoMerge::Ask && !approved(&s.db(), key, &t)?;
    let keep_ask = || Ok(awaiting && approval_already_asked(&s.db(), &t)?);
    let Some(read) = read.filter(|r| r.head == t.head_sha) else {
        return keep_ask();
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
        PrChecks::Pending | PrChecks::Fail => return keep_ask(),
    };
    let why = format!("{green} on {}", short(&t.head_sha));
    if awaiting {
        return ask_user(s, &t, &why, &lane, now).await;
    }
    match &lane {
        Lane::Label(file) => {
            super::ecluse::label(
                s,
                exec,
                &t,
                (file, &permit),
                &read.branch,
                &read.sequenced,
                now,
            )
            .await?;
            return Ok(false);
        }
        Lane::Land => {}
    }
    let snapshot = {
        let db = s.db();
        db.atomically(|| -> Result<_, Error> {
            let Some(current) = slot_of_no(&db, key, slot_no)?.filter(|slot| {
                slot.state == SlotState::Ready
                    && slot.pr == t.pr
                    && slot.head_sha == t.head_sha
                    && slot.hold.is_none()
            }) else {
                return Ok(None);
            };
            if super::train::carrying_slot(&db, key, slot_no)?.is_some() {
                return Ok(None);
            }
            Ok(Some((
                review_generation(&db, &current)?,
                notice_since_review_reset(&db, &current, TOLD)?,
            )))
        })?
    };
    let Some((generation, told_ts)) = snapshot else {
        return Ok(false);
    };
    let Some(told_ts) = told_ts else {
        let body = format!(
            "slot {} ({}) is ready to call: {why}. Call it (`merge_call` with `slot`: {slot_no}).",
            t.label(),
            t.name()
        );
        if tell(s, &t, &body, "callable").await {
            record_delivered(&s.db(), &t, generation, TOLD, now)?;
        }
        return Ok(false);
    };
    if base_has_call(&s.db(), key, &t)? {
        return Ok(false);
    }
    let since = base_freed_ts(&s.db(), key, &t)?.map_or(told_ts, |freed| freed.max(told_ts));
    let idle = now - since;
    if idle >= nudge && notice_since_review_reset(&s.db(), &t, NUDGED)?.is_none() {
        let body = format!(
            "slot {} ({}) has been ready to call for {} minutes and its base holds no call: {why}. Call it now \
             (`merge_call` with `slot`: {slot_no}).",
            t.label(),
            t.name(),
            minutes(idle)
        );
        if tell(s, &t, &body, "uncalled").await {
            record_delivered(&s.db(), &t, generation, NUDGED, now)?;
        }
    }
    Ok(false)
}

/// `merge.auto-merge` asks for this callable slot (`ask`, or `deploys-ask` on a repository that deploys) and the user
/// has not approved it: raise the main session's `go` question and tell the orchestrator to wait. True while the
/// question should stay open.
async fn ask_user(s: &Swarm, slot: &Slot, why: &str, lane: &Lane, now: f64) -> Result<bool, Error> {
    let key = &slot.workspace;
    let (keep, body) = {
        let db = s.db();
        db.atomically(|| -> Result<_, Error> {
            // A review can demote this head while the pass reads GitHub. Do not log an ask after that reset.
            let Some(current) = slot_of_no(&db, key, slot.slot_no)?
                .filter(|t| t.state == SlotState::Ready && t.head_sha == slot.head_sha)
            else {
                return Ok((false, None));
            };
            let mode = auto_merge(&db, key)?;
            if mode.for_repo(&db, key, &current.repo)? != AutoMerge::Ask || approved(&db, key, &current)? {
                return Ok((false, None));
            }
            if approval_already_asked(&db, &current)? {
                return Ok((true, None));
            }
            let effect = deploy_effect(&db, key, &current)?;
            let main = crate::store::sessions::main_name(&db, key)?;
            let question = ask_question(&current, why, effect)?;
            crate::lenses::store::set_question(&db, key, &main, &question, None, now)?;
            event(&db, key, current.slot_no, now, ASKED, &current.head_sha)?;
            let then = if lane.is_ecluse() {
                "overlordd hands it to écluse once they approved it; nobody calls it"
            } else {
                "you are told once they approved it, then call it. Do not call it before"
            };
            let body = format!(
                "slot {} ({}) is ready to call: {why}. {}: overlord asked the user (a question in the main session's \
                 chat naming its pull request, base {} and {effect}); {then}.",
                current.label(),
                current.name(),
                mode.asks_because(),
                current.base
            );
            Ok((true, Some(body)))
        })?
    };
    if let Some(body) = body {
        tell(s, slot, &body, "ask").await;
    }
    Ok(keep)
}

/// The `go` question that asks the user whether the slot may be called: its pull request, base and deploy effect; a Go
/// answer reaches the main session, which approves the call.
fn ask_question(slot: &Slot, why: &str, effect: &str) -> Result<Question, Error> {
    let pr = slot.pr.unwrap_or_default();
    Question {
        id: question_id(slot.slot_no),
        title: format!("Call merge slot {}?", slot.label()),
        context: vec![
            format!(
                "[{}](https://github.com/{}/pull/{pr}) into `{}`: {why}",
                slot.name(),
                slot.repo,
                slot.base
            ),
            effect.to_owned(),
        ],
        recommendation: None,
        kind: QuestionKind::Go {
            sets_going: format!(
                "the main session runs `overlord merge approve --slot {}` and the slot is called",
                slot.slot_no
            ),
            reversal: "a merge cannot be undone: a revert is a new pull request".to_owned(),
        },
    }
    .checked()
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

fn approval_already_asked(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(notice_since_review_reset(db, slot, ASKED)?.is_some())
}

fn review_generation(db: &Db, slot: &Slot) -> Result<Option<i64>, Error> {
    Ok(db.conn().query_row(
        "SELECT MAX(id) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3",
        params![slot.workspace, slot.slot_no, OWNER_REVIEW_REQUIRED],
        |r| r.get(0),
    )?)
}

fn record_delivered(
    db: &Db,
    slot: &Slot,
    generation: Option<i64>,
    kind: &str,
    now: f64,
) -> Result<(), Error> {
    db.atomically(|| {
        if review_generation(db, slot)? == generation {
            event(db, &slot.workspace, slot.slot_no, now, kind, &slot.head_sha)?;
        }
        Ok(())
    })
}

fn notice_since_review_reset(db: &Db, slot: &Slot, kind: &str) -> Result<Option<f64>, Error> {
    Ok(db.conn().query_row(
        "SELECT MIN(a.ts) FROM merge_event a
          WHERE a.workspace=?1 AND a.slot_no=?2 AND a.kind=?3 AND a.detail=?4
            AND a.id>COALESCE((SELECT MAX(r.id) FROM merge_event r
                                WHERE r.workspace=?1 AND r.slot_no=?2 AND r.kind=?5), 0)",
        params![
            slot.workspace,
            slot.slot_no,
            kind,
            slot.head_sha,
            OWNER_REVIEW_REQUIRED
        ],
        |r| r.get(0),
    )?)
}

/// The id of slot `slot_no`'s approval question: `merge-call-<slot>`.
pub fn question_id(slot_no: i64) -> String {
    format!("{QUESTION_PREFIX}{slot_no}")
}

/// Withdraw every open approval question of the main session whose id is not in `asking`.
fn withdraw_questions(
    db: &Db,
    key: &str,
    asking: &BTreeSet<String>,
    now: f64,
) -> Result<(), Error> {
    let Some(main) = recorded_main_name(db, key)? else {
        return Ok(());
    };
    for ask in pending_asks(db, std::slice::from_ref(&main))? {
        if ask.kind == AskKind::Question
            && ask.request.starts_with(QUESTION_PREFIX)
            && !asking.contains(&ask.request)
        {
            withdraw_question(db, &main, &ask.request, now)?;
        }
    }
    Ok(())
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
             WHERE e.workspace=?1 AND s.repo=lower(?2)
               AND ((s.base=?3 AND s.called_ts IS NOT NULL AND e.kind IN ({kinds}))
                     OR (e.kind=?4 AND instr(e.detail,'called:' || ?3 || ' ')=1))"
        ),
        params![key, slot.repo, slot.base, OWNER_REVIEW_REQUIRED],
        |r| r.get::<_, Option<f64>>(0),
    )?)
}
