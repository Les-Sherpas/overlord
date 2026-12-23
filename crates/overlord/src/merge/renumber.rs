//! The renumber of a slot whose head changes a sequenced path its base changed since the branch point
//! ([`super::sequenced`], checked each round): the orchestrator is asked once per head
//! ([`RENUMBER_ASKED`]) to rebase the branch on its base, renumber the pull request's own entries after the base's last
//! one, run the repository's check and push one fix-up commit, the one push the guard lets the orchestrator make
//! (`guard::facts`, `renumber_push`, [`renumber_push_allowed`]). A called slot is asked by the land ([`super::land`]); a
//! ready slot écluse lands by label is asked before it is labelled ([`super::ecluse`]). The head that push makes is
//! adopted as the slot's head ([`adopt_renumber`], [`RENUMBERED`]); the slot returns to preparing until its owner
//! records a passing review on that exact head and the ready gate passes again.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::sequenced::Collision;
use super::slots::{
    CalledChange, Slot, SlotState, adopt_head, change_called, event, restarted_deadline,
    tell_orchestrator,
};
use crate::sha::short;
use crate::swarm::Swarm;

/// The land asked the orchestrator to renumber the head's sequenced entry: detail, `<head> <branch> <entry>`.
pub const RENUMBER_ASKED: &str = "land-renumber-asked";
/// The orchestrator's renumber fix-up became the slot's head: detail, that head.
pub const RENUMBERED: &str = "land-renumbered";

/// When the orchestrator was asked to renumber `slot`'s `head`: during its current call for a called slot, at any time
/// for a ready one (asked before its label); `None` when it was not.
pub(super) fn renumber_asked_on(db: &Db, slot: &Slot, head: &str) -> Result<Option<f64>, Error> {
    let since = match slot.state {
        SlotState::Called => slot.called_ts.unwrap_or(f64::MAX),
        SlotState::Ready => 0.0,
        _ => f64::MAX,
    };
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts>=?4
               AND substr(detail, 1, length(?5)) = ?5",
            params![slot.workspace, slot.slot_no, RENUMBER_ASKED, since, format!("{head} ")],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// Whether `session` may push to `branch` of `repo` (the guard's `renumber_push`): it is the workspace's orchestrator,
/// and a slot of `repo` has its renumber asked on its current head (a called one during its current call, a ready one
/// before its label), its pull request's head branch being `branch`.
pub fn renumber_push_allowed(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: Option<&str>,
) -> Result<bool, Error> {
    let Some(session) = session else {
        return Ok(false);
    };
    if crate::store::sessions::orchestrator_name(db, key)?.as_deref() != Some(session) {
        return Ok(false);
    }
    let found = db
        .conn()
        .query_row(
            "SELECT 1 FROM merge_slot s JOIN merge_event e
                 ON e.workspace=s.workspace AND e.slot_no=s.slot_no AND e.kind=?4
              WHERE s.workspace=?1 AND lower(s.repo)=lower(?2)
                AND ((s.state='called' AND e.ts >= s.called_ts) OR s.state='ready')
                AND substr(e.detail, 1, length(s.head_sha) + length(?3) + 2) = s.head_sha || ' ' || ?3 || ' '
              LIMIT 1",
            params![key, repo, branch, RENUMBER_ASKED],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Adopt `github_head` as `slot`'s head when it is the orchestrator's renumber fix-up: the orchestrator was asked to
/// renumber `slot`'s head (during this call for a called slot, before its label for a ready one), and the branch moved.
/// Either slot returns to preparing for an agent review on the fix-up. True when adopted.
pub fn adopt_renumber(db: &Db, slot: &Slot, github_head: &str, now: f64) -> Result<bool, Error> {
    if !matches!(slot.state, SlotState::Called | SlotState::Ready)
        || github_head == slot.head_sha
        || !crate::sha::is_sha40(github_head)
        || renumber_asked_on(db, slot, &slot.head_sha)?.is_none()
    {
        return Ok(false);
    }
    let note = format!(
        "renumbered onto {} as {}; waiting for the owner's review",
        slot.base,
        short(github_head)
    );
    db.tx(|_| -> Result<bool, Error> {
        if !adopt_head(db, slot, github_head, &note, now)? {
            return Ok(false);
        }
        event(
            db,
            &slot.workspace,
            slot.slot_no,
            now,
            RENUMBERED,
            github_head,
        )?;
        Ok(true)
    })
}

/// What the orchestrator is told to do for a renumber: the steps, the one push the guard lets it make, and what
/// happens next.
pub fn renumber_body(slot: &Slot, branch: &str, c: &Collision) -> String {
    let base = &slot.base;
    let head = &slot.head_sha;
    let (is, then, extend, cannot) = if slot.state == SlotState::Called {
        (
            "is called",
            "call it again before it can land",
            " `merge_extend` the call while you work.",
            format!(
                "`merge_revoke` (`slot` {}, `reason` what blocks it); its session then fixes it",
                slot.slot_no
            ),
        )
    } else {
        (
            "is ready for écluse",
            "Overlord labels it for écluse",
            "",
            "tell its session what blocks it; it stays unlabelled until its head no longer collides".to_owned(),
        )
    };
    format!(
        "slot {label} (`{name}`) {is}, but its head {short} changes `{entry}`, a sequenced path, and {base} \
         changed it since the branch point: renumber it before it lands. In a scratch clone under $TMPDIR (`gh repo \
         clone {repo}`): `git fetch origin {base} {branch}`, `git checkout -B {branch} {head}`, `git rebase \
         origin/{base}`, and resolve every conflict by keeping everything {base} has and moving the pull request's own \
         entries after {base}'s last one, in whatever numbering that path uses. Run the repository's check for it \
         (through `run_process`), commit the renumber as one commit, and push it with `git push \
         --force-with-lease={branch}:{head} origin HEAD:{branch}`: while this renumber is asked, the guard lets you push \
         to `{branch}` of {repo} and nowhere else, never a plain `--force`. Overlord adopts the new head. The slot's \
         owner reviews that exact head and records it with `merge_review`; once the slot is ready again, {then}. \
         Read the file, its tests and its history for the numbering: overlord parses none.{extend} A renumber you \
         cannot make: {cannot}.",
        label = slot.label(),
        name = slot.name(),
        short = short(head),
        entry = c.entry,
        repo = slot.repo,
    )
}

/// Ask the orchestrator to renumber `slot`'s head: a called slot's deadline restarts and its note says what it waits
/// for, and [`RENUMBER_ASKED`] is logged once the notice reached it (a notice nobody took is sent again next round).
pub(super) async fn ask_renumber(
    s: &Swarm,
    slot: &Slot,
    branch: &str,
    c: &Collision,
    now: f64,
) -> Result<(), Error> {
    {
        let db = s.db();
        let expires = restarted_deadline(&db, slot, now)?;
        let note = format!(
            "landing: waiting for the orchestrator to renumber `{}` onto {}",
            c.entry, slot.base
        );
        change_called(
            &db,
            slot,
            CalledChange::Deadline {
                expires,
                note: &note,
            },
            now,
        )?;
    }
    tell_orchestrator(
        &s.db,
        s.notify.as_ref(),
        slot,
        None,
        &renumber_body(slot, branch, c),
    )
    .await?;
    let db = s.db();
    event(
        &db,
        &slot.workspace,
        slot.slot_no,
        now,
        RENUMBER_ASKED,
        &format!("{} {branch} {}", slot.head_sha, c.entry),
    )?;
    tracing::info!(
        "overlordd: slots {}: {}: renumber of `{}` asked",
        slot.workspace,
        slot.label(),
        c.entry
    );
    Ok(())
}
