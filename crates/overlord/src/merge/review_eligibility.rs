//! Écluse's read-only check of the reviewed tuple it independently tests before landing.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::slots::{
    SlotState, call_held_by_policy, canonical_repo, canonical_sha, observed_merge_base,
    self_review_passes, slot_of_no,
};

pub(crate) struct TestedTarget<'a> {
    repository: &'a str,
    pull_request: i64,
    head: &'a str,
    merge_base: &'a str,
    base_ref: &'a str,
    base_tip: &'a str,
}

impl<'a> TestedTarget<'a> {
    pub(crate) fn new(
        repository: &'a str,
        pull_request: i64,
        head: &'a str,
        merge_base: &'a str,
        base_ref: &'a str,
        base_tip: &'a str,
    ) -> Option<Self> {
        (canonical_repo(repository)
            && pull_request > 0
            && !base_ref.is_empty()
            && [head, merge_base, base_tip].into_iter().all(canonical_sha))
        .then_some(Self {
            repository,
            pull_request,
            head,
            merge_base,
            base_ref,
            base_tip,
        })
    }
}

pub(crate) fn eligible(db: &Db, target: &TestedTarget<'_>) -> Result<bool, Error> {
    // Use one read snapshot, including policy and assignment checks, even with other connections writing.
    let tx = db.conn().unchecked_transaction()?;
    // Establish uniqueness across workspaces before filtering on head, readiness, or receipt.
    let only: Option<(String, i64)> = tx
        .query_row(
            &format!(
                "WITH candidates AS (
                    SELECT workspace, slot_no FROM merge_slot
                     WHERE repo=?1 AND pr=?2 AND state IN {} LIMIT 2
                 )
                 SELECT workspace, slot_no FROM candidates WHERE (SELECT COUNT(*) FROM candidates)=1",
                SlotState::LIVE_SQL
            ),
            params![target.repository, target.pull_request],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((workspace, number)) = only else {
        return Ok(false);
    };
    let Some(slot) = slot_of_no(db, &workspace, number)? else {
        return Ok(false);
    };
    if slot.state != SlotState::Ready
        || slot.hold.is_some()
        || slot.head_sha != target.head
        || slot.base != target.base_ref
    {
        return Ok(false);
    }
    if observed_merge_base(db, &slot, target.base_tip)?.as_deref() != Some(target.merge_base) {
        return Ok(false);
    }
    Ok(self_review_passes(db, &workspace, &slot)?
        && call_held_by_policy(db, &workspace, &slot)?.is_none()
        && super::train::carrying_slot(db, &workspace, number)?.is_none())
}
