//! The hidden Rust-only guard verbs, one tool call each (layer 09 Decision 2): `overlord guard check`
//! and `overlord guard launches`. Stdin is one JSON request, stdout one JSON reply. They open no db: what the guard
//! needs of overlordd's state it asks `overlord guard facts`, which runs on overlordd. `overlord guard run-process` is
//! overlord-processes' `run_process` tool: stdin one request, stdout a JSON line per tail report (`{"update": …}`),
//! then the answer (`{"text": …, "is_error": …}`); SIGTERM or SIGINT aborts it, its request removed. Its queue is
//! overlordd's, through the `guard queue-*` verbs that run there; the command runs here, in the session's checkout.

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use overlord_core::Env;
use overlord_core::Error;
use overlord_core::cli::argv::Opt;
use overlord_core::exec::Abort;
use overlord_core::guard::RowRef;
use overlord_core::json::js_trim;
use overlord_core::state::StateDir;
use serde_json::{Map, Value, json};

use super::{Ctx, Handler, Keyed, LeafKind, Output, Registry};
use crate::caller::{Principal, proven_spawned};
use crate::guard::check::{check, launches, request_of};
use crate::guard::facts::{MergeHead, facts_of};
use crate::guard::session::identity;
use crate::merge::mass_deletion;
use crate::merge::slots::slot_of_pr;
use crate::processes::files::{self, port_of, processes_dir, valid_id};
use crate::processes::host::leads_group;
use crate::processes::queue::{FileQueue, Queue as _, RemoteQueue};
use crate::processes::runner::{Outcome, Params, RunnerDeps, Update, answer_text, run_process};

fn read_request(
    verb: &str,
    inputs: &super::Inputs,
) -> Result<serde_json::Map<String, serde_json::Value>, Error> {
    let text = inputs
        .stdin()
        .map_err(|e| Error::refused(format!("{verb}: stdin: {e}")))?;
    let text = String::from_utf8(text).map_err(|_| {
        Error::refused(format!("{verb}: stdin: stream did not contain valid UTF-8"))
    })?;
    request_of(verb, &text)
}

fn guard_check(ctx: &Ctx) -> Result<Output, Error> {
    let request = read_request("guard check", &ctx.inputs)?;
    let value = serde_json::Value::Object(request);
    check(&value, &ctx.env, ctx.exec.as_ref()).map(Output::Json)
}

/// `guard facts`, on overlordd: the main session, a merge slot's owner and whether the caller holds its call
/// ([`crate::guard::facts`]).
fn guard_facts(ctx: &Ctx) -> Result<Output, Error> {
    let text = |name: &str| ctx.args.str(name).map(str::to_owned);
    let row = RowRef {
        slot: ctx.args.int("slot"),
        slug: text("slug"),
        id: text("id"),
        repo: text("repo"),
        pr: ctx.args.int("pr"),
        branch: text("branch"),
    };
    let asked = (row.slot.is_some()
        || row.slug.is_some()
        || row.id.is_some()
        || row.pr.is_some()
        || row.branch.is_some())
    .then_some(&row);
    let session = proven_spawned(&ctx.caller());
    let facts = facts_of(ctx.db()?, ctx.key()?, asked, session.as_deref(), ctx.now)?;
    Ok(Output::Json(
        serde_json::to_value(facts).map_err(|e| Error::internal(e.to_string()))?,
    ))
}

/// `guard admin-merge`, on overlordd: a `gh pr merge --admin` the guard let through, recorded on its ticket and the
/// ladder's log with the caller it proved ([`crate::merge::admin_grants::record_merge`]). A host with no workspace or
/// no proof records nothing and answers false: the merge was authorised already, so a record is no gate.
fn guard_admin_merge(ctx: &Ctx) -> Result<Output, Error> {
    let Some(session) = proven_spawned(&ctx.caller()) else {
        return Ok(Output::Json(json!({ "recorded": false })));
    };
    let (Some(repo), Some(pr)) = (ctx.args.str("repo"), ctx.args.int("pr")) else {
        return Err(Error::refused(
            "guard admin-merge: --repo <owner/name> and --pr <n> name the merge",
        ));
    };
    let db = ctx.db()?;
    let key = ctx.key()?;
    crate::merge::admin_grants::record_merge(db, key, &session, repo, pr, ctx.now)?;
    Ok(Output::Json(json!({ "recorded": true })))
}

