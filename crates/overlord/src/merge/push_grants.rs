//! A plain `git push` to a protected branch (main, master, the remote's default) and the user's ladder (`guard.push`,
//! [`super::ladder`]): the workspace's level, the yes the user gave a session for one branch of one repository, the
//! push it let through, and the ticket record each leaves. The `merge.admin` ladder's twin ([`super::admin_grants`]):
//! same levels, same verbs (`merge push request|ask|revoke|status`), the scope a branch instead of a pull request.
//!
//! A yes names its repository (`owner/name`), its branch and the session that will push; it covers that branch alone
//! at every level. Under `ask-every-time` the push it lets through spends it; under `ask-until-revoked` it lasts the
//! window, under `ask-once` until revoked. `off` lets every plain push through and records it.
//!
//! A force push to a protected branch is `guard.push-force`'s too ([`force_allowed`]): `guard.push` must let the session
//! push to that branch (under `on` nothing forces), and the force mode must let it force: `refuse` (the default) never,
//! `with-lease` only a lease pinning the old tip, `allow` any, `ask` only with a force yes the user gave that session
//! for that branch (table `protected_force_push_grant`), which stands for its `guard.push` yes and is spent by the
//! push; one naming the old tip covers only a lease pinning it, and a write of either setting voids every force yes. Every force push let through is recorded, its lease with it. A branch deletion stays refused at every level:
//! the guard's rule (`overlord_core::guard::rules::git`) never asks either setting about it.
//!
//! A session never authorises itself: it requests (`merge push request`: a notice to the main session and a line on
//! its ticket); the main session gives the yes (`merge push ask`) on the user's word, or the user from his own shell.
//! Tables: migration 73's `protected_push_grant` (one row per repository, branch and session), migration 136's
//! `protected_force_push_grant` (the same keys) and the append-only `protected_push_event`.

use overlord_core::Error;
use overlord_core::ticket_history::{Kind, NewEntry, Tier};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use overlord_core::guard::{ForcePush, Forced};

use crate::config::stored::{FORCE_PUSH, FORCE_PUSH_DEFAULT, FORCE_PUSH_MODES, PROTECTED_PUSH};
use crate::merge::ladder::{
    GrantRow, PROTECTED_PUSH_GRANTS, PROTECTED_PUSH_LADDER, Stance, Yes, named_repo, spent_by_use,
    stance, yes_holds,
};
use crate::store::stored::stored_choice;

/// One live yes: the session it was given to may `git push` to `branch` of `repo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushGrant {
    pub repo: String,
    pub branch: String,
    /// The session that may push with it.
    pub session: String,
    /// The level the workspace stood at when it was given.
    pub level: String,
    /// Who gave it: the main session's name, or `the user`.
    pub granted_by: String,
    pub granted_ts: f64,
    /// `None`: it never lapses on its own.
    pub expires_ts: Option<f64>,
}

impl PushGrant {
    fn covers(&self, repo: &str, branch: &str, session: &str, now: f64, current: &str) -> bool {
        self.session == session
            && self.repo.eq_ignore_ascii_case(repo)
            && self.branch == branch
            && yes_holds(&self.level, self.expires_ts, now, current)
    }
}

impl From<GrantRow<String>> for PushGrant {
    fn from(row: GrantRow<String>) -> PushGrant {
        PushGrant {
            repo: row.repo,
            branch: row.scope,
            session: row.session,
            level: row.level,
            granted_by: row.granted_by,
            granted_ts: row.granted_ts,
            expires_ts: row.expires_ts,
        }
    }
}

impl Yes for PushGrant {
    fn given_at(&self) -> &str {
        &self.level
    }

    fn expires_ts(&self) -> Option<f64> {
        self.expires_ts
    }
}

/// The ladder's level for `key`.
pub fn level(db: &Db, key: &str) -> Result<&'static str, Error> {
    PROTECTED_PUSH_LADDER.level(db, key)
}

/// How long an `ask-until-revoked` yes lasts, in minutes.
pub fn window_minutes(db: &Db, key: &str) -> Result<i64, Error> {
    PROTECTED_PUSH_LADDER.window_minutes(db, key)
}

/// A branch named as the guard names a push's destination: its short name (`main`, not `refs/heads/main`), no
/// refspec, no pattern.
fn named_branch(branch: &str) -> Result<(), Error> {
    let plain = !branch.is_empty()
        && !branch.starts_with('-')
        && !branch.starts_with("refs/")
        && !branch.chars().any(|c| {
            c.is_whitespace() || matches!(c, ':' | '*' | '+' | '?' | '[' | '^' | '~' | '\\')
        });
    if plain {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "`{branch}` is not a branch's short name (as `main`)"
        )))
    }
}

fn read_grants(db: &Db, key: &str, repo: Option<&str>) -> Result<Vec<PushGrant>, Error> {
    Ok(PROTECTED_PUSH_GRANTS
        .read(db, key, repo)?
        .into_iter()
        .map(PushGrant::from)
        .collect())
}

/// The yes that lets `session` push to `branch` of `repo` at `now`, when one is live.
pub fn grant_for(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
    now: f64,
) -> Result<Option<PushGrant>, Error> {
    PROTECTED_PUSH_LADDER.covering(db, key, read_grants(db, key, Some(repo))?, |g, current| {
        g.covers(repo, branch, session, now, current)
    })
}

/// Whether a plain `git push` to `branch` of `repo` may run at `now` when `session` runs it: what the guard's probe
/// answers. `off` lets any caller through; the asking levels need a live yes given to that session; `on` and a caller
/// no session proves never pass.
pub fn allowed(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: Option<&str>,
    now: f64,
) -> Result<bool, Error> {
    PROTECTED_PUSH_LADDER.allowed(db, key, session, |session| {
        Ok(grant_for(db, key, repo, branch, session, now)?.is_some())
    })
}

