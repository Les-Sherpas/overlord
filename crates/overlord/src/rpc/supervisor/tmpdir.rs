//! Each session's private temp directory: the `TMPDIR` (with `TMP` and `TEMP`) its agent, and everything the agent runs,
//! inherits. Sessions sharing `/tmp` overwrote each other's scratch files (a pull request body, an exported
//! `GIT_INDEX_FILE`).
//!
//! The directories live under one root, [`ROOT_NAME`] in overlordd's state dir, mode 0700 and owned by overlordd's
//! user. A session's is `<encoded session>.<random>`, made by `mkdir` at mode 0700 (it never reuses an existing path,
//! a link included) and found again at each later start of the session by its prefix, used only once `lstat` shows a
//! real directory of overlordd's user at mode 0700. It outlives a restart of the agent and of overlordd; the session's
//! close removes it ([`detach`] then [`purge`]), and overlordd's start removes those of the sessions it no longer
//! keeps ([`reap_orphans`]). Nothing outside the root is ever removed: every removal is a direct child of the root,
//! found by listing it, never a path built from a session's name.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The variables the child's temp directory is given in: `TMPDIR` (POSIX, Rust, Bun, Node, git), `TMP` and `TEMP`
/// (what some tools read first).
pub const TMP_VARS: [&str; 3] = ["TMPDIR", "TMP", "TEMP"];
/// The root's name in overlordd's state dir.
pub const ROOT_NAME: &str = "session-tmp";
/// How long an entry of the root no kept session owns stays before overlordd's start removes it: an hour, so a start
/// never removes what a session made a moment ago.
pub const ORPHAN_AGE: Duration = Duration::from_hours(1);
/// The prefix of the directory a close moves a session's directories into before deleting them. A session's prefix
/// ([`encoded`]: `[A-Za-z0-9_-]` kept, every other byte `%XX`) never starts with its `.`, and two sessions never share
/// one.
const REMOVING_PREFIX: &str = ".removing.";
/// Random characters in a session's directory name.
const RANDOM_LEN: usize = 10;
/// The only mode the root and a session's directory have.
const MODE: u32 = 0o700;

/// `session` as a directory name: `[A-Za-z0-9_-]` kept, every other byte `%XX`; never `.`-led, never a `/`.
fn encoded(session: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(session.len());
    for byte in session.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The encoded session an entry of the root belongs to: its name before the last `.`.
fn owner_of(name: &OsStr) -> Option<&str> {
    name.to_str()?.rsplit_once('.').map(|(owner, _)| owner)
}

fn euid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// True when `path` itself (never a link's target) is a directory of overlordd's user at mode 0700.
fn private_dir(path: &Path) -> io::Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    Ok(meta.file_type().is_dir() && meta.uid() == euid() && meta.mode() & 0o7777 == MODE)
}

/// Whether the root exists, refusing one that is not a directory of overlordd's user (a link, a file, another
/// user's).
fn root_present(root: &Path) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if !meta.file_type().is_dir() || meta.uid() != euid() {
        return Err(io::Error::other(format!(
            "{} is not a directory of overlordd's user (a link, a file, or another user's): move it away",
            root.display()
        )));
    }
    Ok(true)
}

/// The root, made at mode 0700 when missing and set back to 0700 when it is not.
fn ensure_root(root: &Path) -> io::Result<()> {
    if let Some(parent) = root.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::DirBuilder::new().mode(MODE).create(root) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    root_present(root)?;
    if fs::symlink_metadata(root)?.mode() & 0o7777 != MODE {
        fs::set_permissions(root, Permissions::from_mode(MODE))?;
    }
    Ok(())
}

