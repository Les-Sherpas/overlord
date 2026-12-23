//! Attaching a pull request to a merge slot: what `merge attach` does when a session names the pull request, and what
//! the slots pass does once the pull request on the branch of a slot's pending link opens (`attach_found`), so a session
//! orders a slot, pushes and opens its pull request, and calls no tool to attach it (docs/design/2026-12-12-task-prs).
//! Both run the same checks: the pull request is open, is the task's own (`ticket_owns`), and has a Conventional Commit
//! title where the repository squashes under `merge.conventional-owners`.

use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::conventional::{self, LineOf, NotConventional, squash_message};
use overlord_core::exec::Exec;
use overlord_core::github::PrState;
use overlord_db::Db;

use super::facts::{HeadOf, ensure_head_facts};
use super::gh::{PrView, RepoFacts, read_pr, read_repo, repo_name_of_id};
use super::policy::{
    GITHUB_USER, MergeMethod, conventional_owners, gh_account, github_user, merge_account,
};
use super::slots::{
    Slot, event, event_logged, live_slots, slot_line, tell_orchestrator, tell_worker,
};
use crate::github_app::daemon::{DaemonGithub, GhAuth, account_auth};
use crate::notice::{Notify, OVERLORD};
use crate::sha::short;
use crate::store::task_links;
use crate::store::tickets::{ticket_label, ticket_pr_of};
use crate::swarm::pr_set::ticket_branches;

/// The `merge_event` kind of a refusal the slots pass told the slot's session, its detail naming the pull request, its
/// head and the refusal, so the same one is told once.
pub const ATTACH_REFUSED: &str = "attach-refused";

