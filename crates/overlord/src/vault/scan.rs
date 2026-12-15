//! The secret scan before a commit or push (spec section 7): every line the change adds, checked against the
//! [`Cleaner`]; a hit names `file:line`, never the value.

use std::path::Path;

use overlord_core::Error;
use overlord_core::clean::Cleaner;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which change a scan reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScanKind {
    /// What `git commit` would commit: `git diff --cached`.
    Commit,
    /// What `git push` would push: the commits no remote-tracking ref holds, `git log -p HEAD --not --remotes`. What
    /// the remote's default branch or the branch's own remote head already has (lines a rebase onto main carries) is
    /// never scanned again.
    Push,
}

/// One added line holding a value handed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Hit {
    pub file: String,
    pub line: u64,
    pub what: String,
}

const WHAT: &str = "a value handed out by with_credentials";
/// How a scan asks git for a patch: plain, with no driver of the checkout's own, no context lines.
const PATCH: [&str; 4] = ["--no-color", "--no-ext-diff", "--no-textconv", "-U0"];

/// The `+c` of a hunk header `@@ -a,b +c,d @@`.
fn new_start(header: &str) -> Option<u64> {
    let plus = header.split_whitespace().find(|w| w.starts_with('+'))?;
    plus.trim_start_matches('+').split(',').next()?.parse().ok()
}

/// Every added line of `patch` (a `git diff` or `git log -p`) that holds a form of a value `cleaner` holds.
pub fn added_hits(patch: &str, cleaner: &Cleaner) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut file: Option<String> = None;
    let mut line = 0_u64;
    let mut in_hunk = false;
    for text in patch.lines() {
        if text.starts_with("diff --git ") || text.starts_with("commit ") {
            in_hunk = false;
            file = None;
            continue;
        }
        if !in_hunk {
            if let Some(path) = text.strip_prefix("+++ ") {
                file = (path != "/dev/null")
                    .then(|| path.strip_prefix("b/").unwrap_or(path).to_owned());
            } else if text.starts_with("@@") {
                in_hunk = true;
                line = new_start(text).unwrap_or(0);
            }
            continue;
        }
        if text.starts_with("@@") {
            line = new_start(text).unwrap_or(0);
        } else if let Some(added) = text.strip_prefix('+') {
            if let Some(file) = &file
                && cleaner.hits(added)
            {
                hits.push(Hit {
                    file: file.clone(),
                    line,
                    what: WHAT.to_owned(),
                });
            }
            line += 1;
        } else if text.starts_with(' ') {
            line += 1;
        }
    }
    hits
}

/// `git <args>` in `cwd`: its stdout, or `None` when it fails.
async fn git(cwd: &Path, args: &[&str]) -> Result<Option<String>, Error> {
    // Under session isolation the checkout is a session's: its `git` runs as the code user (`RealExec`'s rule).
    let mut command = match std::env::var(overlord_core::exec::CODE_GIT_VAR) {
        Ok(exe) if !exe.is_empty() => {
            let mut command = tokio::process::Command::new(exe);
            command.arg("__code-git");
            command
        }
        _ => tokio::process::Command::new("git"),
    };
    let out = command
        .arg("--no-pager")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| Error::internal(format!("git did not start: {e}")))?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// The hits of the change `kind` names in the checkout at `cwd`. An inactive cleaner scans nothing.
