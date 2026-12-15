//! Sign-ins begun, one row each: keyed by the `state` Google returns with the code, holding what the callback needs
//! (`google::Pending`) until it comes back, single-use, and void after five minutes.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

/// Which sign-in a challenge belongs to: Google's, the only one since schema step 108.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeKind {
    Google,
}

impl ChallengeKind {
    fn as_str(self) -> &'static str {
        match self {
            ChallengeKind::Google => "google",
        }
    }
}

/// Five minutes.
pub const CHALLENGE_SECONDS: f64 = 5.0 * 60.0;

/// Keep one sign-in's `state` under its `challenge`, sweeping the expired ones.
pub fn store_challenge(
    db: &Db,
    kind: ChallengeKind,
    challenge: &str,
    state: &str,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO web_challenges (id, kind, state, created_ts) VALUES (?, ?, ?, ?)",
        params![challenge, kind.as_str(), state, now],
    )?;
    db.conn().execute(
        "DELETE FROM web_challenges WHERE created_ts < ?",
        params![now - CHALLENGE_SECONDS],
    )?;
    Ok(())
}

/// Take one challenge, answering its sign-in's state while it is live: the DELETE is the take, so two callbacks can
/// never spend the same value.
pub fn consume_challenge(
    db: &Db,
    kind: ChallengeKind,
    challenge: &str,
    now: f64,
) -> Result<Option<String>, Error> {
    let taken: Option<(String, f64)> = db
        .conn()
        .query_row(
            "DELETE FROM web_challenges WHERE id = ? AND kind = ? RETURNING state, created_ts",
            params![challenge, kind.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(taken.and_then(|(state, at)| (at >= now - CHALLENGE_SECONDS).then_some(state)))
}