/// `guard push-record`, on overlordd: a push to a protected branch the guard let through, recorded on its ticket and the
/// ladder's log with the caller it proved ([`crate::merge::push_grants::record_push`]), spending an `ask-every-time`
/// yes. No workspace or no proof records nothing and answers false: the push was authorised already.
fn guard_push_record(ctx: &Ctx) -> Result<Output, Error> {
    let Some(session) = proven_spawned(&ctx.caller()) else {
        return Ok(Output::Json(json!({ "recorded": false })));
    };
    let (Some(repo), Some(branch)) = (ctx.args.str("repo"), ctx.args.str("branch")) else {
        return Err(Error::refused(
            "guard push-record: --repo <owner/name> and --branch <name> name the push",
        ));
    };
    let db = ctx.db()?;
    let key = ctx.key()?;
    crate::merge::push_grants::record_push(db, key, &session, repo, branch, ctx.now)?;
    Ok(Output::Json(json!({ "recorded": true })))
}

/// `guard merge-head`, on overlordd: why the caller's called merge of `--repo`/`--pr` on `--head` (default: the pull
/// request's head now) would land a mass deletion ([`crate::merge::mass_deletion::gate`]). The answer is a
/// [`MergeHead`]: a refusal when the caller holds no live slot of that pull request or its head's tree deletes the
/// repository, `null` when it may merge. A tree GitHub does not give is a refusal too.
async fn guard_merge_head(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let repo = js_trim(ctx.required("repo")?).to_owned();
    let pr = ctx
        .args
        .int("pr")
        .ok_or_else(|| Error::refused("guard merge-head: --pr <n> names the pull request"))?;
    let head = ctx
        .args
        .str("head")
        .map(|h| js_trim(h).to_ascii_lowercase());
    if let Some(head) = head.as_deref().filter(|h| !crate::sha::is_sha_abbrev(h)) {
        return Err(Error::refused(format!(
            "guard merge-head: --head {head:?} is no commit sha: give 7 to 40 hex digits, as --match-head-commit pins"
        )));
    }
    let session = proven_spawned(&k.caller);
    let slot = slot_of_pr(&k.db(), &k.key, &repo, pr)?;
    let refusal = match slot {
        Some(slot) if session.as_deref() == Some(slot.session.as_str()) => {
            match mass_deletion::gate(
                &k.db,
                &ctx.exec,
                &k.key,
                &slot,
                head.as_deref(),
                "cannot merge",
            )
            .await
            {
                Ok(refusal) => refusal,
                Err(e) => Some(e.message().to_owned()),
            }
        }
        _ => Some(format!(
            "no live merge slot of yours holds {repo}#{pr}: a merge runs under the slot its session holds called"
        )),
    };
    Ok(Output::Json(
        serde_json::to_value(MergeHead { refusal }).map_err(|e| Error::internal(e.to_string()))?,
    ))
}

fn guard_launches(ctx: &Ctx) -> Result<Output, Error> {
    let request = read_request("guard launches", &ctx.inputs)?;
    let value = serde_json::Value::Object(request);
    launches(&value, &ctx.env, ctx.exec.as_ref()).map(Output::Json)
}

