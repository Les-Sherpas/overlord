#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! [`Routed`] and [`RemoteBackend`] driven by an in-process fake node: a real [`Uplink`] linked to the central's
//! [`Links`] over an in-process wire, whose frames a [`FakeHost`] plays as the node's session host would, reporting
//! each session's status in `event` frames. The scenarios are the fake session host's own (`rpc::fake`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::clock::FakeClock;
use overlord_db::{Db, testdb};
use overlord_node_proto::session::{SessionStatus, SpawnSpec, StreamingBehavior};
use overlord_node_proto::{
    Body, EventBody, HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps, SendMessage, SessionEvent,
    SpawnBody,
};

use super::{RemoteBackend, Routed};
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::Links;
use crate::node::placed::AfterStop;
use crate::node::uplink::{Dial, Probe, Uplink, UplinkConfig, UplinkSender};
use crate::node::wire::Wire;
use crate::profile::Profile;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::{Backend, BoxFuture};
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_host::{RpcHost, SessionHost};

const LAPTOP: &str = "laptop-work-fpwffdbk";

#[derive(Debug)]
struct ToCentral {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
}

impl Dial for ToCentral {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        Box::pin(async move { Ok::<_, Error>(node) })
    }
}

/// The fake node's `hello` and `load`: its session layer's level as `hello` says it.
#[derive(Debug)]
struct NodeProbe {
    session_layer: u32,
}

impl Probe for NodeProbe {
    fn hello(&self) -> HelloBody {
        HelloBody {
            majors: vec![MAJOR],
            caps: NodeCaps {
                nodes: 1,
                session_layer: self.session_layer,
            },
            host: HostFacts {
                os: "macos".to_owned(),
                arch: "aarch64".to_owned(),
                cpus: 8,
                memory_total_bytes: 1,
                disk_free_bytes: 1,
                tools: Vec::new(),
            },
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: 1,
            disk_free_bytes: 1,
            queue_len: 0,
        }
    }
}

/// Report `session`'s status as the node's next event of it.
async fn report(
    sender: &UplinkSender,
    host: &FakeHost,
    seqs: &mut BTreeMap<String, u64>,
    session: &str,
) {
    let Some(status) = host.status(session).await.unwrap().status else {
        return;
    };
    let seq = seqs.entry(session.to_owned()).or_default();
    *seq += 1;
    sender
        .send(Body::Event(EventBody {
            session: session.to_owned(),
            seq: *seq,
            event: SessionEvent::Status { status },
        }))
        .unwrap();
}

/// The fake node: each frame of the central's played on `host`, the node's home `/node/home`.
async fn play(mut uplink: Uplink, host: FakeHost) {
    let sender = uplink.sender();
    let mut seqs = BTreeMap::new();
    while let Some(frame) = uplink.recv().await {
        match frame.body {
            Body::Spawn(spawn) => {
                let session = spawn.spec.session.clone();
                let cwd = format!("/node/home/{}", spawn.replica);
                let label = spawn.spec.label.clone().unwrap_or_default();
                host.home(&session, &cwd, &label).await.unwrap();
                let spec = SpawnSpec {
                    cwd: Some(cwd),
                    ..spawn.spec
                };
                let _ = host.start(&spec).await;
                report(&sender, &host, &mut seqs, &session).await;
            }
            Body::Send(send) => {
                let session = send.session;
                let _ = match send.message {
                    SendMessage::Prompt {
                        text,
                        behavior,
                        images,
                    } => host.prompt(&session, &text, behavior, &images).await,
                    SendMessage::Notice { text } => host.notify(&session, &text).await,
                    SendMessage::Abort => host.abort(&session).await,
                    SendMessage::AskReply {
                        pid,
                        request,
                        reply,
                    } => host.answer(&session, pid, &request, &reply).await,
                };
            }
            Body::Stop(stop) => {
                host.stop(&stop.session).await.unwrap();
                // As the node does once no child runs: the placement waits on it.
                let seq = seqs.entry(stop.session.clone()).or_default();
                *seq += 1;
                sender
                    .send(Body::Event(EventBody {
                        session: stop.session,
                        seq: *seq,
                        event: SessionEvent::Status {
                            status: SessionStatus::not_running(None),
                        },
                    }))
                    .unwrap();
            }
            _ => {}
        }
    }
}

struct Rig {
    links: Arc<Links>,
    node_rpc: Arc<Mutex<FakeRpc>>,
    local_rpc: Arc<Mutex<FakeRpc>>,
    routed: Routed,
    node: tokio::task::JoinHandle<()>,
    /// What the node sends the central, beside what it plays.
    node_sender: UplinkSender,
}

/// Until `ready` holds, letting the node and the central run.
async fn until(mut ready: impl FnMut() -> bool) {
    for _ in 0..2_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never ready");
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

/// A rig whose node says `session_layer` in its `hello`.
async fn rig_with(session_layer: u32) -> Rig {
    let db = testdb();
    let code = issue(&db, LAPTOP, 100.0).unwrap();
    let pkcs8 = generate_key().unwrap();
    let node = redeem(
        &db,
        &code.code,
        &public_key(&pkcs8).unwrap(),
        "hub-instance",
        101.0,
    )
    .unwrap();
    let identity = NodeIdentity::new("http://central.test", node, &pkcs8).unwrap();
    let clock = FakeClock::new(1_000.0);
    let links = Links::new(Arc::new(clock.clone()));
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(ToCentral {
            links: Arc::clone(&links),
            db: Arc::new(Mutex::new(db)),
        }),
        Arc::new(NodeProbe { session_layer }),
        Arc::new(clock),
    );
    let node_rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let node_sender = uplink.sender();
    let node = tokio::spawn(play(uplink, FakeHost::of(Arc::clone(&node_rpc))));
    let local_rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let routed = Routed::new(
        Arc::new(FakeHost::of(Arc::clone(&local_rpc))),
        Arc::clone(&links),
    );
    let online = Arc::clone(&links);
    until(|| online.node_named(LAPTOP).is_some_and(|n| n.online)).await;
    Rig {
        links,
        node_rpc,
        local_rpc,
        routed,
        node,
        node_sender,
    }
}

#[tokio::test]
async fn a_node_s_session_starts_reports_takes_messages_and_stops_as_a_local_one_does() {
    let rig = rig().await;
    let backend = &rig.routed;
    backend.place("A", LAPTOP, "folders/a").await.unwrap();
    backend.home("A", "/central/w", "a home").await.unwrap();
    let mut start = layered("A");
    start.model = Some("m".to_owned());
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
        ["omp", "--mode", "rpc-ui", "--no-ui", "--model", "m"],
        "no central file"
    );
    assert_eq!(rig.node_rpc.lock().unwrap().specs[0]["label"], "a home");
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
        backend.set_model("A", "x", None).await.unwrap_err(),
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
    // The node took the stop and waits for the turn to end: its child still runs.
    rig.links.placed.stopping("A", AfterStop::Keep);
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
                status: SessionStatus::not_running(None),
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
