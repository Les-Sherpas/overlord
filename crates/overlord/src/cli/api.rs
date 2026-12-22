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
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    let mut under = String::new();
    if route != "/healthz" && !route.starts_with("/api/") {
        under.push_str("/api");
    }
    under.push_str(route);
    under.push('?');
    if !query.is_empty() {
        under.push_str(query);
        if url::form_urlencoded::parse(query.as_bytes()).any(|(name, _)| name == "project") {
            return Ok(under);
        }
        if !query.ends_with('&') {
            under.push('&');
        }
    }
    under.push_str("project=");
    under.push_str(&encode_uri_component(key));
    Ok(under)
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
