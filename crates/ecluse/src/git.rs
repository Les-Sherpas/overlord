//! One working clone per repository (`mirrors/<owner>/<name>` in the state dir), where candidates are built and from
//! where they are pushed. Every call runs `git` as a child process.
//!
//! A candidate is the squash of a pull request's head onto the commit before it in the queue, built with a 3-way merge
//! that does no rename detection (`git merge-resolve`, the program behind `git merge -s resolve`), not with merge-ort
//! (`git merge-tree`): GitHub's squash merge agreed with `-s resolve` on all 60 pull requests of the Phase 0 spike
//! (trees and refusals) and with merge-ort on 51, the 9 others all renames (docs/ecluse/phase-0.md). It needs a
//! worktree, hence a clone and not a bare mirror; its index and files are reset before and after each build.
//!
//! The merge base is GitHub's, `git merge-base --all <base tip> <head>`, never the one the commit before it would give:
//! that commit can be a candidate (écluse's own commits, parented on the tip they were built on), and a head rebased
//! onto the squash GitHub made of that candidate shares no history with it past the old tip. `git merge` would then
//! replay the landed pull request's own changes as the head's, and refuse a head that appends to a file's tail after
//! them (overlord#251). Rooted on the base tip, a chain of candidates gives the same merge base as the tip, so this only
//! changes the build when the window's root is the candidate of the last landing.
//!
//! Authentication: an installation token, handed to git as an `Authorization` header through `GIT_CONFIG_*`
//! environment variables, so it is in no argument (`ps`) and in no file.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use tokio::process::Command;

/// Who a candidate commit is by. Candidates never reach the base: GitHub's merge writes its own commit.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "écluse"),
    ("GIT_AUTHOR_EMAIL", "ecluse@les-sherpas.invalid"),
    ("GIT_COMMITTER_NAME", "écluse"),
    ("GIT_COMMITTER_EMAIL", "ecluse@les-sherpas.invalid"),
];

/// What building a candidate gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Squash {
    Commit {
        sha: String,
        tree: String,
    },
    /// The pull request does not merge onto the commit: the paths git left unmerged, never empty.
    Conflict(Vec<String>),
    /// The head shares no history with the base tip: GitHub refuses it too.
    NoCommonHistory,
}

/// The clone of one repository.
#[derive(Debug, Clone)]
pub struct Mirror {
    dir: PathBuf,
    url: String,
}

