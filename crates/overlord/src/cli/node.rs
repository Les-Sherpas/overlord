//! `overlord node enroll|list|revoke`: the central's node registry ([`crate::node`]), for the main session and the
//! user; `overlord node spawn|send|stop|sessions`: a session on a node, through overlordd's session host
//! ([`crate::rpc::remote`]), recorded as a worker of the workspace and started with its own session token so it runs
//! under the Overlord extensions and the merge guard and has the `overlord` MCP tools; `overlord node join`: this
//! machine enrolls as a node of a central.

use std::time::Duration;

use overlord_core::Error;
use overlord_core::state::StateDir;
use overlord_db::Db;
use overlord_node_proto::session::{SpawnSpec, StreamingBehavior};
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::node::identity::join;
use crate::node::{enroll, registry};
use crate::profile::Profile;
use crate::session_host::status_word;
use crate::store::sessions::{NewSession, add_session};
use crate::store::tokens::{issue_session_token, retire_session_tokens};

/// How long `node spawn --prompt` waits for the session's agent to be ready before it sends the prompt.
pub const READY_WITHIN: Duration = Duration::from_secs(120);
const READY_POLL: Duration = Duration::from_secs(1);

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("node enroll", Handler::sync(|ctx| enroll_verb(&ctx)))?;
    registry.set("node list", Handler::sync(|ctx| list_verb(&ctx)))?;
    registry.set("node revoke", Handler::sync(|ctx| revoke_verb(&ctx)))?;
    registry.set("node spawn", Handler::async_fn(spawn_verb))?;
    registry.set("node send", Handler::async_fn(send_verb))?;
    registry.set("node stop", Handler::async_fn(stop_verb))?;
    registry.set("node sessions", Handler::async_fn(sessions_verb))?;
    registry.set("node join", Handler::async_fn(join_verb))
}

/// Place `session` on `node`, give it its home in its replica, record it as a worker of the workspace, start it with
/// its session layer, and with `--prompt` send it its first message once its agent is ready.
async fn spawn_verb(ctx: Ctx) -> Result<Output, Error> {
    let node = ctx.required("node")?;
    let session = ctx.required("session")?;
    let key = ctx.key()?;
    let replica = ctx
        .args
        .str("replica")
        .map_or_else(|| format!("folders/{session}"), str::to_owned);
    let rpc = ctx.rpc()?;
    rpc.place(session, node, &replica).await?;
    rpc.home(session, &replica, session).await?;
    let mut spec = SpawnSpec::blank(session);
    spec.label = Some(session.to_owned());
    spec.model = ctx.args.str("model").map(str::to_owned);
    rpc.start(&spec).await?;
    retire_session_tokens(ctx.db()?, key, session, &token, ctx.now)?;
    let prompted = match ctx.args.str("prompt") {
        Some(text) => {
            let deadline = ctx.clock.monotonic() + READY_WITHIN;
            loop {
                let status = rpc.status(session).await?.status;
                if status.as_ref().is_some_and(|s| s.running && s.ready) {
                    break;
                }
                if ctx.clock.monotonic() >= deadline {
                    return Err(Error::Unavailable(format!(
                        "{session} started on node {node}, but its agent was not ready within {} s: `overlord node send {session} …` once `node sessions` shows it",
                        READY_WITHIN.as_secs()
                    )));
                }
                ctx.clock.sleep(READY_POLL).await;
            }
            rpc.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])
                .await?;
            true
        }
        None => false,
    };
    Ok(Output::Json(json!({
        "session": session,
        "node": node,
        "replica": replica,
        "prompted": prompted,
    })))
}

/// Record `session` as a worker of `key` and the spec its start on a node sends, with the token issued for that start
/// (the session's earlier tokens stop proving it once it started on this one, as a local session's do): its label, its
/// model and its session layer (`bind::session_layer`), which the node completes with the central's URL. The token
/// proves the session only while it is a member of its workspace (`store::tokens::token_owner`), hence the row.
fn node_session_spec(
    db: &Db,
    key: &str,
    session: &str,
    model: Option<&str>,
    now: f64,
) -> Result<(SpawnSpec, String), Error> {
    add_session(
        db,
        key,
        NewSession {
            name: session,
            profile: Some(Profile::Worker),
            pane: Some(session),
            model,
            ..NewSession::default()
        },
        now,
    )?;
    let token = issue_session_token(db, key, session, now)?;
    let mut spec = SpawnSpec::blank(session);
    spec.label = Some(session.to_owned());
    spec.model = model.map(str::to_owned);
    spec.env = crate::bind::session_layer(session, Some(Profile::Worker), false, key, &token);
    Ok((spec, token))
}

/// A message to a node's session: a prompt queued after its turn, or with `--notice` one of overlordd's notices.
async fn send_verb(ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?;
    let text = ctx.required("text")?;
    let rpc = ctx.rpc()?;
    let Some(node) = rpc.node_of(session) else {
        return Err(Error::refused(format!(
            "{session} runs on no node: `overlord node sessions` lists the ones that do"
        )));
    };
    if ctx.args.flag("notice") {
        rpc.notify(session, text).await?;
    } else {
        rpc.prompt(session, text, Some(StreamingBehavior::FollowUp), &[])
            .await?;
    }
    Ok(Output::Json(json!({ "sent": session, "node": node })))
}

