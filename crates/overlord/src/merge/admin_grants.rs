//! `gh pr merge --admin` and the user's ladder: the workspace's level, the yes the user gave a session, the merge it let
//! through, and the ticket record each leaves.
//!
//! `merge.admin` (`crate::config::stored::ADMIN_MERGE`) is main-only (`crate::main_only`), so a session never turns its
//! own guard down. Its levels are the ladder's ([`super::ladder`]); here a yes under `ask-every-time` names one pull
//! request and the session that will merge it, and under `ask-until-revoked` and `ask-once` it covers the repository.
//!
//! A session never authorises itself. It can only *request* (`merge admin request`: a notice to the main session and a
//! line on the ticket); the main session gives the yes (`merge admin ask`) on the user's word, and the user may give or end one
//! from his own shell. A session may drop a yes given to it. Both tables are step 63's: `admin_merge_grant` (one
//! row per `(repo, pull request, session)`; `pr` 0 is the whole repository, since a key column holds no NULL) and the
//! append-only `admin_merge_event`.
//!
//! The guard reads the level and the yes at each check through `guard facts` (`crate::guard::facts`), never from a
//! process's memory.

use overlord_core::Error;
use overlord_core::ticket_history::{Kind, NewEntry, Tier};
use overlord_db::Db;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::stored::ADMIN_MERGE;
use crate::merge::ladder::{ADMIN_MERGE_LADDER, Stance, stance, yes_holds};
use crate::merge::slots::{SlotState, slot_of_pr};
use crate::store::history::slug_of_pr;

/// One live yes: the session it was given to may merge `pr` of `repo` (`0`: any pull request of `repo`) with `--admin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub repo: String,
    pub pr: i64,
    /// The session that may merge with it.
    pub session: String,
    /// The level the workspace stood at when it was given.
    pub level: String,
    /// Who gave it: the main session's name, or `the user`.
    pub granted_by: String,
    pub granted_ts: f64,
    /// `None`: it never lapses on its own.
    pub expires_ts: Option<f64>,
}

impl Grant {
    /// Whether this yes lets `session` merge `pr` of `repo` at `now`, the workspace standing at level `current`: its
    /// session and repository, its pull request (an `ask-every-time` yes covers the one it names, never a whole
    /// repository), unexpired, and the level not tightened below the one it was given at.
    fn covers(&self, repo: &str, pr: i64, session: &str, now: f64, current: &str) -> bool {
        self.session == session
            && self.repo.eq_ignore_ascii_case(repo)
            && (self.pr == pr || (self.pr == 0 && self.level != "ask-every-time"))
            && yes_holds(&self.level, self.expires_ts, now, current)
    }
}

/// The ladder's level for `key`.
pub fn level(db: &Db, key: &str) -> Result<&'static str, Error> {
    ADMIN_MERGE_LADDER.level(db, key)
}

/// How long an `ask-until-revoked` yes lasts, in minutes.
pub fn window_minutes(db: &Db, key: &str) -> Result<i64, Error> {
    ADMIN_MERGE_LADDER.window_minutes(db, key)
}

/// A repository spelled `owner/name`, as GitHub and every merge slot spell it: a yes stored under any other spelling
/// would never match a merge.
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

fn positive(pr: i64) -> Result<(), Error> {
    if pr > 0 {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "pull request {pr} is no pull request number"
        )))
    }
}

