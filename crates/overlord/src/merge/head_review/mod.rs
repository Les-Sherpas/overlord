//! overlordd reviews every head of an attached slot itself. Each round of the slots pass ([`super::pass`]) runs
//! [`ensure_head_review`] on every live slot with its pull request attached, not riding a train, `preparing` or
//! `expired`: a reconciliation, never a push hook, so a head stored by any path (GitHub's read, `merge update --head`,
//! an attach, a renumber) is seen within a round. It keeps one `merge_head_reviews` row per head (its sha):
//!
//! - first seen, `waiting` until [`DEBOUNCE_SECONDS`] passed, so a burst of pushes reviews only its last head; a newer
//!   head supersedes the rows of every older one (`superseded`), a running review included, whose job then kills its
//!   omp;
//! - a self-review already recorded on the head (by hand, `merge_review`) makes it `covered`; an earlier head of the
//!   pull request with the same patch id (`merge_head_facts`) reviewed clean carries its review (`carried`): a rebase
//!   that changed nothing the pull request changes is not reviewed again;
//! - a head changing more than [`MAX_LINES`] lines is `skipped`, its holder and the orchestrator told once: it needs a
//!   review recorded by hand;
//! - due, it becomes a `merge.review` job on the persisted queue (`queued`, the same transaction), which a consumer of
//!   its own runs ([`job`], at most [`CONSUMERS`] at once): omp's reviewer, headless and read-only, on a checkout of
//!   that exact sha ([`omp_reviewer`]). Its verdict is recorded through [`record_self_review`] as session `overlord`
//!   (`done`), so [`super::auto_ready`] and the ready gate read it as they read a session's;
//! - a job that keeps failing goes to `jobs_dead` after the queue's deliveries, and the row `failed`, its holder and
//!   the orchestrator told once.
//!
//! Red heads are reviewed too, in parallel with CI. A session's own `merge_review` is optional: it dismisses findings
//! (a newer record on the head wins) and is the fallback for a skipped or failed review.

pub mod job;
pub mod omp_reviewer;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde_json::{Map, Value};

use super::ci::slot_ci;
use super::facts::head_facts;
use super::slots::{
    NewSelfReview, ReviewTool, Slot, SlotState, event, record_self_review, self_review_on,
};
use crate::sha::short;

/// The job action of one head's review.
pub const REVIEW_ACTION: &str = "merge.review";
/// Seconds a newly seen head waits before its review is queued: a push within them supersedes it unreviewed.
pub const DEBOUNCE_SECONDS: f64 = 90.0;
/// The most changed lines (`merge_head_facts.changed_lines`) a head may have for overlord to review it: about 4 % of
/// heads change more, and need a review recorded by hand.
pub const MAX_LINES: i64 = 16_000;
/// The consumers that run `merge.review` jobs, so at most this many reviews run at once; no other consumer takes one.
pub const CONSUMERS: usize = 2;
/// The session name overlordd records its own reviews under.
pub const OVERLORD_REVIEWER: &str = "overlord";

/// `merge_event` kinds of a head's review; its verdict itself logs `self-review`.
pub mod review_event {
    /// The review was queued; the detail is the head.
    pub const QUEUED: &str = "review-queued";
    /// The head's review was dropped for a newer head; the detail is the old head.
    pub const SUPERSEDED: &str = "review-superseded";
    /// An earlier head's clean review was carried to this one (same patch id); the detail is `<head> from <earlier>`.
    pub const CARRIED: &str = "review-carried";
    /// The head is too large to review; the detail is `<head> <lines> lines`.
    pub const SKIPPED: &str = "review-skipped";
    /// The review's job died; the detail is `<head> <error>`.
    pub const FAILED: &str = "review-failed";
}

/// Where one head's review stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewState {
    Waiting,
    Queued,
    Running,
    Done,
    Superseded,
    Covered,
    Carried,
    Failed,
    Skipped,
}

