//! Once-only nudges: advice a session gets the first time it does something discouraged on a ticket, as a refusal,
//! and never again for that ticket. One `nudges` row per (workspace, session, ticket, nudge), written with the
//! refusal, so a restarted session is not nudged twice; the session's next attempt goes through.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

/// A discouraged step a session is nudged away from once per ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nudge {
    /// Proposing a condition written in shell instead of Python or TypeScript.
    ShellCondition,
    /// Parking a ticket on the user with no condition watching the step.
    ParkOnUser,
}

impl Nudge {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ShellCondition => "shell-condition",
            Self::ParkOnUser => "park-on-user",
        }
    }
}

/// Refused with `advice` the first time `session` takes step `nudge` on ticket `slug`, recording that it was nudged;
/// `Ok` every later time. The record is written before the refusal returns, so the next attempt passes.
pub fn nudge_once(
    db: &Db,
    key: &str,
    session: &str,
    slug: &str,
    nudge: Nudge,
    advice: impl FnOnce() -> String,
    now: f64,
) -> Result<(), Error> {
    let fresh = db.conn().execute(
        "INSERT OR IGNORE INTO nudges (workspace, session, slug, nudge, nudged_ts) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![key, session, slug, nudge.as_str(), now],
    )? > 0;
    if fresh {
        return Err(Error::refused(advice()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Nudge, nudge_once};

    #[test]
    fn a_nudge_refuses_once_per_session_and_ticket_then_lets_every_later_call_through() {
        let db = overlord_db::testdb();
        let nudge = |session: &str, slug: &str, what: Nudge| {
            nudge_once(&db, "/w", session, slug, what, || "advice".to_owned(), 1.0)
        };
        let first = nudge("Ann", "a", Nudge::ParkOnUser);
        assert_eq!(
            first.as_ref().map_err(overlord_core::Error::message),
            Err("advice")
        );
        assert!(
            nudge("Ann", "a", Nudge::ParkOnUser).is_ok(),
            "the second park by Ann on a goes through"
        );
        assert!(
            nudge("Ann", "a", Nudge::ParkOnUser).is_ok(),
            "and every later one"
        );
        assert!(
            nudge("Ann", "b", Nudge::ParkOnUser).is_err(),
            "another ticket is nudged again"
        );
        assert!(
            nudge("Bob", "a", Nudge::ParkOnUser).is_err(),
            "another session is nudged again"
        );
        assert!(
            nudge("Ann", "a", Nudge::ShellCondition).is_err(),
            "another nudge is its own"
        );
    }
}
