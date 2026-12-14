//! Merge slots: a session orders one as soon as it knows it will open a pull request ([`order`]), attaches the pull
//! request when it exists ([`attach`]), refreshes it and marks it ready when its gate is green ([`refresh`]), and the
//! orchestrator alone calls it ([`call`]) for a while ([`extend`] renews it, [`revoke`] takes it back). A call starts
//! overlord's land of the slot ([`super::land`]): overlordd brings its branch up to date, waits for its checks and merges
//! it through the GitHub API. No session ever merges, and the guard refuses every `gh pr merge`.
//!
//! A land that runs out is `expired`; the session's `merge update --ready` requeues the slot on its current head, keeping
//! its place in the queue. The settle pass ([`super::pass`]) follows GitHub: merged, closed, a head that moved while the
//! slot waited or landed (which sends it back to its review), a red check. [`plan`] is the order the orchestrator calls
//! slots in: called ones first, then ready (small before large), then preparing and ordered, a ready slot that shares a
//! change with an earlier ready or called one deferred behind it (see [`shared_change`]: the files both heads change once
//! read, else the declared areas; a slot with no pull request never defers one), `merge.auto-merge` being `no` and a
//! dependency that is not merged keeping a slot out of the order.
//!
//! The review gate lives here too: the pool reviews the slot's attached head, and a call needs that head's `approved`
//! from the slot's reviewer or the main session. `merge_event` is the slots' log,
//! `merge_reviews` their verdicts.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::ids::did_you_mean;
use overlord_core::json::repr;
use overlord_db::Db;
use overlord_db::ids::{NearTable, near_ids};
use rusqlite::{OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::facts::{AsyncReview, HeadFacts, head_facts, verdict_heads};
use super::policy::{AutoMerge, ReviewGate, auto_merge, deploys};
use crate::config::stored::{TICKET_TTL_MINUTES, TICKET_TTL_SETTING};
use crate::notice::{Notice, Notify, OVERLORD, tell, tell_main};
use crate::profile::Profile;
use crate::reviewer::requests::{Ask, MergeAsk, open_merge_request, pin_for, request_merge};
use crate::sha::short;
use crate::store::sessions::{main_name, read_session};
use crate::store::stored::stored_int;
use crate::vocab::{Say, TermId, vocabulary, word};

/// Whether a session's profile is the orchestrator's: the one name every call check goes through.
pub fn is_orchestrator(profile: &str) -> bool {
    Profile::parse(profile) == Some(Profile::Orchestrator)
}

/// `merge_slot.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SlotState {
    /// The session knows it will open a pull request: no pull request attached yet.
    Ordered,
    /// The pull request is attached, and its review is asked; the gate runs.
    Preparing,
    /// Gate green on the attached head: callable.
    Ready,
    /// The orchestrator called it: overlord lands it ([`super::land`]) until its deadline.
    Called,
    Merged,
    /// A land whose deadline passed, or a revoked call: `ready` again once its session refreshes it.
    Expired,
    Cancelled,
}

impl SlotState {
    pub const fn as_str(self) -> &'static str {
        match self {
            SlotState::Ordered => "ordered",
            SlotState::Preparing => "preparing",
            SlotState::Ready => "ready",
            SlotState::Called => "called",
            SlotState::Merged => "merged",
            SlotState::Expired => "expired",
            SlotState::Cancelled => "cancelled",
        }
    }

    fn parse(text: &str) -> Option<SlotState> {
        [
            SlotState::Ordered,
            SlotState::Preparing,
            SlotState::Ready,
            SlotState::Called,
            SlotState::Merged,
            SlotState::Expired,
            SlotState::Cancelled,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
    }

    /// Still in the queue: ordered, attached, ready, called or waiting to be requeued.
    pub const fn is_live(self) -> bool {
        matches!(
            self,
            SlotState::Ordered
                | SlotState::Preparing
                | SlotState::Ready
                | SlotState::Called
                | SlotState::Expired
        )
    }

    /// Has a pull request attached.
    pub const fn has_pr(self) -> bool {
        !matches!(self, SlotState::Ordered)
    }

    /// A verb may still change it (nothing terminal).
    pub const fn is_open(self) -> bool {
        self.is_live()
    }
}

/// What a slot's order says about its size, as the plan reads it: a small change may go before a large one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub const ALL: [Size; 3] = [Size::Small, Size::Medium, Size::Large];

    pub const fn as_str(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Medium => "medium",
            Size::Large => "large",
        }
    }

    /// Why the plan puts one before the other: small first.
    const fn rank(self) -> i64 {
        match self {
            Size::Small => 0,
            Size::Medium => 1,
            Size::Large => 2,
        }
    }

    fn parse(text: &str) -> Option<Size> {
        Size::ALL.into_iter().find(|s| s.as_str() == text)
    }
}

/// One `merge_slot` row.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub workspace: String,
    /// The order id every surface shows: `#452`.
    pub slot_no: i64,
    pub repo: String,
    pub base: String,
    pub slug: String,
    /// The session that ordered it, fixes what comes back and marks it ready; '' for a slot nobody held when the merge
    /// tickets were converted to slots.
    pub session: String,
    /// The attached pull request; `None` while only ordered.
    pub pr: Option<i64>,
    pub head_sha: String,
    pub state: SlotState,
    /// The path prefixes the session expects to touch, as the plan compares them.
    pub areas: Vec<String>,
    pub size: Size,
    pub eta_minutes: Option<i64>,
    /// The slots it must land after.
    pub depends: Vec<i64>,
    /// Why it was revoked or cancelled, what last happened to it, or the step its land is at.
    pub note: Option<String>,
    pub reviewer: Option<String>,
    pub called_ts: Option<f64>,
    pub expires_ts: Option<f64>,
    /// When its state last changed.
    pub phase_ts: Option<f64>,
    pub ordered_ts: f64,
    pub updated_ts: f64,
    /// Called while its review was still pending, on a head the low-risk rule lets merge first: its verdict follows
    /// the merge (`super::followup`).
    pub async_review: bool,
    /// When the verdict that followed such a merge was acted on.
    pub async_settled_ts: Option<f64>,
    /// The repository's default branch as GitHub said at the order; empty for a slot ordered before it was recorded.
    pub default_base: String,
}

impl Slot {
    /// `#452`: the order id, as every mail, line and the board show it.
    pub fn label(&self) -> String {
        format!("#{}", self.slot_no)
    }

    /// `owner/repo#n`, or `owner/repo (ordered)` while it has no pull request.
    pub fn name(&self) -> String {
        match self.pr {
            Some(pr) => format!("{}#{}", self.repo, pr),
            None => format!("{} (ordered)", self.repo),
        }
    }

    /// `#452 owner/repo#n`: what a notice's subject says.
    pub fn subject(&self) -> String {
        format!("{} {}", self.label(), self.name())
    }

    /// `owner/repo#base`: the branch of the repository it merges into.
    pub fn target(&self) -> String {
        format!("{}#{}", self.repo, self.base)
    }

    /// Its pull request's base is not the repository's default branch (known once both were read).
    pub fn off_default(&self) -> bool {
        !self.default_base.is_empty() && self.default_base != self.base
    }

    /// Called and not past its deadline.
    pub fn called_at(&self, now: f64) -> bool {
        self.state == SlotState::Called && self.expires_ts.is_some_and(|e| now < e)
    }

    /// Merged ahead of its review, whose verdict is still to come or still to be acted on.
    pub fn async_pending(&self) -> bool {
        self.state == SlotState::Merged && self.async_review && self.async_settled_ts.is_none()
    }
}

const COLUMNS: &str = "workspace, slot_no, repo, base, slug, session, pr, head_sha, state, areas, size, eta_minutes, \
                       depends, note, reviewer, called_ts, expires_ts, phase_ts, ordered_ts, updated_ts, \
                       async_review, async_settled_ts, default_base";

fn json_list<T: Serialize>(items: &[T]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".to_owned())
}

fn list_of<T: serde::de::DeserializeOwned>(text: &str) -> Vec<T> {
    serde_json::from_str(text).unwrap_or_default()
}

fn slot_row(r: &Row<'_>) -> rusqlite::Result<Slot> {
    let state: String = r.get(8)?;
    let state = SlotState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            8,
            rusqlite::types::Type::Text,
            format!("unknown merge_slot.state: {state}").into(),
        )
    })?;
    let size: String = r.get(10)?;
    let size = Size::parse(&size).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            10,
            rusqlite::types::Type::Text,
            format!("unknown merge_slot.size: {size}").into(),
        )
    })?;
    let areas: String = r.get(9)?;
    let depends: String = r.get(12)?;
    Ok(Slot {
        workspace: r.get(0)?,
        slot_no: r.get(1)?,
        repo: r.get(2)?,
        base: r.get(3)?,
        slug: r.get(4)?,
        session: r.get(5)?,
        pr: r.get(6)?,
        head_sha: r.get(7)?,
        state,
        areas: list_of(&areas),
        size,
        eta_minutes: r.get(11)?,
        depends: list_of(&depends),
        note: r.get(13)?,
        reviewer: r.get(14)?,
        called_ts: r.get(15)?,
        expires_ts: r.get(16)?,
        phase_ts: r.get(17)?,
        ordered_ts: r.get(18)?,
        updated_ts: r.get(19)?,
        async_review: r.get(20)?,
        async_settled_ts: r.get(21)?,
        default_base: r.get(22)?,
    })
}

fn slots_where(
    db: &Db,
    sql_where: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Slot>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM merge_slot WHERE {sql_where} ORDER BY repo, base, slot_no"
    ))?;
    let rows = stmt
        .query_map(args, slot_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The slot `slot_no` names, whatever its state.
pub fn slot_of_no(db: &Db, key: &str, slot_no: i64) -> Result<Option<Slot>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM merge_slot WHERE workspace=?1 AND slot_no=?2"),
            params![key, slot_no],
            slot_row,
        )
        .optional()?)
}

/// The live slot holding `repo#pr`; `None` when none does. GitHub names ignore case.
pub fn slot_of_pr(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Slot>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM merge_slot
                 WHERE workspace=?1 AND repo=lower(?2) AND pr=?3
                   AND state IN ('preparing','ready','called','expired')
                 ORDER BY slot_no LIMIT 1"
            ),
            params![key, repo, pr],
            slot_row,
        )
        .optional()?)
}

/// The newest slot of `repo#pr`, whatever its state: what a verdict names when no live slot holds it.
pub fn newest_slot_of_pr(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Slot>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM merge_slot
                 WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 ORDER BY slot_no DESC LIMIT 1"
            ),
            params![key, repo, pr],
            slot_row,
        )
        .optional()?)
}

/// The slot a review of `repo#pr` is for: its live slot, else its newest slot merged ahead of its review whose verdict
/// is still to come (`Slot::async_pending`).
pub fn reviewed_slot_of_pr(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Slot>, Error> {
    if let Some(s) = slot_of_pr(db, key, repo, pr)? {
        return Ok(Some(s));
    }
    Ok(newest_slot_of_pr(db, key, repo, pr)?.filter(Slot::async_pending))
}

/// Every live slot (`ordered` … `expired`) of the workspace, by repository, base then id.
pub fn live_slots(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    slots_where(
        db,
        "workspace=?1 AND state IN ('ordered','preparing','ready','called','expired')",
        &[&key],
    )
}

/// The slots that could be called or are being worked on: ordered, preparing, ready and called.
pub fn queue_slots(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    slots_where(
        db,
        "workspace=?1 AND state IN ('ordered','preparing','ready','called')",
        &[&key],
    )
}

/// The slots of a work ticket, live or not, newest last.
pub fn slots_of_slug(db: &Db, key: &str, slug: &str) -> Result<Vec<Slot>, Error> {
    slots_where(db, "workspace=?1 AND slug=?2", &[&key, &slug])
}

/// The event a live slot logs when its work ticket goes to another session; its detail is `from <old> to <new>`.
pub const HOLDER_MOVED: &str = "holder-moved";

/// A live slot that followed its work ticket to another session ([`move_live_slots`]): who held it before, and the
/// merge trains whose driver it took along.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedSlot {
    pub from: String,
    pub slot: Slot,
    pub trains: Vec<i64>,
}

