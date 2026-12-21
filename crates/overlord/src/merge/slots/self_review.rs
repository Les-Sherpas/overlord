//! Recorded reviews of a slot's exact attached head (`merge_self_reviews`, [`record_self_review`]): overlordd's own
//! (`crate::merge::head_review`, session `overlord`, tool `omp-review`), run on every new head of an attached slot,
//! and the holder's optional ones (`merge_review`: dismissing findings of overlord's, or the fallback when overlord's
//! was skipped or failed). `findings` counts the findings still open on that head, the summary lists what was found,
//! fixed or dismissed; the newest record on a head wins. `merge update --ready` needs one on the current head that left
//! no finding open ([`self_review_refusal`]); a head that moved needs a new one, which overlordd runs itself.

use super::rows::{Slot, event, event_kind};
use crate::merge::head_review::{ReviewState, review_on};
use crate::sha::short;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// The tool a self-review ran: omp's reviewer (what `/review` runs) or open-code-review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewTool {
    OmpReview,
    Ocr,
}

impl ReviewTool {
    pub const fn as_str(self) -> &'static str {
        match self {
            ReviewTool::OmpReview => "omp-review",
            ReviewTool::Ocr => "ocr",
        }
    }

    /// `omp-review` or `ocr`; anything else is refused, naming both.
    pub fn parse(text: &str) -> Result<ReviewTool, Error> {
        match text {
            "omp-review" => Ok(ReviewTool::OmpReview),
            "ocr" => Ok(ReviewTool::Ocr),
            other => Err(Error::refused(format!(
                "review tool {other:?}: expected `omp-review` (omp's reviewer) or `ocr` (open-code-review)"
            ))),
        }
    }
}

/// A recorded self-review of one head.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct SelfReview {
    pub sha: String,
    pub tool: ReviewTool,
    /// The findings still open on this head after fixing.
    pub findings: i64,
    /// What the review found, and what was fixed or dismissed (and why).
    pub summary: String,
    /// The session that recorded it.
    pub session: String,
    pub ts: f64,
}

/// What the holder records on its slot's head.
#[derive(Debug, Clone, Copy)]
pub struct NewSelfReview<'a> {
    pub sha: &'a str,
    pub tool: ReviewTool,
    pub findings: i64,
    pub summary: &'a str,
    pub session: &'a str,
}

/// Record a self-review of `slot`'s attached head and log `self-review` on the slot. Refused for a slot with no pull
/// request, a sha other than the slot's head, an empty summary or a negative number of findings. Rows are never
/// edited: the newest one on a head is its self-review.
pub fn record_self_review(
    db: &Db,
    key: &str,
    slot: &Slot,
    r: &NewSelfReview<'_>,
    now: f64,
) -> Result<SelfReview, Error> {
    let Some(pr) = slot.pr else {
        return Err(Error::refused(format!(
            "slot {} has no pull request attached: attach it (`merge_attach`), then review its head",
            slot.label()
        )));
    };
    if r.sha != slot.head_sha {
        return Err(Error::refused(format!(
            "slot {} is on {}, not {}: review the slot's current head, then record it",
            slot.label(),
            short(&slot.head_sha),
            short(r.sha)
        )));
    }
    let summary = r.summary.trim();
    if summary.is_empty() {
        return Err(Error::refused(
            "`summary` is empty: say what the review found, and what was fixed or dismissed (and why)".to_owned(),
        ));
    }
    if r.findings < 0 {
        return Err(Error::refused(format!(
            "`findings` {} is negative: give the number of findings still open on this head",
            r.findings
        )));
    }
    let review = SelfReview {
        sha: r.sha.to_owned(),
        tool: r.tool,
        findings: r.findings,
        summary: summary.to_owned(),
        session: r.session.to_owned(),
        ts: now,
    };
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO merge_self_reviews (workspace, repo, pr, sha, tool, findings, summary, session, ts)
             VALUES (?1, lower(?2), ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                key,
                slot.repo,
                pr,
                review.sha,
                review.tool.as_str(),
                review.findings,
                review.summary,
                review.session,
                now
            ],
        )?;
        event(
            db,
            key,
            slot.slot_no,
            now,
            event_kind::SELF_REVIEW,
            &described(&review),
        )
    })?;
    Ok(review)
}

/// The newest self-review recorded on exactly `slot`'s head; `None` for a slot with no pull request or a head none was
/// recorded on.
pub fn self_review_on(db: &Db, key: &str, slot: &Slot) -> Result<Option<SelfReview>, Error> {
    let Some(pr) = slot.pr else {
        return Ok(None);
    };
    newest(
        db,
        "WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4",
        params![key, slot.repo, pr, slot.head_sha],
    )
}