/// The run a `guard run-process` request asks for: its id (`<session uuid>.r<n>`), and the command, its cwd (relative
/// to `base`, default `base`) and its bound.
fn run_request_of(request: &Map<String, Value>, base: &Path) -> Result<(String, Params), Error> {
    let verb = "guard run-process";
    let text = |name: &str| request.get(name).and_then(Value::as_str);
    let id = text("id")
        .filter(|id| valid_id(id))
        .ok_or_else(|| Error::refused(format!("{verb}: the request names no valid id")))?;
    let command = text("command")
        .ok_or_else(|| Error::refused(format!("{verb}: the request has no command")))?;
    let cwd = text("cwd").map_or_else(|| base.to_path_buf(), |cwd| base.join(cwd));
    let timeout_s = match request.get("timeout_s") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .ok_or_else(|| Error::refused(format!("{verb}: timeout_s is not a number")))?,
        ),
    };
    let service = request
        .get("service")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = match request.get("port") {
        None | Some(Value::Null) => port_of(command),
        Some(v) => {
            let p = v
                .as_u64()
                .ok_or_else(|| Error::refused(format!("{verb}: port is not a number")))?;
            Some(
                u16::try_from(p)
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or_else(|| Error::refused(format!("{verb}: port is not a port")))?,
            )
        }
    };
    let ticket = text("ticket").filter(|t| !t.is_empty()).map(str::to_owned);
    let on_move = on_move_of(verb, text("on_move"))?;
    Ok((
        id.to_owned(),
        Params {
            command: command.to_owned(),
            cwd: cwd.to_string_lossy().into_owned(),
            timeout_s,
            service,
            port,
            ticket,
            on_move,
        },
    ))
}

/// A service's `on_move`, refused unless it is a policy (`restart`, `stop`, `none`).
fn on_move_of(verb: &str, declared: Option<&str>) -> Result<Option<String>, Error> {
    match declared {
        None => Ok(None),
        Some(text) => crate::node::r#move::OnMove::of(Some(text))
            .map(|policy| Some(policy.as_str().to_owned()))
            .map_err(|e| Error::refused(format!("{verb}: {}", e.message()))),
    }
}

/// The answer line: the tool result's text, and whether it is an error (refused, or a non-zero exit).
fn answer_of(outcome: &Outcome) -> Value {
    let is_error = !matches!(outcome, Outcome::Ran { code: 0, .. });
    json!({ "text": answer_text(outcome), "is_error": is_error })
}

fn print_line(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

/// The queue a session's runner uses: overlordd's, through its API, in the session's workspace.
pub(crate) fn remote_queue(env: &Env) -> RemoteQueue {
    RemoteQueue {
        env: env.clone(),
        key: identity(env).and_then(|w| w.key).unwrap_or_default(),
    }
}

/// How long a runner waits on overlordd between two looks: its answer comes at once when the request settles, so
/// this bounds only the idle wait and how soon a cancel reaches a running command.
const REMOTE_TICK: std::time::Duration = std::time::Duration::from_secs(5);

/// One `run_process` of the session `env` names, request `id`, on overlordd's queue: `now` is its clock (epoch ms),
/// `abort` stops it (queued: cancelled; running: its group killed), `report` gets each tail report.
pub(crate) async fn run_remote(
    env: &Env,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
    id: &str,
    params: &Params,
    abort: Option<&Abort>,
    report: Option<Update<'_>>,
) -> Outcome {
    let session = identity(env).and_then(|w| w.session).unwrap_or_default();
    let queue = remote_queue(env);
    let key = queue.key.clone();
    let mut deps = RunnerDeps::new(Arc::new(queue), &session, &key, id);
    deps.clocks = crate::processes::runner::RunClocks::read(env);
    deps.tick = REMOTE_TICK;
    deps.now = now;
    run_process(&deps, params, abort, report).await
}

async fn guard_run_process(ctx: Ctx) -> Result<Output, Error> {
    let request = read_request("guard run-process", &ctx.inputs)?;
    let base = std::env::current_dir()
        .map_err(|e| Error::refused(format!("guard run-process: cwd: {e}")))?;
    let abort = Abort::new();
    let signal = crate::daemon::signals()?;
    let on_abort = abort.clone();
    let watcher = tokio::spawn(async move {
        signal.await;
        on_abort.abort();
    });
    let emitted = run_process_request(
        &ctx.env,
        Arc::clone(&ctx.clock),
        &request,
        &base,
        &abort,
        &print_line,
    )
    .await;
    watcher.abort();
    emitted?;
    Ok(Output::Exit(0))
}

/// `guard run-process` for one request: `emit` gets each tail report (`{"update": …}`), then the answer line.
/// `abort` cancels it queued or kills its group running.
pub(crate) async fn run_process_request(
    env: &Env,
    clock: Arc<dyn overlord_core::clock::Clock>,
    request: &Map<String, Value>,
    base: &Path,
    abort: &Abort,
    emit: &(dyn Fn(&Value) + Send + Sync),
) -> Result<(), Error> {
    let (id, params) = run_request_of(request, base)?;
    let now = Arc::new(move || clock.now() * 1000.0);
    let report = |text: &str| emit(&json!({ "update": text }));
    let outcome = run_remote(env, now, &id, &params, Some(abort), Some(&report)).await;
    emit(&answer_of(&outcome));
    Ok(())
}

/// Whether overlordd's queue is on, as overlordd answers; the reply is `{"queueing": bool}`.
fn guard_queueing(ctx: &Ctx) -> Output {
    Output::Json(json!({ "queueing": remote_queue(&ctx.env).queueing() }))
}

/// Cancel a request still outstanding when the session ends (stdin: `{"id": …}`), on overlordd's queue.
fn guard_cancel(ctx: &Ctx) -> Result<Output, Error> {
    let request = read_request("guard process-cancel", &ctx.inputs)?;
    let id = request
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_id(id))
        .ok_or_else(|| Error::refused("guard process-cancel: the request names no valid id"))?;
    remote_queue(&ctx.env).cancel(id);
    Ok(Output::Json(json!({ "ok": true })))
}

