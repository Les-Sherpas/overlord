//! Holds and retirement are writer-side authorization, not facts inferred from the current GitHub head.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::{Train, assembling_of};
use crate::merge::slots::{Slot, SlotState, event, event_kind, slot_of_no};

const DECLARED_BRANCH: &str = "train-output-branch";
const RETIRED_PR: &str = "held-train-retired-pr";
const RETIRED_BRANCH: &str = "held-train-retired-branch";
const LAND_DISPATCHED: &str = "land-dispatched";
pub(super) const RETIRED: &str = "train ended after a held carriage left; use the original pull requests, not this combined output";

fn pr_identity(repo: &str, pr: i64) -> String {
    format!("{}#{pr}", repo.to_ascii_lowercase())
}

/// The documented train branches of the driver's tickets at declaration. Store them against the train ID rather
/// than membership rows or the driver's name: neither dropping a carriage nor moving the ticket changes the output.
pub(super) fn record_declared_branches_in(db: &Db, train: &Train, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
         SELECT workspace, -?1, ?2, ?3, 'train/' || slug FROM subjects
         WHERE workspace=?4 AND session=?5 AND closed_ts IS NULL",
        params![
            train.id,
            now,
            DECLARED_BRANCH,
            train.workspace,
            train.driver
        ],
    )?;
    Ok(())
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
    if let Some(pr) = train.train_pr {
        event(
            db,
            &train.workspace,
            0,
            now,
            RETIRED_PR,
            &pr_identity(&train.repo, pr),
        )?;
        if let Some(no) = train.slot_no {
            db.conn().execute(
                "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
                 SELECT DISTINCT workspace, 0, ?1, ?2, lower(repo) || ' ' || branch FROM task_links
                 WHERE workspace=?3 AND slot_no=?4 AND branch IS NOT NULL AND branch<>''",
                params![now, RETIRED_BRANCH, train.workspace, no],
            )?;
        }
        pause_pr_in(db, &train.workspace, &train.repo, pr, RETIRED, now)?;
    } else {
        let known: bool = db.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM merge_event WHERE workspace=?1 AND slot_no=-?2 AND kind=?3)",
            params![train.workspace, train.id, DECLARED_BRANCH], |r| r.get(0),
        )?;
        if !known {
            // Declarations created before branch bindings existed still use the documented train branch.
            record_declared_branches_in(db, train, now)?;
        }
        db.conn().execute(
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
             SELECT workspace, 0, ?1, ?2, lower(?3) || ' ' || detail FROM merge_event
             WHERE workspace=?4 AND slot_no=-?5 AND kind=?6",
            params![
                now,
                RETIRED_BRANCH,
                train.repo,
                train.workspace,
                train.id,
                DECLARED_BRANCH
            ],
        )?;
    }
    // A branch alias may already have been attached in another workspace before the driver attached this train.
    // Stamp its PR as well so moving that slot or link cannot shed the retirement.
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT l.pr FROM task_links l
         JOIN merge_event e ON e.detail=lower(l.repo) || ' ' || l.branch AND e.kind=?1
         WHERE lower(l.repo)=lower(?2) AND l.pr IS NOT NULL",
    )?;
    let prs = stmt
        .query_map(params![RETIRED_BRANCH, train.repo], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for pr in prs.into_iter().filter(|pr| Some(*pr) != train.train_pr) {
        let identity = pr_identity(&train.repo, pr);
        if !crate::merge::slots::event_logged(db, &train.workspace, 0, RETIRED_PR, &identity)? {
            event(db, &train.workspace, 0, now, RETIRED_PR, &identity)?;
        }
        pause_pr_in(db, &train.workspace, &train.repo, pr, RETIRED, now)?;
    }
    Ok(())
}

pub(crate) fn refuse_retired_attachment(db: &Db, slot: &Slot, branch: &str) -> Result<(), Error> {
    let retired_branch: bool = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=?1 AND detail=lower(?2) || ' ' || ?3)",
        params![RETIRED_BRANCH, slot.repo, branch],
        |r| r.get(0),
    )?;
    if retired_branch || retired_slot(db, slot)? {
        return Err(Error::refused(format!("{}: {RETIRED}", slot.name())));
    }
    Ok(())
}

pub(super) fn retired_slot(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE
           (kind=?1 AND detail=lower(?2) || '#' || ?3) OR
           (kind=?4 AND detail IN (SELECT lower(repo) || ' ' || branch FROM task_links
                                   WHERE workspace=?5 AND slot_no=?6)))",
        params![
            RETIRED_PR,
            slot.repo,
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
        let identity = pr_identity(&slot.repo, pr);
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
    if crate::merge::ecluse::admission_dispatched(db, &slot.repo, pr)? {
        return Ok(true);
    }
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=?1 AND detail=lower(?2) || '#' || ?3
         UNION ALL SELECT 1 FROM merge_slot s JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.repo=lower(?2) AND s.pr=?3 AND e.kind=?4)",
        params![LAND_DISPATCHED, slot.repo, pr, crate::merge::land::MERGED], |r| r.get(0),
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

/// Every landing path asks this under its normal writer. Include held PR aliases and retired outputs, whether
/// submitted directly or through another train. Nested rows from older versions fail closed.
pub(crate) fn hold_blocker(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    let Some(pr) = slot.pr else { return Ok(None) };
    if retired_slot(db, slot)? {
        return Ok(Some(RETIRED.to_owned()));
    }
    if db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train WHERE repo=lower(?1) AND train_pr=?2)",
        params![slot.repo, pr],
        |r| r.get::<_, bool>(0),
    )? && let Some(reason) = carriage_hold(db, slot)?
    {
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
        "SELECT EXISTS(SELECT 1 FROM merge_train t
         JOIN merge_train_member m ON m.workspace=t.workspace AND m.train_id=t.id
         JOIN merge_slot c ON c.workspace=m.workspace AND c.slot_no=m.slot_no
         WHERE t.repo=lower(?1) AND t.train_pr=?2 AND m.ended_ts IS NULL AND (
           EXISTS(SELECT 1 FROM merge_train child JOIN merge_train_member cm ON cm.train_id=child.id AND cm.workspace=child.workspace
                  WHERE child.workspace=c.workspace AND child.slot_no=c.slot_no AND cm.ended_ts IS NULL)
           OR EXISTS(SELECT 1 FROM merge_event WHERE kind=?3 AND detail=c.repo || '#' || c.pr)
           OR EXISTS(SELECT 1 FROM merge_event e JOIN task_links l ON e.detail=lower(l.repo) || ' ' || l.branch
                     WHERE e.kind=?4 AND l.workspace=c.workspace AND l.slot_no=c.slot_no)))",
        params![slot.repo, pr, RETIRED_PR, RETIRED_BRANCH], |r| r.get::<_, bool>(0),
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
    let is_train = db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_train WHERE repo=lower(?1) AND train_pr=?2)",
        params![member.repo, member.pr],
        |r| r.get::<_, bool>(0),
    )?;
    if parents.is_empty() && !is_train {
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
        super::carried::refuse_carried_train(db, &workspace, no)?;
        if let Some(slot) = slot_of_no(db, &workspace, no)? {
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
