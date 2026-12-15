//! The mass-deletion gate: a head whose tree deletes the repository, or most of it, is never marked ready, called or
//! merged unless the main session allowed its slot on the user's word. overlord#1308's head 01ef4ed was a commit made
//! with an empty index (a leftover `GIT_INDEX_FILE`): its tree held no file, and GitHub showed +0 −548 926 over 3 429
//! files.
//!
//! The rule reads trees, never diff sizes: a cleanup that is meant can delete many lines and files (#1308's own head
//! dropped 1 213 of 3 433 files, nearly all images, and must still land). Against the tip of its base, a head is refused
//! when:
//! - its tree holds no file;
//! - it keeps less than half of the base's files that are not images ([`IMAGE_EXTENSIONS`]): code, config, migrations;
//! - a [`PROTECTED`] pattern that names an entry at the base's root names none at the head's.
//!
//! Both trees come from GitHub (`git/trees/<sha>?recursive=1`); the pull request's `additions`, `deletions` and
//! `changedFiles` only name the size in the refusal. A tree GitHub truncates (past 100 000 entries) gives a lower
//! bound: a truncated base still refuses soundly, a truncated head is no deletion. A tree that cannot be read refuses:
//! the gate never lets through what it could not check.
//!
//! It runs where a merge can start, for one pull request at a time: `merge update --ready`, `merge call`, and the land
//! right before it merges (`super::land`), each reading GitHub three times.
//! `merge allow-mass-deletion` (the main session on the user's word, or the user) lets every head of one slot through,
//! logged as an [`ALLOWED`] event.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use overlord_db::Db;
use serde::Deserialize;

use super::gh::{Env, call_with};
use super::policy::gh_account;
use super::slots::{Slot, count_events, event, live_or_refused};
use crate::github_app::daemon::{DaemonGithub, GhAuth};
use crate::sha::short;

/// The extensions of the files the half rule does not count: deleting images is a cleanup, never a wipe.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "avif", "bmp", "gif", "heic", "ico", "jpeg", "jpg", "png", "svg", "tif", "tiff", "webp",
];

/// Root entries a head never loses unless its slot is allowed: a name, or a prefix ending in `*`. A pattern counts only
/// when it names an entry at the base's root, so a repository without it is not held to it.
pub const PROTECTED: &[&str] = &["Cargo.toml", "crates", "packaging", ".git*"];

/// The `merge_event` kind that lets a slot land a mass deletion; its detail is who allowed it and why.
pub const ALLOWED: &str = "mass-deletion-allowed";

/// A tree's files as the rule counts them: every blob, the blobs that are not images, the names at its root (blobs
/// and trees), and whether GitHub truncated the listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeCount {
    pub files: usize,
    pub non_image: usize,
    pub root: BTreeSet<String>,
    pub truncated: bool,
}

impl TreeCount {
    /// The count of a recursive listing: each entry its path and GitHub's type (`blob`, `tree`, `commit`).
    pub fn of<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str)>,
        truncated: bool,
    ) -> TreeCount {
        let mut count = TreeCount {
            truncated,
            ..TreeCount::default()
        };
        for (path, kind) in entries {
            if !path.contains('/') {
                count.root.insert(path.to_owned());
            }
            if kind == "blob" {
                count.files += 1;
                if !is_image(path) {
                    count.non_image += 1;
                }
            }
        }
        count
    }
}

fn is_image(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_EXTENSIONS.iter().any(|i| ext.eq_ignore_ascii_case(i)))
}

fn names(pattern: &str, entry: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(pattern == entry, |prefix| entry.starts_with(prefix))
}

/// What `gh pr view` says of a pull request's size and ends.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrSize {
    pub base_ref_name: String,
    /// The base branch's tip: the tree the head is measured against.
    pub base_ref_oid: String,
    pub head_ref_oid: String,
    pub additions: i64,
    pub deletions: i64,
    pub changed_files: i64,
}

/// A pull request's head and base trees, read to be judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Examined {
    pub pr: PrSize,
    /// The head whose tree was read: the one the caller named, else the pull request's.
    pub head: String,
    pub base_tree: TreeCount,
    pub head_tree: TreeCount,
}

