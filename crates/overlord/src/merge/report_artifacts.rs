//! A merged report files itself as an artifact. When a pull request lands that adds or changes a report-like document,
//! overlordd copies the document and its sibling asset folder (`<name>/` beside `<name>.md`) out of the merge commit into
//! the state dir's `docs/<repo>/<path>/`, and files it ([`crate::lavish::store::file_document`]) as a `report` artifact
//! of overlordd's (no session), under the merged slot's ticket, with its first heading as title and the pull request as
//! `owner/repo#n`. The copy keeps its path across merges, so a re-merge refreshes the same artifact. The artifact is the
//! record: the main session is not told (overlordd logs what it filed).
//!
//! The hook is the slots pass's merged settle (`merge::pass`): it reads the PR's changed files and merge commit, so
//! a PR merged under a call or outside one files its reports alike. Best effort: a failed read or write is logged and
//! costs that one report, never the settle.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_db::Db;

use crate::github_app::daemon::GhAuth;
use crate::lavish::store::{ArtifactKind, NewDocument, file_document};

/// Directories whose markdown files are reports: the files directly in them, never in a subfolder (that is an asset
/// folder).
const REPORT_DIRS: [&str; 3] = ["docs/research/", "docs/reports/", "docs/plans/"];

/// Plans carry their hardening notes beside them; those are working notes, not the document to read.
const NOT_REPORTS: [&str; 3] = [".harden.md", ".hardening.md", "README.md"];

/// The changed `files` that are reports: `docs/research/*.md`, `docs/reports/*.md` and `docs/plans/*.md` except a
/// plan's `*.harden.md` / `*.hardening.md` notes. A path outside `[A-Za-z0-9._/-]` is left out: it goes into an API URL.
#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "the repo's reports are `.md`; a `.MD` is not one"
)]
pub fn report_docs(files: &[String]) -> Vec<String> {
    files
        .iter()
        .filter(|f| {
            REPORT_DIRS.iter().any(|dir| {
                f.strip_prefix(dir)
                    .is_some_and(|rest| !rest.contains('/') && rest.ends_with(".md"))
            }) && !NOT_REPORTS.iter().any(|n| f.ends_with(n))
                && url_safe(f)
        })
        .cloned()
        .collect()
}

fn url_safe(path: &str) -> bool {
    !path.split('/').any(|p| p.is_empty() || p.starts_with('.'))
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
}

/// The document's title: its first level-one heading, else its file name without extension.
pub fn title_of<'a>(text: &'a str, stem: &'a str) -> &'a str {
    text.lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(stem)
}

fn stem_of(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

/// What filing a report reads and writes with: the db, `gh` through `exec`, and the state dir's `docs/` it copies into.
#[derive(Clone, Copy)]
pub struct ReportDeps<'a> {
    pub db: &'a Mutex<Db>,
    pub exec: &'a Arc<dyn Exec>,
    pub docs_root: &'a Path,
}

impl std::fmt::Debug for ReportDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReportDeps")
            .field("docs_root", &self.docs_root)
            .finish_non_exhaustive()
    }
}

/// `gh api` as `account`, its stdout.
async fn gh_api(
    deps: ReportDeps<'_>,
    env: &[(String, String)],
    endpoint: &str,
    jq: &str,
) -> Result<String, Error> {
    let mut call = Call::new(["gh", "api", endpoint, "--jq", jq]);
    for (k, v) in env {
        call = call.env_add(k, v.clone());
    }
    let exec = Arc::clone(deps.exec);
    let ran = tokio::task::spawn_blocking(move || exec.run(&call))
        .await
        .map_err(Error::internal)?;
    if ran.code != 0 {
        return Err(Error::internal(format!(
            "gh api {endpoint}: {}",
            ran.err.trim()
        )));
    }
    Ok(ran.out)
}

/// The content of the blob `blob_sha` (`path` in `repo`, for the error): the git blobs API, which serves files up to
/// 100 MB, where the contents API stops at 1 MB.
async fn blob(
    deps: ReportDeps<'_>,
    env: &[(String, String)],
    repo: &str,
    path: &str,
    blob_sha: &str,
) -> Result<Vec<u8>, Error> {
    let body = gh_api(
        deps,
        env,
        &format!("repos/{repo}/git/blobs/{blob_sha}"),
        ".content",
    )
    .await?;
    let packed: String = body.split_whitespace().collect();
    STANDARD
        .decode(packed)
        .map_err(|e| Error::internal(format!("{repo}:{path}: content is not base64: {e}")))
}