pub async fn scan(cwd: &Path, kind: ScanKind, cleaner: &Cleaner) -> Result<Vec<Hit>, Error> {
    if !cleaner.active() {
        return Ok(Vec::new());
    }
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err(Error::refused(format!(
            "cwd {}: an absolute directory, the checkout to scan",
            cwd.display()
        )));
    }
    let patch = match kind {
        ScanKind::Commit => git(cwd, &[&["diff", "--cached"][..], &PATCH[..]].concat()).await?,
        ScanKind::Push => {
            git(
                cwd,
                &[
                    &["log", "-p"][..],
                    &PATCH[..],
                    &["HEAD", "--not", "--remotes"],
                ]
                .concat(),
            )
            .await?
        }
    };
    let patch = patch.ok_or_else(|| {
        Error::refused(format!(
            "{} is not a git checkout git can read",
            cwd.display()
        ))
    })?;
    Ok(added_hits(&patch, cleaner))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use overlord_core::clean::Cleaner;

    use super::{Hit, ScanKind, added_hits, scan};

    const VALUE: &str = "hunter2-very-secret";

    fn cleaner() -> Cleaner {
        let cleaner = Cleaner::new();
        cleaner.add(VALUE);
        cleaner
    }

    #[test]
    fn only_added_lines_hit_each_named_by_file_and_line() {
        let patch = format!(
            "commit abc\nAuthor: x\n\n    +{VALUE} in a message\n\ndiff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,0 +10,2 @@\n+let a = 1;\n+let t = \"{VALUE}\";\n@@ -40 +42 @@\n-old {VALUE}\n++{VALUE}\ndiff --git a/gone.rs b/gone.rs\n--- a/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-{VALUE}\n"
        );
        let hits = added_hits(&patch, &cleaner());
        let at: Vec<(String, u64)> = hits.iter().map(|h| (h.file.clone(), h.line)).collect();
        assert_eq!(at, [("a.rs".to_owned(), 11), ("a.rs".to_owned(), 42)]);
        assert!(hits.iter().all(|Hit { what, .. }| !what.contains(VALUE)));
    }

    #[tokio::test]
    async fn an_inactive_cleaner_scans_nothing() {
        let hits = scan(
            std::path::Path::new("/nonexistent"),
            ScanKind::Commit,
            &Cleaner::new(),
        )
        .await
        .unwrap();
        assert_eq!(hits, Vec::new());
    }

    #[tokio::test]
    async fn a_staged_value_is_found_in_a_commit_scan() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(dir.path().join("x.txt"), format!("one\ntoken={VALUE}\n")).unwrap();
        git(&["add", "x.txt"]);
        let hits = scan(dir.path(), ScanKind::Commit, &cleaner())
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].file.as_str(), hits[0].line), ("x.txt", 2));
    }

    /// A bare `origin` whose `main` holds one clean commit, and a clone of it at `work` on `feat`, pushed with its
    /// upstream set, one clean commit ahead of `main`.
    struct Remote {
        _dir: tempfile::TempDir,
        origin: std::path::PathBuf,
        work: std::path::PathBuf,
    }

    fn run_git(at: &std::path::Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(at)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} in {}: {}",
            at.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn commit_file(at: &std::path::Path, name: &str, text: &str) {
        std::fs::write(at.join(name), text).unwrap();
        run_git(at, &["add", name]);
        run_git(at, &["commit", "-q", "-m", name]);
    }

    fn remote_with_feat() -> Remote {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin.git");
        let work = dir.path().join("work");
        run_git(
            dir.path(),
            &["init", "-q", "--bare", "-b", "main", "origin.git"],
        );
        run_git(dir.path(), &["clone", "-q", "origin.git", "work"]);
        run_git(&work, &["checkout", "-q", "-b", "main"]);
        commit_file(&work, "base.txt", "base\n");
        run_git(&work, &["push", "-q", "-u", "origin", "main"]);
        run_git(&work, &["checkout", "-q", "-b", "feat"]);
        commit_file(&work, "feat.txt", "feat\n");
        run_git(&work, &["push", "-q", "-u", "origin", "feat"]);
        Remote {
            _dir: dir,
            origin,
            work,
        }
    }

    /// `main` on `origin` gains a commit adding the value, pushed from another clone, as a teammate's merge would.
    fn main_gains_the_value(remote: &Remote) {
        let other = remote.origin.parent().unwrap().join("other");
        run_git(
            remote.origin.parent().unwrap(),
            &["clone", "-q", "-b", "main", "origin.git", "other"],
        );
        commit_file(&other, "ecr.txt", &format!("image={VALUE}.dkr.ecr\n"));
        run_git(&other, &["push", "-q", "origin", "main"]);
        run_git(&remote.work, &["fetch", "-q", "origin"]);
    }

    #[tokio::test]
    async fn a_branch_rebased_onto_main_is_not_refused_for_main_s_lines() {
        let remote = remote_with_feat();
        main_gains_the_value(&remote);
        run_git(&remote.work, &["rebase", "-q", "origin/main"]);
        commit_file(&remote.work, "more.txt", "clean\n");
        let hits = scan(&remote.work, ScanKind::Push, &cleaner())
            .await
            .unwrap();
        assert_eq!(hits, Vec::new());
    }

    #[tokio::test]
    async fn a_new_branch_from_main_with_a_clean_commit_is_not_refused() {
        let remote = remote_with_feat();
        main_gains_the_value(&remote);
        run_git(
            &remote.work,
            &["checkout", "-q", "-b", "fresh", "--no-track", "origin/main"],
        );
        commit_file(&remote.work, "fresh.txt", "clean\n");
        let hits = scan(&remote.work, ScanKind::Push, &cleaner())
            .await
            .unwrap();
        assert_eq!(hits, Vec::new());
    }

    #[tokio::test]
    async fn a_pushed_commit_adding_the_value_is_refused_on_a_rebased_branch() {
        let remote = remote_with_feat();
        main_gains_the_value(&remote);
        run_git(&remote.work, &["rebase", "-q", "origin/main"]);
        commit_file(&remote.work, "leak.txt", &format!("one\nkey={VALUE}\n"));
        let hits = scan(&remote.work, ScanKind::Push, &cleaner())
            .await
            .unwrap();
        let at: Vec<(&str, u64)> = hits.iter().map(|h| (h.file.as_str(), h.line)).collect();
        assert_eq!(at, [("leak.txt", 2)]);
    }
}
