//! Authenticated owner reviews of the exact PR head and independently observed merge base. The newest admission
//! masks prior reviews; `merge_review` can record its outcome only once the managed host supplies a receipt.

use super::rows::{Slot, SlotState, event, event_kind};
use crate::sha::short;
use overlord_core::Error;
use overlord_db::Db;
use overlord_node_proto::session::{
    OwnerReviewMethod, OwnerReviewReceipt, OwnerReviewRequest, OwnerReviewVerdict,
};
use rusqlite::OptionalExtension as _;
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// The tool the agent ran: OMP's `/review` or `ocr delegate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewTool {
    OmpReview,
    Ocr,
}

impl ReviewTool {
    const fn from_method(method: OwnerReviewMethod) -> Self {
        match method {
            OwnerReviewMethod::OmpReview => Self::OmpReview,
            OwnerReviewMethod::OcrDelegate => Self::Ocr,
        }
    }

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
                "review tool {other:?}: expected `omp-review` (OMP's `/review`) or `ocr` (`ocr delegate`)"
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
    /// The authenticated review's summary.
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

/// Associate the latest authenticated receipt with the slot's independently verified head and merge base.
pub fn record_self_review(
    db: &Db,
    key: &str,
    slot: &Slot,
    merge_base: &str,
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
    let reason = r.summary.trim();
    if reason.is_empty() || r.findings < 0 {
        return Err(Error::refused(
            "`summary` must be nonempty and `findings` must be nonnegative",
        ));
    }
    db.atomically(|| {
        let target = owner_review_target(db, key, r.session, &slot.repo, pr)?;
        if target.slot_no != slot.slot_no || target.head != r.sha || target.merge_base != merge_base {
            return Err(Error::refused("the attached review target changed; verify its current head and merge base"));
        }
        let Some(latest) = latest_receipt(db, key, slot)? else {
            return Err(Error::refused(format!(
                "slot {} has no authenticated review for its current head and merge base: {OWN_REVIEW}",
                slot.label()
            )));
        };
        let mut review = latest.review;
        if review.tool != r.tool || review.findings != r.findings {
            return Err(Error::refused(format!(
                "the latest authenticated review used {} and reported {} open findings; \
                 `merge_review` cannot change its tool or verdict",
                review.tool.as_str(),
                review.findings
            )));
        }
        if !latest.recorded {
            db.conn().execute(
                "INSERT INTO merge_self_reviews
                   (workspace, repo, pr, sha, tool, findings, summary, session, ts, receipt_run_id, record_reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    key, slot.repo, pr, review.sha, review.tool.as_str(), review.findings, review.summary,
                    review.session, now, latest.run_id, reason
                ],
            )?;
            review.ts = now;
            event(db, key, slot.slot_no, now, event_kind::SELF_REVIEW, &described(&review))?;
        }
        Ok(review)
    })
}

/// Snapshot for host review admission; re-read and compare it in the receipt acceptance transaction.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OwnerReviewTarget {
    pub(crate) slot_no: i64,
    pub(crate) head: String,
    pub(crate) merge_base: String,
    pub(crate) incarnation: i64,
    pub(crate) epoch: i64,
    base: String,
}

