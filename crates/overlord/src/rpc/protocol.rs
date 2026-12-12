//! The answers of the session host's ops ([`super::Backend`]) that stay in-process. The wire types a child is started
//! with and reports in (`SpawnSpec`, `SessionStatus`, a prompt's images, a form's answer) are
//! `overlord_node_proto::session`'s, shared with the node protocol.

use overlord_node_proto::session::SessionStatus;
use serde::{Deserialize, Serialize};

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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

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
