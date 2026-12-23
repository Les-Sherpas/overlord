//! Holds and retirement are writer-side authorization, not facts inferred from the current GitHub head.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{Train, assembling_of};
use crate::merge::{
    repo_moves::{fence_repo, fence_repo_expr},
    slots::{Slot, SlotState, event, event_kind, slot_of_no},
};

const DECLARED_BRANCH: &str = "train-output-branch";
const DECLARED_REPO: &str = "train-output-repository";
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
    repo_id: Option<i64>,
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
        .unwrap_or_else(|| format!("train/overlord-{}", train.id));
    if !branch.starts_with("train/") || branch.len() == "train/".len() {
        return Err(Error::refused(
            "a declared train's output branch must be `train/<slug>`",
        ));
    }
    let repo = if let Some(id) = repo_id {
        let identity = format!("id:{id}");
        event(
            db,
            &train.workspace,
            -train.id,
            now,
            DECLARED_REPO,
            &identity,
        )?;
        identity
    } else {
        fence_repo(db, &train.workspace, &train.repo, None)?
    };
    if branch_retired(db, &repo, &branch)? {
        return Err(Error::refused(RETIRED));
    }
    let carried: bool = db.conn().query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM merge_train_member m JOIN task_links l
         ON l.workspace=m.workspace AND l.slot_no=m.slot_no
         WHERE m.ended_ts IS NULL AND {}=?1 AND l.branch=?2)",
            fence_repo_expr("l.workspace", "l.repo", "l.slot_no")
        ),
        params![repo, branch],
        |r| r.get(0),
    )?;
    if carried {
        return Err(Error::refused(format!(
            "train output branch `{branch}` rides another train"
        )));
    }
    let in_use: bool = db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(SELECT 1 FROM outputs WHERE repo_key=?1 AND id<>?2 AND branch=?3)",
            outputs_sql()
        ),
        params![repo, train.id, branch],
        |r| r.get(0),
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
    Ok(declared_branch(db, &train)?.as_deref() == Some(branch))
}

pub(crate) fn declared_branch(db: &Db, train: &Train) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=-?2 AND kind=?3 LIMIT 1",
            params![train.workspace, train.id, DECLARED_BRANCH],
            |r| r.get(0),
        )
        .optional()?)
}

/// A retired output has no recovery transition. The identities in these events do not join through the old slot,
/// so deleting/repointing a link or slot cannot clear them. Slot zero is the non-slot log for these identities.
pub(super) fn retire_output_in(db: &Db, train: &Train, now: f64) -> Result<(), Error> {
    let repo: String = db.conn().query_row(
        &format!(
            "SELECT {} FROM merge_train t WHERE t.id=?1",
            train_repo_expr()
        ),
        params![train.id],
        |r| r.get(0),
    )?;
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
    let mut aliases = db.conn().prepare(&format!(
        "SELECT DISTINCT l.pr FROM task_links l WHERE l.branch=?1 AND l.pr IS NOT NULL AND {}=?2",
        fence_repo_expr("l.workspace", "l.repo", "l.slot_no"),
    ))?;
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
        pause_pr_in(db, &train.workspace, &repo, pr, RETIRED, now)?;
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
    dispatched(db, &slot_repo(db, slot)?, pr)
}

fn dispatched(db: &Db, repo: &str, pr: i64) -> Result<bool, Error> {
    if crate::merge::ecluse::admission_dispatched(db, repo, pr)? {
        return Ok(true);
    }
    let slot_repo = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    Ok(db.conn().query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=?1 AND detail=?2 || '#' || ?3
         UNION ALL SELECT 1 FROM merge_slot s JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.pr=?3 AND {slot_repo}=?2 AND e.kind=?4)"),
        params![LAND_DISPATCHED, repo, pr, crate::merge::land::MERGED],
        |r| r.get(0),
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
pub(super) fn carriage_hold(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    let repo = slot_repo(db, slot)?;
    let alias = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT s.workspace=?1, s.slot_no, s.session, s.hold_reason FROM merge_slot s
          WHERE s.hold_reason IS NOT NULL AND ((s.workspace=?1 AND s.slot_no=?2)
             OR (s.pr=?4 AND s.state IN ('preparing','ready','called','expired') AND {alias}=?3))
          ORDER BY (s.workspace=?1 AND s.slot_no=?2) DESC, s.workspace, s.slot_no LIMIT 1"
            ),
            params![slot.workspace, slot.slot_no, repo, slot.pr],
            hold_reason,
        )
        .optional()?)
}

