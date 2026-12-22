//! overlordd's nodes as the daemon wires them: [`daemon::runtime`]'s session host and [`daemon::api_router`]'s router,
//! served by `axum::serve` over in-memory streams (no socket), and a real node [`Uplink`] that dials the router's
//! `/node/v1/uplink`. The node that links through the API is the node the session host lists and spawns on.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use futures_util::StreamExt as _;
use overlord_core::Error;
use overlord_core::clock::{Clock, FakeClock};
use overlord_node_proto::session::SpawnSpec;
use overlord_node_proto::{Body, HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps};
use tokio::io::DuplexStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::daemon;
use crate::daemon::events::DaemonEvents;
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::uplink::{Dial, Probe, Uplink, UplinkConfig};
use crate::node::wire::{Wire, node_wire};
use crate::rpc::backend::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::swarm::hooks::NoHooks;
use crate::tests::api_support::{Fixture, T0};

const LAPTOP: &str = "laptop-work-fpwffdbk";
const CENTRAL: &str = "http://127.0.0.1:7380";

/// The router's listener: each stream a node dials arrives here, from a loopback peer.
struct Streams(UnboundedReceiver<DuplexStream>);

impl axum::serve::Listener for Streams {
    type Io = DuplexStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (DuplexStream, SocketAddr) {
        match self.0.recv().await {
            Some(io) => (io, SocketAddr::from(([127, 0, 0, 1], 40_000))),
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        Ok(SocketAddr::from(([127, 0, 0, 1], 7380)))
    }
}

/// The node's dialer: a WebSocket client handshake over a fresh in-memory stream whose other end the router accepts.
#[derive(Debug)]
struct ToRouter {
    streams: UnboundedSender<DuplexStream>,
    clock: Arc<dyn Clock>,
}

impl Dial for ToRouter {
    fn dial<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Wire> {
        Box::pin(async move {
            let (node_end, router_end) = tokio::io::duplex(64 * 1024);
            self.streams
                .send(router_end)
                .map_err(|_| Error::Unavailable("the router stopped".to_owned()))?;
            let (socket, _) = tokio_tungstenite::client_async(url, node_end)
                .await
                .map_err(|e| Error::Unavailable(format!("uplink {url}: {e}")))?;
            let (sink, stream) = socket.split();
            Ok(node_wire(sink, stream, Arc::clone(&self.clock)))
        })
    }
}

#[derive(Debug)]
struct NodeProbe;

impl Probe for NodeProbe {
    fn hello(&self) -> HelloBody {
        HelloBody {
            version: None,
            majors: vec![MAJOR],
            caps: NodeCaps {
                self_upgrade: 0,
                nodes: 1,
                session_layer: 1,
                ask_approval: 1,
                exec: 1,
                session_move: 2,
                transcript_tail: 0,
                mesh_bridge: 0,
                exec_mode: 0,
            },
            host: HostFacts {
                os: "linux".to_owned(),
                arch: "x86_64".to_owned(),
                cpus: 4,
                memory_total_bytes: 1,
                disk_free_bytes: 1,
                tools: Vec::new(),
            },
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            upgrade: None,
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: 1,
            disk_free_bytes: 1,
            queue_len: 0,
            capabilities: Vec::new(),
            grants: Vec::new(),
            windows: Vec::new(),
            peers: Vec::new(),
            exec_mode: None,
        }
    }
}

/// Until `ready` holds, letting the router, the central's link and the node run; `what` names it when it never does.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..5_000 {
        if ready() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    panic!("{what}: never within 5 s");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_linked_through_the_apis_uplink_route_is_online_in_the_session_host_and_takes_its_spawn()
 {
    let fixture = Fixture::new();
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(T0));
    let open_db: Arc<dyn Fn() -> Result<overlord_db::Db, Error> + Send + Sync> = {
        let fixture_db = fixture.world.state_dir();
        let env = fixture.env.clone();
        Arc::new(move || overlord_db::Db::open(&overlord_db::path_in(&fixture_db), &env))
    };
    let local = Arc::new(FakeHost::of(Arc::new(Mutex::new(FakeRpc::new()))));
    let rt = daemon::runtime(
        &fixture.env,
        &clock,
        &open_db,
        Arc::new(NoHooks),
        local,
        DaemonEvents::new(),
    )
    .unwrap();
    let lavish = Arc::new(crate::lavish::Lavish::new(&fixture.env, Arc::clone(&clock)));
    let router = daemon::api_router(&rt, None, None, lavish, None, None)
        .unwrap()
        .router;
    let (streams, accepted) = unbounded_channel();
    // Dropped on any exit, a failed assertion included: aborts the router and the node with it.
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(async move {
        let _ = axum::serve(Streams(accepted), router).await;
    });

    let db = fixture.open_db();
    let code = issue(&db, LAPTOP, T0).unwrap();
    let pkcs8 = generate_key().unwrap();
    let node = redeem(
        &db,
        &code.code,
        &public_key(&pkcs8).unwrap(),
        "hub-instance",
        T0 + 1.0,
    )
    .unwrap();
    let mut uplink = Uplink::connect(
        UplinkConfig::new("ws://127.0.0.1:7380/node/v1/uplink"),
        Arc::new(NodeIdentity::new(CENTRAL, node, &pkcs8).unwrap()),
        Arc::new(ToRouter {
            streams,
            clock: Arc::clone(&clock),
        }),
        Arc::new(NodeProbe),
        Arc::clone(&clock),
    );
    let (took, mut spawns) = unbounded_channel();
    tasks.spawn(async move {
        while let Some(frame) = uplink.recv().await {
            if let Body::Spawn(spawn) = frame.body {
                let _ = took.send((spawn.spec.session, spawn.replica));
            }
        }
    });

    let backend = Arc::clone(&rt.rpc);
    until(
        "the node linked through the API's uplink route shows online in the session host's nodes()",
        || backend.nodes().iter().any(|n| n.name == LAPTOP && n.online),
    )
    .await;
    rt.rpc.place("A", LAPTOP, "folders/a").await.unwrap();
    let mut spec = SpawnSpec::blank("A");
    spec.env = crate::bind::session_layer("A", None, false, "/test/w", "ovl_a_test");
    rt.rpc.start(&spec).await.unwrap();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(5), spawns.recv())
            .await
            .expect("the node never received the spawn within 5 s"),
        Some(("A".to_owned(), "folders/a".to_owned())),
        "the spawn reached the node the API linked"
    );
    assert_eq!(rt.rpc.node_of("A").as_deref(), Some(LAPTOP));
}
