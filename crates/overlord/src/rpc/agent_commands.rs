//! The RPC commands overlordd forwards to a session's agent on the API's behalf (the agent's RPC
//! "Command Schema"): an allowlist, so a command that runs a shell, logs in or switches the session (`bash`, `login`,
//! `switch_session` …) cannot be expressed. A model switch is the `set_model` op, which also records the model for a
//! restart.
//!
//! Strict, as zod's `strictObject`: no key beyond the agent's own reaches the child, the request `id` above all.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use overlord_node_proto::session::ImageContent;

/// The agent's `ConfiguredThinkingLevel`: what `set_thinking_level` takes.
pub const THINKING_LEVELS: [&str; 9] = [
    "inherit", "off", "minimal", "low", "medium", "high", "xhigh", "max", "auto",
];

/// One allowlisted agent command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentCommand {
    GetModelPicker {
        query: Option<String>,
        limit: Option<u64>,
    },
    GetAvailableThinkingLevels,
    /// `level` is one of [`THINKING_LEVELS`].
    SetThinkingLevel {
        level: String,
    },
    Compact {
        custom_instructions: Option<String>,
    },
    GetAvailableCommands,
    GetEntries {
        since: Option<String>,
    },
    NavigateTree {
        entry_id: String,
        summarize: Option<bool>,
    },
    GetState,
    /// The sub-agents (omp `task` children) the agent runs now: omp lists only the running ones.
    GetSubagents,
    /// Move one queued message out of `queue`, matched by its queue-chip text.
    RemoveQueuedMessage {
        message: String,
        queue: QueuedMessageQueue,
    },
    /// Abort the running turn and submit `message` (and its pictures) as the next prompt; the rest of the queue stays
    /// behind it.
    AbortAndPrompt {
        message: String,
        images: Vec<ImageContent>,
    },
    /// Queue `message` (and its pictures) for after the running turn.
    FollowUp {
        message: String,
        images: Vec<ImageContent>,
    },
    /// Ask for the next-message offers: the first call opts the host in (omp requests and bills nothing before it) and
    /// answers `{choices}`, the current offer or `null`. Only a child that said `supportsComposerPredictions` takes it.
    GetComposerPrediction,
    /// The host painted the current offer as ghost text.
    ComposerPredictionShown,
    /// The host inserted the offer's choice number `rank` (0 is the first) into its draft.
    ComposerPredictionAccepted {
        rank: u64,
    },
}

/// The agent's `QueuedMessageQueue`: which of a session's two queues a queued message belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueuedMessageQueue {
    Steering,
    FollowUp,
}

impl QueuedMessageQueue {
    /// The wire word: the agent's `queue` value and the API's.
    pub fn as_str(self) -> &'static str {
        match self {
            QueuedMessageQueue::Steering => "steering",
            QueuedMessageQueue::FollowUp => "followUp",
        }
    }

    /// The queue `text` names; `None` for anything else.
    pub fn parse(text: &str) -> Option<QueuedMessageQueue> {
        match text {
            "steering" => Some(QueuedMessageQueue::Steering),
            "followUp" => Some(QueuedMessageQueue::FollowUp),
            _ => None,
        }
    }
}

/// A command's fields, checked against the keys its type allows.
type Fields = Map<String, Value>;

/// `Err` naming the first key of `fields` outside `allowed` (beside `type`).
fn strict(fields: &Fields, kind: &str, allowed: &[&str]) -> Result<(), String> {
    match fields
        .keys()
        .find(|k| k.as_str() != "type" && !allowed.contains(&k.as_str()))
    {
        Some(extra) => Err(format!(
            "{kind}: unexpected key {}",
            Value::from(extra.as_str())
        )),
        None => Ok(()),
    }
}

/// Whether a string field may be `""`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EmptyString {
    Allowed,
    Refused,
}

/// An optional string field; [`EmptyString::Refused`] refuses `""`.
fn optional_string(
    fields: &Fields,
    kind: &str,
    name: &str,
    empty: EmptyString,
) -> Result<Option<String>, String> {
    let non_empty = empty == EmptyString::Refused;
    match fields.get(name) {
        None => Ok(None),
        Some(Value::String(text)) if !(non_empty && text.is_empty()) => Ok(Some(text.clone())),
        Some(_) if non_empty => Err(format!("{kind}: {name} is not a non-empty string")),
        Some(_) => Err(format!("{kind}: {name} is not a string")),
    }
}

