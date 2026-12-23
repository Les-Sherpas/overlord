#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! [`Routed`] and [`RemoteBackend`] driven by an in-process fake node ([`super::fake_node`]). The scenarios are the
//! fake session host's own (`rpc::fake`).

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::clock::FakeClock;
use overlord_db::testdb;
use overlord_node_proto::session::{SessionStatus, SpawnSpec, StreamingBehavior};
use overlord_node_proto::{AskApprovalBody, Body, EventBody, SessionEvent, SpawnBody};

use super::fake_node::{FakeCaps, link_fake_node_on, until};
use super::{RemoteBackend, Routed};
use crate::node::link::Links;
use crate::node::placed::AfterStop;
use crate::node::uplink::UplinkSender;
use crate::profile::Profile;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::Backend;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_host::{RpcHost, SessionHost};

const LAPTOP: &str = "laptop-work-fpwffdbk";

struct Rig {
    links: Arc<Links>,
    node_rpc: Arc<Mutex<FakeRpc>>,
    local_rpc: Arc<Mutex<FakeRpc>>,
    routed: Routed,
    node: tokio::task::JoinHandle<()>,
    /// What the node sends the central, beside what it plays.
    node_sender: UplinkSender,
    /// Every approval ask the central sent the node, in order.
    asks: Arc<Mutex<Vec<AskApprovalBody>>>,
}

/// A start of `session` with its session layer, as a session's start on this central gives it.
fn layered(session: &str) -> SpawnSpec {
    let mut spec = SpawnSpec::blank(session);
    spec.env = crate::bind::session_layer(
        session,
        Some(Profile::Worker),
        false,
        "/test/w",
        &format!("ovl_a_{session}"),
    );
    spec
}

async fn rig() -> Rig {
    rig_with(1).await
}

/// A rig whose node says `session_layer` in its `hello` and takes an approval ask.
async fn rig_with(session_layer: u32) -> Rig {
    rig_with_caps(FakeCaps {
        session_layer,
        ask_approval: 1,
        session_move: 2,
        exec: 1,
        transcript_tail: 1,
    })
    .await
}

/// A rig whose node reports exactly `caps` in its `hello`.
async fn rig_with_caps(caps: FakeCaps) -> Rig {
    let node = link_fake_node_on(
        Links::on_testdb(Arc::new(FakeClock::new(1_000.0))),
        Arc::new(Mutex::new(testdb())),
        LAPTOP,
        &[],
        caps,
    )
    .await;
    let local_rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let routed = Routed::new(
        Arc::new(FakeHost::of(Arc::clone(&local_rpc))),
        Arc::clone(&node.links),
    );
    Rig {
        links: node.links,
        node_rpc: node.rpc,
        local_rpc,
        routed,
        node: node.task,
        node_sender: node.sender,
        asks: node.asks,
    }
}