/// Every yes that holds now: what `merge push status` lists.
pub fn grants(db: &Db, key: &str, now: f64) -> Result<Vec<PushGrant>, Error> {
    PROTECTED_PUSH_LADDER.holding(db, key, read_grants(db, key, None)?, now)
}

/// The refusal for a level that has nothing to give or ask: `on` refuses every push, `off` refuses none.
fn nothing_to(level: &str, what: &str) -> Option<Error> {
    match stance(level) {
        Stance::Ask => None,
        Stance::Allow => Some(Error::refused(format!(
            "`{PROTECTED_PUSH}` is `off`: every plain push to a protected branch already goes through, nothing to {what}"
        ))),
        Stance::Refuse => Some(Error::refused(format!(
            "`{PROTECTED_PUSH}` is `{level}`: a push to a protected branch is always refused; only the user changes it"
        ))),
    }
}

/// `guard.push-force`'s mode for `key`: `refuse` when none or an unknown one is stored.
pub fn force_mode(db: &Db, key: &str) -> Result<&'static str, Error> {
    stored_choice(db, key, FORCE_PUSH, &FORCE_PUSH_MODES, FORCE_PUSH_DEFAULT)
}

/// One live force yes: the session it was given to may force-push `branch` of `repo` once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForceGrant {
    pub repo: String,
    pub branch: String,
    pub session: String,
    pub granted_by: String,
    pub granted_ts: f64,
    /// The tip the push replaces and the one it puts, as the request named them.
    pub old_sha: Option<String>,
    pub new_sha: Option<String>,
}

