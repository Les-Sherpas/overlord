//! A merged report pins itself in the user's Documents tab. When a pull request lands that adds or changes a report-like
//! document, overlordd copies the document and its sibling asset folder (`<name>/` beside `<name>.md`) out of the merge
//! commit into the state dir's `docs/<name>/`, which the user's file panel opens, and pins it there with its first heading
//! as title and the pull request as link. Pinning again under the same title replaces the old pin, so a re-merge
//! refreshes it, and so does a pin of the same content under another title. The pin is the record: the main session is
//! not told (overlordd logs what it pinned), and `pin add --doc` refuses to pin the same document again.
//!
//! The hook is the slots pass's merged settle (`merge::pass`): it reads the PR's changed files and merge commit, so
//! a PR merged under a call or outside one pins its reports alike. Best effort: a failed read or write is logged and
//! costs that one pin, never the settle.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::levels::Level;

use overlord_db::Db;

use super::gh::gh_env;
use crate::notice::{Notice, OVERLORD};
use crate::pins::{PinInput, PinView, Store, fit_title};

/// A report pin lasts 30 days unless the user marks it done first.
pub const REPORT_TTL_SECONDS: i64 = 30 * 86_400;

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

/// The document's title: its first level-one heading, else its file name without extension; one line, within a pin's
/// length.
pub fn title_of(text: &str, stem: &str) -> String {
    let heading = text
        .lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(stem);
    fit_title(heading, stem)
}

fn stem_of(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

/// What a report pin reads and writes with: the db, `gh` through `exec`, and the state dir's `docs/` it copies into.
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

/// Every file of the tree at `sha` as (path, blob sha). Refused when GitHub cut the listing short: a document pinned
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

/// Pin every report `files` of the merged pull request `repo#pr` (merge commit `sha`) for workspace `key`.
#[allow(
    clippy::too_many_arguments,
    reason = "the merge's facts, read once off the row and its policy"
)]
pub async fn pin_reports(
    deps: ReportDeps<'_>,
    key: &str,
    repo: &str,
    pr: i64,
    files: &[String],
    sha: &str,
    account: Option<&str>,
    now: f64,
) {
    let docs = report_docs(files);
    if docs.is_empty() {
        return;
    }
    let exec = Arc::clone(deps.exec);
    let who = account.map(str::to_owned);
    let env = match tokio::task::spawn_blocking(move || gh_env(exec.as_ref(), who.as_deref()))
        .await
        .map_err(Error::internal)
        .and_then(|r| r)
    {
        Ok(env) => env,
        Err(e) => {
            tracing::info!("report pins: {repo}#{pr}: {}", e.message());
            return;
        }
    };
    for doc in docs {
        if let Err(e) = pin_one(deps, &env, key, repo, pr, sha, &doc, now).await {
            tracing::info!("report pins: {repo}#{pr} {doc}: {}", e.message());
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the merge's facts, read once off the row and its policy"
)]
async fn pin_one(
    deps: ReportDeps<'_>,
    env: &[(String, String)],
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
    doc: &str,
    now: f64,
) -> Result<(), Error> {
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
    let title = title_of(&String::from_utf8_lossy(&text), stem);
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
    let input = PinInput {
        title,
        text: String::new(),
        links: vec![format!("https://github.com/{repo}/pull/{pr}")],
        cmd: None,
        level: Level::Medium,
        until: None,
        expires_in: Some(REPORT_TTL_SECONDS),
        doc: Some(md.to_string_lossy().into_owned()),
    };
    let pin = {
        let guard = deps.db.lock().unwrap_or_else(PoisonError::into_inner);
        Store::new(&guard, key).add(now, &input)?
    };
    log_pinned(key, repo, pr, doc, &pin);
    Ok(())
}

/// A pin is a quiet kind: the main session is not told (her turn is not started for it); the pin itself, in the user's
/// Documents, is the record.
fn log_pinned(key: &str, repo: &str, pr: i64, doc: &str, pin: &PinView) {
    let subject = format!("pinned {}", pin.title);
    let body = format!(
        "overlord pinned `{doc}` from {repo}#{pr} under the user's Documents: {} \"{}\", with the pull request's link, \
         for 30 days unless the user marks it done. It is pinned: do not pin it again.",
        pin.id, pin.title
    );
    let notice = Notice {
        tag: "overlord-documents",
        subject: &subject,
        from: OVERLORD,
        body: &body,
    };
    tracing::info!("report pins {key}: not told (quiet): {}", notice.text());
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
        |e: std::io::Error| Error::internal(format!("report pins: {}: {e}", target.display()));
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
        assert_eq!(
            title_of(
                &format!("# {}", "é".repeat(crate::pins::TITLE_MAX + 100)),
                "x"
            )
            .chars()
            .count(),
            crate::pins::TITLE_MAX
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

    struct Pinning {
        db: Mutex<Db>,
        root: tempfile::TempDir,
    }

    impl Pinning {
        fn new() -> Pinning {
            let db = overlord_db::testdb();
            crate::store::workspaces::init_workspace(
                &db,
                "/test/pins",
                "Lead",
                1_800_000_000.0,
                &crate::store::workspaces::WorkspaceFields::default(),
            )
            .unwrap();
            Pinning {
                db: Mutex::new(db),
                root: tempfile::tempdir().unwrap(),
            }
        }

        /// Pins `docs/research/x.md` of `o/r#7` against `exec`; the pins it made.
        async fn pin(&self, exec: &Arc<overlord_core::exec::FakeExec>) -> Vec<PinView> {
            let dynamic: Arc<dyn Exec> = exec.clone();
            let deps = ReportDeps {
                db: &self.db,
                exec: &dynamic,
                docs_root: self.root.path(),
            };
            pin_reports(
                deps,
                "/test/pins",
                "o/r",
                7,
                &["docs/research/x.md".to_owned()],
                "merge1",
                Some("acct"),
                1_800_000_000.0,
            )
            .await;
            let db = self.db.lock().unwrap();
            Store::new(&db, "/test/pins").list(true).unwrap()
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
    async fn a_merged_report_is_pinned_from_its_blobs_with_its_assets_and_never_a_path_leaving_them()
     {
        let p = Pinning::new();
        let exec = gh(
            "false\ndocsha docs/research/x.md\nfigsha docs/research/x/fig.png\nevilsha docs/research/x/../evil\n",
        );
        let pins = p.pin(&exec).await;
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].title, "Big report");
        assert_eq!(pins[0].links, ["https://github.com/o/r/pull/7"]);
        let path = PathBuf::from(pins[0].path.as_deref().unwrap());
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
    }

    #[tokio::test]
    async fn a_tree_that_cannot_be_read_whole_pins_nothing_and_writes_nothing() {
        use overlord_core::exec::{FakeExec, Ran};
        let p = Pinning::new();
        let truncated = p.pin(&gh("true\ndocsha docs/research/x.md\n")).await;
        assert_eq!(truncated.len(), 0);
        let failed = p
            .pin(&Arc::new(
                FakeExec::new()
                    .on("auth token", Ran::ok("token\n"))
                    .on("git/trees/", Ran::code(1).with_err("HTTP 502")),
            ))
            .await;
        assert_eq!(failed.len(), 0);
        assert_eq!(fs::read_dir(p.root.path()).unwrap().count(), 0);
    }
}