fn lock(db: &Mutex<Db>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who overlordd reads `repo` as ([`DaemonGithub::auth`]): overlordd's own GitHub App, else the account its owner maps to in
/// `github.accounts`, else the active one.
pub async fn repo_auth(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
) -> Result<GhAuth, Error> {
    let account = gh_account(&lock(db), key, repo)?;
    github.auth(exec, repo, account).await
}

/// Who a merge verb (order, attach, call) acts as for `repo`: [`repo_auth`]'s, refused naming `github.accounts` when it
/// would be the active account. A merge never runs as whichever account happens to be active.
pub async fn merge_auth(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
) -> Result<GhAuth, Error> {
    let auth = repo_auth(db, exec, github, key, repo).await?;
    if auth.is_active() {
        merge_account(&lock(db), key, repo)?;
    }
    Ok(auth)
}

/// Who the land merges a pull request as when its base branch policy blocks it and `merge.admin` lets the land past it:
/// the person who runs this Overlord (`github.user`), and no one else. Never the owner's `github.accounts` account,
/// which may be another person's, and never overlordd's App, which no ruleset lists as a bypass actor. Refused when
/// `github.user` is unset or not signed in to `gh` here; GitHub itself refuses that login when it cannot bypass.
pub async fn policy_bypass_auth(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    key: &str,
) -> Result<GhAuth, Error> {
    let Some(account) = github_user(&lock(db), key)? else {
        return Err(Error::refused(format!(
            "overlord merges past a base branch policy only as the person who runs it, and `{GITHUB_USER}` names no \
             one: the user sets it to their own GitHub login (Settings → Merge)"
        )));
    };
    let exec = Arc::clone(exec);
    tokio::task::spawn_blocking(move || account_auth(exec.as_ref(), &account))
        .await
        .map_err(Error::internal)?
}

/// `repo` as GitHub reads it now, as [`repo_auth`]: its canonical name, default branch and merge method. Never kept:
/// each use reads again.
pub async fn read_repo_now(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
) -> Result<RepoFacts, Error> {
    let auth = repo_auth(db, exec, github, key, repo).await?;
    let exec = Arc::clone(exec);
    let repo = repo.to_owned();
    tokio::task::spawn_blocking(move || read_repo(exec.as_ref(), &repo, &auth))
        .await
        .map_err(Error::internal)?
}

/// Make `repo` the name of GitHub repository `repo_id` in workspace `key`'s links ([`super::repo_moves::adopt_repo`]): the
/// links of a repository that bore the name before move to the name GitHub reports for its id now, read as `repo`'s
/// account, else to [`task_links::deleted_name`]. A live slot that can no longer land (its repository deleted, or its
/// pull request's live slot already at the destination) is cancelled at `now` and moved there, in the transaction that
/// moves the links; then the orchestrator is told of each, as `merge cancel` tells it.
pub async fn adopt_repo_name(c: &AttachCtx<'_>, repo: &str, repo_id: i64) -> Result<(), Error> {
    let (db, exec, github, notify, key, now) = (c.db, c.exec, c.github, c.notify, c.key, c.now);
    let foreign = {
        let db = lock(db);
        let mut foreign = task_links::foreign_repo_ids(&db, key, repo, repo_id)?;
        foreign.extend(super::repo_moves::foreign_train_repo_ids(
            &db, key, repo, repo_id,
        )?);
        foreign.sort_unstable();
        foreign.dedup();
        foreign
    };
    if foreign.is_empty() {
        return super::repo_moves::adopt_repo(&lock(db), key, repo, repo_id, &[]).map(|_| ());
    }
    let account = gh_account(&lock(db), key, repo)?;
    let owner = repo.split('/').next().unwrap_or_default();
    let auth = github.owner_read_auth(exec, owner, account).await?;
    let mut moved = Vec::with_capacity(foreign.len());
    for id in foreign {
        let (exec, auth) = (Arc::clone(exec), auth.clone());
        let named = tokio::task::spawn_blocking(move || repo_name_of_id(exec.as_ref(), id, &auth))
            .await
            .map_err(Error::internal)??;
        moved.push(task_links::Moved {
            repo_id: id,
            deleted: named.is_none(),
            to: named.unwrap_or_else(|| task_links::deleted_name(repo, id)),
        });
    }
    let note = format!("its pull request is of a repository that no longer bears the name {repo}");
    let cancelled = {
        let db = lock(db);
        db.atomically(|| -> Result<Vec<Slot>, Error> {
            let mut cancelled = Vec::new();
            for s in super::repo_moves::adopt_repo(&db, key, repo, repo_id, &moved)? {
                let slot = super::slots::cancel(&db, key, s.slot_no, Some(&note), now)?;
                super::repo_moves::move_slot(&db, key, s.slot_no, &s.to)?;
                cancelled.push(Slot { repo: s.to, ..slot });
            }
            Ok(cancelled)
        })?
    };
    for slot in &cancelled {
        let body = format!(
            "overlord cancelled slot {}: {note}. Nothing to call.",
            slot.label()
        );
        if let Err(e) = tell_orchestrator(db, notify, slot, None, &body).await {
            tracing::info!("adopt {repo}: orchestrator: {}", e.message());
        }
    }
    Ok(())
}

/// The PR as GitHub reads it now, as [`repo_auth`].
pub async fn read_now(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
    pr: i64,
) -> Result<PrView, Error> {
    let number = u64::try_from(pr).map_err(|_| Error::refused("--pr takes a positive number"))?;
    let auth = repo_auth(db, exec, github, key, repo).await?;
    let exec = Arc::clone(exec);
    let repo = repo.to_owned();
    tokio::task::spawn_blocking(move || read_pr(exec.as_ref(), &repo, number, &auth))
        .await
        .map_err(Error::internal)?
}

/// Whether `repo` lands a pull request by `method` as one squash commit whose subject must be a Conventional Commit
/// header (`overlord_core::conventional::required_for`, over `merge.conventional-owners`). A squash is refused while the
/// setting has never been set: empty means none, unset is no answer.
pub fn squash_subject_required(
    db: &Db,
    key: &str,
    repo: &str,
    method: MergeMethod,
) -> Result<bool, Error> {
    if method != MergeMethod::Squash {
        return Ok(false);
    }
    let Some(owners) = conventional_owners(db, key)? else {
        return Err(Error::refused(conventional::OWNERS_UNSET));
    };
    Ok(conventional::required_for(repo, &owners))
}

/// Why a pull request of `repo` cannot land as a Conventional Commit squash, and the `gh` command that fixes it.
pub fn not_conventional(repo: &str, e: &NotConventional) -> String {
    let (n, of) = e.pr.unwrap_or((0, LineOf::Title));
    let fix = match of {
        LineOf::Title => format!(
            "retitle it (`gh pr edit {n} --repo {repo} --title '<type>(<scope>): <description>'`)"
        ),
        LineOf::Changelog => format!(
            "fix that body line or remove it (`gh pr edit {n} --repo {repo} --body-file <file>`)"
        ),
    };
    format!(
        "{repo}{e}. The squash merge's commit carries it, and release-please writes the changelog from Conventional \
         Commit subjects only: {fix}"
    )
}

/// The other live slots of the slot's repository and base, for the orchestrator's notice.
pub fn queue_lines(db: &Db, slot: &Slot, now: f64) -> Result<Vec<String>, Error> {
    live_slots(db, &slot.workspace)?
        .iter()
        .filter(|o| o.repo == slot.repo && o.base == slot.base && o.slot_no != slot.slot_no)
        .map(|o| slot_line(db, o, now).map(|line| format!("- {line}")))
        .collect()
}

/// A slot attach by the work ticket `slug`, whose own pull request overlordd read is `mine`.
struct OwnAsk {
    key: String,
    slug: String,
    label: String,
    mine: (String, i64),
    repo: String,
    pr: i64,
    read: PrView,
}

/// Refused unless the attached pull request is one of the ticket's. It is when it is `mine`, is recorded in the ticket's
/// links, is carried by a train of one of its pull requests, or no other ticket holds it and it shows the ticket's work:
/// its head is a branch the ticket's work has been on, its body has a `Ticket: <slug>` line, or its base is the head of
/// one of the ticket's pull requests.
fn ticket_owns(exec: &dyn Exec, db: &Db, ask: &OwnAsk) -> Result<(), Error> {
    let OwnAsk {
        key,
        slug,
        label,
        mine,
        repo,
        pr,
        read,
    } = ask;
    let pr = *pr;
    let same_repo = mine.0.eq_ignore_ascii_case(repo);
    if same_repo && mine.1 == pr {
        return Ok(());
    }
    let held = task_links::recorded(db, key, slug)?;
    let lower = repo.to_lowercase();
    let in_set = |n: i64| held.iter().any(|h| h.repo == lower && h.number == n);
    if in_set(pr) || (same_repo && read.carries.iter().any(|c| *c == mine.1 || in_set(*c))) {
        return Ok(());
    }
    if let Some(owner) = task_links::owner(db, key, repo, pr)? {
        return Err(Error::refused(format!(
            "{repo}#{pr} is a pull request of ticket {owner}, not of {slug}"
        )));
    }
    let ticket = crate::store::tickets::record_of(db, key, slug)?;
    let mut branches = ticket_branches(
        exec,
        slug,
        ticket.branch.as_deref(),
        ticket.worktree.as_deref(),
    );
    // A pending link's branch is the one its slot was ordered with (`merge order --branch`): the task's too.
    branches.extend(
        task_links::links_of(db, key, slug)?
            .into_iter()
            .filter(|l| l.pr.is_none() && l.repo == lower && !l.branch.is_empty())
            .map(|l| l.branch),
    );
    let stacked = held
        .iter()
        .any(|h| h.repo == lower && !h.head.is_empty() && h.head == read.base);
    let marked = read
        .marker
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case(slug));
    if branches.contains(&read.branch) || marked || stacked {
        return Ok(());
    }
    Err(Error::refused(format!(
        "{label} closes {}#{}, not {repo}#{pr}: attach a pull request of its own (its set, or a merge train whose \
         `Carries` line names one); to make {repo}#{pr} its own, put a `Ticket: {slug}` line in its body, or push it \
         from a branch the ticket's worktree checked out",
        mine.0, mine.1
    )))
}

