//! Holds and retirement are writer-side authorization, not facts inferred from the current GitHub head.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::Train;
use crate::merge::{
    repo_moves::{fence_repo, fence_repo_expr},
    slots::{Slot, SlotState, event, event_kind, slot_of_no},
};

const DECLARED_BRANCH: &str = "train-output-branch";
const DECLARED_REPO: &str = "train-output-repository";
const ATTACHED_BRANCH: &str = "train-attached-source";
const PR_SOURCE: &str = "merge-pr-source";
const RETIRED_PR: &str = "held-train-retired-pr";
const RETIRED_BRANCH: &str = "held-train-retired-branch";
const LAND_DISPATCHED: &str = "land-dispatched";

const LAND_REJECTED: &str = "land-dispatch-rejected";
const PR_DESTINATION: &str = "merge-pr-destination";
pub(super) const RETIRED: &str = "train ended after a held carriage left; use the original pull requests, not this combined output";

pub(super) fn slot_repo(db: &Db, slot: &Slot) -> Result<String, Error> {
    fence_repo(db, &slot.workspace, &slot.repo, Some(slot.slot_no))
}

fn branch_key(head_repo: i64, branch: &str) -> String {
    format!("id:{head_repo} {branch}")
}

fn slot_pr_key(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    slot.pr
        .map(|pr| Ok(format!("{}#{pr}", slot_repo(db, slot)?)))
        .transpose()
}

/// One observed source per destination PR; no source is fabricated for deleted forks or incomplete responses.
pub(crate) fn record_source_in(
    db: &Db,
    slot: &Slot,
    head_repo: Option<i64>,
    branch: &str,
    now: f64,
) -> Result<(), Error> {
    let (Some(pr), Some(repo)) = (slot_pr_key(db, slot)?, head_repo) else {
        return Ok(());
    };
    let head = branch_key(repo, branch);
    if observed_source(db, &pr)?.as_deref() != Some(&head) {
        event(
            db,
            &slot.workspace,
            0,
            now,
            PR_SOURCE,
            &format!("{pr} {head}"),
        )?;
    }
    Ok(())
}

fn observed_source(db: &Db, pr_key: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT substr(detail,length(?2)+2) FROM merge_event
          WHERE kind=?1 AND substr(detail,1,length(?2)+1)=?2 || ' ' ORDER BY id DESC LIMIT 1",
            params![PR_SOURCE, pr_key],
            |r| r.get(0),
        )
        .optional()?)
}

fn slot_source(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    match slot_pr_key(db, slot)? {
        Some(pr) => observed_source(db, &pr),
        None => Ok(None),
    }
}

/// Bind one output, not every ticket owned by the driver.
pub(super) fn record_declared_branch_in(
    db: &Db,
    train: &Train,
    named: Option<&str>,
    repo_id: i64,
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
    let repo = format!("id:{repo_id}");
    event(db, &train.workspace, -train.id, now, DECLARED_REPO, &repo)?;
    let head = format!("{repo} {branch}");
    refuse_branch_retired(db, &head)?;
    let alias = fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    let carried: bool = db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(SELECT 1 FROM merge_train_member m
          JOIN merge_slot s ON s.workspace=m.workspace AND s.slot_no=m.slot_no
          LEFT JOIN sources h ON h.pr_key={alias} || '#' || s.pr
          LEFT JOIN task_links l ON l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.state='pending'
          WHERE m.ended_ts IS NULL AND (h.head_key=?1 OR (s.pr IS NULL AND l.branch=?2
             AND ({alias}=?3 OR (l.repo_id IS NULL AND {alias}=s.repo AND s.repo=?4)))))",
            outputs_sql()
        ),
        params![head, branch, repo, train.repo],
        |r| r.get(0),
    )?;
    if carried {
        return Err(Error::refused(format!(
            "train output branch `{branch}` rides another train"
        )));
    }
    let in_use: bool = db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(SELECT 1 FROM outputs WHERE id<>?1 AND head_key=?2
                UNION ALL SELECT 1 FROM legacy_candidates WHERE id<>?1 AND head_key=?2)",
            outputs_sql()
        ),
        params![train.id, head],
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

