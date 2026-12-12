//! Enrollment and identity, before any frame (docs/design/distributed-overlord/README.md section 3, decision D1): a
//! node redeems the one-time code the central issued with the Ed25519 public key it generated ([`EnrollRequest`],
//! answered by [`EnrollReply`]), then proves itself on every connection by signing the central's [`Challenge`]
//! ([`Challenge::signed_bytes`]). Every binary value is base64url without padding.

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

/// The central's answer to an [`EnrollRequest`] it accepted: the id the node is known by from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 enroll reply")]
pub struct EnrollReply {
    pub node: NodeId,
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
