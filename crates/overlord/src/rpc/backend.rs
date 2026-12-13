//! What the session host answers, one session per name. The
//! supervisor implements it in-process, the socket client over the socket, the fake session host in memory.
//!
//! TS's `watch` took a frame callback and resolved with the unwatch; here it resolves with a [`WatchStream`], and
//! dropping the stream is the unwatch.

use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use overlord_core::Error;
use overlord_node_proto::session::{Ask, AskReply, ImageContent, SpawnSpec, StreamingBehavior};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;

use super::agent_commands::AgentCommand;
use super::protocol::{Foreground, StatusReply};
use super::supervisor::Quiet;
use super::watch::{WatchCursor, WatchFrame};

/// A backend op's future: `Send`, so a server task can await it.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// The session host's ops (TS `RpcBackend` + `ChildControl`): the terminal-free half of `SessionHost`, and what overlordd's
/// API does to a child beyond it.
pub trait Backend: Send + Sync + fmt::Debug {
    /// Record `agent`'s home (`cwd`) and label before its first start.
    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()>;
    /// Every session's label, by session.
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>>;
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()>;
    /// Run the session's child as `spec` says.
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()>;
    /// Stop the session's child and drop its home and its temp directory, as the session ends: `None` once it exited,
    /// else why it did not (SIGKILL refused too).
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>>;
    /// [`Backend::stop`] before a start on the same session file: the session's temp directory stays for the
    /// conversation that resumes.
    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>>;
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply>;
    /// Each session whose child runs, with how many subagents (`task` children) its agent runs now as omp's agent mesh
    /// says; `None` when the host has no mesh or the mesh cannot be reached.
    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>>;
    /// A prompt; `behavior` queues it into a running turn, which the agent requires while the session streams.
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()>;
    /// One of overlordd's notices to the session's agent: run at once when it is idle, queued after its turn otherwise.
    /// The supervisor sends it over omp's IRC as `overlord` ([`crate::mesh`]); this default, and its fallback, is a
    /// follow-up prompt.
    fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        self.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>>;
    /// Switch the running child to the agent's `provider/id` (and `thinking` level, when given), in place: no restart.
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
    ) -> BoxFuture<'a, ()>;
    /// Move a settled child to a new session in place; the new session file. Refused mid-turn.
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String>;
    /// Move a settled child's session to `dir` in place (the agent's `/move`); the cwd it reads back. Refused mid-turn,
    /// and by a backend that cannot move one.
    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        let _ = dir;
        Box::pin(async move {
            Err(Error::refused(format!(
                "rpc {session}: this session host cannot move a session"
            )))
        })
    }
    /// The node `session` runs on, by name (its node badge); `None` for a session this machine runs, and from a
    /// backend that knows no node.
    fn node_of(&self, session: &str) -> Option<String> {
        let _ = session;
        None
    }
    /// The nodes linked to this central since it started, with their last `hello` and `load`; none from a backend
    /// that knows no node.
    fn nodes(&self) -> Vec<crate::node::link::LiveNode> {
        Vec::new()
    }
    /// The nodes' uplinks, which a session's move between holders runs over (`node::r#move`); `None` from a backend
    /// that knows no node.
    fn links(&self) -> Option<std::sync::Arc<crate::node::link::Links>> {
        None
    }
    /// Run `session` on the node named `node` from its first start, in `replica` (a path relative to the node's
    /// home): before its `home`. Refused for a node that is not online, and by a backend that knows no node.
    fn place<'a>(&'a self, session: &'a str, node: &'a str, replica: &'a str) -> BoxFuture<'a, ()> {
        let _ = (node, replica);
        Box::pin(async move {
            Err(Error::refused(format!(
                "rpc {session}: this session host runs sessions on this machine only"
            )))
        })
    }
    /// The session's ask for a machine change (`ask.session`, its own name), sent to the node it runs on as an
    /// `ask_approval`: the node's name once the node took it. Refused for a session that runs on no node, and by a
    /// backend that knows no node.
    fn ask_approval(&self, ask: overlord_node_proto::AskApprovalBody) -> BoxFuture<'_, String> {
        Box::pin(async move {
            Err(Error::refused(format!(
                "rpc {}: this session host runs sessions on this machine only, where no approval is asked",
                ask.session
            )))
        })
    }
    /// Forget `session`'s placement on a node: its spawn never reached a child (the home or the `spawn` refused).
    /// Refused while a child may run there. Nothing to do for a session not placed, and for a backend that knows no
    /// node.
    fn unplace<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        let _ = session;
        Box::pin(async { Ok(()) })
    }
    /// The node `node` was revoked: cut its uplink now, and park the sessions placed on it for good. Nothing to do for
    /// a backend that knows no node.
    fn unlink(&self, node: &overlord_node_proto::NodeId) {
        let _ = node;
    }
    /// Why `session` is parked, when its node went silent or was revoked; `None` for a session that is not, and from a
    /// backend that knows no node.
    fn parked(&self, session: &str) -> Option<crate::node::offline::Parked> {
        let _ = session;
        None
    }
    /// The user's choice for the parked `session` (wait, move or fail): its placement after it. Refused for a session
    /// that is not parked, and by a backend that knows no node.
    fn choose_offline<'a>(
        &'a self,
        session: &'a str,
        choice: crate::node::offline::OfflineChoice,
    ) -> BoxFuture<'a, crate::node::placed::PlacedView> {
        let _ = choice;
        Box::pin(async move {
            Err(Error::refused(format!(
                "rpc {session}: this session host runs sessions on this machine only"
            )))
        })
    }
    /// An upgrade's restart: wait for the quiet point (no tool call running), at most `bound`, then stop every child,
    /// keeping it for the next start; no child starts after it. Refused by a backend that hosts no child.
    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        let _ = bound;
        Box::pin(async {
            Err(Error::refused(
                "this session host cannot stop its sessions for a restart",
            ))
        })
    }
    /// The user's restart of overlordd: it stops every child at once, keeping each for the next start, and exits so its
    /// supervisor starts it again. Refused by a backend that hosts no child, and while an upgrade's restart runs.
    fn restart(&self) -> BoxFuture<'_, ()> {
        Box::pin(async { Err(Error::refused("this session host cannot restart overlord")) })
    }
    /// One allowlisted agent command to the running child: its response's `data`, verbatim.
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value>;
    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()>;
    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()>;
    /// Answer form `request` that child `pid` of `agent` raised.
    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()>;
    /// The child's agent events: one `hello`, the kept frames after `after`, then live ones until a `reset`. Resolves
    /// once the hello is queued; dropping the stream is the unwatch.
    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream>;
}

