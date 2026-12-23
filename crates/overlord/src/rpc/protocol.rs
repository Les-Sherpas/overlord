//! The answers of the session host's ops ([`super::Backend`]) that stay in-process. The wire types a child is started
//! with and reports in (`SpawnSpec`, `SessionStatus`, a prompt's images, a form's answer) are
//! `overlord_node_proto::session`'s, shared with the node protocol.

use overlord_node_proto::session::SessionStatus;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::frames::{FRAME_MAX, Protocol, REASSEMBLED_MAX};

/// The `status` op's answer: whether the session host knows the session, and its child's status when it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusReply {
    pub known: bool,
    pub status: Option<SessionStatus>,
}

/// The `foreground` op's answer: the child's pid and argv.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Foreground {
    pub pid: u32,
    pub argv: Vec<String>,
}

/// The protocol fields of a child's `ready` frame (omp's `RpcReadyFrame`): the versions it speaks and the frame caps
/// it declares. A field of another type reads as absent, and a key this host does not know is ignored: a child that
/// omits them offers nothing beyond v1, which is never a reason to refuse its start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadyProtocol {
    /// `supportedProtocolVersions`: every protocol version the child speaks.
    pub supported_versions: Vec<u8>,
    /// `maxFrameBytes`: the longest physical line the child sends and reads.
    pub max_frame_bytes: Option<usize>,
    /// `maxReassembledFrameBytes`: the largest logical frame the child reassembles.
    pub max_reassembled_bytes: Option<usize>,
    /// Receipt protocol v1 is independent of the frame encoding protocol.
    pub owner_review_receipt_v1: bool,
}

impl ReadyProtocol {
    /// The protocol fields of the `ready` frame `frame`.
    pub fn of(frame: &Map<String, Value>) -> ReadyProtocol {
        ReadyProtocol {
            supported_versions: frame
                .get("supportedProtocolVersions")
                .and_then(Value::as_array)
                .map_or_default(|versions| {
                    versions
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|version| u8::try_from(version).ok())
                        .collect()
                }),
            max_frame_bytes: byte_count(frame, "maxFrameBytes"),
            max_reassembled_bytes: byte_count(frame, "maxReassembledFrameBytes"),
            owner_review_receipt_v1: frame
                .get("ownerReviewReceiptVersion")
                .and_then(Value::as_u64)
                == Some(1),
        }
    }

    /// True when the child offers protocol v2 on the terms omp's client requires (its `supportsRpcProtocolV2`): it
    /// lists version 2 and declares exactly the frame caps this host uses. Anything less keeps v1.
    pub fn offers_v2(&self) -> bool {
        self.supported_versions.contains(&Protocol::V2.wire())
            && self.max_frame_bytes == Some(FRAME_MAX)
            && self.max_reassembled_bytes == Some(REASSEMBLED_MAX)
    }
}

/// A `ready` frame's byte count `key`.
fn byte_count(frame: &Map<String, Value>, key: &str) -> Option<usize> {
    usize::try_from(frame.get(key)?.as_u64()?).ok()
}

/// The command that asks a child to speak protocol v2 (omp's `negotiate_protocol`).
pub fn negotiate_protocol() -> Value {
    json!({
        "protocolVersion": u64::from(Protocol::V2.wire()),
        "type": "negotiate_protocol",
    })
}

/// True when a child's answer to [`negotiate_protocol`] agrees on v2: the response's `data`.
pub fn negotiated_v2(data: &Value) -> bool {
    data.get("protocolVersion").and_then(Value::as_u64) == Some(u64::from(Protocol::V2.wire()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_ready_frame_offering_v2_on_this_hosts_own_caps_does() {
        let stock = ReadyProtocol::of(
            json!({
                "maxFrameBytes": FRAME_MAX,
                "maxReassembledFrameBytes": REASSEMBLED_MAX,
                "supportedProtocolVersions": [1, 2],
                "type": "ready",
            })
            .as_object()
            .unwrap(),
        );
        assert!(stock.offers_v2());
        for frame in [
            // A child of this host's own version, before this ticket: v1 only.
            json!({ "supportedProtocolVersions": [1], "type": "ready" }),
            // Its own ceiling, not the one this host reassembles to.
            json!({
                "maxFrameBytes": FRAME_MAX,
                "maxReassembledFrameBytes": 1024,
                "supportedProtocolVersions": [1, 2],
            }),
            // A line cap of its own.
            json!({
                "maxFrameBytes": 1024,
                "maxReassembledFrameBytes": REASSEMBLED_MAX,
                "supportedProtocolVersions": [1, 2],
            }),
            // Nothing of it.
            json!({ "type": "ready" }),
            // Fields of another type: absent, not a start refused.
            json!({ "supportedProtocolVersions": "2", "type": "ready" }),
        ] {
            let fields = ReadyProtocol::of(frame.as_object().unwrap());
            assert!(!fields.offers_v2(), "{frame}");
        }
    }

    #[test]
    fn the_negotiation_command_and_its_answer_name_version_two() {
        assert_eq!(
            negotiate_protocol(),
            json!({ "protocolVersion": 2, "type": "negotiate_protocol" })
        );
        assert!(negotiated_v2(&json!({ "protocolVersion": 2 })));
        for data in [
            json!({}),
            json!({ "protocolVersion": 1 }),
            json!({ "protocolVersion": "2" }),
        ] {
            assert!(!negotiated_v2(&data), "{data}");
        }
    }

    #[test]
    fn a_status_reply_without_a_status_reads_as_known_and_empty() {
        let reply: StatusReply =
            serde_json::from_value(json!({ "known": true, "status": null })).unwrap();
        assert_eq!(
            reply,
            StatusReply {
                known: true,
                status: None
            }
        );
    }
}
