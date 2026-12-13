//! A holder's end of a transcript transfer (docs/design/distributed-overlord README section 7, plan T9): the `session`
//! frames a move sends it, run against the holder's own sessions root, so a transcript lands in its own tree and no
//! caller ever names a path on the holder's machine.
//!
//! A real node ([`super::session::NodeSessions`]) and the in-process fake node both drive this one state machine, so a
//! test exercises the code a node runs.
//!
//! - `read`: the session's transcript, as its session file names it, becomes a [`Tree`]; the holder answers with the
//!   [`SessionOp::Manifest`], one [`SessionOp::Piece`] per chunk, then [`SessionOp::Done`] naming the session file.
//! - `put`: the pieces that follow are written at the bucket the manifest names under the holder's own sessions root,
//!   each checked against its manifest digest. The [`SessionOp::Done`] names the file the session starts on, which is
//!   what the caller passes as its `restore`.
//!
//! Every failure is a `Done { have: false }` with its reason, never a refusal frame: the caller waits on this stream
//! alone, and an `error` frame would answer the frame before it while the transfer goes on.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_node_proto::{Body, SessionBody, SessionOp};

use super::transcript::{self, Receiver, Tree};

/// What a holder does with the frames it sends: its uplink, or a list in a test.
pub trait Sends: Send + Sync + std::fmt::Debug {
    fn send(&self, body: Body) -> Result<(), Error>;
}

/// The transfers a holder runs, by session.
#[derive(Debug, Default)]
pub struct Transfers {
    receivers: Mutex<BTreeMap<String, Receiver>>,
}

impl Transfers {
    pub fn new() -> Transfers {
        Transfers::default()
    }

    fn receivers(&self) -> MutexGuard<'_, BTreeMap<String, Receiver>> {
        self.receivers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Take one `session` frame of a caller's. `root` is this holder's sessions root.
    pub fn take(&self, root: &Path, sends: &dyn Sends, body: SessionBody) {
        let session = body.session.clone();
        if let Err(e) = self.run(root, sends, body) {
            tracing::warn!("node: the session transfer of {session}: {}", e.message());
            // A transfer that failed is over: what it held is dropped here, so it never waits on a caller that
            // already has its `done` and the memory is gone with the bytes.
            self.receivers().remove(&session);
            let failed = SessionOp::Done {
                have: false,
                file: None,
                digest: None,
                detail: Some(e.message().to_owned()),
            };
            if let Err(dropped) = sends.send(Body::Session(SessionBody {
                session,
                op: failed,
            })) {
                tracing::warn!(
                    "node: the transfer's answer is dropped: {}",
                    dropped.message()
                );
            }
        }
    }

    fn run(&self, root: &Path, sends: &dyn Sends, body: SessionBody) -> Result<(), Error> {
        match body.op {
            SessionOp::Read { file } => Self::read(root, sends, &body.session, &file),
            SessionOp::Put { dir, files } => {
                let receiver = Receiver::new(root, &dir, files)?;
                self.receivers().insert(body.session, receiver);
                Ok(())
            }
            SessionOp::Piece {
                path,
                sha256,
                total_bytes,
                offset,
                data,
            } => {
                let session = body.session;
                let bytes = transcript::decode(&path, &data)?;
                let complete = {
                    let mut receivers = self.receivers();
                    let receiver = receivers.get_mut(&session).ok_or_else(|| {
                        Error::refused(format!(
                            "{session}: a piece before the `put` that names its files"
                        ))
                    })?;
                    receiver.piece(&path, &sha256, total_bytes, offset, &bytes)?;
                    receiver.complete()
                };
                if !complete {
                    return Ok(());
                }
                let receiver = self.receivers().remove(&session).ok_or_else(|| {
                    Error::internal("the receiver that just completed went missing")
                })?;
                let tree = receiver.finish()?;
                sends.send(Body::Session(SessionBody {
                    session,
                    op: done(root, &tree),
                }))
            }
            SessionOp::Abort { .. } => {
                self.receivers().remove(&body.session);
                Ok(())
            }
            SessionOp::Manifest { .. } | SessionOp::Done { .. } => Err(Error::refused(
                "a `manifest` or a `done` goes from a holder to its caller, never the other way",
            )),
        }
    }

    fn read(root: &Path, sends: &dyn Sends, session: &str, file: &str) -> Result<(), Error> {
        // The file the caller names, not one derived from a child: the caller read it off this holder's status and
        // then stopped the session, so by the time this frame arrives there is no child to ask.
        let tree = transcript::read_of_file(root, Path::new(file))?;
        let answer = |op: SessionOp| {
            sends.send(Body::Session(SessionBody {
                session: session.to_owned(),
                op,
            }))
        };
        answer(SessionOp::Manifest {
            dir: tree.dir.clone(),
            files: tree.files.clone(),
        })?;
        for held in &tree.files {
            for piece in
                transcript::pieces(&held.path, &transcript::bytes_of(root, &tree, &held.path)?)
            {
                answer(piece)?;
            }
        }
        answer(done(root, &tree))
    }
}

/// The answer that closes a transfer, naming the session file the caller starts the session on.
fn done(root: &Path, tree: &Tree) -> SessionOp {
    SessionOp::Done {
        have: true,
        file: tree
            .session_path(root)
            .map(|path| path.to_string_lossy().into_owned()),
        digest: Some(tree.digest()),
        detail: None,
    }
}

#[cfg(test)]
mod tests;
