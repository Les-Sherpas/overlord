//! `overlord node enroll|list|revoke`: the central's node registry ([`crate::node`]) and each node's Mimic hub key
//! ([`crate::mimic::node_keys`]), for the main session and the user; `overlord node spawn|send|stop|choose|sessions`: a
//! session on a node, through overlordd's session host ([`crate::rpc::remote`]), recorded as a worker of the workspace
//! and started with its own session token so it runs under the Overlord extensions and the merge guard and has the
//! `overlord` MCP tools; `overlord node ask-approval`: a node session asks the user for a machine change; `overlord
//! node move`: a session moved between this machine and a node, or between nodes, at its quiet point
//! ([`crate::node::r#move`]); `overlord node exec`: one command run on a node directly, with no session
//! ([`crate::node::node_exec`]); `overlord node join`: this machine enrolls as a node of a central.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_node_proto::session::{SpawnSpec, StreamingBehavior};
use overlord_node_proto::{
    AskApprovalBody, EXEC_TIMEOUT_DEFAULT_S, EXEC_TIMEOUT_MAX_S, ExecBody, ExecResultBody, Sha256,
};
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::audit::{AuditEntry, audit};
use crate::caller::{Gate, Principal, require_session};
use crate::future::BoxFuture;
use crate::locks::lock;
use crate::mimic::{node_keys, sync};
use crate::node::approval::command_sha256;
use crate::node::identity::join;
use crate::node::link::LiveNode;
use crate::node::r#move::{Launches, MoveDeps, Place, PreparedLaunch, Target, move_session};
use crate::node::offline::{OfflineChoice, drop_waits};
use crate::node::run::{mimic_config, node_home};
use crate::node::{enroll, registry};
use crate::profile::Profile;
use crate::role_models::RoleLaunch;
use crate::rpc::backend::Backend;
use crate::rpc::remote::RemoteBackend;
use crate::rpc::remote::reply::{Delivery, reply_target, send};
use crate::session_files::session::SessionModel;
use crate::session_host::{PaneStatus, status_word};
use crate::store::sessions::{
    RecordedModel, Session, add_node_session, node_sessions, read_session, retire_node_session,
    set_session_file, set_session_node,
};
use crate::store::tokens::{issue_session_token, retire_session_tokens};
use crate::swarm::models::check_launch_choice;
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
    registry.set("node move", Handler::async_fn(move_verb))?;
    registry.set("node sessions", Handler::async_fn(sessions_verb))?;
    registry.set("node ask-approval", Handler::async_fn(ask_approval_verb))?;
    registry.set("node exec", Handler::async_fn(exec_verb))?;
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

/// Run one command on `node` directly, with no session ([`crate::node::node_exec`]): its exit code, the start of its
/// stdout and stderr, and how long it ran. A session's command first goes through the guard a session's own `bash`
/// goes through ([`guard_refusal`]): a refused one is never sent, its result `not_run` with the guard's text. Every
/// call leaves a `web_audit` row `node.exec` on the node: the command, its directory and timeout, how it ended; never
/// its output or its stdin.
async fn exec_verb(ctx: Ctx) -> Result<Output, Error> {
    let node = ctx.required("node")?;
    let built = exec_body(&ctx);
    let ran = match &built {
        Ok(exec) => match guard_refusal(&ctx, exec) {
            Ok(Some(why)) => Ok(refused_on_central(why)),
            Ok(None) => match ctx.rpc()?.links() {
                Some(links) => links.exec(node, exec.clone()).await,
                None => Err(Error::Unavailable(
                    "no node uplinks in this process: the verb runs on overlordd, through POST /api/verb".to_owned(),
                )),
            },
            Err(e) => Err(e),
        },
        Err(e) => Err(e.clone()),
    };
    let exec = built.as_ref().ok();
    let mut detail = json!({
        "argv": exec.map(|exec| &exec.argv),
        "cwd": exec.and_then(|exec| exec.cwd.as_ref()),
        "timeout_s": exec.map(|exec| exec.timeout_s),
    });
    let ended = match &ran {
        Ok(result) => json!({
            "exit_code": result.exit_code,
            "signal": result.signal,
            "timed_out": result.timed_out,
            "duration_ms": result.duration_ms,
            "not_run": result.not_run,
        }),
        Err(e) => json!({ "error": e.message() }),
    };
    if let (Value::Object(fields), Value::Object(ended)) = (&mut detail, ended) {
        fields.extend(ended);
    }
    let outcome = match &ran {
        Ok(result) if result.not_run.is_none() => "ok",
        Ok(_) => "refused",
        Err(e) if e.is_refusal() => "refused",
        Err(_) => "error",
    };
    audit(
        ctx.db()?,
        &AuditEntry {
            subject: Some(
                ctx.caller()
                    .claimed_session()
                    .map_or_else(|| USER_PRINCIPAL.to_owned(), |s| format!("session:{s}")),
            ),
            verb: "node.exec".to_owned(),
            target: Some(node.to_owned()),
            ip: None,
            outcome,
            detail: Some(detail.to_string()),
        },
        ctx.now,
    );
    let result = ran?;
    Ok(Output::Json(json!({
        "node": node,
        "exit_code": result.exit_code,
        "signal": result.signal,
        "timed_out": result.timed_out,
        "duration_ms": result.duration_ms,
        "stdout": result.stdout,
        "stdout_truncated": result.stdout_truncated,
        "stderr": result.stderr,
        "stderr_truncated": result.stderr_truncated,
        "not_run": result.not_run,
    })))
}