/// Give `slug`'s live slots (ordered … expired) to `session`, the ticket's new holder, each logging [`HOLDER_MOVED`]: a
/// slot's session is who updates it and marks it ready, and whom its notices reach. A called slot goes on landing:
/// overlord lands it whoever holds it. The trains the old session drove for a moved slot follow it
/// ([`super::train::move_driver_in`]). Merged and cancelled slots keep the session that held them. Joins the caller's
/// transaction.
pub fn move_live_slots(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    now: f64,
) -> Result<Vec<MovedSlot>, Error> {
    db.atomically(|| {
        let held = slots_where(
            db,
            "workspace=?1 AND slug=?2 AND session<>?3 AND state IN ('ordered','preparing','ready','called','expired')",
            &[&key, &slug, &session],
        )?;
        let mut moved = Vec::with_capacity(held.len());
        for s in held {
            db.conn().execute(
                "UPDATE merge_slot SET session=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![session, now, key, s.slot_no],
            )?;
            let from = if s.session.is_empty() {
                "nobody"
            } else {
                s.session.as_str()
            };
            event(
                db,
                key,
                s.slot_no,
                now,
                HOLDER_MOVED,
                &format!("from {from} to {session}"),
            )?;
            let slot = live_or_refused(db, key, s.slot_no)?;
            let trains = super::train::move_driver_in(db, key, &s.session, &slot, now)?;
            moved.push(MovedSlot {
                from: s.session,
                slot,
                trains,
            });
        }
        Ok(moved)
    })
}

/// The workspace's slots merged ahead of their review whose verdict is not yet acted on.
pub fn async_pending_slots(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    slots_where(
        db,
        "workspace=?1 AND state='merged' AND async_review=1 AND async_settled_ts IS NULL",
        &[&key],
    )
}

/// The late verdict of a slot merged ahead of its review was acted on: `kind` is its event.
pub fn mark_async_settled(
    db: &Db,
    key: &str,
    s: &Slot,
    kind: &str,
    detail: &str,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET async_settled_ts=?1 WHERE workspace=?2 AND slot_no=?3",
        params![now, key, s.slot_no],
    )?;
    event(db, key, s.slot_no, now, kind, detail)
}

/// Append one event to a slot's log (`merge_event`).
pub fn event(
    db: &Db,
    key: &str,
    slot_no: i64,
    now: f64,
    kind: &str,
    detail: &str,
) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?1,?2,?3,?4,?5)",
            params![key, slot_no, now, kind, detail],
        )?;
        let id = db.conn().last_insert_rowid();
        if let Some(s) = slot_of_no(db, key, slot_no)?
            && let Some(entry) = overlord_core::ticket_history::slot_event_entry(
                now,
                kind,
                detail,
                slot_no,
                &s.repo,
                s.pr,
                format!("merge_event:{id}"),
            )
        {
            crate::store::history::append(db.conn(), key, &s.slug, &entry)?;
        }
        Ok(())
    })?;
    // A merge, a push, a call, a close, a ready: each moves what the `prs`, `reviewers`, `orchestrator`, `sweeper`
    // and `tickets` passes compute, so they run now instead of at the round's own wait. The event a round writes
    // while it runs is dropped there, not here (`daemon::events::publish`).
    crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::SlotMoved);
    Ok(())
}

/// How many events `kind` the slot's log holds.
pub fn count_events(db: &Db, key: &str, slot_no: i64, kind: &str) -> Result<i64, Error> {
    Ok(db.conn().query_row(
        "SELECT COUNT(*) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3",
        params![key, slot_no, kind],
        |r| r.get(0),
    )?)
}

/// Whether the slot's log holds an event `kind` with this `detail`.
pub fn event_logged(
    db: &Db,
    key: &str,
    slot_no: i64,
    kind: &str,
    detail: &str,
) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
            params![key, slot_no, kind, detail],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

// ---- the slots of a work ticket (`subjects`) ----

/// The b64 id of the work ticket `slug` names: what every reader shows; None for a slug no subject carries.
pub fn ticket_id_of(db: &Db, key: &str, slug: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT id FROM subjects WHERE workspace=?1 AND slug=?2",
            params![key, slug],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// A work ticket's label: its b64 id, else its slug.
pub fn ticket_label(db: &Db, key: &str, slug: &str) -> Result<String, Error> {
    Ok(ticket_id_of(db, key, slug)?.unwrap_or_else(|| slug.to_owned()))
}

/// The slug of the work ticket `id` names (new id, else old id); refused when none does.
pub fn slug_of_ticket(db: &Db, key: &str, id: &str) -> Result<String, Error> {
    let slug_of = |column: &str| -> Result<Option<String>, Error> {
        Ok(db
            .conn()
            .query_row(
                &format!("SELECT slug FROM subjects WHERE workspace=?1 AND {column}=?2"),
                params![key, id],
                |row| row.get::<_, String>(0),
            )
            .optional()?)
    };
    if let Some(slug) = slug_of("id")? {
        return Ok(slug);
    }
    if let Some(slug) = slug_of("old_id")? {
        tracing::info!("{id} is the old id of {}", ticket_label(db, key, &slug)?);
        return Ok(slug);
    }
    let word_ticket = word(&vocabulary(db, key)?, TermId::Ticket, Say::ONE);
    let near = near_ids(db, NearTable::Subjects, key, id)?;
    Err(Error::refused(format!(
        "no {word_ticket} {} in workspace {}{}",
        repr(id),
        repr(key),
        did_you_mean(&near),
    )))
}

/// The session a work ticket is assigned to; None when unassigned.
pub fn ticket_session_of(db: &Db, key: &str, slug: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT session FROM subjects WHERE workspace=?1 AND slug=?2",
            params![key, slug],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// The pull request of a work ticket: its `owner/name` and number, its newest link's (`store::task_links::primary_pr`);
/// None while it has none.
pub fn subject_pr_of(db: &Db, key: &str, slug: &str) -> Result<Option<(String, i64)>, Error> {
    crate::store::task_links::primary_pr(db, key, slug)
}

// ---- who calls ----

/// The profile a session of the workspace runs, by its stored name; None for no such session or a bare one.
fn profile_name(db: &Db, key: &str, session: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT profile FROM sessions WHERE workspace=?1 AND name=?2",
            params![key, session],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// The workspace's live orchestrator session, if one runs.
pub fn orchestrator_name(db: &Db, key: &str) -> Result<Option<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT name, profile FROM sessions WHERE workspace=?1 AND retired_ts IS NULL AND gone_ts IS NULL
         ORDER BY created_ts DESC",
    )?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .find(|(_, profile)| profile.as_deref().is_some_and(is_orchestrator))
        .map(|(name, _)| name))
}

/// Refused unless `session` is the workspace's orchestrator: `does` names what only it does.
pub fn require_orchestrator(db: &Db, key: &str, session: &str, does: &str) -> Result<(), Error> {
    if profile_name(db, key, session)?
        .as_deref()
        .is_some_and(is_orchestrator)
    {
        return Ok(());
    }
    Err(Error::refused(format!(
        "only the orchestrator {does} (you are {session}): order a slot with `merge order`, attach your pull \
         request, and wait to be called"
    )))
}

// ---- verdicts ----

/// A review verdict on one head of a PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Approved,
    Changes,
}

impl Verdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Verdict::Approved => "approved",
            Verdict::Changes => "changes",
        }
    }
}

/// Which review a verdict closed (`merge_reviews.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewKind {
    /// The head's whole diff against its base: every first head, and every head no approval precedes.
    Full,
    /// Only what changed since an approved earlier head of the pull request (`delta_from`).
    Delta,
    /// A delta review its reviewer found outside the approved intent and turned into a full review.
    Fallback,
}

impl ReviewKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ReviewKind::Full => "full",
            ReviewKind::Delta => "delta",
            ReviewKind::Fallback => "fallback",
        }
    }

    fn from_db(text: &str) -> Result<ReviewKind, Error> {
        match text {
            "full" => Ok(ReviewKind::Full),
            "delta" => Ok(ReviewKind::Delta),
            "fallback" => Ok(ReviewKind::Fallback),
            other => Err(Error::internal(format!(
                "merge_reviews.kind {other:?}: expected full, delta or fallback"
            ))),
        }
    }
}

/// A recorded verdict. It counts for the sha it names, and for any later head of the PR with the same patch.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Review {
    pub sha: String,
    pub reviewer: String,
    pub verdict: Verdict,
    pub note: String,
    pub ts: f64,
    /// `changes` the reviewer marks severe: a merged head is reverted, not just fixed.
    pub severe: bool,
    /// The review it closed: the one asked for `sha`'s open request when it was recorded, else full.
    pub kind: ReviewKind,
    /// The approved head a delta review read the change from; none for a full review or a fallback.
    pub delta_from: Option<String>,
}

/// What a caller records: the PR, the head it judged, who judged it and what they said.
#[derive(Debug, Clone, Copy)]
pub struct NewVerdict<'a> {
    pub repo: &'a str,
    pub pr: i64,
    pub sha: &'a str,
    pub reviewer: &'a str,
    pub verdict: Verdict,
    pub note: &'a str,
    pub severe: bool,
}

/// Record a verdict on a head, of the kind the head's open request asked for (a delta review, a delta turned into a full
/// one, or a full review; full with no request). Recorded rows are never edited: the newest one on a head is the
/// verdict.
pub fn record_verdict(db: &Db, key: &str, v: &NewVerdict<'_>, now: f64) -> Result<Review, Error> {
    let (kind, delta_from) = db.atomically(|| -> Result<_, Error> {
        let (kind, delta_from) = match open_merge_request(db, key, v.repo, v.pr, v.sha)? {
            Some(r) if r.fell_back.is_some() => (ReviewKind::Fallback, None),
            Some(r) if r.delta_from.is_some() => (ReviewKind::Delta, r.delta_from),
            _ => (ReviewKind::Full, None),
        };
        db.conn().execute(
            "INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts, severe, kind, delta_from)
             VALUES (?1,lower(?2),?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                key,
                v.repo,
                v.pr,
                v.sha,
                v.reviewer,
                v.verdict.as_str(),
                v.note,
                now,
                v.severe,
                kind.as_str(),
                delta_from
            ],
        )?;
        let id = db.conn().last_insert_rowid();
        if let Some(slug) = crate::store::history::slug_of_pr(db.conn(), key, v.repo, v.pr)? {
            crate::store::history::append(
                db.conn(),
                key,
                &slug,
                &overlord_core::ticket_history::review_entry(
                    now,
                    v.repo,
                    v.pr,
                    v.verdict.as_str(),
                    v.note,
                    format!("review:{id}"),
                ),
            )?;
        }
        Ok((kind, delta_from))
    })?;
    Ok(Review {
        sha: v.sha.to_owned(),
        reviewer: v.reviewer.to_owned(),
        verdict: v.verdict,
        note: v.note.to_owned(),
        ts: now,
        severe: v.severe,
        kind,
        delta_from,
    })
}

/// The newest verdict on this head of the PR, or None when none was recorded on it.
pub fn verdict_on(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Option<Review>, Error> {
    let row = db
        .conn()
        .query_row(
            &format!(
                "SELECT {REVIEW_COLUMNS} FROM merge_reviews
                 WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4
                 ORDER BY ts DESC, id DESC LIMIT 1"
            ),
            params![key, repo, pr, sha],
            review_row,
        )
        .optional()?;
    row.map(ReviewRow::into_review).transpose()
}

const REVIEW_COLUMNS: &str = "sha, reviewer, verdict, note, ts, severe, kind, delta_from";

/// One `merge_reviews` row as [`REVIEW_COLUMNS`] selects it, its kind still the stored text.
struct ReviewRow {
    review: Review,
    kind: String,
}

impl ReviewRow {
    fn into_review(self) -> Result<Review, Error> {
        Ok(Review {
            kind: ReviewKind::from_db(&self.kind)?,
            ..self.review
        })
    }
}

fn review_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewRow> {
    Ok(ReviewRow {
        review: Review {
            sha: row.get(0)?,
            reviewer: row.get(1)?,
            verdict: if row.get::<_, String>(2)? == "approved" {
                Verdict::Approved
            } else {
                Verdict::Changes
            },
            note: row.get(3)?,
            ts: row.get(4)?,
            severe: row.get(5)?,
            kind: ReviewKind::Full,
            delta_from: row.get(7)?,
        },
        kind: row.get(6)?,
    })
}

/// Where a new head's review starts: the newest approved head of the pull request other than the head itself, and the
/// `changes` verdicts recorded on the pull request since that approval, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaBase {
    pub approved: Review,
    pub changes_since: Vec<Review>,
}

