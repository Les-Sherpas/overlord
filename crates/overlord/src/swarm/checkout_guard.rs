//! overlordd's watch on the shared checkout, the repository a workspace row names as
//! its `cwd`, which the sessions' worktrees are cut from. A dirty tree there is an edit landing live, so each pass looks,
//! and the first pass that sees a new set of changed files tells the workspace's main session, with the files and the
//! sessions that name them. A workspace on no repository (its own directory) has nothing to watch.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::json::js_trim;
use overlord_db::Db;

use super::Swarm;
use crate::daemon::boot::Pass;
use crate::notice::{Notice, OVERLORD, tell};
use crate::rpc::backend::BoxFuture;

/// How much of each session file is searched for a changed path: the recent tool calls, not the whole history.
const SESSION_TAIL_BYTES: u64 = 2 * 1024 * 1024;
/// How many changed files the alert lists before it counts the rest.
const LISTED_FILES_MAX: usize = 30;

/// The fingerprint of the changed files each checkout was last reported with; cleared once it reads clean.
pub type GuardMemory = HashMap<String, String>;

/// `git status --porcelain -z` records to paths, unquoted: the name after the two status columns. A rename or copy
/// record carries its new name and is followed by a field holding the old one, which is skipped.
pub fn porcelain_paths(out: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut fields = out.split('\0');
    while let Some(record) = fields.next() {
        let Some(path) = record.get(3..).filter(|p| !p.is_empty()) else {
            continue;
        };
        if record.get(..2).is_some_and(|xy| xy.contains(['R', 'C'])) {
            fields.next();
        }
        paths.push(path.to_owned());
    }
    paths
}

/// The last `SESSION_TAIL_BYTES` of a file as text; empty when it cannot be read.
fn tail(path: &str) -> String {
    let read = || -> std::io::Result<String> {
        let mut file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(SESSION_TAIL_BYTES)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().unwrap_or_default()
}

/// Every session of the workspace with a recorded session: the main session, then the live others.
fn sessions(db: &Db, key: &str) -> Result<Vec<(String, String)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT name, session_file FROM sessions
          WHERE workspace=? AND session_file IS NOT NULL AND session_file != ''
            AND (main=1 OR retired_ts IS NULL)
          ORDER BY main DESC, created_ts, name",
    )?;
    let out = stmt
        .query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    Ok(out)
}