/// Stop a node's session at its quiet point.
async fn stop_verb(ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?;
    let rpc = ctx.rpc()?;
    let Some(node) = rpc.node_of(session) else {
        return Err(Error::refused(format!(
            "{session} runs on no node: `overlord node sessions` lists the ones that do"
        )));
    };
    rpc.stop(session).await?;
    Ok(Output::Json(json!({ "stopped": session, "node": node })))
}

/// Every session placed on a node: its node, its status word, its pid and its session file.
async fn sessions_verb(ctx: Ctx) -> Result<Output, Error> {
    let rpc = ctx.rpc()?;
    let mut rows = Vec::new();
    for session in rpc.homes().await?.into_keys() {
        let Some(node) = rpc.node_of(&session) else {
            continue;
        };
        let status = rpc.status(&session).await?.status;
        rows.push(json!({
            "session": session,
            "node": node,
            "running": status.as_ref().is_some_and(|s| s.running),
            "status": status_word(status.as_ref()),
            "pid": status.as_ref().and_then(|s| s.pid),
            "file": status.as_ref().and_then(|s| s.session.clone()),
            "cwd": status.as_ref().and_then(|s| s.cwd.clone()),
        }));
    }
    Ok(Output::Json(Value::Array(rows)))
}

async fn join_verb(ctx: Ctx) -> Result<Output, Error> {
    let central = ctx.required("central")?;
    let code = ctx.required("code")?;
    let path = StateDir::resolve(&ctx.env)?.node_identity_file();
    let identity = join(&ctx.env, &path, central, code).await?;
    Ok(Output::Json(json!({
        "node": identity.node(),
        "central": identity.central(),
        "identity": path,
        "run": format!("overlord daemon --node {}", identity.central()),
    })))
}

fn enroll_verb(ctx: &Ctx) -> Result<Output, Error> {
    let name = ctx.required("name")?;
    let code = enroll::issue(ctx.db()?, name, ctx.args.str("mimic-instance"), ctx.now)?;
    Ok(Output::Json(json!({
        "node": name,
        "code": code.code,
        "expires_ts": code.expires,
    })))
}

/// Every node of the registry, with what its uplink said since overlordd started: `online`, its last `load` and when.
fn list_verb(ctx: &Ctx) -> Result<Output, Error> {
    let live = ctx.rpc.as_ref().map_or_else(Vec::new, |rpc| rpc.nodes());
    let rows = registry::list(ctx.db()?)?
        .into_iter()
        .map(|view| {
            let link = live.iter().find(|n| n.id == view.id);
            let mut row = serde_json::to_value(&view).unwrap_or_default();
            if let Value::Object(fields) = &mut row {
                fields.insert("online".to_owned(), json!(link.is_some_and(|n| n.online)));
                fields.insert("load".to_owned(), json!(link.and_then(|n| n.load.clone())));
                fields.insert("load_ts".to_owned(), json!(link.and_then(|n| n.load_ts)));
                fields.insert(
                    "tools".to_owned(),
                    json!(
                        link.and_then(|n| n.hello.as_ref())
                            .map(|h| h.host.tools.clone())
                    ),
                );
            }
            row
        })
        .collect();
    Ok(Output::Json(Value::Array(rows)))
}

/// Revoke the node in the registry, and with overlordd's session host cut its uplink now (else overlordd cuts it
/// within [`crate::node::link::LIVE_CHECK`]).
fn revoke_verb(ctx: &Ctx) -> Result<Output, Error> {
    let name = ctx.required("name")?;
    let id = registry::revoke(ctx.db()?, name, ctx.now)?;
    if let Some(rpc) = &ctx.rpc {
        rpc.unlink(&id);
    }
    Ok(Output::Json(json!({ "revoked": name, "id": id })))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_db::testdb;

    use super::node_session_spec;
    use crate::store::tokens::{TokenOwner, retire_session_tokens, token_owner};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/w";

    #[test]
    fn a_node_session_is_a_worker_of_the_workspace_and_starts_on_a_token_that_proves_it() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        let (spec, token) = node_session_spec(&db, KEY, "Remote", Some("p/m"), 1.0).unwrap();
        assert_eq!(spec.model.as_deref(), Some("p/m"));
        assert_eq!(
            spec.env,
            crate::bind::session_layer(
                "Remote",
                Some(crate::profile::Profile::Worker),
                false,
                KEY,
                &token
            )
        );
        assert_eq!(
            token_owner(&db, &token).unwrap(),
            Some(TokenOwner::Session {
                workspace: KEY.to_owned(),
                session: "Remote".to_owned()
            }),
            "the token proves the session to the central's API and its MCP"
        );
        // Its next start's token: the earlier one stops proving it once the session started on the new one.
        let (_, next) = node_session_spec(&db, KEY, "Remote", None, 2.0).unwrap();
        retire_session_tokens(&db, KEY, "Remote", &next, 2.0).unwrap();
        assert_eq!(token_owner(&db, &token).unwrap(), None);
        assert!(token_owner(&db, &next).unwrap().is_some());
    }
}