pub(crate) fn owner_review_target(
    db: &Db,
    key: &str,
    owner: &str,
    repo: &str,
    pr: i64,
) -> Result<OwnerReviewTarget, Error> {
    db.conn()
        .query_row(
            "SELECT q.slot_no, q.head_sha, t.merge_base, a.incarnation, a.epoch, q.base
               FROM merge_slot q
               JOIN merge_review_targets t USING (workspace, slot_no)
               JOIN subjects s ON s.workspace=q.workspace AND s.slug=q.slug
               JOIN ticket_assignments a ON a.workspace=q.workspace AND a.slug=q.slug
              WHERE q.workspace=?1 AND q.repo=lower(?2) AND q.pr=?3 AND q.session=?4
                AND q.state IN ('preparing','ready','called','expired')
                AND t.repo=q.repo AND t.pr=q.pr AND t.head=q.head_sha AND t.base=q.base
                AND s.closed_ts IS NULL AND s.session=q.session",
            params![key, repo, pr, owner],
            |r| {
                Ok(OwnerReviewTarget {
                    slot_no: r.get(0)?,
                    head: r.get(1)?,
                    merge_base: r.get(2)?,
                    incarnation: r.get(3)?,
                    epoch: r.get(4)?,
                    base: r.get(5)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| {
            Error::refused(
                "no live slot owned by this ticket assignee with an observed review target",
            )
        })
}

/// Admit one explicit owner review on the still-current target before starting inference.
pub(crate) fn admit_owner_review(
    db: &Db,
    owner: &str,
    request: &OwnerReviewRequest,
    run_id: &str,
    now: f64,
) -> Result<(), Error> {
    if !canonical_uuid(run_id)
        || !canonical_repo(&request.repository)
        || !canonical_sha(&request.head)
        || !canonical_sha(&request.merge_base)
        || request.pull_request <= 0
    {
        return Err(Error::refused("malformed owner review admission"));
    }
    db.atomically(|| {
        let target = owner_review_target(
            db,
            &request.workspace,
            owner,
            &request.repository,
            request.pull_request,
        )?;
        if target.slot_no != request.slot_no
            || target.head != request.head
            || target.merge_base != request.merge_base
            || target.incarnation != request.incarnation
            || target.epoch != request.epoch
        {
            return Err(Error::refused("owner review admission no longer holds"));
        }
        let inserted = db.conn().execute(
            "INSERT INTO merge_owner_review_admissions
               (run_id,workspace,slot_no,repo,pr,head,base,merge_base,owner,incarnation,epoch,tool,admitted_ts)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(run_id) DO NOTHING",
            params![
                run_id, request.workspace, target.slot_no, request.repository, request.pull_request,
                target.head, target.base, target.merge_base, owner, target.incarnation, target.epoch,
                ReviewTool::from_method(request.method).as_str(), now,
            ],
        )?;
        if inserted == 0 {
            return Err(Error::refused("this owner review run was already admitted"));
        }
        demote_unreviewed(db, &request.workspace, target.slot_no, now)
    })
}

/// Accept evidence only from the authenticated local or remote review host, never from an agent/tool call.
pub(crate) fn accept_review_receipt(
    db: &Db,
    key: &str,
    owner: &str,
    receipt: &OwnerReviewReceipt,
    now: f64,
) -> Result<(), Error> {
    let verdict = validate_receipt(receipt)?;
    db.atomically(|| {
        let target = owner_review_target(db, key, owner, &receipt.repository, receipt.pull_request)?;
        if receipt.head != target.head || receipt.merge_base != target.merge_base {
            return Err(Error::refused("review receipt does not match the current head and merge base"));
        }
        let inserted = db.conn().execute(
            "INSERT INTO merge_owner_review_receipts
               (run_id,version,session_id,started_at,completed_at,verdict,findings,summary,received_ts)
             SELECT n.run_id,?1,?2,?3,?4,?5,?6,?7,?8 FROM merge_owner_review_admissions n
              WHERE n.run_id=?9 AND n.workspace=?10 AND n.slot_no=?11 AND n.repo=?12 AND n.pr=?13
                AND n.head=?14 AND n.base=?15 AND n.merge_base=?16 AND n.owner=?17
                AND n.incarnation=?18 AND n.epoch=?19 AND n.tool=?20
             ON CONFLICT(run_id) DO NOTHING",
            params![
                receipt.version, receipt.session_id, receipt.started_at, receipt.completed_at,
                verdict, receipt.open_findings, receipt.summary, now, receipt.run_id, key, target.slot_no,
                receipt.repository, receipt.pull_request, target.head, target.base, target.merge_base,
                owner, target.incarnation, target.epoch, ReviewTool::from_method(receipt.method).as_str(),
            ],
        )?;
        if inserted == 0 {
            return Err(Error::refused("review receipt has no matching unused admission for this target and owner"));
        }
        Ok(())
    })
}

fn lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

pub(crate) fn canonical_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(lower_hex) && text.bytes().any(|b| b != b'0')
}

fn canonical_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => lower_hex(b),
        })
}

pub(crate) fn canonical_repo(text: &str) -> bool {
    text.split_once('/').is_some_and(|(owner, repo)| {
        let alpha_num = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
        !owner.is_empty()
            && owner.bytes().all(|b| alpha_num(b) || b == b'-')
            && !repo.is_empty()
            && !matches!(repo, "." | "..")
            && repo
                .bytes()
                .all(|b| alpha_num(b) || matches!(b, b'-' | b'_' | b'.'))
    })
}

fn receipt_timestamp(text: &str) -> Option<jiff::Timestamp> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let [_, _, _, _, b'-', _, _, b'-', _, _] = date.as_bytes() else {
        return None;
    };
    let clock = time.split('.').next()?;
    let [_, _, b':', _, _, b':', sec_tens, sec_ones] = clock.as_bytes() else {
        return None;
    };
    if (*sec_tens, *sec_ones) == (b'6', b'0') {
        return None;
    }
    text.parse().ok()
}

fn validate_receipt(r: &OwnerReviewReceipt) -> Result<&'static str, Error> {
    if r.version != 1
        || !canonical_uuid(&r.run_id)
        || !canonical_uuid(&r.session_id)
        || !canonical_repo(&r.repository)
        || r.pull_request <= 0
        || !canonical_sha(&r.head)
        || !canonical_sha(&r.merge_base)
        || r.summary.trim().is_empty()
    {
        return Err(Error::refused("malformed owner review receipt"));
    }
    if receipt_timestamp(&r.started_at).is_none() || receipt_timestamp(&r.completed_at).is_none() {
        return Err(Error::refused("review receipt has invalid run timestamps"));
    }
    match (r.verdict, r.open_findings) {
        (OwnerReviewVerdict::Clean, 0) => Ok("clean"),
        (OwnerReviewVerdict::Findings, 1..) => Ok("findings"),
        _ => Err(Error::refused(
            "review receipt verdict and open-findings count disagree",
        )),
    }
}

