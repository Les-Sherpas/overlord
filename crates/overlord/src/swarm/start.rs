//! Starting a ticket: its agent's session is moved into the ticket's worktree (the agent's `/move`, through
//! `SessionHost::move_session`), then prompted with the ticket ([`start_prompt`]). Overlord types that prompt itself.
//!
//! A dispatch starts the ticket at once when its session is idle and between tickets. Otherwise the ticket's text waits
//! in `subjects.pending_brief`, and [`settle_sessions`] (the supervisor's minute pass) starts it once the ticket is its
//! session's running one and the session is idle. The same pass moves an idle session holding no open ticket back to
//! its own directory, so a closed ticket's worktree, removed later, never becomes a dead cwd. A session on a node is
//! never moved: it started in its ticket's replica on that node, and stays there.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_core::physical_path::physical_path;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::panes::session_dir;
use crate::session_host::SessionHost;
use crate::store::sessions::{ListOptions, list_sessions};
use crate::store::tickets::{open_of_session, record_of};

/// The text that starts a ticket: its line, then the ticket as sent.
pub fn start_prompt(slug: &str, title: &str, body: &str) -> String {
    format!("[{slug}] {title}\n\nThis is ticket `{slug}`:\n\n{body}")
}

fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long [`starting`] believes a [`mark_starting`] row, in seconds: a longer one is a crash's leftover.
const STARTING_FOR: f64 = 300.0;

/// `session` is starting `slug` (a dispatch or a reassignment is moving it and recording the ticket): the minute pass
/// leaves it where it is until [`clear_starting`], or `STARTING_FOR` seconds.
pub fn mark_starting(db: &Db, key: &str, session: &str, slug: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO starting_tickets (project, session, slug, ts) VALUES (?, ?, ?, ?)
         ON CONFLICT (project, session, slug) DO UPDATE SET ts=excluded.ts",
        rusqlite::params![key, session, slug, now],
    )?;
    Ok(())
}

/// End [`mark_starting`]: the start prompt was tried, or the ticket waits for the pass, or the start failed.
pub fn clear_starting(db: &Db, key: &str, session: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM starting_tickets WHERE project=? AND session=? AND slug=?",
        [key, session, slug],
    )?;
    Ok(())
}

/// Store the text that starts `slug` once its session is free (its [`start_prompt`]).
pub fn set_pending(db: &Db, key: &str, slug: &str, prompt: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE subjects SET pending_brief=? WHERE workspace=? AND slug=?",
        rusqlite::params![prompt, key, slug],
    )?;
    Ok(())
}

/// `slug` starts at `now`: its waiting text is cleared and `now` is its start (`TicketRecord::started`).
pub fn mark_started(db: &Db, key: &str, slug: &str, now: f64) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "UPDATE subjects SET pending_brief=NULL, started_ts=? WHERE workspace=? AND slug=?",
            rusqlite::params![now, key, slug],
        )?;
        let session: Option<String> = db
            .conn()
            .query_row(
                "SELECT session FROM subjects WHERE workspace=? AND slug=?",
                [key, slug],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        crate::store::history::append(
            db.conn(),
            key,
            slug,
            &overlord_core::ticket_history::NewEntry::new(
                now,
                overlord_core::ticket_history::Kind::Dispatched,
                overlord_core::ticket_history::Tier::Routine,
                &session.map_or_else(
                    || "Started.".to_owned(),
                    |session| format!("Started by {session}."),
                ),
                format!("started:{now}"),
            ),
        )
    })
}