/// A watch: frames in order (one `hello`, the replay, live events, until a `reset`); dropping it is the unwatch.
pub struct WatchStream {
    rx: UnboundedReceiver<WatchFrame>,
    /// Whatever unwatches when dropped; held, never read.
    _guard: Box<dyn Send>,
}

impl WatchStream {
    /// The frames `rx` receives; `guard` is dropped with the stream.
    pub fn new(rx: UnboundedReceiver<WatchFrame>, guard: Box<dyn Send>) -> Self {
        WatchStream { rx, _guard: guard }
    }

    /// The next frame; `None` once the sender is gone.
    pub async fn next(&mut self) -> Option<WatchFrame> {
        self.rx.recv().await
    }
}

impl fmt::Debug for WatchStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WatchStream")
            .field("rx", &self.rx)
            .finish_non_exhaustive()
    }
}

/// Where the forms the children raise go (overlordd's ask store; nothing in a bare session host).
pub trait AskSink: Send + Sync + fmt::Debug {
    /// A form a child raised: Ok(None) kept until answered or withdrawn; Ok(Some(text)) refused: cancelled at once and
    /// the child steered with `text`; Err: cancelled at once (logged).
    fn raised(&self, ask: &Ask) -> Result<Option<String>, Error>;
    /// The agent withdrew the form (its own timeout, or the tool was aborted).
    fn withdrawn(&self, session: &str, pid: u32, request: &str);
    /// No form of that child can be answered any more: `Some((session, pid))` when it exited, `None` for every child
    /// (a host starting: no previous child's form survives).
    fn gone(&self, child: Option<(&str, u32)>);
}

/// No TS test file: the stream's own contract.
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// Sets its flag when dropped.
    struct Unwatch(Arc<AtomicBool>);

    impl Drop for Unwatch {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn a_stream_yields_its_frames_and_dropping_it_is_the_unwatch() {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let unwatched = Arc::new(AtomicBool::new(false));
        let mut stream = WatchStream::new(rx, Box::new(Unwatch(Arc::clone(&unwatched))));
        let reset = WatchFrame::Reset {
            reason: "x".to_owned(),
        };
        tx.send(reset.clone()).unwrap();
        assert_eq!(stream.next().await, Some(reset));
        assert!(!unwatched.load(Ordering::SeqCst));
        drop(stream);
        assert!(unwatched.load(Ordering::SeqCst));
        assert!(tx.is_closed());
    }
}
