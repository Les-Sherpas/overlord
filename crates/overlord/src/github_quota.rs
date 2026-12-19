//! What overlordd knows of GitHub's hourly rate limits, per token and per pool (GraphQL's 5000 points, REST's `core`
//! 5000 requests), learnt from GitHub's own answers: the `x-ratelimit-*` headers of every REST read
//! (`merge::gh_rest`) and of every plugin GraphQL read (`plugins::github`). A spent pool is never asked again before
//! its reset: each read refuses at once with the reset time ([`refusal`]), the slots pass raises one host alert per
//! spent pool until then ([`publish`]), and `merge status` leads with it ([`status_lines`]).
//!
//! One [`QuotaBook`] per [`crate::github_app::daemon::DaemonGithub`], shared by every [`GhAuth`] it gives: every caller
//! of one token shares its quota, whoever spent it. Its times are wall-clock epoch seconds, as GitHub's resets are.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::clock::{Clock, SystemClock};
use overlord_core::time::hhmm;
use overlord_db::Db;

use crate::digest::sha256_hex;
use crate::github_app::daemon::GhAuth;
use crate::locks::lock;
use crate::store::host_alerts;

/// One of GitHub's rate-limit pools, as `x-ratelimit-resource` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pool {
    Graphql,
    Core,
}

impl Pool {
    pub const fn as_str(self) -> &'static str {
        match self {
            Pool::Graphql => "graphql",
            Pool::Core => "core",
        }
    }

    /// The pool `x-ratelimit-resource` names; `None` for the others (search, code scanning…), which overlordd does
    /// not track.
    pub fn of_resource(resource: &str) -> Option<Pool> {
        match resource.trim() {
            "graphql" => Some(Pool::Graphql),
            "core" => Some(Pool::Core),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Pool::Graphql => "GraphQL",
            Pool::Core => "REST",
        }
    }
}

/// What GitHub last said of one token's pool: who the token is (for a message), what remains, and when the hour
/// resets (epoch seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub who: String,
    pub remaining: i64,
    pub reset: f64,
}

/// What a refusal without a reset GitHub named waits (a secondary limit with no `retry-after`).
pub const SECONDARY_WAIT_SECONDS: f64 = 60.0;

/// The book's key of the token `auth` carries, never the token itself: `active` for the active `gh` account, else a
/// digest of the token.
pub fn token_key(auth: &GhAuth) -> String {
    auth.token()
        .map_or_else(|| "active".to_owned(), token_key_of)
}

/// The book's key of `token`.
pub fn token_key_of(token: &str) -> String {
    sha256_hex(token.as_bytes())
        .get(..16)
        .unwrap_or_default()
        .to_owned()
}

/// The wall clock the ledger reads: GitHub's resets are wall-clock epoch seconds.
pub fn wall_now() -> f64 {
    SystemClock.now()
}

/// Each token's pools as GitHub last answered them.
#[derive(Debug, Default)]
pub struct QuotaBook {
    windows: Mutex<HashMap<(String, Pool), Window>>,
}

impl QuotaBook {
    /// Record what GitHub said of `key`'s `pool`: `remaining` until `reset`.
    pub fn note(&self, key: &str, who: &str, pool: Pool, remaining: i64, reset: f64) {
        lock(&self.windows).insert(
            (key.to_owned(), pool),
            Window {
                who: who.to_owned(),
                remaining,
                reset,
            },
        );
    }

    /// What the book holds of `key`'s `pool` at `now`; `None` once its hour reset.
    pub fn window(&self, key: &str, pool: Pool, now: f64) -> Option<Window> {
        let mut windows = lock(&self.windows);
        let at = (key.to_owned(), pool);
        let found = windows.get(&at).cloned()?;
        if now >= found.reset {
            windows.remove(&at);
            return None;
        }
        Some(found)
    }

    /// The reset of `key`'s `pool` while it is spent at `now`.
    pub fn spent_until(&self, key: &str, pool: Pool, now: f64) -> Option<f64> {
        self.window(key, pool, now)
            .filter(|w| w.remaining <= 0)
            .map(|w| w.reset)
    }

    /// Every pool spent at `now`, by pool then token.
    pub fn spent(&self, now: f64) -> Vec<(String, Pool, Window)> {
        let mut windows = lock(&self.windows);
        windows.retain(|_, w| now < w.reset);
        let mut out: Vec<(String, Pool, Window)> = windows
            .iter()
            .filter(|(_, w)| w.remaining <= 0)
            .map(|((key, pool), w)| (key.clone(), *pool, w.clone()))
            .collect();
        out.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
        out
    }
}

