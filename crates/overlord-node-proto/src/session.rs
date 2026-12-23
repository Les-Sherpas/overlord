//! The session host's wire types: what a child is started with, what overlordd knows of it, a prompt's images and a
//! form's answer. overlordd's session host (`overlord::rpc`) uses them in-process and in its store; `overlord-node/1`
//! carries them unchanged inside `spawn`, `send`, `event` and `ask`, so a node's session has no second model.

use std::borrow::Cow;
use std::collections::BTreeMap;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

/// A completed review reported by the managed OMP review runtime, not by an agent message or tool result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OwnerReviewReceipt {
    pub version: u32,
    pub run_id: String,
    /// OMP's conversation ID, independent of the Overlord session name and the transcript path.
    pub session_id: String,
    pub method: OwnerReviewMethod,
    pub repository: String,
    pub pull_request: i64,
    pub head: String,
    pub merge_base: String,
    pub started_at: String,
    pub completed_at: String,
    pub verdict: OwnerReviewVerdict,
    pub open_findings: i64,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum OwnerReviewMethod {
    OmpReview,
    OcrDelegate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OwnerReviewVerdict {
    Clean,
    Findings,
}

/// The exact target and ownership epoch admitted by the central host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnerReviewRequest {
    pub workspace: String,
    pub repository: String,
    pub pull_request: i64,
    pub method: OwnerReviewMethod,
    pub slot_no: i64,
    pub head: String,
    pub merge_base: String,
    pub incarnation: i64,
    pub epoch: i64,
}

/// What `RpcHost.start` asks the session host to run.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpawnSpec {
    pub session: String,
    /// From `open_home`; `None` when the caller has no record of it (`overlord session set-model` runs in another
    /// process): the session host's own copy of the home wins.
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
    pub label: Option<String>,
    pub model: Option<String>,
    /// Configured thinking selector, separate from the model. When absent, the model may be a legacy selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    /// The model is a verified catalog ID, not a legacy selector.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub model_exact: bool,
    pub restore: Option<String>,
    /// The one file appended to the system prompt: the common prompt, then the session's profile (the agent keeps only
    /// the last `--append-system-prompt`).
    #[serde(rename = "appendSystemPrompt")]
    pub append_system_prompt: Vec<String>,
    /// Extra omp config overlays, each a `--config` after omp's own (an A/B arm's skill filter). Absent in a store
    /// older than the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config: Vec<String>,
    /// Plugin folders omp loads for this session, each a `--plugin-dir` (the dev folders of `plugins.dev_dirs`). Absent
    /// in a store older than the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_dirs: Vec<String>,
    /// Set on a spin-off: the child forks another session's transcript instead of resuming one, and the host keeps
    /// it out of its store, never hibernates it and never restarts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<Fork>,
}

impl std::fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpawnSpec")
            .field("session", &self.session)
            .field("cwd", &self.cwd)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// What a spin-off forks, and where its own session file lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fork {
    /// The session file the fork copies; read only.
    pub source: String,
    /// The directory the fork's own session file is written in (`--session-dir`).
    #[serde(rename = "sessionDir")]
    pub session_dir: String,
}

impl SpawnSpec {
    /// The spec of an entry nobody started yet: the session's name, nothing else.
    pub fn blank(session: &str) -> SpawnSpec {
        SpawnSpec {
            session: session.to_owned(),
            cwd: None,
            env: BTreeMap::new(),
            label: None,
            model: None,
            thinking: None,
            model_exact: false,
            restore: None,
            append_system_prompt: Vec::new(),
            config: Vec::new(),
            plugin_dirs: Vec::new(),
            fork: None,
        }
    }
}

/// What the supervisor knows about one session's child.
#[allow(
    clippy::struct_excessive_bools,
    reason = "a status is a bag of independent facts"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionStatus {
    pub running: bool,
    pub ready: bool,
    pub session: Option<String>,
    pub settled: Option<bool>,
    pub pid: Option<u32>,
    pub argv: Vec<String>,
    /// The child holds a form (`ask`) nobody answered yet: its status word reads `blocked` then.
    pub asking: bool,
    /// Where its agent runs (`home`, or the spec's `cwd`); `None` before either named one, and from a session host
    /// older than the field.
    #[serde(default)]
    pub cwd: Option<String>,
    /// How much of the model's context window the session fills, as the agent's `get_state` last said; `None` when it
    /// cannot say (a fresh session, a model without a known window) and from a session host older than the field.
    #[serde(default)]
    pub context: Option<ContextUsage>,
    /// The agent is compacting the session now (`get_state`'s `isCompacting`).
    #[serde(default)]
    pub compacting: bool,
    /// The child's `ready` frame said `supportsComposerPredictions`: it takes the composer-prediction commands. Stock
    /// omp does not, and a session host older than the field never says it.
    #[serde(default)]
    pub composer_predictions: bool,
    /// Why the session host stopped restarting its agent: repeated early exits or an unavailable saved model choice.
    /// `None` while it runs or may still restart, and from a session host older than the field. A start clears it.
    #[serde(default)]
    pub failed: Option<String>,
}