/// The [`DeltaBase`] of `sha` of `repo#pr`; none before the pull request's first approval, so a first head, and every
/// head no approval precedes, gets a full review.
pub fn delta_base(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Option<DeltaBase>, Error> {
    let approved = db
        .conn()
        .query_row(
            &format!(
                "SELECT {REVIEW_COLUMNS} FROM merge_reviews
                 WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha<>?4 AND verdict='approved'
                 ORDER BY ts DESC, id DESC LIMIT 1"
            ),
            params![key, repo, pr, sha],
            review_row,
        )
        .optional()?
        .map(ReviewRow::into_review)
        .transpose()?;
    let Some(approved) = approved else {
        return Ok(None);
    };
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {REVIEW_COLUMNS} FROM merge_reviews
         WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND verdict='changes' AND ts>?4
         ORDER BY ts, id"
    ))?;
    let changes_since = stmt
        .query_map(params![key, repo, pr, approved.ts], review_row)?
        .map(|row| row.map_err(Error::from).and_then(ReviewRow::into_review))
        .collect::<Result<Vec<_>, Error>>()?;
    Ok(Some(DeltaBase {
        approved,
        changes_since,
    }))
}

/// Hand a slot's review to a reviewer (the pool's assignment), or to nobody until the pool assigns one.
pub fn reassign_reviewer(
    db: &Db,
    key: &str,
    slot_no: i64,
    reviewer: Option<&str>,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET reviewer=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
        params![reviewer, now, key, slot_no],
    )?;
    let kind = if reviewer.is_none() {
        "reviewer-dropped"
    } else {
        "reviewer"
    };
    event(db, key, slot_no, now, kind, reviewer.unwrap_or(""))
}

/// Hand the review of `repo#pr`'s slot ([`reviewed_slot_of_pr`]) to a reviewer; nothing for a pull request no slot
/// waits on a review for.
pub fn reassign_reviewer_of_pr(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    reviewer: Option<&str>,
    now: f64,
) -> Result<(), Error> {
    match reviewed_slot_of_pr(db, key, repo, pr)? {
        Some(s) => reassign_reviewer(db, key, s.slot_no, reviewer, now),
        None => Ok(()),
    }
}

// ---- the review gate ----

/// A slot's review on its head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewState {
    Approved,
    Pending,
    Changes,
    /// No review is asked for.
    None,
}

/// The review gate of a slot's repository: every merge waits on an approving verdict.
pub fn review_gate(_db: &Db, _key: &str, _repo: &str) -> Result<ReviewGate, Error> {
    Ok(ReviewGate::Required)
}

/// The verdict that counts on the slot's head: the newest one on the head itself, from its reviewer or the main
/// session, or on an earlier head the head is a clean rebase of (same patch, no conflict: nothing the reviewer judged
/// changed); a verdict was recorded by the reviewer then assigned or the main session, so it keeps its value.
pub fn counted_verdict(db: &Db, key: &str, s: &Slot) -> Result<Option<Review>, Error> {
    let Some(pr) = s.pr else {
        return Ok(None);
    };
    let main_session = main_name(db, key)?;
    let mut best: Option<Review> = None;
    for sha in verdict_heads(db, key, &s.repo, pr, &s.head_sha)? {
        let Some(v) = verdict_on(db, key, &s.repo, pr, &sha)? else {
            continue;
        };
        let own_head = sha == s.head_sha;
        if own_head
            && Some(v.reviewer.as_str()) != s.reviewer.as_deref()
            && v.reviewer != main_session
        {
            continue;
        }
        if best.as_ref().is_none_or(|b| v.ts > b.ts) {
            best = Some(v);
        }
    }
    Ok(best)
}

/// The slot's review on its head, read-only.
pub fn review_state(db: &Db, key: &str, s: &Slot, gate: ReviewGate) -> Result<ReviewState, Error> {
    if gate == ReviewGate::None {
        return Ok(ReviewState::None);
    }
    Ok(match counted_verdict(db, key, s)?.map(|v| v.verdict) {
        Some(Verdict::Approved) => ReviewState::Approved,
        Some(Verdict::Changes) => ReviewState::Changes,
        None => ReviewState::Pending,
    })
}

/// What a reader shows: `approved (abc1234)`, `changes (Name)`, `pending (Name)`, `waiting for a reviewer`, `none` on a
/// repository without the gate, or `not attached` for a slot with no pull request.
pub fn review_label(db: &Db, key: &str, s: &Slot, gate: ReviewGate) -> Result<String, Error> {
    if s.pr.is_none() {
        return Ok("not attached".to_owned());
    }
    if gate == ReviewGate::None {
        return Ok("none".to_owned());
    }
    Ok(match counted_verdict(db, key, s)? {
        Some(v) if v.verdict == Verdict::Approved && v.sha == s.head_sha => {
            format!("approved ({})", short(&s.head_sha))
        }
        Some(v) if v.verdict == Verdict::Approved => {
            format!("approved ({}, as {})", short(&s.head_sha), short(&v.sha))
        }
        Some(v) => format!("changes ({})", v.reviewer),
        None => match s.reviewer.as_deref() {
            None => "waiting for a reviewer".to_owned(),
            Some(who) => format!("pending ({who})"),
        },
    })
}

fn review_ask(db: &Db, key: &str, s: &Slot, delta: Option<&DeltaBase>) -> Result<Ask, Error> {
    let (name, pr) = match s.pr {
        Some(pr) => (s.name(), pr),
        None => (s.name(), 0),
    };
    let waits = if s.state == SlotState::Merged {
        "was called ahead of its review (a low-risk head) and has merged: your verdict follows it. `changes` opens a \
         follow-up task for its session, and `severe: true` with it also opens a revert pull request, so use it only \
         for a defect a revert must undo."
    } else {
        "waits on your review before the orchestrator calls its slot (a low-risk head may merge before your verdict; it \
         is still reviewed)."
    };
    let carried = super::train::carried_prs(db, key, &s.repo, pr)?;
    let train = if carried.is_empty() {
        String::new()
    } else {
        format!(
            " It is a merge train carrying {}: this one review of its diff covers every pull request it carries. \
             Their earlier verdicts stand, and none is reviewed apart.",
            super::train::pr_list(&carried)
        )
    };
    let verdict = format!(
        "Call your tool `review_verdict` with `repo` `{}`, `pr` {pr}, `sha` `{}`, and `approve: true` with `note` what \
         you checked, or `changes: true` with `note` the findings.",
        s.repo, s.head_sha
    );
    let Some(delta) = delta else {
        return Ok(Ask {
            subject: format!("[{}] review: {name} {}", s.slug, short(&s.head_sha)),
            body: format!(
                "`{name}` {waits}{train}\n\nReview {}.\n\n{verdict}",
                short(&s.head_sha)
            ),
        });
    };
    let approved = &delta.approved.sha;
    let changes = if delta.changes_since.is_empty() {
        String::new()
    } else {
        let notes: Vec<String> = delta
            .changes_since
            .iter()
            .map(|c| format!("- {} on {}: {}", c.reviewer, short(&c.sha), c.note))
            .collect();
        format!(
            "\n\nSince that approval, changes were asked; check this head fixes them:\n{}",
            notes.join("\n")
        )
    };
    Ok(Ask {
        subject: format!("[{}] delta review: {name} {}", s.slug, short(&s.head_sha)),
        body: format!(
            "`{name}` {waits}{train}\n\nDelta review of {head}: {approved_short} of this pull request was approved \
             ({reviewer}: {approved_note}), so review only what changed since it, not the whole pull request: does the \
             change stay within the intent that approval judged (a conflict resolved, a migration step renumbered, a \
             check or a finding fixed), and does it bring any new risk? Read the change between the two heads' patches: \
             `git fetch origin {base} {approved} {sha}`, then `git range-diff $(git merge-base origin/{base} \
             {approved})..{approved} $(git merge-base origin/{base} {sha})..{sha}`.{changes}\n\n{verdict}\n\nIf the \
             change goes beyond the approved intent (new behaviour, a path the approval did not cover, anything you \
             cannot judge without the whole diff), call `review_verdict` with `repo`, `pr`, `sha` and `full_review` \
             naming why instead, then review the whole diff against its base and record your verdict on the same `sha`.",
            head = short(&s.head_sha),
            approved_short = short(approved),
            reviewer = delta.approved.reviewer,
            approved_note = delta.approved.note,
            base = s.base,
            sha = s.head_sha,
        ),
    })
}

/// Ask the pool for the review of a slot's head. True when a request was made; none without an attached pull request,
/// with no gate, on a head already reviewed or already asked for. A head an approval of the pull request precedes is
/// asked a delta review of what changed since that approval ([`delta_base`]); any other head a full one. The pool hands
/// it out once the head's checks are green (`reviewer::requests::assign`).
/// The request waits for the PR's live reviewer (`pin_for`), so a new head never drops it; the pool hands it out on its
/// next dispatch.
pub fn ask_review(db: &Db, key: &str, s: &Slot, gate: ReviewGate, now: f64) -> Result<bool, Error> {
    let Some(pr) = s.pr else {
        return Ok(false);
    };
    if review_state(db, key, s, gate)? != ReviewState::Pending
        || open_merge_request(db, key, &s.repo, pr, &s.head_sha)?.is_some()
    {
        return Ok(false);
    }
    let pinned = pin_for(db, key, &s.repo, pr, s.reviewer.as_deref())?;
    if s.reviewer.is_some() && s.reviewer != pinned {
        reassign_reviewer(db, key, s.slot_no, None, now)?;
    }
    let author = (!s.session.is_empty()).then_some(s.session.as_str());
    let delta = delta_base(db, key, &s.repo, pr, &s.head_sha)?;
    request_merge(
        db,
        key,
        MergeAsk {
            slug: &s.slug,
            repo: &s.repo,
            pr,
            sha: &s.head_sha,
            author,
            pinned: pinned.as_deref(),
            delta_from: delta.as_ref().map(|d| d.approved.sha.as_str()),
        },
        &review_ask(db, key, s, delta.as_ref())?,
        now,
    )?;
    Ok(true)
}

/// Ask the review of `repo#pr`'s live slot; nothing for a pull request no live slot holds.
pub fn ask_review_of_pr(db: &Db, key: &str, repo: &str, pr: i64, now: f64) -> Result<bool, Error> {
    let Some(s) = slot_of_pr(db, key, repo, pr)? else {
        return Ok(false);
    };
    let gate = review_gate(db, key, &s.repo)?;
    ask_review(db, key, &s, gate, now)
}

// ---- the transitions ----

/// The minutes a call lasts when the orchestrator names none (`merge.ticket-ttl-minutes`).
pub fn ttl_minutes(db: &Db, key: &str) -> Result<i64, Error> {
    stored_int(db, key, TICKET_TTL_SETTING, TICKET_TTL_MINUTES)
}

pub(crate) fn minutes_to_seconds(minutes: i64) -> Result<f64, Error> {
    i32::try_from(minutes)
        .map(|m| f64::from(m) * 60.0)
        .map_err(|_| Error::refused(format!("{minutes} minutes is too long a call")))
}

/// What `merge order` records: the repository and the base it is expected to merge into, the work ticket, the head
/// branch its pull request will have, and what the plan reads about the coming pull request.
#[derive(Debug, Clone, Copy)]
pub struct NewOrder<'a> {
    pub repo: &'a str,
    pub base: &'a str,
    /// The repository's default branch, read at the order.
    pub default_base: &'a str,
    pub slug: &'a str,
    pub session: &'a str,
    /// The head branch its pull request will have: the slot's pending link (`store::task_links`), by which the slots
    /// pass attaches the pull request once it opens (`merge::attach::attach_found`).
    pub branch: &'a str,
    pub areas: &'a [String],
    pub size: Size,
    pub eta_minutes: Option<i64>,
    pub depends: &'a [i64],
    pub note: Option<&'a str>,
}

/// Refused for a `depends` entry a live merge train carries: that slot lands with the train, so the dependency resolves
/// only when the train merges, and the slot is ordered without it (it is called once the train landed).
fn no_carried_depends(
    db: &Db,
    key: &str,
    slot: Option<&Slot>,
    depends: &[i64],
) -> Result<(), Error> {
    for dep in depends {
        let Some(train) = super::train::carrying_slot(db, key, *dep)? else {
            continue;
        };
        let who = slot.map_or_else(
            || String::from("--depends names"),
            |s| format!("slot {} depends on", s.label()),
        );
        return Err(Error::refused(format!(
            "{who} slot #{dep}, which rides the merge train `{}`: it lands when the train merges, so name \
             the dependency only once the train merged (a slot ordered now without it is called then)",
            train.name()
        )));
    }
    Ok(())
}

