//! A session's transcript as it travels between holders (docs/design/distributed-overlord README section 7, decision
//! D8, plan T9): the session file omp writes and the directory beside it, where its subagent and advisor transcripts
//! live, as a list of files with their sizes and digests.
//!
//! omp derives everything a session owns from its file's path alone: its artifacts directory is the session file's path
//! without `.jsonl`, so the `local/` spills, the `blobs/` and the subagent transcripts (`<dir>/<agent>.jsonl`) follow
//! the `.jsonl` if and only if the directory beside it goes with it. A move therefore carries the session file **and
//! every file under its sibling directory**, and proves itself by digest.
//!
//! Everything here is relative: `dir` is the bucket omp keeps the session in, relative to the holder's own `sessions/`
//! root, and each [`SessionFile::path`] is relative to that bucket. Neither side ever names a path on the other
//! machine, so the transcript lands in the destination's own tree at the same relative place.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_node_proto::{SessionFile, SessionOp};

use super::replica;

/// The most one [`SessionOp::Piece`] carries: a transcript runs to tens of megabytes, past the uplink's message cap,
/// so it travels in chunks this size.
pub const PIECE_BYTES: usize = 1024 * 1024;

/// The most one transcript may hold, across its files: a move keeps the caller's copy in memory, so a holder cannot
/// make the other end allocate without bound by declaring a larger manifest. A session past it is refused, on both
/// ends, before a byte travels.
pub const TRANSCRIPT_MAX_BYTES: u64 = 512 * 1024 * 1024;

/// One session's transcript on one holder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    /// The bucket omp keeps the session in, relative to the holder's `sessions/` root (`-srv-app-a1b2c3`).
    pub dir: String,
    /// The session file, then everything under its sibling directory, sorted by path. The session file is the one
    /// entry whose path holds no `/` and ends `.jsonl`.
    pub files: Vec<SessionFile>,
}

impl Tree {
    /// The session file's path relative to [`Tree::dir`].
    pub fn session(&self) -> Option<&str> {
        self.files
            .iter()
            .find(|f| {
                !f.path.contains('/')
                    && Path::new(&f.path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"))
            })
            .map(|f| f.path.as_str())
    }

    /// The session file's full path under `root`: what a holder starts the session on.
    pub fn session_path(&self, root: &Path) -> Option<PathBuf> {
        self.session().map(|file| root.join(&self.dir).join(file))
    }

    /// The digest of the whole transcript: its files' paths, sizes and digests, in order. Two holders whose trees
    /// digest equal hold it byte for byte, whatever their absolute paths — which is what a move proves.
    pub fn digest(&self) -> String {
        let mut text = String::new();
        for file in &self.files {
            text.push_str(&file.path);
            text.push('\t');
            text.push_str(&file.size.to_string());
            text.push('\t');
            text.push_str(file.sha256.as_str());
            text.push('\n');
        }
        crate::digest::sha256_hex(text.as_bytes())
    }
}

/// Refused unless `path` is relative and made of plain components only: no absolute path, no `..`, nothing empty.
/// What either side of a transfer names must stay inside the receiver's own tree.
fn check_relative(what: &str, path: &str) -> Result<(), Error> {
    let inside = !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if inside {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "{what} {path:?}: a path relative to the sessions root, e.g. -srv-app-a1b2c3, with no `..` and not absolute"
        )))
    }
}

/// The session file a spawn's `restore` names on this holder: an absolute path as it is, a path relative to the sessions
/// root (`<bucket>/<file>.jsonl`, how the central names a file of this node's it holds a copy of) under `root`.
pub fn restore_on(root: &Path, restore: &str) -> Result<String, Error> {
    if Path::new(restore).is_absolute() {
        return Ok(restore.to_owned());
    }
    check_relative("restore", restore)?;
    Ok(root.join(restore).to_string_lossy().into_owned())
}

/// The bucket `file` sits in, relative to `root`: a session file's own directory under the sessions root, refused when
/// the file is outside it.
pub fn dir_of(root: &Path, file: &Path) -> Result<String, Error> {
    let inside = file
        .strip_prefix(root)
        .ok()
        .and_then(Path::parent)
        .ok_or_else(|| {
            Error::refused(format!(
                "{} is not under the sessions root {}: a transcript travels from there only",
                file.display(),
                root.display()
            ))
        })?;
    let dir = inside
        .components()
        .map(|c| match c {
            Component::Normal(name) => name.to_str().map(str::to_owned),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .filter(|parts| !parts.is_empty())
        .ok_or_else(|| {
            Error::refused(format!(
                "{} sits at the sessions root itself, in no bucket: it is not a session omp wrote",
                file.display()
            ))
        })?;
    Ok(dir.join("/"))
}

/// The transcript of session file `file` under `root`: its `.jsonl` and everything under the directory omp keeps beside
/// it. Refused when the file is not there.
pub fn read_of_file(root: &Path, file: &Path) -> Result<Tree, Error> {
    if !file.is_file() {
        return Err(Error::refused(format!(
            "{} is not on this holder: the session's transcript is not there to send",
            file.display()
        )));
    }
    let dir = dir_of(root, file)?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::refused(format!("{} names no file", file.display())))?;
    let mut files = vec![one_file(file, name)?];
    let beside = file.with_extension("");
    if beside.is_dir() {
        walk(&beside, name.trim_end_matches(".jsonl"), &mut files)?;
    }
    sort(&mut files);
    Ok(Tree { dir, files })
}

fn sort(files: &mut [SessionFile]) {
    files.sort_by(|a, b| a.path.cmp(&b.path));
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| Error::io(dir, &e))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    Ok(entries)
}

