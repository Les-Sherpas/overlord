//! The user's ladder: the five levels one main-only setting picks for an act the guard refuses by default, shared by
//! `gh pr merge --admin` (`merge.admin`, [`super::admin_grants`]) and a plain `git push` to a protected branch
//! (`guard.push`, [`super::push_grants`]). Each module keeps its own table, its own scope (a pull request, a branch) and
//! its own texts; the levels, what each does, when a yes lapses and when tightening the ladder voids it live here.
//!
//! - `on` (the default): refused, always; a yes changes nothing.
//! - `ask-every-time`: refused until the user's yes; the act it lets through spends it.
//! - `ask-until-revoked`: a yes lasts [`Ladder::window_minutes`] (24 h by default) after it was given; a revoke ends it
//!   sooner.
//! - `ask-once`: a yes lasts until revoked.
//! - `off`: nothing asked, nothing refused; every act is recorded.
//!
//! A yes is void once the stored level is tightened below the level it was given at, so turning the ladder down takes
//! effect on the next check and turning it back up resurrects nothing beyond the level a yes was given at.

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::{
    ADMIN_MERGE, ADMIN_MERGE_WINDOW, ADMIN_MERGE_WINDOW_MINUTES, LADDER_LEVEL_DEFAULT,
    LADDER_LEVELS, PROTECTED_PUSH, PROTECTED_PUSH_WINDOW, PROTECTED_PUSH_WINDOW_MINUTES,
};
use crate::store::stored::{stored_choice, stored_int};

/// One ladder: the setting that picks its level and the setting of its `ask-until-revoked` window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ladder {
    pub setting: &'static str,
    pub window_setting: &'static str,
    pub window_default_minutes: i64,
}

/// `merge.admin`: who may merge with `gh pr merge --admin`.
pub const ADMIN_MERGE_LADDER: Ladder = Ladder {
    setting: ADMIN_MERGE,
    window_setting: ADMIN_MERGE_WINDOW,
    window_default_minutes: ADMIN_MERGE_WINDOW_MINUTES,
};

/// `guard.push`: who may `git push` to a protected branch.
pub const PROTECTED_PUSH_LADDER: Ladder = Ladder {
    setting: PROTECTED_PUSH,
    window_setting: PROTECTED_PUSH_WINDOW,
    window_default_minutes: PROTECTED_PUSH_WINDOW_MINUTES,
};

/// What a level does with the guarded act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stance {
    /// `on`: refused, a yes or not.
    Refuse,
    /// The three asking levels: allowed with a live yes given to the acting session.
    Ask,
    /// `off`: allowed to anyone, recorded.
    Allow,
}

/// What `level` does with the guarded act; an unknown level refuses, as `on` does.
pub fn stance(level: &str) -> Stance {
    match level {
        "off" => Stance::Allow,
        "ask-every-time" | "ask-until-revoked" | "ask-once" => Stance::Ask,
        _ => Stance::Refuse,
    }
}

/// A level's looseness: `on` 0 the tightest, `off` 4 the loosest; an unknown level is `on`'s.
pub fn rank(level: &str) -> usize {
    LADDER_LEVELS
        .iter()
        .position(|known| *known == level)
        .unwrap_or(0)
}

/// Whether a yes given at level `given`, lapsing at `expires` (`None`: never), still holds at `now` with the ladder at
/// `current`: unexpired, and the ladder not tightened below the level it was given at.
pub fn yes_holds(given: &str, expires: Option<f64>, now: f64, current: &str) -> bool {
    expires.is_none_or(|expires| now < expires) && rank(current) >= rank(given)
}

/// Whether a yes given at `level` is spent by the act it lets through: only `ask-every-time`'s, which is also why such a
/// yes names its one act and never a whole scope.
pub fn spent_by_use(level: &str) -> bool {
    level == "ask-every-time"
}

/// A yes as its table stores it, whatever its scope: the level it was given at and when it lapses.
pub trait Yes {
    fn given_at(&self) -> &str;
    fn expires_ts(&self) -> Option<f64>;
}

/// A repository spelled `owner/name`, as GitHub, every merge slot and the guard reading a GitHub remote spell it: a yes
/// stored under any other spelling would never match an act.
pub fn named_repo(repo: &str) -> Result<(), Error> {
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    let spelled = repo.split_once('/').is_some_and(|(owner, name)| {
        part(owner) && part(name) && !name.to_ascii_lowercase().ends_with(".git")
    });
    if spelled {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "`{repo}` is not a repository spelled owner/name (as `Les-Sherpas/overlord`)"
        )))
    }
}

