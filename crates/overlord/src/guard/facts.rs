//! What the merge guard asks of overlordd's db, as one answer: the workspace's main session, the owner of a merge
//! slot, and whether the asking session may push to a protected branch. overlordd reads them (`overlord guard
//! facts`, run through `POST /api/verb` as the session's own token proves it); the guard, on the session's machine,
//! never opens the db.

use std::cell::RefCell;
use std::collections::HashMap;

use overlord_core::guard::{ForcePush, RowRef};
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};

use super::PROBE_TIMEOUT;

use crate::locks::lock;
use crate::merge::slots::{SlotState, slot_of_no, slot_of_pr};
use crate::store::sessions::recorded_main_name;
use crate::store::tickets::ticket_session_of;

/// The guard's facts about one workspace (and one row, when asked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The workspace's main session; `None` for a workspace overlordd does not know.
    pub main: Option<String>,
    /// The session that owns the slot the row names: by slot number or PR the slot's own session, by slug or id the
    /// work ticket's session.
    pub row_owner: Option<String>,
    /// Whether a plain `git push` to the row's branch of the row's repository may run for the session that asked: the
    /// workspace's `guard.push` level and the yes stored for that session and branch, read now. An overlordd that
    /// predates it sends none: refused, as the default level does.
    #[serde(default)]
    pub protected_push: bool,
    /// What a force push to the row's branch of the row's repository may do for the session that asked: the workspace's
    /// `guard.push-force` mode with `guard.push` and the force yes stored for that session and branch, read now. An
    /// overlordd that predates it sends none: refused, as the default mode does.
    #[serde(default)]
    pub force_push: ForcePush,
    /// Whether the session that asked, the orchestrator, may push to the row's branch of the row's repository: a land
    /// asked it to renumber the head of the called slot whose pull request has that branch. An overlordd that predates
    /// it sends none: refused.
    #[serde(default)]
    pub renumber_push: bool,
    /// The repositories overlordd knows, in every workspace: each workspace's own, each ticket's clone, and the
    /// worktree of each open ticket. An overlordd that predates it sends none.
    #[serde(default)]
    pub repos: Vec<String>,
    /// The branches of the repository asked with `--protected` that no direct write may move: GitHub's protected
    /// branches and its default branch, as overlordd's own gh account reads them ([`protected_branches`]). Empty when none
    /// was asked; an overlordd that predates it sends none.
    #[serde(default)]
    pub protected_branches: Vec<String>,
    /// The rules the asking session's guard skips now: switched off in Settings (`guard.rule.<id>`) for every session,
    /// or covered by a lasting pass the user gave it ([`super::rule_grants`]). An overlordd that predates it sends none.
    #[serde(default)]
    pub rules_skipped: Vec<String>,
    /// The asking session's `once` passes: the exact call each lets past its rule, once.
    #[serde(default)]
    pub once_passes: Vec<super::rule_grants::OncePass>,
}

/// How long overlordd keeps one repository's protected branches before it asks GitHub again.
const PROTECTED_TTL_S: f64 = 300.0;

/// Each repository's protected branches as last read, with when, by `owner/name` in lower case.
static PROTECTED: std::sync::LazyLock<std::sync::Mutex<HashMap<String, HeldBranches>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// When a repository's protected branches were read, and what they were.
type HeldBranches = (f64, Vec<String>);

/// The branches the cache holds for `key` (`owner/name` in lower case), when read less than [`PROTECTED_TTL_S`] ago.
fn protected_held(key: &str, now: f64) -> Option<Vec<String>> {
    lock(&PROTECTED)
        .get(key)
        .filter(|(at, _)| now - at < PROTECTED_TTL_S)
        .map(|(_, branches)| branches.clone())
}

