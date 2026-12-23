//! A repository's merge rows following its new name: when GitHub gives a name to another repository, the slots, trains,
//! self-reviews, head facts and admin-merge rows of the one that bore it move with its links ([`adopt_repo`]).

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use super::slots::SlotState;
use crate::store::task_links::{self, Moved};

/// A live slot [`adopt_repo`] found can no longer land, and the name its repository goes by now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stranded {
    pub slot_no: i64,
    pub to: String,
}

/// The pull requests of `?1`'s links under the name `?2` that belong to repository `?3`.
const MOVED_PRS: &str =
    "(SELECT l.pr FROM task_links l WHERE l.workspace=?1 AND l.repo=lower(?2) AND l.repo_id=?3)";

/// The merge slots of `?1` under the name `?2` that carry a link of repository `?3` (its slot, or its pull request on
/// its ticket).
const CARRIED: &str = "workspace=?1 AND repo=lower(?2)
        AND EXISTS (SELECT 1 FROM task_links l WHERE l.workspace=merge_slot.workspace AND l.repo=lower(?2) AND l.repo_id=?3
                      AND (l.slot_no=merge_slot.slot_no OR (l.pr=merge_slot.pr AND l.slug=merge_slot.slug)))";

/// Identity for side-effect fences. Use the slot's attached link first, then a single known repository in this
/// workspace. An unobserved repository uses its name until `adopt_repo` stamps the first known ID.
pub(super) fn fence_repo_expr(workspace: &str, repo: &str, slot: &str) -> String {
    format!("coalesce(
        (SELECT e.detail FROM merge_event e WHERE e.workspace={workspace} AND e.slot_no={slot}
         AND e.kind='merge-pr-destination' ORDER BY e.id DESC LIMIT 1),
        (SELECT 'id:' || repo_id FROM task_links
         WHERE workspace={workspace} AND repo=lower({repo}) AND slot_no={slot} AND repo_id IS NOT NULL LIMIT 1),
        (SELECT min(e.detail) FROM merge_event e JOIN merge_slot alias
           ON alias.workspace=e.workspace AND alias.slot_no=e.slot_no
         WHERE e.kind='merge-pr-destination' AND alias.repo=lower({repo})
           AND alias.pr=(SELECT current.pr FROM merge_slot current WHERE current.workspace={workspace} AND current.slot_no={slot})
         HAVING count(DISTINCT e.detail)=1),
        (SELECT 'id:' || min(repo_id) FROM task_links
         WHERE workspace={workspace} AND repo=lower({repo}) HAVING count(DISTINCT repo_id)=1),
        (SELECT 'id:' || min(repo_id) FROM task_links
         WHERE repo=lower({repo}) HAVING count(DISTINCT repo_id)=1),
        lower({repo}))")
}

pub(super) fn fence_repo(
    db: &Db,
    key: &str,
    repo: &str,
    slot_no: Option<i64>,
) -> Result<String, Error> {
    Ok(db.conn().query_row(
        &format!("SELECT {}", fence_repo_expr("?1", "?2", "?3")),
        params![key, repo, slot_no],
        |r| r.get(0),
    )?)
}