impl ReviewState {
    pub const fn as_str(self) -> &'static str {
        match self {
            ReviewState::Waiting => "waiting",
            ReviewState::Queued => "queued",
            ReviewState::Running => "running",
            ReviewState::Done => "done",
            ReviewState::Superseded => "superseded",
            ReviewState::Covered => "covered",
            ReviewState::Carried => "carried",
            ReviewState::Failed => "failed",
            ReviewState::Skipped => "skipped",
        }
    }

    fn parse(text: &str) -> Result<ReviewState, Error> {
        Ok(match text {
            "waiting" => ReviewState::Waiting,
            "queued" => ReviewState::Queued,
            "running" => ReviewState::Running,
            "done" => ReviewState::Done,
            "superseded" => ReviewState::Superseded,
            "covered" => ReviewState::Covered,
            "carried" => ReviewState::Carried,
            "failed" => ReviewState::Failed,
            "skipped" => ReviewState::Skipped,
            other => {
                return Err(Error::internal(format!(
                    "merge_head_reviews.state {other:?}: not a review state"
                )));
            }
        })
    }

    /// Whether the review may still record a verdict: waiting, queued or running.
    pub const fn is_live(self) -> bool {
        matches!(
            self,
            ReviewState::Waiting | ReviewState::Queued | ReviewState::Running
        )
    }
}

/// One head's review row.
#[derive(Debug, Clone, PartialEq)]
pub struct HeadReview {
    pub id: i64,
    pub repo: String,
    pub pr: i64,
    pub sha: String,
    pub slot_no: i64,
    pub state: ReviewState,
    pub due_ts: f64,
    pub job_id: Option<i64>,
    pub findings: Option<i64>,
    pub error: Option<String>,
    pub queued_ts: f64,
}

const COLUMNS: &str =
    "id, repo, pr, sha, slot_no, state, due_ts, job_id, findings, error, queued_ts";

fn read_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(HeadReview, String)> {
    let state: String = r.get(5)?;
    Ok((
        HeadReview {
            id: r.get(0)?,
            repo: r.get(1)?,
            pr: r.get(2)?,
            sha: r.get(3)?,
            slot_no: r.get(4)?,
            state: ReviewState::Waiting,
            due_ts: r.get(6)?,
            job_id: r.get(7)?,
            findings: r.get(8)?,
            error: r.get(9)?,
            queued_ts: r.get(10)?,
        },
        state,
    ))
}

fn with_state(row: Option<(HeadReview, String)>) -> Result<Option<HeadReview>, Error> {
    row.map(|(review, state)| {
        Ok(HeadReview {
            state: ReviewState::parse(&state)?,
            ..review
        })
    })
    .transpose()
}

/// The review row of `sha` of `repo`#`pr`, if one was ever made.
pub fn review_of_head(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Option<HeadReview>, Error> {
    let row = db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM merge_head_reviews
                  WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4"
            ),
            params![key, repo, pr, sha],
            read_row,
        )
        .optional()?;
    with_state(row)
}

/// The review row `id` of workspace `key`.
pub fn review_by_id(db: &Db, key: &str, id: i64) -> Result<Option<HeadReview>, Error> {
    let row = db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM merge_head_reviews WHERE workspace=?1 AND id=?2"),
            params![key, id],
            read_row,
        )
        .optional()?;
    with_state(row)
}

/// The review row of `slot`'s current head; none for a slot with no pull request.
pub fn review_on(db: &Db, key: &str, slot: &Slot) -> Result<Option<HeadReview>, Error> {
    match slot.pr {
        Some(pr) => review_of_head(db, key, &slot.repo, pr, &slot.head_sha),
        None => Ok(None),
    }
}

/// Move review `id` to `to` when it is in one of `from`, with `error` when given; whether it moved.
fn set_state(
    db: &Db,
    id: i64,
    from: &[ReviewState],
    to: ReviewState,
    error: Option<&str>,
    now: f64,
) -> Result<bool, Error> {
    let from: Vec<String> = from.iter().map(|s| format!("'{}'", s.as_str())).collect();
    let ended = if to.is_live() { None } else { Some(now) };
    let moved = db.conn().execute(
        &format!(
            "UPDATE merge_head_reviews SET state=?2, error=COALESCE(?3, error), ended_ts=COALESCE(?4, ended_ts)
              WHERE id=?1 AND state IN ({})",
            from.join(",")
        ),
        params![id, to.as_str(), error, ended],
    )?;
    Ok(moved > 0)
}

/// Whether `slot` is one overlordd reviews: attached, `preparing` or `expired`, not riding a train.
pub fn reviewable(db: &Db, key: &str, slot: &Slot) -> Result<bool, Error> {
    Ok(slot.pr.is_some()
        && matches!(slot.state, SlotState::Preparing | SlotState::Expired)
        && super::train::carrying_slot(db, key, slot.slot_no)?.is_none())
}