/// Order a slot: a row `ordered` with the next id of the workspace, and its `ordered` event. Refused for a `depends`
/// entry that names no slot of the workspace, or the slot's own (not yet assigned) id.
pub fn order(db: &Db, key: &str, o: &NewOrder<'_>, now: f64) -> Result<Slot, Error> {
    db.tx(|_| {
        for dep in o.depends {
            if slot_of_no(db, key, *dep)?.is_none() {
                return Err(Error::refused(format!(
                    "--depends names slot #{dep}, which this workspace has no slot for"
                )));
            }
        }
        no_carried_depends(db, key, None, o.depends)?;
        let next: i64 = db.conn().query_row(
            "SELECT COALESCE(MAX(slot_no), 0) + 1 FROM merge_slot WHERE workspace=?1",
            [key],
            |r| r.get(0),
        )?;
        db.conn().execute(
             "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, areas, size,
                                     eta_minutes, depends, note, ordered_ts, updated_ts, phase_ts, default_base)
             VALUES (?1,?2,lower(?3),?4,?5,?6,NULL,'','ordered',?7,?8,?9,?10,?11,?12,?12,?12,?13)",
            params![
                key,
                next,
                o.repo,
                o.base,
                o.slug,
                o.session,
                json_list(o.areas),
                o.size.as_str(),
                o.eta_minutes,
                json_list(o.depends),
                o.note,
                now,
                o.default_base
            ],
        )?;
        event(db, key, next, now, "ordered", &o.head_detail())?;
        crate::store::task_links::insert_pending(db, key, o.slug, o.repo, o.base, o.branch, next, now)?;
        slot_of_no(db, key, next)?.ok_or_else(|| {
            Error::internal(format!("slot #{next}: the row just written is gone"))
        })
    })
}

impl NewOrder<'_> {
    /// What the `ordered` event's detail says: the base, as there is no pull request yet.
    fn head_detail(&self) -> String {
        self.base.to_owned()
    }
}

pub(crate) fn live_or_refused(db: &Db, key: &str, slot_no: i64) -> Result<Slot, Error> {
    match slot_of_no(db, key, slot_no)? {
        Some(s) if s.state.is_open() => Ok(s),
        Some(s) => Err(Error::refused(format!(
            "slot {} is {}: no live slot to change",
            s.label(),
            s.state.as_str()
        ))),
        None => Err(Error::refused(format!(
            "no slot #{slot_no} in this workspace"
        ))),
    }
}

fn set_state(
    db: &Db,
    s: &Slot,
    state: SlotState,
    note: Option<&str>,
    now: f64,
) -> Result<Slot, Error> {
    db.conn().execute(
        "UPDATE merge_slot SET state=?1, note=?2, phase_ts=?3, updated_ts=?3 WHERE workspace=?4 AND slot_no=?5",
        params![state.as_str(), note, now, s.workspace, s.slot_no],
    )?;
    Ok(Slot {
        state,
        note: note.map(str::to_owned),
        phase_ts: Some(now),
        updated_ts: now,
        ..s.clone()
    })
}

/// Attach `repo#pr` to a slot: its head read off GitHub, the slot `preparing`. The caller asks the review once it knows
/// the reviewer and what the pull request carries ([`ask_review`]). Refused for a slot
/// that is called (merge it or wait), merged, cancelled, or one that already holds another pull request.
#[allow(
    clippy::too_many_arguments,
    reason = "the slot, the repository, the base and the head GitHub read: one attach"
)]
pub fn attach(
    db: &Db,
    key: &str,
    slot_no: i64,
    repo: &str,
    base: &str,
    pr: i64,
    head: &str,
    now: f64,
) -> Result<Slot, Error> {
    db.tx(|_| {
        let s = live_or_refused(db, key, slot_no)?;
        if !crate::sha::is_sha40(head) {
            return Err(Error::refused(format!(
                "{repo}#{pr}: GitHub gave {head:?} as its head, no full commit sha: attach it again once GitHub shows \
                 the head your push landed"
            )));
        }
        if let Some(held) = s.pr.filter(|n| *n != pr) {
            return Err(Error::refused(format!(
                "slot {} already holds {}#{held}: `merge_cancel` it to order a slot for another pull request",
                s.label(),
                s.repo
            )));
        }
        if s.state == SlotState::Called {
            return Err(Error::refused(format!(
                "slot {} is called: merge it, or have the orchestrator revoke the call before changing its pull request",
                s.label()
            )));
        }
        if !s.repo.eq_ignore_ascii_case(repo) {
            return Err(Error::refused(format!(
                "slot {} is for {}, not {repo}: order a slot for that repository",
                s.label(),
                s.repo
            )));
        }
        if let Some(other) = slot_of_pr(db, key, repo, pr)?.filter(|o| o.slot_no != slot_no) {
            return Err(Error::refused(format!(
                "{repo}#{pr} already rides slot {} ({}): a pull request has one slot",
                other.label(),
                other.session
            )));
        }
        db.conn().execute(
            "UPDATE merge_slot SET pr=?1, head_sha=?2, base=?6, state='preparing', note=NULL, phase_ts=?3, updated_ts=?3,
                    called_ts=NULL, expires_ts=NULL, async_review=0, async_settled_ts=NULL
             WHERE workspace=?4 AND slot_no=?5",
            params![pr, head, now, key, slot_no, base],
        )?;
        event(db, key, slot_no, now, "attached", &format!("{}#{pr} {head}", s.repo))?;
        crate::store::task_links::drop_pending(db, key, slot_no)?;
        slot_of_no(db, key, slot_no)?.ok_or_else(|| {
            Error::internal(format!("slot #{slot_no}: the row just attached is gone"))
        })
    })
}

/// What `merge update` changes: the head it read off GitHub, the edits the plan reads, and whether its gate is green.
#[derive(Debug, Clone, Default)]
pub struct Update {
    pub head: Option<String>,
    pub ready: bool,
    pub areas: Option<Vec<String>>,
    pub size: Option<Size>,
    pub eta_minutes: Option<i64>,
    pub depends: Option<Vec<i64>>,
    pub note: Option<String>,
    /// The reason the session marks the slot ready although checks on its head are red (`ci::ready_refusal`), and
    /// their names: logged as a `ci-override` event when `ready` takes effect, and recorded as the checks it covers.
    pub ci_override: Option<(String, Vec<String>)>,
}

/// Refresh a slot: a new attached head (which sends it back to its review, a landing one included), the edits the plan
/// reads, and `ready` when the session's gate is green. A `ready` on an expired slot requeues it, keeping its age and
/// place. A called slot refuses every change but a new head, which ends its land; a terminal one refuses all.
pub fn refresh(db: &Db, key: &str, slot_no: i64, u: &Update, now: f64) -> Result<Slot, Error> {
    db.tx(|_| {
        let s = live_or_refused(db, key, slot_no)?;
        if s.state == SlotState::Called && u.head.as_deref().is_none_or(|h| h == s.head_sha) {
            if u.ready {
                return Ok(s);
            }
            return Err(Error::refused(format!(
                "slot {} is called: overlord is landing it. Change nothing; a push of a fix to its branch (then \
                 `merge_update` with the new `head`) sends it back to preparing",
                s.label()
            )));
        }
        if let Some(head) = u.head.as_deref()
            && head != s.head_sha
        {
            if s.pr.is_none() {
                return Err(Error::refused(format!(
                    "slot {} holds no pull request yet: `merge_attach` it before naming its head",
                    s.label()
                )));
            }
            if !crate::sha::is_sha40(head) {
                return Err(Error::refused(format!(
                    "slot {}: a head is the full 40-hex commit sha the pull request has, not {head:?}",
                    s.label()
                )));
            }
            if completes_head(&s.head_sha, head) {
                db.conn().execute(
                    "UPDATE merge_slot SET head_sha=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                    params![head, now, key, slot_no],
                )?;
                event(db, key, slot_no, now, "head-completed", head)?;
            } else {
                db.conn().execute(
                    "UPDATE merge_slot SET head_sha=?1, reviewer=NULL, state='preparing', note=NULL, phase_ts=?2, \
                     updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                    params![head, now, key, slot_no],
                )?;
                event(db, key, slot_no, now, "head-moved", head)?;
            }
        }
        if let Some(areas) = u.areas.as_deref() {
            db.conn().execute(
                "UPDATE merge_slot SET areas=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![json_list(areas), now, key, slot_no],
            )?;
        }
        if let Some(size) = u.size {
            db.conn().execute(
                "UPDATE merge_slot SET size=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![size.as_str(), now, key, slot_no],
            )?;
        }
        if u.eta_minutes.is_some() {
            db.conn().execute(
                "UPDATE merge_slot SET eta_minutes=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![u.eta_minutes, now, key, slot_no],
            )?;
        }
        if let Some(depends) = u.depends.as_deref() {
            for dep in depends {
                if slot_of_no(db, key, *dep)?.is_none() {
                    return Err(Error::refused(format!(
                        "--depends names slot #{dep}, which this workspace has no slot for"
                    )));
                }
            }
            no_carried_depends(db, key, Some(&s), depends)?;
            db.conn().execute(
                "UPDATE merge_slot SET depends=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![json_list(depends), now, key, slot_no],
            )?;
        }
        if let Some(note) = u.note.as_deref() {
            db.conn().execute(
                "UPDATE merge_slot SET note=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
                params![note, now, key, slot_no],
            )?;
        }
        let s = slot_of_no(db, key, slot_no)?
            .ok_or_else(|| Error::internal(format!("slot #{slot_no} vanished as it updated")))?;
        if u.ready {
            if s.pr.is_none() {
                return Err(Error::refused(format!(
                    "slot {} holds no pull request yet: `merge_attach` it, then mark it ready",
                    s.label()
                )));
            }
            if matches!(s.state, SlotState::Preparing | SlotState::Expired | SlotState::Ordered) {
                if let Some(c) = super::migration_steps::logged_collision(db, &s)? {
                    return Err(Error::refused(format!(
                        "slot {} cannot be marked ready on {}: its migration steps collide with {}: {}. {}, then mark \
                         it ready",
                        s.label(),
                        short(&s.head_sha),
                        s.base,
                        c.text(&s.base),
                        c.renumber(&s.base)
                    )));
                }
                let s = set_state(db, &s, SlotState::Ready, None, now)?;
                if let Some((reason, checks)) = &u.ci_override {
                    super::ci::record_override(db, key, slot_no, checks)?;
                    event(db, key, slot_no, now, "ci-override", reason)?;
                }
                event(db, key, slot_no, now, "ready", &s.head_sha)?;
                return Ok(s);
            }
        }
        Ok(s)
    })
}

/// Cancel a live slot: it leaves the queue and the plan. Refused for a merged or already cancelled one. Joins the
/// caller's transaction.
pub fn cancel(
    db: &Db,
    key: &str,
    slot_no: i64,
    note: Option<&str>,
    now: f64,
) -> Result<Slot, Error> {
    db.atomically(|| {
        let s = live_or_refused(db, key, slot_no)?;
        let out = set_state(db, &s, SlotState::Cancelled, note, now)?;
        event(db, key, slot_no, now, "cancelled", s.head_sha.as_str())?;
        crate::store::task_links::drop_pending(db, key, slot_no)?;
        super::train::leave_train_in(db, key, slot_no, now)?;
        super::train::dissolve_in(db, key, &out, "its slot was cancelled", now)?;
        Ok(out)
    })
}

/// What a call checks the slot against: who calls, the PR's head as GitHub reads it now, and for how long.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub slot_no: i64,
    /// The orchestrator's session: a call to its own slot is refused.
    pub caller: &'a str,
    /// The attached PR's current head, as GitHub reads it now.
    pub current_head: &'a str,
    /// The PR's body names a pull request it depends on: it is never called beside another slot of its base.
    pub depends: bool,
    pub ttl_minutes: i64,
}

/// Call a `ready` slot: overlord lands it ([`super::land`]) until `expires_ts`. Refused for a slot that is not ready, `merge.auto-merge`
/// being `no` (or `ask` while the user has not approved the slot), a head that is no longer the PR's, a review that
/// neither approved that head nor lets it merge first (a low-risk head), a dependency that has not merged, a slot of the
/// same base already called whose files this one's share, a slot riding a merge train, and a slot the calling session
/// holds itself.
pub fn call(db: &Db, key: &str, c: &Call<'_>, now: f64) -> Result<Slot, Error> {
    db.tx(|_| call_in(db, key, c, now))
}

