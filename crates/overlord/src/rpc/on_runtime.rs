//! A [`Backend`] that runs child IO on overlordd's Tokio runtime. Each async verb runs on a runtime of its own
//! that ends with the verb (`cli::Handler::Async`): a child the supervisor spawned from there would have its pipes on
//! that runtime's driver and its reader tasks on its workers, both gone once the verb returns.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use serde_json::Value;
use tokio::runtime::Handle;

use super::agent_commands::AgentCommand;
use super::backend::{
    Backend, BoxFuture, ReassignChild, ReassignTarget, SecretCommand, WatchStream,
};
use super::protocol::{Foreground, StatusReply};
use super::supervisor::Quiet;
use super::watch::WatchCursor;
use crate::session_files::session::SessionModel;
use overlord_node_proto::session::{AskReply, ImageContent, SpawnSpec, StreamingBehavior};

/// `inner`, with child IO operations spawned on `handle`'s runtime.
#[derive(Debug, Clone)]
pub struct OnRuntime {
    inner: Arc<dyn Backend>,
    handle: Handle,
}

impl OnRuntime {
    pub fn new(inner: Arc<dyn Backend>, handle: Handle) -> OnRuntime {
        OnRuntime { inner, handle }
    }

    /// `op` run to its end on the runtime, whoever awaits it: dropping the answer's future does not cancel it.
    fn on<T: Send + 'static>(
        &self,
        op: impl Future<Output = Result<T, Error>> + Send + 'static,
    ) -> BoxFuture<'_, T> {
        let task = self.handle.spawn(op);
        Box::pin(async move { task.await.map_err(Error::internal)? })
    }

    fn inner(&self) -> Arc<dyn Backend> {
        Arc::clone(&self.inner)
    }
}

impl Backend for OnRuntime {
    fn reassign_target<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ReassignTarget> {
        self.inner.reassign_target(session)
    }

    fn remote_reassign_pid<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<u32>> {
        self.inner.remote_reassign_pid(session)
    }