/// Supersede the live reviews of every other head of `slot`'s pull request, then make the row of its current head,
/// `waiting` until `now` + [`DEBOUNCE_SECONDS`], unless it exists; a row of that head superseded earlier (a force push
/// back to it, a slot back to `preparing` on it, another slot on its pull request) waits again. One transaction.
fn schedule(db: &Db, key: &str, slot: &Slot, pr: i64, now: f64) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        let mut stmt = db.conn().prepare(
            "UPDATE merge_head_reviews SET state='superseded', ended_ts=?5
              WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha<>?4
                AND state IN ('waiting','queued','running')
             RETURNING sha",
        )?;
        let old: Vec<String> = stmt
            .query_map(params![key, slot.repo, pr, slot.head_sha, now], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for sha in old {
            event(
                db,
                key,
                slot.slot_no,
                now,
                review_event::SUPERSEDED,
                short(&sha),
            )?;
        }
        db.conn().execute(
            "UPDATE merge_head_reviews
                SET state='waiting', slot_no=?5, due_ts=?6, queued_ts=?7, job_id=NULL, error=NULL, started_ts=NULL,
                    ended_ts=NULL
              WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4 AND state='superseded'",
            params![
                key,
                slot.repo,
                pr,
                slot.head_sha,
                slot.slot_no,
                now + DEBOUNCE_SECONDS,
                now
            ],
        )?;
        db.conn().execute(
            "INSERT INTO merge_head_reviews (workspace, repo, pr, sha, slot_no, state, due_ts, queued_ts)
             VALUES (?1, lower(?2), ?3, ?4, ?5, 'waiting', ?6, ?7)
             ON CONFLICT (workspace, repo, pr, sha) DO NOTHING",
            params![
                key,
                slot.repo,
                pr,
                slot.head_sha,
                slot.slot_no,
                now + DEBOUNCE_SECONDS,
                now
            ],
        )?;
        Ok(())
    })
}

/// What [`ensure_head_review`] did that someone must hear, after its transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ensured {
    /// Nothing anyone acts on.
    Quiet,
    /// The head is too large to review: its holder records one by hand.
    Skipped { lines: i64 },
    /// The review's job died: its holder records one by hand, or pushes.
    Failed { error: String },
}

