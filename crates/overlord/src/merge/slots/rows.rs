//! The slot row ([`Slot`], its state and size), the queries that read slots, and the slot event log (`merge_event`).

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};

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
    /// The orchestrator called it: overlord lands it ([`crate::merge::land`]) until its deadline.
    Called,
    Merged,
    /// A land whose deadline passed, or a revoked call: `ready` again once its session refreshes it.
    Expired,
    Cancelled,
}

impl SlotState {
    pub const ALL: [SlotState; 7] = [
        SlotState::Ordered,
        SlotState::Preparing,
        SlotState::Ready,
        SlotState::Called,
        SlotState::Merged,
        SlotState::Expired,
        SlotState::Cancelled,
    ];

    /// The live states as an SQL list, for `state IN {LIVE_SQL}`: the states [`SlotState::is_live`] accepts.
    pub const LIVE_SQL: &'static str = "('ordered','preparing','ready','called','expired')";

    /// The live states a pull request is attached in (all but `ordered`), as an SQL list.
    pub const LIVE_ATTACHED_SQL: &'static str = "('preparing','ready','called','expired')";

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

    /// `states` as an SQL list for `state IN {..}`, in the order given.
    pub fn sql_list(states: &[SlotState]) -> String {
        format!(
            "({})",
            states
                .iter()
                .map(|s| format!("'{}'", s.as_str()))
                .collect::<Vec<_>>()
                .join(",")
        )
    }

