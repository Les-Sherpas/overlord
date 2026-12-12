//! A plain `git push` to a protected branch (main, master, the remote's default) and the user's ladder (`guard.push`,
//! [`super::ladder`]): the workspace's level, the yes the user gave a session for one branch of one repository, the
//! push it let through, and the ticket record each leaves. The `merge.admin` ladder's twin ([`super::admin_grants`]):
//! same levels, same verbs (`merge push request|ask|revoke|status`), the scope a branch instead of a pull request.
//!
//! A yes names its repository (`owner/name`), its branch and the session that will push; it covers that branch alone
//! at every level. Under `ask-every-time` the push it lets through spends it; under `ask-until-revoked` it lasts the
//! window, under `ask-once` until revoked. `off` lets every plain push through and records it. Whatever the level, a
//! force push and a branch deletion stay refused: the guard's rule (`overlord_core::guard::rules::git`) never asks the
//! ladder about them.
//!
//! A session never authorises itself: it requests (`merge push request`: a notice to the main session and a line on
//! its ticket); the main session gives the yes (`merge push ask`) on the user's word, or the user from his own shell.
//! Tables: migration 72's `protected_push_grant` (one row per repository, branch and session) and the append-only
//! `protected_push_event`.

use overlord_core::Error;
use overlord_core::ticket_history::{Kind, NewEntry, Tier};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::stored::PROTECTED_PUSH;
use crate::merge::ladder::{PROTECTED_PUSH_LADDER, Stance, spent_by_use, stance, yes_holds};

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

/// The ladder's level for `key`.
pub fn level(db: &Db, key: &str) -> Result<&'static str, Error> {
    PROTECTED_PUSH_LADDER.level(db, key)
}

/// How long an `ask-until-revoked` yes lasts, in minutes.
pub fn window_minutes(db: &Db, key: &str) -> Result<i64, Error> {
    PROTECTED_PUSH_LADDER.window_minutes(db, key)
}

/// A repository spelled `owner/name`, as the guard reads it off a GitHub remote: a yes under any other spelling would
/// never match a push.
fn named_repo(repo: &str) -> Result<(), Error> {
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
    let mut stmt = db.conn().prepare(
        "SELECT repo, branch, session, level, granted_by, granted_ts, expires_ts FROM protected_push_grant
          WHERE workspace=?1 AND (?2 IS NULL OR lower(repo)=lower(?2)) ORDER BY repo, branch, session",
    )?;
    let rows = stmt
        .query_map(params![key, repo], |r| {
            Ok(PushGrant {
                repo: r.get(0)?,
                branch: r.get(1)?,
                session: r.get(2)?,
                level: r.get(3)?,
                granted_by: r.get(4)?,
                granted_ts: r.get(5)?,
                expires_ts: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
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
    let current = level(db, key)?;
    Ok(read_grants(db, key, Some(repo))?
        .into_iter()
        .find(|g| g.covers(repo, branch, session, now, current)))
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
    Ok(match stance(level(db, key)?) {
        Stance::Allow => true,
        Stance::Ask => match session {
            Some(session) => grant_for(db, key, repo, branch, session, now)?.is_some(),
            None => false,
        },
        Stance::Refuse => false,
    })
}

/// Every yes that holds now: what `merge push status` lists.
pub fn grants(db: &Db, key: &str, now: f64) -> Result<Vec<PushGrant>, Error> {
    let current = level(db, key)?;
    Ok(read_grants(db, key, None)?
        .into_iter()
        .filter(|g| yes_holds(&g.level, g.expires_ts, now, current))
        .collect())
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
    let given = PushGrant {
        repo: repo.to_owned(),
        branch: branch.to_owned(),
        session: session.to_owned(),
        level: level.to_owned(),
        granted_by: by.to_owned(),
        granted_ts: now,
        expires_ts: PROTECTED_PUSH_LADDER.expiry(db, key, level, now)?,
    };
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO protected_push_grant (workspace, repo, branch, session, level, granted_by, granted_ts, expires_ts)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(workspace, repo, branch, session) DO UPDATE SET
               level=excluded.level, granted_by=excluded.granted_by, granted_ts=excluded.granted_ts,
               expires_ts=excluded.expires_ts",
            params![
                key,
                given.repo,
                given.branch,
                given.session,
                given.level,
                given.granted_by,
                given.granted_ts,
                given.expires_ts
            ],
        )?;
        let at = Where { repo, branch, session };
        let id = event(db, key, &at, by, "granted", &format!("for {session} ({level})"), now)?;
        ticket_line(db, key, &at, by, (now, id), Line::Granted)
    })?;
    Ok(given)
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
    db.atomically(|| -> Result<(), Error> {
        for g in &ended {
            delete_grant(db, key, &g.repo, &g.branch, &g.session)?;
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
    Ok(u32::try_from(ended.len()).unwrap_or(u32::MAX))
}

/// Record a push the guard let through, as the session whose token proves it ran: refused unless the ladder really
/// allows that session this push, so the verb forges nothing. An `ask-every-time` yes is spent on it; lasting yeses
/// stay. Its ticket records the push.
pub fn record_push(
    db: &Db,
    key: &str,
    session: &str,
    repo: &str,
    branch: &str,
    now: f64,
) -> Result<(), Error> {
    named_repo(repo)?;
    named_branch(branch)?;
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
            delete_grant(db, key, repo, branch, session)?;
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

fn delete_grant(db: &Db, key: &str, repo: &str, branch: &str, session: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM protected_push_grant
          WHERE workspace=?1 AND lower(repo)=lower(?2) AND branch=?3 AND session=?4",
        params![key, repo, branch, session],
    )?;
    Ok(())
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
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![key, at.repo, at.branch, by, kind, detail, then],
    )?;
    Ok(db.conn().last_insert_rowid())
}

/// What a ticket line says happened.
#[derive(Debug, Clone, Copy)]
enum Line {
    Requested,
    Granted,
    Revoked,
    Pushed,
}

/// The one line the pushing session's open ticket gains (its newest, when it holds several; none when it holds none).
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
            "SELECT slug FROM subjects WHERE workspace=?1 AND session=?2 AND closed_ts IS NULL
              ORDER BY created_ts DESC LIMIT 1",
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
        assert!(record_push(&db, KEY, ANN, REPO, "main", T0).is_err());
    }

    #[test]
    fn off_lets_every_plain_push_through_and_records_it() {
        let db = world();
        set_level(&db, "off");
        assert!(can(&db, "main", BOB, T0));
        assert!(allowed(&db, KEY, REPO, "main", None, T0).unwrap());
        assert!(grant(&db, KEY, REPO, "main", ANN, LEAD, T0).is_err());
        record_push(&db, KEY, ANN, REPO, "main", T0).unwrap();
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
        record_push(&db, KEY, ANN, REPO, "main", T0).unwrap();
        assert!(!can(&db, "main", ANN, T0), "spent");
        let refused = record_push(&db, KEY, ANN, REPO, "main", T0).unwrap_err();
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
        record_push(&db, KEY, ANN, REPO, "main", T0).unwrap();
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
}