/// The guard's text when a session asked for `exec` and the guard refuses it ([`crate::guard::node_exec`]), with the
/// session's standing in its workspace (its principal's, else `OVERLORD_KEY`); `None` lets it run. The user and
/// overlordd are not guarded, as their own shells are not.
fn guard_refusal(ctx: &Ctx, exec: &ExecBody) -> Result<Option<String>, Error> {
    let caller = ctx.caller();
    let Some(session) = caller.claimed_session() else {
        return Ok(None);
    };
    let key = match &caller.principal {
        Some(Principal::Session { workspace, .. }) => Some(workspace.clone()),
        _ => ctx.env.get("OVERLORD_KEY").map(str::to_owned),
    };
    let Some(key) = key else {
        return Err(Error::refused(format!(
            "{session} names no workspace (no token, no OVERLORD_KEY): the guard cannot judge its command"
        )));
    };
    crate::guard::node_exec::refusal(ctx.db()?, &ctx.env, &key, &session, exec, ctx.now)
}

/// The result of a command the central did not send: it never ran, and `why` says so.
fn refused_on_central(why: String) -> ExecResultBody {
    ExecResultBody {
        request: String::new(),
        exit_code: None,
        signal: None,
        timed_out: false,
        stdout: String::new(),
        stdout_truncated: false,
        stderr: String::new(),
        stderr_truncated: false,
        duration_ms: 0,
        not_run: Some(why),
    }
}