fn call_in(db: &Db, key: &str, c: &Call<'_>, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, c.slot_no)?;
    callable(db, key, &s, c.caller)?;
    auto_merge_allows(db, key, &s)?;
    if s.head_sha != c.current_head {
        return Err(Error::refused(format!(
            "slot {} was marked ready on {} but its head is now {}: its session refreshes it on the new head",
            s.label(),
            short(&s.head_sha),
            short(c.current_head)
        )));
    }
    let before_review = review_passed(db, key, &s)?;
    base_disjoint(db, key, &s, c.depends)?;
    dependencies_merged(db, key, &s)?;
    record_call(db, key, s, c.ttl_minutes, before_review, now)
}

/// The slot called at `now` for `ttl_minutes`, with its `called` event.
fn record_call(
    db: &Db,
    key: &str,
    s: Slot,
    ttl_minutes: i64,
    async_review: bool,
    now: f64,
) -> Result<Slot, Error> {
    let expires = now + minutes_to_seconds(ttl_minutes)?;
    db.conn().execute(
        "UPDATE merge_slot SET state='called', called_ts=?1, expires_ts=?2, note=NULL, phase_ts=?1, updated_ts=?1,
                async_review=?5, async_settled_ts=NULL
         WHERE workspace=?3 AND slot_no=?4",
        params![now, expires, key, s.slot_no, async_review],
    )?;
    event(db, key, s.slot_no, now, "called", &s.head_sha)?;
    if async_review {
        event(db, key, s.slot_no, now, "called-before-review", &s.head_sha)?;
    }
    Ok(Slot {
        async_review,
        async_settled_ts: None,
        state: SlotState::Called,
        called_ts: Some(now),
        expires_ts: Some(expires),
        note: None,
        phase_ts: Some(now),
        updated_ts: now,
        ..s
    })
}

/// A slot a call may go to: `ready`, not carried by a train, and held by a session other than the calling one.
fn callable(db: &Db, key: &str, s: &Slot, caller: &str) -> Result<(), Error> {
    if s.pr.is_none() {
        return Err(Error::refused(format!(
            "slot {} holds no pull request yet: a slot is called once its pull request is attached and ready",
            s.label()
        )));
    }
    if super::train::carrying_slot(db, key, s.slot_no)?.is_some() {
        return Err(Error::refused(format!(
            "slot {} rides a merge train: the train's own slot is the one called",
            s.label()
        )));
    }
    match s.state {
        SlotState::Ready => {}
        SlotState::Called => {
            return Err(Error::refused(format!(
                "slot {} is already called: extend it, or revoke the call first",
                s.label()
            )));
        }
        other => {
            return Err(Error::refused(format!(
                "slot {} is {}: only a ready slot is called",
                s.label(),
                other.as_str()
            )));
        }
    }
    if s.session == caller {
        return Err(Error::refused(format!(
            "slot {} is the orchestrator's own: it never calls itself a merge",
            s.label()
        )));
    }
    Ok(())
}

/// Drop `carried` from the `depends` of `train_slot`, the slot of the train that carries them: one call merges them
/// all, so waiting for them would never end. Logged `dependency-waived` on the train's slot when any was there. Runs
/// inside the caller's transaction.
pub fn drop_carried_depends(
    db: &Db,
    key: &str,
    train_slot: i64,
    carried: &[i64],
    now: f64,
) -> Result<(), Error> {
    let Some(s) = slot_of_no(db, key, train_slot)? else {
        return Ok(());
    };
    let (dropped, kept): (Vec<i64>, Vec<i64>) = s.depends.iter().partition(|d| carried.contains(d));
    if dropped.is_empty() {
        return Ok(());
    }
    db.conn().execute(
        "UPDATE merge_slot SET depends=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
        params![json_list(&kept), now, key, train_slot],
    )?;
    let list = dropped
        .iter()
        .map(|d| format!("#{d}"))
        .collect::<Vec<_>>()
        .join(", ");
    event(
        db,
        key,
        train_slot,
        now,
        "dependency-waived",
        &format!("{list}: its own train carries them"),
    )
}

/// Whether one merge train lands both slots: it carries one of them and has the other as its own slot, or carries both.
/// Waiting for each other would never end, so a dependency between them is no wait at all.
pub fn train_lands_together(db: &Db, key: &str, a: i64, b: i64) -> Result<bool, Error> {
    let mut trains = Vec::new();
    if let Some(t) = super::train::carrying_slot(db, key, a)? {
        trains.push(t);
    }
    if let Some(t) = super::train::train_of_slot_no(db, key, a)? {
        trains.push(t);
    }
    for t in trains {
        if t.slot_no == Some(b)
            || super::train::members_of_train(db, key, t.id)?
                .iter()
                .any(|m| m.slot_no == b)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The slot's dependencies all merged (or were cancelled): nothing is called before what it must land after. A slot
/// its own train lands with it is no dependency: the same call merges both.
fn dependencies_merged(db: &Db, key: &str, s: &Slot) -> Result<(), Error> {
    for dep in &s.depends {
        if train_lands_together(db, key, s.slot_no, *dep)? {
            continue;
        }
        let Some(d) = slot_of_no(db, key, *dep)? else {
            return Err(Error::refused(format!(
                "slot {} depends on slot #{dep}, which this workspace no longer has",
                s.label()
            )));
        };
        if !matches!(d.state, SlotState::Merged | SlotState::Cancelled) {
            return Err(Error::refused(format!(
                "slot {} must land after slot {} ({}): call it once that one merged, or `merge waive` the dependency",
                s.label(),
                d.label(),
                d.state.as_str()
            )));
        }
    }
    Ok(())
}

/// The kind of the event that records the user's approval of a call under `merge.auto-merge: ask`; its detail is the
/// head approved.
pub const APPROVED: &str = "approved";

/// Whether the user approved a call of the slot's current head and no call was made since.
pub fn approved(db: &Db, key: &str, s: &Slot) -> Result<bool, Error> {
    let at: Option<f64> = db.conn().query_row(
        "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
        params![key, s.slot_no, APPROVED, s.head_sha],
        |r| r.get(0),
    )?;
    let Some(at) = at else {
        return Ok(false);
    };
    let called: Option<f64> = db.conn().query_row(
        "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind='called'",
        params![key, s.slot_no],
        |r| r.get(0),
    )?;
    Ok(called.is_none_or(|c| c < at))
}

/// Record the user's approval to call a ready slot's head, read from the main session or the user. Refused unless
/// `merge.auto-merge` is `ask`, and for a slot that is not ready.
pub fn approve(db: &Db, key: &str, slot_no: i64, now: f64) -> Result<Slot, Error> {
    db.tx(|_| {
        let s = live_or_refused(db, key, slot_no)?;
        let mode = auto_merge(db, key)?;
        if mode != AutoMerge::Ask {
            return Err(Error::refused(format!(
                "merge.auto-merge is {}: only `ask` waits for an approval",
                mode.as_str()
            )));
        }
        if s.state != SlotState::Ready {
            return Err(Error::refused(format!(
                "slot {} is {}: only a ready slot is approved for a call",
                s.label(),
                s.state.as_str()
            )));
        }
        event(db, key, slot_no, now, APPROVED, &s.head_sha)?;
        Ok(s)
    })
}

/// What holds a ready slot's call by policy rather than by stall: the states the supervisor's stuck rule must not
/// count. `no` holds every slot, `ask` holds one until the user approved its head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallHeld {
    /// `merge.auto-merge` is `no`: no slot is called until the user sets it to `yes` or `ask`.
    AutoMergeOff,
    /// `merge.auto-merge` is `ask` and the user has not approved this head's call.
    AwaitingApproval,
}

/// What `merge.auto-merge` holds of a call of `s`, if anything: `no` for any slot, `ask` until the user approved this
/// head. The one place the policy is decided: [`auto_merge_allows`] refuses on it, and the supervisor's stuck rule
/// reads it (`ready_held_by_policy`), so the two can never disagree.
pub fn call_held_by_policy(db: &Db, key: &str, s: &Slot) -> Result<Option<CallHeld>, Error> {
    Ok(match auto_merge(db, key)? {
        AutoMerge::Yes => None,
        AutoMerge::No => Some(CallHeld::AutoMergeOff),
        AutoMerge::Ask if approved(db, key, s)? => None,
        AutoMerge::Ask => Some(CallHeld::AwaitingApproval),
    })
}

/// Whether the ready slot `slot_no` cannot be called by policy, so it is held by design and never a stall: `no` holds
/// any ready slot, `ask` holds one until the user approved its head. False for a slot that is not ready (a call is
/// made or gone: [`call`] decides) or one this workspace no longer holds. The supervisor's stuck rule reads this, and
/// [`call_in`] refuses on the same [`call_held_by_policy`].
pub fn ready_held_by_policy(db: &Db, key: &str, slot_no: i64) -> Result<bool, Error> {
    let Some(s) = slot_of_no(db, key, slot_no)? else {
        return Ok(false);
    };
    Ok(s.state == SlotState::Ready && call_held_by_policy(db, key, &s)?.is_some())
}

/// `merge.auto-merge` lets the orchestrator call this slot: `yes` always, `ask` once the user approved it; `no` never.
/// The refusal names the option and what the user does.
fn auto_merge_allows(db: &Db, key: &str, s: &Slot) -> Result<(), Error> {
    match call_held_by_policy(db, key, s)? {
        None => Ok(()),
        Some(CallHeld::AutoMergeOff) => Err(Error::refused(format!(
            "merge.auto-merge is no: slot {} waits for the user, who sets it to yes or ask",
            s.label()
        ))),
        Some(CallHeld::AwaitingApproval) => Err(Error::refused(format!(
            "merge.auto-merge is ask: slot {} is called once the user approved it; message the main session a \
             `QUESTION:` naming {}, its base {} and {}, and call it when told it was approved",
            s.label(),
            s.name(),
            s.base,
            deploy_effect(db, key, s)?
        ))),
    }
}

/// What merging the slot does to a deployment: its repository deploys (`merge.deploys`) or not.
pub fn deploy_effect(db: &Db, key: &str, s: &Slot) -> Result<&'static str, Error> {
    Ok(if deploys(db, key, &s.repo)? {
        "a merge there deploys"
    } else {
        "no deploy listed for it"
    })
}

/// Whether the slot's review passes: the head is approved or none is asked for (`false`), or its verdict is
/// still pending on a low-risk head that merges before it (`true`).
fn review_passed(db: &Db, key: &str, s: &Slot) -> Result<bool, Error> {
    let gate = review_gate(db, key, &s.repo)?;
    match review_state(db, key, s, gate)? {
        ReviewState::Approved | ReviewState::None => Ok(false),
        ReviewState::Changes => Err(Error::refused(format!(
            "slot {}: its review found changes on {}",
            s.label(),
            short(&s.head_sha)
        ))),
        ReviewState::Pending if low_risk_head(db, key, s)? => Ok(true),
        ReviewState::Pending => Err(Error::refused(format!(
            "slot {}: no approving verdict on {} yet ({})",
            s.label(),
            short(&s.head_sha),
            review_label(db, key, s, gate)?
        ))),
    }
}

/// Whether the slot's head may merge before its verdict: its repository is covered by `merge.async_review.*`, it
/// deploys nothing, and what the head changes is low-risk. A head whose changes were never read is not.
pub fn low_risk_head(db: &Db, key: &str, s: &Slot) -> Result<bool, Error> {
    let (Some(pr), false) = (s.pr, deploys(db, key, &s.repo)?) else {
        return Ok(false);
    };
    let policy = AsyncReview::load(db, key)?;
    if !policy.covers(&s.repo, false) {
        return Ok(false);
    }
    Ok(head_facts(db, key, &s.repo, pr, &s.head_sha)?.is_some_and(|f| policy.low_risk(&f)))
}

