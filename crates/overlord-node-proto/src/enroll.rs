//! Enrollment and identity, before any frame (docs/design/distributed-overlord/README.md section 3, decision D1): a
//! node redeems the one-time code the central issued with the Ed25519 public key it generated ([`EnrollRequest`],
//! answered by [`EnrollReply`], which carries the node's own Mimic hub key, decision N6, and the central's own key the
//! node pins), then proves itself on every connection by signing the central's [`Challenge`].
//!
//! The sealed handshake, on every connection: the central's [`ChallengeOffer`] carries its ephemeral X25519 key and
//! its long-term key; the node's [`ChallengeAnswer`] carries its own ephemeral key and its signature over the
//! [`Handshake`] transcript ([`Handshake::node_signed_bytes`]); the central's [`ChallengeAccept`] carries the central's
//! signature over the same transcript ([`Handshake::central_signed_bytes`]), which the node checks against the key it
//! pinned. Both ends then derive one AES-256-GCM key per direction from the X25519 secret and the transcript, and seal
//! every later message. An offer or answer without ephemeral keys is the legacy handshake ([`Challenge::signed_bytes`],
//! nothing sealed), which a central still accepts from a node of an earlier release. Every binary value is base64url
//! without padding.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{MAJOR, NodeId};

/// A node's Ed25519 public key: 32 bytes, base64url without padding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct NodePublicKey(#[schemars(pattern(r"^[A-Za-z0-9_-]{43}$"))] pub String);

/// 32 random bytes the central sends a node to sign, base64url without padding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Challenge(#[schemars(pattern(r"^[A-Za-z0-9_-]{43}$"))] pub String);

/// An Ed25519 signature: a node's over [`Challenge::signed_bytes`] or [`Handshake::node_signed_bytes`], the central's
/// over [`Handshake::central_signed_bytes`]. 64 bytes, base64url without padding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Signature(#[schemars(pattern(r"^[A-Za-z0-9_-]{86}$"))] pub String);

/// The central's long-term Ed25519 public key: 32 bytes, base64url without padding. A node pins it at `node join` and
/// links only with a central that signs its handshake with the matching private key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct CentralPublicKey(#[schemars(pattern(r"^[A-Za-z0-9_-]{43}$"))] pub String);

/// An ephemeral X25519 public key, fresh for one connection: 32 bytes, base64url without padding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EphemeralKey(#[schemars(pattern(r"^[A-Za-z0-9_-]{43}$"))] pub String);

/// The transcript of one sealed handshake: what both ends sign and what the channel's keys are derived from. Every
/// field is in it, so a signature or a key belongs to this connection, this node and this central alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handshake {
    pub node: NodeId,
    pub challenge: Challenge,
    /// The central's ephemeral key, from its offer.
    pub central_ephemeral: EphemeralKey,
    /// The node's ephemeral key, from its answer.
    pub node_ephemeral: EphemeralKey,
    /// The central's long-term key, from its offer.
    pub central_key: CentralPublicKey,
}

impl Handshake {
    /// The transcript's bytes: the protocol, the purpose, then each field on its own line. Every field is base64url or
    /// a node id, none holds a newline, so two transcripts are equal only when every field is.
    pub fn bytes(&self) -> Vec<u8> {
        format!(
            "overlord-node/{MAJOR} handshake\n{}\n{}\n{}\n{}\n{}",
            self.node.0,
            self.challenge.0,
            self.central_ephemeral.0,
            self.node_ephemeral.0,
            self.central_key.0
        )
        .into_bytes()
    }

    /// What the node signs with its key: the transcript, marked as the node's.
    pub fn node_signed_bytes(&self) -> Vec<u8> {
        let mut bytes = self.bytes();
        bytes.extend_from_slice(b"\nsigned by the node");
        bytes
    }

    /// What the central signs with its long-term key: the transcript, marked as the central's.
    pub fn central_signed_bytes(&self) -> Vec<u8> {
        let mut bytes = self.bytes();
        bytes.extend_from_slice(b"\nsigned by the central");
        bytes
    }
}

impl Challenge {
    /// The bytes a node signs to answer this challenge as `node`. The protocol, the purpose and the node are part of
    /// them, so a signature answers this challenge for this node alone and is never valid as anything else.
    pub fn signed_bytes(&self, node: &NodeId) -> Vec<u8> {
        format!("overlord-node/{MAJOR} challenge\n{}\n{}", node.0, self.0).into_bytes()
    }
}

/// What a node posts to the central to enroll: the code the user typed on it and the public key it generated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 enroll request")]
pub struct EnrollRequest {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    /// The one-time code `overlord node enroll` printed on the central.
    pub code: String,
    pub public_key: NodePublicKey,
}

/// The first message of an uplink, central to node, before any frame: the challenge the node signs, and the keys of
/// the sealed handshake. A central of an earlier release sends neither key (the legacy handshake).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 challenge offer")]
pub struct ChallengeOffer {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    pub challenge: Challenge,
    /// The central's ephemeral X25519 key for this connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral: Option<EphemeralKey>,
    /// The central's long-term key, which signs its [`ChallengeAccept`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub central_key: Option<CentralPublicKey>,
}

/// The central's answer to a sealed [`ChallengeAnswer`] it accepted, before any frame: its long-term key's signature
/// over [`Handshake::central_signed_bytes`]. Every message after it, both ways, is sealed; the first is the central's
/// `ack`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 challenge accept")]
pub struct ChallengeAccept {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    pub signature: Signature,
}

/// The central's answer to an [`EnrollRequest`] it accepted: the id the node is known by from now on, and where its
/// model calls go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 enroll reply")]
pub struct EnrollReply {
    pub node: NodeId,
    /// The node's own Mimic hub key. Absent from the reply of a central older than nodes' hub keys (a minor addition
    /// to v1): a node that needs it refuses such a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mimic: Option<MimicGrant>,
    /// The central's long-term key, which the node pins. Absent from the reply of a central older than sealed
    /// handshakes: the node then pins the key its central presents on its first sealed handshake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub central_key: Option<CentralPublicKey>,
}

/// The server's Mimic hub as this node reaches it, and the hub instance key minted for this node alone at its
/// enrollment (decision N6). The node's omp sends every model call there with that key, never to a provider; the key
/// stops working when the central revokes the node. Shown once: the central keeps no copy. `Debug` leaves the key out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MimicGrant {
    /// The hub's base URL, without a trailing `/` (`https://mimic.example.ts.net`).
    pub url: String,
    /// The node's hub instance key.
    pub key: String,
}

impl std::fmt::Debug for MimicGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MimicGrant")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// The node's answer to a [`ChallengeOffer`]: who it says it is, its ephemeral key, and its signature over
/// [`Handshake::node_signed_bytes`]; without the ephemeral key (a node of an earlier release), its signature is over
/// [`Challenge::signed_bytes`]. The central answers a sealed answer with a [`ChallengeAccept`] then a sealed `ack`
/// frame, a legacy one with a plain `ack` frame, naming the last frame of the node it took (the node's outbox replays
/// after it); or with an `unauthenticated` `error` frame, and closes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 challenge answer")]
pub struct ChallengeAnswer {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    pub node: NodeId,
    pub signature: Signature,
    /// The node's ephemeral X25519 key for this connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral: Option<EphemeralKey>,
}
