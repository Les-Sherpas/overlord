//! The watcher's one strict state tool over contained OMP inference. Tool calls are data, never executed.

use std::time::Duration;

use overlord_core::{Env, Error, RealExec};
use serde_json::{Value, json};

use super::call::{MAX_TOKENS, STATE_TOOL};
use crate::config::stored::WATCHERS_MODEL;
use crate::model::{gateway, model_failed};
use crate::store::stored::ModelValue;

// Some providers reject a configurable output-token limit. Independently bound the state we accept.
const MAX_ARGUMENT_BYTES: usize = 32 * 1024;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

pub(super) async fn call(
    model: &ModelValue,
    prompt: &str,
    schema: &Value,
    env: &Env,
    timeout: Duration,
) -> Result<Value, Error> {
    let selector = model.value.as_str();
    let exact = model.choice.as_ref().map(|choice| choice.model.as_str());
    let body = json!({
        "model": selector,
        "input": prompt,
        "max_output_tokens": MAX_TOKENS,
        "tool_choice": "auto",
        "tools": [{
            "type": "function",
            "name": STATE_TOOL,
            "description": "Write the ticket's state as one tool call; every field is required.",
            "strict": true,
            "parameters": schema,
        }],
    });
    let exec = RealExec::new(env.clone());
    gateway::infer(
        &exec,
        env,
        gateway::Route::Responses,
        &body,
        timeout,
        MAX_OUTPUT_BYTES,
    )
    .await
    .and_then(|reply| reply.completed(selector, exact))
    .and_then(|body| tool_input(&body))
    .map_err(|why| model_failed(format!("{WATCHERS_MODEL} {selector:?}: {why}")))
}

fn tool_input(body: &Value) -> Result<Value, String> {
    let output = body
        .get("output")
        .and_then(Value::as_array)
        .ok_or_else(|| "OMP model returned no output".to_owned())?;
    let mut arguments = None;
    for item in output {
        match item.get("type").and_then(Value::as_str) {
            Some("message" | "reasoning") => {}
            Some("function_call")
                if arguments.is_none()
                    && item.get("name").and_then(Value::as_str) == Some(STATE_TOOL) =>
            {
                arguments = Some(
                    item.get("arguments")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("{STATE_TOOL} returned no arguments"))?,
                );
            }
            _ => return Err(format!("OMP model must return only one {STATE_TOOL} call")),
        }
    }
    let arguments = arguments.ok_or_else(|| format!("OMP model did not call {STATE_TOOL}"))?;
    if arguments.len() > MAX_ARGUMENT_BYTES {
        return Err(format!(
            "{STATE_TOOL} arguments exceed the watcher output limit"
        ));
    }
    serde_json::from_str(arguments).map_err(|e| format!("invalid {STATE_TOOL} arguments: {e}"))
}