fn read_grants(db: &Db, key: &str, repo: Option<&str>) -> Result<Vec<Grant>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT repo, pr, session, level, granted_by, granted_ts, expires_ts FROM admin_merge_grant
          WHERE workspace=?1 AND (?2 IS NULL OR repo=lower(?2)) ORDER BY repo, pr, session",
    )?;
    let rows = stmt
        .query_map(params![key, repo], |r| {
            Ok(Grant {
                repo: r.get(0)?,
                pr: r.get(1)?,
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

/// The yes that lets `session` merge pull request `pr` of `repo` at `now`, when one is live.
pub fn grant_for(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    session: &str,
    now: f64,
) -> Result<Option<Grant>, Error> {
    let current = level(db, key)?;
    Ok(read_grants(db, key, Some(repo))?
        .into_iter()
        .find(|g| g.covers(repo, pr, session, now, current)))
}

/// Whether `gh pr merge --admin` may run for pull request `pr` of `repo` at `now` when `session` runs it: what the
/// guard's probe answers. `off` lets any caller through; the asking levels need a live yes given to that session; `on`
/// and a caller no session proves never pass.
pub fn allowed(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    session: Option<&str>,
    now: f64,
) -> Result<bool, Error> {
    Ok(match stance(level(db, key)?) {
        Stance::Allow => true,
        Stance::Ask => match session {
            Some(session) => grant_for(db, key, repo, pr, session, now)?.is_some(),
            None => false,
        },
        Stance::Refuse => false,
    })
}

/// Every yes that holds now, by repository: what `merge admin status` lists. A lapsed yes, or one the level has been
/// tightened below, is no authorisation and does not show.
pub fn grants(db: &Db, key: &str, now: f64) -> Result<Vec<Grant>, Error> {
    let current = level(db, key)?;
    Ok(read_grants(db, key, None)?
        .into_iter()
        .filter(|g| yes_holds(&g.level, g.expires_ts, now, current))
        .collect())
}

/// What the main session or the user gives: `session` may merge `pr` of `repo` with `--admin`. `ask-every-time` gives it
/// for that pull request, `ask-until-revoked` and `ask-once` for the repository; `on` and `off` have nothing to give,
/// and refuse. Giving again replaces the earlier yes to that session for that pull request.
pub fn grant(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    session: &str,
    by: &str,
    now: f64,
) -> Result<Grant, Error> {
    named_repo(repo)?;
    positive(pr)?;
    if session.is_empty() {
        return Err(Error::refused("name the session the yes is for: --session"));
    }
    let level = level(db, key)?;
    match stance(level) {
        Stance::Ask => {}
        Stance::Allow => {
            return Err(Error::refused(format!(
                "`{ADMIN_MERGE}` is `off`: every merge already runs with `--admin`, nothing to give"
            )));
        }
        Stance::Refuse => {
            return Err(Error::refused(format!(
                "`{ADMIN_MERGE}` is `{level}`: `gh pr merge --admin` is always refused; only the user turns it off"
            )));
        }
    }
    let grant_pr = if level == "ask-every-time" { pr } else { 0 };
    let expires_ts = ADMIN_MERGE_LADDER.expiry(db, key, level, now)?;
    let given = Grant {
        repo: repo.to_owned(),
        pr: grant_pr,
        session: session.to_owned(),
        level: level.to_owned(),
        granted_by: by.to_owned(),
        granted_ts: now,
        expires_ts,
    };
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "INSERT INTO admin_merge_grant (workspace, repo, pr, session, level, granted_by, granted_ts, expires_ts)
             VALUES (?1,lower(?2),?3,?4,?5,?6,?7,?8)
             ON CONFLICT(workspace, repo, pr, session) DO UPDATE SET
               level=excluded.level, granted_by=excluded.granted_by, granted_ts=excluded.granted_ts,
               expires_ts=excluded.expires_ts",
            params![
                key,
                given.repo,
                given.pr,
                given.session,
                given.level,
                given.granted_by,
                given.granted_ts,
                given.expires_ts
            ],
        )?;
        let id = event(
            db,
            key,
            repo,
            pr,
            Did {
                by,
                kind: "granted",
            },
            &format!("for {session} ({level})"),
            now,
        )?;
        ticket_line(db, key, repo, pr, by, (now, id), Line::Granted(session))
    })?;
    Ok(given)
}

/// A session asks for a yes it cannot give itself: the event and the ticket line say so, and the caller tells the main
/// session. `on` has nothing to ask (always refused), `off` nothing either (every merge passes).
pub fn request(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    session: &str,
    now: f64,
) -> Result<&'static str, Error> {
    named_repo(repo)?;
    positive(pr)?;
    let level = level(db, key)?;
    match level {
        "off" => {
            return Err(Error::refused(format!(
                "`{ADMIN_MERGE}` is `off`: every merge already runs with `--admin`, nothing to ask"
            )));
        }
        "on" => {
            return Err(Error::refused(format!(
                "`{ADMIN_MERGE}` is `on`: `gh pr merge --admin` is always refused; only the user turns it off"
            )));
        }
        _ => {}
    }
    db.atomically(|| -> Result<(), Error> {
        let id = event(
            db,
            key,
            repo,
            pr,
            Did {
                by: session,
                kind: "requested",
            },
            "",
            now,
        )?;
        ticket_line(db, key, repo, pr, session, (now, id), Line::Requested)
    })?;
    Ok(level)
}

