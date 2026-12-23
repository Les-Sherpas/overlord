//! Holds and retirement are writer-side authorization, not facts inferred from the current GitHub head.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{Train, assembling_of};
use crate::merge::{
    repo_moves::fence_repo,
    slots::{Slot, SlotState, event, event_kind, slot_of_no},
};

const DECLARED_BRANCH: &str = "train-output-branch";
const RETIRED_PR: &str = "held-train-retired-pr";
const RETIRED_BRANCH: &str = "held-train-retired-branch";
const LAND_DISPATCHED: &str = "land-dispatched";
pub(super) const RETIRED: &str = "train ended after a held carriage left; use the original pull requests, not this combined output";

fn slot_repo(db: &Db, slot: &Slot) -> Result<String, Error> {
    fence_repo(db, &slot.workspace, &slot.repo, Some(slot.slot_no))
}

/// Bind one output, not every ticket owned by the driver.
pub(super) fn record_declared_branch_in(
    db: &Db,
    train: &Train,
    named: Option<&str>,
    slots: &[Slot],
    now: f64,
) -> Result<(), Error> {
    let owned: Option<String> = db
        .conn()
        .query_row(
            "SELECT min(slug) FROM subjects WHERE workspace=?1 AND session=?2 AND closed_ts IS NULL
         HAVING count(*)=1",
            params![train.workspace, train.driver],
            |r| r.get(0),
        )
        .optional()?;
    let branch = named
        .map(str::to_owned)
        .or_else(|| {
            owned
                .as_deref()
                .or_else(|| {
                    slots
                        .iter()
                        .rev()
                        .find(|s| s.session == train.driver)
                        .map(|s| s.slug.as_str())
                })
                .map(|slug| format!("train/{slug}"))
        })
        .ok_or_else(|| {
            Error::refused("name the driver's dedicated output with `--branch train/<slug>`")
        })?;
    if !branch.starts_with("train/") || branch.len() == "train/".len() {
        return Err(Error::refused(
            "a declared train's output branch must be `train/<slug>`",
        ));
    }
    let repo = fence_repo(db, &train.workspace, &train.repo, None)?;
    if branch_retired(db, &repo, &branch)? {
        return Err(Error::refused(RETIRED));
    }
    let carried: bool = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train_member m JOIN task_links l
         ON l.workspace=m.workspace AND l.slot_no=m.slot_no
         WHERE m.ended_ts IS NULL AND m.repo=?1 AND l.branch=?2)",
        params![train.repo, branch],
        |r| r.get(0),
    )?;
    if carried {
        return Err(Error::refused(format!(
            "train output branch `{branch}` rides another train"
        )));
    }
    let in_use: bool = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train t JOIN merge_event e ON e.workspace=t.workspace AND e.slot_no=-t.id
         WHERE t.repo=?1 AND t.id<>?2 AND t.state IN ('assembling','live') AND e.kind=?3 AND e.detail=?4)",
        params![train.repo, train.id, DECLARED_BRANCH, branch], |r| r.get(0),
    )?;
    if in_use {
        return Err(Error::refused(format!(
            "train output branch `{branch}` already belongs to an open train"
        )));
    }
    event(
        db,
        &train.workspace,
        -train.id,
        now,
        DECLARED_BRANCH,
        &branch,
    )
}

/// A declared train's branch is an identity even before its PR can list its ordered members.
pub(crate) fn declared_output(db: &Db, slot: &Slot, branch: &str) -> Result<bool, Error> {
    if !branch.starts_with("train/") {
        return Ok(false);
    }
    let Some(train) = assembling_of(db, &slot.workspace, &slot.repo, &slot.base, &slot.session)?
    else {
        return Ok(false);
    };
    crate::merge::slots::event_logged(db, &slot.workspace, -train.id, DECLARED_BRANCH, branch)
}

