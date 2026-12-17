//! Autoclose: a ticket whose every pull request link merged, whose session settled and that has no open ask, task link
//! or card closes itself (`done-autoclose`, docs/specs/2026-12-17-agent-idleness.md, "Overlord writes"). Owned by
//! slice G2. [`SelfCloseLoop`](crate::swarm::self_close::SelfCloseLoop) finds the candidates and reads whether the
//! session settled; the close here is the same as `subject close`'s, so the caller runs the close hooks on it.

use overlord_core::Error;
use overlord_db::Db;

use super::records::covered;
use crate::store::tickets::{self, Closed, OPEN_TICKET_SQL};

/// Who the close is by.
const CLOSER: &str = "overlord";
/// What the close records.
const WHY: &str = "every PR merged";

/// Whether `slug`, held by `session`, is done: at least one pull request link, every one merged, and nothing that
/// records a stop (an ask, a task link, a card, a derived wait) left open.
fn done(db: &Db, key: &str, slug: &str, session: &str, now: f64) -> Result<bool, Error> {
    let c = covered(db, key, slug, Some(session), now)?;
    Ok(c.all_merged && !c.ask && c.deps == 0 && c.cards == 0 && !c.derived && !c.legacy_wait)
}

/// The open tickets of `key` with a session and a pull request link, as `(slug, session)`, whose work is done
/// ([`done`]): what is left to ask is whether the session settled.
pub fn candidates(db: &Db, key: &str, now: f64) -> Result<Vec<(String, String)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT s.slug, s.session FROM subjects s
          WHERE s.workspace=?1 AND {OPEN_TICKET_SQL} AND s.session IS NOT NULL
            AND EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND p.pr IS NOT NULL)
          ORDER BY s.slug"
    ))?;
    let held = stmt
        .query_map([key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for (slug, session) in held {
        if done(db, key, &slug, &session, now)? {
            out.push((slug, session));
        }
    }
    Ok(out)
}

/// Close `slug` by "overlord", why "every PR merged", when its work is [`done`] and `settled` says its session is
/// settled. `None` when it stays open. The close hooks are the caller's to run on what comes back.
pub fn autoclose(
    db: &Db,
    key: &str,
    slug: &str,
    settled: bool,
    now: f64,
) -> Result<Option<Closed>, Error> {
    if !settled {
        return Ok(None);
    }
    let ticket = tickets::get(db, key, slug)?;
    let Some(session) = ticket
        .session
        .as_deref()
        .filter(|_| ticket.closed.is_none())
    else {
        return Ok(None);
    };
    if !done(db, key, slug, session, now)? {
        return Ok(None);
    }
    Ok(Some(tickets::close(db, key, slug, CLOSER, WHY, now)?))
}