/// One file as a manifest names it, by its path relative to the tree's bucket.
fn one_file(path: &Path, relative: &str) -> Result<SessionFile, Error> {
    let bytes = std::fs::read(path).map_err(|e| Error::io(path, &e))?;
    Ok(SessionFile {
        path: relative.to_owned(),
        size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        sha256: replica::sha256(&bytes),
    })
}

/// Every file under `dir`, each named by its path relative to the tree's bucket.
fn walk(dir: &Path, prefix: &str, out: &mut Vec<SessionFile>) -> Result<(), Error> {
    for path in entries(dir)? {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let relative = format!("{prefix}/{name}");
        let meta = std::fs::symlink_metadata(&path).map_err(|e| Error::io(&path, &e))?;
        if meta.is_dir() {
            walk(&path, &relative, out)?;
        } else if meta.is_file() {
            out.push(one_file(&path, &relative)?);
        }
    }
    Ok(())
}

/// The bytes of one file of a tree, checked against the manifest: a sender refuses to send a file the manifest no longer
/// describes, so a transcript written while the transfer ran is caught here rather than on the far side.
pub fn bytes_of(root: &Path, tree: &Tree, path: &str) -> Result<Vec<u8>, Error> {
    let file = tree
        .files
        .iter()
        .find(|f| f.path == path)
        .ok_or_else(|| Error::refused(format!("{path:?} is not a file of this transcript")))?;
    let full = root.join(&tree.dir).join(path);
    let bytes = std::fs::read(&full).map_err(|e| Error::io(&full, &e))?;
    let digest = replica::sha256(&bytes);
    if digest != file.sha256 {
        return Err(Error::refused(format!(
            "{}: its digest is {} now, not the manifest's {}: the session changed while its transcript was read",
            full.display(),
            digest.as_str(),
            file.sha256.as_str()
        )));
    }
    Ok(bytes)
}

/// Refused unless a manifest stays inside its holder's tree and is whole: relative paths only, no file named twice,
/// and a `.jsonl` session file at the top of `dir`.
pub fn check_manifest(dir: &str, files: &[SessionFile]) -> Result<(), Error> {
    check_relative("session dir", dir)?;
    let mut seen = BTreeSet::new();
    for file in files {
        check_relative("session file", &file.path)?;
        if !seen.insert(file.path.as_str()) {
            return Err(Error::refused(format!(
                "{} is named twice in one transcript",
                file.path
            )));
        }
    }
    let tree = Tree {
        dir: dir.to_owned(),
        files: files.to_vec(),
    };
    if tree.session().is_none() {
        return Err(Error::refused(format!(
            "a transcript of {dir:?} names no .jsonl session file: one is required"
        )));
    }
    let total = files
        .iter()
        .try_fold(0u64, |sum, file| sum.checked_add(file.size))
        .ok_or_else(|| {
            Error::refused(format!(
                "a transcript of {dir:?}: its files' sizes overflow"
            ))
        })?;
    if total > TRANSCRIPT_MAX_BYTES {
        return Err(Error::refused(format!(
            "a transcript of {dir:?} declares {total} bytes across {} files, past the {TRANSCRIPT_MAX_BYTES} a move carries",
            files.len()
        )));
    }
    Ok(())
}

/// A piece's `data` as the bytes it carries.
pub fn decode(path: &str, data: &str) -> Result<Vec<u8>, Error> {
    STANDARD
        .decode(data)
        .map_err(|e| Error::refused(format!("{path}: a piece that is not base64: {e}")))
}

