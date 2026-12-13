//! A task's links (docs/design/2026-12-12-task-prs): every pull request it opened, in any repository, open or not, each
//! with the merge slot that carries it when one does. They are the only record of a task's pull requests; where one
//! pull request is asked for, it is the newest link that names one ([`primary_pr`]).
//!
//! A pull request is the task's when (strongest first): a merge slot of the task names it; it was recorded
//! before; its head is a branch the task's work has been on (its own `feat/<slug>`, or one its worktree checked
//! out); its body has a `Ticket: <slug>` line; its base is the head of another pull request of the task (a stack).
//! The first task to claim a pull request keeps it. The `prs` pass reads the set from GitHub and records it
//! ([`crate::swarm::pr_set`]); this module is the rows, the rule that picks the claims, and the SQL its readers share.

use std::collections::HashSet;

use overlord_core::Error;
use overlord_core::github::{OpenPr, PrState};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

/// Why a pull request is a ticket's, as the row records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Its head is a branch the ticket's work has been on.
    Branch,
    /// Its body has a `Ticket: <slug>` line.
    Marker,
    /// Its base is the head of another pull request of the ticket.
    Stack,
    /// A merge slot of the ticket names it.
    MergeSlot,
    /// It was recorded before and is open again.
    Recorded,
}

impl How {
    pub fn as_str(self) -> &'static str {
        match self {
            How::Branch => "branch",
            How::Marker => "marker",
            How::Stack => "stack",
            How::MergeSlot => "merge-slot",
            How::Recorded => "recorded",
        }
    }
}

/// One pull request the rule gives to a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub number: i64,
    pub head: String,
    pub how: How,
}

/// A pull request the ticket already holds, as the rule needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub number: i64,
    pub head: String,
    pub merge_slot: bool,
}

/// The slug a body's `Ticket: <slug>` line names: a line of its own, any case, the slug bare or in backticks.
pub fn ticket_marker(body: &str) -> Option<String> {
    const LABEL: &str = "ticket:";
    body.lines().find_map(|line| {
        let line = line.trim().trim_start_matches(['-', '*', ' ']);
        let (label, rest) = (line.get(..LABEL.len())?, line.get(LABEL.len()..)?);
        if !label.eq_ignore_ascii_case(LABEL) {
            return None;
        }
        let slug = rest.trim().trim_matches(['`', '*']);
        (!slug.is_empty() && !slug.contains(char::is_whitespace)).then(|| slug.to_owned())
    })
}

fn push_claim(found: &mut Vec<Claim>, pr: &OpenPr, how: How) {
    if found.iter().all(|c| c.number != pr.number) {
        found.push(Claim {
            number: pr.number,
            head: pr.head.clone(),
            how,
        });
    }
}

/// The open pull requests of `open` that are `slug`'s: those `held` already, those whose head is one of `branches`,
/// those whose body names `slug`, and, repeatedly, those whose base is the head of one already found or held (stacks
/// of any depth). A `held` pull request no longer in `open` is not returned: the caller reads its new state.
pub fn claims(slug: &str, branches: &[String], held: &[Held], open: &[OpenPr]) -> Vec<Claim> {
    let mut found: Vec<Claim> = Vec::new();
    for pr in open {
        if let Some(h) = held.iter().find(|h| h.number == pr.number) {
            let how = if h.merge_slot {
                How::MergeSlot
            } else {
                How::Recorded
            };
            push_claim(&mut found, pr, how);
        } else if branches.iter().any(|b| b == &pr.head) {
            push_claim(&mut found, pr, How::Branch);
        } else if ticket_marker(&pr.body).is_some_and(|m| m.eq_ignore_ascii_case(slug)) {
            push_claim(&mut found, pr, How::Marker);
        }
    }
    loop {
        let heads: HashSet<&str> = found
            .iter()
            .map(|c| c.head.as_str())
            .chain(held.iter().map(|h| h.head.as_str()))
            .filter(|h| !h.is_empty())
            .collect();
        let stacked: Vec<OpenPr> = open
            .iter()
            .filter(|p| {
                heads.contains(p.base.as_str()) && found.iter().all(|c| c.number != p.number)
            })
            .cloned()
            .collect();
        if stacked.is_empty() {
            return found;
        }
        for pr in &stacked {
            push_claim(&mut found, pr, How::Stack);
        }
    }
}