#[tokio::test]
async fn a_node_s_session_starts_reports_takes_messages_and_stops_as_a_local_one_does() {
    let rig = rig().await;
    let backend = &rig.routed;
    backend.place("A", LAPTOP, "folders/a").await.unwrap();
    backend.home("A", "/central/w", "a home").await.unwrap();
    let mut start = layered("A");
    start.model = Some("p/m:high".to_owned());
    start.thinking = Some("auto".to_owned());
    start.cwd = Some("/central/w".to_owned());
    start.append_system_prompt = vec!["/central/brief.md".to_owned()];
    let layer = start.env.clone();
    start.env.insert(
        "OVERLORD_URL".to_owned(),
        "http://127.0.0.1:7380".to_owned(),
    );
    start
        .env
        .insert("OMP_CENTRAL_ONLY".to_owned(), "central-secret".to_owned());
    backend.start(&start).await.unwrap();
    let links = Arc::clone(&rig.links);
    until(|| links.placed.get("A").and_then(|p| p.status).is_some()).await;
    let again = backend.start(&SpawnSpec::blank("A")).await.unwrap_err();
    assert_eq!(
        again.message(),
        format!("rpc A is still running on node {LAPTOP} (pid 501)")
    );
    let reply = backend.status("A").await.unwrap();
    assert!(reply.known);
    let status = reply.status.unwrap();
    assert_eq!(status.session.as_deref(), Some("/s/A.jsonl"));
    assert_eq!(
        status.cwd.as_deref(),
        Some("/node/home/folders/a"),
        "the replica, not the central's cwd"
    );
    assert_eq!(
        status.argv,
        [
            "omp",
            "--mode",
            "rpc-ui",
            "--no-ui",
            "--model",
            "p/m:high",
            "--thinking",
            "auto"
        ],
        "literal model and effort are independent; no central file"
    );
    assert_eq!(rig.node_rpc.lock().unwrap().specs[0]["label"], "a home");
    assert_eq!(rig.node_rpc.lock().unwrap().specs[0]["thinking"], "auto");
    assert_eq!(
        rig.node_rpc.lock().unwrap().specs[0]["env"],
        serde_json::to_value(&layer).unwrap(),
        "the session's layer reaches the node, nothing else of the central's environment (its URL included)"
    );
    assert_eq!(backend.foreground("A").await.unwrap().unwrap().pid, 501);
    assert_eq!(backend.homes().await.unwrap()["A"], "a home");
    assert_eq!(backend.live_agents().await.unwrap()["A"], None);
    assert_eq!(backend.node_of("A").as_deref(), Some(LAPTOP));

    backend.prompt("A", "hi", None, &[]).await.unwrap();
    backend.notify("A", "a notice").await.unwrap();
    backend.steer("A", "steer", &[]).await.unwrap();
    backend.abort("A").await.unwrap();
    for refused in [
        backend.set_model("A", "x", None, None).await.unwrap_err(),
        backend.fresh_session("A").await.map(|_| ()).unwrap_err(),
        backend
            .command("A", &AgentCommand::GetState)
            .await
            .map(|_| ())
            .unwrap_err(),
    ] {
        assert!(
            refused.message().contains("carries no frame"),
            "{}",
            refused.message()
        );
    }
    assert_eq!(backend.stop("A").await.unwrap(), None);
    assert!(!backend.status("A").await.unwrap().known);
    let node_rpc = Arc::clone(&rig.node_rpc);
    until(|| node_rpc.lock().unwrap().calls.last().map(String::as_str) == Some("stop A")).await;
    let links = Arc::clone(&rig.links);
    until(|| links.placed.get("A").is_none()).await;
    assert_eq!(
        rig.node_rpc.lock().unwrap().calls,
        [
            "home A",
            "start A",
            "prompt A hi",
            "prompt A a notice",
            "prompt A steer",
            "abort A",
            "stop A"
        ]
    );
    assert!(
        rig.local_rpc.lock().unwrap().calls.is_empty(),
        "nothing reached the local host"
    );
    rig.node.abort();
}

#[tokio::test]
async fn a_local_session_stays_local_and_its_pane_carries_no_node() {
    let rig = rig().await;
    rig.local_rpc.lock().unwrap().child("L");
    let host = RpcHost::new(Arc::new(rig.routed.clone()), Arc::new(Mutex::new(testdb())));
    assert_eq!(host.status("L").await.unwrap().unwrap().node, None);
    let refused = rig
        .routed
        .place("L", LAPTOP, "folders/l")
        .await
        .unwrap_err();
    assert!(
        refused
            .message()
            .contains("has a home on this machine already"),
        "{}",
        refused.message()
    );
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    rig.routed.home("A", "/w", "a").await.unwrap();
    let pane = host.status("A").await.unwrap().unwrap();
    assert_eq!(pane.node.as_deref(), Some(LAPTOP));
    assert_eq!(pane.session, None, "not started");
    let homes = rig.routed.homes().await.unwrap();
    assert_eq!(homes.keys().collect::<Vec<_>>(), ["A", "L"]);
    rig.routed
        .prompt("L", "local", Some(StreamingBehavior::FollowUp), &[])
        .await
        .unwrap();
    assert_eq!(rig.local_rpc.lock().unwrap().calls, ["prompt L local"]);
    assert_eq!(rig.routed.nodes()[0].name, LAPTOP);
    rig.node.abort();
}

#[tokio::test]
async fn a_stop_for_relaunch_keeps_the_placement_and_the_next_start_spawns_on_the_node_again() {
    let rig = rig().await;
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    rig.routed.home("A", "/w", "a").await.unwrap();
    rig.routed.start(&layered("A")).await.unwrap();
    let links = Arc::clone(&rig.links);
    until(|| links.placed.get("A").and_then(|p| p.status).is_some()).await;
    assert_eq!(rig.routed.stop_for_relaunch("A").await.unwrap(), None);
    until(|| links.placed.get("A").is_some_and(|p| p.stopping.is_none())).await;
    let placed = rig.links.placed.get("A").unwrap();
    assert_eq!(placed.node_name, LAPTOP);
    assert!(!placed.status.unwrap().running);
    rig.routed.start(&layered("A")).await.unwrap();
    let node_rpc = Arc::clone(&rig.node_rpc);
    until(|| node_rpc.lock().unwrap().calls.len() == 5).await;
    assert_eq!(
        rig.node_rpc.lock().unwrap().calls,
        ["home A", "start A", "stop A", "home A", "start A"]
    );
    rig.node.abort();
}