/// What an attach acts through: the db, `gh`, the notices, the workspace and the clock.
#[derive(Clone, Copy)]
pub struct AttachCtx<'a> {
    pub db: &'a Arc<Mutex<Db>>,
    pub exec: &'a Arc<dyn Exec>,
    pub github: &'a DaemonGithub,
    pub notify: &'a dyn Notify,
    pub key: &'a str,
    pub now: f64,
}

impl std::fmt::Debug for AttachCtx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachCtx")
            .field("key", &self.key)
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

/// Attach `pr` (of the slot's repository) to `slot`, read off GitHub now: refused unless it is open, the task's own and,
/// where its repository squashes under `merge.conventional-owners`, titled as a Conventional Commit header. Records the
/// slot's link (its pending link gives way) and a merge train its body declares; then tells the sessions a train carries
/// and the orchestrator, `by` naming who attached it. Returns the slot.
pub async fn attach_pr(c: &AttachCtx<'_>, slot: &Slot, pr: i64, by: &str) -> Result<Slot, Error> {
    let (db, exec, key) = (c.db, c.exec, c.key);
    let repo = &slot.repo;
    merge_auth(db, exec, c.github, key, repo).await?;
    let pending = task_links::pending_of_slot(&lock(db), key, slot.slot_no)?;
    let read = read_now(db, exec, c.github, key, repo, pr).await?;
    let facts = read_repo_now(db, exec, c.github, key, repo).await?;
    if read.number.is_some_and(|number| number != pr)
        || read.base_repo_id.is_some_and(|repo| repo != facts.id)
    {
        return Err(Error::refused(
            "GitHub's pull request identity changed while attaching; try again",
        ));
    }
    // Links an earlier repository of this name left neither claim nor block this pull request. A failed adopt is told
    // and the attach goes on, judged by the links as they stand.
    if let Err(e) = adopt_repo_name(c, repo, facts.id).await {
        tracing::info!(
            "merge attach: {repo}: links of an earlier repository of the name: {}",
            e.message()
        );
    }
    check_attachable(c, slot, pr, &read, facts.method).await?;
    // What the head changes is read now, so a parallel call need not wait for overlordd's next pass; the pass reads it
    // again if this fails.
    if let Err(e) = ensure_head_facts(
        db,
        exec,
        c.github,
        key,
        &HeadOf {
            repo,
            pr,
            base: &read.base,
            sha: &read.head,
        },
        c.now,
    )
    .await
    {
        tracing::info!("merge attach: head facts: {}", e.message());
    }
    let (slot, carried) = record_attached(c, slot, pr, &read, facts.id, pending.as_ref())?;
    let body = attached_notice(c, &slot, pr, by)?;
    tell_attached(c, &slot, pr, &carried, &body).await;
    Ok(slot)
}

