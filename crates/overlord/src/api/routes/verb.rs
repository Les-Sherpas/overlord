//! `POST /api/verb`: one `overlord` verb run by overlordd for the client that asks, as the principal its credential
//! proved. The body carries the argv and what the client read on its side (stdin, the files its options name, its
//! working directory and checkout's `origin`); the answer is what the CLI prints and its exit code, a refusal
//! included, so a thin client prints it as it is. Audited as `verb.run`, its target the verb's path.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::{BodyCap, audited};
use crate::api::http::ApiError;
use crate::api::{Call, Principal, Reply, Shared, Target, ok, schema};
use crate::approvals::Hand;
use crate::caller;
use crate::cli::{Inputs, Invocation};
use crate::client::{CLI_HEADER, CLI_PROTOCOL};

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(
        audited("verb.run", Target::Body(verb_path))
            .cap(BodyCap::verb())
            .on(routes!(run_verb)),
    )
}

/// Run one overlord verb for the caller: a client token (a session, the user), the bearer (overlordd, as itself) or the user's session. The leaf's access class, then the verb's own gates, decide; the answer is what the CLI prints and its exit code.
#[utoipa::path(
    post,
    path = "/verb",
    tag = "actions",
    request_body(content = schema::VerbBody),
    responses(
        (status = 200, description = "The verb ran (a refusal included): its exit code, stdout and stderr", body = crate::api::verbs::Ran),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's token outside its verbs and reads, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 413, description = "The body is larger than 8 MiB", body = schema::Error)
    )
)]
async fn run_verb(call: Call, Json(body): Json<schema::VerbBody>) -> Result<Reply, ApiError> {
    refuse_other_protocol(call.header(CLI_HEADER))?;
    let principal = principal_of(call.principal.as_ref())?;
    let hand = if call.from_web_session() {
        Hand::Panel
    } else {
        Hand::Token
    };
    let invocation = Invocation {
        principal: Some(principal),
        inputs: inputs_of(&body)?,
        hand,
        ..Invocation::default()
    };
    let argv = body.argv;
    let verbs = Arc::clone(&call.deps.verbs);
    let shown = argv.clone();
    let ran = tokio::task::spawn_blocking(move || verbs.run_for(&shown, invocation))
        .await
        .map_err(overlord_core::Error::internal)??;
    let detail = format!("exit {}", ran.code);
    let refused = ran.code != 0;
    let polled = polled(&argv);
    Ok(ok(ran)?.detail(detail).refused(refused).unaudited(polled))
}

/// A client that names its wire protocol speaks this build's, else the request is refused naming both: an older or
/// newer `overlord` would misread the answer. A caller that names none (curl, the panel) is not checked.
fn refuse_other_protocol(said: Option<&str>) -> Result<(), ApiError> {
    match said {
        Some(said) if said != CLI_PROTOCOL.to_string() => Err(ApiError::Http(
            axum::http::StatusCode::BAD_REQUEST,
            format!(
                "this client speaks verb protocol {said}, overlordd speaks {CLI_PROTOCOL}: upgrade the older side"
            ),
        )),
        _ => Ok(()),
    }
}

/// The principal a verb runs as: a session's client token is that session in its workspace, the user's token or session is
/// the user, the bearer is overlordd itself.
fn principal_of(principal: Option<&Principal>) -> Result<caller::Principal, ApiError> {
    match principal {
        Some(Principal::Child { session, workspace }) => Ok(caller::Principal::Session {
            name: session.clone(),
            workspace: workspace.clone(),
        }),
        Some(Principal::User { .. } | Principal::Session { .. }) => Ok(caller::Principal::User),
        Some(Principal::Bearer) => Ok(caller::Principal::System),
        Some(Principal::Condition { .. }) => Err(ApiError::Http(
            axum::http::StatusCode::FORBIDDEN,
            "a condition token runs no verb".into(),
        )),
        None => Err(ApiError::Http(
            axum::http::StatusCode::UNAUTHORIZED,
            "no caller: a verb runs for a client's token".into(),
        )),
    }
}

fn decoded(field: &str, text: &str) -> Result<Vec<u8>, ApiError> {
    STANDARD
        .decode(text)
        .map_err(|_| ApiError::Invalid(format!("✖ Invalid base64-encoded string\n  → at {field}")))
}

/// What the client read, every input marked as the client's: overlordd never reads its own for a client's verb.
fn inputs_of(body: &schema::VerbBody) -> Result<Inputs, ApiError> {
    let stdin = body
        .stdin
        .as_deref()
        .map(|s| decoded("stdin", s))
        .transpose()?;
    let mut files = BTreeMap::new();
    for (path, content) in body.files.iter().flatten() {
        files.insert(path.clone(), decoded(&format!("files.{path}"), content)?);
    }
    Ok(Inputs {
        remote: true,
        stdin,
        files,
        cwd: body.cwd.clone(),
        origin: body.origin.clone(),
    })
}

/// The hidden verbs a session runs before every tool call or on a timer (the merge guard's facts, a queued run's
/// wait): one audit row each would grow `web_audit` by thousands of rows per session a
/// day and bury the verbs a session chose to run, so a success writes none; a refusal still does.
fn polled(argv: &[String]) -> bool {
    let words: Vec<&str> = argv.iter().take(2).map(String::as_str).collect();
    matches!(
        words.as_slice(),
        [
            "guard",
            "facts" | "push-record" | "queue-state" | "queue-on"
        ]
    )
}

/// The audit row's target: the verb's leading words (no option, so no value a flag carries lands in the audit).
fn verb_path(body: &[u8]) -> String {
    let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    body.get("argv")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take_while(|word| !word.starts_with('-'))
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}