/// A late `Carries` line never claims a branch or PR belonging to another train. Match the payload's source, not a
/// branch name guessed from the destination. Check this in the same writer that updates the slot and its link.
pub(crate) fn bind_attached_output_in(
    db: &Db,
    slot: &Slot,
    head_repo: Option<i64>,
    branch: &str,
    has_carriages: bool,
    now: f64,
) -> Result<(), Error> {
    let head = head_repo.map(|id| branch_key(id, branch));
    if let Some(head) = &head {
        refuse_branch_retired(db, head)?;
        if unresolved_legacy(db, head)? {
            return Err(Error::refused(
                "this branch may be an unbound old train output; resolve its declaration before attaching",
            ));
        }
    }
    // With no new source proof, do not infer the base repo is the source. Bare branch names are used only to
    // detect an unresolved collision, never to claim ownership or retire a fork.
    if head.is_none() && (has_carriages || needs_head_proof(db, slot, branch)?) {
        return Err(Error::refused(
            "GitHub did not prove the source repository of this train output",
        ));
    }
    if retired_slot(db, slot)? {
        return Err(Error::refused(format!("{}: {RETIRED}", slot.name())));
    }
    let bindings = output_trains_for(db, slot, head.as_deref())?;
    if bindings.len() > 1 {
        return Err(Error::refused(
            "the pull request and source branch belong to different trains",
        ));
    }
    let Some((workspace, id)) = bindings.first() else {
        // An unreserved pull request can form its own train when Carries is processed below.
        return Ok(());
    };
    let owned = super::train_of_id(db, workspace, *id)?
        .ok_or_else(|| Error::internal(format!("missing train {id} for its output")))?;
    if owned.workspace != slot.workspace
        || train_repository(db, &owned)? != slot_repo(db, slot)?
        || owned.base != slot.base
        || owned.train_pr.is_some_and(|pr| Some(pr) != slot.pr)
        || (owned.state == super::TrainState::Assembling && owned.driver != slot.session)
        || (owned.slot_no.is_some() && owned.slot_no != Some(slot.slot_no))
    {
        return Err(Error::refused(format!(
            "{} is reserved by another train or output slot",
            slot.name()
        )));
    }
    if owned.state == super::TrainState::Assembling {
        super::lifecycle::adopt_output_in(db, &owned, slot, now)?;
    }
    bind_train_source_in(db, &owned, slot, now)
}

/// Refresh source identity at the final landing writer, before checking holds or issuing a remote request.
pub(crate) fn dispatch_blocker(
    db: &Db,
    slot: &Slot,
    number: Option<i64>,
    base_repo: Option<i64>,
    head_repo: Option<i64>,
    branch: &str,
    now: f64,
) -> Result<Option<String>, Error> {
    let source = match observe_destination_in(db, slot, number, base_repo, now) {
        Ok(true) => head_repo,
        Ok(false) => None,
        Err(Error::Refused { message, .. }) => return Ok(Some(message)),
        Err(error) => return Err(error),
    };
    if source.is_none()
        && !slot_source(db, slot)?.as_deref().is_some_and(|known| {
            known
                .split_once(' ')
                .is_some_and(|(_, recorded)| recorded == branch)
        })
        && needs_head_proof(db, slot, branch)?
    {
        return Ok(Some(
            "GitHub did not prove the source repository of this train output".to_owned(),
        ));
    }
    record_source_in(db, slot, source, branch, now)?;
    if let Some(reason) = hold_blocker(db, slot)? {
        return Ok(Some(reason));
    }
    if let Some(train) = super::train_of_slot_no(db, &slot.workspace, slot.slot_no)?
        && train.state == super::TrainState::Live
    {
        bind_train_source_in(db, &train, slot, now)?;
    }
    Ok(None)
}

/// Store fresh identity read for explicit membership edits before resolving either slot's reservation.
pub(crate) fn observe_train_input_in(
    db: &Db,
    slot: &Slot,
    view: &super::super::gh::PrView,
    now: f64,
) -> Result<(), Error> {
    if slot.base != view.base
        || !observe_destination_in(db, slot, view.number, view.base_repo_id, now)?
        || view.head_repo_id.is_none()
    {
        return Err(Error::refused(
            "GitHub did not prove this pull request's current lane and source; attach it again",
        ));
    }
    record_source_in(db, slot, view.head_repo_id, &view.branch, now)
}