fn train_repo_expr() -> String {
    format!(
        "coalesce((SELECT detail FROM merge_event WHERE workspace=t.workspace AND slot_no=-t.id AND kind='{DECLARED_REPO}' LIMIT 1), {})",
        fence_repo_expr("t.workspace", "t.repo", "t.slot_no")
    )
}

/// Both sides of the authorization compare the same open-train bindings: a PR survives a missing slot, and a
/// branch survives adoption. An attached train can have its declared branch and a separately registered branch.
fn outputs_sql() -> String {
    format!("WITH trains AS (
        SELECT t.id,t.workspace,t.slot_no,t.train_pr,{} AS repo_key
        FROM merge_train t WHERE t.state IN ('assembling','live')
      ), outputs AS (
        SELECT id,workspace,repo_key,train_pr AS pr,NULL AS branch FROM trains WHERE train_pr IS NOT NULL
        UNION ALL SELECT t.id,t.workspace,t.repo_key,NULL,e.detail FROM trains t
          JOIN merge_event e ON e.workspace=t.workspace AND e.slot_no=-t.id AND e.kind='{DECLARED_BRANCH}'
        UNION ALL SELECT t.id,t.workspace,t.repo_key,NULL,l.branch FROM trains t
          JOIN task_links l ON l.workspace=t.workspace AND l.slot_no=t.slot_no WHERE l.branch IS NOT NULL
      )", train_repo_expr())
}