/// Old, slotless declarations also identify a previously named repository, even after its links are gone.
pub(super) fn foreign_train_repo_ids(
    db: &Db,
    key: &str,
    repo: &str,
    repo_id: i64,
) -> Result<Vec<i64>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT cast(substr(e.detail,4) AS INTEGER) FROM merge_train t
          JOIN merge_event e ON e.workspace=t.workspace AND e.slot_no=-t.id
          WHERE t.workspace=?1 AND t.repo=lower(?2) AND e.kind='train-output-repository'
            AND e.detail<>'id:' || ?3",
    )?;
    Ok(stmt
        .query_map(params![key, repo, repo_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn stamp_pr_fences_in(db: &Db, repo: &str, pr: i64, id: i64) -> Result<(), Error> {
    let old = format!("{repo}#{pr}");
    db.conn().execute(
        "UPDATE merge_event SET detail='id:' || ?3 || '#' || ?4 || substr(detail,length(?1)+1)
         WHERE kind IN ('land-dispatched','ecluse-admission-attempt','ecluse-ambiguous-admission-withdrawn',
                        'ecluse-detached-label-pr','merge-pr-source','held-train-retired-pr')
           AND (detail=?1 OR substr(detail,1,length(?1)+1)=?1 || ' ')
           AND NOT EXISTS (SELECT 1 FROM task_links l WHERE l.workspace=merge_event.workspace
                 AND l.repo=lower(?2) AND l.pr=?4 AND l.repo_id IS NOT NULL AND l.repo_id<>?3)",
        params![old, repo, id, pr],
    )?;
    Ok(())
}

/// Make `repo` (any case) the name of GitHub repository `repo_id` among workspace `key`'s links. Each of `moved` is a
/// repository that bore the name before ([`task_links::foreign_repo_ids`]) and the name it goes by now (else [`task_links::deleted_name`]): its
/// links move there, with every merge slot carrying them (live ones too: a slot left under the name would put its pull
/// request back in its task's set), and the self-reviews, head facts and admin-merge rows of their pull
/// requests, so none of it blocks, claims, approves or lets through a pull request of `repo_id`, and it shows under the
/// repository it belongs to. A row already recorded at the destination is the same pull request's: the moved copy
/// goes. Then every link under `repo` without an id gets `repo_id`: each link is written with the id of the repository
/// read, so one without dates from before ids were kept, and the name's holder then is its holder now (migration step
/// 84 settled the one name reused before). Trains move with the slots they are or carry. Returns the live slots
/// (ordered ones included) that can no longer land: moved to a deleted repository, or held under the name because the
/// destination already has that pull request's live slot. The caller cancels each in the same transaction, then moves
/// a held one with [`move_slot`] (cancelled, it no longer clashes with the destination's live slot).
pub fn adopt_repo(
    db: &Db,
    key: &str,
    repo: &str,
    repo_id: i64,
    moved: &[Moved],
) -> Result<Vec<Stranded>, Error> {
    db.atomically(|| -> Result<Vec<Stranded>, Error> {
        let mut stranded = Vec::new();
        // A pre-ID fence can only be promoted when the recorded links unambiguously identify its owner.
        match moved {
            [] => stamp_fences_in(db, key, repo, repo_id)?,
            [old] => stamp_fences_in(db, key, repo, old.repo_id)?,
            _ => {}
        }
        for m in moved {
            stranded.extend(move_carried_slots_in(db, key, repo, m)?);
            move_pr_rows_in(db, key, repo, m)?;
            task_links::move_links_in(db, key, repo, m)?;
            move_attached_ci_targets(db, key, repo, m)?;
        }
        task_links::stamp_repo_id_in(db, key, repo, repo_id)?;
        Ok(stranded)
    })
}

fn stamp_fences_in(db: &Db, key: &str, repo: &str, id: i64) -> Result<(), Error> {
    // The rejection event refers to the attempt's row id. Rewrite the attempt without duplicating it.
    db.conn().execute(
            "UPDATE merge_event SET detail='id:' || ?3 || substr(detail, length(?2)+1)
             WHERE (workspace=?1 OR NOT EXISTS (
                 SELECT 1 FROM task_links l WHERE l.workspace=merge_event.workspace AND l.repo=lower(?2)
                   AND l.repo_id IS NOT NULL AND l.repo_id<>?3)) AND (
                 (kind IN ('held-train-retired-pr','land-dispatched','ecluse-admission-attempt','ecluse-ambiguous-admission-withdrawn',
                           'ecluse-detached-label-pr','merge-pr-source')
                    AND substr(detail,1,length(?2)+1)=lower(?2) || '#')
                 OR (kind='held-train-retired-branch' AND substr(detail,1,length(?2)+1)=lower(?2) || ' '))",
        params![key, repo, id],
    )?;
    Ok(())
}

fn move_attached_ci_targets(db: &Db, key: &str, repo: &str, m: &Moved) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE blockers AS b SET target='https://github.com/' || l.repo || '/pull/' || l.pr
         FROM task_links AS l
         WHERE b.workspace=?1 AND l.workspace=b.workspace AND l.slug=b.slug
           AND l.repo=lower(?2) AND l.repo_id=?3 AND l.pr IS NOT NULL
           AND b.kind='wait' AND b.name='pr-checks-done' AND b.raised_by='overlord' AND b.cleared_ts IS NULL
           AND b.detail LIKE CAST(l.slot_no AS TEXT) || ':%'
           AND b.target='https://github.com/' || lower(?4) || '/pull/' || l.pr",
        params![key, m.to, m.repo_id, repo],
    )?;
    Ok(())
}

/// Move the merge slots carrying `m`'s links, and the trains they are or ride, from `repo` to `m.to`; a slot whose pull
/// request already has a live slot at the destination stays. Returns the live ones (ordered included) that can no
/// longer land: held under the name, or moved to a deleted repository. Joins the caller's transaction.
fn move_carried_slots_in(
    db: &Db,
    key: &str,
    repo: &str,
    m: &Moved,
) -> Result<Vec<Stranded>, Error> {
    let c = db.conn();
    let live: Vec<i64> = c
        .prepare(&format!(
            "SELECT slot_no FROM merge_slot WHERE {CARRIED}
               AND state IN {live} ORDER BY slot_no",
            live = SlotState::LIVE_SQL,
        ))?
        .query_map(params![key, repo, m.repo_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    c.execute(
        &format!("UPDATE OR IGNORE merge_slot SET repo=lower(?4) WHERE {CARRIED}"),
        params![key, repo, m.repo_id, m.to],
    )?;
    let mut stranded = Vec::new();
    for slot_no in live {
        let left: bool = c.query_row(
            "SELECT repo=lower(?3) FROM merge_slot WHERE workspace=?1 AND slot_no=?2",
            params![key, slot_no, repo],
            |r| r.get(0),
        )?;
        if left || m.deleted {
            stranded.push(Stranded {
                slot_no,
                to: m.to.clone(),
            });
        }
    }
    c.execute(
        "UPDATE OR IGNORE merge_train SET repo=lower(?3)
         WHERE workspace=?1 AND repo=lower(?2)
           AND EXISTS(SELECT 1 FROM merge_event e WHERE e.workspace=merge_train.workspace AND e.slot_no=-merge_train.id
                        AND e.kind='train-output-repository' AND e.detail='id:' || ?4)",
        params![key, repo, m.to, m.repo_id],
    )?;
    for table in ["merge_train", "merge_train_member"] {
        c.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET repo=lower(?3) WHERE workspace=?1 AND repo=lower(?2)
                   AND slot_no IN (SELECT slot_no FROM merge_slot WHERE workspace=?1 AND repo=lower(?3))"
            ),
            params![key, repo, m.to],
        )?;
    }
    Ok(stranded)
}

/// Move the self-reviews, overlord's head reviews, head facts and admin-merge rows of `m`'s pull requests from `repo`
/// to `m.to`, so none of it blocks, claims, approves or lets through a pull request of the repository now bearing the
/// name. A row already recorded at the destination is the same pull request's: the moved copy goes. Joins the caller's
/// transaction.
fn move_pr_rows_in(db: &Db, key: &str, repo: &str, m: &Moved) -> Result<(), Error> {
    let c = db.conn();
    for table in [
        "merge_self_reviews",
        "merge_head_reviews",
        "merge_head_facts",
        "admin_merge_grant",
        "admin_merge_event",
    ] {
        c.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET repo=lower(?4)
                  WHERE workspace=?1 AND repo=lower(?2) AND pr IN {MOVED_PRS}"
            ),
            params![key, repo, m.repo_id, m.to],
        )?;
    }
    c.execute(
        &format!(
            "DELETE FROM admin_merge_grant WHERE workspace=?1 AND repo=lower(?2) AND pr IN {MOVED_PRS}"
        ),
        params![key, repo, m.repo_id],
    )?;
    Ok(())
}

/// Move merge slot `slot_no` and the trains it is or rides to `to`: a slot [`adopt_repo`] held under the name, once
/// cancelled. Joins the caller's transaction.
pub fn move_slot(db: &Db, key: &str, slot_no: i64, to: &str) -> Result<(), Error> {
    let c = db.conn();
    c.execute(
        "UPDATE merge_slot SET repo=lower(?3) WHERE workspace=?1 AND slot_no=?2",
        params![key, slot_no, to],
    )?;
    for table in ["merge_train", "merge_train_member"] {
        c.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET repo=lower(?3) WHERE workspace=?1 AND slot_no=?2"
            ),
            params![key, slot_no, to],
        )?;
    }
    Ok(())
}