/// A retired output has no recovery transition. The identities in these events do not join through the old slot,
/// so deleting/repointing a link or slot cannot clear them. Slot zero is the non-slot log for these identities.
pub(super) fn retire_output_in(db: &Db, train: &Train, now: f64) -> Result<(), Error> {
    let repo = fence_repo(db, &train.workspace, &train.repo, train.slot_no)?;
    let mut branches = db.conn().prepare(
        "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=-?2 AND kind=?3
         UNION SELECT branch FROM task_links WHERE workspace=?1 AND slot_no=?4 AND branch IS NOT NULL AND branch<>''",
    )?;
    let branches = branches
        .query_map(
            params![train.workspace, train.id, DECLARED_BRANCH, train.slot_no],
            |r| r.get::<_, String>(0),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut prs = std::collections::BTreeSet::new();
    if let Some(pr) = train.train_pr {
        prs.insert(pr);
    }
    let mut aliases = db.conn().prepare(
        "SELECT DISTINCT pr FROM task_links WHERE branch=?1 AND pr IS NOT NULL
           AND coalesce('id:' || repo_id, lower(repo))=?2",
    )?;
    for branch in branches {
        event(
            db,
            &train.workspace,
            0,
            now,
            RETIRED_BRANCH,
            &format!("{repo} {branch}"),
        )?;
        prs.extend(
            aliases
                .query_map(params![branch, repo], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    for pr in prs {
        event(
            db,
            &train.workspace,
            0,
            now,
            RETIRED_PR,
            &format!("{repo}#{pr}"),
        )?;
        pause_pr_in(db, &train.workspace, &train.repo, pr, RETIRED, now)?;
    }
    Ok(())
}

fn branch_retired(db: &Db, repo: &str, branch: &str) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=?1 AND detail=?2 || ' ' || ?3)",
        params![RETIRED_BRANCH, repo, branch],
        |r| r.get(0),
    )?)
}

pub(crate) fn refuse_retired_attachment(db: &Db, slot: &Slot, branch: &str) -> Result<(), Error> {
    if branch_retired(db, &slot_repo(db, slot)?, branch)? || retired_slot(db, slot)? {
        return Err(Error::refused(format!("{}: {RETIRED}", slot.name())));
    }
    Ok(())
}

pub(super) fn retired_slot(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE
           (kind=?1 AND detail=?2 || '#' || ?3) OR
           (kind=?4 AND detail IN (SELECT ?2 || ' ' || branch FROM task_links
                                   WHERE workspace=?5 AND slot_no=?6)))",
        params![
            RETIRED_PR,
            slot_repo(db, slot)?,
            slot.pr,
            RETIRED_BRANCH,
            slot.workspace,
            slot.slot_no
        ],
        |r| r.get(0),
    )?)
}

/// Record the native dispatch before the request, even for an ordinary slot that might acquire carriages later.
pub(crate) fn record_land_dispatch_in(db: &Db, slot: &Slot, now: f64) -> Result<(), Error> {
    if let Some(pr) = slot.pr {
        let identity = format!("{}#{pr}", slot_repo(db, slot)?);
        if !crate::merge::slots::event_logged(
            db,
            &slot.workspace,
            slot.slot_no,
            LAND_DISPATCHED,
            &identity,
        )? {
            event(
                db,
                &slot.workspace,
                slot.slot_no,
                now,
                LAND_DISPATCHED,
                &identity,
            )?;
        }
    }
    Ok(())
}

pub(super) fn land_dispatched(db: &Db, slot: &Slot) -> Result<bool, Error> {
    let Some(pr) = slot.pr else { return Ok(false) };
    if crate::merge::ecluse::admission_dispatched(db, slot, pr)? {
        return Ok(true);
    }
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=?1 AND detail=?5 || '#' || ?3
         UNION ALL SELECT 1 FROM merge_slot s JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.repo=lower(?2) AND s.pr=?3 AND e.kind=?4)",
        params![LAND_DISPATCHED, slot.repo, pr, crate::merge::land::MERGED, slot_repo(db, slot)?], |r| r.get(0),
    )?)
}

fn hold_reason(row: &rusqlite::Row<'_>) -> rusqlite::Result<String> {
    if row.get::<_, bool>(0)? {
        let holder: String = row.get(2)?;
        let reason: String = row.get(3)?;
        Ok(format!(
            "slot #{} is held by {holder}: {reason}",
            row.get::<_, i64>(1)?
        ))
    } else {
        Ok("this pull request or a carriage is held in another workspace".to_owned())
    }
}

// A held cancelled carriage must still be recognized by its own departure; a cancelled duplicate slot is not a
// hold on a different live slot for the same PR.
const HELD_ALIAS: &str =
    "h.hold_reason IS NOT NULL AND ((h.workspace=c.workspace AND h.slot_no=c.slot_no)
    OR (h.repo=c.repo AND h.pr=c.pr AND h.state IN ('preparing','ready','called','expired')))";