/// The prompt waiting to start `slug`, if any.
pub fn pending(db: &Db, key: &str, slug: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT pending_brief FROM subjects WHERE workspace=? AND slug=?",
            [key, slug],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Whether `cwd` (as the host reports it) is `dir`, links resolved. An unknown cwd is not.
pub fn is_at(cwd: Option<&str>, dir: &str) -> bool {
    cwd.is_some_and(|c| physical_path(Path::new(c)) == physical_path(Path::new(dir)))
}

/// Whether a prompt error leaves the prompt undelivered, so the start may be tried again: every error but a lost
/// answer ([`Error::Unanswered`], from the local session host or a node), after which the session may be running the
/// ticket already. A child that died with the prompt in flight counts as undelivered: its turn died with it, and the
/// retry rolls a fresh session.
pub fn undelivered(e: &Error) -> bool {
    !matches!(e, Error::Unanswered(_))
}

/// Why [`start_ticket`] failed: before the prompt (nothing sent) or at it.
#[derive(Debug)]
pub enum StartError {
    Unsent(Error),
    Prompt(Error),
}

/// Start a ticket on the settled session of `pane`: a fresh session (best effort: a vetoing session keeps its own), the
/// move into `dir` (none for a session on a node, which runs in its replica), then `prompt`.
pub async fn start_ticket(
    host: &dyn SessionHost,
    pane: &str,
    dir: Option<&str>,
    prompt: &str,
) -> Result<(), StartError> {
    if let Err(e) = host.fresh_session(pane).await {
        tracing::info!("start: {pane}: fresh session kept: {}", e.message());
    }
    if let Some(dir) = dir {
        host.move_session(pane, dir)
            .await
            .map_err(StartError::Unsent)?;
    }
    host.prompt(pane, prompt).await.map_err(StartError::Prompt)
}

/// Whether `session` is starting a ticket right now: a dispatch or a reassignment marked it ([`mark_starting`]) less
/// than `STARTING_FOR` seconds before `now` and has not cleared it. The pass leaves such a session where it is.
pub fn starting(db: &Db, key: &str, session: &str, now: f64) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM starting_tickets WHERE project=? AND session=? AND ts > ? LIMIT 1",
            rusqlite::params![key, session, now - STARTING_FOR],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// One step [`settle_sessions`] took, as its log and the pass's outcome name it.
fn did(session: &str, what: &str) -> String {
    format!("{session} {what}")
}

/// For each live, idle session of `key`: start its running ticket when that waits (`pending_brief`), else keep it in that
/// ticket's worktree; a session holding no open ticket goes back to its own directory under `state`. A session holding
/// another open ticket that does not wait (one handed it out of order, by `subject assign` or a reassignment, may be
/// the one at work) is left alone until that one closes, and so is one being started by a dispatch or a reassignment. A step that fails
/// is logged and tried again on the next pass. The steps taken.
pub async fn settle_sessions(
    host: &dyn SessionHost,
    db: &Mutex<Db>,
    key: &str,
    state: &Path,
    now: f64,
) -> Result<Vec<String>, Error> {
    let sessions = list_sessions(&lock(db), key, now, ListOptions::default())?;
    let mut done = Vec::new();
    for session in sessions {
        let Some(pane) = session.pane.as_deref() else {
            continue;
        };
        let Ok(Some(status)) = host.status(pane).await else {
            continue;
        };
        if status.status.as_deref() != Some("idle") {
            continue;
        }
        let name = session.name.as_str();
        match settle_one(
            host,
            db,
            key,
            state,
            name,
            (pane, status.cwd.as_deref(), status.node.is_some()),
            now,
        )
        .await
        {
            Ok(Some(step)) => {
                tracing::info!("settle {key}: {step}");
                done.push(step);
            }
            Ok(None) => {}
            Err(e) => tracing::info!("settle {key}: {name}: {}", e.message()),
        }
    }
    Ok(done)
}

/// One idle session's step in [`settle_sessions`], if it needs one.
async fn settle_one(
    host: &dyn SessionHost,
    db: &Mutex<Db>,
    key: &str,
    state: &Path,
    name: &str,
    (pane, cwd, on_node): (&str, Option<&str>, bool),
    now: f64,
) -> Result<Option<String>, Error> {
    let running = {
        let db = lock(db);
        if starting(&db, key, name, now)? {
            return Ok(None);
        }
        let open = open_of_session(&db, key, name)?;
        let mut running = None;
        for (i, t) in open.iter().enumerate() {
            let (record, prompt) = (record_of(&db, key, &t.slug)?, pending(&db, key, &t.slug)?);
            if i == 0 {
                running = Some((record, prompt));
            } else if prompt.is_none() {
                // Not the cwd: a relaunch puts the session back home, at work or not.
                return Ok(None);
            }
        }
        running
    };
    let home = session_dir(name, state)?.to_string_lossy().into_owned();
    let Some((ticket, prompt)) = running else {
        if on_node || is_at(cwd, &home) {
            return Ok(None);
        }
        host.move_session(pane, &home).await?;
        return Ok(Some(did(name, "moved home")));
    };
    let worktree = ticket.worktree.filter(|w| Path::new(w).is_dir());
    match (prompt, worktree) {
        (Some(text), worktree) => {
            // No worktree on disk: it starts in the session's own directory, never in another ticket's worktree.
            let dir = worktree.unwrap_or_else(|| {
                tracing::info!(
                    "settle {key}: {name}: {} has no worktree on disk; starting it in {home}",
                    ticket.slug
                );
                home.clone()
            });
            // Cleared first: a crash, or a prompt whose answer is lost, leaves a ticket the idle wake names, never a
            // second start that would drop the first one's session. Re-armed only when nothing was delivered.
            mark_started(&lock(db), key, &ticket.slug, now)?;
            let dir = (!on_node).then_some(dir.as_str());
            match start_ticket(host, pane, dir, &text).await {
                Ok(()) => Ok(Some(did(name, &format!("started {}", ticket.slug)))),
                Err(StartError::Unsent(e)) => {
                    set_pending(&lock(db), key, &ticket.slug, &text)?;
                    Err(e)
                }
                Err(StartError::Prompt(e)) => {
                    if undelivered(&e) {
                        set_pending(&lock(db), key, &ticket.slug, &text)?;
                    }
                    Err(e)
                }
            }
        }
        (None, Some(worktree)) if !on_node && !is_at(cwd, &worktree) => {
            host.move_session(pane, &worktree).await?;
            Ok(Some(did(name, &format!("moved back into {}", ticket.slug))))
        }
        (None, _) => Ok(None),
    }
}