/// One link of a task, as the `prs` pass or a merge attach writes it.
#[derive(Debug, Clone, Copy)]
pub struct Row<'a> {
    pub slug: &'a str,
    pub repo: &'a str,
    pub pr: i64,
    pub state: PrState,
    /// The head branch; empty when the read named none (the row keeps the one it had).
    pub head: &'a str,
    pub how: How,
    /// The merge slot that carries it; `None` keeps the slot already recorded.
    pub slot_no: Option<i64>,
    /// GitHub's id of the repository read; `None` keeps the id already recorded.
    pub repo_id: Option<i64>,
}

/// Record a pull request as the row's ticket's, in the state GitHub said at `now`. One another ticket claimed first stays
/// that ticket's, untouched, and so does one recorded for another repository that bore the name ([`adopt_repo`] moves it
/// off first).
pub fn upsert(db: &Db, key: &str, row: &Row<'_>, now: f64) -> Result<(), Error> {
    let known: bool = db
        .conn()
        .query_row(
            "SELECT 1 FROM task_links WHERE workspace=?1 AND repo=lower(?2) AND pr=?3",
            params![key, row.repo, row.pr],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, slot_no, seen_ts, repo_id)
             VALUES (?1,?2,lower(?3),?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT (workspace, repo, pr) WHERE pr IS NOT NULL DO UPDATE SET
               state=excluded.state, seen_ts=excluded.seen_ts,
               branch=CASE WHEN excluded.branch <> '' THEN excluded.branch ELSE task_links.branch END,
               slot_no=COALESCE(excluded.slot_no, task_links.slot_no),
               repo_id=COALESCE(excluded.repo_id, task_links.repo_id)
             WHERE task_links.slug=excluded.slug
               AND (task_links.repo_id IS NULL OR excluded.repo_id IS NULL OR task_links.repo_id=excluded.repo_id)",
            params![
                key,
                row.slug,
                row.repo,
                row.pr,
                state_word(row.state),
                row.head,
                row.how.as_str(),
                row.slot_no,
                now,
                row.repo_id
            ],
        )?;
        if !known {
            crate::store::history::append(
                db.conn(),
                key,
                row.slug,
                &overlord_core::ticket_history::NewEntry::new(
                    now,
                    overlord_core::ticket_history::Kind::PrOpened,
                    overlord_core::ticket_history::Tier::Milestone,
                    &format!("{} #{} opened.", row.repo, row.pr),
                    format!("pr_opened:{}:{}", row.repo.to_lowercase(), row.pr),
                )
                .data(serde_json::json!({ "repo": row.repo, "pr": row.pr })),
            )?;
        }
        Ok(())
    })
}

fn state_word(state: PrState) -> &'static str {
    match state {
        PrState::Open => "open",
        PrState::Merged => "merged",
        PrState::Closed => "closed",
    }
}

/// The state a `task_links.state` word names; `None` for `pending` and `refused`, which name no state on GitHub.
pub fn state_of(word: &str) -> Option<PrState> {
    match word {
        "open" => Some(PrState::Open),
        "merged" => Some(PrState::Merged),
        "closed" => Some(PrState::Closed),
        _ => None,
    }
}

/// One recorded pull request of a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// `owner/name`, lowercased.
    pub repo: String,
    pub number: i64,
    pub open: bool,
    pub head: String,
}