/// What makes the head a mass deletion, one clause each; empty when it is none.
pub fn reasons(e: &Examined) -> Vec<String> {
    let base = &e.pr.base_ref_name;
    let (b, h) = (&e.base_tree, &e.head_tree);
    if h.files == 0 {
        return if b.files == 0 {
            Vec::new()
        } else {
            vec![format!(
                "its tree holds no file, where {base} holds {}",
                b.files
            )]
        };
    }
    if h.truncated {
        return Vec::new();
    }
    let mut out = Vec::new();
    if h.non_image * 2 < b.non_image {
        out.push(format!(
            "its tree keeps {} of the {} files of {base} that are not images, less than half",
            h.non_image, b.non_image
        ));
    }
    let gone: Vec<String> = PROTECTED
        .iter()
        .filter(|p| b.root.iter().any(|n| names(p, n)) && !h.root.iter().any(|n| names(p, n)))
        .map(|p| format!("`{p}`"))
        .collect();
    if !gone.is_empty() {
        out.push(format!(
            "it deletes {} from the root of {base}",
            gone.join(", ")
        ));
    }
    out
}

/// The refusal of `slot_label`'s head when it is a mass deletion, `doing` saying what was refused ("cannot be marked
/// ready"): the counts, and how to rebuild the head.
pub fn refusal(slot_label: &str, doing: &str, e: &Examined) -> Option<String> {
    let reasons = reasons(e);
    if reasons.is_empty() {
        return None;
    }
    let size = if crate::sha::same_commit(&e.head, &e.pr.head_ref_oid) {
        format!(
            " (the pull request: +{} −{} over {} files)",
            e.pr.additions, e.pr.deletions, e.pr.changed_files
        )
    } else {
        String::new()
    };
    let head = short(&e.head);
    Some(format!(
        "slot {slot_label} {doing}: head {head} deletes the repository: {}{size}. A commit made with an empty index (a \
         leftover `GIT_INDEX_FILE`, a `git rm -r --cached .`) looks like this; `git ls-tree -r --name-only {head} | wc \
         -l` counts its files. Rebuild the commit from your work on `origin/{base}`, push it, and give the slot its new \
         `head` (`merge_update`). A mass deletion that is meant lands only once the main session allows the slot on the \
         user's word (`merge_allow_mass_deletion`).",
        reasons.join("; and "),
        base = e.pr.base_ref_name,
    ))
}

fn read_size(exec: &dyn Exec, env: &Env, repo: &str, pr: i64) -> Result<PrSize, Error> {
    let number = pr.to_string();
    let read = exec.run(&call_with(
        &[
            "gh",
            "pr",
            "view",
            &number,
            "--repo",
            repo,
            "--json",
            "baseRefName,baseRefOid,headRefOid,additions,deletions,changedFiles",
        ],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh pr view {repo}#{pr}: {}",
            js_trim(&read.err)
        )));
    }
    serde_json::from_str(&read.out)
        .map_err(|e| Error::internal(format!("gh pr view {repo}#{pr}: malformed reply: {e}")))
}

#[derive(Deserialize)]
struct TreeJson {
    tree: Vec<TreeEntry>,
    truncated: bool,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
}

/// The recursive tree of `tree_ish` (a commit or tree sha) in `repo`, counted.
pub fn read_tree(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    tree_ish: &str,
) -> Result<TreeCount, Error> {
    let path = format!("repos/{repo}/git/trees/{tree_ish}?recursive=1");
    let read = exec.run(&call_with(&["gh", "api", &path], env));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&read.err)
        )));
    }
    let tree: TreeJson = serde_json::from_str(&read.out)
        .map_err(|e| Error::internal(format!("gh api {path}: malformed reply: {e}")))?;
    Ok(TreeCount::of(
        tree.tree.iter().map(|t| (t.path.as_str(), t.kind.as_str())),
        tree.truncated,
    ))
}

/// Read `repo#pr`'s size and the trees of its base tip and of `head` (default: its head now), as `account` (`None`: the
/// active one).
pub fn examine(
    exec: &dyn Exec,
    repo: &str,
    pr: i64,
    head: Option<&str>,
    auth: &GhAuth,
) -> Result<Examined, Error> {
    let env = auth.env();
    let size = read_size(exec, env, repo, pr)?;
    let head = head.map_or_else(|| size.head_ref_oid.clone(), str::to_owned);
    let base_tree = read_tree(exec, env, repo, &size.base_ref_oid)?;
    let head_tree = read_tree(exec, env, repo, &head)?;
    Ok(Examined {
        pr: size,
        head,
        base_tree,
        head_tree,
    })
}

