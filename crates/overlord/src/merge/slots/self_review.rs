//! Owner-recorded reviews of a slot's exact attached head (`merge_self_reviews`, [`record_self_review`]).
//! Readiness requires the newest owner verdict on that head to leave no findings open. Historical daemon verdicts
//! (session `overlord`) remain in storage but are not owner verdicts.

use super::rows::{Slot, SlotState, event, event_kind};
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
/// request, a sha other than the supplied slot's head, an empty summary or a negative number of findings. The
/// newest owner review with open findings sends a ready or called slot still on that head back to preparing.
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
        let description = described(&review);
        let can_demote = review.findings > 0 && review.session != "overlord";
        let called_base: Option<String> = if can_demote {
            db.conn().query_row(
                "SELECT base FROM merge_slot WHERE workspace=?1 AND slot_no=?2 AND state='called'",
                params![key, slot.slot_no],
                |r| r.get(0),
            ).optional()?
        } else {
            None
        };
        let demoted = can_demote
            && db.conn().execute(
                "UPDATE merge_slot SET state='preparing', called_ts=NULL, expires_ts=NULL,
                        phase_ts=?1, updated_ts=?1, note=?2
                  WHERE workspace=?3 AND slot_no=?4 AND lower(repo)=lower(?5) AND pr=?6 AND head_sha=?7
                    AND state IN ('ready','called')
                    AND last_insert_rowid()=(
                        SELECT id FROM merge_self_reviews
                         WHERE workspace=?3 AND repo=lower(?5) AND pr=?6 AND sha=?7 AND session <> 'overlord'
                         ORDER BY ts DESC, id DESC LIMIT 1
                    )",
                params![
                    now,
                    format!("record a clean owner review of this head; {description}"),
                    key,
                    slot.slot_no,
                    slot.repo,
                    pr,
                    review.sha,
                ],
            )? > 0;
        event(db, key, slot.slot_no, now, event_kind::SELF_REVIEW, &description)?;
        if demoted {
            let reason = match called_base {
                Some(base) => format!("called:{base} {} → preparing: {description}", review.sha),
                None => format!("ready: {} → preparing: {description}", review.sha),
            };
            event(db, key, slot.slot_no, now, event_kind::OWNER_REVIEW_REQUIRED, &reason)?;
        }
        Ok(())
    })?;
    Ok(review)
}

/// The newest owner review recorded on exactly `slot`'s head, excluding historical daemon verdicts.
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
                   AND session <> 'overlord'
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

/// Why the current head still needs work from the owner, for the ready gate and the waiting state.
fn review_issue(db: &Db, key: &str, slot: &Slot) -> Result<Option<String>, Error> {
    let head = short(&slot.head_sha);
    if let Some(r) = self_review_on(db, key, slot)? {
        if r.findings == 0 {
            return Ok(None);
        }
        let plural = if r.findings == 1 { "" } else { "s" };
        return Ok(Some(format!(
            "the review on {head} (by {}) left {} finding{plural} open: fix them and push, then review the new head; \
             dismiss incorrect findings with `merge_review` and explain why",
            r.session, r.findings
        )));
    }
    let moved = match latest_self_review(db, key, slot)? {
        Some(r) => format!(
            " (the head moved since: the last one was recorded on {})",
            short(&r.sha)
        ),
        None => String::new(),
    };
    Ok(Some(format!(
        "no owner review on {head}{moved}: run `/review` or `ocr delegate` on that head and record the verdict \
         with `merge_review`"
    )))
}

pub(crate) fn self_review_refusal(db: &Db, key: &str, slot: &Slot) -> Result<Option<Error>, Error> {
    Ok(review_issue(db, key, slot)?
        .map(|issue| Error::refused(format!("slot {}: {issue}", slot.label()))))
}

/// Review work only the holder can do; never a derived wait on Overlord. CI may run in parallel.
pub(crate) fn review_missing(db: &Db, key: &str, slot: &Slot) -> Result<Option<String>, Error> {
    if slot.state != SlotState::Preparing
        || slot.hold.is_some()
        || slot.pr.is_none()
        || crate::merge::train::carrying_slot(db, key, slot.slot_no)?.is_some()
    {
        return Ok(None);
    }
    review_issue(db, key, slot)
}
