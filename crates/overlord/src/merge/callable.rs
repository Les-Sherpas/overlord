//! A slot the orchestrator can call now tells it so. The orchestrator acts on notices, and marking a slot ready sends
//! none, so the slots pass ([`super::pass`]) runs [`tell_callable`] after each workspace's settles: a slot is callable
//! when the plan lists it callable ([`plan`]: ready, `merge.auto-merge` not `no`, its dependencies merged, no ready or called slot
//! of its base ahead of it touching its areas; a slot is ready only with a clean review on its head), and the checks on
//! its head that gate a call ([`super::gh::call_checks`], less the
//! `merge.ignored-checks` patterns) pass or are none, as GitHub read them this round on the head it holds.
//!
//! Each first step is logged in `merge_event` with the head as detail once its notice reached the
//! orchestrator or, failing it, the main session, so a restart repeats none, a notice nobody took is sent again next
//! round, and a head that moves starts them over:
//! - [`TOLD`]: the orchestrator hears "slot N is ready to call" the first round the slot is callable on that head,
//!   whether it was ready first and its checks caught up, or the other way round. Under `ask` a fresh approval after
//!   an ended call starts a new round of callable notices;
//! - [`NUDGED`]: still uncalled `merge.callable-nudge-seconds` later while its base holds no call, the orchestrator is
//!   nudged;
//! - [`ASKED`]: `merge.auto-merge` asks for the slot and the user has not approved it: the main session raises a `go`
//!   question ([`question_id`], `merge-call-<slot>`) whose Go answer reaches it as `[ask merge-call-<slot>]`, on which
//!   it runs `overlord merge approve --slot <slot>`; the question is withdrawn once the slot no longer waits for it.
//!   A withdrawn, unanswered question can open again when the same head becomes callable again. A Go is single-use:
//!   once its call ends and the owner readies the head anew, the next call needs a new approval.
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
    Slot, SlotState, approved, deploy_effect, event, event_kind, event_logged, minutes, plan,
    slot_of_no, tell_orchestrator,
};
use crate::config::stored::{CALLABLE_NUDGE_SECONDS, CALLABLE_NUDGE_SETTING};
use crate::lenses::questions::{Question, QuestionKind};
use crate::sha::short;
use crate::store::asks::{
    AskKind, AskRow, AskState, latest_question, pending_asks, withdraw_question,
};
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
            // A slot this round could not read keeps whatever question it has.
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
    let lane = lanes.of(&s.db, exec, &s.github, key, &t).await?;
    let asks = auto_merge_for(&s.db(), key, &t.repo)? == AutoMerge::Ask;
    let awaiting = asks && !approved(&s.db(), key, &t)?;
    let asked = awaiting && event_logged(&s.db(), key, slot_no, ASKED, &t.head_sha)?;
    let Some(read) = read.filter(|r| r.head == t.head_sha) else {
        return Ok(asked);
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
        PrChecks::Pending | PrChecks::Fail => return Ok(asked),
    };
    let why = format!("{green} on {}", short(&t.head_sha));
    if awaiting {
        return ask_user(s, &t, &why, &lane, now).await;
    }
    match &lane {
        Lane::Label(file) => {
            super::ecluse::label(s, exec, &t, file, &read.branch, &read.sequenced, now).await?;
            return Ok(false);
        }
        Lane::Land => {}
    }
    let after = if asks {
        last_call_on_head(&s.db(), &t)?.unwrap_or(0)
    } else {
        0
    };
    let Some(told_ts) = event_ts(&s.db(), key, slot_no, TOLD, &t.head_sha, after)? else {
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
    if base_has_call(&s.db(), key, &t)? {
        return Ok(false);
    }
    let since = base_freed_ts(&s.db(), key, &t)?.map_or(told_ts, |freed| freed.max(told_ts));
    let idle = now - since;
    if idle >= nudge && event_ts(&s.db(), key, slot_no, NUDGED, &t.head_sha, after)?.is_none() {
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
    Ok(false)
}

/// `merge.auto-merge` asks for this callable slot (`ask`, or `deploys-ask` on a repository that deploys) and the user
/// has not approved it: raise or reopen the main session's `go` question and tell the orchestrator to wait for the
/// approval. True while the question should stay open.
async fn ask_user(s: &Swarm, slot: &Slot, why: &str, lane: &Lane, now: f64) -> Result<bool, Error> {
    let key = &slot.workspace;
    let effect = {
        let db = s.db();
        let main = crate::store::sessions::main_name(&db, key)?;
        let last_asked_head: Option<String> = db
            .conn()
            .query_row(
                "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 ORDER BY id DESC LIMIT 1",
                params![key, slot.slot_no, ASKED],
                |r| r.get(0),
            )
            .optional()?;
        let asked = last_asked_head.as_deref() == Some(slot.head_sha.as_str());
        // The card id is reused across heads. An older head's decision cannot be inferred from a newer head's card.
        if !asked
            && last_asked_head.is_some()
            && event_logged(&db, key, slot.slot_no, ASKED, &slot.head_sha)?
        {
            return Ok(false);
        }
        let id = question_id(slot.slot_no);
        if asked && let Some(row) = latest_question(&db, &main, &id)? {
            match row.state {
                AskState::Pending => return Ok(true),
                AskState::Cancelled => return Ok(false),
                AskState::Answered if !go_consumed_before_requeue(&db, slot, &row)? => {
                    return Ok(false);
                }
                AskState::Answered | AskState::Superseded | AskState::Gone => {}
            }
        }
        let effect = deploy_effect(&db, key, slot)?;
        let question = ask_question(slot, id, why, effect)?;
        db.atomically(|| -> Result<(), Error> {
            crate::lenses::store::set_question(&db, key, &main, &question, None, now)?;
            if !asked {
                event(&db, key, slot.slot_no, now, ASKED, &slot.head_sha)?;
            }
            Ok(())
        })?;
        effect
    };
    let then = if lane.is_ecluse() {
        "overlordd hands it to écluse once they approved it; nobody calls it"
    } else {
        "you are told once they approved it, then call it. Do not call it before"
    };
    let body = format!(
        "slot {} ({}) is ready to call: {why}. {}: overlord asked the user (a question in the main session's \
         chat naming its pull request, base {} and {effect}); {then}.",
        slot.label(),
        slot.name(),
        auto_merge(&s.db(), key)?.asks_because(),
        slot.base
    );
    tell(s, slot, &body, "ask").await;
    Ok(true)
}

/// The latest call's event id, if it was for this head.
fn last_call_on_head(db: &Db, slot: &Slot) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT CASE WHEN detail=?4 THEN id END FROM merge_event
             WHERE workspace=?1 AND slot_no=?2 AND kind=?3 ORDER BY id DESC LIMIT 1",
            params![
                slot.workspace,
                slot.slot_no,
                event_kind::CALLED,
                slot.head_sha
            ],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// A delivered Go justifies a new question only after approval, its call, and a new ready transition on this head.
/// A policy block can return a call to ready without that transition; it still needs explicit manual approval.
fn go_consumed_before_requeue(db: &Db, slot: &Slot, ask: &AskRow) -> Result<bool, Error> {
    let Some(answered_at) = ask.answered_ts else {
        return Ok(false);
    };
    let answer = ask
        .answer
        .as_deref()
        .and_then(|answer| serde_json::from_str::<serde_json::Value>(answer).ok());
    let action = answer
        .as_ref()
        .and_then(|answer| answer.get("action"))
        .and_then(serde_json::Value::as_str);
    if action != Some("go") {
        return Ok(false);
    }
    let Some(call) = last_call_on_head(db, slot)? else {
        return Ok(false);
    };
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND detail=?3
                         AND kind=?4 AND id<?5 AND ts>=?6)
            AND EXISTS(SELECT 1 FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND detail=?3
                         AND kind=?7 AND id>?5)",
        params![
            slot.workspace,
            slot.slot_no,
            slot.head_sha,
            event_kind::APPROVED,
            call,
            answered_at,
            event_kind::READY,
        ],
        |r| r.get(0),
    )?)
}

/// The `go` question that asks the user whether the slot may be called: its pull request, base and deploy effect; a Go
/// answer reaches the main session, which approves the call.
fn ask_question(slot: &Slot, id: String, why: &str, effect: &str) -> Result<Question, Error> {
    let pr = slot.pr.unwrap_or_default();
    Question {
        id,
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

/// When the slot's event `kind` with `detail` was first logged after event `after` (zero since slot creation).
fn event_ts(
    db: &Db,
    key: &str,
    slot_no: i64,
    kind: &str,
    detail: &str,
    after: i64,
) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MIN(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4 AND id>?5",
            params![key, slot_no, kind, detail, after],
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