/// overlordd's processes directory, on its clock.
fn file_queue(ctx: &Ctx) -> Result<FileQueue, Error> {
    let clock = Arc::clone(&ctx.clock);
    Ok(FileQueue {
        dir: processes_dir(StateDir::resolve(&ctx.env)?.path()),
        now_ms: Box::new(move || clock.now() * 1000.0),
    })
}

/// The `--id` of a queue verb, valid.
fn queue_id(ctx: &Ctx) -> Result<String, Error> {
    let id = ctx.required("id")?;
    if !valid_id(id) {
        return Err(Error::refused(format!("not a request id: {id}")));
    }
    Ok(id.to_owned())
}

/// The session the caller proved, when an agent: a request is its own session's alone.
fn session_caller(ctx: &Ctx) -> Option<String> {
    match ctx.caller().principal {
        Some(Principal::Session { name, .. }) => Some(name),
        _ => None,
    }
}

/// Refused when a session reaches for a request another session queued.
fn own_request(ctx: &Ctx, queue: &FileQueue, id: &str) -> Result<(), Error> {
    let Some(session) = session_caller(ctx) else {
        return Ok(());
    };
    match files::read_request(&queue.dir, id) {
        Some(request) if request.session.as_deref() != Some(session.as_str()) => Err(
            Error::refused(format!("request {id} is not yours ({session})")),
        ),
        _ => Ok(()),
    }
}

/// `guard queue-request`, on overlordd: queue the caller's request. A service names the ticket it serves, its
/// session's head, so the pass reaps it the moment that ticket closes.
fn guard_queue_request(ctx: &Ctx) -> Result<Output, Error> {
    let queue = file_queue(ctx)?;
    let id = queue_id(ctx)?;
    own_request(ctx, &queue, &id)?;
    let request = queued_request(ctx, (queue.now_ms)())?;
    let recorded = queue.request(&id, &request);
    if !recorded {
        return Err(Error::internal(format!(
            "request {id} could not be recorded"
        )));
    }
    Ok(Output::Json(json!({ "ok": true })))
}