/// Every file of the tree at `sha` as (path, blob sha). Refused when GitHub cut the listing short: a document filed
/// from it would miss assets without saying so.
async fn tree_blobs(
    deps: ReportDeps<'_>,
    env: &[(String, String)],
    repo: &str,
    sha: &str,
) -> Result<Vec<(String, String)>, Error> {
    let out = gh_api(
        deps,
        env,
        &format!("repos/{repo}/git/trees/{sha}?recursive=1"),
        r#"(.truncated | tostring), (.tree[] | select(.type == "blob") | "\(.sha) \(.path)")"#,
    )
    .await?;
    let mut lines = out.lines().map(str::trim);
    if lines.next() != Some("false") {
        return Err(Error::internal(format!(
            "{repo}: the file tree at {sha} is too large to list whole"
        )));
    }
    Ok(lines
        .filter_map(|line| line.split_once(' '))
        .map(|(blob_sha, path)| (path.to_owned(), blob_sha.to_owned()))
        .collect())
}

/// The merged pull request whose reports are filed: `repo#pr` (merge commit `sha`) of workspace `key`, merged by the
/// slot of ticket `slug` when one is known.
#[derive(Debug, Clone, Copy)]
pub struct Merged<'a> {
    pub key: &'a str,
    pub slug: Option<&'a str>,
    pub repo: &'a str,
    pub pr: i64,
    pub sha: &'a str,
}

/// File every report among `files`, the changed files of the merged pull request.
pub async fn file_reports(
    deps: ReportDeps<'_>,
    merged: Merged<'_>,
    files: &[String],
    auth: &GhAuth,
    now: f64,
) {
    let Merged { repo, pr, .. } = merged;
    for doc in report_docs(files) {
        if let Err(e) = file_one(deps, auth.env(), merged, &doc, now).await {
            tracing::info!("report artifacts: {repo}#{pr} {doc}: {}", e.message());
        }
    }
}

async fn file_one(
    deps: ReportDeps<'_>,
    env: &[(String, String)],
    merged: Merged<'_>,
    doc: &str,
    now: f64,
) -> Result<(), Error> {
    let Merged {
        key,
        slug,
        repo,
        pr,
        sha,
    } = merged;
    let stem = stem_of(doc);
    if !url_safe(repo) {
        return Err(Error::internal(format!("{repo} is not a repository name")));
    }
    let files = tree_blobs(deps, env, repo, sha).await?;
    let Some((_, doc_sha)) = files.iter().find(|(path, _)| path == doc) else {
        return Err(Error::internal(format!(
            "{repo}: {doc} is not in the tree at {sha}"
        )));
    };
    let text = blob(deps, env, repo, doc, doc_sha).await?;
    let assets_dir = format!("{}/", doc.strip_suffix(".md").unwrap_or(doc));
    let mut assets = Vec::new();
    for (path, asset_sha) in &files {
        if path.starts_with(&assets_dir)
            && path.len() > assets_dir.len()
            && !path.contains("..")
            && url_safe(path)
        {
            let bytes = blob(deps, env, repo, path, asset_sha).await?;
            assets.push((path[assets_dir.len()..].to_owned(), bytes));
        }
    }

    let folder = format!("{repo}/{}", doc.strip_suffix(".md").unwrap_or(doc));
    let md = place(deps.docs_root, &folder, stem, &text, &assets)?;
    let text = String::from_utf8_lossy(&text);
    let pr_ref = format!("{repo}#{pr}");
    let (artifact, _) = {
        let guard = deps.db.lock().unwrap_or_else(PoisonError::into_inner);
        file_document(
            &guard,
            key,
            &NewDocument {
                kind: ArtifactKind::Report,
                session: None,
                slug,
                files: std::slice::from_ref(&md),
                title: title_of(&text, stem),
                pr: Some(&pr_ref),
            },
            now,
        )?
    };
    tracing::info!(
        "report artifacts {key}: filed `{doc}` from {pr_ref} as {} \"{}\" (the main session is not told)",
        artifact.id,
        artifact.title
    );
    Ok(())
}