/// `repo`'s protected branches and default branch (`gh api repos/<repo>/branches?protected=true` and `repos/<repo>`),
/// read with overlordd's own gh account and kept [`PROTECTED_TTL_S`]: the session's credential never answers it, so
/// a session cannot shape the answer. `mint` gives that account's auth and is called only when the cache has no answer,
/// so a cached repository mints no token. A read GitHub refuses is the `Err`: the guard then refuses the write it was
/// for.
pub async fn protected_branches<F, Fut>(
    exec: &dyn overlord_core::exec::Exec,
    repo: &str,
    now: f64,
    mint: F,
) -> Result<Vec<String>, Error>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<crate::github_app::daemon::GhAuth, Error>>,
{
    repo_named(repo)?;
    let key = repo.to_ascii_lowercase();
    if let Some(branches) = protected_held(&key, now) {
        return Ok(branches);
    }
    let auth = mint().await?;
    protected_read(exec, &auth, repo, now, &key)
}

/// [`protected_branches`] with `auth` at hand.
#[cfg(test)]
fn protected_of(
    exec: &dyn overlord_core::exec::Exec,
    auth: &crate::github_app::daemon::GhAuth,
    repo: &str,
    now: f64,
) -> Result<Vec<String>, Error> {
    repo_named(repo)?;
    let key = repo.to_ascii_lowercase();
    if let Some(branches) = protected_held(&key, now) {
        return Ok(branches);
    }
    protected_read(exec, auth, repo, now, &key)
}

/// `repo` is `owner/name` with GitHub's characters only: the refusal `guard facts --protected` gives otherwise, before
/// any token is minted for it.
pub fn repo_named(repo: &str) -> Result<(), Error> {
    let named = repo.split_once('/').is_some_and(|(owner, name)| {
        [owner, name].iter().all(|part| {
            !part.is_empty()
                && *part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    });
    if named {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "{repo}: no GitHub repository name (owner/name)"
        )))
    }
}

fn protected_read(
    exec: &dyn overlord_core::exec::Exec,
    auth: &crate::github_app::daemon::GhAuth,
    repo: &str,
    now: f64,
    key: &str,
) -> Result<Vec<String>, Error> {
    let read = |argv: &[&str]| -> Result<String, Error> {
        let mut call = overlord_core::exec::Call::new(argv.iter().copied()).timeout(PROBE_TIMEOUT);
        for (name, value) in auth.env() {
            call = call.env_add(name, value.clone());
        }
        let ran = exec.run(&call);
        if ran.code == 0 {
            Ok(ran.out)
        } else {
            Err(Error::refused(format!(
                "{repo}: GitHub's protected branches could not be read ({})",
                ran.err.trim()
            )))
        }
    };
    let listed = read(&[
        "gh",
        "api",
        "--paginate",
        &format!("repos/{repo}/branches?protected=true&per_page=100"),
        "--jq",
        ".[].name",
    ])?;
    let default = read(&[
        "gh",
        "api",
        &format!("repos/{repo}"),
        "--jq",
        ".default_branch",
    ])?;
    let mut branches: Vec<String> = listed
        .lines()
        .chain(default.lines())
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_owned)
        .collect();
    branches.sort();
    branches.dedup();
    lock(&PROTECTED).insert(key.to_owned(), (now, branches.clone()));
    Ok(branches)
}

/// The facts as overlordd's db holds them, for `session` (the caller overlordd proved, if any) at `now`.
pub fn facts_of(
    db: &Db,
    key: &str,
    row: Option<&RowRef>,
    session: Option<&str>,
    now: f64,
) -> Result<Facts, Error> {
    let main = recorded_main_name(db, key)?;
    let row_owner = match row {
        Some(row) => owner_of(db, key, row)?,
        None => None,
    };
    let (protected_push, force_push, renumber_push) = match row {
        Some(RowRef {
            repo: Some(repo),
            branch: Some(branch),
            ..
        }) => (
            crate::merge::push_grants::allowed(db, key, repo, branch, session, now)?,
            crate::merge::push_grants::force_allowed(db, key, repo, branch, session, now)?,
            crate::merge::renumber::renumber_push_allowed(db, key, repo, branch, session)?,
        ),
        _ => (false, ForcePush::Refused, false),
    };
    let (rules_skipped, once_passes) = super::rule_grants::skipped_for(db, key, session, now)?;
    Ok(Facts {
        main,
        row_owner,
        protected_push,
        force_push,
        renumber_push,
        repos: known_repos(db)?,
        protected_branches: Vec::new(),
        rules_skipped,
        once_passes,
    })
}

