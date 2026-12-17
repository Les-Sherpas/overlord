//! `overlord config get|set|unset|models`, every runtime setting through the settings
//! library (`crate::config`), with the main session's gate on the ids `MAIN_ONLY` names.

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_db::Db;

use super::{Ctx, Handler, Output, Registry, json};
use crate::audit::{AuditEntry, audit};
use crate::caller::{Caller, Gate, proven_spawned, require_main};
use crate::config::{
    Writer, control_kind, set_setting, setting, settings, unset_setting, written_detail,
};
use crate::locks::lock;
use crate::secrets::Scope;
use crate::secrets::self_service::{self, Asker, secret_row_id};
use crate::swarm::models::{enabled_models, fetch_catalog};
use overlord_core::main_only::main_only;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("config get", Handler::sync(get))?;
    registry.set("config set", Handler::sync(set))?;
    registry.set("config unset", Handler::sync(unset))?;
    registry.set("config models", Handler::async_fn(models))
}

fn db_and_key(ctx: &mut Ctx) -> Result<(Arc<Mutex<Db>>, String), Error> {
    let db = ctx.take_db()?;
    let key = ctx.key()?.to_owned();
    Ok((Arc::new(Mutex::new(db)), key))
}

/// The main session's name when `id` is main-session-only (refusing anyone else), else none. `set` and `unset` share it.
fn main_gate(
    db: &Mutex<Db>,
    key: &str,
    id: &str,
    caller: &Caller,
) -> Result<Option<String>, Error> {
    let Some((_, does)) = main_only(id) else {
        return Ok(None);
    };
    let gate = Gate {
        does,
        instead: "message it what should change",
    };
    require_main(db, key, &gate, caller).map(Some)
}

/// Shell's one trailing newline off the value: the single `\r\n` or `\n` on the
/// end, nothing more (`"x\n\n"` keeps one newline). A secret setting never goes in argv, so its value is stdin.
fn strip_one_newline(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
}

/// The value on stdin, its one trailing newline dropped: a secret setting never goes in argv.
pub(super) fn stdin_value(ctx: &Ctx) -> Result<String, Error> {
    Ok(strip_one_newline(&ctx.inputs.stdin_text()?).to_owned())
}

/// `config get`: every setting, as the settings page draws them; secrets read null.
fn get(mut ctx: Ctx) -> Result<Output, Error> {
    let (db, key) = db_and_key(&mut ctx)?;
    let mut rows = settings(&lock(&db), &ctx.env, &key)?;
    if let Some(links) = ctx.rpc.as_ref().and_then(|rpc| rpc.links()) {
        rows.extend(crate::node::exec_setting::rows(&links, &lock(&db), &key)?);
        crate::config::layout::arrange(&mut rows);
    }
    json(&rows)
}

/// What only the main session does to the secrets overlord reads itself, behind the user's authorization.
const SECRET_GATE: Gate = Gate {
    does: "changes the secrets overlord reads itself",
    instead: "message it what should change",
};

/// A session's `config set|unset` of a secret row: the secret verbs' own path, not a settings write. The main
/// session alone passes, and only for the secrets overlord reads itself, with the user's authorization for this change
/// and outside the cooldown (`secrets::self_service`). None for the user's own shell, which keeps `secret set`.
fn secret_target<'a>(id: &'a str, caller: &Caller) -> Option<(Scope, &'a str, String)> {
    let (scope, name) = secret_row_id(id)?;
    Some((scope, name, proven_spawned(caller)?))
}

/// The row as `config get` shows it after a secret change: never the value.
fn secret_row(db: &Mutex<Db>, ctx: &Ctx, key: &str, id: &str) -> Result<Output, Error> {
    let row = setting(&lock(db), &ctx.env, key, id)?.ok_or_else(|| {
        Error::refused(format!("no setting {id}: overlord config get lists them"))
    })?;
    json(&row)
}

/// `config set` of a secret row as a session: the value from `--value` or `--stdin`, the main session's gate, then
/// the authorized, cooled-down write.
fn set_secret(
    ctx: &Ctx,
    db: &Mutex<Db>,
    key: &str,
    id: &str,
    target: (Scope, &str, String),
) -> Result<Output, Error> {
    let (scope, name, session) = target;
    require_main(db, key, &SECRET_GATE, &ctx.caller())?;
    let value = match value_source(ctx)? {
        Some(given) => given,
        None => stdin_value(ctx)?,
    };
    let asker = Asker {
        by: &session,
        now: ctx.now,
    };
    self_service::set(&lock(db), &ctx.env, scope, name, &value, asker)?;
    secret_row(db, ctx, key, id)
}

/// A write (`value` none: an unset) of a node's `nodes.exec.<node>` row, asked of the node through overlordd's uplinks:
/// its row, or none when `id` is no enrolled node's row. Refused where the verb has no uplinks (the CLI runs it through
/// overlordd).
fn node_exec_write(
    ctx: &Ctx,
    db: &Mutex<Db>,
    key: &str,
    id: &str,
    value: Option<&str>,
) -> Result<Option<crate::config::Setting>, Error> {
    use crate::node::exec_setting::{ROW_PREFIX, set, unset};
    if !id.starts_with(ROW_PREFIX) {
        return Ok(None);
    }
    let Some(links) = ctx.rpc.as_ref().and_then(|rpc| rpc.links()) else {
        return Err(Error::Unavailable(format!(
            "{id} is a node's own setting, written through overlordd's node uplinks: run `overlord config` against overlordd"
        )));
    };
    let db = lock(db);
    match value {
        Some(value) => set(&links, &db, key, id, value),
        None => unset(&links, &db, key, id),
    }
}

