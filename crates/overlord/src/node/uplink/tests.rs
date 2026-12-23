#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The uplink against an in-process central: the test plays the central on the far end of each [`Wire`] the uplink
//! dials, on a fake clock.

use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::Error;
use overlord_core::clock::FakeClock;
use overlord_node_proto::enroll::{Challenge, ChallengeAnswer, ChallengeOffer, Handshake};
use overlord_node_proto::session::{
    OwnerReviewMethod, OwnerReviewReceipt, OwnerReviewVerdict, SessionStatus,
};
use overlord_node_proto::{
    AckBody, Body, ErrorCode, EventBody, Frame, FrameId, FrameType, HelloBody, HostFacts, LoadBody,
    MAJOR, NodeCaps, NodeId, OwnerReviewBody, SendBody, SendMessage, SessionEvent, decode,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{
    BACKOFF_FIRST, Dial, OWNER_REVIEW_FRAME_MAX_BYTES, Outbox, Probe, REVIEW_MAX_BYTES,
    REVIEW_MAX_FRAMES, REVIEW_REJECTION_MAX_FRAMES, ReviewProgress, Uplink, UplinkConfig,
};
use crate::node::channel::{CentralKey, Ephemeral, Side, sealed};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::wire::{PING_EVERY, SILENT_WITHIN, Wire, fake_node_socket};
use crate::rpc::backend::BoxFuture;

const NODE: &str = "nd_laptop";

/// Each dial hands the central's end of a fresh connection to the test; a dial while `refuse` holds fails.
#[derive(Debug)]
struct FakeDial {
    centrals: UnboundedSender<Wire>,
}

impl Dial for FakeDial {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, central) = Wire::pair();
        let sent = self.centrals.send(central);
        Box::pin(async move {
            sent.map_err(|_| Error::Unavailable("the test central is gone".to_owned()))?;
            Ok(node)
        })
    }
}

/// The same `hello` and `load` every time.
#[derive(Debug)]
struct FixedProbe;

impl Probe for FixedProbe {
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
                os: "macos".to_owned(),
                arch: "aarch64".to_owned(),
                cpus: 8,
                memory_total_bytes: 16 << 30,
                disk_free_bytes: 100 << 30,
                tools: vec!["brew".to_owned()],
            },
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            upgrade: None,
            sessions: Vec::new(),
            load_average: 0.5,
            memory_free_bytes: 8 << 30,
            disk_free_bytes: 100 << 30,
            queue_len: 0,
            capabilities: Vec::new(),
            grants: Vec::new(),
            windows: Vec::new(),
            peers: Vec::new(),
            exec_mode: None,
        }
    }
}

struct Node {
    uplink: Uplink,
    centrals: UnboundedReceiver<Wire>,
    clock: FakeClock,
    pkcs8: Vec<u8>,
    /// The key of the central the test plays: the node pins it on its first connection.
    central_key: CentralKey,
}

fn node() -> Node {
    node_dialled(|centrals, _| Arc::new(FakeDial { centrals }))
}

/// A node whose dials `dial` makes from where they hand the central's end and the node's clock.
fn node_dialled(dial: impl FnOnce(UnboundedSender<Wire>, &FakeClock) -> Arc<dyn Dial>) -> Node {
    let clock = FakeClock::new(1_000.0);
    let pkcs8 = generate_key().unwrap();
    let identity =
        NodeIdentity::new("http://central.test", NodeId(NODE.to_owned()), &pkcs8).unwrap();
    let (tx, centrals) = unbounded_channel();
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        dial(tx, &clock),
        Arc::new(FixedProbe),
        Arc::new(clock.clone()),
    );
    Node {
        uplink,
        centrals,
        clock,
        pkcs8,
        central_key: CentralKey::generate().unwrap(),
    }
}

/// Each dial is a WebSocket in memory ([`fake_node_socket`]) to a central whose server never answers a ping.
#[derive(Debug)]
struct NoPongDial {
    centrals: UnboundedSender<Wire>,
    clock: FakeClock,
}

impl Dial for NoPongDial {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, central, _pings) = fake_node_socket(Arc::new(self.clock.clone()), false);
        let sent = self.centrals.send(central);
        Box::pin(async move {
            sent.map_err(|_| Error::Unavailable("the test central is gone".to_owned()))?;
            Ok(node)
        })
    }
}

