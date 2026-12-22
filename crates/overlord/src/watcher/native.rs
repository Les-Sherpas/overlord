//! One inference-only request to OMP's stdio auth gateway. The gateway uses the contained OMP credentials
//! and provider adapters, without an agent session or a tool executor. It returns tool arguments as data.

use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error, RealExec};
use serde::Deserialize;
use serde_json::{Value, json};

use super::call::{MAX_TOKENS, STATE_TOOL};
use crate::config::stored::WATCHERS_MODEL;
use crate::model::{failure_reason, model_failed};
use crate::omp::{Contained, contained, omp_not_found, omp_program};

// Some providers reject a configurable output-token limit. Independently bound the state we accept.
const MAX_ARGUMENT_BYTES: usize = 32 * 1024;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

pub(super) async fn call(
    model: &str,
    prompt: &str,
    schema: &Value,
    env: &Env,
    timeout: Duration,
) -> Result<Value, Error> {
    let failed = |why: &str| model_failed(format!("{WATCHERS_MODEL} {model:?}: {why}"));
    let program = omp_program(env);
    let tmp = std::path::absolute(env.tmpdir())
        .map_err(|e| failed(&format!("a temp root for OMP: {e}")))?;
    let cwd = tempfile::Builder::new()
        .prefix("overlord-watcher-")
        .tempdir_in(&tmp)
        .map_err(|e| failed(&format!("a temp dir for OMP: {e}")))?;
    // The Responses codec keeps `strict` on the function, even when the upstream speaks another API.
    let mut request = serde_json::to_vec(&json!({
        "id": 1,
        "path": "/v1/responses",
        "body": {
            "model": model,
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
        },
    }))
    .map_err(|e| failed(&format!("encoding the OMP request: {e}")))?;
    request.push(b'\n');
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new([program.as_str(), "auth-gateway", "stdio", "--exact-model"])
        .cwd(cwd.path())
        .stdin(request)
        .raw_out()
        .output_limit(MAX_OUTPUT_BYTES)
        .env_add("TMPDIR", tmp.to_string_lossy())
        .timeout(timeout);
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    let ran = RealExec::new(env.clone()).run_async(&call).await;
    if ran.program_missing() {
        return Err(failed(&omp_not_found(&program)));
    }
    if ran.output_exceeded {
        return Err(failed("OMP exceeded the watcher output limit"));
    }
    if ran.timed_out {
        return Err(failed(&format!("OMP did not answer within {timeout:?}")));
    }
    if ran.code != 0 {
        return Err(failed(&failure_reason(&ran.err, ran.code)));
    }
    read_reply(model, &ran.raw).map_err(|why| failed(&why))
}

#[derive(Deserialize)]
struct Frame {
    id: u64,
    status: u16,
    body: Value,
}

/// Effort suffixes that the exact gateway can interpret rather than treating as part of a literal model ID.
pub(crate) fn is_effort(value: &str) -> bool {
    matches!(
        value,
        "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "persistent"
    )
}

fn read_reply(model: &str, bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("invalid OMP reply: {e}"))?;
    let Some((ready, reply)) = text.trim_end().split_once('\n') else {
        return Err("OMP did not send a gateway reply".to_owned());
    };
    let ready: Value =
        serde_json::from_str(ready).map_err(|e| format!("invalid OMP greeting: {e}"))?;
    if ready.get("ready").and_then(Value::as_bool) != Some(true) {
        return Err("OMP did not send a gateway greeting".to_owned());
    }
    let Frame { id, status, body } =
        serde_json::from_str(reply).map_err(|e| format!("invalid OMP reply: {e}"))?;
    if id != 1 {
        return Err("OMP answered a different gateway request".to_owned());
    }
    if status != 200 {
        let reason = body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("no error message");
        return Err(format!("OMP gateway HTTP {status}: {reason}"));
    }
    let answered_model = body.get("model").and_then(Value::as_str);
    // OMP's exactCandidate prefers a literal, refusing an unavailable literal rather than stripping it.
    // The response echoes OMP's routed identity, not a provider-supplied model. Only an effort is stripped.
    let matched_effort = model
        .rsplit_once(':')
        .is_some_and(|(base, suffix)| answered_model == Some(base) && is_effort(suffix));
    if answered_model != Some(model) && !matched_effort {
        return Err("OMP gateway answered with a different model".to_owned());
    }
    let status = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("missing");
    if status != "completed" {
        let reason = body
            .pointer("/incomplete_details/reason")
            .or_else(|| body.pointer("/error/message"))
            .and_then(Value::as_str)
            .unwrap_or(status);
        return Err(format!("OMP model did not complete: {reason}"));
    }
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
