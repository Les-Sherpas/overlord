//! A session's conversation as the plugin contract shows it (README section 4, `transcript.read`): the read
//! `sessions.transcript` answers with, and the `session-event` frames the host relays once a screen follows the session.
//! These DTOs are the contract's own: the internal [`TranscriptEntry`] stays free to change, a breaking change here is
//! contract major 2. The host builds the same [`TranscriptEntryV1`] from a live `entry` frame
//! (`packages/core/src/plugins/sessionRelay.ts`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::api::transcript::Transcript;
use crate::session_files::transcript::{Role, TranscriptEntry};

/// What a transcript entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptRoleV1 {
    /// What the user said.
    User,
    /// What the agent said.
    Assistant,
    /// The agent's reasoning.
    Thinking,
    /// A tool call: `text` is its arguments.
    Tool,
    /// A tool call's result: `error` says whether it failed.
    Result,
    /// A notice the harness put in the conversation.
    Notice,
    /// A question the agent asked the user.
    Ask,
    /// A ticket card.
    Card,
    /// A message another agent or overlordd sent the session: `from` names the sender.
    Irc,
}

impl From<Role> for TranscriptRoleV1 {
    fn from(role: Role) -> TranscriptRoleV1 {
        match role {
            Role::User => TranscriptRoleV1::User,
            Role::Assistant => TranscriptRoleV1::Assistant,
            Role::Thinking => TranscriptRoleV1::Thinking,
            // A chat lens is the call that set it: a plugin reads it as the tool line it replaces.
            Role::Tool | Role::Lens => TranscriptRoleV1::Tool,
            Role::Result => TranscriptRoleV1::Result,
            // A compaction is a harness record of the conversation: a plugin reads it as the notice it draws as, the
            // one-line `text` naming the method and the tokens. A richer role is contract major 2.
            Role::Notice | Role::Compaction => TranscriptRoleV1::Notice,
            Role::Ask => TranscriptRoleV1::Ask,
            Role::Card => TranscriptRoleV1::Card,
            Role::Irc => TranscriptRoleV1::Irc,
        }
    }
}

/// One entry of a session's conversation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TranscriptEntryV1 {
    /// When its message was written (epoch ms); null when the agent recorded no time.
    #[schema(required = true)]
    pub at: Option<i64>,
    pub role: TranscriptRoleV1,
    pub text: String,
    /// The tool a `tool` entry calls or a `result` entry answers; null on other roles.
    #[schema(required = true)]
    pub tool: Option<String>,
    /// A `result` whose tool failed; false on every other entry.
    pub error: bool,
    /// Who sent an `irc` message: overlordd or a session's name; null on other roles.
    #[schema(required = true)]
    pub from: Option<String>,
}

impl From<&TranscriptEntry> for TranscriptEntryV1 {
    fn from(entry: &TranscriptEntry) -> TranscriptEntryV1 {
        TranscriptEntryV1 {
            at: entry.at,
            role: entry.role.into(),
            text: entry.text.clone(),
            tool: entry.call.as_ref().map(|call| call.name.clone()),
            error: entry.error == Some(true),
            from: entry.from.clone(),
        }
    }
}

/// What `sessions.transcript` answers: the conversation as recorded so far, oldest first, and the cursor to follow it
/// live from.
#[derive(Debug, Serialize, ToSchema)]
pub struct TranscriptV1 {
    pub entries: Vec<TranscriptEntryV1>,
    /// Pass as `after` to the bridge's `follow` frame: the live events start right after these entries.
    pub next: String,
}

impl From<Transcript> for TranscriptV1 {
    fn from(read: Transcript) -> TranscriptV1 {
        TranscriptV1 {
            entries: read.entries.iter().map(TranscriptEntryV1::from).collect(),
            next: read.next,
        }
    }
}

/// What the host relays of a followed session, in a `session-event` frame.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, ToSchema)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum PluginSessionEvent {
    /// One more entry, in order after those already read or relayed.
    Entry { entry: TranscriptEntryV1 },
    /// Whether the stream is joined: false while the host reconnects it, true once it is back.
    Live { live: bool },
    /// The stream ended and will not resume: read the transcript again and follow from its new `next`.
    Reset { reason: String },
}