/// The sessions whose recent session names one of the files, by its repo-relative or its absolute path.
pub fn suspects(db: &Db, key: &str, repo: &str, files: &[String]) -> Result<Vec<String>, Error> {
    let needles: Vec<String> = files
        .iter()
        .flat_map(|file| {
            [
                file.clone(),
                Path::new(repo).join(file).to_string_lossy().into_owned(),
            ]
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for (name, session) in sessions(db, key)? {
        let text = tail(&session);
        if needles.iter().any(|needle| text.contains(needle.as_str())) && seen.insert(name.clone())
        {
            found.push(name);
        }
    }
    Ok(found)
}

fn alert_body(repo: &str, files: &[String], named: &[String]) -> String {
    let mut lines = vec![
        format!(
            "The shared checkout `{repo}` has uncommitted changes. The panel and `overlord` run from it, and nobody edits it."
        ),
        String::new(),
    ];
    lines.extend(
        files
            .iter()
            .take(LISTED_FILES_MAX)
            .map(|file| format!("- `{file}`")),
    );
    if files.len() > LISTED_FILES_MAX {
        lines.push(format!("- … and {} more", files.len() - LISTED_FILES_MAX));
    }
    lines.push(String::new());
    lines.push(if named.is_empty() {
        "No recorded session's recent tool calls name these files.".to_owned()
    } else {
        format!(
            "Sessions whose recent tool calls name these files: {}.",
            named.join(", ")
        )
    });
    lines.push(format!(
        "Inspect with `git -C {repo} status` and `git -C {repo} diff`; move the work to its worktree, then restore the files."
    ));
    lines.join("\n")
}

/// One pass over every distinct workspace `cwd` that is a repository (holds `.git`): clean forgets what was reported;
/// dirty with a set of files not yet reported tells each workspace on that checkout. A notice that fails leaves the set
/// unreported (and fails the pass), so the next pass tries again; `git` failing is logged and skipped.
pub async fn guard_checkouts(
    s: &Swarm,
    exec: &dyn Exec,
    memory: &mut GuardMemory,
) -> Result<(), Error> {
    let workspaces: Vec<(String, String, String)> = {
        let db = s.db();
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT w.key, s.name, w.cwd FROM workspaces w JOIN sessions s ON s.workspace = w.key AND s.main = 1
                  WHERE w.cwd IS NOT NULL ORDER BY w.key",
            )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for repo in distinct_repos(&workspaces) {
        let Some(files) = repo_status(exec, repo).await else {
            continue;
        };
        if files.is_empty() {
            memory.remove(repo);
            continue;
        }
        let fingerprint = files.join("\n");
        if memory.get(repo) == Some(&fingerprint) {
            continue;
        }
        for (key, main_session, _) in workspaces.iter().filter(|(_, _, cwd)| cwd == repo) {
            let named = suspects(&s.db(), key, repo, &files)?;
            let subject = format!("{} uncommitted file(s) in {repo}", files.len());
            let body = alert_body(repo, &files, &named);
            let notice = Notice {
                tag: "shared-checkout",
                subject: &subject,
                from: OVERLORD,
                body: &body,
            };
            tell(s.notify.as_ref(), main_session, &notice).await?;
        }
        tracing::info!(
            "overlordd: checkout guard: {repo} dirty, {} file(s) reported",
            files.len()
        );
        memory.insert(repo.to_owned(), fingerprint);
    }
    Ok(())
}

/// Each workspace `cwd` once, in the order first named.
fn distinct_repos(workspaces: &[(String, String, String)]) -> Vec<&str> {
    let mut repos: Vec<&str> = Vec::new();
    for (_, _, cwd) in workspaces {
        if !repos.contains(&cwd.as_str()) {
            repos.push(cwd);
        }
    }
    repos
}

/// The files `git status` finds changed or untracked in `repo`; `None` when it holds no `.git`, or when git fails
/// (logged).
async fn repo_status(exec: &dyn Exec, repo: &str) -> Option<Vec<String>> {
    if !Path::new(repo).join(".git").exists() {
        return None;
    }
    let status = exec
        .run_async(&Call::new([
            "git",
            "-C",
            repo,
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
        ]))
        .await;
    if status.code != 0 {
        tracing::info!(
            "overlordd: checkout guard: git status in {repo} failed: {}",
            js_trim(&status.err)
        );
        return None;
    }
    Some(porcelain_paths(&status.out))
}

/// The boot loop's `guard` pass, holding what each checkout was last reported dirty with: a restart reports a
/// still-dirty tree once more.
#[derive(Debug)]
pub struct GuardPass {
    exec: Arc<dyn Exec>,
    memory: GuardMemory,
}

impl GuardPass {
    pub fn new(exec: Arc<dyn Exec>) -> GuardPass {
        GuardPass {
            exec,
            memory: GuardMemory::new(),
        }
    }
}

impl Pass for GuardPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move { guard_checkouts(s, self.exec.as_ref(), &mut self.memory).await })
    }
}

#[cfg(test)]
mod tests {
    use super::{LISTED_FILES_MAX, alert_body};

    #[test]
    fn the_alert_lists_thirty_files_and_counts_the_rest() {
        let files: Vec<String> = (1..=32).map(|n| format!("f{n}.rs")).collect();
        let body = alert_body("/repo", &files, &[]);
        assert_eq!(LISTED_FILES_MAX, 30);
        assert!(body.contains("- `f30.rs`"), "{body}");
        assert!(!body.contains("- `f31.rs`"), "{body}");
        assert!(body.contains("- … and 2 more"), "{body}");
        let first_thirty: Vec<String> = files.iter().take(30).cloned().collect();
        let thirty = alert_body("/repo", &first_thirty, &[]);
        assert!(thirty.contains("- `f30.rs`"), "{thirty}");
        assert!(!thirty.contains("… and"), "{thirty}");
    }
}