    fn parse(text: &str) -> Option<SlotState> {
        SlotState::ALL.into_iter().find(|s| s.as_str() == text)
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
    pub(super) const fn rank(self) -> i64 {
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
    /// The session that ordered it, fixes what comes back and holds it back; '' for a slot nobody held when the merge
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
    /// The minutes its call or last extension named; `None` for a slot never called since the column exists.
    pub call_ttl_minutes: Option<i64>,
    pub ordered_ts: f64,
    pub updated_ts: f64,
    /// Called while its review was still pending, on a head the low-risk rule lets merge first: its verdict follows
    /// the merge (`crate::merge::followup`).
    pub async_review: bool,
    /// When the verdict that followed such a merge was acted on.
    pub async_settled_ts: Option<f64>,
    /// The repository's default branch as GitHub said at the order; empty for a slot ordered before it was recorded.
    pub default_base: String,
    /// Why its session holds it back (`merge update --hold`): a held slot is never marked ready, by overlordd
    /// ([`crate::merge::auto_ready`]) or by `ready`, until `--release`. `None` when not held.
    pub hold: Option<String>,
}

/// `#452`: slot `slot_no`'s order id, as every mail, line and the board show it.
pub fn slot_label(slot_no: i64) -> String {
    format!("#{slot_no}")
}

/// `owner/repo#n`: a slot's pull request, or `owner/repo (ordered)` while it has none.
pub fn slot_name(repo: &str, pr: Option<i64>) -> String {
    match pr {
        Some(pr) => format!("{repo}#{pr}"),
        None => format!("{repo} (ordered)"),
    }
}

impl Slot {
    /// [`slot_label`].
    pub fn label(&self) -> String {
        slot_label(self.slot_no)
    }

    /// [`slot_name`].
    pub fn name(&self) -> String {
        slot_name(&self.repo, self.pr)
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
                       depends, note, reviewer, called_ts, expires_ts, ordered_ts, updated_ts, \
                       async_review, async_settled_ts, default_base, call_ttl_minutes, hold_reason";

pub(super) fn json_list<T: Serialize>(items: &[T]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".to_owned())
}

fn list_of<T: serde::de::DeserializeOwned>(text: &str) -> Vec<T> {
    serde_json::from_str(text).unwrap_or_default()
}

/// A column of `slot_row`'s row whose text names no known value.
fn unknown_value(r: &Row<'_>, column: &str, text: &str) -> rusqlite::Error {
    let index = r.as_ref().column_index(column).unwrap_or_default();
    rusqlite::Error::FromSqlConversionFailure(
        index,
        rusqlite::types::Type::Text,
        format!("unknown merge_slot.{column}: {text}").into(),
    )
}

/// One `merge_slot` row as [`COLUMNS`] selects it, read by column name.
fn slot_row(r: &Row<'_>) -> rusqlite::Result<Slot> {
    let state: String = r.get("state")?;
    let state = SlotState::parse(&state).ok_or_else(|| unknown_value(r, "state", &state))?;
    let size: String = r.get("size")?;
    let size = Size::parse(&size).ok_or_else(|| unknown_value(r, "size", &size))?;
    let areas: String = r.get("areas")?;
    let depends: String = r.get("depends")?;
    Ok(Slot {
        workspace: r.get("workspace")?,
        slot_no: r.get("slot_no")?,
        repo: r.get("repo")?,
        base: r.get("base")?,
        slug: r.get("slug")?,
        session: r.get("session")?,
        pr: r.get("pr")?,
        head_sha: r.get("head_sha")?,
        state,
        areas: list_of(&areas),
        size,
        eta_minutes: r.get("eta_minutes")?,
        depends: list_of(&depends),
        note: r.get("note")?,
        reviewer: r.get("reviewer")?,
        called_ts: r.get("called_ts")?,
        expires_ts: r.get("expires_ts")?,
        call_ttl_minutes: r.get("call_ttl_minutes")?,
        ordered_ts: r.get("ordered_ts")?,
        updated_ts: r.get("updated_ts")?,
        async_review: r.get("async_review")?,
        async_settled_ts: r.get("async_settled_ts")?,
        default_base: r.get("default_base")?,
        hold: r.get("hold_reason")?,
    })
}

pub(super) fn slots_where(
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
                 WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND state IN {}
                 ORDER BY slot_no LIMIT 1",
                SlotState::LIVE_ATTACHED_SQL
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
        &format!("workspace=?1 AND state IN {}", SlotState::LIVE_SQL),
        &[&key],
    )
}

/// The event a live slot logs when its work ticket goes to another session; its detail is `from <old> to <new>`.
pub const HOLDER_MOVED: &str = "holder-moved";

/// Move the live slots held by session `from` of `key` to the name `to`: a session renamed in place keeps its queue; a
/// settled slot keeps who held it. On a connection, inside the caller's transaction.
pub fn rename_live_slots_session(
    conn: &rusqlite::Connection,
    key: &str,
    from: &str,
    to: &str,
    now: f64,
) -> rusqlite::Result<usize> {
    conn.execute(
        &format!(
            "UPDATE merge_slot SET session=?1, updated_ts=?4 WHERE workspace=?2 AND session=?3 AND state IN {}",
            SlotState::LIVE_SQL
        ),
        params![to, key, from, now],
    )
}

/// The workspace's slots merged ahead of their review whose verdict is not yet acted on.
pub fn async_pending_slots(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    slots_where(
        db,
        "workspace=?1 AND state=?2 AND async_review=1 AND async_settled_ts IS NULL",
        &[&key, &SlotState::Merged.as_str()],
    )
}

/// The late verdict of a slot merged ahead of its review was acted on: `kind` is its event.
pub fn mark_async_settled(
    db: &Db,
    key: &str,
    slot: &Slot,
    kind: &str,
    detail: &str,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET async_settled_ts=?1 WHERE workspace=?2 AND slot_no=?3",
        params![now, key, slot.slot_no],
    )?;
    event(db, key, slot.slot_no, now, kind, detail)
}

/// The `merge_event.kind`s: the slot writers log them under these names, and their readers match the same names.
pub mod event_kind {
    /// The slot's land merged its pull request.
    pub const MERGED: &str = "merged";
    /// Its pull request merged on GitHub outside a land.
    pub const MERGED_OUTSIDE: &str = "merged-outside";
    /// The train that carried it merged.
    pub const MERGED_IN_TRAIN: &str = "merged-in-train";
    /// Its pull request was closed on GitHub: the slot is cancelled.
    pub const CLOSED_OUTSIDE: &str = "closed-outside";
    /// Its session cancelled it.
    pub const CANCELLED: &str = "cancelled";
    /// Its order: the first event of a slot.
    pub const ORDERED: &str = "ordered";
    /// Its pull request was attached.
    pub const ATTACHED: &str = "attached";
    /// Its review was asked.
    pub const REVIEW_ASKED: &str = "review-asked";
    /// Its review approved the attached head.
    pub const GRANTED: &str = "granted";
    /// The orchestrator called it.
    pub const CALLED: &str = "called";
    /// It was called while its review was still pending (logged beside [`CALLED`]).
    pub const CALLED_BEFORE_REVIEW: &str = "called-before-review";
    /// The user approved a call of its head under `merge.auto-merge: ask`; the detail is the head approved.
    pub const APPROVED: &str = "approved";
    /// Its head moved: it went back to `preparing`.
    pub const HEAD_MOVED: &str = "head-moved";
    /// Its abbreviated head was completed to the full sha.
    pub const HEAD_COMPLETED: &str = "head-completed";
    /// Its session marked it ready over a red check or a head no check ran on, with a reason.
    pub const CI_OVERRIDE: &str = "ci-override";
    /// It was marked ready on a head no check ran on, its repository running no CI (`ready_gate::NO_CI`).
    pub const NO_CI: &str = "no-ci";
    /// Its gate was green on the attached head: callable.
    pub const READY: &str = "ready";
    /// overlordd marked it ready itself (logged beside [`READY`]): its gate passed and its head was approved while its
    /// session did nothing ([`crate::merge::auto_ready`]); the detail is the head.
    pub const READY_AUTO: &str = "ready-auto";
    /// Its session held it back (`merge update --hold`); the detail is the reason.
    pub const HELD: &str = "held";
    /// Its session released its hold (`merge update --release`).
    pub const RELEASED: &str = "released";
    /// The orchestrator took its call back.
    pub const REVOKED: &str = "revoked";
    /// Its call was extended.
    pub const EXTENDED: &str = "extended";
    /// The train carrying it carries a new head of its pull request.
    pub const CARRIED_HEAD: &str = "carried-head";
    /// The train carrying it ended.
    pub const TRAIN_ENDED: &str = "train-ended";

    /// The kinds that say the slot's pull request merged: [`merged_kinds_sql!`](super::merged_kinds_sql) as a list.
    pub const MERGED_KINDS: [&str; 3] = [MERGED, MERGED_OUTSIDE, MERGED_IN_TRAIN];
}

/// [`event_kind::MERGED_KINDS`] as an SQL list, for `kind IN merged_kinds_sql!()`. A macro so queries can splice it
/// with `concat!`.
macro_rules! merged_kinds_sql {
    () => {
        "('merged','merged-outside','merged-in-train')"
    };
}
pub(crate) use merged_kinds_sql;

/// Record that slot `slot_no` was marked ready on its current head over `checks` (their names): those, and only those,
/// no longer hold that head back (`merge::ci::slot_ci` reads them).
pub fn set_ci_override(db: &Db, key: &str, slot_no: i64, checks: &[String]) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET ci_override_head=head_sha, ci_override_checks=?1 WHERE workspace=?2 AND slot_no=?3",
        params![serde_json::to_string(checks).map_err(Error::internal)?, key, slot_no],
    )?;
    Ok(())
}

/// The kinds that settle the slot's pull request on GitHub as an SQL list, for `kind IN {SETTLED_KINDS_SQL}`:
/// [`event_kind::MERGED_KINDS`] and [`event_kind::CLOSED_OUTSIDE`].
pub const SETTLED_KINDS_SQL: &str =
    "('merged','merged-outside','merged-in-train','closed-outside')";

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
    // A merge, a push, a call, a close, a ready: each moves what the `prs`, `reviewers`, `orchestrator` and
    // `tickets` passes compute, so they run now instead of at the round's own wait. The event a round writes
    // while it runs is dropped there, not here (`daemon::events::publish`).
    crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::SlotMoved);
    Ok(())
}

/// When the newest event `kind` with `detail` was logged on slot `slot_no` at or after `since`; `None` when none was.
pub fn event_since(
    db: &Db,
    key: &str,
    slot_no: i64,
    kind: &str,
    detail: Option<&str>,
    since: f64,
) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts>=?4
               AND (?5 IS NULL OR detail=?5)",
            params![key, slot_no, kind, since, detail],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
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