/// The force yeses of `key` (of `repo` alone when named).
fn read_force_grants(db: &Db, key: &str, repo: Option<&str>) -> Result<Vec<ForceGrant>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT repo, branch, session, granted_by, granted_ts, old_sha, new_sha FROM protected_force_push_grant
          WHERE workspace=?1 AND (?2 IS NULL OR repo=lower(?2)) ORDER BY repo, branch, session",
    )?;
    let rows = stmt
        .query_map(params![key, repo], |r| {
            Ok(ForceGrant {
                repo: r.get(0)?,
                branch: r.get(1)?,
                session: r.get(2)?,
                granted_by: r.get(3)?,
                granted_ts: r.get(4)?,
                old_sha: r.get(5)?,
                new_sha: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// When `guard.push` or `guard.push-force` was last written for `key`: a force yes given before then is void, so a
/// change of either (to `refuse` and back to `ask`, `guard.push` to `on` and back) resurrects none.
fn settings_changed_ts(db: &Db, key: &str) -> Result<Option<f64>, Error> {
    Ok(db.conn().query_row(
        "SELECT MAX(updated_ts) FROM settings WHERE workspace=?1 AND id IN (?2, ?3)",
        params![key, PROTECTED_PUSH, FORCE_PUSH],
        |r| r.get(0),
    )?)
}

/// The force yeses of `key` (of `repo` alone when named) that hold now: `guard.push-force` at `ask`, and each given
/// after the last write of either setting.
fn holding_force_grants(db: &Db, key: &str, repo: Option<&str>) -> Result<Vec<ForceGrant>, Error> {
    if force_mode(db, key)? != "ask" {
        return Ok(Vec::new());
    }
    let changed = settings_changed_ts(db, key)?;
    Ok(read_force_grants(db, key, repo)?
        .into_iter()
        .filter(|g| changed.is_none_or(|ts| g.granted_ts >= ts))
        .collect())
}

/// The force yes `session` holds for `branch` of `repo`, when one holds.
fn force_grant_held(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
) -> Result<Option<ForceGrant>, Error> {
    Ok(holding_force_grants(db, key, Some(repo))?
        .into_iter()
        .find(|g| g.branch == branch && g.session == session))
}

/// End every force yes of `key`, with no event: a write or reset of `guard.push` or `guard.push-force` voids them
/// (`crate::config::stored::write_stored`, `forget_stored`).
pub fn void_force_grants(db: &Db, key: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM protected_force_push_grant WHERE workspace=?1",
        params![key],
    )?;
    Ok(())
}

/// Every force yes that holds now: what `merge push status` lists.
pub fn force_grants(db: &Db, key: &str) -> Result<Vec<ForceGrant>, Error> {
    holding_force_grants(db, key, None)
}

/// What a force push to `branch` of `repo` may do at `now` when `session` runs it: what the guard's probe answers. It
/// needs both settings: `guard.push` at `on` refuses it whatever `guard.push-force` says; `refuse` refuses it;
/// `with-lease` and `allow` need `guard.push` to allow that session a plain push there ([`allowed`]) and then allow a
/// pinned lease or any force; `ask` needs a force yes given to that session for that branch, which stands for its
/// `guard.push` yes. A caller no session proves passes only where a plain push would.
pub fn force_allowed(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: Option<&str>,
    now: f64,
) -> Result<ForcePush, Error> {
    if stance(level(db, key)?) == Stance::Refuse {
        return Ok(ForcePush::Refused);
    }
    let pushes = || allowed(db, key, repo, branch, session, now);
    Ok(match force_mode(db, key)? {
        "allow" if pushes()? => ForcePush::Any,
        "with-lease" if pushes()? => ForcePush::PinnedLease,
        "ask" => match session {
            Some(session) => match force_grant_held(db, key, repo, branch, session)? {
                Some(ForceGrant {
                    old_sha: Some(old), ..
                }) => ForcePush::LeaseOn(old),
                Some(_) => ForcePush::Any,
                None => ForcePush::Refused,
            },
            None => ForcePush::Refused,
        },
        _ => ForcePush::Refused,
    })
}

/// The refusal for a force yes asked or given where none is: every mode but `ask` has nothing to give, and `guard.push`
/// at `on` refuses every push.
fn no_force_yes(db: &Db, key: &str, what: &str) -> Result<Option<Error>, Error> {
    let level = level(db, key)?;
    if stance(level) == Stance::Refuse {
        return Ok(Some(Error::refused(format!(
            "`{PROTECTED_PUSH}` is `{level}`: every push to a protected branch is refused, a force push too; only the user changes it"
        ))));
    }
    Ok(match force_mode(db, key)? {
        "ask" => None,
        "refuse" => Some(Error::refused(format!(
            "`{FORCE_PUSH}` is `refuse`: a force push to a protected branch is always refused; only the user changes it"
        ))),
        mode => Some(Error::refused(format!(
            "`{FORCE_PUSH}` is `{mode}`: a force push it allows needs no yes, nothing to {what}"
        ))),
    })
}

/// A short sha as a request or a yes may name a tip: 7 to 64 hex digits.
fn named_sha(sha: Option<&str>, what: &str) -> Result<(), Error> {
    match sha {
        Some(sha)
            if !((7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())) =>
        {
            Err(Error::refused(format!(
                "`{sha}` is not a commit sha ({what}: 7 to 64 hex digits)"
            )))
        }
        _ => Ok(()),
    }
}

/// The two tips of a force push, as a request or a yes names them: the one it replaces and the one it puts.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tips<'a> {
    pub old: Option<&'a str>,
    pub new: Option<&'a str>,
}

impl Tips<'_> {
    fn check(&self) -> Result<(), Error> {
        named_sha(self.old, "the old tip")?;
        named_sha(self.new, "the new tip")
    }

    /// ` (old → new)` for a line, empty when neither is named.
    fn shown(&self) -> String {
        match (self.old, self.new) {
            (None, None) => String::new(),
            (old, new) => format!(
                " ({} → {})",
                old.map_or("?", |s| s.get(..12).unwrap_or(s)),
                new.map_or("?", |s| s.get(..12).unwrap_or(s))
            ),
        }
    }
}

/// What the main session or the user gives under `guard.push-force` `ask`: `session` may force-push `branch` of `repo`
/// once. Every other mode, and `guard.push` at `on`, refuse. Giving again replaces the earlier force yes.
#[expect(
    clippy::too_many_arguments,
    reason = "the act's scope (repo, branch, session), its tips, who gives it and when: no grouping fits them"
)]
pub fn grant_force(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
    tips: Tips<'_>,
    by: &str,
    now: f64,
) -> Result<ForceGrant, Error> {
    named_repo(repo)?;
    named_branch(branch)?;
    tips.check()?;
    if session.is_empty() {
        return Err(Error::refused("name the session the yes is for: --session"));
    }
    if let Some(refused) = no_force_yes(db, key, "give")? {
        return Err(refused);
    }
    let given = ForceGrant {
        repo: repo.to_ascii_lowercase(),
        branch: branch.to_owned(),
        session: session.to_owned(),
        granted_by: by.to_owned(),
        granted_ts: now,
        old_sha: tips.old.map(str::to_ascii_lowercase),
        new_sha: tips.new.map(str::to_ascii_lowercase),
    };
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO protected_force_push_grant (workspace, repo, branch, session, granted_by, granted_ts, old_sha, new_sha)
             VALUES (?1,lower(?2),?3,?4,?5,?6,?7,?8)
             ON CONFLICT(workspace, repo, branch, session) DO UPDATE SET
               granted_by=excluded.granted_by, granted_ts=excluded.granted_ts,
               old_sha=excluded.old_sha, new_sha=excluded.new_sha",
            params![
                key,
                repo,
                branch,
                session,
                by,
                now,
                given.old_sha,
                given.new_sha
            ],
        )?;
        let at = Where {
            repo,
            branch,
            session,
        };
        let id = event(
            db,
            key,
            &at,
            by,
            "granted",
            &format!("force for {session}{}", tips.shown()),
            now,
        )?;
        ticket_line(db, key, &at, by, (now, id), Line::ForceGranted(tips.shown()))
    })?;
    Ok(given)
}

/// A session asks for a force yes it cannot give itself: the event and its ticket line say so, and the caller tells
/// the main session. Only under `guard.push-force` `ask`, `guard.push` not `on`. Answers the mode.
pub fn request_force(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
    tips: Tips<'_>,
    now: f64,
) -> Result<&'static str, Error> {
    named_repo(repo)?;
    named_branch(branch)?;
    tips.check()?;
    if let Some(refused) = no_force_yes(db, key, "ask")? {
        return Err(refused);
    }
    db.atomically(|| -> Result<(), Error> {
        let at = Where {
            repo,
            branch,
            session,
        };
        let id = event(
            db,
            key,
            &at,
            session,
            "requested",
            &format!("force{}", tips.shown()),
            now,
        )?;
        ticket_line(
            db,
            key,
            &at,
            session,
            (now, id),
            Line::ForceRequested(tips.shown()),
        )
    })?;
    force_mode(db, key)
}

