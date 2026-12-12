//! A path with every link resolved.

use std::path::{Component, Path, PathBuf};

/// `path` with every link resolved, its not-yet-created tail included: the deepest existing ancestor is resolved and
/// the rest appended. Two spellings of one directory compare equal only once both went through this; on macOS `/tmp`
/// and `/var` are links into `/private`, and git prints the resolved form.
pub fn physical_path(path: &Path) -> PathBuf {
    let abs = resolve(path);
    let mut tail = Vec::new();
    let mut at = abs.as_path();
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return tail.iter().rev().fold(real, |acc, name| acc.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name);
                at = parent;
            }
            // The root itself does not resolve: nothing above it to try.
            _ => return abs,
        }
    }
}

/// Node's `path.resolve(path)`: absolute against the working directory, `.` and `..` folded lexically, no trailing
/// slash. A working directory that cannot be read (deleted under the process) leaves a relative `path` relative.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => out.push(component),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
        }
    }
    out
}

/// The plan's `physical_path` contract (no TS test file covers `physical-path.ts` directly).
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::{physical_path, resolve};
    use std::path::Path;

    #[test]
    fn resolves_links_and_keeps_a_missing_tail() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(real.join("target")).unwrap();
        std::os::unix::fs::symlink(real.join("target"), real.join("link")).unwrap();
        assert_eq!(physical_path(&dir.path().join("link")), real.join("target"));
        assert_eq!(
            physical_path(&dir.path().join("link/not/yet/../made")),
            real.join("target/not/made")
        );
        assert_eq!(physical_path(Path::new("/")), Path::new("/"));
    }

    #[test]
    fn resolve_folds_dots_lexically() {
        assert_eq!(resolve(Path::new("/a/./b/../c/")), Path::new("/a/c"));
        assert_eq!(resolve(Path::new("/../x")), Path::new("/x"));
        assert!(resolve(Path::new("rel")).is_absolute());
    }
}