/// One round's reconciliation of `slot`'s current head (see the module doc): its row exists, an older head's live
/// row is superseded, a hand review covers it, a same-patch clean review carries to it, a due row is queued as a
/// `merge.review` job, a row whose job died is failed. Nothing for a slot overlordd does not review.
pub fn ensure_head_review(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<Ensured, Error> {
    let Some(pr) = slot.pr else {
        return Ok(Ensured::Quiet);
    };
    if !reviewable(db, key, slot)? {
        return Ok(Ensured::Quiet);
    }
    if self_review_on(db, key, slot)?.is_some() {
        if let Some(row) = review_on(db, key, slot)? {
            set_state(
                db,
                row.id,
                &[ReviewState::Waiting, ReviewState::Queued],
                ReviewState::Covered,
                None,
                now,
            )?;
        }
        return Ok(Ensured::Quiet);
    }
    schedule(db, key, slot, pr, now)?;
    let Some(row) = review_on(db, key, slot)? else {
        return Err(Error::internal(format!(
            "slot {}: no review row on {} after scheduling it",
            slot.label(),
            short(&slot.head_sha)
        )));
    };
    match row.state {
        ReviewState::Waiting => promote(db, key, slot, pr, &row, now),
        ReviewState::Queued | ReviewState::Running => reconcile_job(db, key, slot, &row, now),
        _ => Ok(Ensured::Quiet),
    }
}

/// A `waiting` row: carried, skipped, or queued once due.
fn promote(
    db: &Db,
    key: &str,
    slot: &Slot,
    pr: i64,
    row: &HeadReview,
    now: f64,
) -> Result<Ensured, Error> {
    let facts = head_facts(db, key, &slot.repo, pr, &slot.head_sha)?;
    if let Some(facts) = &facts
        && let Some(from) = clean_same_patch(db, key, slot, pr, &facts.patch_id)?
    {
        db.atomically(|| -> Result<(), Error> {
            record_self_review(
                db,
                key,
                slot,
                &NewSelfReview {
                    sha: &slot.head_sha,
                    tool: ReviewTool::OmpReview,
                    findings: 0,
                    summary: &format!(
                        "carried from {}: the same patch id, a rebase that changed nothing this pull request changes",
                        short(&from)
                    ),
                    session: OVERLORD_REVIEWER,
                },
                now,
            )?;
            set_state(
                db,
                row.id,
                &[ReviewState::Waiting],
                ReviewState::Carried,
                None,
                now,
            )?;
            event(
                db,
                key,
                slot.slot_no,
                now,
                review_event::CARRIED,
                &format!("{} from {}", short(&slot.head_sha), short(&from)),
            )
        })?;
        return Ok(Ensured::Quiet);
    }
    if row.due_ts > now {
        return Ok(Ensured::Quiet);
    }
    if let Some(lines) = facts
        .as_ref()
        .map(|f| f.changed_lines)
        .filter(|lines| *lines > MAX_LINES)
    {
        let why = format!("{lines} changed lines, over the {MAX_LINES} overlord reviews");
        db.atomically(|| -> Result<(), Error> {
            set_state(
                db,
                row.id,
                &[ReviewState::Waiting],
                ReviewState::Skipped,
                Some(&why),
                now,
            )?;
            event(
                db,
                key,
                slot.slot_no,
                now,
                review_event::SKIPPED,
                &format!("{} {lines} lines", short(&slot.head_sha)),
            )
        })?;
        return Ok(Ensured::Skipped { lines });
    }
    let mut payload = Map::new();
    payload.insert("key".to_owned(), Value::String(key.to_owned()));
    payload.insert("review".to_owned(), Value::from(row.id));
    db.atomically(|| -> Result<(), Error> {
        let job = crate::jobs::queue::enqueue(db, REVIEW_ACTION, &payload, now)?;
        db.conn().execute(
            "UPDATE merge_head_reviews SET state='queued', job_id=?2 WHERE id=?1 AND state='waiting'",
            params![row.id, job],
        )?;
        event(
            db,
            key,
            slot.slot_no,
            now,
            review_event::QUEUED,
            short(&slot.head_sha),
        )
    })?;
    Ok(Ensured::Quiet)
}

/// The newest earlier head of `slot`'s pull request whose diff has `patch_id` and whose newest self-review left no
/// finding open.
fn clean_same_patch(
    db: &Db,
    key: &str,
    slot: &Slot,
    pr: i64,
    patch_id: &str,
) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT r.sha FROM merge_head_facts h
               JOIN merge_self_reviews r
                 ON r.workspace=h.workspace AND r.repo=h.repo AND r.pr=h.pr AND r.sha=h.sha
              WHERE h.workspace=?1 AND h.repo=lower(?2) AND h.pr=?3 AND h.patch_id=?4 AND h.sha<>?5
                AND r.findings=0
                AND NOT EXISTS (SELECT 1 FROM merge_self_reviews n
                                 WHERE n.workspace=r.workspace AND n.repo=r.repo AND n.pr=r.pr AND n.sha=r.sha
                                   AND (n.ts > r.ts OR (n.ts = r.ts AND n.id > r.id)))
              ORDER BY r.ts DESC, r.id DESC LIMIT 1",
            params![key, slot.repo, pr, patch_id, slot.head_sha],
            |r| r.get(0),
        )
        .optional()?)
}

/// A `queued` or `running` row: failed when its job is in the dead letters, or gone from both tables.
fn reconcile_job(
    db: &Db,
    key: &str,
    slot: &Slot,
    row: &HeadReview,
    now: f64,
) -> Result<Ensured, Error> {
    let Some(job) = row.job_id else {
        return Ok(Ensured::Quiet);
    };
    let c = db.conn();
    let queued: bool = c
        .query_row("SELECT 1 FROM jobs WHERE id=?1", [job], |_| Ok(()))
        .optional()?
        .is_some();
    if queued {
        return Ok(Ensured::Quiet);
    }
    let dead: Option<Option<String>> = c
        .query_row(
            "SELECT error FROM jobs_dead WHERE job_id=?1 ORDER BY id DESC LIMIT 1",
            [job],
            |r| r.get(0),
        )
        .optional()?;
    let error = match dead {
        Some(error) => error
            .or_else(|| row.error.clone())
            .unwrap_or_else(|| "its job died".to_owned()),
        None => "its job was lost".to_owned(),
    };
    let moved = db.atomically(|| -> Result<bool, Error> {
        if !set_state(
            db,
            row.id,
            &[ReviewState::Queued, ReviewState::Running],
            ReviewState::Failed,
            Some(&error),
            now,
        )? {
            return Ok(false);
        }
        event(
            db,
            key,
            slot.slot_no,
            now,
            review_event::FAILED,
            &format!("{} {error}", short(&slot.head_sha)),
        )?;
        Ok(true)
    })?;
    Ok(if moved {
        Ensured::Failed { error }
    } else {
        Ensured::Quiet
    })
}