pub(super) fn demote_unreviewed(db: &Db, key: &str, slot_no: i64, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET state='preparing', called_ts=NULL, expires_ts=NULL,
                call_ttl_minutes=NULL, note=NULL, phase_ts=?1, updated_ts=?1
          WHERE workspace=?2 AND slot_no=?3 AND state IN ('ready','called')
            AND NOT EXISTS (
                SELECT 1 FROM merge_current_owner_reviews r
                 WHERE r.workspace=?2 AND r.slot_no=?3 AND r.findings=0 AND r.recorded_ts IS NOT NULL)",
        params![now, key, slot_no],
    )?;
    Ok(())
}

pub(crate) fn observed_merge_base(
    db: &Db,
    slot: &Slot,
    base_tip: &str,
) -> Result<Option<String>, Error> {
    lookup_review_base(db, slot, Some(base_tip))
}

pub(crate) fn review_merge_base(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    lookup_review_base(db, slot, None)
}

fn lookup_review_base(
    db: &Db,
    slot: &Slot,
    base_tip: Option<&str>,
) -> Result<Option<String>, Error> {
    Ok(db.conn().query_row(
        "SELECT t.merge_base FROM merge_review_targets t JOIN merge_slot q USING (workspace, slot_no)
          WHERE t.workspace=?1 AND t.slot_no=?2 AND t.repo=?3 AND t.pr=?4 AND t.head=?5 AND t.base=?6
            AND (?7 IS NULL OR t.base_tip=?7)
            AND q.repo=t.repo AND q.pr=t.pr AND q.head_sha=t.head AND q.base=t.base",
        params![slot.workspace, slot.slot_no, slot.repo, slot.pr, slot.head_sha, slot.base, base_tip],
        |r| r.get(0),
    ).optional()?)
}

/// Orders GitHub PR reads for a slot across the daemon and CLI, independently of comparison completion.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReviewObservation(i64);

impl ReviewObservation {
    /// Reserve an observation before dispatching its PR read. An outdated slot cannot reserve one.
    pub(crate) fn begin(db: &Db, slot: &Slot) -> Result<Option<Self>, Error> {
        db.atomically(|| {
            Ok(db
                .conn()
                .query_row(
                    &format!(
                        "UPDATE merge_slot SET review_observation=review_observation+1
                          WHERE workspace=?1 AND slot_no=?2 AND repo=?3 AND pr=?4 AND head_sha=?5 AND base=?6
                            AND state IN {}
                          RETURNING review_observation",
                        SlotState::LIVE_ATTACHED_SQL,
                    ),
                    params![slot.workspace, slot.slot_no, slot.repo, slot.pr, slot.head_sha, slot.base],
                    |r| r.get(0).map(Self),
                )
                .optional()?)
        })
    }

    fn require_current(self, db: &Db, slot: &Slot) -> Result<(), Error> {
        let current: bool = db.conn().query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM merge_slot
                   WHERE workspace=?1 AND slot_no=?2 AND repo=?3 AND pr=?4 AND head_sha=?5 AND base=?6
                     AND review_observation=?7 AND state IN {})",
                SlotState::LIVE_ATTACHED_SQL,
            ),
            params![slot.workspace, slot.slot_no, slot.repo, slot.pr, slot.head_sha, slot.base, self.0],
            |r| r.get(0),
        )?;
        if current {
            Ok(())
        } else {
            Err(Error::refused(
                "the slot's review target observation was superseded; read the current PR again",
            ))
        }
    }
}

/// Reuse an exact comparison or hide the old target while the new base tip is being compared.
pub(crate) fn prepare_review_base(
    db: &Db,
    slot: &Slot,
    observation: ReviewObservation,
    base_tip: &str,
) -> Result<Option<String>, Error> {
    db.atomically(|| {
        observation.require_current(db, slot)?;
        let cached = observed_merge_base(db, slot, base_tip)?;
        if cached.is_none() {
            clear_review_base(db, slot)?;
        }
        Ok(cached)
    })
}

pub(crate) fn observe_review_base(
    db: &Db,
    slot: &Slot,
    observation: ReviewObservation,
    base_tip: &str,
    merge_base: &str,
    now: f64,
) -> Result<(), Error> {
    if !canonical_sha(base_tip) || !canonical_sha(merge_base) {
        return Err(Error::refused(
            "review target requires full canonical base SHAs",
        ));
    }
    db.atomically(|| {
        observation.require_current(db, slot)?;
        db.conn().execute(
            "INSERT INTO merge_review_targets (workspace,slot_no,repo,pr,head,base,base_tip,merge_base)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(workspace,slot_no) DO UPDATE SET
                repo=excluded.repo, pr=excluded.pr, head=excluded.head, base=excluded.base,
                base_tip=excluded.base_tip, merge_base=excluded.merge_base",
            params![slot.workspace, slot.slot_no, slot.repo, slot.pr, slot.head_sha, slot.base, base_tip, merge_base],
        )?;
        demote_unreviewed(db, &slot.workspace, slot.slot_no, now)
    })
}

pub(crate) fn invalidate_review_base(
    db: &Db,
    slot: &Slot,
    observation: ReviewObservation,
    now: f64,
) -> Result<(), Error> {
    db.atomically(|| {
        observation.require_current(db, slot)?;
        clear_review_base(db, slot)?;
        demote_unreviewed(db, &slot.workspace, slot.slot_no, now)
    })
}

fn clear_review_base(db: &Db, slot: &Slot) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM merge_review_targets WHERE workspace=?1 AND slot_no=?2",
        params![slot.workspace, slot.slot_no],
    )?;
    Ok(())
}