/// A required non-empty string field.
fn required_string(fields: &Fields, kind: &str, name: &str) -> Result<String, String> {
    optional_string(fields, kind, name, EmptyString::Refused)?
        .ok_or_else(|| format!("{kind}: {name} is missing"))
}

/// An optional `limit`: a positive integer.
fn positive_limit(fields: &Fields, kind: &str) -> Result<Option<u64>, String> {
    fields
        .get("limit")
        .map(|v| {
            v.as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("{kind}: limit is not a positive integer"))
        })
        .transpose()
}

/// A required `level`: one of [`THINKING_LEVELS`].
fn thinking_level(fields: &Fields, kind: &str) -> Result<String, String> {
    match fields.get("level").and_then(Value::as_str) {
        Some(level) if THINKING_LEVELS.contains(&level) => Ok(level.to_owned()),
        _ => Err(format!(
            "{kind}: level is not one of {}",
            THINKING_LEVELS.join(", ")
        )),
    }
}

/// A required `queue`: `steering` or `followUp`.
fn queue_of(fields: &Fields, kind: &str) -> Result<QueuedMessageQueue, String> {
    fields
        .get("queue")
        .and_then(Value::as_str)
        .and_then(QueuedMessageQueue::parse)
        .ok_or_else(|| format!("{kind}: queue is not \"steering\" or \"followUp\""))
}

/// An optional `summarize`: a boolean.
fn summarize_of(fields: &Fields, kind: &str) -> Result<Option<bool>, String> {
    match fields.get("summarize") {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{kind}: summarize is not a boolean")),
    }
}

/// A required `rank`: a non-negative integer.
fn rank_of(fields: &Fields, kind: &str) -> Result<u64, String> {
    fields
        .get("rank")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{kind}: rank is not a non-negative integer"))
}

/// An optional `images`, each checked as [`ImageContent`].
fn images_of(fields: &Fields, kind: &str) -> Result<Vec<ImageContent>, String> {
    match fields.get("images") {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .cloned()
            .map(|image| ImageContent::parse(image).map_err(|why| format!("{kind}: {why}")))
            .collect(),
        Some(_) => Err(format!("{kind}: images is not an array")),
    }
}

