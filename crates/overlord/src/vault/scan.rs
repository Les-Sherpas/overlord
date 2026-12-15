//! The secret scan before a commit or push (spec section 7): every line the change adds, checked against the
//! [`Cleaner`] and against the base version of its file; a hit names `file:line`, never the value.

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

/// What a scan read: a change, or why there was none to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scanned {
    /// The change was read; its hits are every added line holding a value handed out.
    Change,
    /// Cleaning is off: no value was handed out, nothing is looked for.
    CleanerOff,
    /// `cwd` is no git checkout (missing, or no repository in it or above it): git itself refuses a commit or push
    /// there, so there is nothing committed to scan. A command line that runs `git init` before its `git commit`
    /// is checked before the repository exists.
    NoCheckout,
    /// A push from a checkout with no commit yet (`HEAD` unborn): it pushes nothing.
    NoCommit,
}

/// A scan's answer: what it read, and the hits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    pub scanned: Scanned,
    pub hits: Vec<Hit>,
}

impl Scan {
    fn nothing(scanned: Scanned) -> Scan {
        Scan {
            scanned,
            hits: Vec::new(),
        }
    }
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

/// [`added_hit_lines`] without the lines' text.
#[cfg(test)]
pub fn added_hits(patch: &str, cleaner: &Cleaner) -> Vec<Hit> {
    added_hit_lines(patch, cleaner)
        .into_iter()
        .map(|(hit, _)| hit)
        .collect()
}

/// Every added line of `patch` (a `git diff` or `git log -p`) that holds a form of a value `cleaner` holds, each with
/// the added line's text.
fn added_hit_lines<'p>(patch: &'p str, cleaner: &Cleaner) -> Vec<(Hit, &'p str)> {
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
                hits.push((
                    Hit {
                        file: file.clone(),
                        line,
                        what: WHAT.to_owned(),
                    },
                    added,
                ));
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

/// The sha `HEAD` points at in a `git ls-remote --symref <remote> HEAD` listing.
fn remote_head_sha(listing: &str) -> Option<&str> {
    listing
        .lines()
        .filter(|line| !line.starts_with("ref:"))
        .find_map(|line| line.strip_suffix("\tHEAD"))
        .map(str::trim)
        .filter(|sha| !sha.is_empty())
}

/// The commit a hit's file is compared with: the tip of `origin`'s default branch as the remote itself reports it
/// (`git ls-remote --symref origin HEAD`), for a commit and a push alike, and only when the checkout holds that
/// commit. Never a local ref: `origin/HEAD`, `origin/main` and `HEAD` are the session's to move. `None` (no `origin`,
/// the remote unreachable, its tip not fetched yet): every hit stands.
async fn base_rev(cwd: &Path) -> Result<Option<String>, Error> {
    let Some(listing) = git(cwd, &["ls-remote", "--symref", "origin", "HEAD"]).await? else {
        return Ok(None);
    };
    let Some(sha) = remote_head_sha(&listing) else {
        return Ok(None);
    };
    let verify = format!("{sha}^{{commit}}");
    Ok(git(cwd, &["rev-parse", "--verify", "--quiet", &verify])
        .await?
        .map(|sha| sha.trim().to_owned()))
}

/// Whether no git repository can hold `cwd`: neither `cwd` nor any directory above it holds a `.git`, or is a bare
/// repository (`HEAD` and `objects`). Read from the filesystem, so a checkout git fails to read is never taken for
/// none: a path that cannot be read is the error.
fn no_repository_holds(cwd: &Path) -> Result<bool, Error> {
    let exists = |path: std::path::PathBuf| {
        path.try_exists()
            .map_err(|e| Error::refused(format!("{}: {e}", path.display())))
    };
    for dir in cwd.ancestors() {
        if exists(dir.join(".git"))? || (exists(dir.join("HEAD"))? && exists(dir.join("objects"))?)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The hits of the change `kind` names in the checkout at `cwd`. An inactive cleaner scans nothing; so does a `cwd`
/// that is no checkout, and a push with no commit. A hit whose every matching form already occurs in the base version
/// of the same file (see [`base_rev`]) is no hit: that value is already where it is being copied to.
pub async fn scan(cwd: &Path, kind: ScanKind, cleaner: &Cleaner) -> Result<Scan, Error> {
    if !cleaner.active() {
        return Ok(Scan::nothing(Scanned::CleanerOff));
    }
    if !cwd.is_absolute() {
        return Err(Error::refused(format!(
            "cwd {}: an absolute directory, the checkout to scan",
            cwd.display()
        )));
    }
    if git(cwd, &["rev-parse", "--git-dir"]).await?.is_none() {
        if no_repository_holds(cwd)? {
            return Ok(Scan::nothing(Scanned::NoCheckout));
        }
        return Err(Error::refused(format!(
            "{} is a git checkout git cannot read",
            cwd.display()
        )));
    }
    if kind == ScanKind::Push
        && git(cwd, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
            .await?
            .is_none()
    {
        return Ok(Scan::nothing(Scanned::NoCommit));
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
            "git could not read the change at {}",
            cwd.display()
        ))
    })?;
    let lines = added_hit_lines(&patch, cleaner);
    if lines.is_empty() {
        return Ok(Scan::nothing(Scanned::Change));
    }
    let base = base_rev(cwd).await?;
    let mut base_files: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut hits = Vec::new();
    for (hit, text) in lines {
        if let Some(base) = &base {
            if !base_files.contains_key(&hit.file) {
                let spec = format!("{base}:{}", hit.file);
                let known = git(cwd, &["show", "--no-textconv", &spec])
                    .await?
                    .unwrap_or_default();
                base_files.insert(hit.file.clone(), known);
            }
            if base_files
                .get(&hit.file)
                .is_some_and(|known| !cleaner.hits_beyond(text, known))
            {
                continue;
            }
        }
        hits.push(hit);
    }
    Ok(Scan {
        scanned: Scanned::Change,
        hits,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use overlord_core::clean::Cleaner;

    use super::{Hit, ScanKind, Scanned, added_hits, scan};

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
        .unwrap()
        .hits;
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
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].file.as_str(), hits[0].line), ("x.txt", 2));
    }

    #[tokio::test]
    async fn a_directory_no_repository_holds_is_no_checkout_and_no_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("r");
        for cwd in [dir.path(), missing.as_path()] {
            for kind in [ScanKind::Commit, ScanKind::Push] {
                let answer = scan(cwd, kind, &cleaner()).await.unwrap();
                assert_eq!(
                    (answer.scanned, answer.hits),
                    (Scanned::NoCheckout, Vec::new()),
                    "{} {kind:?}",
                    cwd.display()
                );
            }
        }
    }

    #[tokio::test]
    async fn a_push_from_a_repository_with_no_commit_is_no_commit() {
        let dir = tempfile::tempdir().unwrap();
        run_git(dir.path(), &["init", "-q"]);
        let answer = scan(dir.path(), ScanKind::Push, &cleaner()).await.unwrap();
        assert_eq!(answer.scanned, Scanned::NoCommit);
    }

    #[tokio::test]
    async fn a_checkout_git_cannot_read_is_an_error_not_no_checkout() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        let error = scan(dir.path(), ScanKind::Commit, &cleaner())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("git cannot read"), "{error}");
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
            .unwrap()
            .hits;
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
            .unwrap()
            .hits;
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
            .unwrap()
            .hits;
        let at: Vec<(&str, u64)> = hits.iter().map(|h| (h.file.as_str(), h.line)).collect();
        assert_eq!(at, [("leak.txt", 2)]);
    }

    /// `main` holds `creds.yaml` with `owner: <VALUE>` and `other.yaml` with the value too; `work` is on a new branch
    /// `infra` from it.
    fn remote_with_creds_on_main() -> Remote {
        let remote = remote_with_feat();
        run_git(&remote.work, &["checkout", "-q", "main"]);
        commit_file(
            &remote.work,
            "creds.yaml",
            &format!("- name: a\n  owner: {VALUE}\n"),
        );
        commit_file(&remote.work, "other.yaml", &format!("owner: {VALUE}\n"));
        run_git(&remote.work, &["push", "-q", "origin", "main"]);
        run_git(&remote.work, &["checkout", "-q", "-b", "infra"]);
        remote
    }

    #[tokio::test]
    async fn a_value_already_in_the_base_version_of_the_same_file_is_not_refused() {
        let remote = remote_with_creds_on_main();
        commit_file(
            &remote.work,
            "creds.yaml",
            &format!("- name: a\n  owner: {VALUE}\n- name: b\n  owner: {VALUE}\n"),
        );
        let hits = scan(&remote.work, ScanKind::Push, &cleaner())
            .await
            .unwrap()
            .hits;
        assert_eq!(hits, Vec::new());
    }

    #[tokio::test]
    async fn a_value_missing_from_the_base_file_is_refused() {
        let remote = remote_with_creds_on_main();
        let other = cleaner();
        other.add("another-secret-value");
        commit_file(
            &remote.work,
            "creds.yaml",
            &format!("- name: a\n  owner: {VALUE}\n- name: b\n  token: another-secret-value\n"),
        );
        let hits = scan(&remote.work, ScanKind::Push, &other)
            .await
            .unwrap()
            .hits;
        let at: Vec<(&str, u64)> = hits.iter().map(|h| (h.file.as_str(), h.line)).collect();
        assert_eq!(at, [("creds.yaml", 4)]);
    }

    #[tokio::test]
    async fn a_value_present_only_in_another_base_file_is_refused() {
        let remote = remote_with_creds_on_main();
        commit_file(&remote.work, "new.yaml", &format!("owner: {VALUE}\n"));
        let hits = scan(&remote.work, ScanKind::Push, &cleaner())
            .await
            .unwrap()
            .hits;
        let at: Vec<(&str, u64)> = hits.iter().map(|h| (h.file.as_str(), h.line)).collect();
        assert_eq!(at, [("new.yaml", 1)]);
    }

    #[tokio::test]
    async fn a_value_present_only_in_a_session_pushed_branch_is_refused_whatever_local_refs_say() {
        let remote = remote_with_feat();
        commit_file(&remote.work, "creds.yaml", &format!("owner: {VALUE}\n"));
        run_git(&remote.work, &["push", "-q", "origin", "feat"]);
        run_git(&remote.work, &["remote", "set-head", "origin", "feat"]);
        run_git(
            &remote.work,
            &["update-ref", "refs/remotes/origin/main", "origin/feat"],
        );
        run_git(
            &remote.work,
            &["checkout", "-q", "-b", "infra", "--no-track", "main"],
        );
        commit_file(
            &remote.work,
            "creds.yaml",
            &format!("owner: {VALUE}\nowner: {VALUE}\n"),
        );
        let hits = scan(&remote.work, ScanKind::Push, &cleaner())
            .await
            .unwrap()
            .hits;
        let at: Vec<(&str, u64)> = hits.iter().map(|h| (h.file.as_str(), h.line)).collect();
        assert_eq!(at, [("creds.yaml", 1), ("creds.yaml", 2)]);
    }

    #[test]
    fn the_remote_head_sha_is_read_off_the_symref_listing() {
        assert_eq!(
            super::remote_head_sha("ref: refs/heads/main\tHEAD\nabc123\tHEAD\n"),
            Some("abc123")
        );
        assert_eq!(super::remote_head_sha(""), None);
    }

    #[tokio::test]
    async fn a_staged_value_already_in_the_default_branch_file_passes_a_commit_scan() {
        let remote = remote_with_creds_on_main();
        std::fs::write(
            remote.work.join("creds.yaml"),
            format!("- name: a\n  owner: {VALUE}\n- name: c\n  owner: {VALUE}\n"),
        )
        .unwrap();
        run_git(&remote.work, &["add", "creds.yaml"]);
        let hits = scan(&remote.work, ScanKind::Commit, &cleaner())
            .await
            .unwrap()
            .hits;
        assert_eq!(hits, Vec::new());
    }
}
