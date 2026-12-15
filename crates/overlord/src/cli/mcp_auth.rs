//! `overlord mcp-auth`: the MCP servers' OAuth logins, which omp owns (its credential store, its refresh, its login
//! flow). `status` lists each HTTP server of `mcp.json` and where it stands as omp itself connects it, `login <server>`
//! has omp start its login and opens the authorization URL it answers (a browser on overlordd's machine comes back to
//! omp's own listener, which stores the tokens), and `finish <server> <address>` hands omp the address a browser on
//! another machine ended on; all go through overlordd's `/api/mcp-auth/*` as the client's own token proves it.

use overlord_core::cli::argv::Opt;
use overlord_core::exec::Call;
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error};
use serde_json::{Value, json};

use super::{Ctx, Handler, LeafKind, Output, Registry, is_success};
use crate::client::endpoint;

/// One call to overlordd's `/api/mcp-auth/<path>`: its JSON answer, or its error as a refusal.
async fn call(env: &Env, method: &str, path: &str, body: Option<Value>) -> Result<Value, Error> {
    let endpoint = endpoint(env)?;
    let url = format!("{}/api/mcp-auth/{path}", endpoint.url.trim_end_matches('/'));
    let bearer = format!("Bearer {}", endpoint.token);
    let reply = HttpClient::new(env)?
        .raw(
            method,
            &url,
            &[
                ("authorization", &bearer),
                ("content-type", "application/json"),
            ],
            body.map(|b| b.to_string()),
            None,
        )
        .await
        .map_err(|e| Error::internal(e.to_string()))?;
    let answer: Value = serde_json::from_str(&reply.body).unwrap_or(Value::String(reply.body));
    if !is_success(reply.status) {
        let said = answer
            .get("error")
            .and_then(Value::as_str)
            .map_or_else(|| answer.to_string(), str::to_owned);
        return Err(Error::refused(format!(
            "{method} /api/mcp-auth/{path}: {} {said}",
            reply.status
        )));
    }
    Ok(answer)
}

fn server(ctx: &Ctx) -> Result<Value, Error> {
    Ok(json!({ "server": ctx.required("server")? }))
}

async fn status(ctx: Ctx) -> Result<Output, Error> {
    Ok(Output::Json(call(&ctx.env, "GET", "servers", None).await?))
}

async fn login(ctx: Ctx) -> Result<Output, Error> {
    let body = server(&ctx)?;
    let mut answer = call(&ctx.env, "POST", "login", Some(body)).await?;
    let url = answer
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let opened = ctx.exec.run(&Call::new(["open", url.as_str()])).code == 0;
    if let Value::Object(map) = &mut answer {
        map.insert("opened".to_owned(), Value::Bool(opened));
    }
    Ok(Output::Json(answer))
}

async fn finish(ctx: Ctx) -> Result<Output, Error> {
    let body = json!({ "server": ctx.required("server")?, "address": ctx.required("address")? });
    Ok(Output::Json(
        call(&ctx.env, "POST", "redirect", Some(body)).await?,
    ))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    let named =
        || vec![Opt::positional("server").help("the server's name in the agent dir's mcp.json")];
    registry.add_hidden(
        "mcp-auth finish",
        LeafKind::Bare,
        "finish a login whose browser runs on another machine: the address it ended on (http://localhost:<port>/callback?code=…) goes to omp",
        vec![
            Opt::positional("server").help("the server's name in the agent dir's mcp.json"),
            Opt::positional("address").help("the whole address the browser showed after the login page"),
        ],
        Handler::async_fn(finish),
    )?;
    registry.add_hidden(
        "mcp-auth status",
        LeafKind::Bare,
        "the HTTP MCP servers of mcp.json as omp connects them: connected, needs a login, error",
        Vec::new(),
        Handler::async_fn(status),
    )?;
    registry.add_hidden(
        "mcp-auth login",
        LeafKind::Bare,
        "log in to an MCP server: omp starts its login, this prints the authorization URL and opens it; a browser on this machine comes back to omp, which stores the tokens; one elsewhere ends on a page whose address goes to `mcp-auth finish`",
        named(),
        Handler::async_fn(login),
    )
}
