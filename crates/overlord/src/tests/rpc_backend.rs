//! The session host's `Backend` seam: [`OnRuntime`] hands every op to the inner backend and returns its answer or its
//! refusal untouched, and a backend that implements only the required ops refuses what it cannot do and falls back to a
//! follow-up prompt for a notice.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::Error;
use serde_json::Value;
use tokio::runtime::Handle;

use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::{Backend, BoxFuture, WatchStream};
use crate::rpc::fake::FakeHost;
use crate::rpc::on_runtime::OnRuntime;
use crate::rpc::supervisor::Quiet;
use crate::rpc::watch::WatchCursor;
use crate::rpc::{Foreground, StatusReply};
use overlord_node_proto::session::{AskReply, ImageContent, SpawnSpec, StreamingBehavior};

#[tokio::test]
async fn on_runtime_returns_each_ops_answer_and_each_refusal_of_the_inner_backend_unchanged() {
    let inner = FakeHost::new();
    let rpc = OnRuntime::new(Arc::new(inner.clone()), Handle::current());
    let dir = tempfile::tempdir().unwrap();
    let dir_text = dir.path().to_string_lossy().into_owned();
    rpc.home("A", &dir_text, "a").await.unwrap();
    rpc.rename("A", "b").await.unwrap();
    assert_eq!(
        rpc.homes().await.unwrap(),
        BTreeMap::from([("A".to_owned(), "b".to_owned())])
    );
    let mut spec = SpawnSpec::blank("A");
    spec.model = Some("p/m".to_owned());
    rpc.start(&spec).await.unwrap();
    let refused = rpc.start(&spec).await.unwrap_err();
    assert_eq!(refused.message(), "rpc A is still running (pid 501)");
    let status = rpc.status("A").await.unwrap();
    assert!(status.known && status.status.unwrap().running);
    assert_eq!(
        rpc.foreground("A").await.unwrap(),
        Some(Foreground {
            pid: 501,
            argv: ["omp", "--mode", "rpc-ui", "--no-ui", "--model", "p/m"]
                .map(String::from)
                .to_vec()
        })
    );
    rpc.set_model("A", "p/m2", Some("high")).await.unwrap();
    assert_eq!(rpc.fresh_session("A").await.unwrap(), "/s/A.jsonl.fresh");
    assert_eq!(rpc.move_session("A", &dir_text).await.unwrap(), dir_text);
    assert_eq!(
        rpc.command("A", &AgentCommand::GetState).await.unwrap(),
        serde_json::json!({ "model": { "provider": "p", "id": "m2" }, "thinkingLevel": "high" })
    );
    rpc.prompt("A", "hello", None, &[]).await.unwrap();
    rpc.notify("A", "[nudge]").await.unwrap();
    rpc.abort("A").await.unwrap();
    for (op, refusal) in [
        ("steer", rpc.steer("A", "left", &[]).await.unwrap_err()),
        (
            "answer",
            rpc.answer("A", 501, "ui-1", &AskReply::Cancelled)
                .await
                .unwrap_err(),
        ),
    ] {
        assert_eq!(
            refusal.message(),
            format!("the fake session host does not answer {op}")
        );
    }
    // Its watch answers with a hello, as the session host's does.
    let mut watch = rpc.watch("A", None).await.unwrap();
    assert!(matches!(
        watch.next().await,
        Some(crate::rpc::watch::WatchFrame::Hello { pid: 501, .. })
    ));
    assert_eq!(
        rpc.quiesce(Duration::from_secs(5)).await.unwrap(),
        Quiet {
            waited: Duration::ZERO,
            cut: Vec::new()
        }
    );
    assert_eq!(rpc.stop("A").await.unwrap(), None);
    assert_eq!(
        inner.rpc().calls,
        [
            "home A".to_owned(),
            "start A".to_owned(),
            "start A".to_owned(),
            "setModel A p/m2 high".to_owned(),
            "freshSession A".to_owned(),
            format!("move A {dir_text}"),
            "command A get_state".to_owned(),
            "prompt A hello".to_owned(),
            "prompt A [nudge]".to_owned(),
            "abort A".to_owned(),
            "quiesce".to_owned(),
            "stop A".to_owned(),
        ]
    );
}

#[tokio::test]
async fn on_runtime_runs_an_op_to_its_end_when_its_answer_is_dropped() {
    let inner = FakeHost::new();
    let rpc = OnRuntime::new(Arc::new(inner.clone()), Handle::current());
    drop(rpc.home("A", "/w", "a"));
    tokio::task::yield_now().await;
    assert_eq!(inner.rpc().calls, ["home A"]);
}

/// A backend with the required ops only: it records the prompts it takes and refuses the rest.
#[derive(Debug, Default)]
struct Bare {
    prompts: Mutex<Vec<(String, Option<StreamingBehavior>)>>,
}

fn nothing<T: Send + 'static>() -> BoxFuture<'static, T> {
    Box::pin(async { Err(Error::refused("bare backend")) })
}

impl Backend for Bare {
    fn home<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        nothing()
    }
    fn rename<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn start<'a>(&'a self, _: &'a SpawnSpec) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn stop<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        nothing()
    }
    fn stop_for_relaunch<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        nothing()
    }
    fn status<'a>(&'a self, _: &'a str) -> BoxFuture<'a, StatusReply> {
        nothing()
    }
    fn live_agents(&self) -> BoxFuture<'_, BTreeMap<String, Option<usize>>> {
        nothing()
    }
    fn prompt<'a>(
        &'a self,
        _: &'a str,
        text: &'a str,
        behavior: Option<StreamingBehavior>,
        _: &'a [ImageContent],
    ) -> BoxFuture<'a, ()> {
        self.prompts
            .lock()
            .unwrap()
            .push((text.to_owned(), behavior));
        Box::pin(async { Ok(()) })
    }
    fn foreground<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<Foreground>> {
        nothing()
    }
    fn set_model<'a>(&'a self, _: &'a str, _: &'a str, _: Option<&'a str>) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
        nothing()
    }
    fn command<'a>(&'a self, _: &'a str, _: &'a AgentCommand) -> BoxFuture<'a, Value> {
        nothing()
    }
    fn steer<'a>(&'a self, _: &'a str, _: &'a str, _: &'a [ImageContent]) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn abort<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn answer<'a>(&'a self, _: &'a str, _: u32, _: &'a str, _: &'a AskReply) -> BoxFuture<'a, ()> {
        nothing()
    }
    fn watch<'a>(&'a self, _: &'a str, _: Option<WatchCursor>) -> BoxFuture<'a, WatchStream> {
        nothing()
    }
}

#[tokio::test]
async fn a_backend_that_hosts_no_child_refuses_a_move_and_a_quiesce_and_carries_a_notice_as_a_follow_up()
 {
    let bare = Bare::default();
    assert_eq!(
        bare.move_session("A", "/w").await.unwrap_err().message(),
        "rpc A: this session host cannot move a session"
    );
    assert_eq!(
        bare.quiesce(Duration::from_secs(1))
            .await
            .unwrap_err()
            .message(),
        "this session host cannot stop its sessions for a restart"
    );
    assert_eq!(
        bare.restart().await.unwrap_err().message(),
        "this session host cannot restart overlord"
    );
    bare.notify("A", "[merge] done").await.unwrap();
    assert_eq!(
        *bare.prompts.lock().unwrap(),
        [("[merge] done".to_owned(), Some(StreamingBehavior::FollowUp))]
    );
}