/// The request the caller's flags describe, queued `at` (epoch ms) in the caller's workspace.
fn queued_request(ctx: &Ctx, at: f64) -> Result<files::Request, Error> {
    let key = ctx.key()?.to_owned();
    let session = session_caller(ctx);
    let service = ctx.args.flag("service");
    let ticket = served_ticket(ctx, &key, session.as_deref(), service)?;
    let pid = request_pid(ctx, service)?;
    let port = request_port(ctx)?;
    Ok(files::Request {
        session,
        at,
        command: ctx.required("command")?.to_owned(),
        cwd: ctx.required("cwd")?.to_owned(),
        pid,
        port,
        service,
        ticket,
        workspace: key,
        on_move: on_move_of("guard queue-request", ctx.args.str("on-move"))?,
    })
}

/// The ticket a service serves: its session's head, the first of its open tickets. A plain request serves none.
fn served_ticket(
    ctx: &Ctx,
    key: &str,
    session: Option<&str>,
    service: bool,
) -> Result<Option<String>, Error> {
    match (session, service) {
        (Some(session), true) => {
            Ok(
                crate::store::tickets::open_of_session(ctx.db()?, key, session)?
                    .into_iter()
                    .next()
                    .map(|t| t.slug),
            )
        }
        _ => Ok(None),
    }
}

/// `--pid`: a process id; a service's leads a process group of its own, the group it is reaped by.
fn request_pid(ctx: &Ctx, service: bool) -> Result<u32, Error> {
    let pid = u32::try_from(ctx.required_int("pid")?)
        .map_err(|_| Error::refused("--pid is not a process id"))?;
    if service && !leads_group(pid) {
        return Err(Error::refused(format!(
            "--pid {pid} does not lead a process group of its own: a service is reaped by its group"
        )));
    }
    Ok(pid)
}

/// `--port`, when given: a TCP port.
fn request_port(ctx: &Ctx) -> Result<Option<u16>, Error> {
    ctx.args
        .int("port")
        .map(|p| u16::try_from(p).map_err(|_| Error::refused("--port is not a port")))
        .transpose()
}

/// The longest a `queue-state` holds its answer.
const STATE_WAIT_MAX: i64 = 30_000;

/// `guard queue-state`, on overlordd: where the request stands, once it settles or `--wait-ms` passed.
fn guard_queue_state(ctx: &Ctx) -> Result<Output, Error> {
    let queue = file_queue(ctx)?;
    let id = queue_id(ctx)?;
    own_request(ctx, &queue, &id)?;
    let wait = ctx
        .args
        .int("wait-ms")
        .unwrap_or(0)
        .clamp(0, STATE_WAIT_MAX);
    let state = queue.state(
        &id,
        std::time::Duration::from_millis(u64::try_from(wait).unwrap_or(0)),
    );
    Ok(Output::Json(
        serde_json::to_value(state).map_err(|e| Error::internal(e.to_string()))?,
    ))
}

/// `guard queue-mark`, on overlordd: the request is done (`--done <code>`), cancelled, removed, or its running
/// command's output grew (`--output <JSON array of its last lines>`).
fn guard_queue_mark(ctx: &Ctx) -> Result<Output, Error> {
    let queue = file_queue(ctx)?;
    let id = queue_id(ctx)?;
    own_request(ctx, &queue, &id)?;
    if let Some(code) = ctx.args.int("done") {
        queue.done(&id, i32::try_from(code).unwrap_or(1));
    } else if ctx.args.flag("cancel") {
        queue.cancel(&id);
    } else if ctx.args.flag("remove") {
        queue.remove(&id);
    } else if let Some(lines) = ctx.args.str("output") {
        let tail: Vec<String> = serde_json::from_str(lines).map_err(|e| {
            Error::refused(format!(
                "queue-mark: --output is not a JSON array of lines: {e}"
            ))
        })?;
        let from = tail.len().saturating_sub(files::OUTPUT_LINES);
        queue.output(&id, tail.get(from..).unwrap_or_default());
    } else {
        return Err(Error::refused(
            "queue-mark: pass --done <code>, --cancel, --remove or --output <lines>",
        ));
    }
    Ok(Output::Json(json!({ "ok": true })))
}