#[tokio::test]
async fn a_start_inside_the_stop_window_is_refused_until_the_node_reports_the_child_stopped() {
    let rig = rig().await;
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    rig.routed.home("A", "/w", "a").await.unwrap();
    rig.routed.start(&layered("A")).await.unwrap();
    let links = Arc::clone(&rig.links);
    until(|| links.placed.get("A").and_then(|p| p.status).is_some()).await;
    // Hold an acknowledged stop open until the exact child reports it has ended.
    let (claim, placed) = links.placed.claimed("A").unwrap();
    let stop = links
        .placed
        .begin_legacy_stop("A", claim, AfterStop::Keep)
        .unwrap();
    links
        .placed
        .with_stop("A", claim, stop.attempt(), || Ok(()))
        .unwrap();
    links
        .placed
        .acknowledge_stop("A", claim, stop.attempt())
        .unwrap();
    stop.admitted(1_000.0).unwrap();
    let refused = rig.routed.start(&SpawnSpec::blank("A")).await.unwrap_err();
    assert!(refused.message().contains("is stopping"), "{refused:?}");
    let refused = rig
        .routed
        .place("A", LAPTOP, "folders/a")
        .await
        .unwrap_err();
    assert!(refused.message().contains("is stopping"), "{refused:?}");
    rig.node_sender
        .send(Body::Event(EventBody {
            session: "A".to_owned(),
            seq: 1,
            event: SessionEvent::Status {
                status: SessionStatus::not_running(placed.status),
            },
        }))
        .unwrap();
    until(|| links.placed.get("A").is_some_and(|p| p.stopping.is_none())).await;
    rig.routed.start(&layered("A")).await.unwrap();
    let node_rpc = Arc::clone(&rig.node_rpc);
    until(|| node_rpc.lock().unwrap().calls.len() == 4).await;
    assert_eq!(
        rig.node_rpc.lock().unwrap().calls,
        ["home A", "start A", "home A", "start A"]
    );
    rig.node.abort();
}

#[tokio::test]
async fn a_captured_name_route_cannot_stop_a_same_node_replacement() {
    for after in [AfterStop::Forget, AfterStop::Keep] {
        let rig = rig().await;
        rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
        let (old_claim, old_placement) = rig.routed.remote_route("A").await.unwrap().unwrap();
        rig.links.placed.forget("A");
        rig.routed
            .place("A", LAPTOP, "folders/replacement")
            .await
            .unwrap();
        let error = rig
            .routed
            .remote
            .stop_on("A", old_claim, old_placement, after)
            .await
            .unwrap_err();

        assert!(matches!(error, Error::Refused { .. }));
        let replacement = rig.links.placed.get("A").unwrap();
        assert_eq!(replacement.replica, "folders/replacement");
        assert!(replacement.stopping.is_none());
        rig.node.abort();
    }
}

/// A running status, as a node reports one.
fn running() -> SessionStatus {
    SessionStatus {
        running: true,
        ready: true,
        session: Some("/s/x.jsonl".to_owned()),
        settled: Some(true),
        pid: Some(9),
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
    }
}

