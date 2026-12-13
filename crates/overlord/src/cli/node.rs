//! `overlord node enroll|list|revoke`: the central's node registry ([`crate::node`]) and each node's Mimic hub key
//! ([`crate::mimic::node_keys`]), for the main session and the user; `overlord node spawn|send|stop|choose|sessions`: a
//! session on a node, through overlordd's session host ([`crate::rpc::remote`]), recorded as a worker of the workspace
//! and started with its own session token so it runs under the Overlord extensions and the merge guard and has the
//! `overlord` MCP tools; `overlord node ask-approval`: a node session asks the user for a machine change; `overlord
//! node join`: this machine enrolls as a node of a central.

use std::sync::Mutex;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::state::StateDir;
use overlord_db::Db;
use overlord_node_proto::session::{SpawnSpec, StreamingBehavior};
use overlord_node_proto::{AskApprovalBody, Sha256};
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::caller::{Gate, require_session};
use crate::mimic::{node_keys, sync};
use crate::node::approval::command_sha256;
use crate::node::identity::join;
use crate::node::offline::{OfflineChoice, drop_waits};
use crate::node::run::mimic_config;
use crate::node::{enroll, registry};
use crate::profile::Profile;
use crate::session_host::status_word;
use crate::store::sessions::{add_node_session, node_sessions, retire_node_session};
use crate::store::tokens::{issue_session_token, retire_session_tokens};
use crate::swarm::names::reserve;

/// How long `node spawn --prompt` waits for the session's agent to be ready before it sends the prompt.
pub const READY_WITHIN: Duration = Duration::from_secs(120);
const READY_POLL: Duration = Duration::from_secs(1);

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("node enroll", Handler::sync(|ctx| enroll_verb(&ctx)))?;
    registry.set("node list", Handler::sync(|ctx| list_verb(&ctx)))?;
    registry.set("node revoke", Handler::async_fn(revoke_verb))?;
    registry.set("node spawn", Handler::async_fn(spawn_verb))?;
    registry.set("node send", Handler::async_fn(send_verb))?;
    registry.set("node stop", Handler::async_fn(stop_verb))?;
    registry.set("node choose", Handler::async_fn(choose_verb))?;
    registry.set("node sessions", Handler::async_fn(sessions_verb))?;
    registry.set("node ask-approval", Handler::async_fn(ask_approval_verb))?;
    registry.set("node join", Handler::async_fn(join_verb))
}

/// The calling session's ask for a machine change on the node it runs on ([`Backend::ask_approval`]): its card shows
/// in the user's chat once the node made it a request; the answer and the run's result reach the session as notices.
/// Refused for a caller that is no session, and for a session that runs on the central.
///
/// [`Backend::ask_approval`]: crate::rpc::backend::Backend::ask_approval
async fn ask_approval_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let command = ctx.required("command")?.to_owned();
    let why = ctx.required("why")?.to_owned();
    let script_sha256 = ctx
        .args
        .str("scriptSha256")
        .map(Sha256::parse)
        .transpose()
        .map_err(Error::refused)?;
    let rpc = ctx.rpc()?;
    let k = Keyed::of(&mut ctx)?;
    let gate = Gate {
        does: "asks for a machine change",
        instead: "a session that runs on a node asks with its `node ask-approval`",
    };
    let session = require_session(&k.db, &k.key, &gate, &k.caller)?;
    if rpc.node_of(&session).is_none() {
        return Err(Error::refused(format!(
            "{session} runs on the central, not on a node: `node ask-approval` is a node session's, whose machine changes \
             need the user's approval on the central"
        )));
    }
    let command_sha256 = command_sha256(&command);
    let node = rpc
        .ask_approval(AskApprovalBody {
            session,
            command,
            script_sha256,
            why,
        })
        .await?;
    Ok(Output::Json(json!({
        "node": node,
        "command_sha256": command_sha256.as_str(),
    })))
}