/// Store a destination ID captured from this payload before dispatch or resolving an older attached slot.
pub(crate) fn observe_destination_in(
    db: &Db,
    slot: &Slot,
    number: Option<i64>,
    base_repo: Option<i64>,
    now: f64,
) -> Result<bool, Error> {
    let repo = slot_repo(db, slot)?;
    let expected = repo
        .strip_prefix("id:")
        .and_then(|id| id.parse::<i64>().ok());
    if number.is_some_and(|number| Some(number) != slot.pr)
        || (expected.is_some() && base_repo.is_some() && base_repo != expected)
    {
        return Err(Error::refused(
            "GitHub's pull request identity changed; attach the pull request again",
        ));
    }
    let (Some(number), Some(base)) = (number, base_repo) else {
        return Ok(false);
    };
    if Some(number) != slot.pr {
        return Ok(false);
    }
    if expected.is_none() {
        event(
            db,
            &slot.workspace,
            slot.slot_no,
            now,
            PR_DESTINATION,
            &format!("id:{base}"),
        )?;
        super::super::repo_moves::stamp_pr_fences_in(db, &slot.repo, number, base)?;
    }
    Ok(true)
}

fn needs_head_proof(db: &Db, slot: &Slot, branch: &str) -> Result<bool, Error> {
    let repo = slot_repo(db, slot)?;
    Ok(db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(
           SELECT 1 FROM outputs WHERE head_key=?1 || ' ' || ?2
           UNION ALL SELECT 1 FROM legacy_candidates WHERE head_key=?1 || ' ' || ?2
           UNION ALL SELECT 1 FROM merge_event WHERE kind=?3 AND detail=?1 || ' ' || ?2)",
            outputs_sql()
        ),
        params![repo, branch, RETIRED_BRANCH],
        |r| r.get(0),
    )?)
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

/// Old declarations have no branch record. Only a unique conventional, pending, attributed output can be recovered.
pub(super) fn legacy_branch(db: &Db, train: &Train) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "{} SELECT substr(head_key,instr(head_key,' ')+1) FROM legacy WHERE id=?1",
                outputs_sql()
            ),
            params![train.id],
            |r| r.get(0),
        )
        .optional()?)
}

pub(super) fn bind_legacy_in(db: &Db, train: &Train, now: f64) -> Result<(), Error> {
    let branch = legacy_branch(db, train)?.ok_or_else(|| {
        Error::refused(
            "the old declaration has no uniquely identifiable, verified pending train branch",
        )
    })?;
    let (repo, head): (String, String) = db.conn().query_row(
        &format!(
            "{} SELECT repo_key,head_key FROM legacy WHERE id=?1",
            outputs_sql()
        ),
        params![train.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    claim_legacy_in(db, &train.workspace, train.id, &repo, &branch, &head, now)
}

fn claim_legacy_in(
    db: &Db,
    workspace: &str,
    id: i64,
    repo: &str,
    branch: &str,
    head: &str,
    now: f64,
) -> Result<(), Error> {
    refuse_branch_retired(db, head)?;
    if db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(SELECT 1 FROM outputs WHERE id<>?1 AND head_key=?2)",
            outputs_sql()
        ),
        params![id, head],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::refused(
            "the old train's pending branch is reserved by another train",
        ));
    }
    event(db, workspace, -id, now, DECLARED_REPO, repo)?;
    event(db, workspace, -id, now, DECLARED_BRANCH, branch)
}

/// Replacing a pending slot's link cannot consume a different train's reservation.
pub(crate) fn refuse_replacing_reserved_pending(
    db: &Db,
    repo_id: i64,
    pending: &str,
    observed: Option<i64>,
    observed_branch: &str,
) -> Result<(), Error> {
    if observed == Some(repo_id) && observed_branch == pending {
        return Ok(());
    }
    let head = branch_key(repo_id, pending);
    if db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(
                SELECT 1 FROM outputs WHERE head_key=?1
                UNION ALL SELECT 1 FROM legacy_candidates WHERE head_key=?1)",
            outputs_sql()
        ),
        params![head],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::refused(
            "this pending slot is reserved for a different train source branch",
        ));
    }
    Ok(())
}