/// Refuse `pr` (read as `read`) for `slot` unless it is the ticket's own (its links: every one of its branches, its
/// `Ticket: <slug>` marked ones, those stacked on them, or a merge train that carries one of them), open, and, where
/// its repository squashes by `method` under `merge.conventional-owners`, titled as a Conventional Commit header.
async fn check_attachable(
    c: &AttachCtx<'_>,
    slot: &Slot,
    pr: i64,
    read: &PrView,
    method: MergeMethod,
) -> Result<(), Error> {
    let (db, key, repo) = (c.db, c.key, &slot.repo);
    let mine = ticket_pr_of(&lock(db), key, &slot.slug)?;
    let label = ticket_label(&lock(db), key, &slot.slug)?;
    if let Some(mine) = mine {
        let db = Arc::clone(db);
        let exec = Arc::clone(c.exec);
        let ask = OwnAsk {
            key: key.to_owned(),
            slug: slot.slug.clone(),
            label,
            mine,
            repo: repo.clone(),
            pr,
            read: read.clone(),
        };
        tokio::task::spawn_blocking(move || ticket_owns(exec.as_ref(), &lock(&db), &ask))
            .await
            .map_err(Error::internal)??;
    }
    if read.state != PrState::Open {
        return Err(Error::refused(format!(
            "{repo}#{pr} is {}: only an open pull request is merged",
            read.state.as_str().to_lowercase()
        )));
    }
    if squash_subject_required(&lock(db), key, repo, method)? {
        squash_message(&read.merged_as(pr), &[]).map_err(|e| {
            Error::refused(format!(
                "{}, then attach it again",
                not_conventional(repo, &e)
            ))
        })?;
    }
    Ok(())
}