/// Record `session` as a worker of the workspace running on `node`, place it there, give it its home in its replica,
/// start it with its session layer, and with `--prompt` send it its first message once its agent is ready. A start
/// that surely did not reach the node (the placement or home refused, or the node refused the `spawn`) retires the row
/// this call recorded, so nothing is left for restore or its token to name; one whose fate is unknown (the node did
/// not answer in time) keeps it, as the child may run: `node stop` ends it.
async fn spawn_verb(ctx: Ctx) -> Result<Output, Error> {
    let node = ctx.required("node")?;
    let session = ctx.required("session")?;
    let key = ctx.key()?;
    let replica = ctx
        .args
        .str("replica")
        .map_or_else(|| format!("folders/{session}"), str::to_owned);
    let rpc = ctx.rpc()?;
    let (spec, token) = node_session_spec(
        ctx.db()?,
        key,
        node,
        session,
        ctx.args.str("model"),
        ctx.now,
    )?;
    // The error, whether this call placed the session, and whether its child surely never started: a placement or home
    // refused, or the node's refusal of the `spawn` (any other start failure leaves the spawn possibly under way:
    // `RemoteBackend::start`).
    let started = match rpc.place(session, node, &replica).await {
        Err(e) => Err((e, false, true)),
        Ok(()) => match rpc.home(session, &replica, session).await {
            Err(e) => Err((e, true, true)),
            Ok(()) => rpc.start(&spec).await.map_err(|e| {
                let refused = matches!(e, Error::Refused { .. });
                (e, true, refused)
            }),
        },
    };
    if let Err((e, placed, never_started)) = started {
        if never_started {
            retire_node_session(ctx.db()?, key, session, ctx.now)?;
            // The placement this call made goes with the row: no restart reads back a session that never ran.
            if placed && let Err(left) = rpc.unplace(session).await {
                tracing::warn!(
                    "node spawn {session}: its placement kept: {}",
                    left.message()
                );
            }
        }
        return Err(e);
    }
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

/// Record `session` as a worker of `key` running on `node` (`store::sessions::add_node_session`: one transaction
/// with its checks, so a name another workspace holds, a case variant of it, or a live session of `key` is refused
/// before anything is placed) and reserve its name for good (`swarm::names`), then build the spec its start sends,
/// with the token issued for that start (the session's earlier tokens stop proving it once it started on this one, as
/// a local session's do): its label, its model (`model`, else the worker role's, `role_models::launch_model`) and its
/// session layer (`bind::session_layer`), which the node completes
/// with the central's URL. The token proves the session only while its row is live (`store::tokens::token_owner`);
/// the row's `node` keeps restore from starting it on this machine.
fn node_session_spec(
    db: &Db,
    key: &str,
    node: &str,
    session: &str,
    model: Option<&str>,
    now: f64,
) -> Result<(SpawnSpec, String), Error> {
    let model = match model {
        Some(model) => Some(model.to_owned()),
        None => crate::role_models::launch_model(db, key, Profile::Worker)?,
    };
    let model = model.as_deref();
    add_node_session(db, key, session, node, model, now)?;
    reserve(db, session)?;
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

/// Stop a node session of the caller's workspace at its quiet point, and retire its row: its token stops proving it.
/// A session of another workspace, or one of this machine, is refused before anything stops.
async fn stop_verb(ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?;
    let key = ctx.key()?;
    let Some(node) = node_sessions(ctx.db()?, key)?.remove(session) else {
        return Err(Error::refused(format!(
            "{session} is no node session of {key}: `overlord node sessions` lists the ones that are"
        )));
    };
    ctx.rpc()?.stop(session).await?;
    retire_node_session(ctx.db()?, key, session, ctx.now)?;
    Ok(Output::Json(json!({ "stopped": session, "node": node })))
}

/// The user's choice for a session parked by its node's silence or revocation; a failed one's tickets wait no more.
async fn choose_verb(ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?;
    let choice = OfflineChoice::parse(ctx.required("choice")?)?;
    let view = ctx.rpc()?.choose_offline(session, choice).await?;
    let waits_dropped = if choice == OfflineChoice::Fail {
        drop_waits(ctx.db()?, session, &view.node_name, ctx.now)?
    } else {
        0
    };
    Ok(Output::Json(json!({
        "session": session,
        "node": view.node_name,
        "choice": choice,
        "reason": view.parked.map(|p| p.reason),
        "waits_dropped": waits_dropped,
    })))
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
            "parked": rpc.parked(&session),
        }));
    }
    Ok(Output::Json(Value::Array(rows)))
}

/// Enroll this machine, then write its `models.yml` from the central's Mimic hub with the key the enrollment gave it: a
/// hub that does not answer yet leaves that to the node's start, which writes it again.
async fn join_verb(ctx: Ctx) -> Result<Output, Error> {
    let central = ctx.required("central")?;
    let code = ctx.required("code")?;
    let path = StateDir::resolve(&ctx.env)?.node_identity_file();
    let identity = join(&ctx.env, &path, central, code).await?;
    let mimic = mimic_config(&ctx.env, &identity)?;
    let hub = mimic.url.clone();
    let models = sync::sync_with(&ctx.env, mimic).await;
    Ok(Output::Json(json!({
        "node": identity.node(),
        "central": identity.central(),
        "identity": path,
        "mimic": hub,
        "models": models.to_string(),
        "run": format!("overlord daemon --node {}", identity.central()),
    })))
}