/// The pull requests recorded for `slug`, by repository then number; a link with no pull request yet is not one.
pub fn recorded(db: &Db, key: &str, slug: &str) -> Result<Vec<Recorded>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT repo, pr, state = 'open', branch FROM task_links
          WHERE workspace=?1 AND slug=?2 AND pr IS NOT NULL ORDER BY repo, pr",
    )?;
    let rows = stmt
        .query_map(params![key, slug], |r| {
            Ok(Recorded {
                repo: r.get(0)?,
                number: r.get(1)?,
                open: r.get(2)?,
                head: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The pull requests `slug`'s merge slots hold, as `(repo lowercased, number)`.
pub fn merge_slot_prs(db: &Db, key: &str, slug: &str) -> Result<Vec<(String, i64)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT repo, pr FROM merge_slot WHERE workspace=?1 AND slug=?2 AND pr IS NOT NULL ORDER BY repo, pr",
    )?;
    let rows = stmt
        .query_map(params![key, slug], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The ticket that holds `repo#pr` in its set, if one does.
pub fn owner(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT slug FROM task_links WHERE workspace=?1 AND repo=lower(?2) AND pr=?3",
            params![key, repo, pr],
            |r| r.get(0),
        )
        .optional()?)
}

/// The GitHub ids, other than `repo_id`, that links recorded under `repo` (any case) carry: repositories that bore the
/// name before the one GitHub gives it now. [`adopt_repo`] moves their links once the caller knows where they go.
pub fn foreign_repo_ids(db: &Db, key: &str, repo: &str, repo_id: i64) -> Result<Vec<i64>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT repo_id FROM task_links
          WHERE workspace=?1 AND repo=lower(?2) AND repo_id IS NOT NULL AND repo_id<>?3 ORDER BY repo_id",
    )?;
    let ids = stmt
        .query_map(params![key, repo, repo_id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// The name a deleted repository's links are kept under: `<repo>-deleted-<id>`, apart from the name GitHub gave
/// another repository.
pub fn deleted_name(repo: &str, repo_id: i64) -> String {
    format!("{}-deleted-{repo_id}", repo.to_lowercase())
}

/// Make `repo` (any case) the name of GitHub repository `repo_id` among workspace `key`'s links. Each of `moved` is a
/// repository that bore the name before ([`foreign_repo_ids`]) and the name it goes by now (else [`deleted_name`]): its
/// links move there, with every merge slot carrying them (live ones too: a slot left under the name would put its pull
/// request back in its task's set), and the reviews, review requests, head facts and admin-merge rows of their pull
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
    const MOVED_PRS: &str = "(SELECT l.pr FROM task_links l WHERE l.workspace=?1 AND l.repo=lower(?2) AND l.repo_id=?3)";
    const CARRIED: &str = "workspace=?1 AND repo=lower(?2)
        AND EXISTS (SELECT 1 FROM task_links l WHERE l.workspace=merge_slot.workspace AND l.repo=lower(?2) AND l.repo_id=?3
                      AND (l.slot_no=merge_slot.slot_no OR (l.pr=merge_slot.pr AND l.slug=merge_slot.slug)))";
    db.atomically(|| -> Result<Vec<Stranded>, Error> {
        let c = db.conn();
        let mut stranded = Vec::new();
        for m in moved {
            let p = params![key, repo, m.repo_id, m.to];
            let live: Vec<i64> = c
                .prepare(&format!(
                    "SELECT slot_no FROM merge_slot WHERE {CARRIED}
                       AND state IN ('ordered','preparing','ready','called','expired') ORDER BY slot_no"
                ))?
                .query_map(params![key, repo, m.repo_id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            c.execute(&format!("UPDATE OR IGNORE merge_slot SET repo=lower(?4) WHERE {CARRIED}"), p)?;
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
            for table in ["merge_train", "merge_train_member"] {
                c.execute(
                    &format!(
                        "UPDATE OR IGNORE {table} SET repo=lower(?3) WHERE workspace=?1 AND repo=lower(?2)
                           AND slot_no IN (SELECT slot_no FROM merge_slot WHERE workspace=?1 AND repo=lower(?3))"
                    ),
                    params![key, repo, m.to],
                )?;
            }
            for table in [
                "merge_reviews",
                "merge_head_facts",
                "review_requests",
                "admin_merge_grant",
                "admin_merge_event",
            ] {
                c.execute(
                    &format!(
                        "UPDATE OR IGNORE {table} SET repo=lower(?4)
                          WHERE workspace=?1 AND repo=lower(?2) AND pr IN {MOVED_PRS}"
                    ),
                    p,
                )?;
            }
            c.execute(
                &format!(
                    "DELETE FROM admin_merge_grant WHERE workspace=?1 AND repo=lower(?2) AND pr IN {MOVED_PRS}"
                ),
                params![key, repo, m.repo_id],
            )?;
            c.execute(
                "UPDATE OR IGNORE task_links SET repo=lower(?4) WHERE workspace=?1 AND repo=lower(?2) AND repo_id=?3",
                p,
            )?;
            c.execute(
                "DELETE FROM task_link_checks WHERE workspace=?1 AND link_id IN (
                   SELECT link_id FROM task_links WHERE workspace=?1 AND repo=lower(?2) AND repo_id=?3)",
                params![key, repo, m.repo_id],
            )?;
            c.execute(
                "DELETE FROM task_links WHERE workspace=?1 AND repo=lower(?2) AND repo_id=?3",
                params![key, repo, m.repo_id],
            )?;
        }
        c.execute(
            "UPDATE task_links SET repo_id=?3 WHERE workspace=?1 AND repo=lower(?2) AND repo_id IS NULL",
            params![key, repo, repo_id],
        )?;
        Ok(stranded)
    })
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

/// A repository that bore a name before, for [`adopt_repo`]: its GitHub id, the name it goes by now (else
/// [`deleted_name`]), and whether GitHub no longer has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub repo_id: i64,
    pub to: String,
    pub deleted: bool,
}

/// A live slot [`adopt_repo`] found can no longer land, and the name its repository goes by now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stranded {
    pub slot_no: i64,
    pub to: String,
}

/// A link a merge slot carries before its pull request exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// `owner/name`, lowercased.
    pub repo: String,
    /// The head branch its pull request is looked up by.
    pub branch: String,
}

/// Record that merge slot `slot_no`, just ordered for `slug` in `repo` onto `base`, will carry the pull request whose
/// head is `branch`. Joins the caller's transaction.
#[allow(
    clippy::too_many_arguments,
    reason = "the slot, its task and the repository, base and branch its pull request will have: one link"
)]
pub fn insert_pending(
    db: &Db,
    key: &str,
    slug: &str,
    repo: &str,
    base: &str,
    branch: &str,
    slot_no: i64,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
         VALUES (?1, ?2, lower(?3), ?4, ?5, NULL, 'pending', 'merge-slot', ?6, ?7)",
        params![key, slug, repo, base, branch, slot_no, now],
    )?;
    Ok(())
}

