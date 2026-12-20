//! `overlord node host-exec|host-exec-lock`: one command on a Mac itself, as the Mac's user and outside every container
//! of its node, through the Mac's vault node and helper ([`overlord_node_proto::host_exec`]), for the main session and
//! the user alone. `node exec` runs inside the node's Linux container; this reaches macOS (`brew`, `sw_vers`, an `ssh`
//! through the user's own agent).
//!
//! Gated three times: the access table ([`super::access`], `Main`), the verb itself ([`require_main_or_user`]: any other
//! session is refused even if the table were loosened), and the workspace's `nodes.host-exec`
//! ([`HOST_EXEC`]: `off` refuses before anything is sent; otherwise the Mac confirms as it says, applying the stricter of
//! it and its own floor). Every call leaves a `web_audit` row `node.host_exec`: who, the argv, its directory and
//! timeout, the mode asked and the mode applied, how it ended; never its output.

use overlord_core::Error;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_node_proto::host_exec::{
    HOST_EXEC_TIMEOUT_DEFAULT_S, HostExecAnswer, HostExecCall, HostExecMode,
};
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::audit::{AuditEntry, audit};
use crate::caller::{Gate, require_main_or_user};
use crate::config::stored::{HOST_EXEC, HOST_EXEC_DEFAULT, HOST_EXEC_MODES};
use crate::locks::lock;
use crate::store::stored::stored_choice;

const GATE: Gate = Gate {
    does: "runs commands on a Mac itself",
    instead: "ask the main session to run it (`write` to its `agent://<pid>`), or use `node_exec` on a node you may reach",
};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("node host-exec", Handler::async_fn(host_exec_verb))?;
    registry.set(
        "node host-exec-lock",
        Handler::async_fn(host_exec_lock_verb),
    )
}

/// The workspace's `nodes.host-exec`: [`HOST_EXEC_DEFAULT`] when none or an unknown one is stored.
pub fn host_exec_mode(db: &overlord_db::Db, key: &str) -> Result<HostExecMode, Error> {
    let word = stored_choice(db, key, HOST_EXEC, &HOST_EXEC_MODES, HOST_EXEC_DEFAULT)?;
    HostExecMode::parse(word).ok_or_else(|| {
        Error::internal(format!(
            "{HOST_EXEC} {word:?} is in HOST_EXEC_MODES but no HostExecMode"
        ))
    })
}

/// Who asks, as the Mac's prompt and the audit show it: `session:<name>`, else `user`.
fn who(ctx: &Ctx) -> String {
    ctx.caller()
        .claimed_session()
        .map_or_else(|| USER_PRINCIPAL.to_owned(), |s| format!("session:{s}"))
}