/// The called slots of one base change disjoint files, so each rebases onto what the others leave and none conflicts
/// with another's. Refused naming the slot that holds the base and why this one cannot go beside it.
fn base_disjoint(db: &Db, key: &str, s: &Slot, depends: bool) -> Result<(), Error> {
    let others = slots_where(
        db,
        "workspace=?1 AND repo=lower(?2) AND base=?3 AND state='called' AND slot_no<>?4",
        &[&key, &s.repo, &s.base, &s.slot_no],
    )?;
    let Some(first) = others.first() else {
        return Ok(());
    };
    let wait = |why: String| {
        Error::refused(format!(
            "slot {} cannot be called beside {}: {why}; call it once that slot merged or was revoked",
            s.label(),
            first.label()
        ))
    };
    if depends {
        return Err(wait("its pull request names one it depends on".to_owned()));
    }
    let Some(mine) = slot_head_facts(db, key, s)? else {
        return Err(wait(format!(
            "the files {} changes are not read yet (overlord reads them on its next slots pass)",
            short(&s.head_sha)
        )));
    };
    for other in &others {
        let theirs = slot_head_facts(db, key, other)?;
        if other.pr.is_some() && theirs.is_none() {
            return Err(wait(format!(
                "the files {} changes are not read yet",
                other.label()
            )));
        }
        if let Some(shared) = shared_change(s, Some(&mine), other, theirs.as_ref()) {
            return Err(Error::refused(format!(
                "slot {} cannot be called beside {}: {}; call it once that slot merged or was revoked",
                s.label(),
                other.label(),
                shared.reason()
            )));
        }
    }
    Ok(())
}

/// What the slot's attached head changes, once overlord read it; `None` for a slot with no pull request or a head not
/// read yet.
fn slot_head_facts(db: &Db, key: &str, s: &Slot) -> Result<Option<HeadFacts>, Error> {
    match s.pr {
        Some(pr) => head_facts(db, key, &s.repo, pr, &s.head_sha),
        None => Ok(None),
    }
}

/// What two slots of one base both touch, which keeps them from running side by side.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SharedChange {
    /// A file both heads change, read off their diffs.
    File(String),
    /// A path prefix both sessions declared in `areas`, for a slot whose head's files are not known.
    Area(String),
}

impl SharedChange {
    /// The plan line's and the refusal's words: `both change src/a.rs`.
    fn reason(&self) -> String {
        match self {
            SharedChange::File(file) => format!("both change {file}"),
            SharedChange::Area(area) => format!("both say they touch {area}"),
        }
    }
}

/// Whether two slots overlap. Both heads' files read: the files alone decide, whatever areas were declared (a slot
/// declaring `crates` holds back nothing its diff does not touch). Either one unread or without a pull request: the
/// areas the sessions declared decide, as they were known before the diff.
fn shared_change(
    mine: &Slot,
    my_facts: Option<&HeadFacts>,
    theirs: &Slot,
    their_facts: Option<&HeadFacts>,
) -> Option<SharedChange> {
    match (my_facts, their_facts) {
        (Some(a), Some(b)) => a
            .files
            .iter()
            .find(|f| b.files.contains(f))
            .map(|f| SharedChange::File(f.clone())),
        _ => areas_meet(&mine.areas, &theirs.areas)
            .then(|| SharedChange::Area(shared_area(&mine.areas, &theirs.areas))),
    }
}

/// Whether two path prefixes name the same tree: one is a prefix of the other, at a `/` or whole.
fn area_meets(a: &str, b: &str) -> bool {
    let a = a.trim_end_matches('/');
    let b = b.trim_end_matches('/');
    a == b
        || a.strip_prefix(b).is_some_and(|rest| rest.starts_with('/'))
        || b.strip_prefix(a).is_some_and(|rest| rest.starts_with('/'))
}

/// Whether any prefix of `mine` meets any of `theirs`.
fn areas_meet(mine: &[String], theirs: &[String]) -> bool {
    mine.iter().any(|a| theirs.iter().any(|b| area_meets(a, b)))
}

/// Take a call back: `called` → `expired`, with the reason. What `merge revoke` does; the settle pass uses the same
/// state for a deadline that passed.
pub fn revoke(db: &Db, key: &str, slot_no: i64, reason: &str, now: f64) -> Result<Slot, Error> {
    db.tx(|_| revoke_in(db, key, slot_no, reason, now))
}

fn revoke_in(db: &Db, key: &str, slot_no: i64, reason: &str, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, slot_no)?;
    if s.state != SlotState::Called {
        return Err(Error::refused(format!(
            "slot {} is {}: only a called slot is revoked",
            s.label(),
            s.state.as_str()
        )));
    }
    let out = set_state(db, &s, SlotState::Expired, Some(reason), now)?;
    event(db, key, slot_no, now, "revoked", reason)?;
    Ok(out)
}

/// Drop `dependency` (default: every one) from a live slot's `depends`, logging `dependency-waived` with the reason: the
/// way out of a cycle, of a holder that stalled, or of a dependency its session set by mistake. Returns the slot and the
/// numbers dropped. Refused for a slot that waits for nothing, or not for that dependency.
pub fn waive(
    db: &Db,
    key: &str,
    slot_no: i64,
    dependency: Option<i64>,
    reason: &str,
    now: f64,
) -> Result<(Slot, Vec<i64>), Error> {
    db.tx(|_| {
        let s = live_or_refused(db, key, slot_no)?;
        let (dropped, kept): (Vec<i64>, Vec<i64>) = s
            .depends
            .iter()
            .partition(|d| dependency.is_none_or(|only| **d == only));
        if dropped.is_empty() {
            return Err(Error::refused(match dependency {
                Some(d) => format!("slot {} does not depend on slot #{d}", s.label()),
                None => format!("slot {} depends on no slot", s.label()),
            }));
        }
        db.conn().execute(
            "UPDATE merge_slot SET depends=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
            params![json_list(&kept), now, key, slot_no],
        )?;
        let list = dropped
            .iter()
            .map(|d| format!("#{d}"))
            .collect::<Vec<_>>()
            .join(", ");
        event(
            db,
            key,
            slot_no,
            now,
            "dependency-waived",
            &format!("{list}: {reason}"),
        )?;
        let out = slot_of_no(db, key, slot_no)?
            .ok_or_else(|| Error::internal(format!("slot #{slot_no} vanished as it was waived")))?;
        Ok((out, dropped))
    })
}

/// Renew a live call for `ttl_minutes` from now.
pub fn extend(db: &Db, key: &str, slot_no: i64, ttl_minutes: i64, now: f64) -> Result<Slot, Error> {
    db.tx(|_| extend_in(db, key, slot_no, ttl_minutes, now))
}

fn extend_in(db: &Db, key: &str, slot_no: i64, ttl_minutes: i64, now: f64) -> Result<Slot, Error> {
    let s = live_or_refused(db, key, slot_no)?;
    if !s.called_at(now) {
        return Err(Error::refused(format!(
            "slot {} holds no live call to extend",
            s.label()
        )));
    }
    let expires = now + minutes_to_seconds(ttl_minutes)?;
    db.conn().execute(
        "UPDATE merge_slot SET expires_ts=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4",
        params![expires, now, key, slot_no],
    )?;
    event(db, key, slot_no, now, "extended", &expires.to_string())?;
    Ok(Slot {
        expires_ts: Some(expires),
        updated_ts: now,
        ..s
    })
}

// ---- settling ----

/// What GitHub says of a slot's PR now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrNow<'a> {
    pub state: overlord_core::github::PrState,
    pub head: Option<&'a str>,
    /// What the checks on `head` say.
    pub ci: Option<&'a overlord_core::github::Ci>,
}

/// How a live slot settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// Merged: under its call (`called`), or by someone outside one.
    Merged {
        called: bool,
    },
    Closed,
    /// A call past its deadline.
    Expired,
    /// A slot whose PR's head moved (a push, also while it was landing): it now waits on the new head's review.
    HeadMoved {
        from: String,
        to: String,
    },
    /// A ready or landing slot whose head's checks are red: back to `preparing` until its session fixes and marks it
    /// ready again.
    CiRed {
        head: String,
        checks: Vec<overlord_core::github::CiCheck>,
    },
    /// A slot whose stored head named GitHub's head short (`725db9c`) or named no commit (`placeholder`): it now holds
    /// the full sha, its state, reviewer and review untouched, as the commit did not change.
    HeadCompleted {
        to: String,
    },
}

/// Whether a stored head that differs from GitHub's full `head` names it all the same: an abbreviation of it, or a
/// value that is no commit at all (a session once stored `placeholder`). Completing it is no move: the review stands.
fn completes_head(stored: &str, head: &str) -> bool {
    stored != head && (crate::sha::same_commit(stored, head) || !crate::sha::is_sha_abbrev(stored))
}

/// How a live slot settles on its PR's state (`None` when GitHub could not be read): merged → `merged`, closed →
/// `cancelled`, a call past `expires_ts` → `expired`, a slot whose head moved → `preparing` on the new head, a stored
/// head that names GitHub's short or not at all → completed to its full sha, a ready or called slot whose head is red
/// → `preparing`. `None` when nothing changes, or when GitHub's head is no full sha. A slot with no pull request never
/// settles. A called slot's head that the land's own branch update made is adopted before this reads it
/// ([`super::land::adopt_update`]).
pub fn settlement(s: &Slot, pr: Option<PrNow<'_>>, now: f64) -> Option<Settled> {
    if !s.state.is_live() || s.pr.is_none() {
        return None;
    }
    match pr.map(|p| p.state) {
        Some(overlord_core::github::PrState::Merged) => {
            return Some(Settled::Merged {
                called: s.state == SlotState::Called,
            });
        }
        Some(overlord_core::github::PrState::Closed) => return Some(Settled::Closed),
        Some(overlord_core::github::PrState::Open) | None => {}
    }
    if s.state == SlotState::Called && s.expires_ts.is_some_and(|e| now >= e) {
        return Some(Settled::Expired);
    }
    let pr = pr?;
    let head = pr.head.filter(|h| crate::sha::is_sha40(h))?;
    if completes_head(&s.head_sha, head) {
        return Some(Settled::HeadCompleted {
            to: head.to_owned(),
        });
    }
    if matches!(
        s.state,
        SlotState::Preparing | SlotState::Ready | SlotState::Called
    ) && head != s.head_sha
    {
        return Some(Settled::HeadMoved {
            from: s.head_sha.clone(),
            to: head.to_owned(),
        });
    }
    let ci = pr.ci.filter(|ci| ci.is_red())?;
    matches!(s.state, SlotState::Ready | SlotState::Called).then(|| Settled::CiRed {
        head: head.to_owned(),
        checks: ci.red.clone(),
    })
}

/// Record a slot's settlement, its event logged: a head that moved drops the old head's reviewer, a completed one keeps
/// it. Written only while the row is still the one `s` read (its state and `updated_ts`): false, nothing written, when a
/// call, an extension or a refresh landed since.
pub fn settle(db: &Db, key: &str, s: &Slot, settled: &Settled, now: f64) -> Result<bool, Error> {
    let ci_note = match settled {
        Settled::CiRed { head, checks } => Some(format!(
            "CI red on {}: {}",
            short(head),
            super::ci::names(checks)
        )),
        _ => None,
    };
    let (state, kind, detail) = match settled {
        Settled::Merged { called: true } => (SlotState::Merged, "merged", s.head_sha.as_str()),
        Settled::Merged { called: false } => {
            (SlotState::Merged, "merged-outside", s.head_sha.as_str())
        }
        Settled::Closed => (SlotState::Cancelled, "closed-outside", s.head_sha.as_str()),
        Settled::Expired => (SlotState::Expired, "expired", s.head_sha.as_str()),
        Settled::HeadMoved { to, .. } => (SlotState::Preparing, "head-moved", to.as_str()),
        Settled::CiRed { head, .. } => (SlotState::Preparing, "ci-red", head.as_str()),
        Settled::HeadCompleted { to } => (s.state, "head-completed", to.as_str()),
    };
    db.tx(|_| {
        let written = match settled {
            Settled::HeadMoved { to, .. } => db.conn().execute(
                "UPDATE merge_slot SET head_sha=?1, reviewer=NULL, state='preparing', updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                params![to, now, key, s.slot_no, s.state.as_str(), s.updated_ts],
            )?,
            Settled::HeadCompleted { to } => db.conn().execute(
                "UPDATE merge_slot SET head_sha=?1, updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                params![to, now, key, s.slot_no, s.state.as_str(), s.updated_ts],
            )?,
            Settled::Merged { .. } | Settled::Closed | Settled::Expired | Settled::CiRed { .. } => {
                db.conn().execute(
                    "UPDATE merge_slot SET state=?1, note=?7, phase_ts=?2, updated_ts=?2
                 WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6",
                    params![
                        state.as_str(),
                        now,
                        key,
                        s.slot_no,
                        s.state.as_str(),
                        s.updated_ts,
                        ci_note
                    ],
                )?
            }
        };
        if written == 0 {
            return Ok(false);
        }
        event(db, key, s.slot_no, now, kind, detail)?;
        match settled {
            Settled::Merged { .. } => crate::store::task_links::settle_slot_link(
                db,
                key,
                s.slot_no,
                overlord_core::github::PrState::Merged,
                now,
            )?,
            Settled::Closed => {
                crate::store::task_links::settle_slot_link(
                    db,
                    key,
                    s.slot_no,
                    overlord_core::github::PrState::Closed,
                    now,
                )?;
                super::train::dissolve_in(db, key, s, "its pull request was closed", now)?;
            }
            _ => {}
        }
        Ok(true)
    })
}