struct LatestReceipt {
    run_id: String,
    review: SelfReview,
    recorded: bool,
}

fn latest_receipt(db: &Db, key: &str, slot: &Slot) -> Result<Option<LatestReceipt>, Error> {
    let row = db.conn().query_row(
        "SELECT r.run_id, r.head, r.tool, r.findings, r.summary, r.owner, r.received_ts, r.recorded_ts
           FROM merge_current_owner_reviews r JOIN merge_slot q USING (workspace, slot_no)
          WHERE r.workspace=?1 AND r.slot_no=?2 AND q.repo=?3 AND q.pr=?4 AND q.head_sha=?5 AND q.base=?6
            AND r.owner=?7",
        params![key, slot.slot_no, slot.repo, slot.pr, slot.head_sha, slot.base, slot.session],
        |r| {
            Ok((
                r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?,
                r.get::<_, f64>(6)?, r.get::<_, Option<f64>>(7)?,
            ))
        },
    ).optional()?;
    row.map(
        |(run_id, sha, tool, findings, summary, session, received, recorded)| {
            Ok(LatestReceipt {
                run_id,
                review: SelfReview {
                    sha,
                    tool: ReviewTool::parse(&tool)?,
                    findings,
                    summary,
                    session,
                    ts: recorded.unwrap_or(received),
                },
                recorded: recorded.is_some(),
            })
        },
    )
    .transpose()
}

/// The newest authenticated review: findings block immediately; a clean receipt needs `merge_review`.
pub fn self_review_on(db: &Db, key: &str, slot: &Slot) -> Result<Option<SelfReview>, Error> {
    Ok(latest_receipt(db, key, slot)?
        .filter(|r| r.recorded || r.review.findings > 0)
        .map(|r| r.review))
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

/// What a reader shows for the attached target's authenticated review.
pub fn self_review_label(db: &Db, key: &str, slot: &Slot) -> Result<String, Error> {
    if slot.pr.is_none() {
        return Ok("not attached".to_owned());
    }
    Ok(match latest_receipt(db, key, slot)? {
        Some(r) if r.recorded || r.review.findings > 0 => described(&r.review),
        Some(_) => format!(
            "review complete on {}; awaiting merge_review",
            short(&slot.head_sha)
        ),
        None => format!("none on {}", short(&slot.head_sha)),
    })
}

pub(crate) fn self_review_passes(db: &Db, key: &str, slot: &Slot) -> Result<bool, Error> {
    Ok(self_review_on(db, key, slot)?.is_some_and(|r| r.findings == 0))
}

const OWN_REVIEW: &str = "use `merge_review_start` with `omp-review` on that exact head and merge base, then record it with `merge_review`";

/// What the slot's owner must do before the current head can pass the review gate.
pub(super) fn self_review_problem(
    db: &Db,
    key: &str,
    slot: &Slot,
) -> Result<Option<String>, Error> {
    let head = short(&slot.head_sha);
    if let Some(latest) = latest_receipt(db, key, slot)? {
        let r = latest.review;
        if r.findings == 0 {
            return Ok((!latest.recorded).then(|| {
                format!(
                    "authenticated review complete on {head}: record it with `merge_review` (`tool: {}`, `findings: 0`)",
                    r.tool.as_str()
                )
            }));
        }
        let plural = if r.findings == 1 { "" } else { "s" };
        return Ok(Some(format!(
            "the authenticated review on {head} (by {}) left {} finding{plural} open: \
             address them and rerun the owner review",
            r.session, r.findings
        )));
    }
    Ok(Some(format!(
        "no authenticated review on {head}: {OWN_REVIEW}"
    )))
}

pub(super) fn self_review_refusal(db: &Db, key: &str, slot: &Slot) -> Result<Option<Error>, Error> {
    Ok(self_review_problem(db, key, slot)?
        .map(|reason| Error::refused(format!("slot {}: {reason}", slot.label()))))
}

/// An attached, unheld preparing slot can get its owner review while CI runs.
pub(crate) fn review_missing(db: &Db, key: &str, slot: &Slot) -> Result<Option<String>, Error> {
    if slot.state != SlotState::Preparing
        || slot.hold.is_some()
        || slot.pr.is_none()
        || crate::merge::train::carrying_slot(db, key, slot.slot_no)?.is_some()
    {
        return Ok(None);
    }
    self_review_problem(db, key, slot)
}

#[cfg(test)]
pub(crate) const TEST_REVIEW_BASE_TIP: &str = "ba5eba5eba5eba5eba5eba5eba5eba5eba5eba5e";
#[cfg(test)]
pub(crate) const TEST_REVIEW_BASE: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    reason = "fixture times are finite nonnegative Unix seconds within Jiff's range"
)]
pub(crate) fn test_seed_review_receipt(
    db: &Db,
    key: &str,
    slot: &Slot,
    r: &NewSelfReview<'_>,
    now: f64,
) -> Result<(), Error> {
    db.atomically(|| {
        let id = db.conn().query_row(
            "SELECT COALESCE(MAX(id), 0) + 1 FROM merge_owner_review_admissions",
            [],
            |r| r.get::<_, i64>(0),
        )?;
        let at = std::time::Duration::try_from_secs_f64(now).unwrap();
        let completed = jiff::Timestamp::new(
            i64::try_from(at.as_secs()).unwrap(),
            i32::try_from(at.subsec_nanos()).unwrap(),
        )
        .unwrap()
        .to_string();
        test_observe_review_base(db, slot, TEST_REVIEW_BASE, now)?;
        let receipt = test_receipt(slot, r, id, completed);
        test_admit_review(db, key, r.session, &receipt, now)?;
        accept_review_receipt(db, key, r.session, &receipt, now)
    })
}