pub(super) fn carriage_hold(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT workspace=?1, slot_no, session, hold_reason FROM merge_slot
         WHERE hold_reason IS NOT NULL AND ((workspace=?1 AND slot_no=?2)
           OR (repo=lower(?3) AND pr=?4 AND state IN ('preparing','ready','called','expired')))
         ORDER BY (workspace=?1 AND slot_no=?2) DESC, workspace, slot_no LIMIT 1",
            params![slot.workspace, slot.slot_no, slot.repo, slot.pr],
            hold_reason,
        )
        .optional()?)
}

const OUTPUT_MATCH: &str =
    "t.repo=c.repo AND (t.slot_no=c.slot_no AND t.workspace=c.workspace OR t.train_pr=c.pr OR
    (t.state='assembling' AND EXISTS (
       SELECT 1 FROM merge_event e JOIN task_links l ON e.detail=l.branch
       WHERE e.workspace=t.workspace AND e.slot_no=-t.id AND e.kind='train-output-branch'
         AND l.workspace=c.workspace AND l.slot_no=c.slot_no AND lower(l.repo)=t.repo)))";

pub(super) fn train_output(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM merge_train t JOIN merge_slot c ON {OUTPUT_MATCH}
                                WHERE c.workspace=?1 AND c.slot_no=?2 AND t.state IN ('assembling','live'))"),
        params![slot.workspace, slot.slot_no], |r| r.get(0),
    )?)
}

pub(super) fn output_rides_train(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train_member m
         JOIN merge_slot c ON c.workspace=m.workspace AND c.slot_no=m.slot_no
         WHERE m.ended_ts IS NULL
           AND ((c.workspace=?1 AND c.slot_no=?2) OR (c.repo=?3 AND c.pr=?4)))",
        params![slot.workspace, slot.slot_no, slot.repo, slot.pr],
        |r| r.get(0),
    )?)
}

/// Every landing path asks this under its normal writer. Include held PR aliases and retired outputs, whether
/// submitted directly or through another train. Nested rows from older versions fail closed.
pub(crate) fn hold_blocker(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    let Some(pr) = slot.pr else { return Ok(None) };
    if retired_slot(db, slot)? {
        return Ok(Some(RETIRED.to_owned()));
    }
    if let Some(reason) = carriage_hold(db, slot)? {
        return Ok(Some(reason));
    }
    if let Some(reason) = db
        .conn()
        .query_row(
            &format!(
                "SELECT h.workspace=?1, h.slot_no, h.session, h.hold_reason FROM merge_train t
          JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
          JOIN merge_slot c ON c.workspace=m.workspace AND c.slot_no=m.slot_no
          JOIN merge_slot h ON {HELD_ALIAS}
          WHERE m.ended_ts IS NULL AND ((t.repo=lower(?2) AND (t.train_pr=?3 OR
            (t.state='assembling' AND EXISTS (
              SELECT 1 FROM merge_event e JOIN task_links l ON e.detail=l.branch
              WHERE e.workspace=t.workspace AND e.slot_no=-t.id AND e.kind=?4
                AND l.workspace=?1 AND l.slot_no=?5 AND lower(l.repo)=t.repo))))
            OR (c.repo=lower(?2) AND c.pr=?3))
          ORDER BY (h.workspace=?1) DESC, t.id, m.pos LIMIT 1"
            ),
            params![slot.workspace, slot.repo, pr, DECLARED_BRANCH, slot.slot_no],
            hold_reason,
        )
        .optional()?
    {
        return Ok(Some(reason));
    }
    let forbidden = db.conn().query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM merge_train t
         JOIN merge_slot c ON {OUTPUT_MATCH}
         JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
         JOIN merge_slot carriage ON carriage.workspace=m.workspace AND carriage.slot_no=m.slot_no
         WHERE c.workspace=?1 AND c.slot_no=?2 AND t.state IN ('assembling','live') AND m.ended_ts IS NULL AND (
           EXISTS(SELECT 1 FROM merge_train t JOIN merge_slot c
                     ON c.workspace=carriage.workspace AND c.slot_no=carriage.slot_no AND {OUTPUT_MATCH}
                     WHERE t.state IN ('assembling','live'))
           OR EXISTS(SELECT 1 FROM task_links l JOIN merge_event e
                  ON (e.kind=?3 AND e.detail=coalesce('id:' || l.repo_id, lower(l.repo)) || '#' || l.pr)
                  OR (e.kind=?4 AND e.detail=coalesce('id:' || l.repo_id, lower(l.repo)) || ' ' || l.branch)
                  WHERE l.workspace=carriage.workspace AND l.slot_no=carriage.slot_no)))"),
        params![slot.workspace, slot.slot_no, RETIRED_PR, RETIRED_BRANCH], |r| r.get::<_, bool>(0),
    )?;
    Ok(forbidden.then(|| {
        "this train carries another train or retired output; end the affected train".to_owned()
    }))
}