/// The `exec` the verb's options describe: `--cmd` as `/bin/sh -c <cmd>`, or `--argv` as it is, exactly one of them;
/// its `request` is filled in when it is sent ([`crate::node::link::Links::exec`]).
fn exec_body(ctx: &Ctx) -> Result<ExecBody, Error> {
    let argv = match (ctx.args.str("cmd"), ctx.args.strs("argv")) {
        (Some(cmd), None) => vec!["/bin/sh".to_owned(), "-c".to_owned(), cmd.to_owned()],
        (None, Some(argv)) => argv.to_vec(),
        _ => {
            return Err(Error::refused(
                "node exec takes exactly one of --cmd (a shell command) and --argv (a program and its arguments)",
            ));
        }
    };
    let timeout = ctx
        .args
        .int("timeout-s")
        .unwrap_or(i64::from(EXEC_TIMEOUT_DEFAULT_S));
    let timeout_s = u32::try_from(timeout)
        .ok()
        .filter(|s| (1..=EXEC_TIMEOUT_MAX_S).contains(s))
        .ok_or_else(|| {
            Error::refused(format!(
                "--timeout-s {timeout}: it is 1 to {EXEC_TIMEOUT_MAX_S} seconds"
            ))
        })?;
    Ok(ExecBody {
        request: String::new(),
        argv,
        cwd: ctx.args.str("cwd").map(str::to_owned),
        timeout_s,
        stdin: ctx.args.str("stdin").map(str::to_owned),
    })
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
    let inherited;
    let model = if let Some(model) = ctx.args.str("model") {
        Some(RecordedModel::Legacy(model))
    } else {
        let launch = RoleLaunch::read(ctx.db()?, key, Profile::Worker)?;
        let model_exact;
        (inherited, model_exact) = launch.launch_with_provenance(&ctx.env).await?;
        inherited.as_ref().map(|choice| {
            if model_exact {
                RecordedModel::from(choice)
            } else {
                RecordedModel::Legacy(&choice.model)
            }
        })
    };
    let (spec, token) = node_session_spec(ctx.db()?, key, node, session, model, ctx.now)?;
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
/// a local session's do): its label, its chosen model and its
/// session layer (`bind::session_layer`), which the node completes
/// with the central's URL. The token proves the session only while its row is live (`store::tokens::token_owner`);
/// the row's `node` keeps restore from starting it on this machine.
fn node_session_spec(
    db: &Db,
    key: &str,
    node: &str,
    session: &str,
    model: Option<RecordedModel<'_>>,
    now: f64,
) -> Result<(SpawnSpec, String), Error> {
    add_node_session(db, key, session, node, model, now)?;
    reserve(db, session)?;
    let token = issue_session_token(db, key, session, now)?;
    let mut spec = SpawnSpec::blank(session);
    spec.label = Some(session.to_owned());
    match model {
        Some(RecordedModel::Exact { model, effort }) => {
            spec.model = Some(model.to_owned());
            spec.thinking = effort.map(str::to_owned);
            spec.model_exact = true;
        }
        Some(RecordedModel::Legacy(model)) => spec.model = Some(model.to_owned()),
        None => {}
    }
    spec.env = crate::bind::session_layer(session, Some(Profile::Worker), false, key, &token);
    Ok((spec, token))
}

/// A message to a node's session: a prompt queued after its turn, or with `--notice` one of overlordd's notices.
///
/// A prompt has a reply path ([`crate::rpc::remote::reply`]): the session's final assistant message of the turn the
/// prompt starts comes back as a notice to `--reply-to` (a session's name), else to the calling session. No caller
/// session (a human's shell) and no `--reply-to`: no reply. A notice starts no turn, so it has none.
async fn send_verb(ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?;
    let text = ctx.required("text")?;
    let rpc = ctx.rpc()?;
    let caller = match ctx.caller().principal {
        Some(Principal::Session { name, .. }) => Some(name),
        _ => None,
    };
    let reply_to = reply_target(ctx.args.str("reply-to"), caller.as_deref())?;
    let Some(node) = rpc.node_of(session) else {
        return Err(Error::refused(format!(
            "{session} runs on no node: `overlord node sessions` lists the ones that do"
        )));
    };
    let notice = ctx.args.flag("notice");
    let delivery = if notice {
        Delivery::Notice
    } else {
        Delivery::Prompt {
            reply_to: reply_to.clone(),
        }
    };
    let notify = Arc::new(crate::notice::RpcNotify::new(Arc::clone(&rpc)));
    send(
        rpc.as_ref(),
        notify,
        session,
        text,
        delivery,
        ctx.daemon_runtime.as_ref(),
    )
    .await?;
    Ok(Output::Json(json!({
        "sent": session,
        "node": node,
        "reply_to": if notice { None } else { reply_to },
    })))
}

/// Stop a node session of the caller's workspace at its quiet point, and retire its row: its token stops proving it.
/// A session of another workspace, or one of this machine, is refused before anything stops.
async fn stop_verb(ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?;
    let key = ctx.key()?;
    let Some(member) = node_sessions(ctx.db()?, key)?.remove(session) else {
        return Err(Error::refused(format!(
            "{session} is no node session of {key}: `overlord node sessions` lists the ones that are"
        )));
    };
    let node = stop_remote_session(ctx.rpc()?.as_ref(), session, &member, key, ctx.now).await?;
    Ok(Output::Json(json!({ "stopped": session, "node": node })))
}

async fn stop_remote_session(
    rpc: &dyn Backend,
    session: &str,
    member: &str,
    key: &str,
    now: f64,
) -> Result<String, Error> {
    let links = rpc.links().ok_or_else(|| {
        Error::Unavailable(
            "no node uplinks in this process: the verb runs on overlordd, through POST /api/verb"
                .to_owned(),
        )
    })?;
    let (claim, placed) = links
        .placed
        .claimed(session)
        .ok_or_else(|| Error::refused(format!("{session} is not placed on a node")))?;
    if rpc.local_home_known(session).await? {
        return Err(Error::refused(format!(
            "{session} has a home on this machine: `overlord node stop` only stops node sessions"
        )));
    }
    if placed.node_name != member {
        return Err(Error::refused(format!(
            "{session}: node membership and placement disagree; no stop was sent"
        )));
    }
    RemoteBackend::new(links)
        .stop_node_member(session, claim, key, now)
        .await?;
    Ok(placed.node_name)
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

/// Move a session of the caller's workspace to `--to` (a node's name, or `central`) at its quiet point: its transcript
/// copied and proved by digest, the replica's lease handed over, the session started there on its transcript, its
/// services stopped, kept or ended for a restart as each declares. The main session is refused: it drives the
/// workspace from this machine.
async fn move_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let session = ctx.required("session")?.to_owned();
    let target = Target::parse(ctx.required("to")?)?;
    let key = ctx.key()?.to_owned();
    let rpc = ctx.rpc()?;
    let links = rpc.links().ok_or_else(|| {
        Error::Unavailable(
            "no node uplinks in this process: the verb runs on overlordd, through POST /api/verb"
                .to_owned(),
        )
    })?;
    let db = ctx.take_db()?;
    movable(&db, &key, &session)?;
    let launches = Arc::new(RowLaunches {
        db: Mutex::new(db),
        key: key.clone(),
        env: ctx.env.clone(),
        now: ctx.now,
        tokens: Mutex::new(Vec::new()),
    });
    let launching: Arc<dyn Launches> = launches.clone();
    let deps = MoveDeps {
        db: links.db(),
        links,
        rpc,
        sessions_root: overlord_core::version::agent_dir(&ctx.env).join("sessions"),
        roots: vec![
            (node_home(&ctx.env)?, PathBuf::new()),
            (
                crate::swarm::worktree::worktrees_root(&ctx.env)?,
                PathBuf::from("worktrees"),
            ),
        ],
        processes: crate::processes::files::processes_dir(StateDir::resolve(&ctx.env)?.path()),
        launches: launching,
        kill: Arc::new(crate::processes::host::kill_group),
        clock: Arc::clone(&ctx.clock),
    };
    let moved = move_session(&deps, &session, &target).await;
    // One token was issued per start the move tried: the destination's, and `back`'s restart where the move failed.
    // The last is the one the session runs on now; the rest must stop proving it, or a start that never happened
    // leaves a live credential behind -- and so does a failed move, whose earlier token is not reached by the
    // success path's retirement.
    let db = lock(&launches.db);
    let tokens = lock(&launches.tokens).clone();
    if let Some(token) = tokens.last() {
        retire_session_tokens(&db, &key, &session, token, ctx.now)?;
    }
    let moved = moved?;
    Ok(Output::Json(json!({
        "session": moved.session,
        "from": moved.from,
        "to": moved.to,
        "replica": moved.replica,
        "digest": moved.digest,
        "files": moved.files,
        "file": moved.file,
        "waited_s": moved.waited_s,
        "services": {
            "stopped": moved.stopped,
            "kept": moved.kept,
            "restart": moved.restart,
        },
    })))
}

/// Refused unless `session` is a live session of `key` other than its main one: the main session drives the workspace
/// from this machine, and a retired session has no child to move.
fn movable(db: &Db, key: &str, session: &str) -> Result<Session, Error> {
    match read_session(db, key, session)? {
        Some(row) if row.retired_ts.is_none() && row.main => Err(Error::refused(format!(
            "{session} is the main session of {key}: it drives the workspace from this machine and does not move"
        ))),
        Some(row) if row.retired_ts.is_none() => Ok(row),
        _ => Err(Error::refused(format!(
            "{session} is no live session of {key}: `overlord session list`"
        ))),
    }
}

/// What a moved session starts with: its row's profile, model and effort, and its session layer with a fresh token.
/// As in `node spawn`, the node completes the layer with the central's URL as it reaches it, without the
/// central's system prompt files. Here the layer also gets `OVERLORD_URL` (`bind::session_env`): without it the MCP entry
/// (`${OVERLORD_URL}/api/mcp`) is no URL, and the session has no `mcp__overlord_*` tool.
struct RowLaunches {
    db: Mutex<Db>,
    key: String,
    /// overlordd's environment, which names the URL a session on this machine reaches it at.
    env: Env,
    now: f64,
    /// Every token issued, the last the one the session runs on.
    tokens: Mutex<Vec<String>>,
}

impl Launches for RowLaunches {
    fn prepare<'a>(&'a self, session: &'a str) -> BoxFuture<'a, PreparedLaunch> {
        Box::pin(async move {
            let (row, inherited) = {
                let db = lock(&self.db);
                // The session and its role defaults are one snapshot, even across DB connections.
                let snapshot = db.conn().unchecked_transaction()?;
                let row = movable(&db, &self.key, session)?;
                let inherited = match (row.model.as_ref(), row.profile) {
                    (None, Some(profile)) => Some(RoleLaunch::read(&db, &self.key, profile)?),
                    _ => None,
                };
                snapshot.commit()?;
                (row, inherited)
            };
            let (choice, model_exact) = match row.model {
                Some(model) => {
                    let choice = SessionModel {
                        model,
                        thinking: row.model_effort,
                    };
                    let exact = row.model_exact || choice.thinking.is_some();
                    if exact {
                        check_launch_choice(&self.env, &choice).await?;
                    }
                    (Some(choice), exact)
                }
                None => match inherited {
                    Some(inherited) => inherited.launch_with_provenance(&self.env).await?,
                    None => (None, false),
                },
            };
            let mut spec = SpawnSpec::blank(session);
            spec.label = Some(session.to_owned());
            if let Some(choice) = choice {
                spec.model = Some(choice.model);
                spec.thinking = choice.thinking;
                spec.model_exact = model_exact;
            }
            Ok(PreparedLaunch {
                profile: row.profile.unwrap_or(Profile::Worker),
                spec,
            })
        })
    }

    fn launch(&self, prepared: &PreparedLaunch, on: &Place) -> Result<SpawnSpec, Error> {
        let session = prepared.spec.session.as_str();
        let db = lock(&self.db);
        movable(&db, &self.key, session)?;
        let token = issue_session_token(&db, &self.key, session, self.now)?;
        let mut spec = prepared.spec.clone();
        let profile = prepared.profile;
        spec.env = match on {
            Place::Central => crate::bind::session_env(
                session,
                Some(profile),
                false,
                &self.key,
                &self.env,
                &token,
            ),
            Place::Node { .. } => {
                crate::bind::session_layer(session, Some(profile), false, &self.key, &token)
            }
        };
        lock(&self.tokens).push(token);
        Ok(spec)
    }

    /// The row is the transcript fallback with no live child. A path on a node is not a central transcript, and
    /// the copy the move left here stops being current as soon as the node appends to its own file.
    fn retain(&self, session: &str, on: &Place, file: &str) -> Result<(), Error> {
        let db = lock(&self.db);
        db.tx(|_| {
            movable(&db, &self.key, session)?;
            let (node, file) = match on {
                Place::Central => (None, Some(file)),
                Place::Node { name, .. } => (Some(name.as_str()), None),
            };
            set_session_node(&db, &self.key, session, node)?;
            set_session_file(&db, &self.key, session, file)
        })
    }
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
            "status": status_word(status.as_ref()).map(PaneStatus::as_str),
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

/// Every node of the registry, with what its uplink said since overlordd started: `online`, its last `load` and when,
/// the release it runs (`version`), whether that is the central's (`on_central_release`), and its move to the
/// central's release (`upgrade`).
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
                    "version".to_owned(),
                    json!(link.and_then(LiveNode::version)),
                );
                fields.insert(
                    "on_central_release".to_owned(),
                    json!(link.is_none_or(|n| n.on_central_release)),
                );
                fields.insert(
                    "upgrade".to_owned(),
                    json!(link.and_then(LiveNode::upgrade)),
                );
                fields.insert(
                    "capabilities".to_owned(),
                    json!(
                        link.and_then(|n| n.load.as_ref())
                            .map(|load| load.capabilities.clone())
                    ),
                );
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
    let revoked = registry::revoke(&lock(&db), &name, ctx.now)?;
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
    use std::sync::{Arc, Mutex};

    use overlord_core::Env;
    use overlord_core::cli::argv::{ArgValue, ParsedArgs};
    use overlord_core::clock::FakeClock;
    use overlord_core::exec::FakeExec;
    use overlord_db::{Db, testdb};

    use super::{
        RecordedModel, RoleLaunch, RowLaunches, movable, move_verb, node_session_spec, stop_verb,
    };
    use crate::cli::{Ctx, Inputs, LeafKind};
    use crate::node::link::Links;
    use crate::node::r#move::{Launches, POLL, Place};
    use crate::profile::Profile;
    use crate::role_models::{RoleModel, write_role_model};
    use crate::rpc::fake::{FakeHost, FakeRpc};
    use crate::rpc::remote::Routed;
    use crate::rpc::remote::fake_node::{FakeCaps, link_fake_node_to, until};
    use crate::store::sessions::{
        NewSession, add_session, node_sessions, read_session, retire_node_session, write_model,
    };
    use crate::store::tokens::{TokenOwner, retire_session_tokens, token_owner};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_node_proto::NodeId;

    const KEY: &str = "/test/w";
    const LAPTOP: &str = "laptop-work-fpwffdbk";

    #[tokio::test]
    async fn node_stop_never_stops_a_local_child_even_with_a_stale_node_row() {
        for has_placement in [false, true] {
            let db = testdb();
            init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
            node_session_spec(
                &db,
                KEY,
                LAPTOP,
                "Remote",
                Some(RecordedModel::Legacy("p/m")),
                1.0,
            )
            .unwrap();
            let clock = Arc::new(FakeClock::new(1.0));
            let links = Links::on_testdb(clock.clone());
            if has_placement {
                links
                    .placed
                    .place(
                        "Remote",
                        &NodeId("old-node".to_owned()),
                        LAPTOP,
                        "folders/r",
                    )
                    .unwrap();
            }
            let local = Arc::new(Mutex::new(FakeRpc::new()));
            local.lock().unwrap().child("Remote");
            let rpc = Arc::new(Routed::new(
                Arc::new(FakeHost::of(Arc::clone(&local))),
                links,
            ));
            let ctx = Ctx {
                args: ParsedArgs(vec![(
                    "session".to_owned(),
                    ArgValue::Str("Remote".to_owned()),
                )]),
                argv: Vec::new(),
                env: Env::empty(),
                kind: LeafKind::Keyed,
                db: Some(db),
                key: Some(KEY.to_owned()),
                clock,
                now: 2.0,
                exec: Arc::new(FakeExec::new()),
                principal: None,
                inputs: Inputs::default(),
                rpc: Some(rpc),
                daemon_runtime: None,
            };

            let err = stop_verb(ctx).await.unwrap_err();

            let expected = if has_placement {
                "has a home on this machine"
            } else {
                "is not placed on a node"
            };
            assert!(err.message().contains(expected), "{err}");
            assert!(
                local
                    .lock()
                    .unwrap()
                    .sessions
                    .get("Remote")
                    .unwrap()
                    .running
            );
        }
    }

    #[tokio::test]
    async fn a_node_session_is_a_worker_of_the_workspace_on_its_node_and_starts_on_a_token_that_proves_it()
     {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        let (spec, token) = node_session_spec(
            &db,
            KEY,
            LAPTOP,
            "Remote",
            Some(RecordedModel::Legacy("p/m:high")),
            1.0,
        )
        .unwrap();
        assert_eq!(spec.model.as_deref(), Some("p/m:high"));
        assert_eq!(spec.thinking, None, "an explicit selector stays legacy");
        assert!(!spec.model_exact);
        let row = read_session(&db, KEY, "Remote").unwrap().unwrap();
        assert_eq!(row.model.as_deref(), Some("p/m:high"));
        assert_eq!(row.model_effort, None);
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

        // Spawned again with no model named: the worker follows the Lead's literal model and effort.
        crate::role_models::write_role_model(
            &db,
            KEY,
            Profile::Lead,
            &crate::role_models::RoleModel {
                model: Some("p/w:high".to_owned()),
                effort: Some("low".to_owned()),
            },
            4.0,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let catalog = dir.path().join("picker.json");
        std::fs::write(&catalog, r#"{"efforts":{"p/w":[],"p/w:high":["low"]}}"#).unwrap();
        let env = Env::empty().with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        let (model, exact) = launch.launch_with_provenance(&env).await.unwrap();
        assert!(exact);
        let (again, next) = node_session_spec(
            &db,
            KEY,
            LAPTOP,
            "Remote",
            model.as_ref().map(RecordedModel::from),
            4.0,
        )
        .unwrap();
        assert_eq!(again.model.as_deref(), Some("p/w:high"));
        assert_eq!(again.thinking.as_deref(), Some("low"));
        assert!(again.model_exact);
        let row = read_session(&db, KEY, "Remote").unwrap().unwrap();
        assert_eq!(row.model.as_deref(), Some("p/w:high"));
        assert_eq!(row.model_effort.as_deref(), Some("low"));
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

    #[tokio::test]
    async fn a_role_change_while_waiting_to_move_reaches_the_destination() {
        let root = tempfile::tempdir().unwrap();
        let db_path = root.path().join("state.db");
        let fixture = root.path().join("catalog.json");
        std::fs::write(
            &fixture,
            r#"{"efforts":{"p/old":["high"],"p/new:high":["low"]}}"#,
        )
        .unwrap();
        let agent = root.path().join("agent");
        let home = root.path().join("home");
        let env = Env::empty()
            .with("HOME", root.path().to_str().unwrap())
            .with("OVERLORD_UNDER_TEST", "1")
            .with("OVERLORD_STATE_DIR", root.path().to_str().unwrap())
            .with("OVERLORD_AGENT_DIR", agent.to_str().unwrap())
            .with("OVERLORD_NODE_HOME", home.to_str().unwrap())
            .with(crate::catalog::CATALOG_ENV, fixture.to_str().unwrap());
        let db = Db::open(&db_path, &env).unwrap();
        let writer = Db::open(&db_path, &env).unwrap();
        init_workspace(&writer, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        add_session(
            &writer,
            KEY,
            NewSession {
                name: "Remote",
                profile: Some(Profile::Worker),
                ..NewSession::default()
            },
            1.0,
        )
        .unwrap();
        let set_role = |model: &str, effort: &str, now: f64| {
            write_role_model(
                &writer,
                KEY,
                Profile::Worker,
                &RoleModel {
                    model: Some(model.to_owned()),
                    effort: Some(effort.to_owned()),
                },
                now,
            )
            .unwrap();
        };
        set_role("p/old", "high", 1.0);

        let file = agent.join("sessions/--home-folders-Remote--/remote.jsonl");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{\"type\":\"session\"}\n").unwrap();
        let local = Arc::new(Mutex::new(FakeRpc::new()));
        {
            let mut local = local.lock().unwrap();
            let child = local.child("Remote");
            child.cwd = Some(home.join("folders/Remote").to_str().unwrap().to_owned());
            child.session = Some(file.to_str().unwrap().to_owned());
            child.settled = Some(false);
        }
        let clock = Arc::new(FakeClock::new(1_000.0));
        let links = Links::on_testdb(clock.clone());
        let laptop =
            link_fake_node_to(links.clone(), links.db(), LAPTOP, &[], FakeCaps::FULL).await;
        let rpc = Arc::new(Routed::new(
            Arc::new(FakeHost::of(Arc::clone(&local))),
            links,
        ));
        let ctx = Ctx {
            args: ParsedArgs(vec![
                ("session".to_owned(), ArgValue::Str("Remote".to_owned())),
                ("to".to_owned(), ArgValue::Str(LAPTOP.to_owned())),
            ]),
            argv: Vec::new(),
            env,
            kind: LeafKind::Keyed,
            db: Some(db),
            key: Some(KEY.to_owned()),
            clock: clock.clone(),
            now: 1_000.0,
            exec: Arc::new(FakeExec::new()),
            principal: None,
            inputs: Inputs::default(),
            rpc: Some(rpc),
            daemon_runtime: None,
        };

        let mut moving = std::pin::pin!(move_verb(ctx));
        assert!(futures_util::poll!(&mut moving).is_pending());
        assert!(
            clock.deadlines().contains(&POLL),
            "the source is in its turn"
        );
        set_role("p/new:high", "low", 1_001.0);
        local
            .lock()
            .unwrap()
            .sessions
            .get_mut("Remote")
            .unwrap()
            .settled = Some(true);
        clock.advance(POLL);

        moving.await.unwrap();
        until(|| {
            laptop
                .rpc
                .lock()
                .unwrap()
                .sessions
                .get("Remote")
                .is_some_and(|child| child.running)
        })
        .await;
        let laptop = laptop.rpc.lock().unwrap();
        let spec = laptop.specs.first().unwrap();
        assert_eq!(
            spec.get("model").and_then(serde_json::Value::as_str),
            Some("p/new:high")
        );
        assert_eq!(
            spec.get("thinking").and_then(serde_json::Value::as_str),
            Some("low")
        );
    }

    #[tokio::test]
    async fn a_move_that_fails_retires_every_token_it_minted_but_the_last() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        crate::role_models::write_role_model(
            &db,
            KEY,
            Profile::Lead,
            &crate::role_models::RoleModel {
                model: Some("p/fallback:high".to_owned()),
                effort: Some("low".to_owned()),
            },
            0.0,
        )
        .unwrap();
        add_session(
            &db,
            KEY,
            NewSession {
                name: "Remote",
                profile: Some(Profile::Worker),
                ..NewSession::default()
            },
            1.0,
        )
        .unwrap();
        let fixture = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(fixture.path(), r#"{"efforts":{"p/fallback:high":["low"]}}"#).unwrap();
        let env = Env::empty().with(
            crate::catalog::CATALOG_ENV,
            fixture.path().to_str().unwrap(),
        );
        let launches = RowLaunches {
            db: Mutex::new(db),
            key: KEY.to_owned(),
            env,
            now: 5.0,
            tokens: Mutex::new(Vec::new()),
        };
        let prepared = launches.prepare("Remote").await.unwrap();

        // What a failed move leaves: a token for the destination's start, then one for `back`'s restart here.
        let on_node = Place::Node {
            id: NodeId("nd_7kq2m4x9w3r8t5v1c6b0n2h4jd".to_owned()),
            name: LAPTOP.to_owned(),
        };
        let destination = launches.launch(&prepared, &on_node).unwrap();
        write_model(
            &launches.db.lock().unwrap(),
            KEY,
            "Remote",
            Some("p/changed"),
            Some("high"),
        )
        .unwrap();
        let restart = launches.launch(&prepared, &Place::Central).unwrap();
        let tokens = launches.tokens.lock().unwrap().clone();
        assert_eq!(tokens.len(), 2, "one per start the move tried");
        for spec in [destination, restart] {
            assert_eq!(spec.model.as_deref(), Some("p/fallback:high"));
            assert_eq!(spec.thinking.as_deref(), Some("low"));
            assert!(spec.model_exact);
        }

        // The retirement the verb runs whatever the move's outcome: the last token is the session's, the first is not.
        let db = launches.db.lock().unwrap();
        retire_session_tokens(&db, KEY, "Remote", tokens.last().unwrap(), 5.0).unwrap();
        let first = tokens.first().unwrap();
        assert_eq!(
            token_owner(&db, first).unwrap(),
            None,
            "the destination's token must not outlive the failed start"
        );
        assert_eq!(
            token_owner(&db, tokens.last().unwrap()).unwrap(),
            Some(TokenOwner::Session {
                workspace: KEY.to_owned(),
                session: "Remote".to_owned(),
            })
        );
    }

    #[tokio::test]
    async fn a_moved_session_s_row_names_the_transcript_its_holder_has() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        write_role_model(
            &db,
            KEY,
            Profile::Worker,
            &RoleModel {
                model: Some("p/for-workers".to_owned()),
                effort: None,
            },
            0.0,
        )
        .unwrap();
        add_session(
            &db,
            KEY,
            NewSession {
                name: "Remote",
                ..NewSession::default()
            },
            1.0,
        )
        .unwrap();
        let launches = RowLaunches {
            db: Mutex::new(db),
            key: KEY.to_owned(),
            env: Env::empty(),
            now: 2.0,
            tokens: Mutex::new(Vec::new()),
        };
        let here = "/agent/sessions/--w--/a.jsonl";
        launches.retain("Remote", &Place::Central, here).unwrap();
        assert_eq!(
            crate::store::sessions::session_file_of(&launches.db.lock().unwrap(), KEY, "Remote")
                .unwrap(),
            Some(here.to_owned())
        );

        let on_node = Place::Node {
            id: NodeId("n-laptop".to_owned()),
            name: LAPTOP.to_owned(),
        };
        let prepared = launches.prepare("Remote").await.unwrap();
        let spec = launches.launch(&prepared, &on_node).unwrap();
        assert_eq!(spec.model, None, "a bare row has no role model");
        assert_eq!(spec.thinking, None, "let the transcript keep its effort");
        {
            let db = launches.db.lock().unwrap();
            assert!(node_sessions(&db, KEY).unwrap().is_empty());
            assert_eq!(
                crate::store::sessions::session_file_of(&db, KEY, "Remote").unwrap(),
                Some(here.to_owned()),
                "preparing a spawn that may be refused must not change the recorded holder"
            );
        }
        launches
            .retain("Remote", &on_node, "/node/home/x.jsonl")
            .unwrap();
        let db = launches.db.lock().unwrap();
        assert_eq!(
            crate::store::sessions::session_file_of(&db, KEY, "Remote").unwrap(),
            None,
            "a node's session file is a path on the node: the row names none, as `node spawn` leaves it"
        );
    }

    #[test]
    fn only_a_live_worker_of_the_workspace_moves() {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        add_session(
            &db,
            KEY,
            NewSession {
                name: "Remote",
                profile: Some(Profile::Worker),
                ..NewSession::default()
            },
            1.0,
        )
        .unwrap();

        movable(&db, KEY, "Remote").unwrap();
        let main = movable(&db, KEY, "Lead").unwrap_err();
        assert!(
            main.message()
                .contains("is the main session of /test/w: it drives the workspace"),
            "{main}"
        );
        let unknown = movable(&db, KEY, "Nobody").unwrap_err();
        assert!(
            unknown.message().contains("is no live session of"),
            "{unknown}"
        );
        assert!(
            movable(&db, "/test/elsewhere", "Remote").is_err(),
            "another workspace's db holds nothing of it"
        );
    }

    #[tokio::test]
    async fn a_moved_session_starts_on_its_live_model_and_effort_with_a_fresh_token_and_records_its_holder()
     {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        node_session_spec(
            &db,
            KEY,
            LAPTOP,
            "Remote",
            Some(RecordedModel::Legacy("p/m")),
            1.0,
        )
        .unwrap();
        write_model(&db, KEY, "Remote", Some("p/live:high"), Some("medium")).unwrap();
        let catalog = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            catalog.path(),
            r#"{"efforts":{"p/live":["high"],"p/live:high":["medium"]}}"#,
        )
        .unwrap();
        let launches = RowLaunches {
            db: Mutex::new(db),
            key: KEY.to_owned(),
            env: Env::empty()
                .with("OVERLORD_URL", "http://127.0.0.1:7380")
                .with(
                    crate::catalog::CATALOG_ENV,
                    catalog.path().to_str().unwrap(),
                ),
            now: 2.0,
            tokens: Mutex::new(Vec::new()),
        };

        let prepared = launches.prepare("Remote").await.unwrap();
        let spec = launches.launch(&prepared, &Place::Central).unwrap();
        launches
            .retain("Remote", &Place::Central, "/agent/sessions/--w--/a.jsonl")
            .unwrap();
        let token = launches.tokens.lock().unwrap().last().unwrap().clone();
        assert_eq!(spec.model.as_deref(), Some("p/live:high"));
        assert_eq!(spec.thinking.as_deref(), Some("medium"));
        let mut want =
            crate::bind::session_layer("Remote", Some(Profile::Worker), false, KEY, &token);
        want.insert(
            "OVERLORD_URL".to_owned(),
            "http://127.0.0.1:7380".to_owned(),
        );
        assert_eq!(
            spec.env, want,
            "a session moved back here reaches overlordd's `/api/mcp` at this machine's URL"
        );
        {
            let db = launches.db.lock().unwrap();
            assert!(
                node_sessions(&db, KEY).unwrap().is_empty(),
                "it runs here now"
            );
            assert!(token_owner(&db, &token).unwrap().is_some());
        }

        let node = Place::Node {
            id: overlord_node_proto::NodeId("n-desk".to_owned()),
            name: "desk".to_owned(),
        };
        let on_node = launches.launch(&prepared, &node).unwrap();
        assert_eq!(on_node.model.as_deref(), Some("p/live:high"));
        assert_eq!(on_node.thinking.as_deref(), Some("medium"));
        launches
            .retain("Remote", &node, "/node/home/x.jsonl")
            .unwrap();
        assert!(
            !on_node.env.contains_key("OVERLORD_URL"),
            "the node binds the URL it reaches the central at: {:?}",
            on_node.env.keys()
        );
        assert_eq!(
            node_sessions(&launches.db.lock().unwrap(), KEY).unwrap(),
            [("Remote".to_owned(), "desk".to_owned())].into()
        );
        assert_eq!(launches.tokens.lock().unwrap().len(), 2);
        std::fs::write(catalog.path(), r#"{"efforts":{"p/live":["high"]}}"#).unwrap();
        let stale = launches.prepare("Remote").await.unwrap_err();
        assert!(stale.message().contains("'p/live:high'"), "{stale}");
        assert_eq!(launches.tokens.lock().unwrap().len(), 2);
        let refused = launches.prepare("Nobody").await.unwrap_err();
        assert!(
            refused.message().contains("is no live session of"),
            "{refused}"
        );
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