impl SessionStatus {
    /// No child runs: `last` with its child gone, or a status of nothing when there was none.
    pub fn not_running(last: Option<SessionStatus>) -> SessionStatus {
        let last = last.unwrap_or(SessionStatus {
            running: false,
            ready: false,
            session: None,
            settled: None,
            pid: None,
            argv: Vec::new(),
            asking: false,
            cwd: None,
            context: None,
            compacting: false,
            composer_predictions: false,
            failed: None,
        });
        SessionStatus {
            running: false,
            ready: false,
            settled: None,
            asking: false,
            compacting: false,
            ..last
        }
    }
}

/// `get_state`'s `contextUsage`: what the session holds against the model's window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContextUsage {
    /// Tokens in context now; `None` right after a compaction, until the next turn measures it.
    pub tokens: Option<u64>,
    #[serde(rename = "contextWindow")]
    pub context_window: u64,
    /// 0 to 100 and beyond when over the window.
    pub percent: f64,
}

/// `percent` is never NaN (`from_state` refuses it, and a wire value cannot be), so equality is total.
impl Eq for ContextUsage {}

impl ContextUsage {
    /// `get_state`'s `contextUsage` object; `None` when it is absent or has no usable window or percent.
    pub fn from_state(data: &Value) -> Option<ContextUsage> {
        let usage = data.get("contextUsage")?;
        let percent = usage
            .get("percent")?
            .as_f64()
            .filter(|p| p.is_finite() && *p >= 0.0)?;
        let context_window = usage.get("contextWindow")?.as_u64().filter(|w| *w > 0)?;
        Some(ContextUsage {
            tokens: usage.get("tokens").and_then(Value::as_u64),
            context_window,
            percent,
        })
    }
}

/// How a prompt joins a running turn (the agent's `streamingBehavior`): now (`steer`) or once it would stop
/// (`followUp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StreamingBehavior {
    Steer,
    FollowUp,
}

impl StreamingBehavior {
    /// Its wire name: `steer` or `followUp`.
    pub fn as_str(self) -> &'static str {
        match self {
            StreamingBehavior::Steer => "steer",
            StreamingBehavior::FollowUp => "followUp",
        }
    }
}

/// The picture types the agent's `ImageContent` takes.
pub const IMAGE_MIME_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The agent's `ImageContent`: a picture a prompt or steer carries, base64 in `data`. On the wire
/// `{"type":"image","data":…,"mimeType":…}`, and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageContent {
    pub data: String,
    pub mime_type: String,
}

impl ImageContent {
    /// Its wire form.
    pub fn to_json(&self) -> Value {
        json!({ "type": "image", "data": self.data, "mimeType": self.mime_type })
    }

    /// One image, strict: exactly `type` (`"image"`), a non-empty `data` and a `mimeType` of [`IMAGE_MIME_TYPES`].
    pub fn parse(value: Value) -> Result<ImageContent, String> {
        let Value::Object(mut fields) = value else {
            return Err("an image is not an object".to_owned());
        };
        if let Some(extra) = fields
            .keys()
            .find(|k| !matches!(k.as_str(), "type" | "data" | "mimeType"))
        {
            return Err(format!(
                "an image has an unexpected key {}",
                Value::from(extra.as_str())
            ));
        }
        if fields.get("type").and_then(Value::as_str) != Some("image") {
            return Err("an image's type is not \"image\"".to_owned());
        }
        let data = match fields.remove("data") {
            Some(Value::String(data)) if !data.is_empty() => data,
            _ => return Err("an image's data is not a non-empty string".to_owned()),
        };
        let mime_type = match fields.remove("mimeType") {
            Some(Value::String(mime)) if IMAGE_MIME_TYPES.contains(&mime.as_str()) => mime,
            _ => {
                return Err(format!(
                    "an image's mimeType is not one of {}",
                    IMAGE_MIME_TYPES.join(", ")
                ));
            }
        };
        Ok(ImageContent { data, mime_type })
    }
}