impl Ladder {
    /// Whether the guarded act may run when `session` runs it: `off` lets any caller through; the asking levels need
    /// `live_yes(session)`, whether a live yes covers that session's act; `on` and a caller no session proves never
    /// pass.
    pub fn allowed(
        &self,
        db: &Db,
        key: &str,
        session: Option<&str>,
        live_yes: impl FnOnce(&str) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        Ok(match stance(self.level(db, key)?) {
            Stance::Allow => true,
            Stance::Ask => match session {
                Some(session) => live_yes(session)?,
                None => false,
            },
            Stance::Refuse => false,
        })
    }

    /// The first yes of `stored` that `covers` accepts, given the level stored now: the yes that lets an act through.
    pub fn covering<Y>(
        &self,
        db: &Db,
        key: &str,
        stored: Vec<Y>,
        covers: impl Fn(&Y, &str) -> bool,
    ) -> Result<Option<Y>, Error> {
        let current = self.level(db, key)?;
        Ok(stored.into_iter().find(|y| covers(y, current)))
    }

    /// The yeses of `stored` that hold at `now` under the level stored now ([`yes_holds`]), in their order.
    pub fn holding<Y: Yes>(
        &self,
        db: &Db,
        key: &str,
        stored: Vec<Y>,
        now: f64,
    ) -> Result<Vec<Y>, Error> {
        let current = self.level(db, key)?;
        Ok(stored
            .into_iter()
            .filter(|y| yes_holds(y.given_at(), y.expires_ts(), now, current))
            .collect())
    }

    /// The level stored for `key`, the default (`on`) when none or an unknown one is.
    pub fn level(&self, db: &Db, key: &str) -> Result<&'static str, Error> {
        stored_choice(db, key, self.setting, &LADDER_LEVELS, LADDER_LEVEL_DEFAULT)
    }

    /// How long an `ask-until-revoked` yes lasts, in minutes, at least one.
    pub fn window_minutes(&self, db: &Db, key: &str) -> Result<i64, Error> {
        Ok(stored_int(db, key, self.window_setting, self.window_default_minutes)?.max(1))
    }

    /// When a yes given at `now` under the asking level `level` lapses: the window after `now` under
    /// `ask-until-revoked`, never under the other two.
    pub fn expiry(&self, db: &Db, key: &str, level: &str, now: f64) -> Result<Option<f64>, Error> {
        Ok(if level == "ask-until-revoked" {
            Some(now + minutes_as_seconds(self.window_minutes(db, key)?))
        } else {
            None
        })
    }
}

/// A window of minutes in seconds, exactly: the window is a stored setting of at least one minute, so every value is
/// one to honour, never refused. A call's TTL refuses one past `i32` instead (`slots::minutes_to_seconds`): there the
/// orchestrator named it and is told.
fn minutes_as_seconds(minutes: i64) -> f64 {
    #[expect(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a window of minutes, far below 2^53: every i64 converts exactly"
    )]
    {
        minutes as f64 * 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_refuses_asks_or_allows_and_an_unknown_one_refuses() {
        assert_eq!(stance("on"), Stance::Refuse);
        assert_eq!(stance("ask-every-time"), Stance::Ask);
        assert_eq!(stance("ask-until-revoked"), Stance::Ask);
        assert_eq!(stance("ask-once"), Stance::Ask);
        assert_eq!(stance("off"), Stance::Allow);
        assert_eq!(stance("loose"), Stance::Refuse);
    }

    #[test]
    fn a_yes_lapses_at_its_expiry_and_when_the_ladder_is_tightened_below_it() {
        assert!(yes_holds("ask-once", None, 10.0, "ask-once"));
        assert!(yes_holds("ask-once", None, 10.0, "off"));
        assert!(!yes_holds("ask-once", None, 10.0, "ask-every-time"));
        assert!(!yes_holds("ask-every-time", None, 10.0, "on"));
        assert!(yes_holds(
            "ask-until-revoked",
            Some(11.0),
            10.0,
            "ask-until-revoked"
        ));
        assert!(!yes_holds(
            "ask-until-revoked",
            Some(10.0),
            10.0,
            "ask-until-revoked"
        ));
    }

    #[test]
    fn only_an_ask_every_time_yes_is_spent_by_its_use() {
        assert!(spent_by_use("ask-every-time"));
        assert!(!spent_by_use("ask-until-revoked"));
        assert!(!spent_by_use("ask-once"));
    }
}