/// What the main session or the user gives: `session` may push to `branch` of `repo`. `on` and `off` have nothing to
/// give, and refuse. Giving again replaces the earlier yes to that session for that branch.
pub fn grant(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
    by: &str,
    now: f64,
) -> Result<PushGrant, Error> {
    named_repo(repo)?;
    named_branch(branch)?;
    if session.is_empty() {
        return Err(Error::refused("name the session the yes is for: --session"));
    }
    let level = level(db, key)?;
    if let Some(refused) = nothing_to(level, "give") {
        return Err(refused);
    }
    let given = GrantRow {
        repo: repo.to_owned(),
        scope: branch.to_owned(),
        session: session.to_owned(),
        level: level.to_owned(),
        granted_by: by.to_owned(),
        granted_ts: now,
        expires_ts: PROTECTED_PUSH_LADDER.expiry(db, key, level, now)?,
    };
    db.atomically(|| -> Result<(), Error> {
        PROTECTED_PUSH_GRANTS.upsert(db, key, &given)?;
        let at = Where {
            repo,
            branch,
            session,
        };
        let id = event(
            db,
            key,
            &at,
            by,
            "granted",
            &format!("for {session} ({level})"),
            now,
        )?;
        ticket_line(db, key, &at, by, (now, id), Line::Granted)
    })?;
    Ok(PushGrant::from(given))
}

/// A session asks for a yes it cannot give itself: the event and its ticket line say so, and the caller tells the main
/// session. `on` and `off` have nothing to ask.
pub fn request(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
    now: f64,
) -> Result<&'static str, Error> {
    named_repo(repo)?;
    named_branch(branch)?;
    let level = level(db, key)?;
    if let Some(refused) = nothing_to(level, "ask") {
        return Err(refused);
    }
    db.atomically(|| -> Result<(), Error> {
        let at = Where {
            repo,
            branch,
            session,
        };
        let id = event(db, key, &at, session, "requested", "", now)?;
        ticket_line(db, key, &at, session, (now, id), Line::Requested)
    })?;
    Ok(level)
}

/// End the yeses on `repo` (on `branch` alone when named): `session`'s alone, or every session's when none is named.
/// Answers how many were ended.
pub fn revoke(
    db: &Db,
    key: &str,
    repo: &str,
    branch: Option<&str>,
    session: Option<&str>,
    by: &str,
    now: f64,
) -> Result<u32, Error> {
    let ended: Vec<PushGrant> = read_grants(db, key, Some(repo))?
        .into_iter()
        .filter(|g| session.is_none_or(|s| g.session == s) && branch.is_none_or(|b| g.branch == b))
        .collect();
    let ended_force: Vec<ForceGrant> = read_force_grants(db, key, Some(repo))?
        .into_iter()
        .filter(|g| session.is_none_or(|s| g.session == s) && branch.is_none_or(|b| g.branch == b))
        .collect();
    db.atomically(|| -> Result<(), Error> {
        for g in &ended_force {
            delete_force_grant(db, key, &g.repo, &g.branch, &g.session)?;
            let at = Where {
                repo: &g.repo,
                branch: &g.branch,
                session: &g.session,
            };
            let id = event(
                db,
                key,
                &at,
                by,
                "revoked",
                &format!("force for {}", g.session),
                now,
            )?;
            ticket_line(db, key, &at, by, (now, id), Line::ForceRevoked)?;
        }
        for g in &ended {
            PROTECTED_PUSH_GRANTS.delete(db, key, &g.repo, g.branch.as_str(), &g.session)?;
            let at = Where {
                repo: &g.repo,
                branch: &g.branch,
                session: &g.session,
            };
            let id = event(
                db,
                key,
                &at,
                by,
                "revoked",
                &format!("for {}", g.session),
                now,
            )?;
            ticket_line(db, key, &at, by, (now, id), Line::Revoked)?;
        }
        Ok(())
    })?;
    Ok(u32::try_from(ended.len() + ended_force.len()).unwrap_or(u32::MAX))
}

/// Delete `session`'s force yes on `branch` of `repo`.
fn delete_force_grant(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: &str,
) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM protected_force_push_grant WHERE workspace=?1 AND repo=lower(?2) AND branch=?3 AND session=?4",
        params![key, repo, branch, session],
    )?;
    Ok(())
}

/// Record a push the guard let through, as the session whose token proves it ran: refused unless the settings really
/// allow that session this push, so the verb forges nothing. A plain push (`forced` none) is `guard.push`'s: an
/// `ask-every-time` yes is spent on it, lasting yeses stay. A force push is `guard.push-force`'s too: under `ask` its
/// force yes is spent, under `with-lease` only a lease is recorded, and under `with-lease` and `allow` the `guard.push`
/// yes it needed is spent as a plain push's. Its ticket records the push, and how it forced.
pub fn record_push(
    db: &Db,
    key: &str,
    session: &str,
    at_branch: (&str, &str),
    forced: Option<&Forced>,
    now: f64,
) -> Result<(), Error> {
    let (repo, branch) = at_branch;
    named_repo(repo)?;
    named_branch(branch)?;
    if let Some(forced) = forced {
        return record_force_push(db, key, session, (repo, branch), forced, now);
    }
    let level = level(db, key)?;
    let grant = match stance(level) {
        Stance::Allow => None,
        Stance::Ask => match grant_for(db, key, repo, branch, session, now)? {
            Some(grant) => Some(grant),
            None => {
                return Err(Error::refused(format!(
                    "{session} holds no yes to push to `{branch}` of {repo} at `{PROTECTED_PUSH}` `{level}`: no push to record"
                )));
            }
        },
        Stance::Refuse => {
            return Err(Error::refused(format!(
                "`{PROTECTED_PUSH}` is `{level}`: no push to `{branch}` of {repo} to record"
            )));
        }
    };
    db.atomically(|| -> Result<(), Error> {
        if grant.as_ref().is_some_and(|g| spent_by_use(&g.level)) {
            PROTECTED_PUSH_GRANTS.delete(db, key, repo, branch, session)?;
        }
        let at = Where {
            repo,
            branch,
            session,
        };
        let id = event(db, key, &at, session, "pushed", level, now)?;
        ticket_line(db, key, &at, session, (now, id), Line::Pushed)
    })
}