/// The session's directory under `root`: the one it already has, else a new one. An entry with its prefix that is not
/// a private directory of overlordd's user (a link, a file, a wrong mode or owner) is never used.
pub fn session_tmpdir(root: &Path, session: &str) -> io::Result<PathBuf> {
    ensure_root(root)?;
    if let Some(dir) = existing(root, session)? {
        return Ok(dir);
    }
    let prefix = encoded(session);
    let dir = tempfile::Builder::new()
        .prefix(&format!("{prefix}."))
        .rand_bytes(RANDOM_LEN)
        .permissions(Permissions::from_mode(MODE))
        .tempdir_in(root)?
        .keep();
    // The umask may have taken bits from 0700.
    if !private_dir(&dir)? {
        fs::set_permissions(&dir, Permissions::from_mode(MODE))?;
    }
    Ok(dir)
}

/// The session's directory under `root` when it has one, made by nothing: the one [`session_tmpdir`] would use.
pub fn existing(root: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    if !root_present(root)? {
        return Ok(None);
    }
    let prefix = encoded(session);
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if owner_of(&entry.file_name()) == Some(prefix.as_str()) && private_dir(&entry.path())? {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Move every entry of the root the session owns into a fresh `.removing.*` directory of the root, out of the
/// session's reach: two renames, quick enough under the supervisor's lock. [`purge`] deletes what it returns. `None`:
/// the session had nothing there.
pub fn detach(root: &Path, session: &str) -> io::Result<Option<PathBuf>> {
    if !root_present(root)? {
        return Ok(None);
    }
    let prefix = encoded(session);
    let mut owned = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if owner_of(&entry.file_name()) == Some(prefix.as_str()) {
            owned.push(entry.file_name());
        }
    }
    if owned.is_empty() {
        return Ok(None);
    }
    let trash = tempfile::Builder::new()
        .prefix(REMOVING_PREFIX)
        .permissions(Permissions::from_mode(MODE))
        .tempdir_in(root)?
        .keep();
    for name in owned {
        fs::rename(root.join(&name), trash.join(&name))?;
    }
    Ok(Some(trash))
}

/// Delete what [`detach`] moved aside; links in it are removed, never followed.
pub fn purge(trash: &Path) -> io::Result<()> {
    fs::remove_dir_all(trash)
}

/// Remove every entry of the root that no session of `kept` owns and that was last modified [`ORPHAN_AGE`] or more
/// before `now`: what a crash left (a session closed while overlordd was down, a close cut before its purge). Returns
/// how many it removed.
pub fn reap_orphans(root: &Path, kept: &BTreeSet<String>, now: SystemTime) -> io::Result<usize> {
    if !root_present(root)? {
        return Ok(0);
    }
    let kept: BTreeSet<String> = kept.iter().map(|s| encoded(s)).collect();
    let mut removed = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if owner_of(&entry.file_name()).is_some_and(|owner| kept.contains(owner)) {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let old = now
            .duration_since(meta.modified()?)
            .is_ok_and(|age| age >= ORPHAN_AGE);
        if !old {
            continue;
        }
        if meta.file_type().is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
        removed += 1;
    }
    Ok(removed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn root_in(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("state").join(ROOT_NAME)
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    fn later() -> SystemTime {
        SystemTime::now() + ORPHAN_AGE + Duration::from_secs(60)
    }

    #[test]
    fn a_session_name_never_escapes_the_root() {
        assert_eq!(encoded("../x/.y"), "%2E%2E%2Fx%2F%2Ey");
    }

    #[test]
    fn a_session_gets_a_private_directory_under_a_private_root_and_the_same_one_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_in(&dir);
        let first = session_tmpdir(&root, "ZippyNewton-ef42").unwrap();
        assert_eq!(first.parent(), Some(root.as_path()));
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&first), 0o700);
        assert_eq!(fs::symlink_metadata(&first).unwrap().uid(), euid());
        let name = first.file_name().unwrap().to_str().unwrap();
        let (owner, random) = name.rsplit_once('.').unwrap();
        assert_eq!(owner, "ZippyNewton-ef42");
        assert_eq!(random.len(), RANDOM_LEN, "{name}");
        assert_eq!(session_tmpdir(&root, "ZippyNewton-ef42").unwrap(), first);
    }

    #[test]
    fn two_sessions_never_share_a_directory_even_when_their_names_differ_only_by_odd_characters() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_in(&dir);
        let a = session_tmpdir(&root, "a.b").unwrap();
        let b = session_tmpdir(&root, "a_b").unwrap();
        let c = session_tmpdir(&root, "a/b").unwrap();
        let d = session_tmpdir(&root, "..").unwrap();
        let all = BTreeSet::from([&a, &b, &c, &d]);
        assert_eq!(all.len(), 4, "{all:?}");
        for path in all {
            assert_eq!(path.parent(), Some(root.as_path()), "{}", path.display());
        }
    }

    #[test]
    fn a_link_or_a_loose_directory_with_the_sessions_prefix_is_never_used() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_in(&dir);
        ensure_root(&root).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::set_permissions(&elsewhere, Permissions::from_mode(0o700)).unwrap();
        symlink(&elsewhere, root.join("w1.planted")).unwrap();
        let loose = root.join("w1.loose");
        fs::create_dir(&loose).unwrap();
        fs::set_permissions(&loose, Permissions::from_mode(0o755)).unwrap();
        let got = session_tmpdir(&root, "w1").unwrap();
        assert_ne!(got, root.join("w1.planted"));
        assert_ne!(got, loose);
        assert!(private_dir(&got).unwrap());
    }

    #[test]
    fn a_root_that_is_a_link_is_refused_and_a_loose_root_is_tightened() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        let root = dir.path().join(ROOT_NAME);
        symlink(&target, &root).unwrap();
        let err = session_tmpdir(&root, "w1").unwrap_err();
        assert!(
            err.to_string()
                .contains("is not a directory of overlordd's user"),
            "{err}"
        );
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        assert!(detach(&root, "w1").is_err());

        let loose = dir.path().join("loose").join(ROOT_NAME);
        fs::create_dir_all(&loose).unwrap();
        fs::set_permissions(&loose, Permissions::from_mode(0o777)).unwrap();
        session_tmpdir(&loose, "w1").unwrap();
        assert_eq!(mode(&loose), 0o700);
    }

    #[test]
    fn a_close_removes_only_the_sessions_entries_and_never_follows_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_in(&dir);
        let mine = session_tmpdir(&root, "w1").unwrap();
        let other = session_tmpdir(&root, "w10").unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "kept").unwrap();
        fs::write(mine.join("pr-body.md"), "body").unwrap();
        symlink(&outside, mine.join("link")).unwrap();
        symlink(&outside, root.join("w1.planted")).unwrap();

        let trash = detach(&root, "w1").unwrap().unwrap();
        assert!(!mine.exists());
        assert!(!root.join("w1.planted").exists());
        purge(&trash).unwrap();
        assert!(!trash.exists());
        assert!(other.is_dir());
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "kept"
        );
        assert_eq!(detach(&root, "w1").unwrap(), None);
        assert_eq!(detach(&dir.path().join("never-made"), "w1").unwrap(), None);
    }

    #[test]
    fn a_start_reaps_old_entries_no_kept_session_owns_and_leaves_fresh_ones() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_in(&dir);
        let kept = session_tmpdir(&root, "kept").unwrap();
        let gone = session_tmpdir(&root, "gone").unwrap();
        fs::create_dir(root.join(".removing.abc")).unwrap();
        let sessions = BTreeSet::from(["kept".to_owned()]);

        assert_eq!(
            reap_orphans(&root, &sessions, SystemTime::now()).unwrap(),
            0
        );
        assert!(gone.is_dir());

        assert_eq!(reap_orphans(&root, &sessions, later()).unwrap(), 2);
        assert!(kept.is_dir());
        assert!(!gone.exists());
        assert!(!root.join(".removing.abc").exists());
        assert_eq!(
            reap_orphans(&dir.path().join("never-made"), &sessions, later()).unwrap(),
            0
        );
    }
}