// ---- the plan ----

/// Why a live slot is not in the plan, or is waiting for its turn: what the orchestrator and the board read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub slot_no: i64,
    pub label: String,
    pub repo: String,
    pub base: String,
    pub slug: String,
    pub session: String,
    pub state: String,
    pub pr: Option<i64>,
    pub areas: Vec<String>,
    pub size: String,
    pub eta_minutes: Option<i64>,
    pub depends: Vec<i64>,
    /// Its turn in the order of its repository and base; `None` when it is not in the order at all.
    pub position: Option<usize>,
    /// One line on what it waits for, or why it is not callable.
    pub waiting: String,
}

/// Everything a plan read needs, once: the live slots with their drives, `merge.auto-merge` and the calls in flight.
#[derive(Debug)]
pub struct Plan {
    pub places: Vec<Place>,
    /// The slots that can be called now, in the order to call them.
    pub callable: Vec<i64>,
}

/// The workspace's plan: every live slot (`ordered` … `expired`), per repository and base, in the order the orchestrator should call
/// them. Called slots come first by call time; then ready, small before large, then oldest; a ready slot that shares a
/// change ([`shared_change`]: a file both heads change once both were read, else a declared area) with an already placed
/// ready or called slot of its base is deferred behind it (and noted as such); preparing and ordered slots follow, so
/// the board shows where work in flight will land. Overlap only orders slots that hold a pull request: a
/// slot with none (`ordered`) never holds a ready one back, whatever areas it declared. Out of the order, each with its
/// reason: `merge.auto-merge` being `no`, a dependency its session named that is not merged or cancelled (a cycle is said so, and
/// `merge waive` is the way out), and a slot riding a merge train.
pub fn plan(db: &Db, key: &str, now: f64) -> Result<Plan, Error> {
    let slots = live_slots(db, key)?;
    let states: BTreeMap<i64, SlotState> = slots.iter().map(|s| (s.slot_no, s.state)).collect();
    let depends_of: BTreeMap<i64, Vec<i64>> = slots
        .iter()
        .map(|s| (s.slot_no, s.depends.clone()))
        .collect();
    let mode = auto_merge(db, key)?;
    let mut queues: BTreeMap<(String, String), Vec<Slot>> = BTreeMap::new();
    let mut out_of_order: Vec<Place> = Vec::new();
    for s in slots {
        let mut place = base_place(&s);
        if mode == AutoMerge::No {
            place.waiting = format!(
                "merge.auto-merge is no: the user sets it to yes or ask ({})",
                deploy_effect(db, key, &s)?
            );
            out_of_order.push(place);
            continue;
        }
        if super::train::carrying_slot(db, key, s.slot_no)?.is_some() {
            place.waiting = String::from("rides a merge train: the train's own slot is called");
            out_of_order.push(place);
            continue;
        }
        // The plan reads live slots only: a dependency among them has not merged, one absent merged or was cancelled.
        let mut unmet = None;
        for dep in s.depends.iter().filter(|d| states.contains_key(d)) {
            if !train_lands_together(db, key, s.slot_no, *dep)? {
                unmet = Some(*dep);
                break;
            }
        }
        if let Some(unmet) = unmet {
            let held = states.get(&unmet).map_or("live", |st| st.as_str());
            place.waiting = if depends_loop(&depends_of, s.slot_no) {
                format!(
                    "must land after slot #{unmet} ({held}), which has not merged: its dependencies loop back to this \
                     slot, so none can move until the orchestrator drops one (`merge waive`)"
                )
            } else {
                format!(
                    "must land after slot #{unmet} ({held}), which has not merged: its session named it in depends"
                )
            };
            out_of_order.push(place);
            continue;
        }
        queues
            .entry((s.repo.clone(), s.base.clone()))
            .or_default()
            .push(s);
    }
    let mut places = Vec::new();
    let mut callable = Vec::new();
    for (_, mut queue) in queues {
        queue.sort_by(|a, b| {
            order_rank(a)
                .cmp(&order_rank(b))
                .then_with(|| {
                    // A call in flight is not reordered: called slots keep the order they were called in.
                    if a.state == SlotState::Called && b.state == SlotState::Called {
                        a.called_ts
                            .unwrap_or(0.0)
                            .total_cmp(&b.called_ts.unwrap_or(0.0))
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| a.size.rank().cmp(&b.size.rank()))
                .then_with(|| a.ordered_ts.total_cmp(&b.ordered_ts))
                .then_with(|| a.slot_no.cmp(&b.slot_no))
        });
        // The slots that can never hold one back: no pull request, whatever they say they touch.
        let unattached: Vec<(String, Vec<String>)> = queue
            .iter()
            .filter(|o| o.pr.is_none())
            .map(|o| (o.label(), o.areas.clone()))
            .collect();
        let mut ahead: Vec<(Slot, Option<HeadFacts>)> = Vec::new();
        for s in queue {
            let facts = slot_head_facts(db, key, &s)?;
            // A ready slot waits behind the first ready or called slot ahead of it it shares a change with; sharing
            // none, it is callable beside a call in flight, as `call` checks the same.
            let blocker = ahead
                .iter()
                .filter(|(p, _)| matches!(p.state, SlotState::Ready | SlotState::Called))
                .find_map(|(p, p_facts)| {
                    shared_change(p, p_facts.as_ref(), &s, facts.as_ref()).map(|shared| (p, shared))
                });
            let waiting = match (s.state, blocker) {
                (SlotState::Ordered, _) => String::from("no pull request attached yet"),
                (SlotState::Preparing, _) => {
                    match super::migration_steps::logged_collision(db, &s)? {
                        Some(c) => format!(
                            "its migration steps collide with {}: {}: its session renumbers them",
                            s.base,
                            c.text(&s.base)
                        ),
                        None => match review_held_by(db, key, &s)? {
                            Some(held) => match held.since {
                                Some(at) => format!(
                                    "attached: its gate runs, review held by {} for {} min",
                                    held.reviewer,
                                    minutes((now - at).max(0.0))
                                ),
                                None => format!(
                                    "attached: its gate runs, review queued behind {}'s current review",
                                    held.reviewer
                                ),
                            },
                            None => match review_waiting_minutes(db, key, &s, now)? {
                                Some(waited) if waited >= 1 => {
                                    format!("attached: its gate runs, review waiting {waited} min")
                                }
                                _ => String::from("attached: its gate and review run"),
                            },
                        },
                    }
                }
                (SlotState::Expired, _) => {
                    String::from("its call ran out: its session marks it ready again to requeue it")
                }
                (SlotState::Called, _) => String::from("called"),
                (SlotState::Ready, Some((earlier, shared))) => {
                    format!("after slot {}: {}", earlier.label(), shared.reason())
                }
                (SlotState::Ready, None) => {
                    callable.push(s.slot_no);
                    let line = match unattached
                        .iter()
                        .find(|(_, areas)| areas_meet(areas, &s.areas))
                    {
                        Some((label, areas)) => format!(
                            "ready to call: slot {label} says it touches {} too but holds no pull request yet, so \
                             it never holds this one back",
                            shared_area(areas, &s.areas)
                        ),
                        None => String::from("ready to call"),
                    };
                    if mode == AutoMerge::Ask && !approved(db, key, &s)? {
                        format!(
                            "ready; merge.auto-merge is ask: the orchestrator asks the user first ({})",
                            deploy_effect(db, key, &s)?
                        )
                    } else {
                        line
                    }
                }
                (SlotState::Merged | SlotState::Cancelled, _) => String::new(),
            };
            let place = Place {
                position: Some(ahead.len() + 1),
                waiting,
                ..base_place(&s)
            };
            ahead.push((s, facts));
            places.push(place);
        }
    }
    places.extend(out_of_order);
    // One queue across repositories and bases, by turn; the slots out of the order last, by number.
    places.sort_by(|a, b| {
        a.position
            .is_none()
            .cmp(&b.position.is_none())
            .then_with(|| a.position.cmp(&b.position))
            .then_with(|| a.repo.cmp(&b.repo))
            .then_with(|| a.slot_no.cmp(&b.slot_no))
    });
    Ok(Plan { places, callable })
}

/// Whole minutes the slot's head has waited for a pool reviewer, while its request is `waiting`.
fn review_waiting_minutes(db: &Db, key: &str, s: &Slot, now: f64) -> Result<Option<i64>, Error> {
    match s.pr {
        Some(pr) => {
            crate::reviewer::requests::waiting_for_reviewer(db, key, &s.repo, pr, &s.head_sha, now)
        }
        None => Ok(None),
    }
}

/// Whether the live slots' `depends` lead from `start` back to `start`.
fn depends_loop(depends: &BTreeMap<i64, Vec<i64>>, start: i64) -> bool {
    let mut seen = vec![start];
    let mut todo = depends.get(&start).cloned().unwrap_or_default();
    while let Some(next) = todo.pop() {
        if next == start {
            return true;
        }
        if seen.contains(&next) {
            continue;
        }
        seen.push(next);
        todo.extend(depends.get(&next).into_iter().flatten().copied());
    }
    false
}

/// The reviewer holding the slot's head for review and since when, while a request is assigned.
fn review_held_by(
    db: &Db,
    key: &str,
    s: &Slot,
) -> Result<Option<crate::reviewer::requests::HeldReview>, Error> {
    match s.pr {
        Some(pr) => crate::reviewer::requests::held_review(db, key, &s.repo, pr, &s.head_sha),
        None => Ok(None),
    }
}

/// Where a slot reads in its queue's order: called first, then ready, preparing, ordered, and an expired call last.
const fn order_rank(s: &Slot) -> i64 {
    match s.state {
        SlotState::Called => 0,
        SlotState::Ready => 1,
        SlotState::Preparing => 2,
        SlotState::Ordered => 3,
        _ => 4,
    }
}

fn base_place(s: &Slot) -> Place {
    Place {
        slot_no: s.slot_no,
        label: s.label(),
        repo: s.repo.clone(),
        base: s.base.clone(),
        slug: s.slug.clone(),
        session: s.session.clone(),
        state: s.state.as_str().to_owned(),
        pr: s.pr,
        areas: s.areas.clone(),
        size: s.size.as_str().to_owned(),
        eta_minutes: s.eta_minutes,
        depends: s.depends.clone(),
        position: None,
        waiting: String::new(),
    }
}

/// The prefix two lists of areas share, for a plan line: `crates/overlord`.
fn shared_area(mine: &[String], theirs: &[String]) -> String {
    mine.iter()
        .find(|a| theirs.iter().any(|b| area_meets(a, b)))
        .cloned()
        .unwrap_or_default()
}

// ---- views ----

/// The reason a ready or called slot was marked ready over its CI, until its head moves or goes red again.
fn standing_ci_override(db: &Db, s: &Slot) -> Result<Option<String>, Error> {
    if !matches!(s.state, SlotState::Ready | SlotState::Called) {
        return Ok(None);
    }
    let last: Option<(String, String)> = db
        .conn()
        .query_row(
            "SELECT kind, detail FROM merge_event WHERE workspace=?1 AND slot_no=?2
               AND kind IN ('ci-override','head-moved','ci-red') ORDER BY id DESC LIMIT 1",
            params![s.workspace, s.slot_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(last
        .filter(|(kind, _)| kind == "ci-override")
        .map(|(_, reason)| reason))
}

/// The checks of the slot's own head that failed at the slot pass's last read, `rust, web`.
fn red_checks_text(db: &Db, s: &Slot) -> Result<Option<String>, Error> {
    let Some(ci) = super::ci::slot_ci(db, &s.workspace, s.slot_no)? else {
        return Ok(None);
    };
    let red = ci.red_on(&s.head_sha);
    Ok((!red.is_empty()).then(|| super::ci::names(&red)))
}

/// A slot as `merge status --json` and the CLI's answers show it.
pub fn slot_json(db: &Db, s: &Slot, now: f64) -> Result<Value, Error> {
    let gate = review_gate(db, &s.workspace, &s.repo)?;
    let train = super::train::carrying_slot(db, &s.workspace, s.slot_no)?;
    let files =
        s.pr.map(|pr| head_facts(db, &s.workspace, &s.repo, pr, &s.head_sha))
            .transpose()?
            .flatten()
            .map(|f| f.files);
    Ok(json!({
        "slot": s.slot_no,
        "label": s.label(),
        "repo": s.repo,
        "pr": s.pr,
        "base": s.base,
        "default_base": s.default_base,
        "off_default": s.off_default(),
        "slug": s.slug,
        "id": ticket_id_of(db, &s.workspace, &s.slug)?,
        "session": s.session,
        "head": s.head_sha,
        "state": s.state.as_str(),
        "areas": s.areas,
        "size": s.size.as_str(),
        "eta_minutes": s.eta_minutes,
        "depends": s.depends,
        "ordered_ts": s.ordered_ts,
        "called_ts": s.called_ts,
        "expires_ts": s.expires_ts,
        "age_seconds": (now - s.ordered_ts).max(0.0).round(),
        "review": review_label(db, &s.workspace, s, gate)?,
        "reviewer": s.reviewer,
        "note": s.note,
        "files": files,
        "low_risk": low_risk_head(db, &s.workspace, s)?,
        "async_review": s.async_review,
        "ci_red": red_checks_text(db, s)?,
        "migrations": super::migration_steps::logged_collision(db, s)?.map(|c| c.text(&s.base)),
        "ci_override": standing_ci_override(db, s)?,
        "carries": match s.pr {
            Some(pr) => super::train::carried_prs(db, &s.workspace, &s.repo, pr)?,
            None => Vec::new(),
        },
        "carried_by": train.as_ref().and_then(|r| r.train_pr),
        "train": train.as_ref().map(|r| r.id),
        "train_state": train.as_ref().map(|r| r.state.as_str()),
        "train_driver": train.as_ref().map(|r| r.driver.as_str()),
    }))
}

#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "whole minutes for a line a session reads"
)]
pub fn minutes(seconds: f64) -> i64 {
    (seconds / 60.0).round() as i64
}

/// One line per slot: `#452 owner/repo#n ready 12m · review: approved (abc1234) · Ann`.
pub fn slot_line(db: &Db, s: &Slot, now: f64) -> Result<String, Error> {
    let gate = review_gate(db, &s.workspace, &s.repo)?;
    let expires = match (s.state, s.expires_ts) {
        (SlotState::Called, Some(e)) => format!(" · expires in {}m", minutes(e - now).max(0)),
        _ => String::new(),
    };
    let session = if s.session.is_empty() {
        "nobody"
    } else {
        &s.session
    };
    let note = s
        .note
        .as_deref()
        .map_or_else(String::new, |n| format!(" · {n}"));
    let note = match (red_checks_text(db, s)?, standing_ci_override(db, s)?) {
        (Some(red), _) if !note.contains("CI red") => format!("{note} · CI red: {red}"),
        (_, Some(reason)) => format!("{note} · CI override: {reason}"),
        _ => note,
    };
    let note = match super::migration_steps::logged_collision(db, s)? {
        Some(c) => format!("{note} · migration steps collide: {}", c.text(&s.base)),
        None => note,
    };
    let first = if s.state == SlotState::Ready && low_risk_head(db, &s.workspace, s)? {
        " · low-risk: may merge before its review"
    } else if s.async_review {
        " · called before its review"
    } else {
        ""
    };
    let carried = match s.pr {
        Some(pr) => super::train::carried_prs(db, &s.workspace, &s.repo, pr)?,
        None => Vec::new(),
    };
    let train = if !carried.is_empty() {
        format!(" · train carrying {}", super::train::pr_list(&carried))
    } else if let Some(by) = super::train::carrying_slot(db, &s.workspace, s.slot_no)? {
        match by.train_pr {
            Some(pr) => format!(" · carried by #{pr}"),
            None => format!(
                " · in merge train (assembling) by {}, id {}",
                by.driver, by.id
            ),
        }
    } else {
        String::new()
    };
    Ok(format!(
        "{} {} {}m{expires} · review: {}{first}{train} · {session} · {}{note}",
        s.label(),
        s.name(),
        minutes(now - s.ordered_ts).max(0),
        review_label(db, &s.workspace, s, gate)?,
        ticket_label(db, &s.workspace, &s.slug)?
    ))
}

// ---- notices ----

fn lock(db: &std::sync::Mutex<Db>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Tell the workspace's orchestrator `body` about slot `s` as `[merge] #452 owner/repo#n`, from `sender` (overlord when
/// none). When it cannot be told (none runs, or its agent refuses the notice), the main session hears
/// `[overlord-merge] #452 needs you` from overlord instead. True when the orchestrator was told.
pub async fn tell_orchestrator(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    s: &Slot,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    tell_orchestrator_on(db, notify, &s.workspace, &s.subject(), sender, body).await
}

/// [`tell_orchestrator`] in workspace `key` under a `subject` of its own: `[merge] <subject>`, and the main session's
/// `[overlord-merge] <subject> needs you` when the orchestrator cannot be told.
pub async fn tell_orchestrator_on(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    key: &str,
    subject: &str,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let orchestrator = orchestrator_name(&lock(db), key)?;
    let why = match orchestrator.as_deref() {
        Some(o) => {
            let notice = Notice {
                tag: "merge",
                subject,
                from: sender.unwrap_or(OVERLORD),
                body,
            };
            match tell(notify, o, &notice).await {
                Ok(()) => return Ok(true),
                Err(e) => e.message().to_owned(),
            }
        }
        None => "none runs".to_owned(),
    };
    let who = orchestrator.as_deref().unwrap_or("No orchestrator");
    let needs = format!(
        "{who} could not be told ({why}): overlord starts or restarts it on its next pass. Check `status` once; once it \
         runs, message it these facts; still none, pin a note for the user (`level: \"HIGH\"`). Never call it \
         yourself.\n\n{body}"
    );
    tell_main(
        notify,
        db,
        key,
        &Notice {
            tag: "overlord-merge",
            subject: &format!("{subject} needs you"),
            from: OVERLORD,
            body: &needs,
        },
    )
    .await?;
    Ok(false)
}

/// Tell the orchestrator, from `sender`, each slot that followed its ticket to a new session ([`move_live_slots`]): a
/// called one's call was revoked, so it calls it again once the new session marks it ready.
pub async fn tell_slots_moved(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    moved: &[MovedSlot],
    sender: Option<&str>,
) {
    for MovedSlot { from, slot, trains } in moved {
        let to = &slot.session;
        let from = if from.is_empty() { "nobody" } else { from };
        let driven = if trains.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = trains.iter().map(i64::to_string).collect();
            format!(" {to} now drives merge train {} too.", ids.join(", "))
        };
        let body = format!(
            "Slot {} of `{}` moved from {from} to {to} with its ticket: {to} now updates it and marks it ready.{driven}",
            slot.label(),
            slot.slug,
        );
        if let Err(e) = tell_orchestrator(db, notify, slot, sender, &body).await {
            tracing::info!(
                "merge {}: slot {} moved: orchestrator not told: {}",
                slot.workspace,
                slot.label(),
                e.message()
            );
        }
    }
}

/// Tell each moved slot's new session that the slot is now its own, and its old session that it no longer is
/// ([`move_live_slots`]): what `subject assign` sends, whose old session goes on running. A session no live row holds
/// is told nothing ([`tell_holder`]).
pub async fn tell_moved_holders(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    moved: &[MovedSlot],
) {
    for MovedSlot { from, slot, trains } in moved {
        let to = &slot.session;
        let ids: Vec<String> = trains.iter().map(i64::to_string).collect();
        let (yours, theirs) = if ids.is_empty() {
            (String::new(), String::new())
        } else {
            (
                format!(" You now drive merge train {} too.", ids.join(", ")),
                format!(" {to} now drives merge train {} too.", ids.join(", ")),
            )
        };
        let shown_from = if from.is_empty() { "nobody" } else { from };
        let new = format!(
            "Slot {} of `{}` is yours now: it came from {shown_from} with its ticket. You update it and mark it ready; \
             overlord lands it once it is called.{yours}",
            slot.label(),
            slot.slug,
        );
        let old = format!(
            "Slot {} of `{}` moved to {to} with its ticket: {to} now updates it and marks it ready, not you.{theirs}",
            slot.label(),
            slot.slug,
        );
        let left = Slot {
            session: from.clone(),
            ..slot.clone()
        };
        for (holder, body) in [(slot, new), (&left, old)] {
            if let Err(e) = tell_worker(db, notify, holder, None, &body).await {
                tracing::info!(
                    "merge {}: slot {} moved: {} not told: {}",
                    holder.workspace,
                    holder.label(),
                    holder.session,
                    e.message()
                );
            }
        }
    }
}

/// Tell each merge train a main session's rename ended ([`super::train::end_trains_shadowed_in`]) to the session of
/// every slot it carried, ready again on its own head, and to the orchestrator.
pub async fn tell_trains_ended_by_rename(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    key: &str,
    main: &str,
    ended: &[(super::train::Train, Vec<Slot>)],
) {
    for (train, carried) in ended {
        for s in carried {
            let body = format!(
                "Slot {} (`{}`) was carried by the merge train `{}`, which ended: {} became the main session {main}, \
                 who already declares a train on {} {}.\n\nIt is ready again on its own head and merges on its own call.",
                s.label(),
                s.name(),
                train.name(),
                train.driver,
                train.repo,
                train.base,
            );
            if let Err(e) = tell_worker(db, notify, s, None, &body).await {
                tracing::info!(
                    "merge {key}: train {} ended by the main rename: {} not told: {}",
                    train.id,
                    s.session,
                    e.message()
                );
            }
        }
        let back = if carried.is_empty() {
            "It carried no slot.".to_owned()
        } else {
            let labels: Vec<String> = carried.iter().map(Slot::label).collect();
            format!(
                "Back in the queue on their own heads: {}.",
                labels.join(", ")
            )
        };
        let body = format!(
            "The main session {old} is now {main}, who already declares a merge train on {repo} {base}: {old}'s train {id} \
             there could not follow the name, so it ended. {back}",
            old = train.driver,
            repo = train.repo,
            base = train.base,
            id = train.id,
        );
        let subject = format!("merge train {}", train.name());
        if let Err(e) = tell_orchestrator_on(db, notify, key, &subject, None, &body).await {
            tracing::info!(
                "merge {key}: train {} ended by the main rename: orchestrator not told: {}",
                train.id,
                e.message()
            );
        }
    }
}

/// Tell the slot's session `body` about it as `[<slug>] merge slot: #452 owner/repo#n`, from `sender` (overlord when
/// none): [`tell_holder`]. True when told.
pub async fn tell_worker(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    s: &Slot,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let subject = format!("merge slot: {}", s.subject());
    tell_holder(db, notify, s, &subject, sender, body).await
}

/// Tell the slot's session `body` as `[<slug>] <subject>`, from `sender` (overlord when none). A slot with no session,
/// or whose session is retired or gone, is told nothing (logged): no session acts on it. True when told.
pub async fn tell_holder(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    s: &Slot,
    subject: &str,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let live = !s.session.is_empty()
        && read_session(&lock(db), &s.workspace, &s.session)?
            .is_some_and(|r| r.retired_ts.is_none() && r.gone_ts.is_none());
    if !live {
        tracing::info!(
            "merge {}: slot {}: {} not told, no live session holds it: [{}] {subject}",
            s.workspace,
            s.label(),
            s.session,
            s.slug
        );
        return Ok(false);
    }
    let notice = Notice {
        tag: &s.slug,
        subject,
        from: sender.unwrap_or(OVERLORD),
        body,
    };
    tell(notify, &s.session, &notice).await?;
    Ok(true)
}

/// How a slot's session reaches `orchestrator` by message.
pub fn message_orchestrator(orchestrator: Option<&str>) -> String {
    orchestrator.map_or_else(
        || "message the orchestrator (`write` to its `agent://<pid>`)".to_owned(),
        |o| format!("message the orchestrator {o} (`write` to its `agent://<pid>`)"),
    )
}
