//! One archive's contents, an online copy of the SQLite db (the queues included: they are tables of the db), the bind
//! files and the agent dir (sessions, blobs, config files), sealed with tar.gz and age. The db passes
//! `integrity_check` before the archive exists.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::Compression;
use flate2::write::GzEncoder;
use overlord_core::Env;
use overlord_core::state::StateDir;
use overlord_core::version::agent_dir;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

use super::naming::{PREFIX, SUFFIX, stamp};
use super::{Failure, io_at, seal};
/// Where a snapshot reads from; each `None` is the environment's own (the db file, the state dir, the agent dir).
#[derive(Debug, Clone, Default)]
pub struct SnapshotSources {
    pub db_file: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
    pub agent_dir: Option<PathBuf>,
}

/// One sealed archive and the parts it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub parts: Vec<String>,
}

fn read_only(path: &Path) -> Result<Connection, Failure> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

/// `PRAGMA integrity_check` on a file, read-only: its first column as text (`ok` when sound).
pub fn integrity(path: &Path) -> Result<String, Failure> {
    let conn = read_only(path)?;
    Ok(conn.query_row("PRAGMA integrity_check", [], |row| {
        Ok(match row.get_ref(0)? {
            ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
            ValueRef::Integer(i) => i.to_string(),
            ValueRef::Real(r) => r.to_string(),
            ValueRef::Null => "null".to_owned(),
            ValueRef::Blob(b) => String::from_utf8_lossy(b).into_owned(),
        })
    })?)
}

/// Online copy of a live (WAL) database into one self-contained file, integrity-checked: `VACUUM INTO` reads the
/// source's committed snapshot, waiting out a writer's brief lock.
pub fn sqlite_copy(src: &Path, dst: &Path) -> Result<(), Failure> {
    {
        let conn = read_only(src)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute("VACUUM INTO ?1", [dst.to_string_lossy()])?;
    }
    {
        // No -wal/-shm beside the copy once it is opened.
        let conn = Connection::open(dst)?;
        conn.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))?;
    }
    let result = integrity(dst)?;
    if result != "ok" {
        return Err(Failure::Backup(format!(
            "integrity_check on the copy of {}: {result}",
            src.display()
        )));
    }
    Ok(())
}

/// A tree copied (not linked) file by file, mtimes kept, symlinks as symlinks. A SQLite `*.db` goes through
/// [`sqlite_copy`] (omp's live `agent.db` and `models.db` are WAL databases); its `-wal`, `-shm` and `-journal` files,
/// and overlord's `-waiters` (`overlord_db`'s waiting-writer marks), are not copied.
pub(super) fn copy_tree(from: &Path, to: &Path) -> Result<(), Failure> {
    let meta = std::fs::symlink_metadata(from).map_err(|e| io_at(from, &e))?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(from).map_err(|e| io_at(from, &e))?;
        return std::os::unix::fs::symlink(target, to).map_err(|e| io_at(to, &e));
    }
    if meta.is_dir() {
        copy_dir(from, to)?;
    } else {
        copy_file(from, to)?;
    }
    if let Ok(modified) = meta.modified() {
        // Read-only: setting the times needs ownership, not a writable fd, so a 0444 file copies as Node's `cp` does.
        let file = File::open(to).map_err(|e| io_at(to, &e))?;
        file.set_modified(modified).map_err(|e| io_at(to, &e))?;
    }
    Ok(())
}

/// The entries of `from` copied into `to`, but a SQLite side file.
fn copy_dir(from: &Path, to: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(to).map_err(|e| io_at(to, &e))?;
    for entry in std::fs::read_dir(from).map_err(|e| io_at(from, &e))? {
        let entry = entry.map_err(|e| io_at(from, &e))?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if [".db-wal", ".db-shm", ".db-journal", ".db-waiters"]
            .iter()
            .any(|suffix| text.ends_with(suffix))
        {
            continue;
        }
        copy_tree(&entry.path(), &to.join(&name))?;
    }
    Ok(())
}

/// One file copied: a SQLite `.db` through the backup API, any other as bytes.
fn copy_file(from: &Path, to: &Path) -> Result<(), Failure> {
    if from.extension().is_some_and(|ext| ext == "db") && is_sqlite(from)? {
        sqlite_copy(from, to)
    } else {
        std::fs::copy(from, to)
            .map(|_| ())
            .map_err(|e| io_at(to, &e))
    }
}

/// Whether `path` starts with SQLite's 16-byte file header: a `.db` that does not (a notes file, an empty one) is no
/// database to copy through the backup API.
fn is_sqlite(path: &Path) -> Result<bool, Failure> {
    let mut head = [0_u8; 16];
    let mut file = File::open(path).map_err(|e| io_at(path, &e))?;
    match file.read_exact(&mut head) {
        Ok(()) => Ok(&head == b"SQLite format 3\0"),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(io_at(path, &e)),
    }
}

