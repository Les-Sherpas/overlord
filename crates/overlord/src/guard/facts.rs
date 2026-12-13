//! What the merge guard asks of overlordd's db, as one answer: the workspace's main session, the owner of a merge
//! slot, and whether the asking session holds a live call for a pull request. overlordd reads them (`overlord guard
//! facts`, run through `POST /api/verb` as the session's own token proves it); the guard, on the session's machine,
//! never opens the db.

use std::cell::RefCell;
use std::collections::HashMap;

use overlord_core::guard::RowRef;
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};

use super::PROBE_TIMEOUT;

use crate::merge::policy::conventional_owners;
use crate::merge::slots::{holds_call, slot_of_no, slot_of_pr, ticket_session_of};

/// The guard's facts about one workspace (and one row, when asked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The workspace's main session; `None` for a workspace overlordd does not know.
    pub main: Option<String>,
    /// The session that owns the slot the row names: by slot number or PR the slot's own session, by slug or id the
    /// work ticket's session.
    pub row_owner: Option<String>,
    /// Whether the session that asked holds the called, unexpired merge slot of the row's repository and PR. An
    /// overlordd that predates it sends none: false, so its merges stay refused while `main` and `row_owner` still read.
    #[serde(default)]
    pub called: bool,
    /// Whether `gh pr merge --admin` may run for the row's pull request: the workspace's `merge.admin` level, and the
    /// authorisation an ask stored for that pull request or its repository, read now so a go or a revoke takes effect on
    /// the next check. An overlordd that predates it sends none: refused, as the default level does.
    #[serde(default)]
    pub admin_merge: bool,
    /// Whether a plain `git push` to the row's branch of the row's repository may run for the session that asked: the
    /// workspace's `guard.push` level and the yes stored for that session and branch, read now. An overlordd that
    /// predates it sends none: refused, as the default level does.
    #[serde(default)]
    pub protected_push: bool,
    /// The repositories overlordd knows, in every workspace: each workspace's own, each ticket's clone, and the
    /// worktree of each open ticket. An overlordd that predates it sends none.
    #[serde(default)]
    pub repos: Vec<String>,
    /// The workspace's `merge.conventional-owners`: `None` while it is unset, which an overlordd that predates it also
    /// sends, so a squash merge is refused until the setting exists and is set.
    #[serde(default)]
    pub conventional_owners: Option<Vec<String>>,
}