/// Record `pr` (read as `read`, of the repository whose GitHub id is `repo_id`) on `slot` in one transaction: the slot's
/// head, its link (its pending link gives way), and a merge train its body declares and the slots it carries. Returns
/// the slot as attached and the slots the train took.
fn record_attached(
    c: &AttachCtx<'_>,
    slot: &Slot,
    pr: i64,
    read: &PrView,
    repo_id: i64,
    pending: Option<&task_links::Pending>,
) -> Result<(Slot, Vec<Slot>), Error> {
    let (key, now, slot_no, repo) = (c.key, c.now, slot.slot_no, &slot.repo);
    let db = lock(c.db);
    let head = HeadOf {
        repo,
        pr,
        base: &read.base,
        sha: &read.head,
    };
    db.tx(|_| {
        if super::slots::slot_of_no(&db, key, slot_no)?.as_ref() != Some(slot)
            || task_links::pending_of_slot(&db, key, slot_no)?.as_ref() != pending
        {
            return Err(Error::refused(
                "the slot or its pending branch changed while attaching; try again",
            ));
        }
        let ordered_repo = super::repo_moves::fence_repo(&db, key, repo, Some(slot_no))?;
        if ordered_repo.starts_with("id:") && ordered_repo != format!("id:{repo_id}") {
            return Err(Error::refused(
                "this slot was ordered for a different GitHub repository",
            ));
        }
        let source = if read.number == Some(pr) && read.base_repo_id == Some(repo_id) {
            read.head_repo_id
        } else {
            None
        };
        if let Some(pending) = pending {
            super::train::refuse_replacing_reserved_pending(
                &db,
                repo_id,
                &pending.branch,
                source,
                &read.branch,
            )?;
        }
        super::train::preserve_legacy_output_in(&db, source, &read.branch, now)?;
        let attached = super::slots::attach(&db, key, slot_no, &head, now)?;
        task_links::attach_link(
            &db,
            key,
            slot_no,
            &task_links::Row {
                slug: &attached.slug,
                repo: &attached.repo,
                pr,
                state: read.state,
                head: &read.branch,
                how: task_links::How::MergeSlot,
                slot_no: Some(slot_no),
                repo_id: Some(repo_id),
            },
            now,
        )?;
        super::train::record_source_in(&db, &attached, source, &read.branch, now)?;
        super::train::bind_attached_output_in(
            &db,
            &attached,
            source,
            &read.branch,
            !read.carries.is_empty(),
            now,
        )?;
        if let Some(reason) = attached.hold.as_deref() {
            super::train::member_held_in(&db, &attached, reason, now)?;
        }
        let taken = super::train::register_in(&db, key, &attached, &read.carries, false, now)?;
        Ok((attached, taken))
    })
}

/// The orchestrator's notice of `pr` attached to `slot` by `by`: its line, the train it is, the other slots of its base.
fn attached_notice(c: &AttachCtx<'_>, slot: &Slot, pr: i64, by: &str) -> Result<String, Error> {
    let (key, now) = (c.key, c.now);
    let db = lock(c.db);
    let train = match super::train::carried_prs(&db, key, &slot.repo, pr)? {
        list if list.is_empty() => String::new(),
        list => format!(
            "\n\nIt is a merge train carrying {}: one call merges them all, and the review of its head covers them all.",
            super::train::pr_list(&list)
        ),
    };
    Ok(format!(
        "slot {}: {by} attached `{name}` on {head}.

- {line}{train}{carried}

Run your gate and `/review` or `ocr delegate` on that exact head, then record the verdict with `merge_review`. \
         Overlord marks it ready once the owner review has no open findings and the ready gate passes; \
         `merge_update` with `hold: true` keeps it back. Every new head needs its own review.",
        slot.label(),
        name = slot.name(),
        head = short(&slot.head_sha),
        line = slot_line(&db, slot, now)?,
        carried = match queue_lines(&db, slot, now)? {
            lines if lines.is_empty() => String::new(),
            lines => format!("\nThe other slots of its base:\n{}\n", lines.join("\n")),
        },
    ))
}