/// Let the uplink's tasks run until each waits, then until one of them sleeps on the clock. The test runtime has one
/// thread: a task woken by what the test did (a dropped connection, a refusal) reaches its next sleep within a few
/// yields, and the sleep it left behind (a handshake's, a heartbeat's) is gone by then.
async fn until_sleeping(clock: &FakeClock) {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    for _ in 0..1_000 {
        if clock.sleepers() > 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the uplink never slept on the clock");
}

/// The central's end of one connection.
struct Central {
    wire: Wire,
    sent: u64,
}

impl Central {
    /// Run the sealed handshake as the central holding `key`: the node's answer, checked against its key `pkcs8`, and
    /// the central's end sealed from then on.
    async fn challenge(wire: Wire, pkcs8: &[u8], key: &CentralKey) -> (Central, ChallengeAnswer) {
        let (wire, answer, handshake, ephemeral) = offered(wire, key).await;
        let node_key = URL_SAFE_NO_PAD
            .decode(public_key(pkcs8).unwrap().0)
            .unwrap();
        let signature = URL_SAFE_NO_PAD.decode(&answer.signature.0).unwrap();
        UnparsedPublicKey::new(&ED25519, node_key)
            .verify(&handshake.node_signed_bytes(), &signature)
            .expect("the node signs the handshake with its key");
        wire.send(serde_json::to_string(&key.accept(&handshake)).unwrap());
        let keys = ephemeral
            .agree(&handshake.node_ephemeral, &handshake, Side::Central)
            .unwrap();
        let central = Central {
            wire: sealed(wire, keys),
            sent: 0,
        };
        (central, answer)
    }

    /// Accept the node's next connection, acknowledging its frames through `through`.
    async fn accept(node: &mut Node, through: u64) -> Central {
        let wire = node.centrals.recv().await.unwrap();
        let (mut central, answer) = Central::challenge(wire, &node.pkcs8, &node.central_key).await;
        assert_eq!(answer.node, NodeId(NODE.to_owned()));
        central.send(Body::Ack(AckBody { through }));
        central
    }

    fn send(&mut self, body: Body) -> u64 {
        self.sent += 1;
        let frame = Frame::new(
            FrameId(format!("c{}", self.sent)),
            self.sent,
            NodeId(NODE.to_owned()),
            body,
        );
        self.wire.send(serde_json::to_string(&frame).unwrap());
        self.sent
    }

    async fn frame(&mut self) -> Frame {
        decode(&self.wire.rx.recv().await.expect("the node sends a frame")).unwrap()
    }

    /// The next `n` frames: their `t` and `seq`.
    async fn frames(&mut self, n: usize) -> Vec<(FrameType, u64)> {
        let mut seen = Vec::new();
        for _ in 0..n {
            let frame = self.frame().await;
            seen.push((frame.body.frame_type(), frame.seq));
        }
        seen
    }
}

/// Offer a sealed challenge as the central holding `key`: the raw wire, the node's answer, the handshake it answered
/// and the central's ephemeral key for it.
async fn offered(
    mut wire: Wire,
    key: &CentralKey,
) -> (Wire, ChallengeAnswer, Handshake, Ephemeral) {
    let ephemeral = Ephemeral::generate().unwrap();
    let offer = ChallengeOffer {
        v: MAJOR,
        challenge: Challenge(URL_SAFE_NO_PAD.encode([7_u8; 32])),
        ephemeral: Some(ephemeral.public().clone()),
        central_key: Some(key.public().clone()),
    };
    wire.send(serde_json::to_string(&offer).unwrap());
    let answer: ChallengeAnswer = serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
    let handshake = Handshake {
        node: answer.node.clone(),
        challenge: offer.challenge,
        central_ephemeral: ephemeral.public().clone(),
        node_ephemeral: answer.ephemeral.clone().expect("the node answers sealed"),
        central_key: key.public().clone(),
    };
    (wire, answer, handshake, ephemeral)
}

/// The node's end of `wire` closed without its uplink taking any frame: it ends its connection.
async fn refused_by_node(wire: &mut Wire) {
    assert_eq!(wire.rx.recv().await, None, "the node closes the connection");
}

/// The node pinned `key` before its first connection, as `node join` does with a central that sends its key.
fn pinned_node(key: &CentralKey) -> Node {
    let clock = FakeClock::new(1_000.0);
    let pkcs8 = generate_key().unwrap();
    let identity = NodeIdentity::new("http://central.test", NodeId(NODE.to_owned()), &pkcs8)
        .unwrap()
        .with_central_key(key.public().clone());
    let (tx, centrals) = unbounded_channel();
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(FakeDial { centrals: tx }),
        Arc::new(FixedProbe),
        Arc::new(clock.clone()),
    );
    Node {
        uplink,
        centrals,
        clock,
        pkcs8,
        central_key: CentralKey::generate().unwrap(),
    }
}