#[tokio::test]
async fn a_session_a_node_names_but_was_not_given_stays_on_this_machine() {
    let rig = rig().await;
    let report = |session: &str| {
        rig.node_sender
            .send(Body::Event(EventBody {
                session: session.to_owned(),
                seq: 1,
                event: SessionEvent::Status { status: running() },
            }))
            .unwrap();
    };
    // M before its first home, L between its stop and its next start: the node names both.
    report("M");
    rig.local_rpc.lock().unwrap().child("L");
    rig.routed.stop("L").await.unwrap();
    report("L");
    // A session the central placed comes after them: once its event landed, theirs were taken (and dropped).
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    report("A");
    let links = Arc::clone(&rig.links);
    until(|| links.placed.get("A").and_then(|p| p.status).is_some()).await;
    assert_eq!(rig.links.placed.get("M"), None);
    assert_eq!(rig.links.placed.get("L"), None);
    rig.routed.home("M", "/w", "m").await.unwrap();
    let mut spec = SpawnSpec::blank("M");
    spec.env
        .insert("OVERLORD_TOKEN".to_owned(), "central-secret".to_owned());
    rig.routed.start(&spec).await.unwrap();
    rig.routed.start(&SpawnSpec::blank("L")).await.unwrap();
    rig.routed.prompt("M", "hi", None, &[]).await.unwrap();
    assert_eq!(
        rig.local_rpc.lock().unwrap().calls,
        ["stop L", "home M", "start M", "start L", "prompt M hi"]
    );
    assert!(
        rig.node_rpc.lock().unwrap().calls.is_empty(),
        "no spawn reached the node"
    );
    rig.node.abort();
}

#[tokio::test]
async fn a_placement_that_meets_a_local_session_is_dropped_and_the_session_stays_local() {
    let rig = rig().await;
    rig.local_rpc.lock().unwrap().child("L").label = "local home".to_owned();
    let node = rig.links.node_named(LAPTOP).unwrap().id;
    // Placed, then given a home here by another path: this machine's home wins.
    rig.links
        .placed
        .place("L", &node, LAPTOP, "folders/l")
        .unwrap();
    rig.routed.prompt("L", "hi", None, &[]).await.unwrap();
    assert_eq!(rig.local_rpc.lock().unwrap().calls, ["prompt L hi"]);
    assert_eq!(
        rig.links.placed.get("L"),
        None,
        "the colliding placement is dropped"
    );
    assert_eq!(rig.routed.node_of("L"), None);
    let local_status = FakeHost::of(Arc::clone(&rig.local_rpc))
        .status("L")
        .await
        .unwrap()
        .status
        .unwrap();
    rig.links.placed.event(
        &node,
        LAPTOP,
        EventBody {
            session: "L".to_owned(),
            seq: 1,
            event: SessionEvent::Status {
                status: local_status,
            },
        },
    );
    assert_eq!(rig.routed.homes().await.unwrap()["L"], "local home");
    assert_eq!(rig.links.placed.get("L"), None);
    rig.links
        .placed
        .place("L", &node, LAPTOP, "folders/l")
        .unwrap();
    assert_eq!(rig.routed.live_agents().await.unwrap()["L"], Some(0));
    let status = rig.routed.status("L").await.unwrap();
    assert_eq!(status.status.unwrap().pid, Some(501));
    rig.routed.stop("L").await.unwrap();
    assert_eq!(
        rig.local_rpc.lock().unwrap().calls,
        ["prompt L hi", "stop L"]
    );
    assert!(
        rig.node_rpc.lock().unwrap().calls.is_empty(),
        "nothing reached the node"
    );
    rig.node.abort();
}

#[tokio::test]
async fn a_node_that_is_not_online_is_refused_node_unavailable() {
    let rig = rig().await;
    let refused = rig.routed.place("A", "box", "folders/a").await.unwrap_err();
    assert!(matches!(refused, Error::Unavailable(_)), "{refused:?}");
    assert!(
        refused
            .message()
            .starts_with("node_unavailable: node box is not online"),
        "{}",
        refused.message()
    );
    for replica in ["", "/abs", "../up", "a/../b"] {
        let refused = rig.routed.place("A", LAPTOP, replica).await.unwrap_err();
        assert!(
            refused.message().contains("relative to the node's home"),
            "{replica}: {}",
            refused.message()
        );
    }
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    // The node goes away: its uplink and every frame to it with it.
    rig.node.abort();
    let links = Arc::clone(&rig.links);
    until(|| links.node_named(LAPTOP).is_some_and(|n| !n.online)).await;
    let refused = rig.routed.prompt("A", "hi", None, &[]).await.unwrap_err();
    assert!(matches!(refused, Error::Unavailable(_)), "{refused:?}");
    assert!(
        refused.message().starts_with("node_unavailable:"),
        "{}",
        refused.message()
    );
    let unknown = RemoteBackend::new(Arc::clone(&rig.links));
    assert!(
        unknown
            .prompt("Z", "hi", None, &[])
            .await
            .unwrap_err()
            .message()
            .contains("not placed")
    );
    assert!(
        unknown
            .home("Z", "/w", "z")
            .await
            .unwrap_err()
            .message()
            .contains("not placed")
    );
    assert!(!unknown.status("Z").await.unwrap().known);
}