fn output_trains(db: &Db, slot: &Slot) -> Result<Vec<(String, i64)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "{} SELECT DISTINCT o.workspace,o.id FROM outputs o WHERE o.repo_key=?1 AND (
           o.pr=?2 OR o.branch IN (SELECT branch FROM task_links WHERE workspace=?3 AND slot_no=?4))",
        outputs_sql(),
    ))?;
    Ok(stmt
        .query_map(
            params![slot_repo(db, slot)?, slot.pr, slot.workspace, slot.slot_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn train_output(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(!output_trains(db, slot)?.is_empty())
}

fn parents_of_slot(db: &Db, slot: &Slot) -> Result<Vec<i64>, Error> {
    let alias = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    let mut stmt = db.conn().prepare(&format!(
        "SELECT DISTINCT m.train_id FROM merge_train_member m
          JOIN merge_slot s ON s.workspace=m.workspace AND s.slot_no=m.slot_no
          WHERE m.ended_ts IS NULL AND ((s.workspace=?1 AND s.slot_no=?2) OR (s.pr=?3 AND {alias}=?4))",
    ))?;
    Ok(stmt
        .query_map(
            params![slot.workspace, slot.slot_no, slot.pr, slot_repo(db, slot)?],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn output_rides_train(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(!parents_of_slot(db, slot)?.is_empty())
}

/// Every landing path asks this under its normal writer. Include held PR aliases and retired outputs, whether
/// submitted directly or through another train. Nested rows from older versions fail closed.
pub(crate) fn hold_blocker(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    if slot.pr.is_none() {
        return Ok(None);
    }
    if retired_slot(db, slot)? {
        return Ok(Some(RETIRED.to_owned()));
    }
    if let Some(reason) = carriage_hold(db, slot)? {
        return Ok(Some(reason));
    }
    for (workspace, id) in output_trains(db, slot)? {
        for (repo, pr) in train_output_prs(db, id)? {
            if let Some(reason) = held_pr(db, &slot.workspace, &repo, pr)? {
                return Ok(Some(reason));
            }
        }
        for member in super::members_of_train(db, &workspace, id)? {
            let Some(carriage) = slot_of_no(db, &workspace, member.slot_no)? else {
                continue;
            };
            if let Some(reason) = carriage_hold(db, &carriage)? {
                return Ok(Some(if slot.workspace == workspace {
                    reason
                } else {
                    "this pull request or a carriage is held in another workspace".to_owned()
                }));
            }
            if retired_slot(db, &carriage)? || train_output(db, &carriage)? {
                return Ok(Some(
                    "this train carries another train or retired output; end the affected train"
                        .to_owned(),
                ));
            }
        }
    }
    Ok(None)
}

fn held_pr(db: &Db, workspace: &str, repo: &str, pr: i64) -> Result<Option<String>, Error> {
    let alias = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT s.workspace=?1,s.slot_no,s.session,s.hold_reason FROM merge_slot s
          WHERE s.pr=?2 AND {alias}=?3 AND s.hold_reason IS NOT NULL
            AND s.state IN ('preparing','ready','called','expired')
          ORDER BY (s.workspace=?1) DESC,s.workspace,s.slot_no LIMIT 1"
            ),
            params![workspace, pr, repo],
            hold_reason,
        )
        .optional()?)
}

fn train_output_prs(db: &Db, id: i64) -> Result<Vec<(String, i64)>, Error> {
    let alias = fence_repo_expr("l.workspace", "l.repo", "l.slot_no");
    let mut stmt = db.conn().prepare(&format!(
        "{} SELECT repo_key,pr FROM outputs WHERE id=?1 AND pr IS NOT NULL
            UNION SELECT o.repo_key,l.pr FROM outputs o JOIN task_links l ON l.branch=o.branch
            WHERE o.id=?1 AND l.pr IS NOT NULL AND {alias}=o.repo_key",
        outputs_sql(),
    ))?;
    Ok(stmt
        .query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// In the hold writer, reject irreversible handoffs and revoke outstanding authorizations for every affected PR.
pub(crate) fn member_held_in(db: &Db, member: &Slot, reason: &str, now: f64) -> Result<(), Error> {
    let parents = parents_of_slot(db, member)?;
    let mut is_merged = db.conn().prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM merge_train WHERE id=?1 AND state='merged')",
    )?;
    for id in &parents {
        if is_merged.query_row([id], |r| r.get::<_, bool>(0))? {
            return Err(Error::refused(
                "this carriage's train already merged; wait for its settlement",
            ));
        }
    }
    let repo = slot_repo(db, member)?;
    let reason = format!(
        "slot #{} is held by {}: {reason}",
        member.slot_no, member.session
    );
    let mut affected = std::collections::BTreeSet::new();
    let own_outputs = output_trains(db, member)?;
    if let Some(pr) = member.pr {
        if dispatched(db, &repo, pr)? {
            return Err(dispatched_refusal());
        }
        affected.insert((repo, pr));
    }
    for id in parents
        .into_iter()
        .chain(own_outputs.into_iter().map(|(_, id)| id))
    {
        for (repo, pr) in train_output_prs(db, id)? {
            let alias = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
            if db.conn().query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM merge_train_member m
                  JOIN merge_slot s ON s.workspace=m.workspace AND s.slot_no=m.slot_no
                  WHERE m.ended_ts IS NULL AND s.pr=?1 AND {alias}=?2)"
                ),
                params![pr, repo],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(Error::refused(
                    "a train output rides another train; end the outer train before retrying the hold",
                ));
            }
            if dispatched(db, &repo, pr)? {
                return Err(dispatched_refusal());
            }
            affected.insert((repo, pr));
        }
    }
    for (repo, pr) in affected {
        pause_pr_in(db, &member.workspace, &repo, pr, &reason, now)?;
    }
    Ok(())
}

fn dispatched_refusal() -> Error {
    Error::refused(
        "already handed this pull request off to GitHub or Écluse; a hold cannot stop a merge already dispatched",
    )
}

fn pause_pr_in(
    db: &Db,
    origin: &str,
    repo: &str,
    pr: i64,
    reason: &str,
    now: f64,
) -> Result<(), Error> {
    let alias = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    let mut stmt = db.conn().prepare(&format!(
        "SELECT workspace, slot_no FROM merge_slot s WHERE pr=?2 AND state IN ('ready','called') AND {alias}=?1",
    ))?;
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