#[tokio::test]
async fn a_node_with_a_pinned_key_refuses_a_legacy_offer_and_tries_again() {
    let key = CentralKey::generate().unwrap();
    let mut node = pinned_node(&key);
    let mut wire = node.centrals.recv().await.unwrap();
    let legacy = ChallengeOffer {
        v: MAJOR,
        challenge: Challenge(URL_SAFE_NO_PAD.encode([7_u8; 32])),
        ephemeral: None,
        central_key: None,
    };
    wire.send(serde_json::to_string(&legacy).unwrap());
    refused_by_node(&mut wire).await;
    until_sleeping(&node.clock).await;
    node.clock.advance(BACKOFF_FIRST);
    let wire = node.centrals.recv().await.unwrap();
    let (mut central, _) = Central::challenge(wire, &node.pkcs8, &key).await;
    central.send(Body::Ack(AckBody { through: 0 }));
    assert_eq!(
        central.frames(1).await[0].0,
        FrameType::Hello,
        "the central holding the pinned key links it"
    );
    assert_eq!(node.uplink.sender().refused(), None);
}

#[tokio::test]
async fn a_node_refuses_a_central_presenting_or_signing_with_another_key_than_the_pinned_one() {
    let key = CentralKey::generate().unwrap();
    let mut node = pinned_node(&key);
    let impostor = CentralKey::generate().unwrap();
    // Presenting its own key: the node does not even answer.
    let mut wire = node.centrals.recv().await.unwrap();
    let ephemeral = Ephemeral::generate().unwrap();
    let offer = ChallengeOffer {
        v: MAJOR,
        challenge: Challenge(URL_SAFE_NO_PAD.encode([7_u8; 32])),
        ephemeral: Some(ephemeral.public().clone()),
        central_key: Some(impostor.public().clone()),
    };
    wire.send(serde_json::to_string(&offer).unwrap());
    refused_by_node(&mut wire).await;

    // Presenting the pinned key but signing with its own: the node closes instead of linking.
    until_sleeping(&node.clock).await;
    node.clock.advance(BACKOFF_FIRST);
    let wire = node.centrals.recv().await.unwrap();
    let (wire, _, handshake, ephemeral) = offered(wire, &key).await;
    wire.send(serde_json::to_string(&impostor.accept(&handshake)).unwrap());
    let keys = ephemeral
        .agree(&handshake.node_ephemeral, &handshake, Side::Central)
        .unwrap();
    let mut central = Central {
        wire: sealed(wire, keys),
        sent: 0,
    };
    central.send(Body::Ack(AckBody { through: 0 }));
    assert_eq!(
        central.wire.rx.recv().await,
        None,
        "the node never says hello"
    );
    assert_eq!(node.uplink.sender().refused(), None, "it tries again");
}

#[tokio::test]
async fn a_node_enrolled_before_central_keys_pins_the_first_one_it_sees_and_refuses_another_after()
{
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("node-identity.json");
    let pkcs8 = generate_key().unwrap();
    NodeIdentity::new("http://central.test", NodeId(NODE.to_owned()), &pkcs8)
        .unwrap()
        .save(&path)
        .unwrap();
    let identity = NodeIdentity::load(&path).unwrap();
    assert_eq!(identity.central_key(), None);
    let clock = FakeClock::new(1_000.0);
    let (tx, mut centrals) = unbounded_channel();
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::new(identity),
        Arc::new(FakeDial { centrals: tx }),
        Arc::new(FixedProbe),
        Arc::new(clock.clone()),
    );
    let first = CentralKey::generate().unwrap();
    let wire = centrals.recv().await.unwrap();
    let (mut central, _) = Central::challenge(wire, &pkcs8, &first).await;
    central.send(Body::Ack(AckBody { through: 0 }));
    assert_eq!(central.frames(1).await[0].0, FrameType::Hello);
    assert_eq!(
        NodeIdentity::load(&path).unwrap().central_key().as_ref(),
        Some(first.public()),
        "the key is pinned on disk"
    );

    drop(central);
    let other = CentralKey::generate().unwrap();
    let mut refused = None;
    for _ in 0..10 {
        until_sleeping(&clock).await;
        if let Ok(wire) = centrals.try_recv() {
            refused = Some(wire);
            break;
        }
        clock.advance(BACKOFF_FIRST);
    }
    let mut wire = refused.expect("the node dials again");
    let ephemeral = Ephemeral::generate().unwrap();
    let offer = ChallengeOffer {
        v: MAJOR,
        challenge: Challenge(URL_SAFE_NO_PAD.encode([7_u8; 32])),
        ephemeral: Some(ephemeral.public().clone()),
        central_key: Some(other.public().clone()),
    };
    wire.send(serde_json::to_string(&offer).unwrap());
    refused_by_node(&mut wire).await;
    assert_eq!(
        NodeIdentity::load(&path).unwrap().central_key().as_ref(),
        Some(first.public()),
        "a pinned key never changes"
    );
    drop(uplink);
}

