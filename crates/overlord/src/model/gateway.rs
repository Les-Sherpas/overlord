//! Contained, inference-only OMP. A request can describe tools but OMP does not execute them or open a session here.

use std::time::Duration;

use overlord_core::Env;
use overlord_core::exec::{Call, Exec};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::omp::{Contained, contained, omp_not_found, omp_program};

use super::failure_reason;

#[derive(Clone, Copy)]
pub(crate) enum Route {
    Responses,
    Embeddings,
}

impl Route {
    pub(crate) const fn path(self) -> &'static str {
        match self {
            Self::Responses => "/v1/responses",
            Self::Embeddings => "/v1/embeddings",
        }
    }
}

#[derive(Serialize)]
struct Request<'a, T> {
    id: u64,
    path: &'static str,
    body: &'a T,
}

#[derive(Deserialize)]
pub(crate) struct Reply {
    id: u64,
    pub status: u16,
    pub body: Value,
}

/// One exact inference call, without fallback even when OMP has fallback chains. The caller owns the deadline,
/// the retained output limit and any tool execution implied by the result.
pub(crate) async fn infer(
    exec: &dyn Exec,
    env: &Env,
    route: Route,
    body: &impl Serialize,
    timeout: Duration,
    output_limit: usize,
) -> Result<Reply, String> {
    let program = omp_program(env);
    let tmp = std::path::absolute(env.tmpdir()).map_err(|e| format!("a temp root for OMP: {e}"))?;
    let cwd = tempfile::Builder::new()
        .prefix("overlord-inference-")
        .tempdir_in(&tmp)
        .map_err(|e| format!("a temp dir for OMP: {e}"))?;
    let mut request = serde_json::to_vec(&Request {
        id: 1,
        path: route.path(),
        body,
    })
    .map_err(|e| format!("encoding the OMP request: {e}"))?;
    request.push(b'\n');
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new([program.as_str(), "auth-gateway", "stdio", "--exact-model"])
        .cwd(cwd.path())
        .stdin(request)
        .raw_out()
        .output_limit(output_limit)
        .env_add("TMPDIR", tmp.to_string_lossy())
        .timeout(timeout);
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    let ran = exec.run_async(&call).await;
    if ran.program_missing() {
        return Err(omp_not_found(&program));
    }
    if ran.output_exceeded {
        return Err("OMP exceeded the model output limit".to_owned());
    }
    if ran.timed_out {
        return Err(format!("OMP did not answer within {timeout:?}"));
    }
    if ran.code != 0 {
        return Err(failure_reason(&ran.err, ran.code));
    }
    read_reply(&ran.raw)
}

fn read_reply(bytes: &[u8]) -> Result<Reply, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("invalid OMP reply: {e}"))?;
    let Some((ready, reply)) = text.trim_end().split_once('\n') else {
        return Err("OMP did not send a gateway reply".to_owned());
    };
    let ready: Value =
        serde_json::from_str(ready).map_err(|e| format!("invalid OMP greeting: {e}"))?;
    if ready.get("ready").and_then(Value::as_bool) != Some(true) {
        return Err("OMP did not send a gateway greeting".to_owned());
    }
    let reply: Reply =
        serde_json::from_str(reply).map_err(|e| format!("invalid OMP reply: {e}"))?;
    if reply.id != 1 {
        return Err("OMP answered a different gateway request".to_owned());
    }
    Ok(reply)
}

impl Reply {
    pub(crate) fn diagnostic(&self) -> String {
        let reason = self
            .body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("no error message");
        if self.status == 404 && reason.starts_with("No available model matches") {
            // OMP gives the same error for unavailable auth, an unknown/disabled model and an unsupported effort.
            return format!(
                "OMP gateway HTTP 404: {reason}; check provider authentication, model and effort"
            );
        }
        format!("OMP gateway HTTP {}: {reason}", self.status)
    }

    /// Check the model OMP actually routed, not a provider-supplied identity. The pinned exact gateway only
    /// strips a supported effort suffix, and never strips it when the whole selector is a literal model.
    pub(crate) fn check_model(&self, selector: &str) -> Result<(), String> {
        let answered = self.body.get("model").and_then(Value::as_str);
        if answered == Some(selector)
            || selector
                .rsplit_once(':')
                .is_some_and(|(base, effort)| answered == Some(base) && is_exact_effort(effort))
        {
            Ok(())
        } else {
            Err("OMP gateway answered with a different model".to_owned())
        }
    }

    /// Require the saved routing identity when known; otherwise use the legacy selector check.
    pub(crate) fn completed(
        self,
        selector: &str,
        exact_model: Option<&str>,
    ) -> Result<Value, String> {
        if self.status != 200 {
            return Err(self.diagnostic());
        }
        if let Some(exact_model) = exact_model {
            if self.body.get("model").and_then(Value::as_str) != Some(exact_model) {
                return Err("OMP gateway answered with a different model".to_owned());
            }
        } else {
            self.check_model(selector)?;
        }
        let status = self
            .body
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("missing");
        if status != "completed" {
            let reason = self
                .body
                .pointer("/incomplete_details/reason")
                .or_else(|| self.body.pointer("/error/message"))
                .and_then(Value::as_str)
                .unwrap_or(status);
            return Err(format!("OMP model did not complete: {reason}"));
        }
        Ok(self.body)
    }
}

/// Effort suffixes interpreted by the pinned exact OMP gateway, not the CLI's shorter aliases or control values.
pub(crate) fn is_exact_effort(value: &str) -> bool {
    matches!(
        value,
        "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "persistent"
    )
}
