//! Trimming a session's regenerable build output: a directory below a root that carries a Cache Directory Tagging
//! file (`CACHEDIR.TAG` whose first line is [`CACHEDIR_SIGNATURE`], the tag Cargo writes in each `target/`) is removed
//! whole unless it is in a home and is or contains another checkout. A session's private temp directory is trimmed
//! when it hibernates (its clones' builds there are the bulk of the host's disk), and its home when it hibernates and
//! when it closes.
//!
//! The walk never leaves its root: a link is never followed (a tagged directory reached through one is not even seen),
//! the root itself is never removed, and a home is trimmed only outside a repository's own checkout ([`home_allowed`])
//! and without descending into another checkout below it ([`Descend::OwnTree`]). `remove_dir_all` removes the links it
//! meets inside a tagged directory without following them.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// The first line of a cache directory tag (<https://bford.info/cachedir/>): what Cargo, among others, writes.
pub const CACHEDIR_SIGNATURE: &str = "Signature: 8a477f597d28d172789f06886806bc55";
/// The tag's file name.
pub const CACHEDIR_TAG: &str = "CACHEDIR.TAG";

/// How far below its root a trim descends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Descend {
    /// Into everything: a session's private temp directory, whose clones are the session's own.
    All,
    /// Don't enter a directory with its own `.git`, or remove a tagged directory that may contain another checkout.
    OwnTree,
}

/// What one trim removed: the tagged directories, the disk space they gave back, and the removals that failed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trimmed {
    pub removed: Vec<PathBuf>,
    pub bytes: u64,
    pub failed: Vec<String>,
}

impl Trimmed {
    /// Another trim's results added to this one.
    pub fn add(&mut self, other: Trimmed) {
        self.removed.extend(other.removed);
        self.bytes += other.bytes;
        self.failed.extend(other.failed);
    }

    /// The log line's tail: `N build dirs, M MB freed`, then the failures, if any.
    pub fn summary(&self) -> String {
        let mut line = format!(
            "{} build dirs, {} MB freed",
            self.removed.len(),
            self.bytes / 1_000_000
        );
        if !self.failed.is_empty() {
            line.push_str("; not removed: ");
            line.push_str(&self.failed.join("; "));
        }
        line
    }

    /// True when it removed nothing and nothing failed.
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.failed.is_empty()
    }
}

/// True when `dir` itself holds a regular `CACHEDIR.TAG` (not a link) whose first line is the signature.
pub fn tagged(dir: &Path) -> bool {
    let tag = dir.join(CACHEDIR_TAG);
    if !fs::symlink_metadata(&tag).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let Ok(file) = fs::File::open(&tag) else {
        return false;
    };
    // The signature and a line end are all that is read.
    let mut head = Vec::with_capacity(CACHEDIR_SIGNATURE.len() + 2);
    if file
        .take(u64::try_from(CACHEDIR_SIGNATURE.len() + 2).unwrap_or(u64::MAX))
        .read_to_end(&mut head)
        .is_err()
    {
        return false;
    }
    let first = head.split(|b| *b == b'\n').next().unwrap_or_default();
    let first = first.strip_suffix(b"\r").unwrap_or(first);
    first == CACHEDIR_SIGNATURE.as_bytes()
}

/// Remove eligible tagged directories strictly below `root`, never following a link or removing `root` itself.
/// [`Descend::OwnTree`] protects nested checkouts even inside tagged directories.
pub fn trim(root: &Path, descend: Descend) -> Trimmed {
    let mut out = Trimmed::default();
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return out;
    }
    let mut pending = children(root);
    while let Some(dir) = pending.pop() {
        if descend == Descend::OwnTree && may_be_checkout(&dir) {
            continue;
        }
        if tagged(&dir) {
            let Some(bytes) = directory_bytes(&dir, descend) else {
                continue;
            };
            match fs::remove_dir_all(&dir) {
                Ok(()) => {
                    out.bytes += bytes;
                    out.removed.push(dir);
                }
                Err(e) => out.failed.push(format!("{}: {e}", dir.display())),
            }
            continue;
        }
        pending.extend(children(&dir));
    }
    out
}

/// A `.git` file or directory marks a nested checkout; uncertainty is enough to leave the directory alone.
fn may_be_checkout(dir: &Path) -> bool {
    !matches!(fs::symlink_metadata(dir.join(".git")), Err(e) if e.kind() == ErrorKind::NotFound)
}

/// The real directories directly in `dir` (links and `.git` left out); an unreadable one has none.
fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name() != ".git")
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// True when a session's home may be trimmed: an absolute real directory that neither is nor lies inside a checkout
/// holding its own `.git` directory (a repository's shared clone, never anyone's to trim). A linked worktree (whose
/// `.git` is a file) and a session's own directory are allowed.
pub fn home_allowed(home: &Path) -> bool {
    if !home.is_absolute() || !fs::symlink_metadata(home).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    !home
        .ancestors()
        .any(|at| fs::symlink_metadata(at.join(".git")).is_ok_and(|m| m.is_dir()))
}

/// The disk space removing `dir` gives back: each entry's blocks, links counted as themselves and never followed, a
/// hard-linked file only once all its links lie under `dir` (cargo hard-links its outputs); unreadable entries count
/// nothing.
pub fn freed_bytes(dir: &Path) -> u64 {
    directory_bytes(dir, Descend::All).unwrap_or_default()
}