/// The pending link merge slot `slot_no` carries, if it has one.
pub fn pending_of_slot(db: &Db, key: &str, slot_no: i64) -> Result<Option<Pending>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT repo, branch FROM task_links WHERE workspace=?1 AND slot_no=?2 AND state='pending'",
            params![key, slot_no],
            |r| {
                Ok(Pending {
                    repo: r.get(0)?,
                    branch: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Forget merge slot `slot_no`'s pending link: the slot was cancelled, or a pull request took its place. Joins the
/// caller's transaction.
pub fn drop_pending(db: &Db, key: &str, slot_no: i64) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM task_links WHERE workspace=?1 AND slot_no=?2 AND state='pending'",
        params![key, slot_no],
    )?;
    Ok(())
}

/// Record that merge slot `slot_no` carries `row`'s pull request: the slot's pending link gives way to it.
pub fn attach_link(db: &Db, key: &str, slot_no: i64, row: &Row<'_>, now: f64) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        drop_pending(db, key, slot_no)?;
        upsert(
            db,
            key,
            &Row {
                slot_no: Some(slot_no),
                ..*row
            },
            now,
        )
    })
}

/// A link `p` (a `task_links` row under that alias) is open: GitHub showed its pull request open, and no merge slot
/// settled it as merged, or as closed on GitHub (`closed-outside`; a slot its session cancelled says nothing of its pull
/// request), since. A macro so the constants below can splice it.
macro_rules! open_link_sql {
    () => {
        "p.state='open'
       AND NOT EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace=p.workspace AND q.repo=p.repo
                         AND q.pr=p.pr AND (q.state='merged' OR (q.state='cancelled' AND EXISTS (
                           SELECT 1 FROM merge_event e WHERE e.workspace=q.workspace AND e.slot_no=q.slot_no
                              AND e.kind='closed-outside'))))"
    };
}