fn event(session: &str, seq: u64) -> Body {
    Body::Event(EventBody {
        session: session.to_owned(),
        seq,
        event: SessionEvent::Status {
            status: SessionStatus {
                running: true,
                ready: true,
                session: None,
                settled: Some(true),
                pid: Some(4242),
                argv: Vec::new(),
                asking: false,
                cwd: None,
                context: None,
                compacting: false,
                composer_predictions: false,
                failed: None,
            },
        },
    })
}

#[tokio::test]
async fn the_node_answers_the_challenge_with_its_key_then_says_hello_then_load_every_15_s() {
    let mut node = node();
    let mut central = Central::accept(&mut node, 0).await;
    let hello = central.frame().await;
    assert_eq!(hello.v, MAJOR);
    assert_eq!(hello.node, NodeId(NODE.to_owned()));
    assert_eq!(hello.seq, 1);
    let Body::Hello(body) = hello.body else {
        panic!("the first frame is hello: {hello:?}");
    };
    assert_eq!(body, FixedProbe.hello());
    assert_eq!(central.frames(1).await, [(FrameType::Load, 2)]);
    until_sleeping(&node.clock).await;
    node.clock.advance(Duration::from_secs(14));
    tokio::task::yield_now().await;
    assert!(central.wire.rx.try_recv().is_err(), "no load before 15 s");
    node.clock.advance(Duration::from_secs(1));
    assert_eq!(central.frames(1).await, [(FrameType::Load, 3)]);
    until_sleeping(&node.clock).await;
    node.clock.advance(Duration::from_secs(15));
    assert_eq!(central.frames(1).await, [(FrameType::Load, 4)]);
}

#[tokio::test]
async fn after_a_dropped_connection_the_outbox_replays_from_the_last_ack_with_no_duplicate_seq() {
    let mut node = node();
    let mut central = Central::accept(&mut node, 0).await;
    assert_eq!(
        central.frames(2).await,
        [(FrameType::Hello, 1), (FrameType::Load, 2)]
    );
    assert_eq!(node.uplink.send(event("A", 1)).unwrap(), 3);
    assert_eq!(node.uplink.send(event("A", 2)).unwrap(), 4);
    assert_eq!(node.uplink.send(event("A", 3)).unwrap(), 5);
    assert_eq!(
        central.frames(3).await,
        [
            (FrameType::Event, 3),
            (FrameType::Event, 4),
            (FrameType::Event, 5)
        ]
    );
    // The central took 1 to 4 and acknowledged through 3; its ack of 4 and frame 5 are lost with the connection.
    central.send(Body::Ack(AckBody { through: 3 }));
    drop(central);
    until_sleeping(&node.clock).await;
    node.clock.advance(Duration::from_secs(1));
    let mut central = Central::accept(&mut node, 4).await;
    // `hello` first, then what the outbox held after the central's ack, then live frames: 4 is never sent again.
    assert_eq!(
        central.frames(3).await,
        [
            (FrameType::Hello, 6),
            (FrameType::Event, 5),
            (FrameType::Load, 7)
        ]
    );
    central.send(Body::Ack(AckBody { through: 7 }));
    node.uplink.send(event("A", 4)).unwrap();
    assert_eq!(central.frames(1).await, [(FrameType::Event, 8)]);
    drop(central);
    until_sleeping(&node.clock).await;
    node.clock.advance(Duration::from_secs(1));
    // The central took nothing past 7: 8 comes again with its own seq, after the hello.
    let mut central = Central::accept(&mut node, 7).await;
    assert_eq!(
        central.frames(3).await,
        [
            (FrameType::Hello, 9),
            (FrameType::Event, 8),
            (FrameType::Load, 10)
        ]
    );
}

#[tokio::test]
async fn a_fresh_node_and_a_central_that_forgot_number_the_held_frames_after_its_ack() {
    let mut node = node();
    // Pushed before the first connection: numbered from the central's ack, which knows this node from an earlier run.
    node.uplink.send(event("A", 1)).unwrap();
    let mut central = Central::accept(&mut node, 41).await;
    assert_eq!(
        central.frames(3).await,
        [
            (FrameType::Hello, 43),
            (FrameType::Event, 42),
            (FrameType::Load, 44)
        ]
    );
    node.uplink.send(event("A", 2)).unwrap();
    assert_eq!(central.frames(1).await, [(FrameType::Event, 45)]);
    central.send(Body::Ack(AckBody { through: 44 }));
    drop(central);
    until_sleeping(&node.clock).await;
    node.clock.advance(Duration::from_secs(1));
    // A restarted central knows nothing of 45 or of the ack it sent: the held frame takes the seq after its ack.
    let mut central = Central::accept(&mut node, 0).await;
    assert_eq!(
        central.frames(3).await,
        [
            (FrameType::Hello, 2),
            (FrameType::Event, 1),
            (FrameType::Load, 3)
        ]
    );
}

