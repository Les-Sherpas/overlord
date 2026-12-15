//! Review verdicts (`merge_reviews`), the delta base of a new head, the review gate and the request for a review.

use super::rows::{Slot, SlotState, event, reviewed_slot_of_pr};
use crate::merge::facts::verdict_heads;
use crate::merge::policy::ReviewGate;
use crate::reviewer::requests::{Ask, MergeAsk, open_merge_request, pin_for, request_merge};
use crate::sha::short;
use crate::store::sessions::main_name;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use rusqlite::params;
use serde::{Deserialize, Serialize};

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

/// Take `reviewer` off slot `slot_no`'s review (nothing if another holds it) and log `reviewer-dropped` with `why`.
/// Inside the caller's transaction.
pub fn drop_slot_reviewer(
    db: &Db,
    key: &str,
    slot_no: i64,
    reviewer: &str,
    why: &str,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET reviewer=NULL, updated_ts=?1
         WHERE workspace=?2 AND slot_no=?3 AND reviewer=?4",
        params![now, key, slot_no, reviewer],
    )?;
    event(
        db,
        key,
        slot_no,
        now,
        "reviewer-dropped",
        &format!("{reviewer}: {why}"),
    )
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

/// A slot's review on its head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewState {
    Approved,
    Pending,
    Changes,
}

/// The review gate of a slot's repository: every merge waits on an approving verdict. The gate is still threaded
/// through its readers because `cli/merge.rs` passes it; [`ReviewGate`] has no other value.
pub fn review_gate(_db: &Db, _key: &str, _repo: &str) -> Result<ReviewGate, Error> {
    Ok(ReviewGate::Required)
}