/// [`record_push`] of a force push.
fn record_force_push(
    db: &Db,
    key: &str,
    session: &str,
    (repo, branch): (&str, &str),
    forced: &Forced,
    now: f64,
) -> Result<(), Error> {
    let mode = force_mode(db, key)?;
    let lets = force_allowed(db, key, repo, branch, Some(session), now)?.lets(forced);
    if !lets {
        return Err(Error::refused(format!(
            "`{FORCE_PUSH}` `{mode}` and `{PROTECTED_PUSH}` `{}` let {session} no such force push to `{branch}` of {repo}: no push to record",
            level(db, key)?
        )));
    }
    // Under `ask` the force yes is spent; otherwise the `guard.push` yes the push needed, when it is spent by use.
    let plain_spent = if mode == "ask" {
        None
    } else {
        grant_for(db, key, repo, branch, session, now)?.filter(|g| spent_by_use(&g.level))
    };
    let how = match forced {
        Forced::Lease(sha) => format!("lease on {}", sha.get(..12).unwrap_or(sha)),
        Forced::Unpinned => "no lease".to_owned(),
    };
    db.atomically(|| -> Result<(), Error> {
        if mode == "ask" {
            delete_force_grant(db, key, repo, branch, session)?;
        }
        if plain_spent.is_some() {
            PROTECTED_PUSH_GRANTS.delete(db, key, repo, branch, session)?;
        }
        let at = Where {
            repo,
            branch,
            session,
        };
        let id = event(
            db,
            key,
            &at,
            session,
            "pushed",
            &format!("force ({how}) at {FORCE_PUSH} {mode}"),
            now,
        )?;
        ticket_line(
            db,
            key,
            &at,
            session,
            (now, id),
            Line::ForcePushed(format!("{how}, `{FORCE_PUSH}` `{mode}`")),
        )
    })
}

/// The branch a line is about, and the session whose yes and push it is.
#[derive(Debug, Clone, Copy)]
struct Where<'a> {
    repo: &'a str,
    branch: &'a str,
    session: &'a str,
}

/// One line of the event log, by `by`, stamped at `then`. Answers the line's id, the source of its ticket line.
fn event(
    db: &Db,
    key: &str,
    at: &Where<'_>,
    by: &str,
    kind: &str,
    detail: &str,
    then: f64,
) -> Result<i64, Error> {
    db.conn().execute(
        "INSERT INTO protected_push_event (workspace, repo, branch, session, kind, detail, ts)
         VALUES (?1,lower(?2),?3,?4,?5,?6,?7)",
        params![key, at.repo, at.branch, by, kind, detail, then],
    )?;
    Ok(db.conn().last_insert_rowid())
}

/// What a ticket line says happened; a force line carries the tips or how it forced, as shown.
#[derive(Debug, Clone)]
enum Line {
    Requested,
    Granted,
    Revoked,
    Pushed,
    ForceRequested(String),
    ForceGranted(String),
    ForceRevoked,
    ForcePushed(String),
}