/// Tell the sessions of the slots `slot`'s train `carried` and the orchestrator `body`: each best effort, logged when it
/// fails.
async fn tell_attached(c: &AttachCtx<'_>, slot: &Slot, pr: i64, carried: &[Slot], body: &str) {
    let db = c.db;
    for s in carried {
        let carried_body = format!(
            "`{}` is carried by the merge train `{}` ({driver}): the train merges it, and overlord closes it with \
             \"Merged in #{pr}\" once the train merged. Do not attach it to a slot of its own or merge it yourself. New \
             commits on it: message {driver} to merge them into the train.",
            s.name(),
            slot.name(),
            driver = slot.session,
        );
        if let Err(e) = tell_worker(db, c.notify, s, Some(&slot.session), &carried_body).await {
            tracing::info!("merge attach: carried session: {}", e.message());
        }
    }
    if let Err(e) = tell_orchestrator(db, c.notify, slot, Some(&slot.session), body).await {
        tracing::info!("merge attach: orchestrator: {}", e.message());
    }
}

/// The slots pass's attach of an ordered slot: the open pull request on its pending link's branch (`open_on` names it,
/// from the round's read of the repository, `merge::gh_batch`), attached as [`attach_pr`] would, and the slot's session
/// told. A refusal (not the task's, a title that is no Conventional Commit header) is told to the session once per pull
/// request, head and reason, and the link stays pending, so the next round tries again once the session fixed it.
/// `None` when there is nothing to attach yet or it was refused; an error when GitHub cannot be read.
pub async fn attach_found(
    c: &AttachCtx<'_>,
    slot: &Slot,
    open_on: &(dyn Fn(&str) -> Option<i64> + Sync),
) -> Result<Option<Slot>, Error> {
    let Some(pending) = task_links::pending_of_slot(&lock(c.db), c.key, slot.slot_no)? else {
        return Ok(None);
    };
    let Some(pr) = open_on(&pending.branch) else {
        return Ok(None);
    };
    match attach_pr(c, slot, pr, OVERLORD).await {
        Ok(attached) => {
            let body = format!(
                "overlord attached `{}` on {} to slot {}: it is the open pull request of branch `{}`. Run your \
                 gate and `/review` or `ocr delegate` on that exact head, then record the verdict with `merge_review`. \
                 Overlord marks the slot ready once the owner review leaves no findings open and the ready gate \
                 passes (`merge_update` with `hold: true` and a `reason` keeps it back). Every new head needs its own \
                 review.",
                attached.name(),
                short(&attached.head_sha),
                attached.label(),
                pending.branch
            );
            if let Err(e) = tell_worker(c.db, c.notify, &attached, None, &body).await {
                tracing::info!("merge attach: slot session: {}", e.message());
            }
            Ok(Some(attached))
        }
        Err(Error::Refused { message, .. }) => {
            let head = read_now(c.db, c.exec, c.github, c.key, &slot.repo, pr)
                .await
                .map_or_else(|_| String::new(), |v| v.head);
            let detail = format!("{}#{pr} {head} {message}", slot.repo);
            if event_logged(&lock(c.db), c.key, slot.slot_no, ATTACH_REFUSED, &detail)? {
                return Ok(None);
            }
            let body = format!(
                "overlord found `{}#{pr}` on branch `{}` but cannot attach it to slot {}: {message}. Fix it and push; \
                 overlord tries again every minute.",
                slot.repo,
                pending.branch,
                slot.label()
            );
            if tell_worker(c.db, c.notify, slot, None, &body).await? {
                event(
                    &lock(c.db),
                    c.key,
                    slot.slot_no,
                    c.now,
                    ATTACH_REFUSED,
                    &detail,
                )?;
            }
            Ok(None)
        }
        Err(e) => Err(e),
    }
}