/// Record a unique legacy reservation before a successful attach consumes its ordered slot and pending link.
pub(crate) fn preserve_legacy_output_in(
    db: &Db,
    head_repo: Option<i64>,
    branch: &str,
    now: f64,
) -> Result<(), Error> {
    let Some(head_repo) = head_repo else {
        return Ok(());
    };
    let head = branch_key(head_repo, branch);
    let mut stmt = db.conn().prepare(&format!(
        "{} SELECT c.workspace,c.id,
             (SELECT count(*) FROM legacy_candidates all_c WHERE all_c.id=c.id)
            FROM legacy_candidates c WHERE c.head_key=?1",
        outputs_sql(),
    ))?;
    let owners = stmt
        .query_map([&head], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if owners.len() > 1 || owners.iter().any(|(_, _, count)| *count != 1) {
        return Err(Error::refused(
            "this branch could be the output of an ambiguous old train declaration",
        ));
    }
    if let Some((workspace, id, _)) = owners.first() {
        claim_legacy_in(
            db,
            workspace,
            *id,
            &format!("id:{head_repo}"),
            branch,
            &head,
            now,
        )?;
    }
    Ok(())
}

pub(super) fn refuse_unresolved_move(db: &Db, train: &Train, slot: &Slot) -> Result<bool, Error> {
    if db.conn().query_row(
        &format!("{} SELECT EXISTS(SELECT 1 FROM legacy_candidates WHERE id=?1 AND workspace=?2 AND slot_no=?3)",
                 outputs_sql()),
        params![train.id, slot.workspace, slot.slot_no], |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::refused("the old train has an unresolved pending output; resolve it before transferring this slot"));
    }
    Ok(false)
}

pub(crate) fn preserve_legacy_before_cancel_in(
    db: &Db,
    slot: &Slot,
    now: f64,
) -> Result<(), Error> {
    if slot.state != SlotState::Ordered {
        return Ok(());
    }
    let Some(train) =
        super::assembling_of(db, &slot.workspace, &slot.repo, &slot.base, &slot.session)?
    else {
        return Ok(());
    };
    let Some(branch) = legacy_branch(db, &train)? else {
        refuse_unresolved_move(db, &train, slot)?;
        return Ok(());
    };
    if crate::store::task_links::pending_of_slot(db, &slot.workspace, slot.slot_no)?
        .is_some_and(|pending| pending.branch == branch)
    {
        bind_legacy_in(db, &train, now)?;
    }
    Ok(())
}

pub(super) fn refuse_foreign_output(
    db: &Db,
    train: Option<&Train>,
    slot: &Slot,
) -> Result<(), Error> {
    if let Some(head) = slot_source(db, slot)?
        && unresolved_legacy(db, &head)?
    {
        return Err(Error::refused(
            "this source may belong to an unresolved old train",
        ));
    }
    if output_trains(db, slot)?
        .iter()
        .any(|(workspace, id)| train.is_none_or(|t| &t.workspace != workspace || t.id != *id))
    {
        return Err(Error::refused(
            "the pull request or source branch is reserved by another train",
        ));
    }
    Ok(())
}

pub(crate) fn bind_train_source_in(
    db: &Db,
    train: &Train,
    slot: &Slot,
    now: f64,
) -> Result<(), Error> {
    refuse_foreign_output(db, Some(train), slot)?;
    let repo = slot_repo(db, slot)?;
    if train_repository(db, train)? != repo {
        return Err(Error::refused(
            "this train belongs to a different GitHub repository",
        ));
    }
    remember_train_repository_in(db, train, &repo, now)?;
    if let Some(head) = slot_source(db, slot)? {
        refuse_branch_retired(db, &head)?;
        if !crate::merge::slots::event_logged(
            db,
            &train.workspace,
            -train.id,
            ATTACHED_BRANCH,
            &head,
        )? {
            event(db, &train.workspace, -train.id, now, ATTACHED_BRANCH, &head)?;
        }
    }
    Ok(())
}