/// `config set`: exactly one of `--value` and `--stdin`, the value read, the main session's gate, then the write; the row.
fn set(mut ctx: Ctx) -> Result<Output, Error> {
    let (db, key) = db_and_key(&mut ctx)?;
    let id = ctx.args.str("id").unwrap_or_default().to_owned();
    if let Some(target) = secret_target(&id, &ctx.caller()) {
        return set_secret(&ctx, &db, &key, &id, target);
    }
    let written = value_to_set(&ctx, &db, &key, &id).and_then(|value| {
        let caller = main_gate(&db, &key, &id, &ctx.caller())?;
        let writer = Writer {
            caller: caller.as_deref(),
            ..Writer::default()
        };
        let row = match node_exec_write(&ctx, &db, &key, &id, Some(&value))? {
            Some(row) => row,
            None => set_setting(&lock(&db), &ctx.env, &key, &id, &value, ctx.now, &writer)?,
        };
        Ok((row, value))
    });
    record_setting_write(
        &db,
        &ctx,
        "setting.set",
        &id,
        written.as_ref().map_or_else(
            |e| (outcome_of(e), e.to_string()),
            |(row, value)| {
                (
                    "ok",
                    written_detail(row.secret, control_kind(&row.control), value),
                )
            },
        ),
    );
    let (row, _) = written?;
    json(&row)
}

/// The `web_audit` row one CLI `config set|unset` leaves, as the web path records the same write: `setting.set` or
/// `setting.unset` on the setting's id, so a later "who changed this, and when" has an answer. Nothing without an id:
/// the row names a setting. A secret row is not one (its own journal records it, `secrets::self_service`).
fn record_setting_write(
    db: &Mutex<Db>,
    ctx: &Ctx,
    verb: &str,
    id: &str,
    (outcome, detail): (&'static str, String),
) {
    if id.is_empty() {
        return;
    }
    let subject = ctx
        .caller()
        .claimed_session()
        .map_or_else(|| USER_PRINCIPAL.to_owned(), |s| format!("session:{s}"));
    audit(
        &lock(db),
        &AuditEntry {
            subject: Some(subject),
            verb: verb.to_owned(),
            target: Some(id.to_owned()),
            ip: None,
            outcome,
            detail: Some(detail),
        },
        ctx.now,
    );
}

/// A write's outcome as the audit reads it: `ok`, `refused` for a refusal, `error` for a crash.
fn outcome_of(e: &Error) -> &'static str {
    if e.is_refusal() { "refused" } else { "error" }
}

/// `--value`'s text, or none when `--stdin` is the source; exactly one of the two is given.
fn value_source(ctx: &Ctx) -> Result<Option<String>, Error> {
    let given = ctx.args.str("value").map(str::to_owned);
    if given.is_some() == ctx.args.flag("stdin") {
        return Err(Error::refused(
            "config set takes exactly one of --value and --stdin",
        ));
    }
    Ok(given)
}

/// The value `config set` writes: exactly one of `--value` and `--stdin`, a secret only from stdin, never in argv.
fn value_to_set(ctx: &Ctx, db: &Mutex<Db>, key: &str, id: &str) -> Result<String, Error> {
    let Some(given) = value_source(ctx)? else {
        return stdin_value(ctx);
    };
    if setting(&lock(db), &ctx.env, key, id)?.is_some_and(|row| row.secret) {
        return Err(Error::refused(format!(
            "{id} is a secret: pipe it with --stdin, never in argv"
        )));
    }
    Ok(given)
}

/// `config unset`: the main session's gate as for `set`, then the row's default back; the row.
fn unset(mut ctx: Ctx) -> Result<Output, Error> {
    let (db, key) = db_and_key(&mut ctx)?;
    let id = ctx.args.str("id").unwrap_or_default().to_owned();
    if let Some((scope, name, session)) = secret_target(&id, &ctx.caller()) {
        require_main(&db, &key, &SECRET_GATE, &ctx.caller())?;
        let asker = Asker {
            by: &session,
            now: ctx.now,
        };
        self_service::clear(&lock(&db), &ctx.env, scope, name, asker)?;
        return secret_row(&db, &ctx, &key, &id);
    }
    let written = main_gate(&db, &key, &id, &ctx.caller()).and_then(|caller| {
        let writer = Writer {
            caller: caller.as_deref(),
            ..Writer::default()
        };
        match node_exec_write(&ctx, &db, &key, &id, None)? {
            Some(row) => Ok(row),
            None => unset_setting(&lock(&db), &ctx.env, &key, &id, ctx.now, &writer),
        }
    });
    record_setting_write(
        &db,
        &ctx,
        "setting.unset",
        &id,
        written.as_ref().map_or_else(
            |e| (outcome_of(e), e.to_string()),
            |_| ("ok", String::new()),
        ),
    );
    let row = written?;
    json(&row)
}

/// `config models`: the catalog's models, sorted, as the settings page's model picker lists them.
async fn models(ctx: Ctx) -> Result<Output, Error> {
    let catalog = fetch_catalog(&ctx.env).await?;
    let names: Vec<String> = enabled_models(&catalog).into_keys().collect();
    Ok(Output::Json(serde_json::Value::from(names)))
}

#[cfg(test)]
mod tests {
    use super::strip_one_newline;

    #[test]
    fn strip_one_newline_removes_a_crlf_or_lf_and_only_one() {
        assert_eq!(strip_one_newline("x\r\n"), "x");
        assert_eq!(strip_one_newline("x\n"), "x");
        assert_eq!(strip_one_newline("x\n\n"), "x\n");
        assert_eq!(strip_one_newline("x\r"), "x\r");
        assert_eq!(strip_one_newline("x"), "x");
    }
}