#[cfg(test)]
fn test_admit_review(
    db: &Db,
    key: &str,
    owner: &str,
    receipt: &OwnerReviewReceipt,
    now: f64,
) -> Result<(), Error> {
    let target = owner_review_target(db, key, owner, &receipt.repository, receipt.pull_request)?;
    let request = OwnerReviewRequest {
        workspace: key.to_owned(),
        repository: receipt.repository.clone(),
        pull_request: receipt.pull_request,
        method: receipt.method,
        slot_no: target.slot_no,
        head: receipt.head.clone(),
        merge_base: receipt.merge_base.clone(),
        incarnation: target.incarnation,
        epoch: target.epoch,
    };
    admit_owner_review(db, owner, &request, &receipt.run_id, now)
}

#[cfg(test)]
fn test_observe_review_base(db: &Db, slot: &Slot, merge_base: &str, now: f64) -> Result<(), Error> {
    let observation = ReviewObservation::begin(db, slot)?
        .ok_or_else(|| Error::internal("the fixture slot must have an attached PR"))?;
    observe_review_base(db, slot, observation, TEST_REVIEW_BASE_TIP, merge_base, now)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "the test slot must have an attached PR")]
fn test_receipt(
    slot: &Slot,
    r: &NewSelfReview<'_>,
    id: i64,
    completed: String,
) -> OwnerReviewReceipt {
    OwnerReviewReceipt {
        version: 1,
        run_id: format!("abcd0000-0000-4000-8000-{id:012x}"),
        session_id: "abcd0000-0000-4000-8000-000000000001".to_owned(),
        method: match r.tool {
            ReviewTool::OmpReview => OwnerReviewMethod::OmpReview,
            ReviewTool::Ocr => OwnerReviewMethod::OcrDelegate,
        },
        repository: slot.repo.clone(),
        pull_request: slot.pr.unwrap(),
        head: r.sha.to_owned(),
        merge_base: TEST_REVIEW_BASE.to_owned(),
        started_at: completed.clone(),
        completed_at: completed,
        verdict: if r.findings == 0 {
            OwnerReviewVerdict::Clean
        } else {
            OwnerReviewVerdict::Findings
        },
        open_findings: r.findings,
        summary: r.summary.to_owned(),
    }
}