/// `stage/{state,agent}` as one gzipped tar at `plain`, paths `state/…` and `agent/…`, symlinks stored as such.
fn tar_gz(stage: &Path, plain: &Path) -> Result<(), Failure> {
    let file = File::create(plain).map_err(|e| io_at(plain, &e))?;
    let mut tar = tar::Builder::new(GzEncoder::new(file, Compression::default()));
    tar.follow_symlinks(false);
    for part in ["state", "agent"] {
        tar.append_dir_all(part, stage.join(part))
            .map_err(|e| io_at(plain, &e))?;
    }
    tar.into_inner()
        .and_then(GzEncoder::finish)
        .and_then(|mut f| f.flush())
        .map_err(|e| io_at(plain, &e))
}

/// Write `overlord-<stamp>.tar.gz.age` into `out_dir`: the db, the bind files and the agent dir. The agent dir is
/// copied into the stage before tar reads it: agents append to their session files as sessions work, and the copy holds
/// each file as it stood when copied (a session's last line may be cut; the agent reads up to it).
pub fn snapshot(
    env: &Env,
    out_dir: &Path,
    now: f64,
    sources: &SnapshotSources,
) -> Result<Snapshot, Failure> {
    let state_root = match &sources.state_dir {
        Some(dir) => dir.clone(),
        None => StateDir::resolve(env)?.path().to_path_buf(),
    };
    let db_file = sources
        .db_file
        .clone()
        .unwrap_or_else(|| overlord_db::path_in(&state_root));
    let agent = sources.agent_dir.clone().unwrap_or_else(|| agent_dir(env));
    let stage = tempfile::Builder::new()
        .prefix(".stage.")
        .tempdir_in(out_dir)
        .map_err(|e| io_at(out_dir, &e))?;
    let stage = stage.path();
    let mkdir = |dir: &Path| std::fs::create_dir_all(dir).map_err(|e| io_at(dir, &e));
    let mut parts = Vec::new();
    mkdir(&stage.join("state"))?;
    sqlite_copy(&db_file, &stage.join("state/overlord.db"))?;
    parts.push("state/overlord.db".to_owned());
    let bind = state_root.join("bind");
    if bind.exists() {
        copy_tree(&bind, &stage.join("state/bind"))?;
        parts.push("state/bind".to_owned());
    }
    let staged_agent = stage.join("agent");
    mkdir(&staged_agent)?;
    if agent.exists() {
        // Follow a redirected agent root, not the symlinks inside the directory.
        let root = std::fs::canonicalize(&agent).map_err(|e| io_at(&agent, &e))?;
        copy_tree(&root, &staged_agent)?;
        parts.push("agent".to_owned());
    }
    let plain = stage.join("archive.tar.gz");
    tar_gz(stage, &plain)?;
    let out = out_dir.join(format!("{PREFIX}{}{SUFFIX}", stamp(now)));
    seal::encrypt_file(env, &plain, &out)?;
    Ok(Snapshot { path: out, parts })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_sqlite_file_in_a_copied_tree_is_copied_consistently_without_its_wal() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::create_dir_all(&from).unwrap();
        let conn = Connection::open(from.join("agent.db")).unwrap();
        conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
            .unwrap();
        // The row stays in the live WAL beside the db (no checkpoint while the connection is open).
        conn.execute_batch(
            "PRAGMA wal_autocheckpoint=0; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('kept');",
        )
        .unwrap();
        assert!(from.join("agent.db-wal").is_file());
        std::fs::write(from.join("notes.txt"), b"plain").unwrap();

        let to = dir.path().join("to");
        copy_tree(&from, &to).unwrap();

        let copy = Connection::open(to.join("agent.db")).unwrap();
        let v: String = copy.query_row("SELECT v FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "kept");
        assert!(!to.join("agent.db-wal").exists());
        assert!(!to.join("agent.db-shm").exists());
        assert_eq!(std::fs::read(to.join("notes.txt")).unwrap(), b"plain");
    }

    #[test]
    fn a_db_file_that_is_not_sqlite_is_copied_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("notes.db"), b"just my notes, not a database").unwrap();
        std::fs::write(from.join("empty.db"), b"").unwrap();

        let to = dir.path().join("to");
        copy_tree(&from, &to).unwrap();

        assert_eq!(
            std::fs::read(to.join("notes.db")).unwrap(),
            b"just my notes, not a database"
        );
        assert_eq!(std::fs::read(to.join("empty.db")).unwrap(), b"");
    }
}
