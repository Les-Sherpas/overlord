//! A slot whose pull request conflicts with its base is told to rebase, by overlordd, with no model in the loop.
//!
//! Each round of the slots pass ([`super::pass`]) hands every live slot's read pull request to [`tell_if_conflicting`].
//! A `preparing` or `ready` slot whose head GitHub reports `CONFLICTING` (an écluse ejection for a conflict leaves the
//! pull request conflicting too), or whose head changes a sequenced entry its base changed since the branch point
//! ([`Sequenced::Collides`], a migration step now taken on main), gets, once per head:
//!
//! 1. one fixed notice to its session ([`notice_body`]): the pull request, the base, the base commit that landed and the
//!    conflicting files, and for a collided migration file the exact next free step ([`next_free_step`]);
//! 2. a [`REBASE_NEEDED`] event, `<head>\t<files>\t<cause sha>`: the board and the ticket row read it
//!    ([`logged_on_head`], `swarm::waiting_on`) and say "rebase needed: <files>" instead of the stale wait;
//! 3. the end of its stale wait cards (`pr-merged`, `pr-checks-done`), outcome `cant-hold`: a head that conflicts cannot
//!    merge as it stands. The session declares its waits again after it pushes.
//!
//! A slot whose task waits on another task (`subject_depend`) is not told while that link is open: the notice goes out
//! the round after the link resolves. The orchestrator and the main session hear nothing, except when no live session
//! holds the slot, or the pull request still conflicts [`ESCALATE_AFTER_SECONDS`] after the notice: the main session
//! is told once ([`REBASE_ESCALATED`]). A called slot is the land's: it sends its conflict back itself.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::PrState;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::attach::repo_auth;
use super::gh::{PrView, base_side, file_at, last_commit_touching};
use super::sequenced::Sequenced;
use super::slots::{Slot, SlotState, event, slot_of_no, tell_holder};
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::sha::short;
use crate::store::blockers::{self, BlockerKind};
use crate::store::task_deps;
use crate::swarm::Swarm;

/// The event logged when the slot's session was told to rebase: detail `<head>\t<files, comma separated>\t<sha of the
/// base commit that landed>` (the files and the sha `-` when unknown).
pub const REBASE_NEEDED: &str = "rebase-needed";

/// The event logged when the main session was told the conflict is not being fixed: detail as [`REBASE_NEEDED`]'s.
pub const REBASE_ESCALATED: &str = "rebase-escalated";

/// How long after its notice a still conflicting head tells the main session.
pub const ESCALATE_AFTER_SECONDS: f64 = 1800.0;

/// The outcome a stale wait card ends with: its condition can no longer hold.
pub const CANT_HOLD: &str = "cant-hold";

/// The wait cards a conflict ends: each waits for a merge or for checks of a head that can no longer merge.
const STALE_WAITS: [&str; 2] = ["pr-merged", "pr-checks-done"];

/// What the notice says of the conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub head: String,
    /// The files the pull request and its base both changed; empty when GitHub could not say.
    pub files: Vec<String>,
    /// The base commit that landed, `(sha, subject)`.
    pub cause: Option<(String, String)>,
    /// The sequenced entry the base changed since the branch point, with the next free step it holds.
    pub step: Option<StepHint>,
}

/// A collided migration file and the step a renumbered entry takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepHint {
    pub entry: String,
    pub next: u64,
}

/// What a round does for a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Nothing: it does not conflict, is not the session's to fix, was told already or waits on a task.
    Skip,
    /// Tell its session now.
    Tell,
    /// Its session was told [`ESCALATE_AFTER_SECONDS`] ago and it still conflicts: tell the main session.
    Escalate,
}

/// The notice a session gets, from a template: `pr` is `owner/repo#n`.
pub fn notice_body(pr: &str, base: &str, c: &Conflict) -> String {
    let cause = c.cause.as_ref().map_or_else(
        || "a commit that landed".to_owned(),
        |(sha, subject)| format!("{} ({subject})", short(sha)),
    );
    let files = if c.files.is_empty() {
        "not determined (GitHub did not list them)".to_owned()
    } else {
        c.files.join(", ")
    };
    let renumber = match &c.step {
        Some(h) => format!(
            "renumber your migration to step {} in `{}`, the next free step on {base}",
            h.next, h.entry
        ),
        None => "renumber a migration to the next free step if migrations.rs conflicts".to_owned(),
    };
    format!(
        "{pr} conflicts with {base} since {cause}: files {files}; rebase on origin/{base}, keep both sides, {renumber}, \
         re-run the gate, push, update the slot head (`merge_update` with `head`) and declare what you wait on again."
    )
}

/// The step after the highest `// <n>` or `// <n>: …` comment of a migration list: the list opens each step with its
/// number comment. `None` when `text` has none.
pub fn next_free_step(text: &str) -> Option<u64> {
    text.lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("// ")?;
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let (n, after) = rest.split_at(digits);
            if n.is_empty() || !(after.is_empty() || after.starts_with(':')) {
                return None;
            }
            n.parse::<u64>().ok()
        })
        .max()
        .map(|n| n + 1)
}