impl Serialize for ImageContent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ImageContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        ImageContent::parse(Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

impl JsonSchema for ImageContent {
    fn schema_name() -> Cow<'static, str> {
        "ImageContent".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "The agent's `ImageContent`: a picture a prompt carries, base64 in `data`.",
            "type": "object",
            "properties": {
                "type": { "const": "image" },
                "data": { "type": "string", "minLength": 1 },
                "mimeType": { "enum": IMAGE_MIME_TYPES }
            },
            "required": ["type", "data", "mimeType"],
            "additionalProperties": false
        })
    }
}

/// A host's answer to a form: the submitted values by control name, or a cancellation. On the wire
/// `{"cancelled":true}` or `{"data":{…}}`, each value a string, a number, a boolean (a `<booldeck>` card) or an array
/// of strings.
#[derive(Debug, Clone, PartialEq)]
pub enum AskReply {
    Cancelled,
    Data(Map<String, Value>),
}

impl AskReply {
    /// Its wire form.
    pub fn to_json(&self) -> Value {
        match self {
            AskReply::Cancelled => json!({ "cancelled": true }),
            AskReply::Data(data) => json!({ "data": data }),
        }
    }
}

impl TryFrom<&Value> for AskReply {
    type Error = String;

    /// `{"cancelled":true}` first, then `{"data":{…}}` (zod's union order); other keys are ignored.
    fn try_from(value: &Value) -> Result<AskReply, String> {
        let fields = value.as_object().ok_or("a reply is not an object")?;
        if fields.get("cancelled") == Some(&Value::Bool(true)) {
            return Ok(AskReply::Cancelled);
        }
        let data = fields
            .get("data")
            .and_then(Value::as_object)
            .ok_or("a reply is neither {\"cancelled\":true} nor {\"data\":{…}}")?;
        for (name, v) in data {
            let fits = match v {
                Value::String(_) | Value::Number(_) | Value::Bool(_) => true,
                Value::Array(items) => items.iter().all(Value::is_string),
                _ => false,
            };
            if !fits {
                return Err(format!(
                    "a reply's {} is not a string, a number, a boolean or an array of strings",
                    Value::from(name.as_str())
                ));
            }
        }
        Ok(AskReply::Data(data.clone()))
    }
}

impl Serialize for AskReply {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AskReply {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        AskReply::try_from(&Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

impl JsonSchema for AskReply {
    fn schema_name() -> Cow<'static, str> {
        "AskReply".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A host's answer to a form: a cancellation, or the submitted values by control name.",
            "anyOf": [
                {
                    "type": "object",
                    "properties": { "cancelled": { "const": true } },
                    "required": ["cancelled"]
                },
                {
                    "type": "object",
                    "properties": {
                        "data": {
                            "type": "object",
                            "additionalProperties": {
                                "anyOf": [
                                    { "type": "string" },
                                    { "type": "number" },
                                    { "type": "boolean" },
                                    { "type": "array", "items": { "type": "string" } }
                                ]
                            }
                        }
                    },
                    "required": ["data"]
                }
            ]
        })
    }
}

/// A form (`ask`) a child raised: `request` is the agent's id for it, `html` the form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ask {
    pub session: String,
    pub pid: u32,
    pub request: String,
    pub html: String,
}