    fn term_for_reassign<'a>(
        &'a self,
        session: &'a str,
        target: ReassignChild,
        timeout: Duration,
    ) -> BoxFuture<'a, u32> {
        // This only queues to and awaits the existing child-owning task on its runtime.
        self.inner.term_for_reassign(session, target, timeout)
    }

    fn home<'a>(&'a self, session: &'a str, cwd: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session, cwd, label) = (
            self.inner(),
            session.to_owned(),
            cwd.to_owned(),
            label.to_owned(),
        );
        self.on(async move { inner.home(&session, &cwd, &label).await })
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        let inner = self.inner();
        self.on(async move { inner.homes().await })
    }
    fn rename<'a>(&'a self, session: &'a str, label: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session, label) = (self.inner(), session.to_owned(), label.to_owned());
        self.on(async move { inner.rename(&session, &label).await })
    }
    fn start<'a>(&'a self, spec: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        let (inner, spec) = (self.inner(), spec.clone());
        self.on(async move { inner.start(&spec).await })
    }
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.stop(&session).await })
    }
    fn stop_for_relaunch<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<String>> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.stop_for_relaunch(&session).await })
    }
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, StatusReply> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.status(&session).await })
    }
    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        let inner = self.inner();
        self.on(async move { inner.live_agents().await })
    }
    fn prompt<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        let (inner, session, text, images) = (
            self.inner(),
            session.to_owned(),
            text.to_owned(),
            images.to_vec(),
        );
        let task = self
            .handle
            .spawn(async move { inner.prompt(&session, &text, behavior, &images).await });
        // A lost task can already have sent the prompt. Only the inner backend can prove it was not sent.
        Box::pin(async move {
            task.await
                .map_err(|e| Error::Unanswered(format!("prompt reply from session runtime: {e}")))?
        })
    }
    fn owner_review<'a>(
        &'a self,
        owner: &'a str,
        request: &'a overlord_node_proto::session::OwnerReviewRequest,
    ) -> BoxFuture<'a, String> {
        let (inner, owner, request) = (self.inner(), owner.to_owned(), request.clone());
        self.on(async move { inner.owner_review(&owner, &request).await })
    }
    fn node_owner_review<'a>(
        &'a self,
        owner: &'a str,
        request: &'a overlord_node_proto::session::OwnerReviewRequest,
        run_id: &'a str,
        expires_at_ms: u64,
    ) -> BoxFuture<'a, String> {
        let (inner, owner, request, run_id) = (
            self.inner(),
            owner.to_owned(),
            request.clone(),
            run_id.to_owned(),
        );
        let task = self.handle.spawn(async move {
            inner
                .node_owner_review(&owner, &request, &run_id, expires_at_ms)
                .await
        });
        // A lost runtime task may already have dispatched this run.
        Box::pin(async move {
            task.await.map_err(|e| {
                Error::Unanswered(format!("owner review reply from session runtime: {e}"))
            })?
        })
    }
    fn notify<'a>(&'a self, session: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session, text) = (self.inner(), session.to_owned(), text.to_owned());
        self.on(async move { inner.notify(&session, &text).await })
    }
    fn foreground<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.foreground(&session).await })
    }
    fn set_model<'a>(
        &'a self,
        session: &'a str,
        model: &'a str,
        thinking: Option<&'a str>,
        role: Option<&'a str>,
    ) -> BoxFuture<'a, SessionModel> {
        let (inner, session, model, thinking, role) = (
            self.inner(),
            session.to_owned(),
            model.to_owned(),
            thinking.map(str::to_owned),
            role.map(str::to_owned),
        );
        self.on(async move {
            inner
                .set_model(&session, &model, thinking.as_deref(), role.as_deref())
                .await
        })
    }
    fn fresh_session<'a>(&'a self, session: &'a str) -> BoxFuture<'a, String> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.fresh_session(&session).await })
    }
    fn move_session<'a>(&'a self, session: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        let (inner, session, dir) = (self.inner(), session.to_owned(), dir.to_owned());
        self.on(async move { inner.move_session(&session, &dir).await })
    }
    fn command<'a>(&'a self, session: &'a str, command: &'a AgentCommand) -> BoxFuture<'a, Value> {
        let (inner, session, command) = (self.inner(), session.to_owned(), command.clone());
        self.on(async move { inner.command(&session, &command).await })
    }
    fn secret<'a>(&'a self, session: &'a str, command: &'a SecretCommand) -> BoxFuture<'a, Value> {
        let (inner, session, command) = (self.inner(), session.to_owned(), command.clone());
        self.on(async move { inner.secret(&session, &command).await })
    }
    fn steer<'a>(
        &'a self,
        session: &'a str,
        text: &'a str,
        images: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        let (inner, session, text, images) = (
            self.inner(),
            session.to_owned(),
            text.to_owned(),
            images.to_vec(),
        );
        self.on(async move { inner.steer(&session, &text, &images).await })
    }
    fn abort<'a>(&'a self, session: &'a str) -> BoxFuture<'a, ()> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move { inner.abort(&session).await })
    }
    fn answer<'a>(
        &'a self,
        session: &'a str,
        pid: u32,
        request: &'a str,
        reply: &'a AskReply,
    ) -> BoxFuture<'a, ()> {
        let (inner, session, request, reply) = (
            self.inner(),
            session.to_owned(),
            request.to_owned(),
            reply.clone(),
        );
        self.on(async move { inner.answer(&session, pid, &request, &reply).await })
    }
    /// The inner stream stays on the runtime behind a relay: dropping the returned stream closes the relay's channel,
    /// which ends the relay there, and its drop of the inner stream unwatches there too.
    fn watch<'a>(
        &'a self,
        session: &'a str,
        after: Option<WatchCursor>,
    ) -> BoxFuture<'a, WatchStream> {
        let (inner, session) = (self.inner(), session.to_owned());
        self.on(async move {
            let mut stream = inner.watch(&session, after).await?;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        () = tx.closed() => return,
                        frame = stream.next() => match frame {
                            Some(frame) => {
                                if tx.send(frame).is_err() {
                                    return;
                                }
                            }
                            None => return,
                        },
                    }
                }
            });
            Ok(WatchStream::new(rx, Box::new(())))
        })
    }
    fn quiesce(&self, bound: Duration) -> BoxFuture<'_, Quiet> {
        let inner = self.inner();
        self.on(async move { inner.quiesce(bound).await })
    }
    fn restart(&self) -> BoxFuture<'_, ()> {
        let inner = self.inner();
        self.on(async move { inner.restart().await })
    }
}