/// Supersede the `waiting` and `queued` reviews of workspace `key` whose slot no longer reviews that head (it moved
/// on, merged, was cancelled or readied): nothing would ever promote or reconcile them.
pub fn sweep_orphans(db: &Db, key: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_head_reviews SET state='superseded', ended_ts=?2
          WHERE workspace=?1 AND state IN ('waiting','queued')
            AND NOT EXISTS (SELECT 1 FROM merge_slot s
                             WHERE s.workspace=merge_head_reviews.workspace AND s.slot_no=merge_head_reviews.slot_no
                               AND s.state IN ('preparing','expired') AND s.head_sha=merge_head_reviews.sha)",
        params![key, now],
    )?;
    Ok(())
}

/// Why `slot` is missing the review that would let it be ready, or `None`: only a `preparing` slot with its pull
/// request attached, not held, not riding a train, every check green on its head as the slots pass last read it, with
/// no self-review on that head leaving no finding open and no review of overlord's waiting, queued or running on it.
/// Such a slot waits on its holder alone (findings to fix or dismiss, or a review to record by hand after overlord's
/// was skipped or failed), never on overlord: it is no declared wait.
pub fn review_missing(db: &Db, key: &str, slot: &Slot) -> Result<Option<String>, Error> {
    if slot.state != SlotState::Preparing
        || slot.hold.is_some()
        || slot.pr.is_none()
        || super::train::carrying_slot(db, key, slot.slot_no)?.is_some()
    {
        return Ok(None);
    }
    let green = slot_ci(db, key, slot.slot_no)?.is_some_and(|ci| {
        ci.head.as_deref() == Some(slot.head_sha.as_str())
            && ci.pending == 0
            && ci.red_on(&slot.head_sha).is_empty()
    });
    if !green {
        return Ok(None);
    }
    let head = short(&slot.head_sha);
    if let Some(r) = self_review_on(db, key, slot)? {
        if r.findings == 0 {
            return Ok(None);
        }
        let plural = if r.findings == 1 { "" } else { "s" };
        return Ok(Some(format!(
            "the review on {head} left {} finding{plural} open: fix and push, or dismiss with `merge_review`",
            r.findings
        )));
    }
    Ok(match review_on(db, key, slot)? {
        Some(r) if r.state.is_live() => None,
        Some(r) if r.state == ReviewState::Failed => Some(format!(
            "overlord's review of {head} failed ({}): record one by hand with `merge_review`",
            r.error.as_deref().unwrap_or("no reason recorded")
        )),
        Some(r) if r.state == ReviewState::Skipped => Some(format!(
            "overlord skipped {head} ({}): record a review by hand with `merge_review`",
            r.error.as_deref().unwrap_or("no reason recorded")
        )),
        // Not seen by a round yet: the next one schedules it.
        None => None,
        Some(_) => Some(format!(
            "no review on {head}: record one with `merge_review`"
        )),
    })
}

/// What the board shows of `slot`'s head review beside its self-review: `reviewing (queued 3m ago)`, `failed: …`,
/// `skipped: …`; `None` when overlord's review says nothing more than the self-review label.
pub fn review_label(db: &Db, key: &str, slot: &Slot, now: f64) -> Result<Option<String>, Error> {
    if self_review_on(db, key, slot)?.is_some() {
        return Ok(None);
    }
    Ok(review_on(db, key, slot)?.and_then(|r| match r.state {
        ReviewState::Waiting | ReviewState::Queued | ReviewState::Running => Some(format!(
            "overlord reviewing ({} {}m ago)",
            r.state.as_str(),
            super::slots::minutes(now - r.queued_ts).max(0)
        )),
        ReviewState::Failed => Some(format!(
            "overlord's review failed: {}",
            r.error.as_deref().unwrap_or("no reason recorded")
        )),
        ReviewState::Skipped => Some(format!(
            "overlord skipped it: {}",
            r.error.as_deref().unwrap_or("no reason recorded")
        )),
        _ => None,
    }))
}

#[cfg(test)]
mod tests;