/// The base a link `p` merges into: the one it recorded, else its merge slot's (a pull request's link written by an
/// attach records none).
macro_rules! link_base_sql {
    () => {
        "COALESCE(NULLIF(p.base, ''), (SELECT q.base FROM merge_slot q WHERE q.workspace=p.workspace
                                       AND q.slot_no=p.slot_no), '')"
    };
}

/// The task `s` (a `subjects` row under that alias) holds an open pull request (`open_link_sql!`). A draft is open, and
/// so is one with no slot.
pub const HAS_OPEN_PR_SQL: &str = concat!(
    "EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND ",
    open_link_sql!(),
    ")"
);

/// Task `slug`'s pull request where one is asked for: its newest link that names one, as (`owner/name` lowercased,
/// number); None while none does.
pub fn primary_pr(db: &Db, key: &str, slug: &str) -> Result<Option<(String, i64)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT repo, pr FROM task_links WHERE workspace=?1 AND slug=?2 AND pr IS NOT NULL
              ORDER BY link_id DESC LIMIT 1",
            params![key, slug],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Record that merge slot `slot_no` settled its pull request as `state` (merged, or closed on GitHub). Joins the
/// caller's transaction.
pub fn settle_slot_link(
    db: &Db,
    key: &str,
    slot_no: i64,
    state: PrState,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE task_links SET state=?1, seen_ts=?2 WHERE workspace=?3 AND slot_no=?4 AND pr IS NOT NULL",
        params![state_word(state), now, key, slot_no],
    )?;
    Ok(())
}

/// Record that merge slot `slot_no`'s pull request merged as `sha`.
pub fn record_merge_sha(db: &Db, key: &str, slot_no: i64, sha: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE task_links SET merge_sha=?1 WHERE workspace=?2 AND slot_no=?3 AND pr IS NOT NULL",
        params![sha, key, slot_no],
    )?;
    Ok(())
}

/// The commit merge slot `slot_no`'s pull request merged as, once known.
pub fn merge_sha_of_slot(db: &Db, key: &str, slot_no: i64) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT merge_sha FROM task_links WHERE workspace=?1 AND slot_no=?2 AND pr IS NOT NULL",
            params![key, slot_no],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// The link of merge slot `slot_no`'s pull request; `None` while it has none.
pub fn link_of_slot(db: &Db, key: &str, slot_no: i64) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT link_id FROM task_links WHERE workspace=?1 AND slot_no=?2 AND pr IS NOT NULL",
            params![key, slot_no],
            |r| r.get(0),
        )
        .optional()?)
}

/// The link of `repo#pr` (GitHub names ignore case) as the repository GitHub gives id `repo_id` (none: whichever bears
/// the name); `None` when no task holds it, or when the one under the name was recorded for another repository that
/// bore it.
pub fn link_of_pr(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    repo_id: Option<i64>,
) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT link_id FROM task_links WHERE workspace=?1 AND repo=lower(?2) AND pr=?3
               AND (repo_id IS NULL OR ?4 IS NULL OR repo_id=?4)",
            params![key, repo, pr, repo_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// The link of task `slug`'s pull request `pr`, in whichever repository; the oldest when several repositories have one.
pub fn link_of_task_pr(db: &Db, key: &str, slug: &str, pr: i64) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT link_id FROM task_links WHERE workspace=?1 AND slug=?2 AND pr=?3 ORDER BY link_id LIMIT 1",
            params![key, slug, pr],
            |r| r.get(0),
        )
        .optional()?)
}