#[tokio::test]
async fn a_start_without_its_session_layer_never_reaches_the_node_and_the_node_refuses_such_a_spawn()
 {
    let rig = rig().await;
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    rig.routed.home("A", "/w", "a").await.unwrap();
    let refused = rig.routed.start(&SpawnSpec::blank("A")).await.unwrap_err();
    assert!(
        refused.message().starts_with(
            "A starts without OVERLORD_SESSION, OVERLORD_PROFILE, OVERLORD_KEY, OVERLORD_TOKEN: it would run with no Overlord extension (no merge guard) and no overlord MCP tool"
        ),
        "{}",
        refused.message()
    );
    // A central that sends one anyway (one older than the layer) hears the node's typed refusal, never a started child.
    let node = rig.links.node_named(LAPTOP).unwrap().id;
    let refused = rig
        .links
        .call(
            &node,
            Body::Spawn(SpawnBody {
                replica: "folders/a".to_owned(),
                ticket: None,
                spec: SpawnSpec::blank("A"),
            }),
        )
        .await
        .unwrap_err();
    assert!(
        refused
            .message()
            .contains("refused the spawn: malformed: A starts without OVERLORD_SESSION"),
        "{}",
        refused.message()
    );
    assert!(
        rig.node_rpc.lock().unwrap().calls.is_empty(),
        "no spawn ran on the node"
    );
    rig.routed.start(&layered("A")).await.unwrap();
    let node_rpc = Arc::clone(&rig.node_rpc);
    until(|| node_rpc.lock().unwrap().calls == ["home A", "start A"]).await;
    rig.node.abort();
}

/// `ask_approval`: a session placed on a node has its ask reach it; a session of the central, a parked session and a
/// node older than the ask are refused, and nothing reaches the node.
#[tokio::test]
async fn an_approval_ask_reaches_the_node_only_from_a_session_placed_on_it() {
    let rig = rig().await;
    let ask = |session: &str| AskApprovalBody {
        session: session.to_owned(),
        command: "sh -c 'apt-get install -y jq'".to_owned(),
        script_sha256: None,
        why: "the task needs jq".to_owned(),
    };
    let refused = rig.routed.ask_approval(ask("A")).await.unwrap_err();
    assert!(
        refused
            .message()
            .contains("runs on the central, not on a node"),
        "{}",
        refused.message()
    );
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    assert_eq!(rig.routed.ask_approval(ask("A")).await.unwrap(), LAPTOP);
    until(|| !rig.asks.lock().unwrap().is_empty()).await;
    let reached = rig.asks.lock().unwrap()[0].clone();
    assert_eq!(reached.session, "A");
    assert_eq!(reached.command, "sh -c 'apt-get install -y jq'");
    assert_eq!(reached.why, "the task needs jq");

    // A command or a why the card cannot show is refused here, before the frame leaves.
    let mut hidden = ask("A");
    hidden.command = "sh -c 'apt-get install -y jq\u{202e}'".to_owned();
    let refused = rig.routed.ask_approval(hidden).await.unwrap_err();
    assert!(
        refused.message().contains("U+202E"),
        "{}",
        refused.message()
    );
    assert_eq!(rig.asks.lock().unwrap().len(), 1, "nothing else reached it");

    // A parked session (its node went silent): no frame goes to a node that takes none until it is back.
    let id = rig.links.node_named(LAPTOP).unwrap().id;
    rig.links
        .placed
        .park_node(&id, crate::node::offline::ParkReason::Silent, 1_001.0);
    let refused = rig.routed.ask_approval(ask("A")).await.unwrap_err();
    assert!(
        refused.message().contains("is parked"),
        "{}",
        refused.message()
    );
    rig.links.placed.resume_node(&id);

    // A node older than the ask: refused, naming the update, rather than a frame it would refuse as malformed.
    let old = rig_with_caps(FakeCaps {
        session_layer: 1,
        ask_approval: 0,
        session_move: 0,
        exec: 0,
        transcript_tail: 0,
    })
    .await;
    old.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    let refused = old.routed.ask_approval(ask("A")).await.unwrap_err();
    assert!(
        refused.message().starts_with(&format!(
            "node {LAPTOP} runs an overlordd that takes no approval ask"
        )),
        "{}",
        refused.message()
    );
    assert!(old.asks.lock().unwrap().is_empty(), "nothing reached it");
    old.node.abort();
    rig.node.abort();
}