/// End the yeses of `repo`: `session`'s alone, or every session's when none is named. Answers how many were live and
/// writes each one's line, `by` the one who ended it.
pub fn revoke(
    db: &Db,
    key: &str,
    repo: &str,
    session: Option<&str>,
    by: &str,
    now: f64,
) -> Result<u32, Error> {
    let ended: Vec<Grant> = read_grants(db, key, Some(repo))?
        .into_iter()
        .filter(|g| session.is_none_or(|s| g.session == s))
        .collect();
    db.atomically(|| -> Result<(), Error> {
        for g in &ended {
            db.conn().execute(
                "DELETE FROM admin_merge_grant
                  WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND session=?4",
                params![key, repo, g.pr, g.session],
            )?;
            let id = event(
                db,
                key,
                repo,
                g.pr,
                Did {
                    by,
                    kind: "revoked",
                },
                &format!("for {}", g.session),
                now,
            )?;
            ticket_line(
                db,
                key,
                repo,
                g.pr,
                by,
                (now, id),
                Line::Revoked(&g.session),
            )?;
        }
        Ok(())
    })?;
    Ok(u32::try_from(ended.len()).unwrap_or(u32::MAX))
}

/// Record a merge overlord's land made past a blocking base branch policy (`merge::land`) for `session`, the slot's
/// holder: refused unless `session` holds the called slot of `pr` and its yes (or `off`) really allows it. An
/// `ask-every-time` yes is spent on it, that session's own and only for that pull request; lasting yeses stay. The
/// ticket says the code-owner review was skipped.
pub fn record_merge(
    db: &Db,
    key: &str,
    session: &str,
    repo: &str,
    pr: i64,
    now: f64,
) -> Result<(), Error> {
    named_repo(repo)?;
    positive(pr)?;
    let holds = slot_of_pr(db, key, repo, pr)?
        .is_some_and(|s| s.session == session && s.state == SlotState::Called);
    if !holds {
        return Err(Error::refused(format!(
            "{session} holds no called merge slot for {repo}#{pr}: no merge of it to record"
        )));
    }
    if !allowed(db, key, repo, pr, Some(session), now)? {
        return Err(Error::refused(format!(
            "an admin merge is not allowed to {session} for {repo}#{pr} at `{ADMIN_MERGE}` `{}`: no merge of it to record",
            level(db, key)?
        )));
    }
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "DELETE FROM admin_merge_grant
              WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND session=?4",
            params![key, repo, pr, session],
        )?;
        let id = event(
            db,
            key,
            repo,
            pr,
            Did {
                by: session,
                kind: "merged",
            },
            "",
            now,
        )?;
        ticket_line(db, key, repo, pr, session, (now, id), Line::Merged)
    })?;
    // The call is spent by this merge: the ticket's own TTL is measured from here, so the passes that weigh it run
    // now instead of at the round's own wait (`daemon::events`).
    crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::CallSpent);
    Ok(())
}

/// Who did what, for one line of the event log.
#[derive(Debug, Clone, Copy)]
struct Did<'a> {
    by: &'a str,
    kind: &'a str,
}

/// One line of the event log, stamped at `then` (the verb's clock: a revoke and the ticket lines it writes agree).
/// Answers the line's id, the source of its ticket line.
fn event(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    what: Did<'_>,
    detail: &str,
    then: f64,
) -> Result<i64, Error> {
    db.conn().execute(
        "INSERT INTO admin_merge_event (workspace, repo, pr, session, kind, detail, ts)
         VALUES (?1,lower(?2),?3,?4,?5,?6,?7)",
        params![key, repo, pr, what.by, what.kind, detail, then],
    )?;
    Ok(db.conn().last_insert_rowid())
}