/// `bytes` as the pieces that carry it: one per [`PIECE_BYTES`], each naming the whole file's digest and size.
pub fn pieces(path: &str, bytes: &[u8]) -> Vec<SessionOp> {
    let sha256 = replica::sha256(bytes);
    let total_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let piece = |offset: usize, chunk: &[u8]| SessionOp::Piece {
        path: path.to_owned(),
        sha256: sha256.clone(),
        total_bytes,
        offset: u64::try_from(offset).unwrap_or(u64::MAX),
        data: STANDARD.encode(chunk),
    };
    if bytes.is_empty() {
        return vec![piece(0, bytes)];
    }
    bytes
        .chunks(PIECE_BYTES)
        .enumerate()
        .map(|(i, chunk)| piece(i * PIECE_BYTES, chunk))
        .collect()
}

/// Writes the files a `put` names, as its pieces land: each one checked against the digest its manifest gave before it
/// is written.
#[derive(Debug)]
pub struct Receiver {
    root: PathBuf,
    dir: String,
    files: Vec<SessionFile>,
    /// The bytes landed so far, by path, and whether each file is complete.
    held: Vec<Held>,
}

#[derive(Debug)]
struct Held {
    file: SessionFile,
    bytes: Vec<u8>,
    complete: bool,
}

impl Receiver {
    /// A receiver for `files`, to be written under `root/dir`. Refused for a path that is not relative, a file named
    /// twice, or no session file at all.
    pub fn new(root: &Path, dir: &str, files: Vec<SessionFile>) -> Result<Receiver, Error> {
        check_manifest(dir, &files)?;
        let held: Vec<Held> = files
            .iter()
            .map(|file| Held {
                file: file.clone(),
                bytes: Vec::new(),
                complete: false,
            })
            .collect();
        Ok(Receiver {
            root: root.to_path_buf(),
            dir: dir.to_owned(),
            files,
            held,
        })
    }

    /// Take one piece. Refused when it names a file the manifest does not, an offset that is not where that file
    /// stands, or a digest or size other than the manifest's: a receiver never trusts a piece's own claim over the
    /// manifest's. A piece of a file already complete is dropped, so a resent one is harmless.
    pub fn piece(
        &mut self,
        path: &str,
        sha256: &overlord_node_proto::Sha256,
        total_bytes: u64,
        offset: u64,
        data: &[u8],
    ) -> Result<(), Error> {
        let held = self
            .held
            .iter_mut()
            .find(|h| h.file.path == path)
            .ok_or_else(|| {
                Error::refused(format!(
                    "{path:?} is not a file of this transcript: it names {} files",
                    self.files.len()
                ))
            })?;
        if &held.file.sha256 != sha256 || held.file.size != total_bytes {
            return Err(Error::refused(format!(
                "{path}: the piece says {total_bytes} bytes of {}, the manifest {} bytes of {}",
                sha256.as_str(),
                held.file.size,
                held.file.sha256.as_str()
            )));
        }
        if held.complete {
            return Ok(());
        }
        let stand = u64::try_from(held.bytes.len()).unwrap_or(u64::MAX);
        if stand != offset {
            return Err(Error::refused(format!(
                "{path}: a piece at {offset} while the file stands at {stand} bytes"
            )));
        }
        held.bytes.extend_from_slice(data);
        let stand = u64::try_from(held.bytes.len()).unwrap_or(u64::MAX);
        if stand > total_bytes {
            return Err(Error::refused(format!(
                "{path}: past the {total_bytes} bytes its manifest named"
            )));
        }
        held.complete = stand == total_bytes;
        Ok(())
    }

    /// Whether every file's bytes landed.
    pub fn complete(&self) -> bool {
        self.held.iter().all(|held| held.complete)
    }

    /// Write every file, each after its bytes digest to its manifest entry; nothing is written for one that does not
    /// match, so a corrupted transfer leaves no half transcript behind. Refused before the first file when the
    /// transfer is not complete yet.
    pub fn finish(mut self) -> Result<Tree, Error> {
        if !self.complete() {
            let short = self
                .held
                .iter()
                .find(|held| !held.complete)
                .map_or("", |held| held.file.path.as_str());
            return Err(Error::refused(format!(
                "the transfer is not over: {short} is still short of its {} bytes",
                self.held
                    .iter()
                    .find(|held| held.file.path == short)
                    .map_or(0, |held| held.file.size)
            )));
        }
        for held in &self.held {
            let digest = replica::sha256(&held.bytes);
            if digest != held.file.sha256 {
                return Err(Error::refused(format!(
                    "{}: its bytes digest {}, not the manifest's {}",
                    held.file.path,
                    digest.as_str(),
                    held.file.sha256.as_str()
                )));
            }
        }
        for held in &mut self.held {
            let full = self.root.join(&self.dir).join(&held.file.path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, &e))?;
            }
            std::fs::write(&full, &held.bytes).map_err(|e| Error::io(&full, &e))?;
            held.bytes = Vec::new();
        }
        Ok(Tree {
            dir: self.dir,
            files: self.files,
        })
    }
}

#[cfg(test)]
mod tests;