#[tokio::test]
async fn a_node_older_than_the_session_layer_is_sent_no_session_token() {
    let rig = rig_with(0).await;
    rig.routed.place("A", LAPTOP, "folders/a").await.unwrap();
    rig.routed.home("A", "/w", "a").await.unwrap();
    let refused = rig.routed.start(&layered("A")).await.unwrap_err();
    assert!(
        refused.message().starts_with(&format!(
            "node {LAPTOP} predates the session layer: it would not bind OVERLORD_URL"
        )),
        "{}",
        refused.message()
    );
    assert!(
        rig.node_rpc.lock().unwrap().calls.is_empty(),
        "no spawn, so no token, reached the node"
    );
    rig.node.abort();
}

#[test]
fn a_refused_start_says_where_the_node_stands_in_its_move_to_the_central_release() {
    use overlord_node_proto::{NodeUpgrade, NodeUpgradeState};

    use super::upgrade_progress;

    let at = |state, detail: Option<&str>| NodeUpgrade {
        state,
        version: "10.4.0".to_owned(),
        detail: detail.map(str::to_owned),
        at: 0.0,
    };
    assert_eq!(upgrade_progress(None), "it moves on its next connection");
    assert_eq!(
        upgrade_progress(Some(&at(NodeUpgradeState::Failed, Some("disk full")))),
        "its move to 10.4.0 failed: disk full"
    );
    assert_eq!(
        upgrade_progress(Some(&at(NodeUpgradeState::Failed, None))),
        "its move to 10.4.0 failed: no detail"
    );
    assert_eq!(
        upgrade_progress(Some(&at(NodeUpgradeState::Installing, None))),
        "installing 10.4.0"
    );
    assert_eq!(
        upgrade_progress(Some(&at(NodeUpgradeState::Restarting, None))),
        "restarting into 10.4.0"
    );
}

mod node_send_reply {
    use std::time::Duration;

    use overlord_core::exec::FakeExec;
    use overlord_testkit::World;
    use serde_json::{Value, json};
    use tokio::runtime::Handle;

    use super::*;
    use crate::api::verbs::{ChildVerbs, Verbs};
    use crate::notice::RecordingNotify;
    use crate::rpc::remote::reply::{Delivery, REPLY_MAX_BYTES, reply_target, send, send_waiting};

    /// `N` placed on the node with a running child (its status is event 1; agent events follow from 2).
    async fn running_session(rig: &Rig) {
        rig.routed.place("N", LAPTOP, "folders/n").await.unwrap();
        rig.node_sender
            .send(Body::Event(EventBody {
                session: "N".to_owned(),
                seq: 1,
                event: SessionEvent::Status { status: running() },
            }))
            .unwrap();
        let links = Arc::clone(&rig.links);
        until(|| links.placed.get("N").and_then(|p| p.status).is_some()).await;
    }

    fn agent_event(rig: &Rig, seq: u64, event: Value) {
        rig.node_sender
            .send(Body::Event(EventBody {
                session: "N".to_owned(),
                seq,
                event: SessionEvent::Agent {
                    pid: 9,
                    event: match event {
                        Value::Object(map) => map,
                        other => panic!("an agent event is an object, not {other}"),
                    },
                },
            }))
            .unwrap();
    }

    /// The user message carrying the prompt `send_to_n` sends: where its turn's reply starts.
    fn prompt_message_end() -> Value {
        json!({
            "type": "message_end",
            "messageId": "u1",
            "message": { "role": "user", "content": [{ "type": "text", "text": "which tables?" }] },
        })
    }

    fn assistant_message_end(text: &str) -> Value {
        json!({
            "type": "message_end",
            "messageId": "m1",
            "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] },
        })
    }

    /// Send `text` to N as `delivery` says, through a recording notify.
    async fn send_to_n(rig: &Rig, delivery: Delivery) -> Arc<RecordingNotify> {
        let notify = Arc::new(RecordingNotify::default());
        let reply_runtime =
            matches!(delivery, Delivery::Prompt { reply_to: Some(_) }).then(Handle::current);
        send(
            &rig.routed,
            notify.clone(),
            "N",
            "which tables?",
            delivery,
            reply_runtime.as_ref(),
        )
        .await
        .unwrap();
        notify
    }