/// A link of a task still to land: a pending one has no pull request yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub repo: String,
    pub branch: String,
    pub pr: Option<i64>,
}

/// The links of task `slug` still to land: pending, or open (`open_link_sql!`), oldest first.
pub fn left_links(db: &Db, key: &str, slug: &str) -> Result<Vec<Left>, Error> {
    let mut stmt = db.conn().prepare(concat!(
        "SELECT p.repo, p.branch, p.pr FROM task_links p WHERE p.workspace=?1 AND p.slug=?2 AND (p.state='pending' OR (",
        open_link_sql!(),
        ")) ORDER BY p.link_id"
    ))?;
    let rows = stmt
        .query_map(params![key, slug], |r| {
            Ok(Left {
                repo: r.get(0)?,
                branch: r.get(1)?,
                pr: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// A link a merge slot merged, with the commit it merged as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedLink {
    pub slug: String,
    /// `owner/name`, lowercased.
    pub repo: String,
    pub base: String,
    pub pr: i64,
    pub slot_no: i64,
    pub merge_sha: String,
    /// Whether its task is still open.
    pub task_open: bool,
}

/// The links of workspace `key` a merge slot merged since `since` whose merge commit is known, oldest first. When it
/// merged is its slot's merge event, never `seen_ts`, which every read of the link moves.
pub fn merged_since(db: &Db, key: &str, since: f64) -> Result<Vec<MergedLink>, Error> {
    let mut stmt = db.conn().prepare(concat!(
        "SELECT p.slug, p.repo, ",
        link_base_sql!(),
        ", p.pr, p.slot_no, p.merge_sha,
                EXISTS (SELECT 1 FROM subjects s WHERE s.workspace=p.workspace AND s.slug=p.slug AND s.closed_ts IS NULL)
           FROM task_links p
          WHERE p.workspace=?1 AND p.state='merged' AND p.merge_sha IS NOT NULL AND p.slot_no IS NOT NULL
            AND p.pr IS NOT NULL
            AND (SELECT MAX(e.ts) FROM merge_event e WHERE e.workspace=p.workspace AND e.slot_no=p.slot_no
                   AND e.kind IN ('merged','merged-outside','merged-in-train')) >= ?2
          ORDER BY p.link_id"
    ))?;
    let rows = stmt
        .query_map(params![key, since], |r| {
            Ok(MergedLink {
                slug: r.get(0)?,
                repo: r.get(1)?,
                base: r.get(2)?,
                pr: r.get(3)?,
                slot_no: r.get(4)?,
                merge_sha: r.get(5)?,
                task_open: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// One stored link, as a surface reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRow {
    pub link_id: i64,
    pub slug: String,
    pub repo: String,
    pub base: String,
    pub branch: String,
    pub pr: Option<i64>,
    /// `pending`, `open`, `merged`, `closed` or `refused`, as stored; a link a merge slot settled as merged reads
    /// `merged`, one it settled as closed on GitHub `closed` (`open_link_sql!`). `pending` and `open` are exactly the
    /// links still to land ([`left_links`]).
    pub state: String,
    pub slot_no: Option<i64>,
    pub merge_sha: Option<String>,
}

impl LinkRow {
    /// Still to land: pending, or open on GitHub ([`left_links`]'s rule, read off the row).
    pub fn left(&self) -> bool {
        self.state == "pending" || self.state == "open"
    }
}

/// The `SELECT … FROM task_links p` [`LinkRow`] reads, in its field order; the caller adds the `WHERE`.
macro_rules! link_row_sql {
    () => {
        concat!(
            "SELECT p.link_id, p.slug, p.repo, ",
            link_base_sql!(),
            ", p.branch, p.pr,
                CASE WHEN p.state='open' AND NOT (",
            open_link_sql!(),
            ") THEN (CASE WHEN EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace=p.workspace AND q.repo=p.repo
                                     AND q.pr=p.pr AND q.state='merged') THEN 'merged' ELSE 'closed' END)
                     ELSE p.state END,
                p.slot_no, p.merge_sha
           FROM task_links p "
        )
    };
}

fn link_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LinkRow> {
    Ok(LinkRow {
        link_id: r.get(0)?,
        slug: r.get(1)?,
        repo: r.get(2)?,
        base: r.get(3)?,
        branch: r.get(4)?,
        pr: r.get(5)?,
        state: r.get(6)?,
        slot_no: r.get(7)?,
        merge_sha: r.get(8)?,
    })
}

/// Every link of task `slug`, oldest first.
pub fn links_of(db: &Db, key: &str, slug: &str) -> Result<Vec<LinkRow>, Error> {
    let mut stmt = db.conn().prepare(concat!(
        link_row_sql!(),
        "WHERE p.workspace=?1 AND p.slug=?2 ORDER BY p.link_id"
    ))?;
    let rows = stmt
        .query_map(params![key, slug], link_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Every link of the tasks `slugs` of workspace `key`, oldest first: one read where a surface lists many tasks.
pub fn links_of_tasks(db: &Db, key: &str, slugs: &[String]) -> Result<Vec<LinkRow>, Error> {
    let slugs_json = serde_json::to_string(slugs).map_err(Error::internal)?;
    let mut stmt = db.conn().prepare(concat!(
        link_row_sql!(),
        "WHERE p.workspace=?1 AND p.slug IN (SELECT value FROM json_each(?2)) ORDER BY p.link_id"
    ))?;
    let rows = stmt
        .query_map(params![key, slugs_json], link_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The pull requests of task `slug` that merged, as `(repo, pr)`, oldest link first: the link says so, or a merge slot
/// settled it as merged.
pub fn merged_links(db: &Db, key: &str, slug: &str) -> Result<Vec<(String, i64)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT p.repo, p.pr FROM task_links p WHERE p.workspace=?1 AND p.slug=?2 AND p.pr IS NOT NULL
           AND (p.state='merged' OR EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace=p.workspace
                 AND q.repo=p.repo AND q.pr=p.pr AND q.state='merged'))
         ORDER BY p.link_id",
    )?;
    let rows = stmt
        .query_map(params![key, slug], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Give merge slot `slot_no`'s pull request its open link in place of its pending one, as an attach does, for tests
/// that build slot rows by hand.
#[cfg(test)]
#[allow(
    clippy::panic,
    reason = "test support: a slot that cannot be linked is the test's failure"
)]
pub(crate) fn link_slot(db: &Db, key: &str, slot_no: i64) {
    drop_pending(db, key, slot_no)
        .unwrap_or_else(|e| panic!("link slot {slot_no}: {}", e.message()));
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
             SELECT workspace, slug, repo, base, '', pr, 'open', 'merge-slot', slot_no, 0
               FROM merge_slot WHERE workspace=?1 AND slot_no=?2 AND pr IS NOT NULL",
            params![key, slot_no],
        )
        .unwrap_or_else(|e| panic!("link slot {slot_no}: {e}"));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn open(number: i64, head: &str, base: &str, body: &str) -> OpenPr {
        OpenPr {
            number,
            head: head.to_owned(),
            base: base.to_owned(),
            body: body.to_owned(),
        }
    }

    fn numbers(c: &[Claim]) -> Vec<(i64, How)> {
        let mut n: Vec<(i64, How)> = c.iter().map(|c| (c.number, c.how)).collect();
        n.sort_by_key(|(n, _)| *n);
        n
    }

    fn branches(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_marker_is_a_line_naming_the_slug() {
        assert_eq!(
            ticket_marker("x\nTicket: lavish\ny").as_deref(),
            Some("lavish")
        );
        assert_eq!(
            ticket_marker("- ticket: `lavish`").as_deref(),
            Some("lavish")
        );
        assert_eq!(ticket_marker("PR 5 (ticket `lavish`)"), None);
        assert_eq!(ticket_marker("Ticket: two words"), None);
        assert_eq!(ticket_marker("Ticket:"), None);
        assert_eq!(ticket_marker("é"), None);
    }

    #[test]
    fn a_branch_the_tickets_work_was_on_a_marker_and_a_held_pull_request_are_the_tickets() {
        let held = [Held {
            number: 5,
            head: "feat/old".into(),
            merge_slot: true,
        }];
        let open = [
            open(1, "feat/lavish", "main", ""),
            open(2, "feat/other", "main", "Ticket: lavish"),
            open(3, "feat/elsewhere", "main", "Ticket: another"),
            open(4, "feat/unrelated", "main", ""),
            open(5, "feat/old", "main", ""),
        ];
        assert_eq!(
            numbers(&claims("lavish", &branches(&["feat/lavish"]), &held, &open)),
            [(1, How::Branch), (2, How::Marker), (5, How::MergeSlot)]
        );
    }

    #[test]
    fn a_pull_request_stacked_on_a_tickets_branch_is_the_tickets_at_any_depth() {
        let open = [
            open(3, "feat/c", "feat/b", ""),
            open(2, "feat/b", "feat/a", ""),
            open(1, "feat/a", "main", ""),
            open(9, "feat/z", "main", ""),
        ];
        assert_eq!(
            numbers(&claims("t", &branches(&["feat/a"]), &[], &open)),
            [(1, How::Branch), (2, How::Stack), (3, How::Stack)]
        );
    }

    #[test]
    fn a_pull_request_stacked_on_a_held_one_that_is_no_longer_open_is_the_tickets() {
        let held = [Held {
            number: 1,
            head: "feat/a".into(),
            merge_slot: false,
        }];
        let open = [open(2, "feat/b", "feat/a", "")];
        assert_eq!(numbers(&claims("t", &[], &held, &open)), [(2, How::Stack)]);
    }

    #[test]
    fn a_row_is_left_exactly_when_left_links_lists_it() {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO sessions (profile, workspace, name, main, created_ts) VALUES ('lead', 'w', 'Lead', 1, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);
                 INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts,
                                         updated_ts)
                   VALUES ('w', 1, 'o/r', 'main', 2, 't', 'Ann', 'h', 'merged', 0, 0),
                          ('w', 2, 'o/r', 'main', 3, 't', 'Ann', 'h', 'cancelled', 0, 0);
                 INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES ('w', 2, 0, 'closed-outside', '');
                 INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, seen_ts)
                   VALUES ('w', 't', 'o/r', 'main', 'a', 1, 'open', 'branch', 0),
                          ('w', 't', 'o/r', 'main', 'b', 2, 'open', 'merge-slot', 0),
                          ('w', 't', 'o/r', 'main', 'c', 3, 'open', 'merge-slot', 0),
                          ('w', 't', 'o/r', 'main', 'd', NULL, 'pending', 'merge-slot', 0),
                          ('w', 't', 'o/r', 'main', 'e', 5, 'merged', 'branch', 0),
                          ('w', 't', 'o/r', 'main', 'f', 6, 'refused', 'branch', 0);",
            )
            .unwrap();
        let rows = links_of_tasks(&db, "w", &["t".to_owned()]).unwrap();
        let states: Vec<&str> = rows.iter().map(|r| r.state.as_str()).collect();
        assert_eq!(
            states,
            ["open", "merged", "closed", "pending", "merged", "refused"]
        );
        let left: Vec<&str> = rows
            .iter()
            .filter(|r| r.left())
            .map(|r| r.branch.as_str())
            .collect();
        let listed: Vec<String> = left_links(&db, "w", "t")
            .unwrap()
            .into_iter()
            .map(|l| l.branch)
            .collect();
        assert_eq!(left, listed);
        assert_eq!(left, ["a", "d"]);
        assert_eq!(links_of(&db, "w", "t").unwrap(), rows);
    }
}