impl AgentCommand {
    /// One command as the API sent it: a known `type`, only the keys that type takes, each well typed (`limit` a
    /// positive integer, `level` one of [`THINKING_LEVELS`], `since` and `entryId` non-empty).
    pub fn parse(value: &Value) -> Result<AgentCommand, String> {
        let fields = value
            .as_object()
            .ok_or_else(|| "an agent command is not an object".to_owned())?;
        let kind = fields
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| "an agent command's type is not a string".to_owned())?;
        match kind {
            "get_model_picker" => {
                strict(fields, kind, &["query", "limit"])?;
                let limit = positive_limit(fields, kind)?;
                Ok(AgentCommand::GetModelPicker {
                    query: optional_string(fields, kind, "query", EmptyString::Allowed)?,
                    limit,
                })
            }
            "get_available_thinking_levels" => {
                strict(fields, kind, &[])?;
                Ok(AgentCommand::GetAvailableThinkingLevels)
            }
            "set_thinking_level" => {
                strict(fields, kind, &["level"])?;
                Ok(AgentCommand::SetThinkingLevel {
                    level: thinking_level(fields, kind)?,
                })
            }
            "compact" => {
                strict(fields, kind, &["customInstructions"])?;
                Ok(AgentCommand::Compact {
                    custom_instructions: optional_string(
                        fields,
                        kind,
                        "customInstructions",
                        EmptyString::Allowed,
                    )?,
                })
            }
            "get_available_commands" => {
                strict(fields, kind, &[])?;
                Ok(AgentCommand::GetAvailableCommands)
            }
            "get_entries" => {
                strict(fields, kind, &["since"])?;
                Ok(AgentCommand::GetEntries {
                    since: optional_string(fields, kind, "since", EmptyString::Refused)?,
                })
            }
            "navigate_tree" => {
                strict(fields, kind, &["entryId", "summarize"])?;
                let summarize = summarize_of(fields, kind)?;
                Ok(AgentCommand::NavigateTree {
                    entry_id: required_string(fields, kind, "entryId")?,
                    summarize,
                })
            }
            "get_state" => {
                strict(fields, kind, &[])?;
                Ok(AgentCommand::GetState)
            }
            "get_subagents" => {
                strict(fields, kind, &[])?;
                Ok(AgentCommand::GetSubagents)
            }
            "remove_queued_message" => {
                strict(fields, kind, &["message", "queue"])?;
                let queue = queue_of(fields, kind)?;
                Ok(AgentCommand::RemoveQueuedMessage {
                    message: required_string(fields, kind, "message")?,
                    queue,
                })
            }
            "abort_and_prompt" => {
                strict(fields, kind, &["message", "images"])?;
                Ok(AgentCommand::AbortAndPrompt {
                    message: required_string(fields, kind, "message")?,
                    images: images_of(fields, kind)?,
                })
            }
            "follow_up" => {
                strict(fields, kind, &["message", "images"])?;
                Ok(AgentCommand::FollowUp {
                    message: required_string(fields, kind, "message")?,
                    images: images_of(fields, kind)?,
                })
            }
            "get_composer_prediction" => {
                strict(fields, kind, &[])?;
                Ok(AgentCommand::GetComposerPrediction)
            }
            "composer_prediction_shown" => {
                strict(fields, kind, &[])?;
                Ok(AgentCommand::ComposerPredictionShown)
            }
            "composer_prediction_accepted" => {
                strict(fields, kind, &["rank"])?;
                Ok(AgentCommand::ComposerPredictionAccepted {
                    rank: rank_of(fields, kind)?,
                })
            }
            other => Err(format!(
                "{} is not an agent command overlord forwards",
                Value::from(other)
            )),
        }
    }

    /// Its agent `type`.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            AgentCommand::GetModelPicker { .. } => "get_model_picker",
            AgentCommand::GetAvailableThinkingLevels => "get_available_thinking_levels",
            AgentCommand::SetThinkingLevel { .. } => "set_thinking_level",
            AgentCommand::Compact { .. } => "compact",
            AgentCommand::GetAvailableCommands => "get_available_commands",
            AgentCommand::GetEntries { .. } => "get_entries",
            AgentCommand::NavigateTree { .. } => "navigate_tree",
            AgentCommand::GetState => "get_state",
            AgentCommand::GetSubagents => "get_subagents",
            AgentCommand::RemoveQueuedMessage { .. } => "remove_queued_message",
            AgentCommand::AbortAndPrompt { .. } => "abort_and_prompt",
            AgentCommand::FollowUp { .. } => "follow_up",
            AgentCommand::GetComposerPrediction => "get_composer_prediction",
            AgentCommand::ComposerPredictionShown => "composer_prediction_shown",
            AgentCommand::ComposerPredictionAccepted { .. } => "composer_prediction_accepted",
        }
    }

    /// Its wire form: `type` first, then only the fields it has.
    pub fn to_json(&self) -> Value {
        let mut fields = Map::new();
        fields.insert("type".to_owned(), self.kind().into());
        let mut put = |name: &str, value: Value| {
            fields.insert(name.to_owned(), value);
        };
        match self {
            AgentCommand::GetModelPicker { query, limit } => {
                if let Some(query) = query {
                    put("query", query.as_str().into());
                }
                if let Some(limit) = limit {
                    put("limit", (*limit).into());
                }
            }
            AgentCommand::SetThinkingLevel { level } => put("level", level.as_str().into()),
            AgentCommand::Compact {
                custom_instructions: Some(text),
            } => put("customInstructions", text.as_str().into()),
            AgentCommand::GetEntries { since: Some(since) } => put("since", since.as_str().into()),
            AgentCommand::NavigateTree {
                entry_id,
                summarize,
            } => {
                put("entryId", entry_id.as_str().into());
                if let Some(summarize) = summarize {
                    put("summarize", (*summarize).into());
                }
            }
            AgentCommand::RemoveQueuedMessage { message, queue } => {
                put("message", message.as_str().into());
                put("queue", queue.as_str().into());
            }
            AgentCommand::AbortAndPrompt { message, images }
            | AgentCommand::FollowUp { message, images } => {
                put("message", message.as_str().into());
                if !images.is_empty() {
                    put(
                        "images",
                        Value::Array(images.iter().map(ImageContent::to_json).collect()),
                    );
                }
            }
            AgentCommand::ComposerPredictionAccepted { rank } => put("rank", (*rank).into()),
            AgentCommand::GetAvailableThinkingLevels
            | AgentCommand::GetComposerPrediction
            | AgentCommand::ComposerPredictionShown
            | AgentCommand::Compact {
                custom_instructions: None,
            }
            | AgentCommand::GetAvailableCommands
            | AgentCommand::GetEntries { since: None }
            | AgentCommand::GetState
            | AgentCommand::GetSubagents => {}
        }
        Value::Object(fields)
    }

    /// A `compact`, or a tree navigation that summarizes the branch it leaves: both wait on the model,
    /// `rpc.compact-timeout-seconds`.
    pub fn summarizing(&self) -> bool {
        matches!(
            self,
            AgentCommand::Compact { .. }
                | AgentCommand::NavigateTree {
                    summarize: Some(true),
                    ..
                }
        )
    }
}