impl Mirror {
    /// The clone at `dir`, its remote `url`; created on first use by [`Mirror::ensure`].
    pub fn new(dir: PathBuf, url: String) -> Mirror {
        Mirror { dir, url }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Create the clone if it is not there, and point `origin` at the configured URL.
    pub async fn ensure(&self) -> Result<(), Error> {
        if self.dir.join(".git").is_dir() {
            self.git(&["remote", "set-url", "origin", &self.url], None)
                .await?;
        } else {
            std::fs::create_dir_all(&self.dir).map_err(|e| Error::io(&self.dir, &e))?;
            self.git(&["init", "--quiet"], None).await?;
            self.git(&["remote", "add", "origin", &self.url], None)
                .await?;
        }
        Ok(())
    }

    /// Fetch the base into `refs/remotes/origin/<base>` and each pull request's head into `refs/ecluse/pr/<n>`.
    pub async fn fetch(&self, token: Option<&str>, base: &str, prs: &[u64]) -> Result<(), Error> {
        let mut specs = vec![format!("+refs/heads/{base}:refs/remotes/origin/{base}")];
        specs.extend(
            prs.iter()
                .map(|n| format!("+refs/pull/{n}/head:refs/ecluse/pr/{n}")),
        );
        let mut args = vec!["fetch", "--quiet", "--no-tags", "origin"];
        args.extend(specs.iter().map(String::as_str));
        self.git(&args, token).await.map(drop)
    }

    /// The commit `rev` names.
    pub async fn rev(&self, rev: &str) -> Result<String, Error> {
        let spec = format!("{rev}^{{commit}}");
        self.git(&["rev-parse", "--verify", "--quiet", &spec], None)
            .await
    }

    /// The tree of commit `rev`.
    pub async fn tree(&self, rev: &str) -> Result<String, Error> {
        let spec = format!("{rev}^{{tree}}");
        self.git(&["rev-parse", "--verify", "--quiet", &spec], None)
            .await
    }

    /// The first parent of commit `rev`.
    pub async fn parent(&self, rev: &str) -> Result<String, Error> {
        self.rev(&format!("{rev}^1")).await
    }

    /// The commit squashing `head` onto `onto`, `onto` its one parent, `message` its message; or the conflict.
    /// `base_tip` is the base branch's tip, which GitHub will squash `head` onto: the merge base comes from it.
    /// A merge that fails without leaving an unmerged path (a missing object, a broken clone) is no conflict: it is an
    /// error carrying git's own message.
    pub async fn squash(
        &self,
        onto: &str,
        head: &str,
        base_tip: &str,
        message: &str,
    ) -> Result<Squash, Error> {
        self.reset(onto).await?;
        let bases = self
            .run(&["merge-base", "--all", base_tip, head], None)
            .await?;
        if !bases.ok && !bases.stderr.trim().is_empty() {
            return Err(Error::refused(format!(
                "git merge-base {base_tip} {head} in {}: {}",
                self.dir.display(),
                bases.stderr.trim()
            )));
        }
        if bases.stdout.trim().is_empty() {
            return Ok(Squash::NoCommonHistory);
        }
        let mut args = vec!["merge-resolve"];
        args.extend(bases.stdout.split_whitespace());
        args.extend(["--", "HEAD", head]);
        let merged = self.run(&args, None).await?;
        if !merged.ok {
            let conflicts: Vec<String> = self
                .run(&["diff", "--name-only", "--diff-filter=U"], None)
                .await?
                .stdout
                .lines()
                .map(str::to_owned)
                .collect();
            self.reset(onto).await?;
            if conflicts.is_empty() {
                return Err(Error::refused(format!(
                    "git merge-resolve {head} onto {onto} in {} failed without a conflict: {}",
                    self.dir.display(),
                    merged.stderr.trim()
                )));
            }
            return Ok(Squash::Conflict(conflicts));
        }
        let tree = self.git(&["write-tree"], None).await?;
        let sha = self
            .git(&["commit-tree", &tree, "-p", onto, "-m", message], None)
            .await?;
        self.reset(onto).await?;
        Ok(Squash::Commit { sha, tree })
    }

    /// Make sure commit `sha` is in the clone: fetched by its name when the refs fetched so far do not reach it (GitHub
    /// can list a pull request's new head before `refs/pull/<n>/head` points at it).
    pub async fn ensure_commit(&self, token: Option<&str>, sha: &str) -> Result<(), Error> {
        let spec = format!("{sha}^{{commit}}");
        if self.run(&["cat-file", "-e", &spec], None).await?.ok {
            return Ok(());
        }
        self.git(&["fetch", "--quiet", "--no-tags", "origin", sha], token)
            .await
            .map(drop)
    }

    /// Put the worktree, index and `HEAD` on `rev`, nothing else in them.
    async fn reset(&self, rev: &str) -> Result<(), Error> {
        // A merge left half done by a crash: `reset --hard` below clears its state too.
        self.run(&["merge", "--abort"], None).await?;
        self.git(&["checkout", "--quiet", "--force", "--detach", rev], None)
            .await?;
        self.git(&["reset", "--quiet", "--hard", rev], None).await?;
        self.git(&["clean", "--quiet", "-fdx"], None)
            .await
            .map(drop)
    }

    /// Point remote branch `branch` at `sha`, whatever it held.
    pub async fn push(&self, token: Option<&str>, sha: &str, branch: &str) -> Result<(), Error> {
        let spec = format!("+{sha}:refs/heads/{branch}");
        self.git(&["push", "--quiet", "origin", &spec], token)
            .await
            .map(drop)
    }

    /// Delete remote branch `branch`; one already gone is no error.
    pub async fn delete(&self, token: Option<&str>, branch: &str) -> Result<(), Error> {
        let spec = format!(":refs/heads/{branch}");
        let out = self
            .run(&["push", "--quiet", "origin", &spec], token)
            .await?;
        if out.ok || out.stderr.contains("remote ref does not exist") {
            Ok(())
        } else {
            Err(Error::refused(format!(
                "git push origin --delete {branch}: {}",
                out.stderr.trim()
            )))
        }
    }

    async fn git(&self, args: &[&str], token: Option<&str>) -> Result<String, Error> {
        let out = self.run(args, token).await?;
        if out.ok {
            Ok(out.stdout.trim().to_owned())
        } else {
            Err(Error::refused(format!(
                "git {} in {}: {}",
                args.first().copied().unwrap_or_default(),
                self.dir.display(),
                out.stderr.trim()
            )))
        }
    }

    async fn run(&self, args: &[&str], token: Option<&str>) -> Result<Ran, Error> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.dir).args(args);
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .envs(IDENTITY);
        if let Some(token) = token {
            let basic = STANDARD.encode(format!("x-access-token:{token}"));
            cmd.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                .env(
                    "GIT_CONFIG_VALUE_0",
                    format!("Authorization: Basic {basic}"),
                );
        }
        cmd.kill_on_drop(true);
        let out = cmd
            .output()
            .await
            .map_err(|e| Error::internal(format!("running git: {e}")))?;
        Ok(Ran {
            ok: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

#[cfg(test)]
pub(crate) mod testing {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    //! A local "GitHub": a bare repository with `refs/heads/*` and `refs/pull/<n>/head`, written through a scratch
    //! clone.

    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub fn git(dir: &Path, args: &[&str]) -> String {
        let out = git_output(dir, args);
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// `git args` in `dir`, whatever its exit status.
    pub fn git_output(dir: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .envs(super::IDENTITY)
            .output()
            .unwrap()
    }

    /// The remote and a scratch clone to make commits in.
    #[derive(Debug)]
    pub struct Remote {
        pub bare: PathBuf,
        pub work: PathBuf,
    }

    impl Remote {
        /// A remote whose `main` holds `files`.
        pub fn new(root: &Path, files: &[(&str, &str)]) -> Remote {
            let bare = root.join("remote.git");
            let work = root.join("scratch");
            std::fs::create_dir_all(&bare).unwrap();
            git(
                &bare,
                &["init", "--quiet", "--bare", "--initial-branch=main"],
            );
            std::fs::create_dir_all(&work).unwrap();
            git(&work, &["init", "--quiet", "--initial-branch=main"]);
            git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
            let r = Remote { bare, work };
            r.commit_on("main", None, files, "M0");
            r
        }

        /// Commit `files` (an empty content deletes the file) on top of `from` (default: branch `branch`'s tip), and
        /// point remote `branch` at it.
        pub fn commit_on(
            &self,
            branch: &str,
            from: Option<&str>,
            files: &[(&str, &str)],
            msg: &str,
        ) -> String {
            let start = from.map_or_else(|| self.tip(branch), |f| Some(f.to_owned()));
            match start {
                Some(s) => git(
                    &self.work,
                    &["checkout", "--quiet", "--force", "--detach", &s],
                ),
                None => git(
                    &self.work,
                    &["checkout", "--quiet", "--orphan", "tmp-orphan"],
                ),
            };
            for (path, content) in files {
                let p = self.work.join(path);
                if content.is_empty() {
                    let _ = std::fs::remove_file(&p);
                } else {
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(&p, content).unwrap();
                }
            }
            git(&self.work, &["add", "-A"]);
            git(
                &self.work,
                &["commit", "--quiet", "--allow-empty", "-m", msg],
            );
            let sha = git(&self.work, &["rev-parse", "HEAD"]);
            git(
                &self.work,
                &[
                    "push",
                    "--quiet",
                    "--force",
                    "origin",
                    &format!("{sha}:refs/heads/{branch}"),
                ],
            );
            sha
        }

        /// Open pull request `n`: branch `pr<n>` from `main`'s tip with `files`, also as `refs/pull/<n>/head`.
        pub fn pull(&self, n: u64, files: &[(&str, &str)]) -> String {
            let head = self.commit_on(
                &format!("pr{n}"),
                self.tip("main").as_deref(),
                files,
                &format!("pr {n}"),
            );
            self.set_pull_head(n, &head);
            head
        }

        pub fn set_pull_head(&self, n: u64, head: &str) {
            git(
                &self.bare,
                &["update-ref", &format!("refs/pull/{n}/head"), head],
            );
        }

        pub fn tip(&self, branch: &str) -> Option<String> {
            let out = Command::new("git")
                .arg("-C")
                .arg(&self.bare)
                .args([
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{branch}"),
                ])
                .output()
                .unwrap();
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        }

        pub fn tree(&self, rev: &str) -> String {
            git(&self.bare, &["rev-parse", &format!("{rev}^{{tree}}")])
        }

        pub fn file(&self, rev: &str, path: &str) -> Option<String> {
            let out = Command::new("git")
                .arg("-C")
                .arg(&self.bare)
                .args(["show", &format!("{rev}:{path}")])
                .output()
                .unwrap();
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
    use super::testing::Remote;
    use super::*;

    async fn mirror(root: &Path, r: &Remote) -> Mirror {
        let m = Mirror::new(root.join("mirror"), r.bare.to_str().unwrap().to_owned());
        m.ensure().await.unwrap();
        m
    }

    #[tokio::test]
    async fn a_candidate_squashes_the_pull_request_onto_the_commit_before_it() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Remote::new(tmp.path(), &[("a.txt", "1\n"), ("b.txt", "1\n")]);
        let h1 = r.pull(1, &[("a.txt", "2\n")]);
        let h2 = r.pull(2, &[("b.txt", "2\n")]);
        let m = mirror(tmp.path(), &r).await;
        m.fetch(None, "main", &[1, 2]).await.unwrap();
        let tip = m.rev("origin/main").await.unwrap();
        assert_eq!(m.rev("refs/ecluse/pr/1").await.unwrap(), h1);
        let Squash::Commit { sha: c1, tree: t1 } = m.squash(&tip, &h1, &tip, "one").await.unwrap()
        else {
            panic!("pr 1 merges")
        };
        assert_eq!(
            m.parent(&c1).await.unwrap(),
            tip,
            "a squash has the commit before it as its one parent"
        );
        assert_eq!(m.tree(&c1).await.unwrap(), t1);
        let Squash::Commit { sha: c2, .. } = m.squash(&c1, &h2, &tip, "two").await.unwrap() else {
            panic!("pr 2 merges onto pr 1")
        };
        m.push(None, &c2, "mq/main/2").await.unwrap();
        assert_eq!(
            r.file("mq/main/2", "a.txt").as_deref(),
            Some("2\n"),
            "the candidate is cumulative"
        );
        assert_eq!(r.file("mq/main/2", "b.txt").as_deref(), Some("2\n"));
        m.delete(None, "mq/main/2").await.unwrap();
        m.delete(None, "mq/main/2").await.unwrap();
        assert_eq!(r.tip("mq/main/2"), None);
    }

    #[tokio::test]
    async fn a_conflict_names_its_paths_and_leaves_the_clone_clean() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Remote::new(tmp.path(), &[("a.txt", "1\n")]);
        let h1 = r.pull(1, &[("a.txt", "from one\n")]);
        let h2 = r.pull(2, &[("a.txt", "from two\n")]);
        let m = mirror(tmp.path(), &r).await;
        m.fetch(None, "main", &[1, 2]).await.unwrap();
        let tip = m.rev("origin/main").await.unwrap();
        let Squash::Commit { sha: c1, .. } = m.squash(&tip, &h1, &tip, "one").await.unwrap() else {
            panic!()
        };
        assert_eq!(
            m.squash(&c1, &h2, &tip, "two").await.unwrap(),
            Squash::Conflict(vec!["a.txt".to_owned()])
        );
        assert!(matches!(
            m.squash(&tip, &h2, &tip, "two alone").await.unwrap(),
            Squash::Commit { .. }
        ));
    }

    #[tokio::test]
    async fn a_head_missing_from_the_clone_is_an_error_not_a_conflict_until_fetched_by_sha() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Remote::new(tmp.path(), &[("a.txt", "1\n")]);
        let h = r.pull(1, &[("a.txt", "2\n")]);
        let m = mirror(tmp.path(), &r).await;
        m.fetch(None, "main", &[]).await.unwrap();
        let tip = m.rev("origin/main").await.unwrap();
        let err = m.squash(&tip, &h, &tip, "x").await.unwrap_err();
        assert!(
            err.message().contains(&h),
            "the error names the missing head: {}",
            err.message()
        );
        m.ensure_commit(None, &h).await.unwrap();
        assert!(matches!(
            m.squash(&tip, &h, &tip, "x").await.unwrap(),
            Squash::Commit { .. }
        ));
    }

    #[tokio::test]
    async fn an_edit_of_a_file_the_base_renamed_conflicts_as_github_refuses_it() {
        // Spike PR #6: merge-ort carries the edit through the rename; GitHub refused the merge (405) and so does a
        // rename-blind merge, so the queue never tests a tree GitHub will not land.
        let tmp = tempfile::tempdir().unwrap();
        let body = "line\n".repeat(30);
        let r = Remote::new(tmp.path(), &[("old.txt", &body)]);
        let edited = format!("{body}edit\n");
        let h = r.pull(1, &[("old.txt", &edited)]);
        r.commit_on(
            "main",
            None,
            &[("old.txt", ""), ("new.txt", &body)],
            "rename old.txt to new.txt",
        );
        let m = mirror(tmp.path(), &r).await;
        m.fetch(None, "main", &[1]).await.unwrap();
        let tip = m.rev("origin/main").await.unwrap();
        assert_eq!(
            m.squash(&tip, &h, &tip, "x").await.unwrap(),
            Squash::Conflict(vec!["old.txt".to_owned()])
        );
    }
}
