//! The central's copy of each node session's session file (the `.jsonl` omp writes), so its panel reads a session
//! that runs on a node as it reads one of its own: its conversation, the watcher's state and progress, its activity.
//!
//! The node stays the file's only writer and the source of truth; the central's copy only follows it. The central asks
//! a node whose `hello` names `caps.transcript_tail` with a `tail` frame (the session file the node's status names, and
//! the length of the central's copy of it): once the node links, once a status names another file, and once a piece
//! lands past the copy's end (a gap). The node answers with `transcript` events ([`super::tail`]), each written where
//! its `offset` says: a piece the copy holds already is written over with the same bytes, so a `tail` that restarts
//! the copy earlier than the node had come costs bytes, never content.
//!
//! The copy of `<sessions root>/<bucket>/<name>.jsonl` on node `nd_…` is `<root>/nd_…/<bucket>/<name>.jsonl`.
//! [`TranscriptMirrors::held`] is the path the central reports for the session once its copy exists
//! (`rpc::remote::RemoteBackend`'s `status` and `watch`), so every reader of a session file reads it unchanged;
//! [`TranscriptMirrors::on_node`] turns it back into the node's own file, relative to the node's sessions root, for a
//! spawn's `restore`.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::os::unix::fs::FileExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_node_proto::{NodeId, TailBody};

/// Why the central asks a node for a session's tail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The node linked: it may have restarted and lost every tail, so each session is asked again.
    Linked,
    /// A status of the session's: asked when it names another file than the last ask.
    Status,
    /// A piece landed past the copy's end: asked again from the end, once per length.
    Gap,
}

/// The last `tail` the central sent for a session.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    node: NodeId,
    file: String,
    from: u64,
}

/// The central's copies of its node sessions' session files, under `root` (`StateDir::node_transcripts_dir`).
#[derive(Debug)]
pub struct TranscriptMirrors {
    root: PathBuf,
    asked: Mutex<BTreeMap<String, Asked>>,
}

impl TranscriptMirrors {
    pub fn new(root: PathBuf) -> TranscriptMirrors {
        TranscriptMirrors {
            root,
            asked: Mutex::new(BTreeMap::new()),
        }
    }

    fn asked(&self) -> MutexGuard<'_, BTreeMap<String, Asked>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the central keeps its copy of `file`, a session file on `node`: `None` unless `file` ends in a bucket and
    /// a `.jsonl`, plain names both.
    pub fn path_of(&self, node: &NodeId, file: &str) -> Option<PathBuf> {
        let path = Path::new(file);
        let name = path.file_name()?;
        let bucket = path.parent()?.file_name()?;
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            return None;
        }
        Some(self.root.join(&node.0).join(bucket).join(name))
    }

    /// The central's copy of `file`, a session file on `node`, once it exists: what the central reads for the session.
    pub fn held(&self, node: &NodeId, file: &str) -> Option<String> {
        self.path_of(node, file)
            .filter(|path| path.is_file())
            .map(|path| path.to_string_lossy().into_owned())
    }

    /// `restore` as `node` names it, relative to its sessions root (`<bucket>/<name>.jsonl`), when it is the central's
    /// copy of one of `node`'s session files; `None` for any other path.
    pub fn on_node(&self, node: &NodeId, restore: &str) -> Option<String> {
        let inside = Path::new(restore)
            .strip_prefix(self.root.join(&node.0))
            .ok()?;
        let parts = inside
            .components()
            .map(|c| match c {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        match parts.as_slice() {
            [bucket, name]
                if Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl")) =>
            {
                Some(format!("{bucket}/{name}"))
            }
            _ => None,
        }
    }

    /// The `tail` to send `node` for `session`'s file `file` now, from the length of the central's copy; `None` when
    /// `why` needs none or `file` is no session file.
    pub fn ask(&self, node: &NodeId, session: &str, file: &str, why: Why) -> Option<TailBody> {
        let Some(path) = self.path_of(node, file) else {
            tracing::warn!(
                "node {}: session {session}'s file {file:?} is no `<bucket>/<name>.jsonl`: the central keeps no copy of it",
                node.0
            );
            return None;
        };
        let from = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        let mut asked = self.asked();
        let last = asked
            .get(session)
            .filter(|a| a.node == *node && a.file == file);
        let needless = match why {
            Why::Linked => false,
            Why::Status => last.is_some(),
            Why::Gap => last.is_some_and(|a| a.from == from),
        };
        if needless {
            return None;
        }
        asked.insert(
            session.to_owned(),
            Asked {
                node: node.clone(),
                file: file.to_owned(),
                from,
            },
        );
        Some(TailBody {
            session: session.to_owned(),
            file: file.to_owned(),
            from,
        })
    }

    /// Write one `transcript` piece of `session`'s file `file` on `node` at `offset` into the central's copy: the
    /// `tail` to send again when it lands past the copy's end, and nothing is written.
    pub fn write(
        &self,
        node: &NodeId,
        session: &str,
        file: &str,
        offset: u64,
        data: &str,
    ) -> Result<Option<TailBody>, Error> {
        let path = self.path_of(node, file).ok_or_else(|| {
            Error::refused(format!(
                "a transcript piece of {session} names {file:?}, no `<bucket>/<name>.jsonl`"
            ))
        })?;
        let bytes = STANDARD.decode(data).map_err(|e| {
            Error::refused(format!(
                "a transcript piece of {session} that is not base64: {e}"
            ))
        })?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
        }
        let copy = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(&path, &e))?;
        let len = copy.metadata().map_err(|e| Error::io(&path, &e))?.len();
        if offset > len {
            return Ok(self.ask(node, session, file, Why::Gap));
        }
        copy.write_all_at(&bytes, offset)
            .map_err(|e| Error::io(&path, &e))?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
