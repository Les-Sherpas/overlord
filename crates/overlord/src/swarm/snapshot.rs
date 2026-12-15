//! Record every agent's session file in the db, so a restart resumes that conversation.
//!
//! The session host knows the path while the child lives: overlordd runs this every `SNAPSHOT_SECONDS`
//! (`daemon::boot`). Only a session running the agent counts, and only in the home its row records: a row still naming
//! a pane id no home has reads nothing until `restore` rewrites it. A home with no session, or gone, keeps the row it
//! had.

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;

use super::Swarm;
use crate::daemon::boot::Pass;
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_host::{PROGRAM, SessionPane};
use crate::store::sessions::{
    ListOptions, main_session, session_file_of, sessions, set_session_file, standing_sessions,
};
use crate::store::workspaces::workspace_keys;

/// One session a snapshot recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recorded {
    pub workspace: String,
    pub session: String,
    pub profile: Profile,
    pub session_file: String,
}

/// True when the home the host reports is the one the row records.
pub fn pane_own(p: Option<&SessionPane>, home: Option<&str>) -> bool {
    match (p, home) {
        (Some(p), Some(home)) if !home.is_empty() => p.home_id.as_deref() == Some(home),
        _ => false,
    }
}

/// One session a snapshot reads: its profile, name, recorded pane and home.
struct Watched {
    profile: Profile,
    name: String,
    pane: Option<String>,
    home: Option<String>,
}

/// Every workspace's main session, workers and standing sessions, in `created_ts, key` order.
fn watched(db: &Db) -> Result<Vec<(String, Vec<Watched>)>, Error> {
    let keys = workspace_keys(db)?;
    let mut out = Vec::new();
    for key in keys {
        let mut rows = vec![main_session(db, &key)?];
        rows.extend(sessions(db, &key, ListOptions::default())?);
        rows.extend(standing_sessions(db, &key)?);
        let watched = rows
            .into_iter()
            .map(|r| Watched {
                profile: r.profile.unwrap_or(Profile::Worker),
                name: r.name,
                pane: r.pane,
                home: r.home,
            })
            .collect();
        out.push((key, watched));
    }
    Ok(out)
}

/// Record the session each session's own home runs, where it changed.
pub async fn snapshot(s: &Swarm) -> Result<Vec<Recorded>, Error> {
    let mut recorded = Vec::new();
    let workspaces = watched(&s.db())?;
    for (key, sessions) in workspaces {
        for session in sessions {
            let mut p = None;
            if let Some(pane) = session.pane.as_deref().filter(|p| !p.is_empty()) {
                match s.host.status(pane).await {
                    Ok(found) => p = found,
                    // the session host unreachable or answered oddly: nothing recorded this tick.
                    Err(e) if e.is_refusal() => {
                        tracing::info!("snapshot: {key} {}: {}", session.name, e.message());
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            if !pane_own(p.as_ref(), session.home.as_deref())
                || p.as_ref().and_then(|p| p.session.as_deref()) != Some(PROGRAM)
            {
                continue;
            }
            let Some(session_file) = s.host.session_path(p.as_ref()).filter(|s| !s.is_empty())
            else {
                continue;
            };
            let db = s.db();
            if session_file_of(&db, &key, &session.name)?.as_deref() != Some(session_file.as_str())
            {
                set_session_file(&db, &key, &session.name, Some(&session_file))?;
                recorded.push(Recorded {
                    workspace: key.clone(),
                    session: session.name,
                    profile: session.profile,
                    session_file,
                });
            }
        }
    }
    Ok(recorded)
}

/// One snapshot pass: record every session's file, log what changed (`snapshotPass`).
pub async fn snapshot_pass(s: &Swarm) -> Result<(), Error> {
    for r in snapshot(s).await? {
        tracing::info!(
            "snapshot: {} {} {} → {}",
            r.workspace,
            r.profile.name(),
            r.session,
            r.session_file
        );
    }
    Ok(())
}

/// The boot loop's `snapshot` pass.
#[derive(Debug, Default, Clone, Copy)]
pub struct SnapshotPass;

impl Pass for SnapshotPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(snapshot_pass(s))
    }
}