    fn sent(notify: &RecordingNotify) -> Vec<(String, String)> {
        notify.sent.lock().unwrap().clone()
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    #[tokio::test]
    async fn a_node_reply_reaches_the_recipient_after_the_dispatched_verb_returns() {
        let rig = rig().await;
        running_session(&rig).await;
        let world = World::new();
        let host = Arc::new(rig.routed.clone());
        let verbs = ChildVerbs::with_exec(&world.env, Arc::new(FakeExec::new()), host);
        let sent = tokio::task::spawn_blocking(move || {
            let argv = ["node", "send", "N", "which tables?", "--reply-to", "A"].map(str::to_owned);
            verbs.run(&argv)
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            sent,
            json!({ "sent": "N", "node": LAPTOP, "reply_to": "A" })
        );

        // No answer exists until after ChildVerbs has joined the verb thread and its runtime has shut down.
        agent_event(&rig, 2, prompt_message_end());
        agent_event(&rig, 3, assistant_message_end("the tables are x and y"));
        agent_event(&rig, 4, json!({ "type": "agent_end" }));
        until(|| {
            rig.local_rpc.lock().unwrap().calls.iter().any(|call| {
                call == "prompt A [node-reply] N answered\nfrom N\n\nthe tables are x and y"
            })
        })
        .await;
        rig.node.abort();
    }

    #[tokio::test]
    async fn the_final_message_of_the_turn_reaches_the_sender_once_naming_the_node_session() {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: Some("A".to_owned()),
            },
        )
        .await;
        // A run that ends before the prompt reaches the agent is an earlier turn's: not the reply.
        agent_event(&rig, 2, assistant_message_end("an earlier answer"));
        agent_event(&rig, 3, json!({ "type": "agent_end", "messages": [] }));
        agent_event(&rig, 4, json!({ "type": "agent_start" }));
        agent_event(&rig, 5, prompt_message_end());
        agent_event(&rig, 6, assistant_message_end("let me look"));
        agent_event(&rig, 7, assistant_message_end("the tables are x and y"));
        agent_event(&rig, 8, json!({ "type": "agent_end", "messages": [] }));
        // The end observed twice (a replayed frame, a second turn) is not a second reply.
        agent_event(&rig, 9, json!({ "type": "agent_end", "messages": [] }));
        let sink = Arc::clone(&notify);
        until(|| !sent(&sink).is_empty()).await;
        settle().await;
        let sent = sent(&notify);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, "A");
        assert!(
            sent[0].1.contains("the tables are x and y"),
            "{}",
            sent[0].1
        );
        assert!(!sent[0].1.contains("let me look"), "{}", sent[0].1);
        assert!(!sent[0].1.contains("an earlier answer"), "{}", sent[0].1);
        assert!(sent[0].1.contains("from N"), "{}", sent[0].1);
        assert!(sent[0].1.contains("N answered"), "{}", sent[0].1);
        rig.node.abort();
    }

    #[tokio::test]
    async fn an_earlier_user_message_containing_the_prompt_does_not_start_its_turn() {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: Some("A".to_owned()),
            },
        )
        .await;
        agent_event(
            &rig,
            2,
            json!({ "type": "message_end", "message": { "role": "user", "content": "which tables? and which views?" } }),
        );
        agent_event(&rig, 3, assistant_message_end("an earlier answer"));
        agent_event(&rig, 4, json!({ "type": "agent_end" }));
        agent_event(&rig, 5, prompt_message_end());
        agent_event(&rig, 6, assistant_message_end("x and y"));
        agent_event(&rig, 7, json!({ "type": "agent_end" }));
        let sink = Arc::clone(&notify);
        until(|| !sent(&sink).is_empty()).await;
        assert!(
            sent(&notify)[0].1.contains("x and y"),
            "{:?}",
            sent(&notify)
        );
        rig.node.abort();
    }

    #[tokio::test]
    async fn a_turn_whose_prompt_is_never_seen_tells_the_sender_once_the_wait_passes() {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = Arc::new(RecordingNotify::default());
        send_waiting(
            &rig.routed,
            notify.clone(),
            "N",
            "which tables?",
            Delivery::Prompt {
                reply_to: Some("A".to_owned()),
            },
            Some(&Handle::current()),
            Duration::from_millis(300),
        )
        .await
        .unwrap();
        agent_event(
            &rig,
            2,
            assistant_message_end("an answer to something else"),
        );
        agent_event(&rig, 3, json!({ "type": "agent_end" }));
        let sink = Arc::clone(&notify);
        until(|| !sent(&sink).is_empty()).await;
        let sent = sent(&notify);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].1.contains("turn end was not seen"), "{}", sent[0].1);
        rig.node.abort();
    }

    #[tokio::test]
    async fn an_agent_end_that_carries_the_turn_s_messages_gives_their_last_assistant_text() {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: Some("A".to_owned()),
            },
        )
        .await;
        agent_event(
            &rig,
            2,
            json!({ "type": "agent_end", "messages": [
                { "role": "assistant", "content": "before the prompt" },
                { "role": "user", "content": "which tables?" },
                { "role": "assistant", "content": "first" },
                { "role": "assistant", "content": [{ "type": "text", "text": "last" }] },
            ] }),
        );
        let sink = Arc::clone(&notify);
        until(|| !sent(&sink).is_empty()).await;
        assert!(sent(&notify)[0].1.contains("last"));
        assert!(!sent(&notify)[0].1.contains("first"));
        assert!(!sent(&notify)[0].1.contains("before the prompt"));
        rig.node.abort();
    }

    #[tokio::test]
    async fn an_explicit_reply_to_overrides_the_caller_and_no_caller_means_no_reply() {
        assert_eq!(
            reply_target(Some("B"), Some("A")).unwrap().as_deref(),
            Some("B")
        );
        assert_eq!(reply_target(None, Some("A")).unwrap().as_deref(), Some("A"));
        assert_eq!(reply_target(None, None).unwrap(), None);
        assert!(reply_target(Some("  "), Some("A")).is_err());

        let rig = rig().await;
        running_session(&rig).await;
        let routed = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: reply_target(Some("B"), Some("A")).unwrap(),
            },
        )
        .await;
        let silent = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: reply_target(None, None).unwrap(),
            },
        )
        .await;
        agent_event(&rig, 2, prompt_message_end());
        agent_event(&rig, 3, assistant_message_end("M"));
        agent_event(&rig, 4, json!({ "type": "agent_end" }));
        let sink = Arc::clone(&routed);
        until(|| !sent(&sink).is_empty()).await;
        settle().await;
        assert_eq!(sent(&routed).len(), 1);
        assert_eq!(sent(&routed)[0].0, "B");
        assert_eq!(sent(&silent).len(), 0);
        rig.node.abort();
    }

    #[tokio::test]
    async fn a_notice_starts_no_turn_and_has_no_reply() {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = send_to_n(&rig, Delivery::Notice).await;
        agent_event(&rig, 2, assistant_message_end("M"));
        agent_event(&rig, 3, json!({ "type": "agent_end" }));
        settle().await;
        assert_eq!(sent(&notify).len(), 0);
        rig.node.abort();
    }

    #[tokio::test]
    async fn a_reply_over_the_limit_is_cut_with_a_note_saying_where_the_rest_is() {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: Some("A".to_owned()),
            },
        )
        .await;
        let long = "é".repeat(REPLY_MAX_BYTES);
        agent_event(&rig, 2, prompt_message_end());
        agent_event(&rig, 3, assistant_message_end(&long));
        agent_event(&rig, 4, json!({ "type": "agent_end" }));
        let sink = Arc::clone(&notify);
        until(|| !sent(&sink).is_empty()).await;
        let text = sent(&notify)[0].1.clone();
        assert!(!text.contains(&long));
        assert!(text.contains("[cut:"), "{}", &text[text.len() - 200..]);
        assert!(text.contains("N's transcript"));
        assert!(text.len() < REPLY_MAX_BYTES + 1024);
        rig.node.abort();
    }

    #[tokio::test]
    async fn a_child_that_stops_before_its_turn_ends_tells_the_sender_instead_of_leaving_it_waiting()
     {
        let rig = rig().await;
        running_session(&rig).await;
        let notify = send_to_n(
            &rig,
            Delivery::Prompt {
                reply_to: Some("A".to_owned()),
            },
        )
        .await;
        rig.node_sender
            .send(Body::Event(EventBody {
                session: "N".to_owned(),
                seq: 2,
                event: SessionEvent::Status {
                    status: SessionStatus::not_running(None),
                },
            }))
            .unwrap();
        let sink = Arc::clone(&notify);
        until(|| !sent(&sink).is_empty()).await;
        assert!(sent(&notify)[0].1.contains("turn end was not seen"));
        rig.node.abort();
    }
}