#[cfg(test)]
pub(crate) fn test_record_review(
    db: &Db,
    key: &str,
    slot: &Slot,
    r: &NewSelfReview<'_>,
    now: f64,
) -> Result<SelfReview, Error> {
    test_seed_review_receipt(db, key, slot, r, now)?;
    record_self_review(db, key, slot, TEST_REVIEW_BASE, r, now)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "assert that the queried fixture slot, receipt, or status message exists"
    )]

    use super::super::rows::slot_of_no;
    use super::*;

    const KEY: &str = "/w";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const OTHER_BASE: &str = "dddddddddddddddddddddddddddddddddddddddd";
    const OTHER_TIP: &str = "2222222222222222222222222222222222222222";

    fn attached() -> Result<(Db, Slot), Error> {
        let db = overlord_db::testdb();
        let slot = attach(&db)?;
        Ok((db, slot))
    }

    fn attach(db: &Db) -> Result<Slot, Error> {
        db.conn().execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
             INSERT INTO sessions (workspace, name, created_ts) VALUES ('/w', 'Ann', 0), ('/w', 'Bob', 0);
             INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/w', 'fix', 'Ann', 0);",
        )?;
        db.conn().execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES ('/w', 1, 'o/r', 'main', 'fix', 'Ann', 2, ?1, 'preparing', 0, 0)",
            [HEAD],
        )?;
        Ok(slot_of_no(db, KEY, 1)?.unwrap())
    }

    fn claim() -> NewSelfReview<'static> {
        NewSelfReview {
            sha: HEAD,
            tool: ReviewTool::OmpReview,
            findings: 0,
            summary: "owner claim",
            session: "Ann",
        }
    }

    #[test]
    fn reopening_preserves_pending_received_and_recorded_review_outcomes() -> Result<(), Error> {
        let world = overlord_testkit::World::new();
        let state = overlord_core::state::StateDir::resolve(&world.env)?;
        let db_path = state.path().join("review-test.db");
        let db = Db::open(&db_path, &world.env)?;
        let slot = attach(&db)?;
        test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
        drop(db);

        let db = Db::open(&db_path, &world.env)?;
        let slot = slot_of_no(&db, KEY, 1)?.unwrap();
        assert!(self_review_passes(&db, KEY, &slot)?);
        assert_eq!(
            self_review_on(&db, KEY, &slot)?.map(|review| review.ts),
            Some(10.0)
        );
        let receipt = test_receipt(&slot, &claim(), 2, "1970-01-01T00:00:11Z".into());
        test_admit_review(&db, KEY, "Ann", &receipt, 11.0)?;
        drop(db);

        let db = Db::open(&db_path, &world.env)?;
        assert!(!self_review_passes(&db, KEY, &slot)?);
        assert!(record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &claim(), 12.0).is_err());
        accept_review_receipt(&db, KEY, "Ann", &receipt, 13.0)?;
        drop(db);

        let db = Db::open(&db_path, &world.env)?;
        assert!(!self_review_passes(&db, KEY, &slot)?);
        record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &claim(), 14.0)?;
        assert!(self_review_passes(&db, KEY, &slot)?);
        test_observe_review_base(&db, &slot, OTHER_BASE, 15.0)?;
        assert!(!self_review_passes(&db, KEY, &slot)?);
        Ok(())
    }

    #[test]
    fn late_comparison_cannot_replace_or_clear_a_newer_review_target() -> Result<(), Error> {
        let world = overlord_testkit::World::new();
        let state = overlord_core::state::StateDir::resolve(&world.env)?;
        let db_path = state.path().join("review-order.db");
        let db = Db::open(&db_path, &world.env)?;
        let cli = Db::open(&db_path, &world.env)?;
        let slot = attach(&db)?;
        test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
        db.conn().execute(
            "UPDATE merge_slot SET state='called', called_ts=11, expires_ts=100, call_ttl_minutes=2",
            [],
        )?;

        let older = ReviewObservation::begin(&db, &slot)?.unwrap();
        assert!(prepare_review_base(&db, &slot, older, OTHER_TIP)?.is_none());
        let newer = ReviewObservation::begin(&cli, &slot)?.unwrap();
        assert!(prepare_review_base(&cli, &slot, newer, TEST_REVIEW_BASE_TIP)?.is_none());
        observe_review_base(
            &cli,
            &slot,
            newer,
            TEST_REVIEW_BASE_TIP,
            TEST_REVIEW_BASE,
            12.0,
        )?;

        assert!(observe_review_base(&db, &slot, older, OTHER_TIP, OTHER_BASE, 13.0).is_err());
        assert_eq!(
            observed_merge_base(&db, &slot, TEST_REVIEW_BASE_TIP)?.as_deref(),
            Some(TEST_REVIEW_BASE)
        );
        assert!(invalidate_review_base(&db, &slot, older, 14.0).is_err());
        assert!(self_review_passes(&db, KEY, &slot)?);
        assert_eq!(slot_of_no(&db, KEY, 1)?.unwrap().state, SlotState::Called);
        Ok(())
    }

    #[test]
    fn new_unresolved_base_hides_the_prior_receipt_and_blocks_older_snapshots() -> Result<(), Error>
    {
        let (db, slot) = attached()?;
        test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
        let older = ReviewObservation::begin(&db, &slot)?.unwrap();
        let newer = ReviewObservation::begin(&db, &slot)?.unwrap();

        // This read is already fenced out even though its old comparison is still cached.
        assert!(prepare_review_base(&db, &slot, older, TEST_REVIEW_BASE_TIP).is_err());
        assert!(prepare_review_base(&db, &slot, newer, OTHER_TIP)?.is_none());
        assert!(review_merge_base(&db, &slot)?.is_none());
        assert!(!self_review_passes(&db, KEY, &slot)?);
        assert!(
            observe_review_base(
                &db,
                &slot,
                older,
                TEST_REVIEW_BASE_TIP,
                TEST_REVIEW_BASE,
                11.0
            )
            .is_err()
        );

        invalidate_review_base(&db, &slot, newer, 12.0)?;
        assert!(
            observe_review_base(
                &db,
                &slot,
                older,
                TEST_REVIEW_BASE_TIP,
                TEST_REVIEW_BASE,
                13.0
            )
            .is_err()
        );
        assert!(owner_review_target(&db, KEY, "Ann", "o/r", 2).is_err());
        Ok(())
    }

    #[test]
    fn a_head_that_moves_away_and_back_rejects_the_original_comparison() -> Result<(), Error> {
        let (db, slot) = attached()?;
        let original = ReviewObservation::begin(&db, &slot)?.unwrap();
        assert!(prepare_review_base(&db, &slot, original, TEST_REVIEW_BASE_TIP)?.is_none());
        for head in [OTHER_TIP, HEAD] {
            db.conn().execute(
                "UPDATE merge_slot SET head_sha=?1 WHERE workspace=?2 AND slot_no=?3",
                params![head, KEY, slot.slot_no],
            )?;
        }
        assert!(
            observe_review_base(
                &db,
                &slot,
                original,
                TEST_REVIEW_BASE_TIP,
                TEST_REVIEW_BASE,
                11.0
            )
            .is_err()
        );
        assert!(owner_review_target(&db, KEY, "Ann", "o/r", 2).is_err());
        Ok(())
    }

    #[test]
    fn recording_a_review_rechecks_its_verified_merge_base() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_observe_review_base(&db, &slot, TEST_REVIEW_BASE, 10.0)?;
        let verified = review_merge_base(&db, &slot)?.unwrap();

        // A different base is observed and reviewed after the recorder's check.
        let observation = ReviewObservation::begin(&db, &slot)?.unwrap();
        observe_review_base(&db, &slot, observation, OTHER_TIP, OTHER_BASE, 11.0)?;
        let mut receipt = test_receipt(&slot, &claim(), 1, "1970-01-01T00:00:12.000Z".into());
        receipt.merge_base = OTHER_BASE.to_owned();
        test_admit_review(&db, KEY, "Ann", &receipt, 12.0)?;
        accept_review_receipt(&db, KEY, "Ann", &receipt, 12.0)?;

        assert!(record_self_review(&db, KEY, &slot, &verified, &claim(), 13.0).is_err());
        assert!(!self_review_passes(&db, KEY, &slot)?);
        record_self_review(&db, KEY, &slot, OTHER_BASE, &claim(), 14.0)?;
        assert!(self_review_passes(&db, KEY, &slot)?);
        Ok(())
    }

    #[test]
    fn exact_agent_claims_and_legacy_rows_cannot_supply_a_review() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_observe_review_base(&db, &slot, TEST_REVIEW_BASE, 10.0)?;
        db.conn().execute(
            "INSERT INTO merge_self_reviews (workspace, repo, pr, sha, tool, findings, summary, session, ts)
             VALUES ('/w', 'o/r', 2, ?1, 'omp-review', 0, 'old claim', 'Ann', 1)",
            [HEAD],
        )?;
        assert!(record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &claim(), 11.0).is_err());
        assert!(!self_review_passes(&db, KEY, &slot)?);
        assert!(
            review_missing(&db, KEY, &slot)?
                .unwrap()
                .contains("no authenticated review")
        );

        let report = NewSelfReview {
            summary: "trusted summary",
            ..claim()
        };
        test_seed_review_receipt(&db, KEY, &slot, &report, 12.0)?;
        assert!(
            review_missing(&db, KEY, &slot)?
                .unwrap()
                .contains("review complete")
        );
        assert!(!self_review_passes(&db, KEY, &slot)?);
        let mismatched_tool = NewSelfReview {
            tool: ReviewTool::Ocr,
            ..claim()
        };
        assert!(
            record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &mismatched_tool, 13.0).is_err()
        );
        let review = record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &claim(), 14.0)?;
        assert_eq!(review.summary, "trusted summary");
        assert!(self_review_passes(&db, KEY, &slot)?);
        Ok(())
    }

    #[test]
    fn pending_admission_masks_an_old_clean_and_demotes_ready_or_called_slots() -> Result<(), Error>
    {
        for (state, called, expires, ttl) in [
            ("ready", None, None, None),
            ("called", Some(11), Some(100), Some(2)),
        ] {
            let (db, slot) = attached()?;
            test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
            db.conn().execute(
                "UPDATE merge_slot SET state=?1, called_ts=?2, expires_ts=?3, call_ttl_minutes=?4",
                params![state, called, expires, ttl],
            )?;
            let receipt = test_receipt(&slot, &claim(), 2, "1970-01-01T00:00:12Z".into());
            test_admit_review(&db, KEY, "Ann", &receipt, 12.0)?;

            let current = slot_of_no(&db, KEY, 1)?.unwrap();
            assert_eq!(current.state, SlotState::Preparing);
            assert!(current.called_ts.is_none());
            assert!(current.expires_ts.is_none());
            assert!(current.call_ttl_minutes.is_none());
            assert!(!self_review_passes(&db, KEY, &current)?);
            assert!(
                record_self_review(&db, KEY, &current, TEST_REVIEW_BASE, &claim(), 13.0).is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn newer_findings_outrank_delayed_clean_even_with_skewed_clocks() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_observe_review_base(&db, &slot, TEST_REVIEW_BASE, 10.0)?;
        let clean = test_receipt(&slot, &claim(), 1, "1970-01-02T00:00:00Z".into());
        let report = NewSelfReview {
            findings: 2,
            summary: "found a bug",
            ..claim()
        };
        let mut findings = test_receipt(&slot, &report, 2, "1970-01-01T00:00:01Z".into());
        findings.started_at = "1970-01-01T00:00:02Z".into();
        test_admit_review(&db, KEY, "Ann", &clean, 30.0)?;
        test_admit_review(&db, KEY, "Ann", &findings, 20.0)?;
        accept_review_receipt(&db, KEY, "Ann", &findings, 40.0)?;
        accept_review_receipt(&db, KEY, "Ann", &clean, 50.0)?;

        let current = self_review_on(&db, KEY, &slot)?.unwrap();
        assert_eq!(current.findings, 2);
        assert_eq!(current.summary, "found a bug");
        assert!(record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &claim(), 60.0).is_err());
        assert!(!self_review_passes(&db, KEY, &slot)?);
        Ok(())
    }

    #[test]
    fn ingress_requires_the_observed_exact_target_and_cannot_replay_a_run_as_clean()
    -> Result<(), Error> {
        let (db, slot) = attached()?;
        let report = NewSelfReview {
            findings: 1,
            ..claim()
        };
        let mut receipt = test_receipt(&slot, &report, 1, "1970-01-01T00:00:10.000Z".into());
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0).is_err());
        test_observe_review_base(&db, &slot, TEST_REVIEW_BASE, 10.0)?;
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0).is_err());
        test_admit_review(&db, KEY, "Ann", &receipt, 10.0)?;
        assert!(accept_review_receipt(&db, KEY, "Bob", &receipt, 10.0).is_err());
        receipt.method = OwnerReviewMethod::OcrDelegate;
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0).is_err());
        receipt.method = OwnerReviewMethod::OmpReview;

        receipt.merge_base = OTHER_BASE.to_owned();
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0).is_err());
        let observation = ReviewObservation::begin(&db, &slot)?.unwrap();
        observe_review_base(&db, &slot, observation, OTHER_TIP, OTHER_BASE, 10.0)?;
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0).is_err());
        test_observe_review_base(&db, &slot, TEST_REVIEW_BASE, 10.0)?;
        receipt.merge_base = TEST_REVIEW_BASE.to_owned();
        receipt.head = OTHER_BASE.to_owned();
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0).is_err());
        receipt.head = HEAD.to_owned();
        accept_review_receipt(&db, KEY, "Ann", &receipt, 10.0)?;

        receipt.completed_at = "1970-01-01T00:00:11.000Z".into();
        receipt.verdict = OwnerReviewVerdict::Clean;
        receipt.open_findings = 0;
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 11.0).is_err());
        assert_eq!(self_review_on(&db, KEY, &slot)?.unwrap().findings, 1);
        Ok(())
    }

    #[test]
    fn base_and_assignment_changes_make_previously_recorded_receipts_stale() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
        test_observe_review_base(&db, &slot, OTHER_BASE, 11.0)?;
        assert!(!self_review_passes(&db, KEY, &slot)?);
        assert!(record_self_review(&db, KEY, &slot, OTHER_BASE, &claim(), 12.0).is_err());

        test_record_review(&db, KEY, &slot, &claim(), 13.0)?;
        let prior = owner_review_target(&db, KEY, "Ann", "o/r", 2)?;
        db.conn().execute_batch(
            "UPDATE subjects SET session='Bob' WHERE slug='fix';
             UPDATE subjects SET session='Ann' WHERE slug='fix';",
        )?;
        let current = owner_review_target(&db, KEY, "Ann", "o/r", 2)?;
        assert_ne!(prior, current);
        assert!(record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &claim(), 14.0).is_err());
        assert!(!self_review_passes(&db, KEY, &slot)?);
        Ok(())
    }

    #[test]
    fn returning_to_the_same_owner_does_not_rebind_a_pending_run() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_observe_review_base(&db, &slot, TEST_REVIEW_BASE, 10.0)?;
        let receipt = test_receipt(&slot, &claim(), 1, "1970-01-01T00:00:14Z".into());
        test_admit_review(&db, KEY, "Ann", &receipt, 11.0)?;

        crate::store::tickets::unassign(&db, KEY, "fix", 12.0)?;
        crate::store::tickets::assign(&db, KEY, "fix", "Ann", 13.0)?;
        assert!(accept_review_receipt(&db, KEY, "Ann", &receipt, 14.0).is_err());
        Ok(())
    }

    #[test]
    fn returning_to_the_same_session_cannot_keep_its_old_call() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
        db.conn().execute(
            "UPDATE merge_slot SET state='called', called_ts=11, expires_ts=100, call_ttl_minutes=2",
            [],
        )?;

        crate::store::tickets::unassign(&db, KEY, "fix", 12.0)?;
        let unassigned = slot_of_no(&db, KEY, 1)?.unwrap();
        assert_eq!(unassigned.state, SlotState::Preparing);
        assert!(unassigned.called_ts.is_none());
        assert!(unassigned.expires_ts.is_none());
        assert!(unassigned.call_ttl_minutes.is_none());
        crate::store::tickets::assign(&db, KEY, "fix", "Ann", 13.0)?;

        let current = slot_of_no(&db, KEY, 1)?.unwrap();
        assert_eq!(current.state, SlotState::Preparing);
        let observation = ReviewObservation::begin(&db, &current)?.unwrap();
        assert_eq!(
            prepare_review_base(&db, &current, observation, TEST_REVIEW_BASE_TIP)?.as_deref(),
            Some(TEST_REVIEW_BASE)
        );
        assert!(!self_review_passes(&db, KEY, &current)?);
        Ok(())
    }

    #[test]
    fn renaming_the_assignee_demotes_its_ready_slot() -> Result<(), Error> {
        let (db, slot) = attached()?;
        test_record_review(&db, KEY, &slot, &claim(), 10.0)?;
        db.conn()
            .execute("UPDATE merge_slot SET state='ready'", [])?;

        db.tx(|conn| {
            crate::store::sessions::rename_session(conn, KEY, "Ann", "Anne", 11.0)?;
            conn.execute(
                "UPDATE sessions SET name='Anne' WHERE workspace=?1 AND name='Ann'",
                [KEY],
            )?;
            Ok::<_, Error>(())
        })?;

        let current = slot_of_no(&db, KEY, 1)?.unwrap();
        assert_eq!(current.session, "Anne");
        assert_eq!(current.state, SlotState::Preparing);
        assert!(!self_review_passes(&db, KEY, &current)?);
        Ok(())
    }
}