#[tokio::test]
async fn the_central_s_frames_are_taken_once_acknowledged_and_handed_on() {
    let mut node = node();
    let mut central = Central::accept(&mut node, 0).await;
    central.frames(2).await;
    let send = Body::Send(SendBody {
        session: "A".to_owned(),
        message: SendMessage::Notice {
            text: "hi".to_owned(),
        },
    });
    let seq = central.send(send.clone());
    let taken = node.uplink.recv().await.unwrap();
    assert_eq!(taken.body, send);
    let ack = central.frame().await;
    assert_eq!(ack.body, Body::Ack(AckBody { through: seq }));
    // The same frame again within the connection is dropped; a frame the node cannot read is refused.
    central.wire.send(
        serde_json::to_string(&Frame::new(
            FrameId("c1".to_owned()),
            seq,
            NodeId(NODE.to_owned()),
            send,
        ))
        .unwrap(),
    );
    central.wire.send(
        "{\"v\":1,\"id\":\"c9\",\"seq\":9,\"node\":\"nd_laptop\",\"t\":\"teleport\",\"body\":{}}"
            .to_owned(),
    );
    let refused = central.frame().await;
    let Body::Error(error) = refused.body else {
        panic!("an unknown t is refused: {refused:?}");
    };
    assert_eq!(error.code, ErrorCode::UnknownType);
    assert_eq!(error.of, Some(FrameId("c9".to_owned())));
    // A frame that goes from node to central is refused too, not handed on.
    central.send(event("A", 1));
    let refused = central.frame().await;
    let Body::Error(error) = refused.body else {
        panic!("an event from the central is refused: {refused:?}");
    };
    assert_eq!(error.code, ErrorCode::Malformed);
    assert!(node.uplink.inbound.try_recv().is_err());
    // An ack of the central's empties the outbox through it.
    assert!(node.uplink.pending() > 0);
    central.send(Body::Ack(AckBody { through: 100 }));
    for _ in 0..100 {
        if node.uplink.pending() == 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(node.uplink.pending(), 0);
}

#[tokio::test]
async fn a_network_drop_or_another_refusal_backs_off_doubling_up_to_the_cap() {
    let mut node = node();
    let wire = node.centrals.recv().await.unwrap();
    let (mut central, answer) = Central::challenge(wire, &node.pkcs8, &node.central_key).await;
    assert_eq!(answer.node.0, NODE);
    central.send(Body::Error(overlord_node_proto::ErrorBody {
        code: ErrorCode::VersionUnsupported,
        of: None,
        majors: vec![MAJOR + 1],
        detail: "the central speaks 2".to_owned(),
    }));
    // 1 s, then 2 s, then 4 s between attempts.
    for wait in [1, 2, 4] {
        until_sleeping(&node.clock).await;
        node.clock.advance(Duration::from_millis(wait * 1000 - 1));
        tokio::task::yield_now().await;
        assert!(
            node.centrals.try_recv().is_err(),
            "no attempt before {wait} s"
        );
        node.clock.advance(Duration::from_millis(1));
        let wire = node.centrals.recv().await.unwrap();
        // This central offers no challenge and closes, as a dropped network does: the attempt fails.
        drop(wire);
    }
    assert_eq!(node.uplink.sender().refused(), None);
}

#[tokio::test]
async fn an_unauthenticated_refusal_stops_the_uplink_for_good() {
    let mut node = node();
    let wire = node.centrals.recv().await.unwrap();
    let (mut central, _) = Central::challenge(wire, &node.pkcs8, &node.central_key).await;
    central.send(Body::Error(overlord_node_proto::ErrorBody {
        code: ErrorCode::Unauthenticated,
        of: None,
        majors: Vec::new(),
        detail: "no key of an enrolled node signed this challenge".to_owned(),
    }));
    assert_eq!(
        node.uplink.recv().await,
        None,
        "the uplink stops: no more frames"
    );
    let why = node.uplink.sender().refused().expect("the refusal is kept");
    assert!(why.contains("unauthenticated"), "{why}");
    node.clock.advance(Duration::from_secs(3_600));
    assert!(
        node.centrals.recv().await.is_none(),
        "the driver is gone: it never dials again"
    );
    let exit = crate::node::run::stopped(Some(why)).unwrap_err();
    assert!(exit.message().contains("revoked"), "{exit:?}");
    assert!(crate::node::run::stopped(None).is_ok());
}

/// The central's end goes silent without a close (no pong, no frame): 30 s after its last word the node drops the
/// connection and dials again, its frames still held for the next one.
#[tokio::test]
async fn a_central_that_misses_its_pongs_is_dropped_and_dialled_again() {
    let mut node = node_dialled(|centrals, clock| {
        Arc::new(NoPongDial {
            centrals,
            clock: clock.clone(),
        })
    });
    let mut central = Central::accept(&mut node, 0).await;
    assert_eq!(
        central.frames(2).await,
        [(FrameType::Hello, 1), (FrameType::Load, 2)]
    );
    until_sleeping(&node.clock).await;
    node.clock.advance(PING_EVERY);
    assert_eq!(central.frames(1).await, [(FrameType::Load, 3)]);
    until_sleeping(&node.clock).await;
    node.clock.advance(
        SILENT_WITHIN
            .saturating_sub(PING_EVERY)
            .saturating_sub(Duration::from_secs(1)),
    );
    until_sleeping(&node.clock).await;
    assert!(
        node.centrals.try_recv().is_err(),
        "still linked 1 s before the deadline"
    );
    node.clock.advance(Duration::from_secs(1));
    let mut again = None;
    for _ in 0..100 {
        until_sleeping(&node.clock).await;
        if let Ok(wire) = node.centrals.try_recv() {
            again = Some(wire);
            break;
        }
        node.clock.advance(BACKOFF_FIRST);
    }
    let wire = again.expect("the node dials again once the central is silent past the deadline");
    let (mut central, answer) = Central::challenge(wire, &node.pkcs8, &node.central_key).await;
    assert_eq!(answer.node.0, NODE);
    central.send(Body::Ack(AckBody { through: 2 }));
    let seen = central.frames(2).await;
    assert_eq!(seen[0].0, FrameType::Hello);
    assert_eq!(
        seen[1],
        (FrameType::Load, 3),
        "after the hello, the load the silent central never acknowledged"
    );
}

#[test]
fn the_outbox_refuses_past_its_cap_with_outbox_full_until_an_ack_frees_it() {
    let node = NodeId(NODE.to_owned());
    let size = serde_json::to_string(&Frame::new(
        FrameId("f1".to_owned()),
        1,
        node.clone(),
        event("A", 1),
    ))
    .unwrap()
    .len();
    let mut outbox = Outbox::new(node, size * 2);
    assert_eq!(outbox.push(FrameId("f1".to_owned()), event("A", 1)), Ok(1));
    assert_eq!(outbox.push(FrameId("f2".to_owned()), event("A", 2)), Ok(2));
    let full = outbox
        .push(FrameId("f3".to_owned()), event("A", 3))
        .unwrap_err();
    assert!(full.to_string().starts_with("outbox_full: "), "{full}");
    assert_eq!(full.max_bytes, size * 2);
    assert_eq!(outbox.len(), 2);
    // The link's own frames pass the cap, so a full outbox can still say hello and drain.
    assert_eq!(
        outbox.push_control(FrameId("h".to_owned()), Body::Ack(AckBody { through: 0 })),
        3
    );
    outbox.ack_through(1);
    assert_eq!(outbox.acked(), 1);
    assert_eq!(outbox.replay().count(), 2);
    assert!(
        outbox
            .push(FrameId("f4".to_owned()), event("A", 3))
            .is_err()
    );
    outbox.ack_through(2);
    assert_eq!(outbox.push(FrameId("f4".to_owned()), event("A", 3)), Ok(4));
    let seqs: Vec<u64> = outbox
        .replay()
        .map(|text| decode(text).unwrap().seq)
        .collect();
    assert_eq!(seqs, [3, 4]);
    outbox.ack_through(10);
    assert!(outbox.is_empty());
    assert_eq!(outbox.bytes(), 0);
}

fn review_completion(owner: &str, run_id: &str, summary: String) -> OwnerReviewBody {
    OwnerReviewBody::Completed {
        owner: owner.to_owned(),
        receipt: OwnerReviewReceipt {
            version: 1,
            run_id: run_id.to_owned(),
            session_id: "abcd0000-0000-4000-8000-000000000002".to_owned(),
            method: OwnerReviewMethod::OmpReview,
            repository: "owner/repo".to_owned(),
            pull_request: 5,
            head: "a".repeat(40),
            merge_base: "b".repeat(40),
            started_at: "2026-12-23T09:00:00Z".to_owned(),
            completed_at: "2026-12-23T09:01:00Z".to_owned(),
            verdict: OwnerReviewVerdict::Findings,
            open_findings: 1,
            summary,
        },
    }
}

fn review_started(run_id: &str) -> OwnerReviewBody {
    OwnerReviewBody::Started {
        owner: "A".to_owned(),
        run_id: run_id.to_owned(),
    }
}

fn review_refused(run_id: &str) -> OwnerReviewBody {
    OwnerReviewBody::Refused {
        owner: "A".to_owned(),
        run_id: run_id.to_owned(),
        detail: "the child never dispatched".to_owned(),
    }
}

#[test]
fn a_reserved_completion_can_precede_started_and_replay_through_a_full_ordinary_outbox() {
    let node = NodeId(NODE.to_owned());
    let ordinary_id = FrameId("ordinary".to_owned());
    let receipt_id = FrameId("review".to_owned());
    let ordinary = event("A", 1);
    let cap = serde_json::to_string(&Frame::new(
        ordinary_id.clone(),
        1,
        node.clone(),
        ordinary.clone(),
    ))
    .unwrap()
    .len();
    let mut outbox = Outbox::new(node, cap);
    outbox.push(ordinary_id, ordinary).unwrap();

    let run_id = "abcd0000-0000-4000-8000-000000000001";
    let completion = review_completion("A", run_id, "Native review found a regression".to_owned());
    assert!(
        outbox
            .push_review(receipt_id.clone(), completion.clone())
            .is_err(),
        "no completion is queued without the exact reservation"
    );
    assert!(outbox.review.reserve("A", run_id).unwrap());
    assert!(
        outbox
            .push_review(
                receipt_id.clone(),
                review_completion("B", run_id, String::new()),
            )
            .is_err(),
        "another owner cannot spend the reserved completion"
    );

    let receipt_seq = outbox
        .push_review(receipt_id.clone(), completion.clone())
        .unwrap();
    assert!(
        outbox
            .push_review(FrameId("duplicate".to_owned()), completion.clone())
            .is_err(),
        "a repeated completion cannot spend the Started opportunity"
    );
    outbox.ack_through(receipt_seq - 1);
    let replayed = decode(outbox.replay().next().unwrap()).unwrap();
    assert_eq!(replayed.id, receipt_id);
    assert_eq!(replayed.body, Body::OwnerReview(completion));
    assert!(
        outbox
            .push(FrameId("ordinary-2".to_owned()), event("A", 2))
            .is_err()
    );

    outbox.ack_through(receipt_seq);
    assert!(!outbox.review.reserve("A", run_id).unwrap());
    let started = outbox
        .push_review(FrameId("started".to_owned()), review_started(run_id))
        .unwrap();
    assert!(!outbox.review.reserve("A", run_id).unwrap());
    outbox.ack_through(started);
    assert!(outbox.replay().next().is_none());
    assert!(!outbox.review.runs.contains_key(run_id));
}

#[test]
fn reserved_and_unacknowledged_review_bytes_prevent_over_admission() {
    let mut outbox = Outbox::new(NodeId(NODE.to_owned()), 0);
    for index in 0..(REVIEW_MAX_BYTES / (2 * OWNER_REVIEW_FRAME_MAX_BYTES)) {
        assert!(outbox.review.reserve("A", &index.to_string()).unwrap());
    }
    assert!(outbox.review.reserve("A", "extra").is_err());
    let refused = outbox
        .push_review(FrameId("refused".to_owned()), review_refused("0"))
        .unwrap();
    assert!(outbox.review.reserve("A", "extra").is_err());
    outbox.ack_through(refused);
    assert!(
        outbox.review.reserve("A", "extra").unwrap(),
        "definitive refusal relinquishes the pending completion and then ACK frees the queued frame"
    );
}

#[test]
fn small_review_refusals_still_exhaust_frame_capacity_and_do_not_block_link_control() {
    let mut outbox = Outbox::new(NodeId(NODE.to_owned()), 0);
    for index in 0..(REVIEW_MAX_FRAMES - 1) {
        let run = index.to_string();
        assert!(outbox.review.reserve("A", &run).unwrap());
        outbox
            .push_review(FrameId(run.clone()), review_refused(&run))
            .unwrap();
    }
    assert!(outbox.review.reserve("A", "extra").is_err());
    let control = outbox.push_control(
        FrameId("stop-ack".to_owned()),
        Body::Ack(AckBody { through: 42 }),
    );
    let replayed = decode(outbox.replay().last().unwrap()).unwrap();
    assert_eq!(replayed.seq, control);
    assert_eq!(replayed.body, Body::Ack(AckBody { through: 42 }));

    outbox.ack_through(1);
    assert!(outbox.review.reserve("A", "extra").unwrap());
}

#[test]
fn only_a_bounded_number_of_non_dispatch_errors_can_replay_and_they_correlate_the_start() {
    let mut outbox = Outbox::new(NodeId(NODE.to_owned()), 0);
    let full = Error::Unavailable("owner review capacity".to_owned());
    for index in 0..REVIEW_REJECTION_MAX_FRAMES {
        outbox
            .reject_review_start(
                FrameId(index.to_string()),
                FrameId(format!("start-{index}")),
                &full,
            )
            .unwrap();
    }
    assert!(
        outbox
            .reject_review_start(
                FrameId("beyond-cap".to_owned()),
                FrameId("start-extra".to_owned()),
                &full,
            )
            .is_err()
    );
    let rejected = decode(outbox.replay().last().unwrap()).unwrap();
    assert!(matches!(
        rejected.body,
        Body::Error(error)
            if error.code == ErrorCode::NodeUnavailable
                && error.of == Some(FrameId(format!("start-{}", REVIEW_REJECTION_MAX_FRAMES - 1)))
    ));
    outbox.ack_through(1);
    assert!(
        outbox
            .reject_review_start(
                FrameId("within-cap".to_owned()),
                FrameId("start-extra".to_owned()),
                &full,
            )
            .is_ok()
    );
}

#[test]
fn an_uncertain_start_keeps_its_completion_opportunity_across_rebase_and_ack() {
    let mut outbox = Outbox::new(NodeId(NODE.to_owned()), 0);
    assert!(outbox.review.reserve("A", "uncertain").unwrap());
    outbox
        .review
        .progress("A", "uncertain", ReviewProgress::Uncertain, || Ok(((), 0)))
        .unwrap();
    outbox.rebase(100);
    outbox.ack_through(100);
    assert!(!outbox.review.reserve("A", "uncertain").unwrap());
    let completion = review_completion("A", "uncertain", "original receipt".to_owned());
    let seq = outbox
        .push_review(FrameId("completion".to_owned()), completion.clone())
        .unwrap();
    assert_eq!(
        decode(outbox.replay().next().unwrap()).unwrap().body,
        Body::OwnerReview(completion)
    );
    outbox.ack_through(seq);
    assert!(!outbox.review.runs.contains_key("uncertain"));
}

#[test]
fn json_escaping_can_exceed_the_ceiling_without_queuing_a_result_or_leaking_the_reserve() {
    let mut outbox = Outbox::new(NodeId(NODE.to_owned()), 0);
    assert!(outbox.review.reserve("A", "oversize").unwrap());
    let completion = review_completion("A", "oversize", "\0".repeat(12 * 1024));
    assert!(
        outbox
            .push_review(FrameId("no-proof".to_owned()), completion)
            .is_err()
    );
    assert!(outbox.replay().next().is_none());
    let seq = outbox
        .push_review(FrameId("started".to_owned()), review_started("oversize"))
        .unwrap();
    assert_eq!(
        decode(outbox.replay().next().unwrap()).unwrap().body,
        Body::OwnerReview(review_started("oversize"))
    );
    outbox.ack_through(seq);
    assert!(!outbox.review.runs.contains_key("oversize"));
}

#[test]
fn a_near_ceiling_completion_stays_within_the_limit_after_rebase_to_a_wider_sequence() {
    let node = NodeId(NODE.to_owned());
    let id = FrameId("completion".to_owned());
    let summary_free = serde_json::to_string(&Frame::new(
        id.clone(),
        1,
        node.clone(),
        Body::OwnerReview(review_completion("A", "limit", String::new())),
    ))
    .unwrap()
    .len();
    let mut outbox = Outbox::new(node, 0);
    assert!(outbox.review.reserve("A", "limit").unwrap());
    let summary = "a".repeat(OWNER_REVIEW_FRAME_MAX_BYTES - summary_free - 19);
    let completion = review_completion("A", "limit", summary);
    outbox.push_review(id, completion.clone()).unwrap();

    let through = 10_000_000_000_000_000_000;
    outbox.rebase(through);
    let text = outbox.replay().next().unwrap();
    assert_eq!(text.len(), OWNER_REVIEW_FRAME_MAX_BYTES);
    let replayed = decode(text).unwrap();
    assert_eq!(replayed.seq, through + 1);
    assert_eq!(replayed.body, Body::OwnerReview(completion));
}