/// No TS test file: the wire's own cases (Task 1 of the session-host plan).
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    fn image() -> ImageContent {
        ImageContent {
            data: "aGk=".to_owned(),
            mime_type: "image/png".to_owned(),
        }
    }

    fn usage(object: &Value) -> Option<ContextUsage> {
        ContextUsage::from_state(&json!({ "contextUsage": object }))
    }

    #[test]
    fn context_usage_reads_the_tokens_window_and_percent_the_agent_reports() {
        assert_eq!(
            usage(&json!({ "tokens": 1200, "contextWindow": 200_000, "percent": 0.6 })),
            Some(ContextUsage {
                tokens: Some(1200),
                context_window: 200_000,
                percent: 0.6
            })
        );
        // Right after a compaction the tokens are not measured yet.
        for object in [
            json!({ "tokens": null, "contextWindow": 10, "percent": 0.0 }),
            json!({ "contextWindow": 10, "percent": 0.0 }),
        ] {
            assert_eq!(usage(&object).map(|u| u.tokens), Some(None));
        }
    }

    #[test]
    fn context_usage_is_none_without_a_usable_window_or_percent() {
        for object in [
            json!({ "contextWindow": 10, "percent": -1.0 }),
            json!({ "contextWindow": 10, "percent": "40" }),
            json!({ "contextWindow": 10 }),
            json!({ "contextWindow": 0, "percent": 1.0 }),
            json!({ "percent": 1.0 }),
            json!({ "contextWindow": "10", "percent": 1.0 }),
        ] {
            assert_eq!(usage(&object), None, "{object}");
        }
        assert_eq!(ContextUsage::from_state(&json!({})), None);
    }

    #[test]
    fn a_status_without_cwd_reads_as_no_home() {
        let status: SessionStatus = serde_json::from_value(json!({
            "argv": ["agent"], "asking": false, "pid": 7, "ready": true, "running": true,
            "session": null, "settled": true,
        }))
        .unwrap();
        assert_eq!(status.cwd, None);
        assert_eq!(status.pid, Some(7));
    }

    #[test]
    fn reads_an_ask_reply_of_either_shape_and_refuses_other_values() {
        assert_eq!(
            AskReply::try_from(&json!({ "cancelled": true })),
            Ok(AskReply::Cancelled)
        );
        let data = json!({ "a": "x", "n": 3, "l": ["p"] });
        assert_eq!(
            AskReply::try_from(&json!({ "data": data })),
            Ok(AskReply::Data(data.as_object().unwrap().clone()))
        );
        assert!(AskReply::try_from(&json!({ "data": { "a": true } })).is_ok());
        assert!(AskReply::try_from(&json!({ "data": { "a": null } })).is_err());
        assert!(AskReply::try_from(&json!({ "data": { "a": [1] } })).is_err());
        assert!(AskReply::try_from(&json!({ "cancelled": false })).is_err());
        let back: AskReply = serde_json::from_str(r#"{"cancelled":true}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            r#"{"cancelled":true}"#
        );
    }

    #[test]
    fn an_image_serialises_as_agents_image_content() {
        assert_eq!(
            serde_json::to_string(&image()).unwrap(),
            r#"{"type":"image","data":"aGk=","mimeType":"image/png"}"#
        );
        let back: ImageContent =
            serde_json::from_str(r#"{"type":"image","data":"aGk=","mimeType":"image/png"}"#)
                .unwrap();
        assert_eq!(back, image());
    }

    #[test]
    fn a_blank_spec_names_only_the_session() {
        let spec = SpawnSpec::blank("A");
        assert_eq!(
            serde_json::to_value(&spec).unwrap(),
            json!({
                "session": "A", "cwd": null, "env": {}, "label": null, "model": null, "restore": null,
                "appendSystemPrompt": [],
            })
        );
    }

    #[test]
    fn a_legacy_model_selector_round_trips_without_exact_provenance() {
        let wire = json!({
            "session": "A", "cwd": null, "env": {}, "label": null, "model": "p/m:high",
            "restore": null, "appendSystemPrompt": [],
        });
        let spec: SpawnSpec = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(spec.model.as_deref(), Some("p/m:high"));
        assert_eq!(spec.thinking, None);
        assert!(!spec.model_exact);
        assert_eq!(serde_json::to_value(spec).unwrap(), wire);
    }

    #[test]
    fn an_exact_literal_model_round_trips_without_an_explicit_effort() {
        let wire = json!({
            "session": "A", "cwd": null, "env": {}, "label": null, "model": "p/m:high",
            "model_exact": true, "restore": null, "appendSystemPrompt": [],
        });
        let spec: SpawnSpec = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(spec.model.as_deref(), Some("p/m:high"));
        assert_eq!(spec.thinking, None);
        assert!(spec.model_exact);
        assert_eq!(serde_json::to_value(spec).unwrap(), wire);
    }

    #[test]
    fn a_spec_still_carrying_a_runtime_parses_and_the_key_is_ignored() {
        let mut v = serde_json::to_value(SpawnSpec::blank("Ann")).unwrap();
        v["runtime"] = json!("native");
        assert_eq!(
            serde_json::from_value::<SpawnSpec>(v).unwrap(),
            SpawnSpec::blank("Ann")
        );
    }

    #[test]
    fn an_image_is_the_agents_shape_and_nothing_else() {
        let ok = json!({ "type": "image", "data": "aGk=", "mimeType": "image/png" });
        assert_eq!(ImageContent::parse(ok).unwrap(), image());
        for bad in [
            json!({ "type": "image", "data": "aGk=", "mimeType": "image/bmp" }),
            json!({ "type": "image", "data": "", "mimeType": "image/png" }),
            json!({ "type": "image", "data": "aGk=", "mimeType": "image/png", "x": 1 }),
            json!({ "type": "text", "data": "aGk=", "mimeType": "image/png" }),
            json!({ "data": "aGk=", "mimeType": "image/png" }),
        ] {
            assert!(ImageContent::parse(bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(
            serde_json::to_value(StreamingBehavior::FollowUp).unwrap(),
            json!("followUp")
        );
    }
}
