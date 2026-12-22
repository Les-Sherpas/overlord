//! A node's end of its sessions' transcript tails: the central's copy of each session file, which its panel reads
//! (the conversation, the watcher's state and progress), is fed from here.
//!
//! The central asks with a `tail` (session, the session file the node's status named, the length of its copy); the
//! node answers with `event`s of kind `transcript`, each one piece of the file from where the central's copy ends,
//! then again each time the file grows: on each agent event of the session and on each poll. A later `tail` of the
//! session replaces the earlier one, so a central that reconnects or finds a gap in its copy restarts it where its copy
//! ends. The node stays the file's only writer; what it sends is read, never moved.
//!
//! A node whose outbox holds [`TAIL_BACKLOG_MAX`] or more sends no piece until it drains: a long transcript never
//! crowds out the session's events, and a node cut off from the central does not fill its outbox with bytes the
//! central asks for again once it is back.
//!
//! A real node ([`super::session::NodeSessions`]) and the in-process fake node both drive this one state machine.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_node_proto::{SessionEvent, TAIL_PIECE_BYTES, TailBody};

use super::transcript;

/// The most the node's outbox may hold, in bytes, for a tail to send another piece.
pub const TAIL_BACKLOG_MAX: usize = 16 * 1024 * 1024;

/// One session's tail: the file the central asked for, and how much of it the central was sent.
#[derive(Debug)]
struct Tail {
    /// As the `tail` named it, and as each piece names it back.
    file: String,
    path: PathBuf,
    sent: u64,
}

/// The tails the central asked for, by session.
#[derive(Debug, Default)]
pub struct NodeTails {
    tails: Mutex<BTreeMap<String, Tail>>,
}

impl NodeTails {
    pub fn new() -> NodeTails {
        NodeTails::default()
    }

    fn tails(&self) -> MutexGuard<'_, BTreeMap<String, Tail>> {
        crate::locks::lock(&self.tails)
    }

    /// Take a central's `tail`. Refused unless `tail.file` is a `.jsonl` in a bucket under `root`, this node's sessions
    /// root: a central never reads another file of the node's.
    pub fn ask(&self, root: &Path, tail: TailBody) -> Result<(), Error> {
        let path = PathBuf::from(&tail.file);
        transcript::dir_of(root, &path)?;
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            return Err(Error::refused(format!(
                "tail of {}: {} is not a session file (`.jsonl`)",
                tail.session, tail.file
            )));
        }
        self.tails().insert(
            tail.session,
            Tail {
                file: tail.file,
                path,
                sent: tail.from,
            },
        );
        Ok(())
    }

    /// The central's tail of `session` ends with it.
    pub fn forget(&self, session: &str) {
        self.tails().remove(session);
    }

    /// A new child can resume the same file; only discard a request for a different file.
    pub(super) fn forget_other_file(&self, session: &str, file: &str) {
        let mut tails = self.tails();
        if tails.get(session).is_some_and(|tail| tail.file != file) {
            tails.remove(session);
        }
    }

    /// Send what each tailed session's file (only `session`'s, when given) grew by since its last piece, through
    /// `emit` (false when the piece was not queued: it is read again next time), while `backlog()` is under
    /// [`TAIL_BACKLOG_MAX`].
    pub fn push(
        &self,
        session: Option<&str>,
        backlog: &dyn Fn() -> usize,
        emit: &mut dyn FnMut(&str, SessionEvent) -> bool,
    ) {
        let mut tails = self.tails();
        for (name, tail) in tails
            .iter_mut()
            .filter(|(name, _)| session.is_none_or(|s| s == name.as_str()))
        {
            Self::push_one(name, tail, backlog, emit);
        }
    }

    /// Whether all available bytes of the stopped session's tail have been queued.
    pub(super) fn flush(
        &self,
        session: &str,
        backlog: &dyn Fn() -> usize,
        emit: &mut dyn FnMut(&str, SessionEvent) -> bool,
    ) -> bool {
        self.tails()
            .get_mut(session)
            .is_none_or(|tail| Self::push_one(session, tail, backlog, emit))
    }

    fn push_one(
        session: &str,
        tail: &mut Tail,
        backlog: &dyn Fn() -> usize,
        emit: &mut dyn FnMut(&str, SessionEvent) -> bool,
    ) -> bool {
        match tail.push(session, backlog, emit) {
            Ok(drained) => drained,
            Err(e) => {
                tracing::warn!("node: the transcript tail of {session}: {}", e.message());
                false
            }
        }
    }
}

impl Tail {
    fn push(
        &mut self,
        session: &str,
        backlog: &dyn Fn() -> usize,
        emit: &mut dyn FnMut(&str, SessionEvent) -> bool,
    ) -> Result<bool, Error> {
        let len = match std::fs::metadata(&self.path) {
            Ok(meta) => meta.len(),
            // Not written yet: a fresh session writes its file with its first message.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(Error::io(&self.path, &e)),
        };
        if len <= self.sent {
            return Ok(true);
        }
        if backlog() >= TAIL_BACKLOG_MAX {
            return Ok(false);
        }
        let mut file = File::open(&self.path).map_err(|e| Error::io(&self.path, &e))?;
        file.seek(SeekFrom::Start(self.sent))
            .map_err(|e| Error::io(&self.path, &e))?;
        let piece = usize::try_from(len - self.sent)
            .map_or(TAIL_PIECE_BYTES, |left| left.min(TAIL_PIECE_BYTES));
        let mut buf = vec![0; piece];
        while self.sent < len && backlog() < TAIL_BACKLOG_MAX {
            let want = usize::try_from(len - self.sent).map_or(piece, |left| left.min(piece));
            let chunk = buf.get_mut(..want).unwrap_or_default();
            file.read_exact(chunk)
                .map_err(|e| Error::io(&self.path, &e))?;
            let event = SessionEvent::Transcript {
                file: self.file.clone(),
                offset: self.sent,
                data: STANDARD.encode(&*chunk),
            };
            if !emit(session, event) {
                break;
            }
            self.sent += u64::try_from(want).unwrap_or(u64::MAX);
        }
        Ok(self.sent == len)
    }
}

#[cfg(test)]
mod tests;