/// The one line the pushing session's head ticket gains (the one it runs, [`crate::store::tickets::is_head`]; none
/// when it holds no open ticket).
fn ticket_line(
    db: &Db,
    key: &str,
    at: &Where<'_>,
    by: &str,
    (now, event_id): (f64, i64),
    what: Line,
) -> Result<(), Error> {
    let slug: Option<String> = db
        .conn()
        .query_row(
            concat!(
                "SELECT s.slug FROM subjects s WHERE s.workspace=?1 AND s.session=?2 AND ",
                crate::store::tickets::held_open_ticket_sql!(),
                " AND ",
                crate::store::tickets::head_ticket_sql!()
            ),
            params![key, at.session],
            |r| r.get(0),
        )
        .optional()?;
    let Some(slug) = slug else {
        return Ok(());
    };
    let Where {
        repo,
        branch,
        session,
    } = *at;
    let text = match what {
        Line::Requested => format!("{session} asked for a yes to push to `{branch}` of {repo}."),
        Line::Granted => format!("{by} gave {session} a yes to push to `{branch}` of {repo}."),
        Line::Revoked => format!("{by} ended {session}'s yes to push to `{branch}` of {repo}."),
        Line::Pushed => format!("{session} pushed to `{branch}` of {repo} (`{PROTECTED_PUSH}`)."),
        Line::ForceRequested(tips) => {
            format!("{session} asked for a yes to FORCE-push `{branch}` of {repo}{tips}.")
        }
        Line::ForceGranted(tips) => {
            format!("{by} gave {session} a yes to FORCE-push `{branch}` of {repo}{tips}.")
        }
        Line::ForceRevoked => {
            format!("{by} ended {session}'s yes to FORCE-push `{branch}` of {repo}.")
        }
        Line::ForcePushed(how) => {
            format!("{session} FORCE-pushed `{branch}` of {repo} ({how}).")
        }
    };
    crate::store::history::append(
        db.conn(),
        key,
        &slug,
        &NewEntry::new(
            now,
            Kind::MergeTicket,
            Tier::Milestone,
            &text,
            format!("protected_push:{event_id}"),
        )
        .by(by)
        .data(json!({ "repo": repo, "branch": branch })),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use overlord_db::testdb;

    use super::*;
    use crate::config::stored::{PROTECTED_PUSH_WINDOW, PROTECTED_PUSH_WINDOW_MINUTES};
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/t/push";
    const T0: f64 = 1_800_000_000.0;
    const REPO: &str = "o/r";
    const ANN: &str = "Ann";
    const BOB: &str = "Bob";
    const LEAD: &str = "Lead";

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, LEAD, T0, &WorkspaceFields::default()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?1, ?2, 'worker', ?3)",
                params![KEY, ANN, T0],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, id, title, session, created_ts) VALUES (?1, 'push', 'P', 't', ?2, ?3)",
                params![KEY, ANN, T0],
            )
            .unwrap();
        db
    }

    fn set_level(db: &Db, level: &str) {
        store_value(db, KEY, PROTECTED_PUSH, level, T0).unwrap();
    }

    fn can(db: &Db, branch: &str, session: &str, now: f64) -> bool {
        allowed(db, KEY, REPO, branch, Some(session), now).unwrap()
    }

    fn lines(db: &Db) -> Vec<String> {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT text FROM ticket_history WHERE workspace=?1 AND slug='push' ORDER BY id",
            )
            .unwrap();
        stmt.query_map([KEY], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<String>>>()
            .unwrap()
    }

    #[test]
    fn a_push_line_goes_to_the_ticket_its_session_runs_not_one_queued_behind_it() {
        let db = world();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, id, title, session, created_ts) VALUES (?1, 'later', 'L', 't', ?2, ?3)",
                params![KEY, ANN, T0 + 60.0],
            )
            .unwrap();
        set_level(&db, "off");
        record_push(&db, KEY, ANN, (REPO, "main"), None, T0 + 120.0).unwrap();
        assert_eq!(lines(&db), ["Ann pushed to `main` of o/r (`guard.push`)."]);
        let queued: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM ticket_history WHERE workspace=?1 AND slug='later'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(queued, 0, "the queued ticket gains no line");
    }

    #[test]
    fn on_is_the_default_and_refuses_every_push_and_every_yes() {
        let db = world();
        assert_eq!(level(&db, KEY).unwrap(), "on");
        assert!(!can(&db, "main", ANN, T0));
        let refused = grant(&db, KEY, REPO, "main", ANN, LEAD, T0).unwrap_err();
        assert!(
            refused.message().contains("always refused"),
            "{}",
            refused.message()
        );
        assert!(request(&db, KEY, REPO, "main", ANN, T0).is_err());
        assert!(record_push(&db, KEY, ANN, (REPO, "main"), None, T0).is_err());
    }

    #[test]
    fn off_lets_every_plain_push_through_and_records_it() {
        let db = world();
        set_level(&db, "off");
        assert!(can(&db, "main", BOB, T0));
        assert!(allowed(&db, KEY, REPO, "main", None, T0).unwrap());
        assert!(grant(&db, KEY, REPO, "main", ANN, LEAD, T0).is_err());
        record_push(&db, KEY, ANN, (REPO, "main"), None, T0).unwrap();
        assert_eq!(lines(&db), ["Ann pushed to `main` of o/r (`guard.push`)."]);
    }

    #[test]
    fn an_ask_every_time_yes_covers_its_branch_and_session_and_its_push_spends_it() {
        let db = world();
        set_level(&db, "ask-every-time");
        request(&db, KEY, REPO, "main", ANN, T0).unwrap();
        assert!(!can(&db, "main", ANN, T0), "a request gives nothing");
        let given = grant(&db, KEY, REPO, "main", ANN, LEAD, T0).unwrap();
        assert_eq!(given.expires_ts, None);
        assert!(can(&db, "main", ANN, T0));
        assert!(allowed(&db, KEY, "O/R", "main", Some(ANN), T0).unwrap());
        assert!(!can(&db, "master", ANN, T0), "another branch");
        assert!(!can(&db, "main", BOB, T0), "another session");
        record_push(&db, KEY, ANN, (REPO, "main"), None, T0).unwrap();
        assert!(!can(&db, "main", ANN, T0), "spent");
        let refused = record_push(&db, KEY, ANN, (REPO, "main"), None, T0).unwrap_err();
        assert!(
            refused.message().contains("holds no yes"),
            "{}",
            refused.message()
        );
        assert_eq!(
            lines(&db),
            [
                "Ann asked for a yes to push to `main` of o/r.",
                "Lead gave Ann a yes to push to `main` of o/r.",
                "Ann pushed to `main` of o/r (`guard.push`).",
            ]
        );
    }

    #[test]
    fn a_lasting_yes_survives_its_pushes_until_it_lapses_or_is_revoked() {
        let db = world();
        set_level(&db, "ask-until-revoked");
        let given = grant(&db, KEY, REPO, "main", ANN, LEAD, T0).unwrap();
        let expires = given.expires_ts.unwrap();
        assert_eq!(
            expires,
            T0 + 60.0 * f64::from(u16::try_from(PROTECTED_PUSH_WINDOW_MINUTES).unwrap())
        );
        record_push(&db, KEY, ANN, (REPO, "main"), None, T0).unwrap();
        assert!(can(&db, "main", ANN, T0 + 1.0), "not spent");
        assert!(!can(&db, "main", ANN, expires), "lapsed");
        store_value(&db, KEY, PROTECTED_PUSH_WINDOW, "60", T0).unwrap();
        assert_eq!(
            grant(&db, KEY, REPO, "main", BOB, LEAD, T0)
                .unwrap()
                .expires_ts,
            Some(T0 + 3600.0)
        );
        set_level(&db, "ask-once");
        grant(&db, KEY, REPO, "main", ANN, LEAD, T0).unwrap();
        assert_eq!(
            revoke(&db, KEY, REPO, Some("main"), Some(ANN), LEAD, T0).unwrap(),
            1
        );
        assert!(!can(&db, "main", ANN, T0));
        assert_eq!(
            grants(&db, KEY, T0).unwrap().len(),
            1,
            "Bob's ask-until-revoked yes holds at the looser ask-once"
        );
    }

    #[test]
    fn a_yes_is_void_once_the_ladder_is_tightened_below_it() {
        let db = world();
        set_level(&db, "ask-once");
        grant(&db, KEY, REPO, "main", ANN, LEAD, T0).unwrap();
        set_level(&db, "ask-every-time");
        assert!(!can(&db, "main", ANN, T0));
        set_level(&db, "on");
        assert!(!can(&db, "main", ANN, T0));
        set_level(&db, "ask-once");
        assert!(can(&db, "main", ANN, T0));
    }

    #[test]
    fn a_yes_names_a_repository_and_a_branch_by_their_plain_names() {
        let db = world();
        set_level(&db, "ask-every-time");
        for (repo, branch) in [
            ("o", "main"),
            ("o/r.git", "main"),
            (REPO, "refs/heads/main"),
            (REPO, "+main"),
            (REPO, "main:main"),
            (REPO, "*"),
            (REPO, ""),
        ] {
            assert!(
                grant(&db, KEY, repo, branch, ANN, LEAD, T0).is_err(),
                "{repo} {branch}"
            );
        }
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn set_force(db: &Db, mode: &str) {
        store_value(db, KEY, FORCE_PUSH, mode, T0).unwrap();
    }

    fn force_for(db: &Db, session: &str) -> ForcePush {
        force_allowed(db, KEY, REPO, "main", Some(session), T0).unwrap()
    }

    /// `guard.push-force` composes with `guard.push`: `on` refuses every force; otherwise `refuse` refuses, `with-lease`
    /// and `allow` follow whether `guard.push` lets that session push there, and `ask` needs a force yes alone.
    #[test]
    fn the_force_mode_answers_with_guard_push_and_refuse_is_the_default() {
        let db = world();
        assert_eq!(force_mode(&db, KEY).unwrap(), "refuse");
        set_level(&db, "off");
        assert_eq!(force_for(&db, ANN), ForcePush::Refused, "refuse by default");
        set_force(&db, "with-lease");
        assert_eq!(force_for(&db, ANN), ForcePush::PinnedLease);
        set_force(&db, "allow");
        assert_eq!(force_for(&db, ANN), ForcePush::Any);
        set_force(&db, "ask");
        assert_eq!(force_for(&db, ANN), ForcePush::Refused, "no force yes yet");
        set_level(&db, "on");
        for mode in FORCE_PUSH_MODES {
            set_force(&db, mode);
            assert_eq!(
                force_for(&db, ANN),
                ForcePush::Refused,
                "guard.push on, {mode}"
            );
        }
        set_level(&db, "ask-every-time");
        set_force(&db, "allow");
        assert_eq!(force_for(&db, ANN), ForcePush::Refused, "no guard.push yes");
        grant(&db, KEY, REPO, "main", ANN, LEAD, T0).unwrap();
        assert_eq!(force_for(&db, ANN), ForcePush::Any, "the guard.push yes");
        assert_eq!(force_for(&db, BOB), ForcePush::Refused, "another session");
        record_push(&db, KEY, ANN, (REPO, "main"), Some(&Forced::Unpinned), T0).unwrap();
        assert_eq!(
            force_for(&db, ANN),
            ForcePush::Refused,
            "the force push spent the ask-every-time yes"
        );
    }

    /// Under `ask` a session requests a force yes naming the tips, the main session gives it, it covers one force push of
    /// that branch by that session (and stands for the `guard.push` yes), and the push spends it. A yes is refused
    /// outside `ask`, and a record the settings do not allow is refused, so the verb forges nothing.
    #[test]
    fn an_ask_force_yes_covers_one_force_push_and_every_step_is_on_the_ticket() {
        let db = world();
        set_level(&db, "ask-every-time");
        let tips = Tips {
            old: Some("0123456"),
            new: Some("bbbbbbb"),
        };
        for mode in ["refuse", "with-lease", "allow"] {
            set_force(&db, mode);
            assert!(
                request_force(&db, KEY, REPO, "main", ANN, tips, T0).is_err(),
                "{mode}"
            );
            assert!(
                grant_force(&db, KEY, REPO, "main", ANN, tips, LEAD, T0).is_err(),
                "{mode}"
            );
        }
        set_force(&db, "ask");
        assert!(
            request_force(
                &db,
                KEY,
                REPO,
                "main",
                ANN,
                Tips {
                    old: Some("main"),
                    new: None
                },
                T0
            )
            .is_err(),
            "a tip is a sha"
        );
        assert!(record_push(&db, KEY, ANN, (REPO, "main"), Some(&Forced::Unpinned), T0).is_err());
        assert_eq!(
            request_force(&db, KEY, REPO, "main", ANN, tips, T0).unwrap(),
            "ask"
        );
        let given = grant_force(&db, KEY, REPO, "main", ANN, tips, LEAD, T0).unwrap();
        assert_eq!(given.old_sha.as_deref(), Some("0123456"));
        assert_eq!(force_grants(&db, KEY).unwrap().len(), 1);
        assert_eq!(
            force_for(&db, ANN),
            ForcePush::LeaseOn("0123456".to_owned()),
            "a yes naming the old tip covers only a lease on it"
        );
        assert!(record_push(&db, KEY, ANN, (REPO, "main"), Some(&Forced::Unpinned), T0).is_err());
        assert!(
            record_push(
                &db,
                KEY,
                ANN,
                (REPO, "main"),
                Some(&Forced::Lease("fedcba9876".to_owned())),
                T0
            )
            .is_err(),
            "a lease on another tip"
        );
        assert_eq!(force_for(&db, BOB), ForcePush::Refused);
        assert!(
            !can(&db, "main", ANN, T0),
            "a force yes is no plain push yes"
        );
        record_push(
            &db,
            KEY,
            ANN,
            (REPO, "main"),
            Some(&Forced::Lease(SHA.to_owned())),
            T0,
        )
        .unwrap();
        assert_eq!(force_for(&db, ANN), ForcePush::Refused, "spent");
        assert_eq!(force_grants(&db, KEY).unwrap(), Vec::<ForceGrant>::new());
        grant_force(&db, KEY, REPO, "main", ANN, Tips::default(), LEAD, T0).unwrap();
        assert_eq!(
            force_for(&db, ANN),
            ForcePush::Any,
            "a yes naming no tip covers any force"
        );
        assert_eq!(
            revoke(&db, KEY, REPO, Some("main"), Some(ANN), LEAD, T0).unwrap(),
            1
        );
        assert_eq!(force_for(&db, ANN), ForcePush::Refused, "revoked");
        assert_eq!(
            lines(&db),
            [
                "Ann asked for a yes to FORCE-push `main` of o/r (0123456 → bbbbbbb).",
                "Lead gave Ann a yes to FORCE-push `main` of o/r (0123456 → bbbbbbb).",
                "Ann FORCE-pushed `main` of o/r (lease on 0123456789ab, `guard.push-force` `ask`).",
                "Lead gave Ann a yes to FORCE-push `main` of o/r.",
                "Lead ended Ann's yes to FORCE-push `main` of o/r.",
            ]
        );
    }

    /// `with-lease` records only a lease pinning the old tip; an unpinned force push is no push it let through.
    #[test]
    fn with_lease_records_a_pinned_lease_and_refuses_to_record_any_other_force() {
        let db = world();
        set_level(&db, "off");
        set_force(&db, "with-lease");
        assert!(record_push(&db, KEY, ANN, (REPO, "main"), Some(&Forced::Unpinned), T0).is_err());
        record_push(
            &db,
            KEY,
            ANN,
            (REPO, "main"),
            Some(&Forced::Lease(SHA.to_owned())),
            T0,
        )
        .unwrap();
        record_push(&db, KEY, ANN, (REPO, "main"), None, T0).unwrap();
        assert_eq!(
            lines(&db),
            [
                "Ann FORCE-pushed `main` of o/r (lease on 0123456789ab, `guard.push-force` `with-lease`).",
                "Ann pushed to `main` of o/r (`guard.push`).",
            ]
        );
    }

    /// A force yes is void once either setting is written after it: `refuse` and back to `ask`, or `guard.push` `on` and
    /// back, resurrects none.
    #[test]
    fn a_force_yes_given_before_a_settings_change_is_void() {
        let db = world();
        set_level(&db, "off");
        set_force(&db, "ask");
        grant_force(&db, KEY, REPO, "main", ANN, Tips::default(), LEAD, T0 + 1.0).unwrap();
        assert_eq!(force_for(&db, ANN), ForcePush::Any);
        store_value(&db, KEY, FORCE_PUSH, "refuse", T0 + 2.0).unwrap();
        store_value(&db, KEY, FORCE_PUSH, "ask", T0 + 3.0).unwrap();
        assert_eq!(force_for(&db, ANN), ForcePush::Refused, "mode changed");
        assert_eq!(force_grants(&db, KEY).unwrap(), Vec::<ForceGrant>::new());
        grant_force(&db, KEY, REPO, "main", ANN, Tips::default(), LEAD, T0 + 4.0).unwrap();
        store_value(&db, KEY, PROTECTED_PUSH, "on", T0 + 5.0).unwrap();
        store_value(&db, KEY, PROTECTED_PUSH, "off", T0 + 6.0).unwrap();
        assert_eq!(
            force_for(&db, ANN),
            ForcePush::Refused,
            "guard.push changed"
        );
    }

    /// A write or a reset of either setting through `config` ends every force yes, a reset included (it leaves no
    /// `updated_ts` behind to compare a yes against).
    #[test]
    fn a_config_write_or_reset_of_either_setting_ends_every_force_yes() {
        for (id, reset) in [
            (PROTECTED_PUSH, false),
            (PROTECTED_PUSH, true),
            (FORCE_PUSH, true),
        ] {
            let db = world();
            set_level(&db, "off");
            store_value(&db, KEY, FORCE_PUSH, "ask", 0.0).unwrap();
            store_value(&db, KEY, PROTECTED_PUSH, "off", 0.0).unwrap();
            grant_force(&db, KEY, REPO, "main", ANN, Tips::default(), LEAD, T0).unwrap();
            if reset {
                crate::config::stored::forget_stored(&db, KEY, id).unwrap();
            } else {
                let spec = crate::config::stored::stored_spec(id).unwrap();
                crate::config::stored::write_stored(
                    &db,
                    KEY,
                    spec,
                    "off",
                    &crate::vocab::Vocabulary::default(),
                    0.0,
                )
                .unwrap();
            }
            store_value(&db, KEY, FORCE_PUSH, "ask", 0.0).unwrap();
            store_value(&db, KEY, PROTECTED_PUSH, "off", 0.0).unwrap();
            assert_eq!(
                force_for(&db, ANN),
                ForcePush::Refused,
                "{id} reset={reset}"
            );
        }
    }
}