/// The directories of the repositories overlordd knows: workspaces' own, tickets' clones, open tickets' worktrees.
fn known_repos(db: &Db) -> Result<Vec<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT cwd FROM workspaces WHERE cwd IS NOT NULL AND cwd != ''
         UNION SELECT repo FROM subjects WHERE repo IS NOT NULL AND repo != ''
         UNION SELECT worktree FROM subjects
          WHERE closed_ts IS NULL AND worktree IS NOT NULL AND worktree != ''
         ORDER BY 1",
    )?;
    let repos = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(repos)
}

/// The session that owns the slot `row` names: by slot number its own session, by slug or id the work ticket's, else
/// by PR its live slot's.
fn owner_of(db: &Db, key: &str, row: &RowRef) -> Result<Option<String>, Error> {
    if let Some(slot_no) = row.slot {
        return Ok(slot_of_no(db, key, slot_no)?
            .map(|s| s.session)
            .filter(|s| !s.is_empty()));
    }
    if let Some(slug) = &row.slug {
        return ticket_session_of(db, key, slug);
    }
    if let Some(id) = &row.id {
        return Ok(db
            .conn()
            .query_row(
                "SELECT session FROM subjects WHERE workspace=? AND id=?",
                [key, id.as_str()],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten());
    }
    match row.pr {
        Some(pr) => pr_owner(db, key, row.repo.as_deref(), pr),
        None => Ok(None),
    }
}

/// The session of the live slot for pull request `pr`, of `repo` when it is named (GitHub's case: any).
fn pr_owner(db: &Db, key: &str, repo: Option<&str>, pr: i64) -> Result<Option<String>, Error> {
    if let Some(repo) = repo {
        return Ok(slot_of_pr(db, key, repo, pr)?.map(|s| s.session));
    }
    let found: Option<String> = db
        .conn()
        .query_row(
            &format!(
                "SELECT session FROM merge_slot
                 WHERE workspace=? AND pr=? AND state IN {}
                 ORDER BY slot_no DESC LIMIT 1",
                SlotState::LIVE_ATTACHED_SQL
            ),
            rusqlite::params![key, pr],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.filter(|s| !s.is_empty()))
}

/// The argv of `overlord guard facts` for `key` and `row`.
pub fn facts_argv(key: &str, row: Option<&RowRef>) -> Vec<String> {
    let mut argv = vec![
        "guard".to_owned(),
        "facts".to_owned(),
        "--project".to_owned(),
        key.to_owned(),
    ];
    if let Some(row) = row {
        if let Some(slot) = row.slot {
            argv.extend(["--slot".to_owned(), slot.to_string()]);
        }
        for (flag, value) in [
            ("--slug", &row.slug),
            ("--id", &row.id),
            ("--repo", &row.repo),
        ] {
            if let Some(value) = value {
                argv.extend([flag.to_owned(), value.clone()]);
            }
        }
        if let Some(pr) = row.pr {
            argv.extend(["--pr".to_owned(), pr.to_string()]);
        }
        if let Some(branch) = &row.branch {
            argv.extend(["--branch".to_owned(), branch.clone()]);
        }
    }
    argv
}

thread_local! {
    /// One answer per question in one check: a `guard check` asks the main session once, not per rule.
    static ASKED: RefCell<HashMap<Vec<String>, Option<Facts>>> = RefCell::new(HashMap::new());
}

/// Forget every answer: the next question asks overlordd again. Each check starts with it, so a process that checks
/// call after call never reads an earlier call's facts.
pub fn forget() {
    ASKED.with(|asked| asked.borrow_mut().clear());
}

/// The facts from overlordd, as the session's token proves it; `None` when overlordd cannot be reached or refuses.
pub fn fetch(env: &Env, key: &str, row: Option<&RowRef>) -> Option<Facts> {
    fetch_argv(env, facts_argv(key, row))
}

/// The protected branches of `repo` (`owner/name`) as overlordd reads them from GitHub (`guard facts --protected`);
/// `None` when overlordd cannot be reached, refuses, or could not read GitHub.
pub fn fetch_protected(env: &Env, key: &str, repo: &str) -> Option<Vec<String>> {
    let mut argv = facts_argv(key, None);
    argv.extend(["--protected".to_owned(), repo.to_owned()]);
    fetch_argv(env, argv).map(|facts| facts.protected_branches)
}

fn fetch_argv(env: &Env, argv: Vec<String>) -> Option<Facts> {
    if let Some(known) = ASKED.with(|asked| asked.borrow().get(&argv).cloned()) {
        return known;
    }
    let facts = crate::client::run_remote(env, &argv, PROBE_TIMEOUT)
        .ok()
        .filter(|(code, _)| *code == 0)
        .and_then(|(_, out)| serde_json::from_str(&out).ok());
    ASKED.with(|asked| asked.borrow_mut().insert(argv, facts.clone()));
    facts
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use overlord_db::testdb;
    use rusqlite::params;

    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/facts";
    const T0: f64 = 1_800_000_000.0;

    fn slot(
        db: &Db,
        slot_no: i64,
        repo: &str,
        pr: i64,
        session: &str,
        state: &str,
        expires: Option<f64>,
    ) {
        // A slot is its ticket's work (`merge_slot` names it): the ticket exists, unassigned (the slot's own session
        // column is what these tests are about).
        db.conn()
            .execute(
                "INSERT OR IGNORE INTO subjects (workspace, slug, created_ts) VALUES (?1, 's', ?2)",
                params![KEY, T0],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, called_ts,
                                         expires_ts, ordered_ts, updated_ts)
                 VALUES (?1, ?2, ?3, 'main', 's', ?4, ?5, 'abc', ?6, ?7, ?8, ?7, ?7)",
                params![KEY, slot_no, repo, session, pr, state, T0, expires],
            )
            .unwrap();
    }

    fn row(repo: &str, pr: i64) -> RowRef {
        RowRef {
            repo: Some(repo.to_owned()),
            pr: Some(pr),
            ..RowRef::default()
        }
    }

    #[test]
    fn the_owner_of_a_slot_is_its_session_by_number_or_by_pull_request() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        slot(&db, 1, "o/r", 5, "Ann", "called", Some(T0 + 60.0));
        slot(&db, 2, "o/r", 6, "Bob", "cancelled", None);
        let owner = |row: &RowRef| facts_of(&db, KEY, Some(row), None, T0).unwrap().row_owner;
        assert_eq!(owner(&row("o/r", 5)).as_deref(), Some("Ann"));
        assert_eq!(
            owner(&RowRef {
                pr: Some(5),
                ..RowRef::default()
            })
            .as_deref(),
            Some("Ann")
        );
        let by_slot = |n: i64| RowRef {
            slot: Some(n),
            ..RowRef::default()
        };
        assert_eq!(owner(&by_slot(1)).as_deref(), Some("Ann"));
        // A slot that left the queue still names its session; an unknown number names nobody.
        assert_eq!(owner(&by_slot(2)).as_deref(), Some("Bob"));
        assert_eq!(owner(&by_slot(99)), None);
        // A cancelled slot no longer holds its pull request.
        assert_eq!(owner(&row("o/r", 6)), None);
        assert_eq!(owner(&row("other/r", 5)), None);
    }

    #[test]
    fn the_owner_of_a_work_ticket_is_its_session() {
        let db = testdb();
        // `subjects.session` names a session row: the workspace's main, `Lead`.
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        slot(&db, 1, "o/r", 5, "Bob", "called", Some(T0 + 60.0));
        for (slug, id, session) in [("s1", "b64", Some("Lead")), ("s2", "c65", None)] {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, id, title, session, created_ts) VALUES (?, ?, ?, 't', ?, ?)",
                    params![KEY, slug, id, session, T0],
                )
                .unwrap();
        }
        let owner = |row: RowRef| facts_of(&db, KEY, Some(&row), None, T0).unwrap().row_owner;
        let by_slug = |slug: &str| RowRef {
            slug: Some(slug.to_owned()),
            ..RowRef::default()
        };
        assert_eq!(owner(by_slug("s1")).as_deref(), Some("Lead"));
        assert_eq!(
            owner(RowRef {
                id: Some("b64".to_owned()),
                ..RowRef::default()
            })
            .as_deref(),
            Some("Lead")
        );
        assert_eq!(owner(by_slug("nope")), None);
        assert_eq!(owner(by_slug("s2")), None);
        // The work ticket named wins over the pull request named with it.
        assert_eq!(
            owner(RowRef {
                slug: Some("s1".to_owned()),
                ..row("o/r", 5)
            })
            .as_deref(),
            Some("Lead")
        );
    }

    #[test]
    fn protected_branches_are_github_s_protected_and_default_branches_kept_a_while() {
        use overlord_core::exec::{FakeExec, Ran};
        let exec = FakeExec::new()
            .on("branches?protected=true", Ran::ok("dev\nrelease\n"))
            .on("--jq .default_branch", Ran::ok("main\n"));
        let auth = crate::github_app::daemon::GhAuth::active();
        let got = protected_of(&exec, &auth, "Acme/Shop", T0).unwrap();
        assert_eq!(got, ["dev", "main", "release"]);
        let calls = exec.calls().len();
        assert_eq!(
            protected_of(&exec, &auth, "acme/shop", T0 + 10.0).unwrap(),
            got
        );
        assert_eq!(
            exec.calls().len(),
            calls,
            "a second read within the TTL asks GitHub nothing"
        );
        let down = FakeExec::new().otherwise(Ran::code(1).with_err("HTTP 502"));
        assert!(protected_of(&down, &auth, "acme/other", T0).is_err());
        assert!(protected_of(&exec, &auth, "acme/../x", T0).is_err());
        assert!(protected_of(&exec, &auth, "no-slash", T0).is_err());
    }

    #[test]
    fn facts_from_an_older_overlordd_keep_their_owners_and_allow_no_push() {
        let facts: Facts = serde_json::from_str(
            r#"{"main":"Lead","row_owner":"Ann","called":true,"admin_merge":true,"conventional_owners":[]}"#,
        )
        .unwrap();
        assert_eq!(
            facts,
            Facts {
                main: Some("Lead".to_owned()),
                row_owner: Some("Ann".to_owned()),
                protected_push: false,
                force_push: ForcePush::Refused,
                renumber_push: false,
                repos: Vec::new(),
                protected_branches: Vec::new(),
                rules_skipped: Vec::new(),
                once_passes: Vec::new(),
            }
        );
    }

    #[test]
    fn the_known_repositories_are_the_workspaces_the_tickets_clones_and_the_open_tickets_worktrees()
    {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                cwd: Some("/code/overlord"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        for (slug, repo, worktree, closed) in [
            ("open", "/code/other", "/wt/open", None),
            ("done", "/code/other", "/wt/done", Some(T0)),
        ] {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, repo, worktree, created_ts, closed_ts)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![KEY, slug, repo, worktree, T0, closed],
                )
                .unwrap();
        }
        let facts = facts_of(&db, KEY, None, None, T0).unwrap();
        assert_eq!(
            facts.repos,
            ["/code/other", "/code/overlord", "/wt/open"].map(str::to_owned)
        );
    }
}
