//! Enrollment and identity, before any frame (docs/design/distributed-overlord/README.md section 3, decision D1): a
//! node redeems the one-time code the central issued with the Ed25519 public key it generated ([`EnrollRequest`],
//! answered by [`EnrollReply`], which carries the node's own Mimic hub key, decision N6), then proves itself on every
//! connection by signing the central's [`Challenge`] ([`Challenge::signed_bytes`]). Every binary value is base64url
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

/// A node's Ed25519 signature over [`Challenge::signed_bytes`]: 64 bytes, base64url without padding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Signature(#[schemars(pattern(r"^[A-Za-z0-9_-]{86}$"))] pub String);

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

/// The first message of an uplink, central to node, before any frame: the challenge the node signs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 challenge offer")]
pub struct ChallengeOffer {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    pub challenge: Challenge,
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

/// The node's answer to a [`ChallengeOffer`]: who it says it is, and its signature over
/// [`Challenge::signed_bytes`] for that node. The central answers with an `ack` frame naming the last frame of the
/// node it took (the node's outbox replays after it), or an `unauthenticated` `error` frame, and closes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 challenge answer")]
pub struct ChallengeAnswer {
    /// The protocol's major: 1 in this contract.
    #[schemars(range(min = 1, max = 1))]
    pub v: u32,
    pub node: NodeId,
    pub signature: Signature,
}