/// Run `--argv` on the Mac behind the vault node `node`.
async fn host_exec_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let node = ctx.required("node")?.to_owned();
    let who = who(&ctx);
    let argv: Vec<String> = ctx
        .args
        .strs("argv")
        .map_or_else(Vec::new, <[String]>::to_vec);
    let cwd = ctx.args.str("cwd").map(str::to_owned);
    let timeout = ctx
        .args
        .int("timeout-s")
        .unwrap_or(i64::from(HOST_EXEC_TIMEOUT_DEFAULT_S));
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.db, &k.key, &GATE, &k.caller)?;
    let mode = host_exec_mode(&lock(&k.db), &k.key)?;
    let ran = match u32::try_from(timeout) {
        Err(_) => Err(Error::refused(format!(
            "--timeout-s {timeout}: it is 1 to {} seconds",
            overlord_node_proto::host_exec::HOST_EXEC_TIMEOUT_MAX_S
        ))),
        Ok(_) if mode == HostExecMode::Off => Err(Error::refused(format!(
            "`{HOST_EXEC}` is `off`: no command runs on a Mac; only the user changes it (Settings → Security)"
        ))),
        Ok(timeout_s) => match ctx.rpc()?.links() {
            Some(links) => {
                links
                    .host_exec(
                        &node,
                        HostExecCall::Run {
                            argv: argv.clone(),
                            cwd: cwd.clone(),
                            timeout_s,
                            mode,
                            who: who.clone(),
                        },
                    )
                    .await
            }
            None => Err(Error::Unavailable(
                "no node uplinks in this process: the verb runs on overlordd, through POST /api/verb".to_owned(),
            )),
        },
    };
    let mut detail = json!({
        "argv": argv,
        "cwd": cwd,
        "timeout_s": timeout,
        "mode": mode.as_str(),
    });
    let ended = match &ran {
        Ok(HostExecAnswer::Ran {
            mode,
            exit_code,
            timed_out,
            duration_ms,
            ..
        }) => json!({
            "applied": mode.as_str(),
            "exit_code": exit_code,
            "timed_out": timed_out,
            "duration_ms": duration_ms,
        }),
        Ok(HostExecAnswer::Refused { code, mode, detail }) => json!({
            "applied": mode.map(HostExecMode::as_str),
            "refused": code.as_str(),
            "why": detail,
        }),
        Ok(HostExecAnswer::Locked) => json!({ "answer": "locked" }),
        Err(e) => json!({ "error": e.message() }),
    };
    if let (Value::Object(fields), Value::Object(ended)) = (&mut detail, ended) {
        fields.extend(ended);
    }
    let outcome = match &ran {
        Ok(HostExecAnswer::Ran { .. }) => "ok",
        Ok(_) => "refused",
        Err(e) if e.is_refusal() => "refused",
        Err(_) => "error",
    };
    audit(
        &lock(&k.db),
        &AuditEntry {
            subject: Some(who),
            verb: "node.host_exec".to_owned(),
            target: Some(node.clone()),
            ip: None,
            outcome,
            detail: Some(detail.to_string()),
        },
        ctx.now,
    );
    Ok(Output::Json(answer_json(&node, ran?)))
}

/// Close the Mac's `grant-30m` window now.
async fn host_exec_lock_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let node = ctx.required("node")?.to_owned();
    let who = who(&ctx);
    let k = Keyed::of(&mut ctx)?;
    require_main_or_user(&k.db, &k.key, &GATE, &k.caller)?;
    let ran = match ctx.rpc()?.links() {
        Some(links) => {
            links
                .host_exec(&node, HostExecCall::Lock { who: who.clone() })
                .await
        }
        None => Err(Error::Unavailable(
            "no node uplinks in this process: the verb runs on overlordd, through POST /api/verb"
                .to_owned(),
        )),
    };
    audit(
        &lock(&k.db),
        &AuditEntry {
            subject: Some(who),
            verb: "node.host_exec_lock".to_owned(),
            target: Some(node.clone()),
            ip: None,
            outcome: match &ran {
                Ok(HostExecAnswer::Locked) => "ok",
                Ok(_) => "refused",
                Err(e) if e.is_refusal() => "refused",
                Err(_) => "error",
            },
            detail: None,
        },
        ctx.now,
    );
    Ok(Output::Json(answer_json(&node, ran?)))
}

/// The verb's output: how the command ended, or why it did not run (`refused` naming the code, the mode applied and
/// the Mac's words).
fn answer_json(node: &str, answer: HostExecAnswer) -> Value {
    match answer {
        HostExecAnswer::Ran {
            mode,
            window_until_ts,
            exit_code,
            timed_out,
            stdout,
            stdout_truncated,
            stderr,
            stderr_truncated,
            duration_ms,
        } => json!({
            "node": node,
            "mode": mode.as_str(),
            "window_until_ts": window_until_ts,
            "exit_code": exit_code,
            "timed_out": timed_out,
            "duration_ms": duration_ms,
            "stdout": stdout,
            "stdout_truncated": stdout_truncated,
            "stderr": stderr,
            "stderr_truncated": stderr_truncated,
            "refused": null,
        }),
        HostExecAnswer::Locked => json!({ "node": node, "locked": true }),
        HostExecAnswer::Refused { code, mode, detail } => json!({
            "node": node,
            "mode": mode.map(HostExecMode::as_str),
            "refused": code.as_str(),
            "detail": detail,
        }),
    }
}