impl Serialize for AgentCommand {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AgentCommand {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        AgentCommand::parse(&Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// The TS agent-commands test's cases, plus the strictness and round trip the hand-written parser needs.
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use serde_json::json;

    use super::*;

    fn allowlisted() -> Vec<Value> {
        vec![
            json!({ "type": "get_model_picker" }),
            json!({ "limit": 5, "query": "son", "type": "get_model_picker" }),
            json!({ "type": "get_available_thinking_levels" }),
            json!({ "level": "high", "type": "set_thinking_level" }),
            json!({ "type": "compact" }),
            json!({ "customInstructions": "keep the plan", "type": "compact" }),
            json!({ "type": "get_available_commands" }),
            json!({ "type": "get_entries" }),
            json!({ "since": "e1", "type": "get_entries" }),
            json!({ "entryId": "e1", "summarize": true, "type": "navigate_tree" }),
            json!({ "type": "get_state" }),
            json!({ "message": "use https", "queue": "steering", "type": "remove_queued_message" }),
            json!({ "message": "use https", "queue": "followUp", "type": "remove_queued_message" }),
            json!({ "message": "use https", "type": "abort_and_prompt" }),
            json!({ "message": "then rebase", "type": "follow_up" }),
            json!({ "type": "get_composer_prediction" }),
            json!({ "type": "composer_prediction_shown" }),
            json!({ "rank": 0, "type": "composer_prediction_accepted" }),
            json!({
                "images": [{ "type": "image", "data": "aGk=", "mimeType": "image/png" }],
                "message": "use https",
                "type": "abort_and_prompt"
            }),
        ]
    }

    #[test]
    fn the_thinking_levels_are_the_enum_s_names_in_order() {
        assert_eq!(
            THINKING_LEVELS,
            crate::model::thinking::ThinkingLevel::ALL
                .map(crate::model::thinking::ThinkingLevel::name)
        );
    }

    #[test]
    fn refuses_a_command_outside_the_allowlist() {
        assert!(AgentCommand::parse(&json!({ "command": "x", "type": "bash" })).is_err());
        assert!(AgentCommand::parse(&json!({ "type": "login" })).is_err());
        assert!(
            AgentCommand::parse(&json!({ "sessionPath": "/x", "type": "switch_session" })).is_err()
        );
    }

    #[test]
    fn parses_each_allowlisted_command() {
        for command in allowlisted() {
            let parsed = AgentCommand::parse(&command);
            assert!(parsed.is_ok(), "{command}: {parsed:?}");
            assert_eq!(parsed.unwrap().to_json(), command);
        }
    }

    #[test]
    fn takes_an_empty_query_and_empty_compact_instructions_but_no_empty_since() {
        for command in [
            json!({ "query": "", "type": "get_model_picker" }),
            json!({ "customInstructions": "", "type": "compact" }),
        ] {
            let parsed = AgentCommand::parse(&command);
            assert!(parsed.is_ok(), "{command}: {parsed:?}");
        }
        assert_eq!(
            AgentCommand::parse(&json!({ "since": "", "type": "get_entries" })).unwrap_err(),
            "get_entries: since is not a non-empty string"
        );
        assert_eq!(
            AgentCommand::parse(&json!({ "query": 1, "type": "get_model_picker" })).unwrap_err(),
            "get_model_picker: query is not a string"
        );
    }

    #[test]
    fn refuses_a_field_agents_command_does_not_take_and_a_level_agent_does_not_know() {
        assert!(AgentCommand::parse(&json!({ "id": "rpc-1", "type": "get_entries" })).is_err());
        assert!(
            AgentCommand::parse(&json!({ "level": "huge", "type": "set_thinking_level" })).is_err()
        );
        assert!(AgentCommand::parse(&json!({ "limit": 0, "type": "get_model_picker" })).is_err());
        assert!(AgentCommand::parse(&json!({ "limit": 1.5, "type": "get_model_picker" })).is_err());
        assert!(AgentCommand::parse(&json!({ "since": "", "type": "get_entries" })).is_err());
        assert!(AgentCommand::parse(&json!({ "entryId": "", "type": "navigate_tree" })).is_err());
        assert!(AgentCommand::parse(&json!({ "type": "navigate_tree" })).is_err());
        assert!(
            AgentCommand::parse(&json!({ "query": null, "type": "get_model_picker" })).is_err()
        );
        assert!(
            AgentCommand::parse(&json!({ "queue": "steering", "type": "remove_queued_message" }))
                .is_err()
        );
        assert!(
            AgentCommand::parse(
                &json!({ "message": "x", "queue": "later", "type": "remove_queued_message" })
            )
            .is_err()
        );
        assert!(AgentCommand::parse(&json!({ "type": "abort_and_prompt" })).is_err());
        assert!(AgentCommand::parse(&json!({ "type": "composer_prediction_accepted" })).is_err());
        assert!(
            AgentCommand::parse(&json!({ "rank": -1, "type": "composer_prediction_accepted" }))
                .is_err()
        );
        assert!(
            AgentCommand::parse(&json!({ "rank": 1.5, "type": "composer_prediction_accepted" }))
                .is_err()
        );
        assert!(
            AgentCommand::parse(&json!({ "rank": 0, "type": "get_composer_prediction" })).is_err()
        );
        assert!(AgentCommand::parse(&json!({ "message": "", "type": "follow_up" })).is_err());
        assert!(
            AgentCommand::parse(&json!({
                "images": [{ "type": "image", "data": "", "mimeType": "image/png" }],
                "message": "x",
                "type": "follow_up"
            }))
            .is_err()
        );
    }

    #[test]
    fn a_malformed_field_is_refused_in_words_naming_the_command_and_the_field() {
        let refusal = |v: Value| AgentCommand::parse(&v).unwrap_err();
        assert_eq!(
            refusal(json!({ "limit": 0, "type": "get_model_picker" })),
            "get_model_picker: limit is not a positive integer"
        );
        assert_eq!(
            refusal(json!({ "level": "huge", "type": "set_thinking_level" })),
            format!(
                "set_thinking_level: level is not one of {}",
                THINKING_LEVELS.join(", ")
            )
        );
        assert_eq!(
            refusal(json!({ "message": "x", "queue": "later", "type": "remove_queued_message" })),
            "remove_queued_message: queue is not \"steering\" or \"followUp\""
        );
        assert_eq!(
            refusal(json!({ "entryId": "e1", "summarize": 1, "type": "navigate_tree" })),
            "navigate_tree: summarize is not a boolean"
        );
        assert_eq!(
            refusal(json!({ "rank": -1, "type": "composer_prediction_accepted" })),
            "composer_prediction_accepted: rank is not a non-negative integer"
        );
        assert_eq!(
            refusal(json!({ "rank": 0, "type": "get_composer_prediction" })),
            "get_composer_prediction: unexpected key \"rank\""
        );
    }

    #[test]
    fn summarizing_is_a_compact_and_a_tree_navigation_that_summarizes_nothing_else() {
        let summarizing = |v: Value| AgentCommand::parse(&v).unwrap().summarizing();
        assert!(summarizing(json!({ "type": "compact" })));
        assert!(summarizing(
            json!({ "entryId": "e1", "summarize": true, "type": "navigate_tree" })
        ));
        assert!(!summarizing(
            json!({ "entryId": "e1", "summarize": false, "type": "navigate_tree" })
        ));
        assert!(!summarizing(
            json!({ "entryId": "e1", "type": "navigate_tree" })
        ));
        assert!(!summarizing(json!({ "type": "get_entries" })));
    }

    #[test]
    fn serde_goes_through_the_wire_form() {
        let command: AgentCommand =
            serde_json::from_str(r#"{"type":"get_entries","since":"e1"}"#).unwrap();
        assert_eq!(
            command,
            AgentCommand::GetEntries {
                since: Some("e1".to_owned())
            }
        );
        assert_eq!(
            serde_json::to_string(&command).unwrap(),
            r#"{"type":"get_entries","since":"e1"}"#
        );
        assert!(serde_json::from_str::<AgentCommand>(r#"{"type":"bash"}"#).is_err());
    }
}