fn enroll_verb(ctx: &Ctx) -> Result<Output, Error> {
    let name = ctx.required("name")?;
    let code = enroll::issue(ctx.db()?, name, ctx.now)?;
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

/// Revoke the node in the registry, with overlordd's session host cut its uplink now (else overlordd cuts it within
/// [`crate::node::link::LIVE_CHECK`]), then remove its Mimic hub instance ([`node_keys::revoke_key`]).
async fn revoke_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let name = ctx.required("name")?.to_owned();
    let db = Mutex::new(ctx.take_db()?);
    let revoked = registry::revoke(
        &db.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        &name,
        ctx.now,
    )?;
    if let Some(rpc) = &ctx.rpc {
        rpc.unlink(&revoked.id);
    }
    let removed = node_keys::revoke_key(&db, &ctx.env, &name, &revoked).await?;
    Ok(Output::Json(json!({
        "revoked": name,
        "id": revoked.id,
        "mimic_instance": removed,
    })))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_db::testdb;

    use super::node_session_spec;
    use crate::profile::Profile;
    use crate::store::sessions::{NewSession, add_session, node_sessions, retire_node_session};
    use crate::store::tokens::{TokenOwner, retire_session_tokens, token_owner};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/w";
    const LAPTOP: &str = "laptop-work-fpwffdbk";

    #[test]
    fn a_node_session_is_a_worker_of_the_workspace_on_its_node_and_starts_on_a_token_that_proves_it()
     {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        let (spec, token) =
            node_session_spec(&db, KEY, LAPTOP, "Remote", Some("p/m"), 1.0).unwrap();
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
        assert_eq!(
            node_sessions(&db, KEY).unwrap(),
            [("Remote".to_owned(), LAPTOP.to_owned())].into()
        );

        // A live name is never taken: not the main session's, not a running node session's.
        for live in ["Lead", "Remote"] {
            let refused = node_session_spec(&db, KEY, LAPTOP, live, None, 2.0).unwrap_err();
            assert!(
                refused
                    .message()
                    .starts_with(&format!("{live} is already a live session of {KEY}")),
                "{refused}"
            );
        }

        // Its node stopped it: the row retires and its token stops proving it.
        retire_node_session(&db, KEY, "Remote", 3.0).unwrap();
        assert_eq!(token_owner(&db, &token).unwrap(), None);
        assert!(node_sessions(&db, KEY).unwrap().is_empty());
        // A local session's row is never retired by it.
        retire_node_session(&db, KEY, "Lead", 3.0).unwrap();
        assert!(crate::store::sessions::is_member(&db, KEY, "Lead").unwrap());

        // Spawned again with no model named: the worker role's; a new token proves it, the earlier stays dead.
        crate::role_models::write_role_model(
            &db,
            KEY,
            Profile::Worker,
            &crate::role_models::RoleModel {
                model: Some("p/w".to_owned()),
                effort: Some(crate::model::thinking::ThinkingLevel::Low),
            },
            4.0,
        )
        .unwrap();
        let (again, next) = node_session_spec(&db, KEY, LAPTOP, "Remote", None, 4.0).unwrap();
        assert_eq!(again.model.as_deref(), Some("p/w:low"));
        retire_session_tokens(&db, KEY, "Remote", &next, 4.0).unwrap();
        assert_eq!(token_owner(&db, &token).unwrap(), None);
        assert!(token_owner(&db, &next).unwrap().is_some());
    }

    #[test]
    fn a_node_session_s_name_is_unique_across_workspaces_without_case_and_never_reused_elsewhere() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        init_workspace(&db, "/test/b", "Bea", 0.0, &WorkspaceFields::default()).unwrap();
        node_session_spec(&db, KEY, LAPTOP, "Remote", None, 1.0).unwrap();
        let refused = node_session_spec(&db, KEY, LAPTOP, "remote", None, 2.0).unwrap_err();
        assert_eq!(refused.message(), format!("remote is a session of {KEY}"));
        // Stopped in its workspace, its name still belongs there: never another workspace's.
        retire_node_session(&db, KEY, "Remote", 3.0).unwrap();
        let refused = node_session_spec(&db, "/test/b", LAPTOP, "Remote", None, 4.0).unwrap_err();
        assert_eq!(refused.message(), format!("Remote is a session of {KEY}"));
        let refused = node_session_spec(&db, KEY, LAPTOP, "bea", None, 4.0).unwrap_err();
        assert_eq!(refused.message(), "bea is a session of /test/b");
        let reserved: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM session_names WHERE name='Remote'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(reserved, 1, "the name is reserved for good");
    }

    #[test]
    fn a_session_add_over_a_live_node_session_keeps_it_on_its_node() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        node_session_spec(&db, KEY, LAPTOP, "Remote", None, 1.0).unwrap();
        let again = NewSession {
            name: "Remote",
            profile: Some(Profile::Worker),
            ..NewSession::default()
        };
        add_session(&db, KEY, again, 2.0).unwrap();
        assert_eq!(
            node_sessions(&db, KEY).unwrap(),
            [("Remote".to_owned(), LAPTOP.to_owned())].into(),
            "restore still leaves it to its node"
        );
        // Revived as a local session once retired, it runs here.
        retire_node_session(&db, KEY, "Remote", 3.0).unwrap();
        let local = NewSession {
            name: "Remote",
            profile: Some(Profile::Worker),
            ..NewSession::default()
        };
        add_session(&db, KEY, local, 4.0).unwrap();
        assert!(node_sessions(&db, KEY).unwrap().is_empty());
    }
}