/// The facts as overlordd's db holds them, for `session` (the caller overlordd proved, if any) at `now`.
pub fn facts_of(
    db: &Db,
    key: &str,
    row: Option<&RowRef>,
    session: Option<&str>,
    now: f64,
) -> Result<Facts, Error> {
    let conn = db.conn();
    let main = conn
        .query_row(
            "SELECT name FROM sessions WHERE workspace=? AND main=1",
            [key],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let row_owner = match row {
        Some(row) => owner_of(db, key, row)?,
        None => None,
    };
    let called = match (session, row) {
        (
            Some(session),
            Some(RowRef {
                repo: Some(repo),
                pr: Some(pr),
                ..
            }),
        ) => holds_call(db, key, session, repo, *pr, now)?,
        _ => false,
    };
    let admin_merge = match row {
        Some(RowRef {
            repo: Some(repo),
            pr: Some(pr),
            ..
        }) => crate::merge::admin_grants::allowed(db, key, repo, *pr, session, now)?,
        // No pull request named: `off` is the one level that allows one without an authorisation.
        _ => crate::merge::admin_grants::level(db, key)? == "off",
    };
    let protected_push = match row {
        Some(RowRef {
            repo: Some(repo),
            branch: Some(branch),
            ..
        }) => crate::merge::push_grants::allowed(db, key, repo, branch, session, now)?,
        _ => false,
    };
    Ok(Facts {
        main,
        row_owner,
        called,
        admin_merge,
        protected_push,
        repos: known_repos(db)?,
        conventional_owners: conventional_owners(db, key)?,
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
    let conn = db.conn();
    let found: Option<String> = conn
        .query_row(
            "SELECT session FROM merge_slot
             WHERE workspace=? AND pr=? AND state IN ('preparing','ready','called','expired')
             ORDER BY slot_no DESC LIMIT 1",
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
    let argv = facts_argv(key, row);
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

/// overlordd's answer to `overlord guard merge-head`: why the asking session's called merge would land a mass deletion
/// (`crate::merge::mass_deletion`); `None` when it may merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeHead {
    pub refusal: Option<String>,
}

/// How long the guard waits for `guard merge-head`: overlordd reads GitHub three times for it, far past a db read's
/// [`PROBE_TIMEOUT`], and only a called session's `gh pr merge` asks. It stays well under the omp hook's deadline for
/// the whole `overlord guard check` (`JSON_VERB_TIMEOUT_MS` in `extension/lib/overlord.ts`): a hook that times out first
/// refuses the merge with its generic reason instead of overlordd's.
pub const MERGE_HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// The argv of `overlord guard merge-head` for `repo#pr` on `head` (none: the pull request's head now).
pub fn merge_head_argv(key: &str, repo: &str, pr: i64, head: Option<&str>) -> Vec<String> {
    let mut argv: Vec<String> = [
        "guard",
        "merge-head",
        "--project",
        key,
        "--repo",
        repo,
        "--pr",
        &pr.to_string(),
    ]
    .map(str::to_owned)
    .into();
    if let Some(head) = head {
        argv.extend(["--head".to_owned(), head.to_owned()]);
    }
    argv
}

/// Why overlordd refuses the merge of `repo#pr` on `head`, as the session's token proves it. Fails closed: an
/// overlordd that cannot be reached, refuses the question or answers what is no [`MergeHead`] refuses the merge, saying
/// why.
pub fn merge_head_refusal(
    env: &Env,
    key: &str,
    repo: &str,
    pr: i64,
    head: Option<&str>,
) -> Option<String> {
    let argv = merge_head_argv(key, repo, pr, head);
    let unchecked = |why: String| {
        Some(format!(
            "overlordd could not check that {repo}#{pr}'s head keeps the repository ({why}), so the merge did not run: \
             run the merge command again; if it fails the same way, message the orchestrator"
        ))
    };
    match crate::client::run_remote(env, &argv, MERGE_HEAD_TIMEOUT) {
        Ok((0, out)) => match serde_json::from_str::<MergeHead>(&out) {
            Ok(answer) => answer.refusal,
            Err(e) => unchecked(format!("its answer is unreadable: {e}")),
        },
        Ok((code, out)) => unchecked(format!("exit {code}: {}", out.trim())),
        Err(e) => unchecked(e.message().to_owned()),
    }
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

    fn called(db: &Db, session: Option<&str>, repo: &str, pr: i64, now: f64) -> bool {
        facts_of(db, KEY, Some(&row(repo, pr)), session, now)
            .unwrap()
            .called
    }

    #[test]
    fn only_the_slot_holder_is_called_for_that_pull_request_while_the_call_lasts() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        slot(&db, 1, "o/r", 5, "Ann", "called", Some(T0 + 60.0));
        slot(&db, 2, "o/r", 6, "Bob", "called", Some(T0 + 60.0));
        slot(&db, 3, "o/r", 7, "Ann", "ready", None);
        slot(&db, 4, "o/r", 8, "Ann", "expired", Some(T0 + 60.0));
        assert!(called(&db, Some("Ann"), "o/r", 5, T0));
        // The repository's case is GitHub's: it names the same slot.
        assert!(called(&db, Some("Ann"), "O/R", 5, T0));
        // Another session's slot, another pull request's, one not called, one expired, one past its deadline.
        assert!(!called(&db, Some("Bob"), "o/r", 5, T0));
        assert!(!called(&db, Some("Ann"), "o/r", 6, T0));
        assert!(!called(&db, Some("Ann"), "o/r", 7, T0));
        assert!(!called(&db, Some("Ann"), "o/r", 8, T0));
        assert!(!called(&db, Some("Ann"), "o/r", 5, T0 + 60.0));
        assert!(!called(&db, Some("Ann"), "other/r", 5, T0));
        // No session proven, no slot, no repository: never called.
        assert!(!called(&db, None, "o/r", 5, T0));
        assert!(!called(&db, Some("Ann"), "o/r", 99, T0));
        let no_repo = RowRef {
            pr: Some(5),
            ..RowRef::default()
        };
        assert!(
            !facts_of(&db, KEY, Some(&no_repo), Some("Ann"), T0)
                .unwrap()
                .called
        );
        assert!(!facts_of(&db, KEY, None, Some("Ann"), T0).unwrap().called);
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
    fn facts_from_an_overlordd_that_predates_calls_keep_their_owners_and_call_nothing() {
        let facts: Facts = serde_json::from_str(r#"{"main":"Lead","row_owner":"Ann"}"#).unwrap();
        assert_eq!(
            facts,
            Facts {
                main: Some("Lead".to_owned()),
                row_owner: Some("Ann".to_owned()),
                called: false,
                admin_merge: false,
                protected_push: false,
                repos: Vec::new(),
                conventional_owners: None,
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

    /// `JSON_VERB_TIMEOUT_MS` of the extension's `lib/overlord.ts`, in milliseconds.
    fn hook_deadline() -> std::time::Duration {
        let source = include_str!("../../../../extension/lib/overlord.ts");
        let ms = source
            .lines()
            .find_map(|l| l.strip_prefix("const JSON_VERB_TIMEOUT_MS = "))
            .and_then(|v| v.strip_suffix(';'))
            .map(|v| v.replace('_', ""))
            .expect("extension/lib/overlord.ts declares `const JSON_VERB_TIMEOUT_MS = <ms>;`");
        std::time::Duration::from_millis(
            ms.parse()
                .expect("JSON_VERB_TIMEOUT_MS is whole milliseconds"),
        )
    }

    #[test]
    fn merge_head_answers_before_the_hook_deadline_with_room_for_the_rest_of_guard_check() {
        let hook = hook_deadline();
        assert!(
            MERGE_HEAD_TIMEOUT + std::time::Duration::from_secs(10) <= hook,
            "MERGE_HEAD_TIMEOUT {MERGE_HEAD_TIMEOUT:?} must leave 10 s of the hook's {hook:?} (JSON_VERB_TIMEOUT_MS) for \
             the rest of `guard check`, or a slow GitHub refuses the merge with the hook's generic reason"
        );
    }
}
