//! A ticket starts in a fresh session, rolled only between
//! tickets and only on a settled child (`SessionHost::fresh_session`); the brief, model and mail binding stay. TS's
//! "between tickets" read the state machine (a claimed or set-aside ticket, a coordinated one); a light ticket has no
//! state, so the session is between tickets when it holds no other open ticket.

use overlord_core::Error;
use rusqlite::OptionalExtension as _;

use super::Swarm;

/// Whether `agent` may leave its session for `slug`: it holds no other open ticket.
pub fn between_tickets(
    db: &overlord_db::Db,
    key: &str,
    session: &str,
    slug: &str,
) -> Result<bool, Error> {
    let held: Option<String> = db
        .conn()
        .query_row(
            "SELECT slug FROM subjects WHERE workspace=? AND slug != ? AND session=? AND closed_ts IS NULL LIMIT 1",
            [key, slug, session],
            |r| r.get(0),
        )
        .optional()?;
    Ok(held.is_none())
}

/// Roll `agent` onto a new session before it is mailed `slug`, when it is between tickets. Never fails: a busy,
/// vetoing or unreachable child keeps its session, and the ticket goes out anyway. True when it rolled.
pub async fn fresh_for_ticket(
    s: &Swarm,
    key: &str,
    session: &str,
    pane: Option<&str>,
    slug: &str,
) -> bool {
    let Some(pane) = pane else {
        return false;
    };
    let between = between_tickets(&s.db(), key, session, slug);
    match between {
        Ok(true) => {}
        Ok(false) => return false,
        Err(e) => {
            tracing::info!("fresh: {key} {session} {slug}: kept: {}", e.message());
            return false;
        }
    }
    match s.host.fresh_session(pane).await {
        Ok(rolled) => {
            tracing::info!("fresh: {key} {session} {slug}: {rolled}");
            true
        }
        Err(e) => {
            tracing::info!("fresh: {key} {session} {slug}: kept: {}", e.message());
            false
        }
    }
}
