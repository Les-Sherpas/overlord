//! The footprint analysis's git reads: the main checkout's root (`repoRootOf`), the base ref,
//! the listing, and the blobs.

use std::path::Path;

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::json::js_trim;

use super::scan::{File, parse_batch, parse_listing};

/// The root of the main checkout `cwd` belongs to, shared by every worktree of it: the common git dir's parent, or the
/// common dir itself for a bare repository. `None` when `cwd` is no checkout. Synchronous: the process pass that asks
/// is.
pub fn repo_root_of(exec: &dyn Exec, cwd: &str) -> Option<String> {
    let ran = exec.run(&Call::new([
        "git",
        "-C",
        cwd,
        "rev-parse",
        "--git-common-dir",
    ]));
    if ran.code != 0 || ran.timed_out || ran.aborted {
        return None;
    }
    let out = js_trim(&ran.out);
    if out.is_empty() {
        return None;
    }
    let common = std::fs::canonicalize(Path::new(cwd).join(out)).ok()?;
    let common = common.to_string_lossy().into_owned();
    Some(match common.strip_suffix("/.git") {
        Some(root) => root.to_owned(),
        None => common,
    })
}

/// The ref the analysis reads: the remote's default branch as fetched, else the checkout's HEAD.
pub async fn base_ref(exec: &dyn Exec, repo: &str) -> &'static str {
    let ran = exec
        .run_async(&Call::new([
            "git",
            "-C",
            repo,
            "rev-parse",
            "--verify",
            "--quiet",
            "refs/remotes/origin/HEAD",
        ]))
        .await;
    if ran.code == 0 && !ran.timed_out && !ran.aborted {
        "refs/remotes/origin/HEAD"
    } else {
        "HEAD"
    }
}

/// What a failed git call says: its stderr, else its exit code.
fn why(ran: &overlord_core::exec::Ran) -> String {
    let err = js_trim(&ran.err);
    if err.is_empty() {
        format!("exit {}", ran.code)
    } else {
        err.to_owned()
    }
}

/// The command-defining files at `base`, with how many the listing dropped. A ref that does not resolve is refused
/// rather than listing nothing.
pub async fn list_files(
    exec: &dyn Exec,
    repo: &str,
    base: &str,
) -> Result<(Vec<File>, usize), Error> {
    let tree = exec
        .run_async(&Call::new([
            "git",
            "-C",
            repo,
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{base}^{{tree}}"),
        ]))
        .await;
    if tree.code != 0 || tree.timed_out || tree.aborted {
        return Err(Error::refused(format!(
            "{base} does not name a tree in {repo}"
        )));
    }
    let ls = exec
        .run_async(&Call::new([
            "git",
            "-C",
            repo,
            "-c",
            "core.quotepath=off",
            "ls-tree",
            "-r",
            "-l",
            "--full-tree",
            base,
        ]))
        .await;
    if ls.code != 0 || ls.timed_out || ls.aborted {
        return Err(Error::refused(format!(
            "git ls-tree in {repo}: {}",
            why(&ls)
        )));
    }
    Ok(parse_listing(&ls.out))
}

/// `files`' blobs, oid → text, read in one `git cat-file --batch` as bytes (sizes in its headers are bytes, which a
/// text capture would not keep).
pub async fn read_blobs(
    exec: &dyn Exec,
    repo: &str,
    files: &[File],
) -> Result<std::collections::HashMap<String, String>, Error> {
    if files.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let mut stdin: String = files
        .iter()
        .map(|f| f.blob.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    stdin.push('\n');
    let ran = exec
        .run_async(
            &Call::new(["git", "-C", repo, "cat-file", "--batch"])
                .stdin(stdin)
                .raw_out(),
        )
        .await;
    if ran.timed_out {
        return Err(Error::refused(format!("git cat-file in {repo}: timed out")));
    }
    if ran.code != 0 {
        return Err(Error::refused(format!(
            "git cat-file in {repo}: {}",
            why(&ran)
        )));
    }
    Ok(parse_batch(&ran.raw))
}

#[cfg(test)]
mod tests {
    //! `read_blobs` over a scripted git.
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_core::exec::{FakeExec, Ran};

    use super::{File, read_blobs};

    fn blob(oid: &str) -> File {
        File {
            path: format!("{oid}/justfile"),
            blob: oid.to_owned(),
            size: 0,
        }
    }

    #[tokio::test]
    async fn read_blobs_asks_one_batch_for_the_oids_and_reads_its_bytes() {
        let batch = "aa blob 4\nab\u{e9}\nbb missing\n".as_bytes().to_vec();
        let fake = FakeExec::new().on("cat-file --batch", Ran::default().with_raw(batch));
        let got = read_blobs(&fake, "/r", &[blob("aa"), blob("bb")])
            .await
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got.get("aa").map(String::as_str), Some("ab\u{e9}"));
        let calls = fake.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].argv, ["git", "-C", "/r", "cat-file", "--batch"]);
        assert_eq!(calls[0].stdin.as_deref(), Some(b"aa\nbb\n".as_slice()));
        assert!(calls[0].raw_out);
    }

    #[tokio::test]
    async fn read_blobs_refuses_a_failed_or_timed_out_git() {
        let failed = FakeExec::new().otherwise(Ran::code(128).with_err(" fatal: not a repo\n"));
        let e = read_blobs(&failed, "/r", &[blob("aa")]).await.unwrap_err();
        assert_eq!(e.message(), "git cat-file in /r: fatal: not a repo");
        let silent = FakeExec::new().otherwise(Ran::code(9));
        let e = read_blobs(&silent, "/r", &[blob("aa")]).await.unwrap_err();
        assert_eq!(e.message(), "git cat-file in /r: exit 9");
        let slow = FakeExec::new().otherwise(Ran {
            timed_out: true,
            ..Ran::default()
        });
        let e = read_blobs(&slow, "/r", &[blob("aa")]).await.unwrap_err();
        assert_eq!(e.message(), "git cat-file in /r: timed out");
    }
}