/// Why `slot`'s pull request may not go on (`doing`: "cannot be marked ready", "is not called", "cannot merge") on
/// `head` (default: its head on GitHub now); `None` when its head keeps the repository, it holds no pull request, or
/// the slot was allowed a mass deletion. Trees GitHub does not give are a refusal too.
pub async fn gate(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    slot: &Slot,
    head: Option<&str>,
    doing: &str,
) -> Result<Option<String>, Error> {
    let Some(pr) = slot.pr else {
        return Ok(None);
    };
    let account = {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        if allowed(&db, key, slot.slot_no)? {
            return Ok(None);
        }
        gh_account(&db, key, &slot.repo)?
    };
    let auth = github.auth(exec, &slot.repo, account).await;
    let (exec, repo, head) = (Arc::clone(exec), slot.repo.clone(), head.map(str::to_owned));
    let examined = tokio::task::spawn_blocking(move || {
        examine(exec.as_ref(), &repo, pr, head.as_deref(), &auth?)
    })
    .await
    .map_err(Error::internal)?
    .map_err(|e| {
        Error::refused(format!(
            "slot {} {doing}: the trees of its head and its base cannot be read off GitHub ({}), so it is not known to \
             keep the repository: retry",
            slot.label(),
            e.message()
        ))
    })?;
    Ok(refusal(&slot.label(), doing, &examined))
}

/// Whether the main session (or the user) allowed slot `slot_no` a mass deletion.
pub fn allowed(db: &Db, key: &str, slot_no: i64) -> Result<bool, Error> {
    Ok(count_events(db, key, slot_no, ALLOWED)? > 0)
}

