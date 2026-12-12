//! The watcher's one model call, straight from overlordd over HTTP and with a tool's `strict` flag kept, so a schema sent
//! is enforced. One route: Mimic at `mimic.url`, `POST {mimic.url}/v1/messages` with `Authorization: Bearer <key>`; the model
//! is `mimic/<model>[:<effort>]`. Mimic forwards `strict` to Anthropic.
//!
//! One request shape for every model: the `ticket_state` tool with `strict: true` and `tool_choice: auto`. Claude Sonnet 5.5
//! and Opus 5.5 refuse a forced tool (`tool_choice` `tool`/`any` answers 400), and strict tool use guarantees a schema-valid
//! input whenever the tool is called; the prompt asks for the call. A reply without it is a failure naming its `stop_reason`.
//! One request, its body built here, through the [`Transport`] seam: no retry, the watcher's backoff is the retry.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::http::{HttpClient, JSON_CONTENT_TYPE, Reply};
use overlord_core::{Env, Error};
use serde_json::{Value, json};

use crate::config::stored::WATCHERS_MODEL;
use crate::mimic::MimicError;
use crate::mimic::config;
use crate::mimic::gateway::{ANTHROPIC_VERSION, http_error};
use crate::model::model_failed;
use crate::rpc::BoxFuture;

/// The HTTP seam the call goes through: [`HttpClient::send`]'s shape, its reply whatever the status; a request that
/// got no reply is the failure's own text, the caller naming what it could not reach.
pub trait Transport: Send + Sync {
    fn send<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
        body: Option<String>,
        timeout: Duration,
    ) -> BoxFuture<'a, Reply>;
}

impl Transport for HttpClient {
    fn send<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
        body: Option<String>,
        timeout: Duration,
    ) -> BoxFuture<'a, Reply> {
        Box::pin(async move {
            HttpClient::send(self, method, url, headers, body, Some(timeout))
                .await
                .map_err(|err| Error::refused_with(err.to_string(), 2))
        })
    }
}

/// The tool the state arrives as.
pub const STATE_TOOL: &str = "ticket_state";
/// Room for the state and the thinking that counts toward it (Sonnet 5.5 thinks by default).
pub const MAX_TOKENS: u64 = 4096;
/// The provider a watcher can call.
pub const PREFIX: &str = "mimic/";
/// The `:level` suffixes that map to `output_config.effort`.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// A model ref resolved for the wire: the id Mimic takes, the effort its `:level` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub model: String,
    pub effort: Option<String>,
}

/// `mimic/claude-sonnet-5-5:low` → `claude-sonnet-5-5`, `low`; `mimic/auto` → `auto`, no effort. Another provider, an
/// empty id or a level outside [`EFFORTS`] is refused, naming the setting.
pub fn target(model: &str) -> Result<Target, Error> {
    let (base, level) = match model.split_once(':') {
        Some((base, level)) => (base, Some(level)),
        None => (model, None),
    };
    let Some(id) = base.strip_prefix(PREFIX) else {
        return Err(Error::refused(format!(
            "{WATCHERS_MODEL} is {model:?}: the ticket watcher calls its model through Mimic over HTTP, so only {PREFIX} models are callable"
        )));
    };
    if id.is_empty() {
        return Err(Error::refused(format!(
            "{WATCHERS_MODEL} is {model:?}: it names no model after the provider"
        )));
    }
    let effort = match level {
        None => None,
        Some(level) if EFFORTS.contains(&level) => Some(level.to_owned()),
        Some(level) => {
            return Err(Error::refused(format!(
                "{WATCHERS_MODEL} is {model:?}: its level {level:?} is not an effort the Messages API takes ({})",
                EFFORTS.join(", ")
            )));
        }
    };
    Ok(Target {
        model: id.to_owned(),
        effort,
    })
}

/// The `watchers.model` setting's check: refuse what [`target`] could not call.
pub fn check_model(model: &str) -> Result<(), Error> {
    target(model).map(|_| ())
}

/// One Messages request's body: the target's model, [`MAX_TOKENS`], the prompt as the one user message, the strict
/// `ticket_state` tool over `schema`, `tool_choice: auto`, and the target's effort as `output_config.effort` (none
/// named, none sent).
pub fn request(target: &Target, prompt: &str, schema: &Value) -> Value {
    let mut body = json!({
        "model": target.model,
        "max_tokens": MAX_TOKENS,
        "messages": [{"role": "user", "content": prompt}],
        "tools": [{
            "name": STATE_TOOL,
            "description": "Write the ticket's state as one tool call; every field is required.",
            "strict": true,
            "input_schema": schema,
        }],
        "tool_choice": {"type": "auto"},
    });
    if let (Some(effort), Some(fields)) = (&target.effort, body.as_object_mut()) {
        fields.insert("output_config".to_owned(), json!({"effort": effort}));
    }
    body
}

