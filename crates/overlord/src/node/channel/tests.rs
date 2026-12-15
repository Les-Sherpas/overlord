#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The sealed channel between two in-memory ends, with the test in the middle of the raw connection.

use std::os::unix::fs::PermissionsExt as _;

use overlord_node_proto::NodeId;
use overlord_node_proto::enroll::{Challenge, Handshake};

use super::{CentralKey, ChannelKeys, Ephemeral, Side, is_central_key, sealed, verify_accept};
use crate::node::wire::Wire;

/// Both ends' keys of one handshake, for the central `key`.
fn agreed(key: &CentralKey) -> (Handshake, ChannelKeys, ChannelKeys) {
    let central = Ephemeral::generate().unwrap();
    let node = Ephemeral::generate().unwrap();
    let handshake = Handshake {
        node: NodeId("nd_1".to_owned()),
        challenge: Challenge("A".repeat(43)),
        central_ephemeral: central.public().clone(),
        node_ephemeral: node.public().clone(),
        central_key: key.public().clone(),
    };
    let central_keys = central
        .agree(&handshake.node_ephemeral, &handshake, Side::Central)
        .unwrap();
    let node_keys = node
        .agree(&handshake.central_ephemeral, &handshake, Side::Node)
        .unwrap();
    (handshake, central_keys, node_keys)
}

/// A sealed central end and a sealed node end, and the raw connection between them as the test holds it: what the
/// central's end sent, to hand on to the node's end or not.
struct Channel {
    central: Wire,
    node: Wire,
    /// The raw messages the central's end sent.
    from_central: Wire,
    /// Where the node's end reads raw messages from.
    to_node: Wire,
}

fn channel() -> Channel {
    let (central_keys, node_keys) = {
        let (_, c, n) = agreed(&CentralKey::generate().unwrap());
        (c, n)
    };
    let (central_raw, from_central) = Wire::pair();
    let (node_raw, to_node) = Wire::pair();
    Channel {
        central: sealed(central_raw, central_keys),
        node: sealed(node_raw, node_keys),
        from_central,
        to_node,
    }
}

impl Channel {
    /// The central's end seals `text`: the raw message it sent.
    async fn central_sends(&mut self, text: &str) -> String {
        self.central.send(text.to_owned());
        self.from_central.rx.recv().await.unwrap()
    }
}

/// The node's end is closed: what it reads ends, and its raw connection is dropped.
async fn closed(channel: &mut Channel) {
    assert_eq!(channel.node.rx.recv().await, None, "the node's end ends");
    assert_eq!(
        channel.to_node.rx.recv().await,
        None,
        "the raw connection is closed"
    );
}

#[tokio::test]
async fn sealed_messages_open_in_order_both_ways_and_never_cross_the_wire_in_clear() {
    let mut channel = channel();
    let first = channel.central_sends(r#"{"t":"ack"}"#).await;
    assert!(!first.contains("ack"), "{first}");
    let second = channel.central_sends(r#"{"t":"ack"}"#).await;
    assert_ne!(first, second, "the same text seals differently each time");
    channel.to_node.send(first);
    channel.to_node.send(second);
    assert_eq!(channel.node.rx.recv().await.unwrap(), r#"{"t":"ack"}"#);
    assert_eq!(channel.node.rx.recv().await.unwrap(), r#"{"t":"ack"}"#);

    channel.node.send("hello".to_owned());
    let raw = channel.to_node.rx.recv().await.unwrap();
    assert_ne!(raw, "hello");
    channel.from_central.send(raw);
    assert_eq!(channel.central.rx.recv().await.unwrap(), "hello");
}

#[tokio::test]
async fn a_tampered_message_closes_the_connection() {
    let mut channel = channel();
    let sealed = channel.central_sends("load").await;
    let mut bytes = sealed.into_bytes();
    bytes[0] = if bytes[0] == b'A' { b'B' } else { b'A' };
    channel.to_node.send(String::from_utf8(bytes).unwrap());
    closed(&mut channel).await;
}

#[tokio::test]
async fn a_replayed_message_closes_the_connection() {
    let mut channel = channel();
    let sealed = channel.central_sends("load").await;
    channel.to_node.send(sealed.clone());
    assert_eq!(channel.node.rx.recv().await.unwrap(), "load");
    channel.to_node.send(sealed);
    closed(&mut channel).await;
}

#[tokio::test]
async fn a_reordered_or_dropped_message_closes_the_connection() {
    let mut channel = channel();
    let _first = channel.central_sends("one").await;
    let second = channel.central_sends("two").await;
    channel.to_node.send(second);
    closed(&mut channel).await;
}

#[tokio::test]
async fn a_message_sealed_for_the_other_direction_does_not_open() {
    let mut channel = channel();
    channel.node.send("hello".to_owned());
    let own = channel.to_node.rx.recv().await.unwrap();
    // The node's own sealed message, reflected back to it: sealed under the other direction's key.
    channel.to_node.send(own);
    closed(&mut channel).await;
}

#[tokio::test]
async fn dropping_the_sealed_end_closes_the_raw_connection() {
    let mut channel = channel();
    drop(channel.node);
    assert_eq!(channel.to_node.rx.recv().await, None);
}

#[test]
fn an_accept_verifies_against_the_central_s_key_only() {
    let key = CentralKey::generate().unwrap();
    let (handshake, _, _) = agreed(&key);
    let accept = key.accept(&handshake);
    assert!(verify_accept(key.public(), &handshake, &accept));
    let other = CentralKey::generate().unwrap();
    assert!(!verify_accept(other.public(), &handshake, &accept));
    assert!(!verify_accept(
        key.public(),
        &handshake,
        &other.accept(&handshake)
    ));
    let mut changed = handshake.clone();
    changed.challenge = Challenge("B".repeat(43));
    assert!(!verify_accept(key.public(), &changed, &accept));
    assert!(is_central_key(key.public()));
}

#[test]
fn a_peer_key_that_is_no_x25519_key_is_refused() {
    let key = CentralKey::generate().unwrap();
    let (handshake, _, _) = agreed(&key);
    let mut bad = handshake.node_ephemeral.clone();
    bad.0 = "short".to_owned();
    assert!(
        Ephemeral::generate()
            .unwrap()
            .agree(&bad, &handshake, Side::Central)
            .is_err()
    );
}

#[test]
fn the_central_key_is_created_once_0600_and_kept_across_loads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("central-key");
    let created = CentralKey::load_or_create(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let loaded = CentralKey::load_or_create(&path).unwrap();
    assert_eq!(loaded.public(), created.public());
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        1,
        "no draft is left behind"
    );
}

#[test]
fn a_central_key_open_to_others_or_not_a_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("central-key");
    CentralKey::load_or_create(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let open = CentralKey::load_or_create(&path).unwrap_err();
    assert!(open.message().contains("chmod 600"), "{}", open.message());

    std::fs::write(&path, "not a key\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let garbled = CentralKey::load_or_create(&path).unwrap_err();
    assert!(
        garbled.message().contains("restore it"),
        "{}",
        garbled.message()
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "not a key\n",
        "never replaced"
    );
}
