//! The renumber of a called slot whose head changes a sequenced path its base changed since the branch point
//! ([`super::sequenced`], checked each round): never sent back, the land ([`super::land`]) asks the orchestrator once
//! per head ([`RENUMBER_ASKED`]) to rebase the branch on its base, renumber the pull request's own entries after the
//! base's last one, run the repository's check and push one fix-up commit, the one push the guard lets the orchestrator
//! make (`guard::facts`, `renumber_push`, [`renumber_push_allowed`]). The head that push makes is adopted as the landing
//! head ([`adopt_renumber`], [`RENUMBERED`]); its review is asked (a delta review of what changed since the approved
//! head) and the land merges it only once that review approved it and its checks are green.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::sequenced::Collision;
use super::slots::{
    CalledChange, Slot, SlotState, change_called, event, event_since, minutes_to_seconds,
    tell_orchestrator, ttl_minutes,
};
use crate::sha::short;
use crate::swarm::Swarm;

/// The land asked the orchestrator to renumber the head's sequenced entry: detail, `<head> <branch> <entry>`.
pub const RENUMBER_ASKED: &str = "land-renumber-asked";
/// The orchestrator's renumber fix-up became the slot's head: detail, that head.
pub const RENUMBERED: &str = "land-renumbered";

/// When the orchestrator was asked during `slot`'s current call to renumber `head`; `None` when it was not.
pub(super) fn renumber_asked_on(db: &Db, slot: &Slot, head: &str) -> Result<Option<f64>, Error> {
    let since = slot.called_ts.unwrap_or(f64::MAX);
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
/// and a called slot of `repo` has its renumber asked on its current head during its current call, its pull request's
/// head branch being `branch`.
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
              WHERE s.workspace=?1 AND lower(s.repo)=lower(?2) AND s.state='called'
                AND e.ts >= s.called_ts
                AND substr(e.detail, 1, length(s.head_sha) + length(?3) + 2) = s.head_sha || ' ' || ?3 || ' '
              LIMIT 1",
            params![key, repo, branch, RENUMBER_ASKED],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Whether called `slot`'s head is the orchestrator's renumber fix-up, adopted during its current call.
pub fn renumbered_head(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(slot.state == SlotState::Called
        && event_since(
            db,
            &slot.workspace,
            slot.slot_no,
            RENUMBERED,
            Some(&slot.head_sha),
            slot.called_ts.unwrap_or(f64::MAX),
        )?
        .is_some())
}

/// Adopt `github_head` as called `slot`'s head when it is the orchestrator's renumber fix-up: the orchestrator was
/// asked during this call to renumber `slot`'s head, and the branch moved. The call's deadline restarts, the old head's
/// reviewer goes (the fix-up's review is asked anew: a delta review once an earlier head was approved), and the land
/// waits for that review ([`super::land::decide`]). True when adopted.
pub fn adopt_renumber(db: &Db, slot: &Slot, github_head: &str, now: f64) -> Result<bool, Error> {
    if slot.state != SlotState::Called
        || github_head == slot.head_sha
        || !crate::sha::is_sha40(github_head)
        || renumber_asked_on(db, slot, &slot.head_sha)?.is_none()
    {
        return Ok(false);
    }
    let ttl = ttl_minutes(db, &slot.workspace)?;
    let expires = now + minutes_to_seconds(ttl)?;
    let note = format!(
        "landing: renumbered onto {} as {}, waiting for its review",
        slot.base,
        short(github_head)
    );
    db.tx(|_| -> Result<bool, Error> {
        let adopt = CalledChange::AdoptRenumber {
            head: github_head,
            expires,
            note: &note,
        };
        if !change_called(db, slot, adopt, now)? {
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
    format!(
        "slot {label} (`{name}`) is called, but its head {short} changes `{entry}`, a sequenced path, and {base} \
         changed it since the branch point: renumber it before it lands. In a scratch clone under $TMPDIR (`gh repo \
         clone {repo}`): `git fetch origin {base} {branch}`, `git checkout -B {branch} {head}`, `git rebase \
         origin/{base}`, and resolve every conflict by keeping everything {base} has and moving the pull request's own \
         entries after {base}'s last one, in whatever numbering that path uses. Run the repository's check for it \
         (through `run_process`), commit the renumber as one commit, and push it with `git push \
         --force-with-lease={branch}:{head} origin HEAD:{branch}`: while this renumber is asked, the guard lets you push \
         to `{branch}` of {repo} and nowhere else, never a plain `--force`. Overlord adopts the new head, asks its \
         review and lands it once that review approves it and its checks are green. A renumber you cannot make: \
         `merge_revoke` (`slot` {slot_no}, `reason` what blocks it); its session then fixes it.",
        label = slot.label(),
        name = slot.name(),
        short = short(head),
        entry = c.entry,
        repo = slot.repo,
        slot_no = slot.slot_no,
    )
}

/// Ask the orchestrator to renumber called `slot`'s head: the call's deadline restarts, the note says what it waits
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
        let ttl = ttl_minutes(&db, &slot.workspace)?;
        let expires = now + minutes_to_seconds(ttl)?;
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