/// What a ticket line says happened.
#[derive(Debug, Clone, Copy)]
enum Line<'a> {
    Requested,
    Granted(&'a str),
    Revoked(&'a str),
    Merged,
}

/// The one line the pull request's ticket history gains: a request, a yes, an end, or the merge that skipped the review.
fn ticket_line(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    by: &str,
    (now, event_id): (f64, i64),
    what: Line<'_>,
) -> Result<(), Error> {
    let Some(slug) = slug_of_pr(db.conn(), key, repo, pr)? else {
        return Ok(());
    };
    let label = if pr == 0 {
        repo.to_owned()
    } else {
        format!("{repo} #{pr}")
    };
    let (kind, tier, text) = match what {
        Line::Requested => (
            Kind::MergeTicket,
            Tier::Milestone,
            format!("{by} asked for `--admin` on {label}."),
        ),
        Line::Granted(session) => (
            Kind::MergeTicket,
            Tier::Milestone,
            format!("`--admin` given to {session} for {label}."),
        ),
        Line::Revoked(session) => (
            Kind::MergeTicket,
            Tier::Milestone,
            format!("`--admin` for {session} on {label} ended."),
        ),
        Line::Merged => (
            Kind::PrMerged,
            Tier::Milestone,
            format!("{label} merged with `--admin` (the code-owner review was skipped)."),
        ),
    };
    crate::store::history::append(
        db.conn(),
        key,
        &slug,
        &NewEntry::new(now, kind, tier, &text, format!("admin_merge:{event_id}"))
            .by(by)
            .data(json!({ "repo": repo, "pr": pr })),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use overlord_db::testdb;
    use rusqlite::params;

    use super::*;
    use crate::config::stored::{ADMIN_MERGE, ADMIN_MERGE_WINDOW, ADMIN_MERGE_WINDOW_MINUTES};
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/t/admin";
    const T0: f64 = 1_800_000_000.0;
    const REPO: &str = "o/r";
    const ANN: &str = "Ann";
    const BOB: &str = "Bob";
    const LEAD: &str = "Lead";

    /// A workspace at `KEY`, with its settings table.
    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, LEAD, T0, &WorkspaceFields::default()).unwrap();
        db
    }

    fn set_level(db: &Db, level: &str) {
        store_value(db, KEY, ADMIN_MERGE, level, T0).unwrap();
    }

    /// A pull request `pr` of `repo` on ticket history, so a line has somewhere to go, with `session`'s called slot
    /// for it.
    fn claim(db: &Db, repo: &str, pr: i64, session: &str) {
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, id, title, created_ts) VALUES (?1, ?2, ?3, 't', ?4)",
                params![KEY, format!("s{pr}"), format!("id{pr}"), T0],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
                 VALUES (?1, ?2, ?3, ?4, 'open', 'feat', 'merge-slot', ?5)",
                params![KEY, format!("s{pr}"), repo, pr, T0],
            )
            .unwrap();
        call(db, repo, pr, session);
    }

    /// `session` holds the called, unexpired slot for `repo#pr`.
    fn call(db: &Db, repo: &str, pr: i64, session: &str) {
        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state,
                                         ordered_ts, called_ts, expires_ts, updated_ts)
                 VALUES (?1, ?2, ?3, ?4, 'main', ?8, ?5, 'abc', 'called', ?6, ?6, ?7, ?6)",
                params![KEY, pr, repo, pr, session, T0, T0 + 3600.0, format!("s{pr}")],
            )
            .unwrap();
    }

    fn can(db: &Db, repo: &str, pr: i64, session: &str, now: f64) -> bool {
        allowed(db, KEY, repo, pr, Some(session), now).unwrap()
    }

    #[test]
    fn the_level_defaults_to_on_and_refuses_an_admin_merge_until_a_level_says_otherwise() {
        let db = world();
        assert_eq!(level(&db, KEY).unwrap(), "on");
        assert!(!can(&db, REPO, 5, ANN, T0));
        // `off` lets any pull request through, any caller; the other three ask first.
        set_level(&db, "off");
        assert!(can(&db, REPO, 5, ANN, T0));
        assert!(allowed(&db, KEY, REPO, 5, None, T0).unwrap());
        for asking in ["ask-every-time", "ask-until-revoked", "ask-once"] {
            set_level(&db, asking);
            assert!(!can(&db, REPO, 5, ANN, T0), "{asking}");
            assert!(!allowed(&db, KEY, REPO, 5, None, T0).unwrap(), "{asking}");
        }
    }

    #[test]
    fn ask_every_time_gives_one_pull_request_to_one_session_and_is_spent_on_its_merge() {
        let db = world();
        set_level(&db, "ask-every-time");
        claim(&db, REPO, 5, ANN);
        let given = grant(&db, KEY, REPO, 5, ANN, LEAD, T0).unwrap();
        assert_eq!((given.pr, given.expires_ts), (5, None));
        assert!(can(&db, REPO, 5, ANN, T0));
        assert!(!can(&db, REPO, 6, ANN, T0), "another pull request");
        assert!(!can(&db, REPO, 5, BOB, T0), "another session");
        assert!(!can(&db, "o/other", 5, ANN, T0), "another repository");
        record_merge(&db, KEY, ANN, REPO, 5, T0).unwrap();
        assert!(!can(&db, REPO, 5, ANN, T0), "spent");
    }

    #[test]
    fn ask_once_covers_its_repository_for_the_session_it_was_given_to_until_a_revoke() {
        let db = world();
        set_level(&db, "ask-once");
        claim(&db, REPO, 6, ANN);
        grant(&db, KEY, REPO, 5, ANN, LEAD, T0).unwrap();
        assert!(can(&db, REPO, 6, ANN, T0), "the repository's");
        assert!(can(&db, "O/R", 6, ANN, T0), "GitHub's case: any");
        assert!(!can(&db, REPO, 6, BOB, T0), "Ann's, not Bob's");
        assert!(!can(&db, "o/other", 6, ANN, T0), "another repository");
        // A merge spends no lasting yes.
        record_merge(&db, KEY, ANN, REPO, 6, T0).unwrap();
        assert!(can(&db, REPO, 7, ANN, T0));
        // Ending Bob's (none) leaves Ann's; ending Ann's ends it.
        assert_eq!(revoke(&db, KEY, REPO, Some(BOB), LEAD, T0).unwrap(), 0);
        assert_eq!(revoke(&db, KEY, REPO, Some(ANN), LEAD, T0).unwrap(), 1);
        assert!(!can(&db, REPO, 7, ANN, T0));
    }

    #[test]
    fn ask_until_revoked_lapses_after_the_stored_window() {
        let db = world();
        set_level(&db, "ask-until-revoked");
        assert_eq!(
            window_minutes(&db, KEY).unwrap(),
            ADMIN_MERGE_WINDOW_MINUTES
        );
        let given = grant(&db, KEY, REPO, 5, ANN, LEAD, T0).unwrap();
        let expires = given.expires_ts.unwrap();
        assert_eq!(expires, T0 + 24.0 * 60.0 * 60.0);
        assert!(can(&db, REPO, 5, ANN, expires - 1.0));
        assert!(!can(&db, REPO, 5, ANN, expires), "lapsed");
        assert_eq!(grants(&db, KEY, expires).unwrap(), []);
        // The window is a setting: a shorter one lapses sooner.
        store_value(&db, KEY, ADMIN_MERGE_WINDOW, "60", T0).unwrap();
        let shorter = grant(&db, KEY, REPO, 5, BOB, LEAD, T0).unwrap();
        assert_eq!(shorter.expires_ts, Some(T0 + 3600.0));
    }

    #[test]
    fn a_yes_is_void_once_the_level_is_tightened_below_the_one_it_was_given_at() {
        let db = world();
        set_level(&db, "ask-once");
        claim(&db, REPO, 6, ANN);
        grant(&db, KEY, REPO, 5, ANN, LEAD, T0).unwrap();
        assert!(can(&db, REPO, 6, ANN, T0));
        // Tightened to ask-every-time: the repository's yes no longer opens a pull request it does not name.
        set_level(&db, "ask-every-time");
        assert!(!can(&db, REPO, 6, ANN, T0));
        assert_eq!(grants(&db, KEY, T0).unwrap(), [], "and it does not show");
        // `on` voids every yes, and putting the ladder back does not resurrect it past what a yes was given at: the
        // level it was given at is `ask-once`, so a yes given at ask-once holds again once ask-once returns.
        set_level(&db, "on");
        assert!(!can(&db, REPO, 6, ANN, T0));
        set_level(&db, "ask-once");
        assert!(can(&db, REPO, 6, ANN, T0), "the same level, the same yes");
        // A yes given at ask-every-time never widens when the level loosens: it still names its one pull request.
        set_level(&db, "ask-every-time");
        grant(&db, KEY, REPO, 9, BOB, LEAD, T0).unwrap();
        set_level(&db, "ask-once");
        assert!(can(&db, REPO, 9, BOB, T0));
        assert!(!can(&db, REPO, 10, BOB, T0));
    }

    #[test]
    fn nobody_gives_a_yes_where_the_level_has_nothing_to_give_or_names_no_repository_or_pull_request()
     {
        let db = world();
        assert!(grant(&db, KEY, REPO, 5, ANN, LEAD, T0).is_err(), "on");
        set_level(&db, "off");
        assert!(grant(&db, KEY, REPO, 5, ANN, LEAD, T0).is_err(), "off");
        set_level(&db, "ask-once");
        for (repo, pr, session) in [
            ("github.com/o/r", 5, ANN),
            ("o/r.git", 5, ANN),
            ("o", 5, ANN),
            ("", 5, ANN),
            (REPO, 0, ANN),
            (REPO, -1, ANN),
            (REPO, 5, ""),
        ] {
            assert!(
                grant(&db, KEY, repo, pr, session, LEAD, T0).is_err(),
                "{repo:?} {pr} {session:?}"
            );
        }
        assert_eq!(grants(&db, KEY, T0).unwrap(), []);
    }

    #[test]
    fn a_request_asks_for_a_yes_it_cannot_give_and_writes_its_line() {
        let db = world();
        claim(&db, REPO, 5, ANN);
        assert!(
            request(&db, KEY, REPO, 5, ANN, T0).is_err(),
            "on: nothing to ask"
        );
        set_level(&db, "ask-every-time");
        assert_eq!(
            request(&db, KEY, REPO, 5, ANN, T0).unwrap(),
            "ask-every-time"
        );
        assert!(!can(&db, REPO, 5, ANN, T0), "a request is no yes");
        let text: String = db
            .conn()
            .query_row(
                "SELECT text FROM ticket_history WHERE workspace=?1 AND slug='s5'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert!(text.contains("Ann asked for `--admin`"), "{text}");
        set_level(&db, "off");
        assert!(
            request(&db, KEY, REPO, 5, ANN, T0).is_err(),
            "off: nothing to ask"
        );
    }

    #[test]
    fn a_merge_is_recorded_only_for_the_session_that_holds_its_called_slot_and_is_allowed_it() {
        let db = world();
        claim(&db, REPO, 5, ANN);
        set_level(&db, "ask-every-time");
        grant(&db, KEY, REPO, 5, ANN, LEAD, T0).unwrap();
        grant(&db, KEY, REPO, 6, BOB, LEAD, T0).unwrap();
        // Bob holds no slot for #5, whatever he claims: nothing is recorded, and Ann's yes is not his to spend.
        assert!(record_merge(&db, KEY, BOB, REPO, 5, T0).is_err());
        // No wildcard: pull request 0 or a negative one is no merge.
        assert!(record_merge(&db, KEY, ANN, REPO, 0, T0).is_err());
        assert!(record_merge(&db, KEY, ANN, REPO, -1, T0).is_err());
        assert!(can(&db, REPO, 5, ANN, T0), "Ann's yes survives");
        assert!(can(&db, REPO, 6, BOB, T0), "and Bob's");
        // A holder without a yes records nothing either.
        set_level(&db, "on");
        assert!(record_merge(&db, KEY, ANN, REPO, 5, T0).is_err());
        let logged: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM admin_merge_event WHERE workspace=?1 AND kind='merged'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(logged, 0);
        // The right session, the right pull request: recorded, spent, and only Ann's own row goes.
        set_level(&db, "ask-every-time");
        record_merge(&db, KEY, ANN, REPO, 5, T0).unwrap();
        assert!(!can(&db, REPO, 5, ANN, T0));
        assert!(can(&db, REPO, 6, BOB, T0));
    }

    #[test]
    fn a_merge_records_its_line_on_the_ticket() {
        let db = world();
        claim(&db, REPO, 5, ANN);
        set_level(&db, "off");
        record_merge(&db, KEY, ANN, REPO, 5, T0).unwrap();
        let (kind, text, by): (String, String, Option<String>) = db
            .conn()
            .query_row(
                "SELECT kind, text, author FROM ticket_history WHERE workspace=?1 AND slug='s5'",
                [KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(kind, "pr_merged");
        assert!(text.contains("merged with `--admin`"), "{text}");
        assert_eq!(by.as_deref(), Some("Ann"));
    }

    #[test]
    fn a_revoke_ends_the_named_sessions_yeses_or_every_sessions_and_writes_each_line() {
        let db = world();
        claim(&db, REPO, 5, ANN);
        set_level(&db, "ask-every-time");
        grant(&db, KEY, REPO, 5, ANN, LEAD, T0).unwrap();
        grant(&db, KEY, REPO, 6, BOB, LEAD, T0).unwrap();
        assert_eq!(revoke(&db, KEY, REPO, Some(ANN), ANN, T0).unwrap(), 1);
        assert!(can(&db, REPO, 6, BOB, T0));
        assert_eq!(revoke(&db, KEY, REPO, None, "the user", T0).unwrap(), 1);
        assert_eq!(grants(&db, KEY, T0).unwrap(), []);
        let ended: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM ticket_history WHERE workspace=?1 AND slug='s5' AND text LIKE '%ended%'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ended, 1);
    }
}