/// The verdict that counts on the slot's head: the newest one on the head itself, from its reviewer or the main
/// session, or on an earlier head the head is a clean rebase of (same patch, no conflict: nothing the reviewer judged
/// changed); a verdict was recorded by the reviewer then assigned or the main session, so it keeps its value.
pub fn counted_verdict(db: &Db, key: &str, slot: &Slot) -> Result<Option<Review>, Error> {
    let Some(pr) = slot.pr else {
        return Ok(None);
    };
    let main_session = main_name(db, key)?;
    let mut best: Option<Review> = None;
    for sha in verdict_heads(db, key, &slot.repo, pr, &slot.head_sha)? {
        let Some(v) = verdict_on(db, key, &slot.repo, pr, &sha)? else {
            continue;
        };
        let own_head = sha == slot.head_sha;
        if own_head
            && Some(v.reviewer.as_str()) != slot.reviewer.as_deref()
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
pub fn review_state(
    db: &Db,
    key: &str,
    slot: &Slot,
    gate: ReviewGate,
) -> Result<ReviewState, Error> {
    let ReviewGate::Required = gate;
    Ok(match counted_verdict(db, key, slot)?.map(|v| v.verdict) {
        Some(Verdict::Approved) => ReviewState::Approved,
        Some(Verdict::Changes) => ReviewState::Changes,
        None => ReviewState::Pending,
    })
}

/// What a reader shows: `approved (abc1234)`, `changes (Name)`, `pending (Name)`, `waiting for a reviewer`, or `not
/// attached` for a slot with no pull request.
pub fn review_label(db: &Db, key: &str, slot: &Slot, gate: ReviewGate) -> Result<String, Error> {
    let ReviewGate::Required = gate;
    if slot.pr.is_none() {
        return Ok("not attached".to_owned());
    }
    Ok(match counted_verdict(db, key, slot)? {
        Some(v) if v.verdict == Verdict::Approved && v.sha == slot.head_sha => {
            format!("approved ({})", short(&slot.head_sha))
        }
        Some(v) if v.verdict == Verdict::Approved => {
            format!("approved ({}, as {})", short(&slot.head_sha), short(&v.sha))
        }
        Some(v) => format!("changes ({})", v.reviewer),
        None => match slot.reviewer.as_deref() {
            None => "waiting for a reviewer".to_owned(),
            Some(who) => format!("pending ({who})"),
        },
    })
}

fn review_ask(db: &Db, key: &str, slot: &Slot, delta: Option<&DeltaBase>) -> Result<Ask, Error> {
    let (name, pr) = match slot.pr {
        Some(pr) => (slot.name(), pr),
        None => (slot.name(), 0),
    };
    let waits = if slot.state == SlotState::Merged {
        "was called ahead of its review (a low-risk head) and has merged: your verdict follows it. `changes` opens a \
         follow-up task for its session, and `severe: true` with it also opens a revert pull request, so use it only \
         for a defect a revert must undo."
    } else {
        "waits on your review before the orchestrator calls its slot (a low-risk head may merge before your verdict; it \
         is still reviewed)."
    };
    let carried = crate::merge::train::carried_prs(db, key, &slot.repo, pr)?;
    let train = if carried.is_empty() {
        String::new()
    } else {
        format!(
            " It is a merge train carrying {}: this one review of its diff covers every pull request it carries. \
             Their earlier verdicts stand, and none is reviewed apart.",
            crate::merge::train::pr_list(&carried)
        )
    };
    let verdict = format!(
        "Call your tool `review_verdict` with `repo` `{}`, `pr` {pr}, `sha` `{}`, and `approve: true` with `note` what \
         you checked, or `changes: true` with `note` the findings.",
        slot.repo, slot.head_sha
    );
    let Some(delta) = delta else {
        return Ok(Ask {
            subject: format!("[{}] review: {name} {}", slot.slug, short(&slot.head_sha)),
            body: format!(
                "`{name}` {waits}{train}\n\nReview {}.\n\n{verdict}",
                short(&slot.head_sha)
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
        subject: format!(
            "[{}] delta review: {name} {}",
            slot.slug,
            short(&slot.head_sha)
        ),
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
            head = short(&slot.head_sha),
            approved_short = short(approved),
            reviewer = delta.approved.reviewer,
            approved_note = delta.approved.note,
            base = slot.base,
            sha = slot.head_sha,
        ),
    })
}

/// Ask the pool for the review of a slot's head. True when a request was made; none without an attached pull request,
/// on a head already reviewed or already asked for. A head an approval of the pull request precedes is
/// asked a delta review of what changed since that approval ([`delta_base`]); any other head a full one. The pool hands
/// it out once the head's checks are green (`reviewer::requests::assign`).
/// The request waits for the PR's live reviewer (`pin_for`), so a new head never drops it; the pool hands it out on its
/// next dispatch.
pub fn ask_review(
    db: &Db,
    key: &str,
    slot: &Slot,
    gate: ReviewGate,
    now: f64,
) -> Result<bool, Error> {
    let Some(pr) = slot.pr else {
        return Ok(false);
    };
    if review_state(db, key, slot, gate)? != ReviewState::Pending
        || open_merge_request(db, key, &slot.repo, pr, &slot.head_sha)?.is_some()
    {
        return Ok(false);
    }
    let pinned = pin_for(db, key, &slot.repo, pr, slot.reviewer.as_deref())?;
    if slot.reviewer.is_some() && slot.reviewer != pinned {
        reassign_reviewer(db, key, slot.slot_no, None, now)?;
    }
    let author = (!slot.session.is_empty()).then_some(slot.session.as_str());
    let delta = delta_base(db, key, &slot.repo, pr, &slot.head_sha)?;
    request_merge(
        db,
        key,
        MergeAsk {
            slug: &slot.slug,
            repo: &slot.repo,
            pr,
            sha: &slot.head_sha,
            author,
            pinned: pinned.as_deref(),
            delta_from: delta.as_ref().map(|d| d.approved.sha.as_str()),
        },
        &review_ask(db, key, slot, delta.as_ref())?,
        now,
    )?;
    Ok(true)
}

/// Ask the review of `repo#pr`'s live slot; nothing for a pull request no live slot holds. Only tests ask by pull
/// request; production code asks by slot ([`ask_review`]).
#[cfg(test)]
pub fn ask_review_of_pr(db: &Db, key: &str, repo: &str, pr: i64, now: f64) -> Result<bool, Error> {
    let Some(slot) = super::rows::slot_of_pr(db, key, repo, pr)? else {
        return Ok(false);
    };
    let gate = review_gate(db, key, &slot.repo)?;
    ask_review(db, key, &slot, gate, now)
}