/// The refusal of `what`, not sent because `who`'s `pool` is spent until `reset`.
pub fn refusal(who: &str, pool: Pool, reset: f64, what: &str) -> Error {
    Error::refused(format!(
        "{what}: GitHub's {} quota of {who} is spent until {} (epoch {}): overlord waits for its reset instead of \
         asking again",
        pool.label(),
        hhmm(reset),
        reset.ceil()
    ))
}

/// The host alert key of `key`'s spent `pool`.
fn alert_key(key: &str, pool: Pool) -> String {
    format!("{ALERT_PREFIX}{}-{key}", pool.as_str())
}

const ALERT_PREFIX: &str = "github-quota-";

/// Raise one host alert per pool `book` has spent at `now`, lasting until its reset: the panel shows it, and
/// `merge status` leads with it.
pub fn publish(db: &Db, book: &QuotaBook, now: f64) -> Result<(), Error> {
    for (key, pool, w) in book.spent(now) {
        // Within 1 s and a day: a reset GitHub names is never further than its hour.
        let ttl = Duration::from_secs_f64((w.reset - now).ceil().clamp(1.0, 86_400.0)).as_secs();
        let ttl = u32::try_from(ttl).unwrap_or(86_400);
        host_alerts::put(
            db,
            &alert_key(&key, pool),
            &format!(
                "GitHub {} quota of {} spent until {}",
                pool.label(),
                w.who,
                hhmm(w.reset)
            ),
            "overlord asks nothing more of that pool until its reset: slots settle on the clock, a land waits with its \
             step saying so, and a verb that needs it is refused with the reset time.",
            Some(ttl),
            now,
        )?;
    }
    Ok(())
}

/// The lines `merge status` leads with while a GitHub quota is spent.
pub fn status_lines(db: &Db, now: f64) -> Result<Vec<String>, Error> {
    Ok(host_alerts::live(db, now)?
        .into_iter()
        .filter(|a| a.key.starts_with(ALERT_PREFIX))
        .map(|a| a.what)
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use overlord_db::testdb;

    use super::*;

    const T0: f64 = 1_800_000_000.0;

    #[test]
    fn a_spent_pool_refuses_until_its_reset_and_frees_itself_after() {
        let book = QuotaBook::default();
        book.note("k", "gh account q1", Pool::Graphql, 0, T0 + 600.0);
        assert_eq!(book.spent_until("k", Pool::Graphql, T0), Some(T0 + 600.0));
        assert_eq!(
            book.spent_until("k", Pool::Core, T0),
            None,
            "REST keeps its own pool"
        );
        assert_eq!(book.spent_until("k", Pool::Graphql, T0 + 600.0), None);
        assert!(
            book.window("k", Pool::Graphql, T0).is_none(),
            "the lapsed window is dropped"
        );
    }

    #[test]
    fn a_pool_with_requests_left_is_not_spent() {
        let book = QuotaBook::default();
        book.note("k", "gh account q2", Pool::Core, 12, T0 + 600.0);
        assert_eq!(book.spent_until("k", Pool::Core, T0), None);
        assert_eq!(book.window("k", Pool::Core, T0).unwrap().remaining, 12);
    }

    #[test]
    fn the_refusal_names_the_pool_the_account_and_the_reset() {
        let e = refusal(
            "gh account q3",
            Pool::Core,
            T0 + 0.5,
            "gh api repos/o/r/pulls/1",
        );
        assert!(e.is_refusal());
        assert!(
            e.message().starts_with(
                "gh api repos/o/r/pulls/1: GitHub's REST quota of gh account q3 is spent until"
            ),
            "{}",
            e.message()
        );
        assert!(
            e.message().contains("(epoch 1800000001)"),
            "{}",
            e.message()
        );
    }

    #[test]
    fn a_spent_pool_raises_an_alert_until_its_reset_that_merge_status_shows() {
        let db = testdb();
        let book = QuotaBook::default();
        book.note("k", "gh account q5", Pool::Graphql, 0, T0 + 120.0);
        book.note("k", "gh account q5", Pool::Core, 40, T0 + 120.0);
        publish(&db, &book, T0).unwrap();
        let lines = status_lines(&db, T0).unwrap();
        assert_eq!(lines.len(), 1, "only the spent pool: {lines:?}");
        assert!(
            lines[0].starts_with("GitHub GraphQL quota of gh account q5 spent until"),
            "{lines:?}"
        );
        assert!(
            status_lines(&db, T0 + 121.0).unwrap().is_empty(),
            "the alert lapses with the reset"
        );
    }

    #[test]
    fn the_key_never_holds_the_token() {
        let key = token_key(&GhAuth::account("a", "ghp_secret".to_owned()));
        assert!(!key.contains("secret"));
        assert_eq!(key.len(), 16);
        assert_eq!(token_key(&GhAuth::active()), "active");
    }
}