/// A retired output has no recovery transition. The identities in these events do not join through the old slot,
/// so deleting/repointing a link or slot cannot clear them. Slot zero is the non-slot log for these identities.
pub(super) fn retire_output_in(db: &Db, train: &Train, now: f64) -> Result<(), Error> {
    remember_train_repository_in(db, train, &train_repository(db, train)?, now)?;
    if train.train_pr.is_none() && declared_branch(db, train)?.is_none() {
        let has_pending = db.conn().query_row(
            &format!(
                "{} SELECT EXISTS(SELECT 1 FROM legacy_candidates WHERE id=?1)",
                outputs_sql()
            ),
            params![train.id],
            |r| r.get::<_, bool>(0),
        )?;
        if !has_pending {
            return Ok(()); // No evidenced output to retire; still end this declaration.
        }
        bind_legacy_in(db, train, now)?;
    }
    let mut branches = db.conn().prepare(&format!(
        "{} SELECT DISTINCT head_key FROM outputs WHERE id=?1 AND head_key IS NOT NULL",
        outputs_sql(),
    ))?;
    let branches = branches
        .query_map(params![train.id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for head in branches {
        event(db, &train.workspace, 0, now, RETIRED_BRANCH, &head)?;
    }
    for (repo, pr) in train_output_prs(db, train.id)? {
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

fn branch_retired(db: &Db, head: &str) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=?1 AND detail=?2)",
        params![RETIRED_BRANCH, head],
        |r| r.get(0),
    )?)
}

fn refuse_branch_retired(db: &Db, head: &str) -> Result<(), Error> {
    if branch_retired(db, head)? {
        return Err(Error::refused(RETIRED));
    }
    Ok(())
}

pub(super) fn retired_slot(db: &Db, slot: &Slot) -> Result<bool, Error> {
    let source = slot_source(db, slot)?;
    let unresolved = if source.is_none() {
        linked_branch(db, slot)?
            .map(|branch| Ok::<_, Error>(format!("{} {branch}", slot_repo(db, slot)?)))
            .transpose()?
    } else {
        None
    };
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event WHERE
           (kind=?1 AND detail=?2) OR (kind=?3 AND detail IN (?4,?5)))",
        params![
            RETIRED_PR,
            slot_pr_key(db, slot)?,
            RETIRED_BRANCH,
            source,
            unresolved,
        ],
        |r| r.get(0),
    )?)
}

/// Record the native dispatch before the request, even for an ordinary slot that might acquire carriages later.
pub(crate) fn record_land_dispatch_in(
    db: &Db,
    slot: &Slot,
    now: f64,
) -> Result<Option<i64>, Error> {
    let Some(identity) = slot_pr_key(db, slot)? else {
        return Ok(None);
    };
    Ok(Some(db.conn().query_row(
        "INSERT INTO merge_event (workspace,slot_no,ts,kind,detail) VALUES (?1,?2,?3,?4,?5) RETURNING id",
        params![slot.workspace, slot.slot_no, now, LAND_DISPATCHED, identity], |r| r.get(0),
    )?))
}

