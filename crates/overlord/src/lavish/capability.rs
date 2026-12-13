//! The capabilities that let the user's web session read an artifact's content through the proxy (`proxy`): the browser's
//! sandboxed frame has an opaque origin and sends no cookie, so the path itself carries the authority. One is minted by an
//! authenticated call from the web session, bound to the lavish key and to that web session, and kept in memory (a restart
//! drops them; the viewer asks again). [`Capabilities`] is generic over what a capability opens: an artifact's [`Grant`] here,
//! a plugin screen's in `crate::plugins::frame`, under the same TTL and cap.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use overlord_core::{Env, Error};
use overlord_db::Db;

use crate::api::auth::base64url;
use crate::api::auth::sessions::live_session;
use crate::digest::random_bytes;

/// `lavish.capability-ttl-seconds` at its code default, in seconds: how long a capability opens, 12 hours.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub const TTL: f64 = crate::config::daemon::CAPABILITY_TTL_DEFAULT as f64;

/// `lavish.capability-ttl-seconds` (`overlordd.json`), in seconds: how long a capability opens.
pub fn ttl(env: &Env) -> f64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of seconds, far below f64's exact range"
    )]
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::CAPABILITY_TTL,
        crate::config::daemon::CAPABILITY_TTL_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::CAPABILITY_TTL_DEFAULT) as f64;
    seconds
}
/// The most capabilities held at once; the oldest go first.
pub const MAX_HELD: usize = 1024;

/// What a capability opens: one artifact's lavish key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub workspace: String,
    pub id: String,
    pub key: String,
}

struct Entry<G> {
    grant: G,
    web_session: String,
    minted: f64,
}

pub struct Capabilities<G> {
    /// How long a minted capability opens, from `lavish.capability-ttl-seconds`, fixed when the runtime starts.
    ttl: f64,
    held: Mutex<HashMap<String, Entry<G>>>,
}

impl<G> Capabilities<G> {
    /// The capabilities of a runtime built with `env`.
    pub fn of_env(env: &Env) -> Capabilities<G> {
        Capabilities {
            ttl: ttl(env),
            held: Mutex::default(),
        }
    }
}

impl<G> Default for Capabilities<G> {
    /// A test's or a probe's: the code default's TTL.
    fn default() -> Self {
        Capabilities {
            ttl: TTL,
            held: Mutex::default(),
        }
    }
}

impl<G> std::fmt::Debug for Capabilities<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capabilities").finish_non_exhaustive()
    }
}

impl<G: Clone> Capabilities<G> {
    /// A capability for `grant`, bound to `web_session` (the id of the user's passkey session): 32 random bytes, base64url.
    pub fn mint(&self, grant: G, web_session: &str, now: f64) -> Result<String, Error> {
        let cap = base64url(&random_bytes(32)?);
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|_, entry| entry.minted + self.ttl > now);
        while held.len() >= MAX_HELD {
            let oldest = held
                .iter()
                .min_by(|a, b| a.1.minted.total_cmp(&b.1.minted))
                .map(|(cap, _)| cap.clone());
            match oldest {
                Some(oldest) => held.remove(&oldest),
                None => break,
            };
        }
        held.insert(
            cap.clone(),
            Entry {
                grant,
                web_session: web_session.to_owned(),
                minted: now,
            },
        );
        Ok(cap)
    }

    /// What `cap` opens at `now`: it is unexpired and its web session still lives (a logout or a revoke ends it).
    pub fn lookup(&self, cap: &str, now: f64, db: &Db) -> Option<G> {
        let (grant, session, minted) = {
            let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = held.get(cap)?;
            (entry.grant.clone(), entry.web_session.clone(), entry.minted)
        };
        if minted + self.ttl <= now {
            return None;
        }
        live_session(db, &session, now).ok().flatten()?;
        Some(grant)
    }

    /// How many are held (a test's).
    pub fn held(&self) -> usize {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;

    use super::*;
    use crate::api::auth::sessions::{create_session, revoke_all};

    fn grant() -> Grant {
        Grant {
            workspace: "/w".into(),
            id: "art-aaaaaaaa".into(),
            key: "k1".into(),
        }
    }

    #[test]
    fn a_capability_is_32_random_bytes_in_base64url_and_two_differ() {
        let caps = Capabilities::default();
        let a = caps.mint(grant(), "s", 1.0).unwrap();
        let b = caps.mint(grant(), "s", 1.0).unwrap();
        assert_eq!(a.len(), 43);
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        assert_ne!(a, b);
    }

    #[test]
    fn it_opens_for_twelve_hours_while_its_web_session_lives_and_not_after() {
        let db = testdb();
        let (_cookie, session) = create_session(&db, "user", 100.0).unwrap();
        let caps = Capabilities::default();
        let cap = caps.mint(grant(), &session.id, 100.0).unwrap();
        assert_eq!(caps.lookup(&cap, 101.0, &db), Some(grant()));
        assert_eq!(caps.lookup("nope", 101.0, &db), None);
        assert_eq!(caps.lookup(&cap, 100.0 + TTL + 1.0, &db), None);
        revoke_all(&db, "user").unwrap();
        assert_eq!(caps.lookup(&cap, 101.0, &db), None);
    }

    #[test]
    fn minting_forgets_the_expired_ones_and_never_holds_more_than_the_cap() {
        let db = testdb();
        let (_cookie, session) = create_session(&db, "user", 100.0).unwrap();
        let caps = Capabilities::default();
        let old = caps.mint(grant(), &session.id, 100.0).unwrap();
        for _ in 0..(MAX_HELD + 5) {
            caps.mint(grant(), &session.id, 100.0 + TTL + 1.0).unwrap();
        }
        assert!(caps.held() <= MAX_HELD);
        assert_eq!(caps.lookup(&old, 100.0 + TTL + 2.0, &db), None);
    }
}
