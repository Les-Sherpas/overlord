//! `stop` closes the workspace's session and standing-role homes, deletes the briefs, pauses every schedule (the
//! scans' and the jobs'), and marks the workspace stopped.
//!
//! Light ticket model: a ticket has no state, so stopping pauses none (TS paused every open subject); the tickets stay
//! open with their retired sessions, for the record. The janitor is not ported, so there is no `janitor_sweep` key.

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_core::jobs::JOBS;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Map, Value, json};

use super::Swarm;
use super::panes::{brief_dir, closable_home};
use crate::store::sessions::{
    ListOptions, list_sessions, main_session, retire_worker, sessions, standing_sessions,
};

/// One home `stop` closes: its pane, the session in it, its status, and what closing it answered.
#[derive(Debug, Clone)]
struct Target {
    pane: String,
    session: String,
    status: Option<String>,
    error: Option<String>,
}

/// The key's live workers, then each standing session, with the pane the db records.
fn sessions_of(db: &Db, key: &str) -> Result<Vec<(String, Option<String>)>, Error> {
    Ok(sessions(db, key, ListOptions::default())?
        .into_iter()
        .chain(standing_sessions(db, key)?)
        .map(|a| (a.name, a.pane))
        .collect())
}

/// Each distinct pane the host knows, its status read once; never the main session's pane or home.
async fn targets_of(s: &Swarm, key: &str) -> Result<Vec<Target>, Error> {
    let main = main_session(&s.db(), key)?;
    let mut targets = Vec::new();
    let mut seen = BTreeSet::new();
    let recorded = sessions_of(&s.db(), key)?;
    for (session, pane) in recorded {
        let Some(pane) = pane.filter(|p| !p.is_empty()) else {
            continue;
        };
        if !seen.insert(pane.clone()) {
            continue;
        }
        if main.pane.as_deref() == Some(pane.as_str())
            || !closable_home(Some(&pane), main.home.as_deref())
        {
            continue;
        }
        if let Some(info) = s.host.status(&pane).await? {
            targets.push(Target {
                pane,
                session,
                status: info.status,
                error: None,
            });
        }
    }
    Ok(targets)
}

/// Stop each target's session, then mark the ones the host still shows open.
async fn close_targets(s: &Swarm, targets: &mut [Target]) -> Result<(), Error> {
    for t in targets.iter_mut() {
        t.error = s.host.stop(&t.pane).await?;
    }
    let still = s.host.homes().await?;
    for t in targets.iter_mut() {
        if t.error.is_none() && still.contains_key(&t.pane) {
            t.error = Some("still open".to_owned());
        }
    }
    Ok(())
}

/// Disable a cron row, so no mail piles up for a session that is gone; `spawn` re-enables it. Null when the workspace
/// has no such row.
fn pause_cron_row(s: &Swarm, key: &str, name: &str) -> Result<Value, Error> {
    let db = s.db();
    let exists: Option<i64> = db
        .conn()
        .query_row(
            "SELECT 1 AS one FROM crons WHERE workspace=? AND name=?",
            [key, name],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Ok(Value::Null);
    }
    let scheduler = s.pause_cron.pause(&db, key, name, s.now())?;
    Ok(json!({ "enabled": false, "scheduler": scheduler }))
}

/// `stop`: refused while a session is mid-ticket unless `close_working`.
pub async fn stop(s: &Swarm, key: &str, close_working: bool) -> Result<Value, Error> {
    let state = s.state_dir()?;
    let mut targets = targets_of(s, key).await?;
    let working: Vec<Value> = targets
        .iter()
        .filter(|t| t.status.as_deref() == Some("working"))
        .map(|t| json!({ "pane": t.pane, "session": t.session, "status": t.status }))
        .collect();
    if !working.is_empty() && !close_working {
        let mut detail = Map::new();
        detail.insert("working".to_owned(), Value::Array(working));
        return Err(Error::needs_human(
            "sessions mid-subject: confirm, then pass --close-working",
            detail,
        ));
    }
    close_targets(s, &mut targets).await?;
    let home = crate::vigie::config::home(&s.db(), &s.env)?;
    s.db().tx(|conn| -> Result<(), Error> {
        conn.execute(
            "UPDATE workspaces SET stopped_ts=? WHERE key=?",
            rusqlite::params![s.now(), key],
        )?;
        crate::vigie::outbox::home_paused(conn, &home, key, s.now(), "stopped", true)?;
        Ok(())
    })?;
    let briefs = brief_dir(key, state.path());
    match std::fs::remove_dir_all(&briefs) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let closed: Vec<&Target> = targets.iter().filter(|t| t.error.is_none()).collect();
    let closed_names: BTreeSet<&str> = closed.iter().map(|t| t.session.as_str()).collect();
    {
        let db = s.db();
        for w in list_sessions(&db, key, s.now(), ListOptions::default())? {
            if closed_names.contains(w.name.as_str()) {
                retire_worker(&db, key, &w.name, s.now(), true)?;
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "closed".to_owned(),
        closed
            .iter()
            .map(|t| json!({ "session": t.session, "home": t.pane }))
            .collect(),
    );
    out.insert(
        "failed".to_owned(),
        targets
            .iter()
            .filter(|t| t.error.is_some())
            .map(|t| json!({ "session": t.session, "home": t.pane, "error": t.error }))
            .collect(),
    );
    out.insert(
        "briefs_deleted".to_owned(),
        briefs.to_string_lossy().into_owned().into(),
    );
    // Each job's paused row, null when the workspace does not run it.
    for (_, job) in JOBS {
        out.insert(
            job.cron.replacen('-', "_", 1),
            pause_cron_row(s, key, job.cron)?,
        );
    }
    Ok(Value::Object(out))
}