pub(crate) fn record_land_rejection_in(
    db: &Db,
    slot: &Slot,
    attempt: i64,
    now: f64,
) -> Result<(), Error> {
    event(
        db,
        &slot.workspace,
        slot.slot_no,
        now,
        LAND_REJECTED,
        &attempt.to_string(),
    )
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
        &format!("SELECT EXISTS(SELECT 1 FROM merge_event e WHERE e.kind=?1 AND e.detail=?2 || '#' || ?3
           AND NOT EXISTS(SELECT 1 FROM merge_event r WHERE r.kind=?5 AND r.detail=cast(e.id AS TEXT))
         UNION ALL SELECT 1 FROM merge_slot s JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
         WHERE s.pr=?3 AND {slot_repo}=?2 AND e.kind=?4)"),
        params![LAND_DISPATCHED, repo, pr, crate::merge::land::MERGED, LAND_REJECTED],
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

pub(super) fn train_repository(db: &Db, train: &Train) -> Result<String, Error> {
    Ok(db.conn().query_row(
        &format!(
            "SELECT {} FROM merge_train t WHERE t.id=?1",
            train_repo_expr()
        ),
        params![train.id],
        |r| r.get(0),
    )?)
}

fn remember_train_repository_in(db: &Db, train: &Train, repo: &str, now: f64) -> Result<(), Error> {
    if repo.starts_with("id:")
        && !crate::merge::slots::event_logged(db, &train.workspace, -train.id, DECLARED_REPO, repo)?
    {
        event(db, &train.workspace, -train.id, now, DECLARED_REPO, repo)?;
    }
    Ok(())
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
        SELECT t.id,t.workspace,t.driver,t.slot_no,t.train_pr,t.repo,t.base,t.state,{} AS repo_key
        FROM merge_train t WHERE t.state IN ('assembling','live')
      ), legacy_candidates AS (
        SELECT DISTINCT t.id,t.workspace,t.repo_key,l.branch,
          t.repo_key || ' ' || l.branch AS head_key,l.slot_no
        FROM trains t JOIN merge_slot s ON s.workspace=t.workspace AND s.repo=t.repo AND s.base=t.base
        JOIN task_links l ON l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.repo=s.repo
        WHERE t.state='assembling' AND s.state='ordered' AND l.state='pending'
          AND (l.repo_id IS NULL OR t.repo_key='id:' || l.repo_id) AND l.branch='train/' || s.slug
          AND (s.session=t.driver OR EXISTS (
             SELECT 1 FROM merge_event e WHERE e.workspace=s.workspace AND e.slot_no=s.slot_no
               AND e.kind='holder-moved' AND e.detail='from ' || t.driver || ' to ' || s.session
               AND e.id=(SELECT max(last.id) FROM merge_event last WHERE last.workspace=s.workspace
                 AND last.slot_no=s.slot_no AND last.kind='holder-moved')))
          AND NOT EXISTS (SELECT 1 FROM merge_event e WHERE e.workspace=t.workspace AND e.slot_no=-t.id
                            AND e.kind='{DECLARED_BRANCH}')
          AND NOT EXISTS (SELECT 1 FROM merge_train_member m WHERE m.workspace=s.workspace
                            AND m.slot_no=s.slot_no AND m.ended_ts IS NULL)
      ), sourced AS (
        SELECT id,substr(detail,1,instr(detail,' ')-1) AS pr_key,
          substr(detail,instr(detail,' ')+1) AS head_key FROM merge_event WHERE kind='{PR_SOURCE}'
      ), sources AS (
        SELECT p.pr_key,p.head_key FROM sourced p WHERE p.id=(SELECT max(q.id) FROM sourced q WHERE q.pr_key=p.pr_key)
      ), legacy AS (
        SELECT c.id,c.workspace,c.repo_key,c.head_key FROM legacy_candidates c
         WHERE (SELECT count(*) FROM legacy_candidates p WHERE p.id=c.id)=1
           AND EXISTS (SELECT 1 FROM sources h WHERE h.head_key=c.head_key
                         AND h.pr_key LIKE c.repo_key || '#%')
      ), outputs AS (
        SELECT id,workspace,repo_key,train_pr AS pr,NULL AS head_key FROM trains WHERE train_pr IS NOT NULL
        UNION ALL SELECT t.id,t.workspace,t.repo_key,NULL,t.repo_key || ' ' || e.detail FROM trains t
          JOIN merge_event e ON e.workspace=t.workspace AND e.slot_no=-t.id AND e.kind='{DECLARED_BRANCH}'
        UNION ALL SELECT t.id,t.workspace,t.repo_key,NULL,e.detail FROM trains t
          JOIN merge_event e ON e.workspace=t.workspace AND e.slot_no=-t.id AND e.kind='{ATTACHED_BRANCH}'
        UNION ALL SELECT id,workspace,repo_key,NULL,head_key FROM legacy
      )", train_repo_expr())
}

fn unresolved_legacy(db: &Db, head: &str) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        &format!("{} SELECT EXISTS(SELECT 1 FROM legacy_candidates c WHERE c.head_key=?1
                    AND NOT EXISTS(SELECT 1 FROM legacy l WHERE l.id=c.id AND l.head_key=c.head_key))",
                 outputs_sql()),
        params![head], |r| r.get(0),
    )?)
}