/// `docs_root/<folder>/<stem>.md` and its assets under `docs_root/<folder>/<stem>/`, written beside and swapped in so
/// a reader never sees a half-written folder; the folder names the repository and the document's path, so two reports
/// of one file name never share one. The folder it replaces is set aside first and put back when the swap fails.
/// Returns the document's canonical path.
fn place(
    docs_root: &Path,
    folder: &str,
    stem: &str,
    text: &[u8],
    assets: &[(String, Vec<u8>)],
) -> Result<PathBuf, Error> {
    let target = docs_root.join(folder);
    let fail =
        |e: std::io::Error| Error::internal(format!("report artifacts: {}: {e}", target.display()));
    let parent = target.parent().unwrap_or(docs_root);
    let stage = parent.join(format!(".{stem}.staging"));
    let old = parent.join(format!(".{stem}.old"));
    fs::create_dir_all(parent).map_err(fail)?;
    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir_all(&old);
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(stage.join(stem))?;
        fs::write(stage.join(format!("{stem}.md")), text)?;
        for (rel, bytes) in assets {
            let dest = stage.join(stem).join(rel);
            if let Some(dir) = dest.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(dest, bytes)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = fs::remove_dir_all(&stage);
        return Err(fail(e));
    }
    let replaced = target.exists();
    let swap = || -> std::io::Result<()> {
        if replaced {
            fs::rename(&target, &old)?;
        }
        fs::rename(&stage, &target)
    };
    if let Err(e) = swap() {
        let _ = fs::remove_dir_all(&stage);
        if replaced && !target.exists() {
            let _ = fs::rename(&old, &target);
        }
        return Err(fail(e));
    }
    let _ = fs::remove_dir_all(&old);
    fs::canonicalize(target.join(format!("{stem}.md"))).map_err(fail)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::lavish::store::{Artifact, list};

    fn names(files: &[&str]) -> Vec<String> {
        report_docs(&files.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn only_documents_directly_in_a_report_directory_are_reports() {
        assert_eq!(
            names(&[
                "docs/research/chat-readability.md",
                "docs/research/chat-readability/fig 1.png",
                "docs/research/chat-readability/notes.md",
                "docs/reports/q4.md",
                "docs/plans/2026-11-26-x.md",
                "docs/plans/2026-11-26-x.harden.md",
                "docs/plans/2026-11-26-x.hardening.md",
                "docs/research/README.md",
                "docs/other/x.md",
                "docs/research/script.py",
                "src/docs/research/x.md",
            ]),
            [
                "docs/research/chat-readability.md",
                "docs/reports/q4.md",
                "docs/plans/2026-11-26-x.md"
            ]
        );
    }

    #[test]
    fn a_title_is_the_first_heading_or_the_file_name() {
        assert_eq!(
            title_of("intro\n# Chat  readability \n## Sub", "x"),
            "Chat  readability"
        );
        assert_eq!(
            title_of("no heading", "chat-readability"),
            "chat-readability"
        );
    }

    #[test]
    fn two_reports_of_one_file_name_keep_their_own_folders_and_a_second_place_replaces_only_its_own()
     {
        let root = tempfile::tempdir().unwrap();
        let fig = [("fig.png".to_owned(), b"png".to_vec())];
        let research = place(root.path(), "o/r/docs/research/x", "x", b"# research", &fig).unwrap();
        let plan = place(root.path(), "o/r/docs/plans/x", "x", b"# plan", &[]).unwrap();
        let other_repo = place(root.path(), "o/s/docs/research/x", "x", b"# s", &[]).unwrap();
        assert_eq!(fs::read_to_string(&research).unwrap(), "# research");
        assert_eq!(fs::read_to_string(&plan).unwrap(), "# plan");
        assert_eq!(fs::read_to_string(&other_repo).unwrap(), "# s");
        assert_eq!(
            fs::read(research.with_file_name("x").join("fig.png")).unwrap(),
            b"png"
        );

        let again = place(
            root.path(),
            "o/r/docs/research/x",
            "x",
            b"# research 2",
            &[],
        )
        .unwrap();
        assert_eq!(again, research);
        assert_eq!(fs::read_to_string(&research).unwrap(), "# research 2");
        assert!(!research.with_file_name("x").join("fig.png").exists());
        assert_eq!(fs::read_to_string(&plan).unwrap(), "# plan");
        let left: Vec<_> = fs::read_dir(research.parent().unwrap().parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, ["x"]);
    }

    struct Filing {
        db: Mutex<Db>,
        root: tempfile::TempDir,
    }

    impl Filing {
        fn new() -> Filing {
            let db = overlord_db::testdb();
            crate::store::workspaces::init_workspace(
                &db,
                "/test/reports",
                "Lead",
                1_800_000_000.0,
                &crate::store::workspaces::WorkspaceFields::default(),
            )
            .unwrap();
            Filing {
                db: Mutex::new(db),
                root: tempfile::tempdir().unwrap(),
            }
        }

        /// Files `docs/research/x.md` of `o/r#7` against `exec`; the workspace's artifacts after.
        async fn file(&self, exec: &Arc<overlord_core::exec::FakeExec>) -> Vec<Artifact> {
            let dynamic: Arc<dyn Exec> = exec.clone();
            let deps = ReportDeps {
                db: &self.db,
                exec: &dynamic,
                docs_root: self.root.path(),
            };
            let merged = Merged {
                key: "/test/reports",
                slug: None,
                repo: "o/r",
                pr: 7,
                sha: "merge1",
            };
            file_reports(
                deps,
                merged,
                &["docs/research/x.md".to_owned()],
                &GhAuth::account("acct", "token".to_owned()),
                1_800_000_000.0,
            )
            .await;
            let db = self.db.lock().unwrap();
            list(&db, "/test/reports", None, None, None).unwrap()
        }
    }

    fn gh(tree: &str) -> Arc<overlord_core::exec::FakeExec> {
        use overlord_core::exec::{FakeExec, Ran};
        Arc::new(
            FakeExec::new()
                .on("auth token", Ran::ok("token\n"))
                .on("git/trees/merge1", Ran::ok(tree))
                .on(
                    "git/blobs/docsha",
                    Ran::ok(STANDARD.encode("# Big report\n")),
                )
                .on("git/blobs/figsha", Ran::ok(STANDARD.encode("png"))),
        )
    }

    #[tokio::test]
    async fn a_merged_report_is_filed_from_its_blobs_with_its_assets_and_never_a_path_leaving_them()
    {
        let p = Filing::new();
        let exec = gh(
            "false\ndocsha docs/research/x.md\nfigsha docs/research/x/fig.png\nevilsha docs/research/x/../evil\n",
        );
        let filed = p.file(&exec).await;
        assert_eq!(filed.len(), 1);
        assert_eq!(filed[0].kind, ArtifactKind::Report);
        assert_eq!(filed[0].session, None);
        assert_eq!(filed[0].title, "Big report");
        assert_eq!(filed[0].pr.as_deref(), Some("o/r#7"));
        assert_eq!(filed[0].files, [filed[0].file.clone()]);
        let path = filed[0].file.clone();
        assert!(path.ends_with("o/r/docs/research/x/x.md"), "{path:?}");
        assert_eq!(
            fs::read(path.with_file_name("x").join("fig.png")).unwrap(),
            b"png"
        );
        let blobs: Vec<String> = exec
            .calls()
            .iter()
            .filter_map(|c| c.argv.get(2))
            .filter(|endpoint| endpoint.contains("git/blobs/"))
            .cloned()
            .collect();
        assert_eq!(
            blobs,
            ["repos/o/r/git/blobs/docsha", "repos/o/r/git/blobs/figsha"]
        );

        let again = p.file(&exec).await;
        assert_eq!(again.len(), 1, "a re-merge refreshes the same artifact");
        assert_eq!(again[0].id, filed[0].id);
    }

    #[tokio::test]
    async fn a_tree_that_cannot_be_read_whole_files_nothing_and_writes_nothing() {
        use overlord_core::exec::{FakeExec, Ran};
        let p = Filing::new();
        let truncated = p.file(&gh("true\ndocsha docs/research/x.md\n")).await;
        assert_eq!(truncated.len(), 0);
        let failed = p
            .file(&Arc::new(
                FakeExec::new()
                    .on("auth token", Ran::ok("token\n"))
                    .on("git/trees/", Ran::code(1).with_err("HTTP 502")),
            ))
            .await;
        assert_eq!(failed.len(), 0);
        assert_eq!(fs::read_dir(p.root.path()).unwrap().count(), 0);
    }
}