/// Allow live slot `slot_no` to land a mass deletion, `by` on the user's word for `reason`: logged, and every head of
/// the slot passes the gate from now on.
pub fn allow(
    db: &Db,
    key: &str,
    slot_no: i64,
    by: &str,
    reason: &str,
    now: f64,
) -> Result<Slot, Error> {
    let slot = live_or_refused(db, key, slot_no)?;
    event(db, key, slot_no, now, ALLOWED, &format!("{by}: {reason}"))?;
    Ok(slot)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn tree(paths: &[&str]) -> TreeCount {
        let mut entries: Vec<(String, &str)> = Vec::new();
        let mut dirs = BTreeSet::new();
        for p in paths {
            let mut at = 0;
            while let Some(slash) = p[at..].find('/') {
                dirs.insert(p[..at + slash].to_owned());
                at += slash + 1;
            }
            entries.push(((*p).to_owned(), "blob"));
        }
        entries.extend(dirs.into_iter().map(|d| (d, "tree")));
        TreeCount::of(entries.iter().map(|(p, k)| (p.as_str(), *k)), false)
    }

    /// A base of `code` source files and `images` images, with the protected roots.
    fn base(code: usize, images: usize) -> Vec<String> {
        let mut paths = vec![
            "Cargo.toml".to_owned(),
            ".gitignore".to_owned(),
            ".github/workflows/ci.yaml".to_owned(),
            "packaging/build.sh".to_owned(),
        ];
        paths.extend((0..code).map(|i| format!("crates/app/src/m{i}.rs")));
        paths.extend((0..images).map(|i| format!("docs/shots/s{i}.png")));
        paths
    }

    fn examined(base_paths: &[String], head_paths: &[String], size: (i64, i64, i64)) -> Examined {
        let refs =
            |v: &[String]| -> TreeCount { tree(&v.iter().map(String::as_str).collect::<Vec<_>>()) };
        Examined {
            pr: PrSize {
                base_ref_name: "main".to_owned(),
                base_ref_oid: "b".repeat(40),
                head_ref_oid: "a".repeat(40),
                additions: size.0,
                deletions: size.1,
                changed_files: size.2,
            },
            head: "a".repeat(40),
            base_tree: refs(base_paths),
            head_tree: refs(head_paths),
        }
    }

    #[test]
    fn an_empty_head_tree_is_refused_with_its_counts() {
        let base = base(2200, 1200);
        let e = examined(&base, &[], (0, 548_926, 3404));
        let text = refusal("#392", "cannot be marked ready", &e).unwrap();
        assert!(
            text.starts_with(
                "slot #392 cannot be marked ready: head aaaaaaa deletes the repository: its tree holds no file, where \
                 main holds 3404 (the pull request: +0 −548926 over 3404 files)."
            ),
            "{text}"
        );
        assert!(text.contains("`merge_allow_mass_deletion`"), "{text}");
    }

    /// No reason: the head is no mass deletion.
    const NONE: Vec<String> = Vec::new();

    #[test]
    fn a_cleanup_that_deletes_only_images_passes() {
        let base = base(2200, 1200);
        let head: Vec<String> = base.iter().filter(|p| !is_image(p)).cloned().collect();
        assert_eq!(reasons(&examined(&base, &head, (300, 500, 1279))), NONE);
    }

    #[test]
    fn a_normal_change_passes() {
        let base = base(30, 4);
        let mut head = base.clone();
        head.retain(|p| p != "crates/app/src/m3.rs");
        head.push("crates/app/src/new.rs".to_owned());
        assert!(refusal("#1", "is not called", &examined(&base, &head, (40, 12, 2))).is_none());
    }

    #[test]
    fn losing_more_than_half_of_the_non_image_files_is_refused() {
        let base = base(100, 0);
        let head: Vec<String> = base.iter().take(50).cloned().collect();
        assert_eq!(
            reasons(&examined(&base, &head, (0, 9000, 54))),
            vec![
                "its tree keeps 50 of the 104 files of main that are not images, less than half"
                    .to_owned()
            ]
        );
        let kept: Vec<String> = base.iter().take(52).cloned().collect();
        assert_eq!(reasons(&examined(&base, &kept, (0, 9000, 52))), NONE);
    }

    #[test]
    fn a_protected_root_wholly_gone_is_refused_but_one_dotfile_is_not() {
        let base = base(10, 0);
        let without_crates: Vec<String> = base
            .iter()
            .filter(|p| !p.starts_with("crates/"))
            .cloned()
            .collect();
        let mut more = without_crates.clone();
        more.extend((0..20).map(|i| format!("src/m{i}.rs")));
        assert_eq!(
            reasons(&examined(&base, &more, (0, 10, 10))),
            vec!["it deletes `crates` from the root of main".to_owned()]
        );
        let one_dotfile: Vec<String> = base
            .iter()
            .filter(|p| *p != ".gitignore")
            .cloned()
            .collect();
        assert_eq!(reasons(&examined(&base, &one_dotfile, (0, 1, 1))), NONE);
        let no_dotfile: Vec<String> = base
            .iter()
            .filter(|p| !p.starts_with(".git"))
            .cloned()
            .collect();
        assert_eq!(
            reasons(&examined(&base, &no_dotfile, (0, 2, 2))),
            vec!["it deletes `.git*` from the root of main".to_owned()]
        );
    }

    #[test]
    fn a_protected_name_the_base_lacks_holds_nothing() {
        let base: Vec<String> = (0..10).map(|i| format!("src/m{i}.ts")).collect();
        let mut head = base.clone();
        head.push("README.md".to_owned());
        assert_eq!(reasons(&examined(&base, &head, (1, 0, 1))), NONE);
    }

    #[test]
    fn a_truncated_head_is_no_deletion_and_a_truncated_base_still_refuses() {
        let base = base(100, 0);
        let ten: Vec<String> = base.iter().take(10).cloned().collect();
        let mut e = examined(&base, &ten, (0, 1, 1));
        e.head_tree.truncated = true;
        assert_eq!(reasons(&e), NONE);
        let mut e = examined(&base, &ten, (0, 1, 1));
        e.base_tree.truncated = true;
        assert_ne!(reasons(&e), NONE);
    }

    #[test]
    fn the_size_is_named_only_for_the_pull_request_s_own_head() {
        let base = base(10, 0);
        let mut e = examined(&base, &[], (0, 99, 14));
        e.head = "c".repeat(40);
        let text = refusal("#1", "cannot merge", &e).unwrap();
        assert!(text.contains("where main holds 14. A commit"), "{text}");
    }
}