fn output_trains_for(
    db: &Db,
    slot: &Slot,
    head: Option<&str>,
) -> Result<Vec<(String, i64)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "{} SELECT DISTINCT o.workspace,o.id FROM outputs o WHERE (o.repo_key=?1 AND o.pr=?2) OR o.head_key=?3",
        outputs_sql(),
    ))?;
    Ok(stmt
        .query_map(params![slot_repo(db, slot)?, slot.pr, head], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn linked_branch(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    Ok(db.conn().query_row(
        "SELECT branch FROM task_links WHERE workspace=?1 AND slot_no=?2 AND branch<>'' ORDER BY seen_ts DESC LIMIT 1",
        params![slot.workspace, slot.slot_no], |r| r.get(0),
    ).optional()?)
}

pub(super) fn assembling_for_order(
    db: &Db,
    key: &str,
    slot: &Slot,
    from: &str,
) -> Result<Option<Train>, Error> {
    let repo = slot_repo(db, slot)?;
    let mut stmt = db.conn().prepare(&format!(
        "SELECT t.id FROM merge_train t WHERE t.workspace=?1 AND t.state='assembling'
              AND t.base=?2 AND t.driver=?3 AND {}=?4 LIMIT 2",
        train_repo_expr(),
    ))?;
    let ids = stmt
        .query_map(params![key, slot.base, from, repo], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match ids.as_slice() {
        [id] => super::train_of_id(db, key, *id),
        [] => Ok(None),
        _ => Err(Error::refused(
            "more than one declaration claims this repository and base",
        )),
    }
}

fn output_trains(db: &Db, slot: &Slot) -> Result<Vec<(String, i64)>, Error> {
    output_trains_for(db, slot, slot_source(db, slot)?.as_deref())
}

pub(super) fn train_output(db: &Db, slot: &Slot) -> Result<bool, Error> {
    if !output_trains(db, slot)?.is_empty() {
        return Ok(true);
    }
    if slot.pr.is_some() {
        return match slot_source(db, slot)? {
            Some(head) => unresolved_legacy(db, &head),
            None => match linked_branch(db, slot)? {
                Some(branch) => needs_head_proof(db, slot, &branch),
                None => Ok(false),
            },
        };
    }
    let repo = slot_repo(db, slot)?;
    Ok(db.conn().query_row(
        &format!(
            "{} SELECT EXISTS(
           SELECT 1 FROM legacy_candidates WHERE workspace=?1 AND slot_no=?2
           UNION ALL SELECT 1 FROM task_links l JOIN outputs o
             JOIN trains t ON t.id=o.id
             WHERE l.workspace=?1 AND l.slot_no=?2 AND l.state='pending'
               AND (o.head_key=?3 || ' ' || l.branch OR
                    (l.repo_id IS NULL AND ?3=l.repo AND t.repo=l.repo
                      AND o.head_key=o.repo_key || ' ' || l.branch)))",
            outputs_sql()
        ),
        params![slot.workspace, slot.slot_no, repo],
        |r| r.get(0),
    )?)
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
    if let Some(head) = slot_source(db, slot)?
        && unresolved_legacy(db, &head)?
    {
        return Ok(Some("this branch may be an unbound old train output; resolve its declaration before landing".to_owned()));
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
                return Ok(Some(
                    "this train has an unresolved missing carriage; end the affected train"
                        .to_owned(),
                ));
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
        if let Some(train) = super::train_of_id(db, &workspace, id)?
            && (train.state == super::TrainState::Assembling
                || train.workspace != slot.workspace
                || train.slot_no != Some(slot.slot_no))
        {
            return Ok(Some(
                "this source belongs to a train; only the train's attached slot can land it"
                    .to_owned(),
            ));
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
    let mut stmt = db.conn().prepare(&format!(
        "{} SELECT repo_key,pr FROM outputs WHERE id=?1 AND pr IS NOT NULL
            UNION SELECT substr(s.pr_key,1,instr(s.pr_key,'#')-1),cast(substr(s.pr_key,instr(s.pr_key,'#')+1) AS INTEGER)
            FROM outputs o JOIN sources s ON s.head_key=o.head_key WHERE o.id=?1", outputs_sql(),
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
