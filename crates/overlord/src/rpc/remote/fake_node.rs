#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! An in-process fake node for tests: a real [`Uplink`] linked to the central's [`Links`] over an in-process wire,
//! whose frames a [`FakeHost`] plays as the node's session host would, reporting each session's status in `event`
//! frames. No socket, no process.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::clock::FakeClock;
use overlord_db::Db;
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use overlord_node_proto::{
    Body, EventBody, HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps, SendMessage, SessionEvent,
};

use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::Links;
use crate::node::uplink::{Dial, Probe, Uplink, UplinkConfig, UplinkSender};
use crate::node::wire::Wire;
use crate::rpc::backend::{Backend, BoxFuture};
use crate::rpc::fake::{FakeHost, FakeRpc};

/// The free disk and memory every fake node reports, in bytes: over any default placement floor.
pub const FAKE_NODE_FREE_BYTES: u64 = 64 << 30;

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

/// The fake node's `hello` and `load`: the tools and the session layer's level its `hello` says.
#[derive(Debug)]
struct NodeProbe {
    tools: Vec<String>,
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
                memory_total_bytes: FAKE_NODE_FREE_BYTES,
                disk_free_bytes: FAKE_NODE_FREE_BYTES,
                tools: self.tools.clone(),
            },
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: FAKE_NODE_FREE_BYTES,
            disk_free_bytes: FAKE_NODE_FREE_BYTES,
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

/// A fake node linked to the central.
pub struct FakeNode {
    /// The central's uplinks, the fake node's among them.
    pub links: Arc<Links>,
    /// The node's own session host: what reached the node.
    pub rpc: Arc<Mutex<FakeRpc>>,
    /// What the node sends the central, beside what it plays.
    pub sender: UplinkSender,
    pub task: tokio::task::JoinHandle<()>,
}

/// Until `ready` holds, letting the node and the central run.
pub async fn until(mut ready: impl FnMut() -> bool) {
    for _ in 0..2_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never ready");
}

/// Enroll `name` in the central's registry `db` and link it, reporting `tools` and session layer 1; returns once it is
/// online.
pub async fn link_fake_node(db: Arc<Mutex<Db>>, name: &str, tools: &[&str]) -> FakeNode {
    link_fake_node_with(db, name, tools, 1).await
}

/// [`link_fake_node`] for a node whose `hello` says `session_layer`.
pub async fn link_fake_node_with(
    db: Arc<Mutex<Db>>,
    name: &str,
    tools: &[&str],
    session_layer: u32,
) -> FakeNode {
    let pkcs8 = generate_key().unwrap();
    let node = {
        let db = db.lock().unwrap();
        let code = issue(&db, name, 100.0).unwrap();
        redeem(
            &db,
            &code.code,
            &public_key(&pkcs8).unwrap(),
            "hub-instance",
            101.0,
        )
        .unwrap()
    };
    let identity = NodeIdentity::new("http://central.test", node, &pkcs8).unwrap();
    let clock = FakeClock::new(1_000.0);
    let links = Links::on_testdb(Arc::new(clock.clone()));
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(ToCentral {
            links: Arc::clone(&links),
            db,
        }),
        Arc::new(NodeProbe {
            tools: tools.iter().map(|t| (*t).to_owned()).collect(),
            session_layer,
        }),
        Arc::new(clock),
    );
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    let sender = uplink.sender();
    let task = tokio::spawn(play(uplink, FakeHost::of(Arc::clone(&rpc))));
    let online = Arc::clone(&links);
    until(|| online.node_named(name).is_some_and(|n| n.online)).await;
    FakeNode {
        links,
        rpc,
        sender,
        task,
    }
}