/// In the hold writer, reject irreversible handoffs and retire all outstanding authorizations for the affected PRs.
pub(crate) fn member_held_in(db: &Db, member: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    let mut stmt = db.conn().prepare(
        "WITH parents AS (
           SELECT DISTINCT t.id,t.workspace,t.slot_no,t.repo,t.state FROM merge_train t
           JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
           JOIN merge_slot c ON c.workspace=m.workspace AND c.slot_no=m.slot_no
           WHERE m.ended_ts IS NULL AND ((c.workspace=?1 AND c.slot_no=?2) OR (c.repo=lower(?3) AND c.pr=?4))
         )
         SELECT workspace, slot_no FROM parents
         UNION SELECT l.workspace, l.slot_no FROM parents p
         JOIN merge_event e ON e.workspace=p.workspace AND e.slot_no=-p.id AND e.kind=?5
         JOIN task_links l ON lower(l.repo)=p.repo AND l.branch=e.detail
         WHERE p.state='assembling' AND l.slot_no IS NOT NULL",
    )?;
    let parents = stmt
        .query_map(
            params![
                member.workspace,
                member.slot_no,
                member.repo,
                member.pr,
                DECLARED_BRANCH
            ],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if parents.is_empty() && !train_output(db, member)? {
        return Ok(());
    }
    refuse_dispatched_hold(db, member)?;
    let reason = format!(
        "slot #{} is held by {}: {reason}",
        member.slot_no, member.session
    );
    if let Some(pr) = member.pr {
        pause_pr_in(db, &member.workspace, &member.repo, pr, &reason, now)?;
    }
    for (workspace, no) in parents {
        let Some(no) = no else { continue };
        if let Some(slot) = slot_of_no(db, &workspace, no)? {
            if output_rides_train(db, &slot)? {
                return Err(Error::refused(
                    "a train output rides another train; end the outer train before retrying the hold",
                ));
            }
            refuse_dispatched_hold(db, &slot)?;
            if let Some(pr) = slot.pr {
                pause_pr_in(db, &member.workspace, &slot.repo, pr, &reason, now)?;
            }
        }
    }
    Ok(())
}

fn refuse_dispatched_hold(db: &Db, slot: &Slot) -> Result<(), Error> {
    if land_dispatched(db, slot)? {
        return Err(Error::refused(
            "already handed this pull request off to GitHub or Écluse; a hold cannot stop a merge already dispatched",
        ));
    }
    Ok(())
}

fn pause_pr_in(
    db: &Db,
    origin: &str,
    repo: &str,
    pr: i64,
    reason: &str,
    now: f64,
) -> Result<(), Error> {
    let mut stmt = db.conn().prepare(
        "SELECT workspace, slot_no FROM merge_slot WHERE repo=lower(?1) AND pr=?2 AND state IN ('ready','called')",
    )?;
    let slots = stmt
        .query_map(params![repo, pr], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (workspace, no) in slots {
        if let Some(current) = slot_of_no(db, &workspace, no)? {
            let reason = if workspace == origin {
                reason
            } else {
                "this pull request or a carriage is held or was retired in another workspace"
            };
            pause_in(db, &current, reason, now)?;
        }
    }
    Ok(())
}

/// The caller owns the write transaction and read `slot` in it.
pub(crate) fn pause_in(db: &Db, slot: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    if !matches!(slot.state, SlotState::Ready | SlotState::Called) {
        return Ok(());
    }
    db.conn().execute(
        "UPDATE merge_slot SET state='preparing', called_ts=NULL, expires_ts=NULL, call_ttl_minutes=NULL,
                phase_ts=?1, updated_ts=?1, note=?2 WHERE workspace=?3 AND slot_no=?4",
        params![now, reason, slot.workspace, slot.slot_no],
    )?;
    if slot.state == SlotState::Called {
        event(
            db,
            &slot.workspace,
            slot.slot_no,
            now,
            event_kind::REVOKED,
            reason,
        )?;
    }
    Ok(())
}