/// `(time, detail)` of the first `kind` event on the slot's current head.
fn logged(db: &Db, slot: &Slot, kind: &str) -> Result<Option<(f64, String)>, Error> {
    if slot.head_sha.is_empty() {
        return Ok(None);
    }
    // A head is hex, so it holds no `LIKE` wildcard.
    let pattern = format!("{}\t%", slot.head_sha);
    Ok(db
        .conn()
        .query_row(
            "SELECT ts, detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail LIKE ?4
             ORDER BY id LIMIT 1",
            params![slot.workspace, slot.slot_no, kind, pattern],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// The files the notice named on the slot's current head, when its session was told to rebase it.
pub fn logged_on_head(db: &Db, slot: &Slot) -> Result<Option<Vec<String>>, Error> {
    Ok(logged(db, slot, REBASE_NEEDED)?.map(|(_, detail)| {
        detail
            .split('\t')
            .nth(1)
            .filter(|f| *f != "-")
            .map_or_else(Vec::new, |f| f.split(',').map(str::to_owned).collect())
    }))
}

/// Whether a round tells, escalates or leaves slot `slot` (as `slot_of_no` read it now), `conflicting` as the round read.
pub fn gate(db: &Db, slot: &Slot, conflicting: bool, now: f64) -> Result<Gate, Error> {
    if !conflicting
        || slot.pr.is_none()
        || !matches!(slot.state, SlotState::Preparing | SlotState::Ready)
        || !task_deps::open_of(db, &slot.workspace, &slot.slug)?.is_empty()
    {
        return Ok(Gate::Skip);
    }
    Ok(match logged(db, slot, REBASE_NEEDED)? {
        None => Gate::Tell,
        Some((told, _))
            if now - told >= ESCALATE_AFTER_SECONDS
                && logged(db, slot, REBASE_ESCALATED)?.is_none() =>
        {
            Gate::Escalate
        }
        Some(_) => Gate::Skip,
    })
}

/// Tell `slot_no`'s session to rebase when its pull request, as the round read it (`view`), conflicts with its base or
/// collides on a sequenced entry (`sequenced`), and nobody told it for this head yet. Failures are logged and the next
/// round tries again.
pub async fn tell_if_conflicting(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    view: &PrView,
    sequenced: &Sequenced,
    now: f64,
) {
    if let Err(e) = run(s, exec, key, slot_no, view, sequenced, now).await {
        tracing::info!(
            "overlordd: slots {key}: #{slot_no}: rebase notice: {}",
            e.message()
        );
    }
}

async fn run(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    view: &PrView,
    sequenced: &Sequenced,
    now: f64,
) -> Result<(), Error> {
    let collision = match sequenced {
        Sequenced::Collides(c) => Some(c.entry.clone()),
        Sequenced::Clear | Sequenced::Unread => None,
    };
    let conflicting = view.mergeable == "CONFLICTING" || collision.is_some();
    let (slot, step) = {
        let db = s.db();
        let Some(slot) = slot_of_no(&db, key, slot_no)? else {
            return Ok(());
        };
        if view.state != PrState::Open || view.head != slot.head_sha {
            return Ok(());
        }
        (slot.clone(), gate(&db, &slot, conflicting, now)?)
    };
    match step {
        Gate::Skip => Ok(()),
        Gate::Escalate => {
            let files = logged_on_head(&s.db(), &slot)?.unwrap_or_default();
            escalate(
                s,
                &slot,
                &files,
                "still conflicts 30 minutes after its session was told",
                now,
            )
            .await
        }
        Gate::Tell => {
            let conflict = gather(s, exec, &slot, view, collision).await?;
            send(s, &slot, &conflict, now).await
        }
    }
}

/// What GitHub says about the conflict of `slot`'s head: the files both sides changed, the base commit that landed and,
/// for a collided sequenced file, its next free step.
async fn gather(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    view: &PrView,
    collision: Option<String>,
) -> Result<Conflict, Error> {
    let auth = repo_auth(&s.db, exec, &s.github, &slot.workspace, &slot.repo).await?;
    let reader = Arc::clone(exec);
    let (repo, base, head) = (slot.repo.clone(), slot.base.clone(), slot.head_sha.clone());
    let pr_files = view.files.clone();
    tokio::task::spawn_blocking(move || -> Result<Conflict, Error> {
        let side = base_side(reader.as_ref(), auth.env(), &repo, &base, &head)?;
        let mut files: Vec<String> = pr_files
            .into_iter()
            .filter(|f| side.files.contains(f))
            .collect();
        if files.is_empty()
            && let Some(entry) = &collision
        {
            files.push(entry.clone());
        }
        let culprit = match files.first() {
            Some(file) => last_commit_touching(reader.as_ref(), &auth, &repo, &base, file)?,
            None => None,
        }
        .or_else(|| side.commits.last().map(|(sha, _)| sha.clone()));
        let cause = culprit.map(|sha| {
            let subject = side
                .commits
                .iter()
                .find(|(s, _)| *s == sha)
                .map_or_else(String::new, |(_, subject)| subject.clone());
            (sha, subject)
        });
        let step = match collision {
            Some(entry) if !entry.ends_with('/') => {
                file_at(reader.as_ref(), &auth, &repo, &entry, &base)?
                    .as_deref()
                    .and_then(next_free_step)
                    .map(|next| StepHint { entry, next })
            }
            _ => None,
        };
        Ok(Conflict {
            head,
            files,
            cause,
            step,
        })
    })
    .await
    .map_err(Error::internal)?
}

/// Tell `slot`'s session, log it, end its stale waits; with no live session the main session hears it at once.
async fn send(s: &Swarm, slot: &Slot, c: &Conflict, now: f64) -> Result<(), Error> {
    let body = notice_body(&slot.name(), &slot.base, c);
    let told = tell_holder(&s.db, s.notify.as_ref(), slot, "rebase needed", None, &body).await?;
    let detail = format!(
        "{}\t{}\t{}",
        c.head,
        if c.files.is_empty() {
            "-".to_owned()
        } else {
            c.files.join(",")
        },
        c.cause.as_ref().map_or("-", |(sha, _)| sha.as_str())
    );
    {
        let db = s.db();
        event(
            &db,
            &slot.workspace,
            slot.slot_no,
            now,
            REBASE_NEEDED,
            &detail,
        )?;
        end_stale_waits(&db, slot, now)?;
    }
    if !told {
        escalate(s, slot, &c.files, "no live session holds it", now).await?;
    }
    Ok(())
}

/// End `slot`'s ticket's wait cards that wait on a merge or checks this head cannot reach.
fn end_stale_waits(db: &Db, slot: &Slot, now: f64) -> Result<(), Error> {
    for card in blockers::open_of(db, &slot.workspace, &slot.slug)? {
        if card.kind == BlockerKind::Wait && STALE_WAITS.contains(&card.name.as_str()) {
            blockers::clear(db, &slot.workspace, card.id, "overlord", CANT_HOLD, now)?;
            blockers::mark_woken(db, &slot.workspace, card.id, now)?;
        }
    }
    Ok(())
}

/// Tell the main session `slot`'s conflict is not being fixed, once ([`REBASE_ESCALATED`]).
async fn escalate(
    s: &Swarm,
    slot: &Slot,
    files: &[String],
    why: &str,
    now: f64,
) -> Result<(), Error> {
    let body = format!(
        "slot {} (`{}`)'s pull request conflicts with {} and {why}: its files {}. Message its session `{}` or look at \
         the slot with `merge_status`.",
        slot.label(),
        slot.name(),
        slot.base,
        if files.is_empty() {
            "are unknown".to_owned()
        } else {
            files.join(", ")
        },
        slot.session
    );
    tell_main(
        s.notify.as_ref(),
        &s.db,
        &slot.workspace,
        &Notice {
            tag: "overlord-merge",
            subject: &format!("{} rebase needed", slot.subject()),
            from: OVERLORD,
            body: &body,
        },
    )
    .await?;
    let detail = format!(
        "{}\t{}\t-",
        slot.head_sha,
        if files.is_empty() {
            "-".to_owned()
        } else {
            files.join(",")
        }
    );
    event(
        &s.db(),
        &slot.workspace,
        slot.slot_no,
        now,
        REBASE_ESCALATED,
        &detail,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_free_step_follows_the_highest_numbered_step_comment() {
        let text = "    // 2\n    &a,\n    // 103: what it does\n    &b,\n    // 7: older\n    // 100 steps are many\n    // not 999\n";
        assert_eq!(next_free_step(text), Some(104));
        assert_eq!(next_free_step("fn main() {}"), None);
    }

    #[test]
    fn the_notice_names_the_pull_request_the_cause_the_files_and_the_exact_step() {
        let conflict = Conflict {
            head: "h".to_owned(),
            files: vec!["a.rs".to_owned(), "migrations.rs".to_owned()],
            cause: Some(("abcdef1234567".to_owned(), "feat: x (#9)".to_owned())),
            step: Some(StepHint {
                entry: "migrations.rs".to_owned(),
                next: 104,
            }),
        };
        assert_eq!(
            notice_body("o/r#7", "main", &conflict),
            "o/r#7 conflicts with main since abcdef1 (feat: x (#9)): files a.rs, migrations.rs; rebase on origin/main, \
             keep both sides, renumber your migration to step 104 in `migrations.rs`, the next free step on main, \
             re-run the gate, push, update the slot head (`merge_update` with `head`) and declare what you wait on again."
        );
    }
}