/// `guard queue-on`, on overlordd: whether its heartbeat says the queue is on.
fn guard_queue_on(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Json(
        json!({ "queueing": file_queue(ctx)?.queueing() }),
    ))
}

/// Add the hidden guard verbs. They are Rust-only: absent from help and from TS's tree.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.add_hidden(
        "guard facts",
        LeafKind::Keyed,
        "what the merge guard asks of overlordd: the main session, a merge slot's owner and whether the caller holds its call (stdout: the facts)",
        vec![
            Opt::int("slot"),
            Opt::string("slug"),
            Opt::string("id"),
            Opt::string("repo"),
            Opt::int("pr"),
            Opt::string("branch"),
        ],
        Handler::sync(|ctx| guard_facts(&ctx)),
    )?;
    registry.add_hidden(
        "guard push-record",
        LeafKind::Keyed,
        "on overlordd: a push to a protected branch the guard let through, recorded on its ticket and the ladder's log (stdout: {recorded})",
        vec![
            Opt::string("repo").required(),
            Opt::string("branch").required(),
        ],
        Handler::sync(|ctx| guard_push_record(&ctx)),
    )?;
    registry.add_hidden(
        "guard merge-head",
        LeafKind::Keyed,
        "on overlordd: why the caller's called merge of a pull request's head would land a mass deletion (stdout: {refusal})",
        vec![
            Opt::string("repo").required(),
            Opt::int("pr").required(),
            Opt::string("head"),
        ],
        Handler::async_fn(guard_merge_head),
    )?;
    registry.add_hidden(
        "guard admin-merge",
        LeafKind::Keyed,
        "on overlordd: a `--admin` merge the guard let through, recorded on its ticket and the ladder's log (stdout: {recorded})",
        vec![
            Opt::string("repo").required(),
            Opt::int("pr").required(),
        ],
        Handler::sync(|ctx| guard_admin_merge(&ctx)),
    )?;
    registry.add_hidden(
        "guard check",
        LeafKind::Bare,
        "the merge guard's verdict on one tool call (stdin: a request; stdout: the reply)",
        Vec::new(),
        Handler::sync(|ctx| guard_check(&ctx)),
    )?;
    registry.add_hidden(
        "guard launches",
        LeafKind::Bare,
        "whether a bash command starts a build, a test or a dev server (stdin: a request; stdout: the reply)",
        Vec::new(),
        Handler::sync(|ctx| guard_launches(&ctx)),
    )?;
    registry.add_hidden(
        "guard run-process",
        LeafKind::Bare,
        "run_process: queue a command on the host's processing queue, run it once admitted (stdin: a request; stdout: a JSON line per report, then the answer)",
        Vec::new(),
        Handler::async_fn(guard_run_process),
    )?;
    registry.add_hidden(
        "guard process-queueing",
        LeafKind::Bare,
        "whether the host's processing queue is on (stdout: {\"queueing\": bool})",
        Vec::new(),
        Handler::sync(|ctx| Ok(guard_queueing(&ctx))),
    )?;
    registry.add_hidden(
        "guard process-cancel",
        LeafKind::Bare,
        "cancel a queued or running process request (stdin: {\"id\": …})",
        Vec::new(),
        Handler::sync(|ctx| guard_cancel(&ctx)),
    )?;
    registry.add_hidden(
        "guard queue-request",
        LeafKind::Keyed,
        "on overlordd: queue a run_process request on the processing queue",
        vec![
            Opt::string("id").required(),
            Opt::string("command").required(),
            Opt::string("cwd").required(),
            Opt::int("pid").required(),
            Opt::int("port"),
            Opt::flag("service"),
            Opt::string("on-move"),
        ],
        Handler::sync(|ctx| guard_queue_request(&ctx)),
    )?;
    registry.add_hidden(
        "guard queue-state",
        LeafKind::Keyed,
        "on overlordd: where a request stands, once it settles or --wait-ms passed",
        vec![Opt::string("id").required(), Opt::int("wait-ms")],
        Handler::sync(|ctx| guard_queue_state(&ctx)),
    )?;
    registry.add_hidden(
        "guard queue-mark",
        LeafKind::Keyed,
        "on overlordd: a request done, cancelled or removed, or its output reported",
        vec![
            Opt::string("id").required(),
            Opt::int("done"),
            Opt::flag("cancel"),
            Opt::flag("remove"),
            Opt::string("output"),
        ],
        Handler::sync(|ctx| guard_queue_mark(&ctx)),
    )?;
    registry.add_hidden(
        "guard queue-on",
        LeafKind::Keyed,
        "on overlordd: whether its processing queue is on",
        Vec::new(),
        Handler::sync(|ctx| guard_queue_on(&ctx)),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::Path;

    use serde_json::{Map, Value, json};

    use super::{answer_of, read_request, run_request_of};
    use crate::processes::runner::{Outcome, Params};

    #[test]
    fn a_request_on_stdin_that_is_not_utf8_is_refused() {
        let inputs = crate::cli::Inputs {
            stdin: Some(vec![b'{', 0xff, b'}']),
            ..Default::default()
        };
        let refused = read_request("guard check", &inputs)
            .unwrap_err()
            .to_string();
        assert_eq!(
            refused,
            "guard check: stdin: stream did not contain valid UTF-8"
        );
    }

    fn map(v: Value) -> Map<String, Value> {
        let Value::Object(m) = v else {
            panic!("object")
        };
        m
    }

    #[test]
    fn a_request_names_its_id_command_cwd_and_bound() {
        let (id, params) = run_request_of(
            &map(json!({"id": "u.r1", "command": "bun test", "cwd": "sub", "timeout_s": 60})),
            Path::new("/repo"),
        )
        .unwrap();
        assert_eq!(id, "u.r1");
        assert_eq!(
            params,
            Params {
                command: "bun test".into(),
                cwd: "/repo/sub".into(),
                timeout_s: Some(60.0),
                service: false,
                port: None,
                ticket: None,
                on_move: None,
            }
        );
        let (_, params) = run_request_of(
            &map(json!({"id": "u.r2", "command": "x", "cwd": "/abs"})),
            Path::new("/repo"),
        )
        .unwrap();
        assert_eq!((params.cwd.as_str(), params.timeout_s), ("/abs", None));
        let e = run_request_of(
            &map(json!({"id": "bad id", "command": "x"})),
            Path::new("/"),
        )
        .unwrap_err();
        assert_eq!(
            e.message(),
            "guard run-process: the request names no valid id"
        );
        let e = run_request_of(&map(json!({"id": "u.r3"})), Path::new("/")).unwrap_err();
        assert_eq!(e.message(), "guard run-process: the request has no command");
    }

    #[test]
    fn a_service_declares_what_becomes_of_it_when_its_session_moves() {
        let (_, params) = run_request_of(
            &map(json!({"id": "u.r1", "command": "bun dev", "service": true, "on_move": "stop"})),
            Path::new("/repo"),
        )
        .unwrap();
        assert_eq!(params.on_move.as_deref(), Some("stop"));
        let e = run_request_of(
            &map(json!({"id": "u.r2", "command": "bun dev", "on_move": "migrate"})),
            Path::new("/repo"),
        )
        .unwrap_err();
        assert_eq!(
            e.message(),
            "guard run-process: on_move \"migrate\": restart, stop or none"
        );
    }

    #[test]
    fn the_answer_is_an_error_when_refused_or_red() {
        let ran = |code| Outcome::Ran {
            code,
            output: "out".into(),
        };
        assert_eq!(
            answer_of(&ran(0)),
            json!({"text": "out\nexit code: 0", "is_error": false})
        );
        assert_eq!(answer_of(&ran(1)).get("is_error"), Some(&json!(true)));
        assert_eq!(
            answer_of(&Outcome::Refused("cancelled before admission".into())),
            json!({"text": "cancelled before admission", "is_error": true})
        );
    }
}