/// Count the blocks and, for a home, establish in the same walk that the subtree is safe to remove.
fn directory_bytes(dir: &Path, descend: Descend) -> Option<u64> {
    let own_tree = descend == Descend::OwnTree;
    let mut total = 0;
    let mut links: HashMap<(u64, u64), u64> = HashMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        let Ok(entries) = fs::read_dir(&at) else {
            if own_tree {
                return None;
            }
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                if own_tree {
                    return None;
                }
                continue;
            };
            let path = entry.path();
            if own_tree && path.file_name().is_some_and(|name| name == ".git") {
                return None;
            }
            let Ok(m) = fs::symlink_metadata(&path) else {
                if own_tree {
                    return None;
                }
                continue;
            };
            if m.is_dir() {
                pending.push(path);
            } else if m.nlink() > 1 {
                let seen = links.entry((m.dev(), m.ino())).or_insert(0);
                *seen += 1;
                if *seen < m.nlink() {
                    continue;
                }
            }
            total += m.blocks() * 512;
        }
    }
    Some(total)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn cache(dir: &Path, tag: &str) {
        fs::create_dir_all(dir.join("debug/deps")).unwrap();
        fs::write(dir.join("debug/deps/libx.rlib"), vec![7u8; 16 * 1024]).unwrap();
        fs::write(dir.join(CACHEDIR_TAG), tag).unwrap();
    }

    fn cargo_tag() -> String {
        format!("{CACHEDIR_SIGNATURE}\n# This file is a cache directory tag created by cargo.\n")
    }

    #[test]
    fn removes_only_signed_directories_below_the_root_and_counts_what_they_held() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        cache(&root.join("clone/target"), &cargo_tag());
        cache(
            &root.join("deep/a/b/target"),
            &format!("{CACHEDIR_SIGNATURE}\r\n"),
        );
        cache(&root.join("forged"), "Signature: 0000\n");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "fn x() {}\n").unwrap();
        // The root's own tag is not a reason to remove the root.
        fs::write(root.join(CACHEDIR_TAG), cargo_tag()).unwrap();

        let trimmed = trim(&root, Descend::All);

        let mut removed = trimmed.removed.clone();
        removed.sort();
        assert_eq!(
            removed,
            [root.join("clone/target"), root.join("deep/a/b/target")]
        );
        assert!(trimmed.bytes >= 2 * 16 * 1024, "{trimmed:?}");
        assert_eq!(trimmed.failed, Vec::<String>::new());
        assert!(root.join("forged/debug/deps/libx.rlib").exists());
        assert!(root.join("src/lib.rs").exists());
        assert!(root.is_dir());
    }

    #[test]
    fn never_follows_a_link_out_of_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        cache(&outside.join("target"), &cargo_tag());
        let root = dir.path().join("root");
        fs::create_dir_all(&root).unwrap();
        // A link to a tagged directory, and a link to a directory holding one: neither is followed.
        symlink(outside.join("target"), root.join("target")).unwrap();
        symlink(&outside, root.join("elsewhere")).unwrap();
        cache(&root.join("own/target"), &cargo_tag());
        // A link inside a tagged directory is removed as a link, its target kept.
        symlink(&outside, root.join("own/target/escape")).unwrap();

        let trimmed = trim(&root, Descend::All);

        assert_eq!(trimmed.removed, [root.join("own/target")]);
        assert!(outside.join("target/debug/deps/libx.rlib").exists());
        assert!(outside.join("target").join(CACHEDIR_TAG).exists());
        assert!(fs::symlink_metadata(root.join("target")).is_ok());
    }

    #[test]
    fn a_root_that_is_a_link_trims_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        cache(&real.join("target"), &cargo_tag());
        symlink(&real, dir.path().join("link")).unwrap();
        assert_eq!(
            trim(&dir.path().join("link"), Descend::All),
            Trimmed::default()
        );
        assert!(real.join("target").is_dir());
    }

    #[test]
    fn a_home_trim_never_descends_into_another_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let clone = home.join("clone");
        let worktree = home.join("worktree");
        let ancestor = home.join("tagged-ancestor");
        let nested = ancestor.join("deep/nested");
        let untagged = home.join("vendor/other");
        for path in [
            home.join("target"),
            clone.clone(),
            worktree.clone(),
            ancestor.clone(),
            untagged.join("target"),
        ] {
            cache(&path, &cargo_tag());
        }
        fs::create_dir_all(clone.join(".git")).unwrap();
        fs::write(worktree.join(".git"), "gitdir: /fake/worktree\n").unwrap();
        fs::create_dir_all(nested.join(".git")).unwrap();
        fs::create_dir_all(untagged.join(".git")).unwrap();
        for path in [&clone, &worktree, &nested] {
            fs::write(path.join("uncommitted"), "keep this source").unwrap();
        }

        let own = trim(&home, Descend::OwnTree);

        assert_eq!(own.removed, [home.join("target")]);
        assert_eq!(own.failed, Vec::<String>::new());
        for path in [&clone, &worktree, &nested] {
            assert_eq!(
                fs::read_to_string(path.join("uncommitted")).unwrap(),
                "keep this source"
            );
        }
        assert!(untagged.join("target").is_dir());

        let mut all = trim(&home, Descend::All).removed;
        all.sort_unstable();
        assert_eq!(all, [clone, ancestor, untagged.join("target"), worktree]);
    }

    #[test]
    fn a_home_inside_a_shared_checkout_is_never_trimmed_a_linked_worktree_is() {
        let dir = tempfile::tempdir().unwrap();
        let clone = dir.path().join("clone");
        fs::create_dir_all(clone.join(".git")).unwrap();
        fs::create_dir_all(clone.join("sub")).unwrap();
        let worktree = dir.path().join("worktrees/feat");
        fs::create_dir_all(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            "gitdir: /clone/.git/worktrees/feat\n",
        )
        .unwrap();

        assert!(!home_allowed(&clone));
        assert!(!home_allowed(&clone.join("sub")));
        assert!(home_allowed(&worktree));
        assert!(home_allowed(dir.path()));
        assert!(!home_allowed(Path::new("relative/home")));
    }
}