/// One call of `target` on `prompt`: the `ticket_state` tool's input, unvalidated (the caller's `state::parse` is the
/// check). Every other outcome is a [`model_failed`] saying why: Mimic not set up, `Mimic unreachable at <url>: …`, Mimic's
/// `"<status> <type>: <message>"`, or an answer that is not a message.
pub async fn call(
    target: &Target,
    prompt: &str,
    schema: &Value,
    http: &Arc<dyn Transport>,
    env: &Env,
    timeout: Duration,
) -> Result<Value, Error> {
    let mimic = config::load(env).map_err(|e| model_failed(e.report()))?;
    let url = format!("{}/v1/messages", mimic.url);
    let authorization = format!("Bearer {}", mimic.key);
    let headers = [
        ("content-type", JSON_CONTENT_TYPE),
        ("anthropic-version", ANTHROPIC_VERSION),
        ("authorization", authorization.as_str()),
    ];
    let body = request(target, prompt, schema).to_string();
    let reply = http
        .send("POST", &url, &headers, Some(body), timeout)
        .await
        .map_err(|e| {
            model_failed(
                MimicError::Unreachable {
                    url: mimic.url.clone(),
                    why: e.message().to_owned(),
                }
                .report(),
            )
        })?;
    if !reply.ok() {
        return Err(model_failed(
            MimicError::Status {
                url: mimic.url.clone(),
                status: reply.status,
                text: http_error(reply.status, &reply.body),
            }
            .report(),
        ));
    }
    let answer: Value = serde_json::from_str(&reply.body).map_err(|e| {
        model_failed(format!(
            "Mimic at {} answered a body that is not JSON: {e}",
            mimic.url
        ))
    })?;
    if !answer.is_object() {
        return Err(model_failed(format!(
            "Mimic at {} answered no message",
            mimic.url
        )));
    }
    tool_input(&answer)
}

/// The `ticket_state` call's input from a Messages answer (`content[]`'s `tool_use` block), else a failure naming its
/// `stop_reason`.
fn tool_input(answer: &Value) -> Result<Value, Error> {
    let input = answer
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|block| {
            (block.get("type").and_then(Value::as_str) == Some("tool_use")
                && block.get("name").and_then(Value::as_str) == Some(STATE_TOOL))
            .then(|| block.get("input").cloned())
            .flatten()
        });
    if let Some(input) = input {
        return Ok(input);
    }
    let stop = answer
        .get("stop_reason")
        .and_then(Value::as_str)
        .unwrap_or("none");
    Err(model_failed(match stop {
        "max_tokens" => format!(
            "Mimic's model ran out of tokens (max_tokens {MAX_TOKENS}) before calling {STATE_TOOL}"
        ),
        "refusal" => "Mimic's model refused to answer (stop_reason refusal)".to_owned(),
        other => {
            format!("Mimic's model answered without calling {STATE_TOOL} (stop_reason {other})")
        }
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn the_default_is_sonnet_on_mimic_at_low_effort() {
        assert_eq!(
            target(crate::config::stored::WATCHERS_MODEL_DEFAULT).unwrap(),
            Target {
                model: "claude-sonnet-5-5".to_owned(),
                effort: Some("low".to_owned())
            }
        );
    }

    #[test]
    fn a_mimic_tier_keeps_its_level() {
        assert_eq!(
            target("mimic/auto-eco:high").unwrap(),
            Target {
                model: "auto-eco".to_owned(),
                effort: Some("high".to_owned())
            }
        );
    }

    #[test]
    fn another_provider_or_level_is_refused_naming_the_setting() {
        for other in ["openai/gpt-5", "anthropic/claude-sonnet-5-5:low"] {
            let err = target(other).unwrap_err();
            assert!(err.message().contains("watchers.model"), "{err:?}");
            assert!(err.message().contains("only mimic/ models"), "{err:?}");
        }
        let err = target("mimic/claude-haiku-5-5:minimal").unwrap_err();
        assert!(
            err.message().contains("low, medium, high, xhigh, max"),
            "{err:?}"
        );
        assert!(target("mimic/").is_err());
    }

    #[test]
    fn the_request_is_the_messages_body_byte_for_byte() {
        let schema = json!({"type": "object"});
        let tool = json!({
            "name": STATE_TOOL,
            "description": "Write the ticket's state as one tool call; every field is required.",
            "strict": true,
            "input_schema": schema,
        });
        let with = request(
            &target("mimic/claude-sonnet-5-5:low").unwrap(),
            "p",
            &schema,
        );
        assert_eq!(
            with.to_string(),
            json!({
                "model": "claude-sonnet-5-5",
                "max_tokens": MAX_TOKENS,
                "messages": [{"role": "user", "content": "p"}],
                "tools": [tool],
                "tool_choice": {"type": "auto"},
                "output_config": {"effort": "low"},
            })
            .to_string()
        );
        let plain = request(&target("mimic/auto").unwrap(), "p", &schema);
        assert_eq!(
            plain.to_string(),
            json!({
                "model": "auto",
                "max_tokens": MAX_TOKENS,
                "messages": [{"role": "user", "content": "p"}],
                "tools": [tool],
                "tool_choice": {"type": "auto"},
            })
            .to_string()
        );
    }
}