/// The newest self-review recorded on any head of `slot`'s pull request: the one a refusal names when the head moved
/// since.
fn latest_self_review(db: &Db, key: &str, slot: &Slot) -> Result<Option<SelfReview>, Error> {
    let Some(pr) = slot.pr else {
        return Ok(None);
    };
    newest(
        db,
        "WHERE workspace=?1 AND repo=lower(?2) AND pr=?3",
        params![key, slot.repo, pr],
    )
}

fn newest(db: &Db, filter: &str, args: impl rusqlite::Params) -> Result<Option<SelfReview>, Error> {
    let row = db
        .conn()
        .query_row(
            &format!(
                "SELECT sha, tool, findings, summary, session, ts FROM merge_self_reviews {filter}
                 ORDER BY ts DESC, id DESC LIMIT 1"
            ),
            args,
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, f64>(5)?,
                ))
            },
        )
        .optional()?;
    row.map(|(sha, tool, findings, summary, session, ts)| {
        Ok(SelfReview {
            sha,
            tool: ReviewTool::parse(&tool).map_err(|e| {
                Error::internal(format!("merge_self_reviews.tool: {}", e.message()))
            })?,
            findings,
            summary,
            session,
            ts,
        })
    })
    .transpose()
}

/// `omp-review on abc1234, 2 findings` (the ones left open).
fn described(r: &SelfReview) -> String {
    let plural = if r.findings == 1 { "" } else { "s" };
    format!(
        "{} on {}, {} finding{plural}",
        r.tool.as_str(),
        short(&r.sha),
        r.findings
    )
}

/// What a reader shows: `not attached`, `none on abc1234`, or `omp-review on abc1234, 2 findings`.
pub fn self_review_label(db: &Db, key: &str, slot: &Slot) -> Result<String, Error> {
    if slot.pr.is_none() {
        return Ok("not attached".to_owned());
    }
    Ok(match self_review_on(db, key, slot)? {
        Some(r) => described(&r),
        None => format!("none on {}", short(&slot.head_sha)),
    })
}

/// What a refusal tells the holder to do when overlord's review of its head failed or was skipped.
const OWN_REVIEW: &str = "run omp's reviewer yourself (the `task` tool with `agent: \"reviewer\"`) and record it with `merge_review`";

/// Why `merge update --ready` refuses `slot` on its review at `now`, `None` when it may be ready: the newest review on
/// the current head left findings open; overlord's review of it is still waiting, queued or running; overlord's review
/// failed or was skipped (record one with `merge_review`); or none is recorded and none is under way (naming the head an
/// older one was recorded on).
pub(crate) fn self_review_refusal(
    db: &Db,
    key: &str,
    slot: &Slot,
    now: f64,
) -> Result<Option<Error>, Error> {
    let head = short(&slot.head_sha);
    if let Some(r) = self_review_on(db, key, slot)? {
        if r.findings == 0 {
            return Ok(None);
        }
        let plural = if r.findings == 1 { "" } else { "s" };
        return Ok(Some(Error::refused(format!(
            "slot {}: the review on {head} (by {}) left {} finding{plural} open: fix them and push (overlord reviews \
             the new head), or dismiss what is wrong with `merge_review` (`findings: 0`, `summary` why)",
            slot.label(),
            r.session,
            r.findings
        ))));
    }
    match review_on(db, key, slot)? {
        Some(r) if r.state.is_live() => {
            return Ok(Some(Error::refused(format!(
                "slot {}: overlord is reviewing {head} ({} {}m ago): it marks the slot ready once that review leaves \
                 no finding open and every check is green",
                slot.label(),
                r.state.as_str(),
                super::minutes(now - r.queued_ts).max(0)
            ))));
        }
        Some(r) if r.state == ReviewState::Failed => {
            return Ok(Some(Error::refused(format!(
                "slot {}: overlord's review of {head} failed: {}; {OWN_REVIEW}",
                slot.label(),
                r.error.as_deref().unwrap_or("no reason recorded")
            ))));
        }
        Some(r) if r.state == ReviewState::Skipped => {
            return Ok(Some(Error::refused(format!(
                "slot {}: overlord skipped its review of {head}: {}; {OWN_REVIEW}",
                slot.label(),
                r.error.as_deref().unwrap_or("no reason recorded")
            ))));
        }
        _ => {}
    }
    let moved = match latest_self_review(db, key, slot)? {
        Some(r) => format!(
            " (the head moved since: the last one was recorded on {})",
            short(&r.sha)
        ),
        None => String::new(),
    };
    Ok(Some(Error::refused(format!(
        "slot {}: no review on {head}{moved}: overlord reviews each head of an attached slot within a couple of minutes \
         of seeing it and marks the slot ready once that review leaves no finding open and every check is green; or \
         record one yourself with `merge_review`",
        slot.label()
    ))))
}
