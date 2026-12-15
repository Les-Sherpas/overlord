//! `overlord api get` and the `panel-read` verb.

use overlord_core::Error;
use overlord_core::http::{HttpClient, encode_uri_component};
use serde_json::Value;

use super::{Ctx, Handler, Output, Registry, is_success};
use crate::client::endpoint;
use crate::swarm::Swarm;
use crate::swarm::panel_read::panel_read;

/// An answer's body: its JSON when it is JSON, else its text (an event stream, a plain answer).
fn body_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
}

/// `path` as overlordd routes it: under `/api`, with the workspace's `project` when the path asks for none.
fn routed(path: &str, key: &str) -> Result<String, Error> {
    if !path.starts_with('/') {
        return Err(Error::refused(format!("the path starts with /: {path}")));
    }
    let under = if path == "/healthz" || path.starts_with("/api/") {
        path.to_owned()
    } else {
        format!("/api{path}")
    };
    Ok(if under.contains('?') {
        under
    } else {
        format!("{under}?project={}", encode_uri_component(key))
    })
}

/// Runs on the client: GETs `path` from overlordd as the client's own token proves it (a session's reads only the
/// API's allowlist), never with a key or token of overlordd's host.
async fn get(ctx: Ctx) -> Result<Output, Error> {
    let path = ctx.args.str("path").unwrap_or_default().to_owned();
    let key = ctx
        .args
        .str("project")
        .or_else(|| ctx.env.get("OVERLORD_KEY"))
        .ok_or_else(|| {
            Error::refused(
                "no workspace key: pass --project <key>, or run from a workspace's session",
            )
        })?
        .to_owned();
    let endpoint = endpoint(&ctx.env)?;
    let url = format!(
        "{}{}",
        endpoint.url.trim_end_matches('/'),
        routed(&path, &key)?
    );
    let bearer = format!("Bearer {}", endpoint.token);
    let reply = HttpClient::new(&ctx.env)?
        .raw("GET", &url, &[("authorization", &bearer)], None, None)
        .await
        .map_err(|e| Error::internal(e.to_string()))?;
    let body = body_of(&reply.body);
    if !is_success(reply.status) {
        let said = match &body {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        return Err(Error::refused(format!(
            "GET {path}: {} {said}",
            reply.status
        )));
    }
    Ok(match body {
        Value::String(text) => Output::Text(text),
        other => Output::Json(other),
    })
}

/// The table alone fails the verb; any other part that fails reads null.
async fn panel_read_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let key = ctx.key()?.to_owned();
    let db = ctx.take_db()?;
    let now = ctx.now;
    let swarm = Swarm::of(db, &ctx.env, ctx.clock.clone(), ctx.rpc()?)?;
    Ok(Output::Json(serde_json::to_value(
        panel_read(&swarm, &key, now).await?,
    )?))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("api get", Handler::async_fn(get))?;
    registry.set("panel-read", Handler::async_fn(panel_read_verb))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;
    use serde_json::json;

    #[test]
    fn routed_puts_a_bare_path_under_api_with_the_project() {
        assert_eq!(
            routed("/snapshot", "a b").unwrap(),
            "/api/snapshot?project=a%20b"
        );
        assert_eq!(routed("/api/todos", "k").unwrap(), "/api/todos?project=k");
        assert_eq!(routed("/healthz", "k").unwrap(), "/healthz?project=k");
        assert_eq!(
            routed("/sessions/x/status?project=o", "k").unwrap(),
            "/api/sessions/x/status?project=o"
        );
        assert_eq!(
            routed("snapshot", "k").unwrap_err().to_string(),
            "the path starts with /: snapshot"
        );
    }

    #[test]
    fn body_of_reads_json_else_text() {
        assert_eq!(body_of(r#"{"a":1}"#), json!({ "a": 1 }));
        assert_eq!(body_of("data: x"), json!("data: x"));
    }
}
