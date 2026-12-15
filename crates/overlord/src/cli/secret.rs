//! `overlord secret`, the host's sealed secrets. Host-wide, so no `--project`. Only `get`
//! and `env` print a value, and only to a pipe; no verb takes one in argv, and no usage error repeats its argv (the
//! group is quiet).

use std::fmt::Write as _;
use std::io::Read as _;

use overlord_core::exec::{COMMAND_NOT_FOUND, Call};
use overlord_core::state::{StateDir, iso};
use overlord_core::{Env, Error, Exec};
use overlord_db::Db;
use serde_json::{Map, Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::secrets::age::identity_path;
use crate::secrets::inventory::{Inventory, inventory};
use crate::secrets::self_service::{self, Action};
use crate::secrets::store::{EventKind, PutKind, PutOutcome, SecretStore, place, valid_name};
use crate::secrets::{CannotOpen, Scope};
use crate::shell::quote;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("secret list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("secret set", Handler::sync(|ctx| set(&ctx)))?;
    registry.set("secret get", Handler::sync(|ctx| get(&ctx)))?;
    registry.set("secret env", Handler::sync(|ctx| env_verb(&ctx)))?;
    registry.set("secret rm", Handler::sync(|ctx| rm(&ctx)))?;
    registry.set("secret import", Handler::sync(|ctx| import(&ctx)))?;
    registry.set("secret history", Handler::sync(|ctx| history(&ctx)))?;
    registry.set("secret authorize", Handler::sync(|ctx| authorize(&ctx)))?;
    registry.set("secret audit", Handler::sync(|ctx| audit(&ctx)))?;
    Ok(())
}

/// The `--scope` the parser already held to its choices.
fn scope_arg(ctx: &Ctx) -> Result<Scope, Error> {
    ctx.args
        .str("scope")
        .and_then(Scope::parse)
        .ok_or_else(|| Error::internal("--scope is required and held to its choices"))
}

fn name_arg(ctx: &Ctx) -> &str {
    ctx.args.str("name").unwrap_or("")
}

fn mask(hint: Option<&str>) -> String {
    hint.map_or_else(|| "••••••••".to_owned(), |hint| format!("••••{hint}"))
}

#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "an epoch timestamp in seconds: far below 2^53"
)]
fn when(ts: i64) -> String {
    iso(Some(ts as f64)).unwrap_or_default()
}

/// `list` as text: the key, then each scope's secrets with what is known about them. Without the refs file the MCP
/// consumers are unknown, so a secret nothing in overlord reads is never called unused.
fn list_text(inv: &Inventory) -> String {
    let key = &inv.key;
    let recipient = if key.recipient.is_empty() {
        "no recipient"
    } else {
        key.recipient.as_str()
    };
    let mut lines = vec![format!("key  {} · {} · {recipient}", key.path, key.state)];
    let nobody = if inv.refs {
        "unused"
    } else {
        "unknown: no mcp-secret-refs.json"
    };
    for scope in Scope::ALL {
        let mine: Vec<_> = inv.secrets.iter().filter(|s| s.scope == scope).collect();
        if mine.is_empty() {
            continue;
        }
        lines.push(scope.name().to_owned());
        for s in mine {
            let value = if s.stored {
                mask(s.hint.as_deref())
            } else {
                "not set".to_owned()
            };
            let rotated = s.rotated_ts.map_or_else(String::new, |ts| {
                format!(
                    "  rotated {} by {}",
                    when(ts),
                    s.rotated_by.as_deref().unwrap_or("?")
                )
            });
            let read = s
                .last_read_ts
                .map_or_else(String::new, |ts| format!("  read {}", when(ts)));
            let users: Vec<String> = s
                .used_by
                .iter()
                .map(|u| format!("{} ({})", u.consumer, u.via))
                .chain(
                    s.scope_wide
                        .iter()
                        .map(|server| format!("{server} (whole scope)")),
                )
                .collect();
            let users = if users.is_empty() {
                nobody.to_owned()
            } else {
                users.join(", ")
            };
            lines.push(format!("  {}  {value}{rotated}{read}  {users}", s.name));
        }
    }
    lines.join("\n")
}

fn to_json(value: impl serde::Serialize) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(Error::internal)
}

/// `secret list`: the key, and every stored or referenced secret; never a value.
fn list(ctx: &Ctx) -> Result<Output, Error> {
    let inv = inventory(ctx.db()?, &ctx.env)?;
    if !ctx.args.flag("json") {
        return Ok(Output::Text(list_text(&inv)));
    }
    Ok(Output::Json(json!({
        "key": to_json(&inv.key)?,
        "secrets": to_json(&inv.secrets)?,
    })))
}

/// The value from a terminal, without echo: what is typed up to Enter (Ctrl-D too); Ctrl-C cancels. The terminal is
/// restored however the input ends, a failed read included.
pub(crate) fn prompt_hidden(label: &str) -> Result<String, Error> {
    use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr};
    use std::io::Write as _;
    let stdin = std::io::stdin();
    let saved = tcgetattr(&stdin).map_err(Error::internal)?;
    let mut raw = saved.clone();
    raw.local_modes
        .remove(LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG);
    raw.special_codes[SpecialCodeIndex::VMIN] = 1;
    raw.special_codes[SpecialCodeIndex::VTIME] = 0;
    let mut stderr = std::io::stderr();
    let _ = stderr.write_all(label.as_bytes());
    let _ = stderr.flush();
    tcsetattr(&stdin, OptionalActions::Now, &raw).map_err(Error::internal)?;
    let typed = edit_hidden(stdin.lock().bytes());
    let restored = tcsetattr(&stdin, OptionalActions::Now, &saved);
    let _ = stderr.write_all(b"\n");
    restored.map_err(Error::internal)?;
    typed
}

/// The raw terminal's bytes as the value typed: up to Enter or Ctrl-D; backspace drops one whole UTF-8 character;
/// Ctrl-C cancels; a failed read is the error; what is kept must be UTF-8.
fn edit_hidden(bytes: impl Iterator<Item = std::io::Result<u8>>) -> Result<String, Error> {
    let mut typed: Vec<u8> = Vec::new();
    for byte in bytes {
        match byte? {
            b'\r' | b'\n' | 0x04 => break,
            0x03 => return Err(Error::refused("cancelled")),
            0x7f | 0x08 => {
                // One character back: drop the UTF-8 continuation bytes with their main session byte.
                while typed.pop().is_some_and(|b| b & 0xC0 == 0x80) {}
            }
            other => typed.push(other),
        }
    }
    String::from_utf8(typed).map_err(|_| Error::refused("the value typed is not UTF-8"))
}

/// The value `set` stores: stdin whole, one trailing newline off; from a terminal, prompted without echo.
fn read_value(inputs: &super::Inputs, scope: Scope, name: &str) -> Result<String, Error> {
    if inputs.stdin_is_tty() {
        return prompt_hidden(&format!("value for {} (not echoed): ", place(scope, name)));
    }
    let bytes = inputs.stdin()?;
    let text = String::from_utf8(bytes).map_err(|_| {
        Error::refused(format!(
            "{}: the value on stdin is not UTF-8",
            place(scope, name)
        ))
    })?;
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(&text);
    Ok(text.to_owned())
}

/// `secret set`: the value read from stdin, sealed and stored; never in argv.
fn set(ctx: &Ctx) -> Result<Output, Error> {
    let scope = scope_arg(ctx)?;
    let name = valid_name(name_arg(ctx))?;
    let value = read_value(&ctx.inputs, scope, name)?;
    let store = SecretStore::new(ctx.db()?, &ctx.env);
    let result = match store.put(scope, name, &value, ctx.now, PutKind::Set, false)? {
        PutOutcome::Added => "set",
        PutOutcome::Unchanged => "unchanged",
        _ => "rotated",
    };
    Ok(Output::Json(json!({
        "hint": store.stored_one(scope, name)?.and_then(|row| row.hint),
        "name": name,
        "result": result,
        "scope": scope.name(),
    })))
}

/// Where `get` and `env` write: their stdout unless it is a terminal; refusals go to stderr.
#[derive(Debug, Default)]
pub struct RawIo {
    pub stdout_is_tty: bool,
    pub out: String,
    pub err: String,
}

const TERMINAL: &str =
    "stdout is a terminal, and a value is never printed to one; pipe it (… | cat) or eval it";

/// Which secrets `env` exports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Names {
    /// The whole scope: no read is recorded, as it says nothing about which secret a server uses.
    All,
    Listed(Vec<String>),
}

/// What [`get_or_env`] prints: `get` one value bare, `env` `export` lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawVerb {
    Get(String),
    Env(Names),
}

impl RawVerb {
    fn word(&self) -> &'static str {
        match self {
            RawVerb::Get(_) => "get",
            RawVerb::Env(_) => "env",
        }
    }

    /// The names the caller gave; none for the whole scope.
    fn listed(&self) -> Option<&[String]> {
        match self {
            RawVerb::Get(name) => Some(std::slice::from_ref(name)),
            RawVerb::Env(Names::Listed(names)) => Some(names),
            RawVerb::Env(Names::All) => None,
        }
    }
}

/// `names` once each, in order.
fn deduplicated(names: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for name in names {
        if !seen.contains(name) {
            seen.push(name.clone());
        }
    }
    seen
}

/// What `verb` prints for the opened `values`.
fn rendered(verb: &RawVerb, values: &[(String, String)]) -> String {
    match verb {
        RawVerb::Get(_) => values
            .first()
            .map_or_else(String::new, |(_, value)| value.clone()),
        RawVerb::Env(_) => values.iter().fold(String::new(), |mut out, (name, value)| {
            let _ = writeln!(out, "export {name}={}", quote(value));
            out
        }),
    }
}

/// `get` and `env` alike: every secret is opened before anything is printed, so a miss leaves stdout empty. Exit 1
/// not set, 2 cannot open or stdout a terminal; the refusal names `scope/NAME` on stderr.
pub fn get_or_env(
    verb: &RawVerb,
    db_of: impl FnOnce() -> Result<Db, Error>,
    env: &Env,
    scope: Scope,
    now: f64,
    io: &mut RawIo,
) -> Result<i32, Error> {
    let mut say = |text: &str| {
        io.err.push_str("overlord secret ");
        io.err.push_str(verb.word());
        io.err.push_str(": ");
        io.err.push_str(text);
        io.err.push('\n');
    };
    if io.stdout_is_tty {
        say(TERMINAL);
        return Ok(2);
    }
    if let Some(names) = verb.listed()
        && let Some(e) = names.iter().find_map(|name| valid_name(name).err())
    {
        say(e.message());
        return Ok(1);
    }
    let db = db_of()?;
    let store = SecretStore::new(&db, env);
    let wanted: Vec<String> = match verb.listed() {
        None => store
            .stored(Some(scope))?
            .into_iter()
            .map(|row| row.name)
            .collect(),
        Some(names) => deduplicated(names),
    };
    let mut rows = Vec::new();
    let mut missing = Vec::new();
    for name in &wanted {
        match store.stored_one(scope, name)? {
            Some(row) => rows.push(row),
            None => missing.push(place(scope, name)),
        }
    }
    if !missing.is_empty() {
        say(&format!("{} not set", missing.join(", ")));
        return Ok(1);
    }
    let mut values = Vec::new();
    for row in &rows {
        match store.open(row) {
            Ok(value) => values.push((row.name.clone(), value)),
            Err(CannotOpen(why)) => {
                say(&format!(
                    "{} cannot be opened: {why}",
                    place(scope, &row.name)
                ));
                return Ok(2);
            }
        }
    }
    io.out.push_str(&rendered(verb, &values));
    if verb.listed().is_some() {
        // This handle closes with the verb: the stamp may drop its lock wait.
        for (name, _) in &values {
            store.mark_read(scope, name, now);
        }
    }
    Ok(0)
}

fn open_db(env: &Env) -> Result<Db, Error> {
    Db::open(&overlord_db::path_in(StateDir::resolve(env)?.path()), env)
}

fn raw(verb: &RawVerb, ctx: &Ctx) -> Result<Output, Error> {
    let mut io = RawIo {
        stdout_is_tty: rustix::termios::isatty(std::io::stdout()),
        ..RawIo::default()
    };
    let code = get_or_env(
        verb,
        || open_db(&ctx.env),
        &ctx.env,
        scope_arg(ctx)?,
        ctx.now,
        &mut io,
    )?;
    Ok(Output::Raw {
        out: io.out,
        err: io.err,
        code,
    })
}

/// `secret get`: the value on stdout with no trailing newline; 1 not set, 2 cannot open or a terminal.
fn get(ctx: &Ctx) -> Result<Output, Error> {
    raw(&RawVerb::Get(name_arg(ctx).to_owned()), ctx)
}

/// `secret env`: one `export NAME='…'` line per secret, for `eval`.
fn env_verb(ctx: &Ctx) -> Result<Output, Error> {
    let listed: Vec<String> = ctx.args.strs("env").unwrap_or_default().to_vec();
    let all = ctx.args.flag("all");
    if all != listed.is_empty() {
        return Ok(Output::Raw {
            out: String::new(),
            err: "overlord secret env: give --env NAME (repeatable) or --all, not both\n"
                .to_owned(),
            code: 2,
        });
    }
    raw(
        &RawVerb::Env(if all {
            Names::All
        } else {
            Names::Listed(listed)
        }),
        ctx,
    )
}

/// `secret rm`: delete a secret; its history stays.
fn rm(ctx: &Ctx) -> Result<Output, Error> {
    let scope = scope_arg(ctx)?;
    let name = valid_name(name_arg(ctx))?;
    if !SecretStore::new(ctx.db()?, &ctx.env).remove(scope, name, ctx.now)? {
        return Err(Error::refused(format!("{} not set", place(scope, name))));
    }
    Ok(Output::Json(json!({
        "name": name,
        "result": "deleted",
        "scope": scope.name(),
    })))
}

/// `sops` exited non-zero or printed no JSON object: exit 2, as a failed tool.
fn sops_failed(message: String) -> Error {
    Error::refused_with(message, 2)
}

/// `sops -d` to JSON through a pipe: its stdout, or a failure with the first 200 characters of its stderr. A sops that
/// never answers (a key session waiting on a prompt) is killed at the run's timeout, never waited on.
fn sops_decrypt(exec: &dyn Exec, env: &Env, file: &str) -> Result<String, Error> {
    // `backup.identity` may live in overlordd.json, which sops never reads: hand it the same file.
    let call = Call::new(["sops", "-d", "--output-type", "json", file]).env_add(
        "SOPS_AGE_KEY_FILE",
        identity_path(env, None)?.to_string_lossy(),
    );
    let ran = exec.run(&call);
    // sops is exec'd directly, so 127 is the runner's own answer for a binary it could not start.
    if ran.code == COMMAND_NOT_FOUND && !ran.timed_out && ran.out.is_empty() {
        return Err(sops_failed(format!(
            "sops not runnable: {}",
            ran.err.trim()
        )));
    }
    if ran.code != 0 || ran.timed_out {
        let why = if ran.timed_out {
            "timed out".to_owned()
        } else {
            ran.err.trim().chars().take(200).collect()
        };
        return Err(sops_failed(format!("sops -d {file} failed: {why}")));
    }
    Ok(ran.out)
}

/// `secret import`: bring a sops file in, per key added / unchanged / differs / unreadable / skipped; a stored value
/// is kept unless `overwrite`.
pub fn import_secrets(
    db: &Db,
    env: &Env,
    exec: &dyn Exec,
    scope: Scope,
    file: &str,
    overwrite: bool,
    now: f64,
) -> Result<Value, Error> {
    let out = sops_decrypt(exec, env, file)?;
    let Ok(Value::Object(doc)) = serde_json::from_str::<Value>(&out) else {
        return Err(sops_failed(format!("sops -d {file}: not a JSON object")));
    };
    let store = SecretStore::new(db, env);
    let mut keys = Vec::new();
    for (name, value) in doc {
        let outcome = match value.as_str() {
            None => "skipped",
            Some(value) => match store.put(scope, &name, value, now, PutKind::Import, overwrite) {
                Ok(outcome) => match outcome {
                    PutOutcome::Added => "added",
                    PutOutcome::Rotated => "rotated",
                    PutOutcome::Unchanged => "unchanged",
                    PutOutcome::Differs => "differs",
                    PutOutcome::Unreadable => "unreadable",
                },
                Err(e) if e.is_refusal() => "skipped",
                Err(e) => return Err(e),
            },
        };
        let mut key = Map::new();
        key.insert("name".to_owned(), Value::from(name));
        key.insert("outcome".to_owned(), Value::from(outcome));
        keys.push(Value::Object(key));
    }
    Ok(json!({ "keys": keys, "scope": scope.name() }))
}

fn import(ctx: &Ctx) -> Result<Output, Error> {
    // The sops file is the one the client named: relative to its working directory.
    let file = match ctx.args.str("file") {
        Some(file) if !file.is_empty() => ctx.inputs.client_path(file)?,
        _ => String::new(),
    };
    Ok(Output::Json(import_secrets(
        ctx.db()?,
        &ctx.env,
        ctx.exec.as_ref(),
        scope_arg(ctx)?,
        &file,
        ctx.args.flag("overwrite"),
        ctx.now,
    )?))
}

/// `secret history`: the journal, newest first; never a value.
fn history(ctx: &Ctx) -> Result<Output, Error> {
    let name = ctx.args.str("name").map(valid_name).transpose()?;
    let scope = ctx.args.str("scope").and_then(Scope::parse);
    let found = SecretStore::new(ctx.db()?, &ctx.env).events(scope, name)?;
    if ctx.args.flag("json") {
        return Ok(Output::Json(to_json(&found)?));
    }
    Ok(Output::Text(
        found
            .iter()
            .map(|e| {
                let hint = if e.kind == EventKind::Delete {
                    "-".to_owned()
                } else {
                    mask(e.hint.as_deref())
                };
                format!(
                    "{}  {}/{}  {}  {}  {hint}",
                    when(e.ts),
                    e.scope,
                    e.name,
                    e.kind.name(),
                    e.by
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}

/// `secret authorize`: the user lets the main session make one change to one of the secrets overlord reads itself
/// (`config set` of the secret's row, or with `--clear` its `config unset`). The change spends it.
fn authorize(ctx: &Ctx) -> Result<Output, Error> {
    let scope = scope_arg(ctx)?;
    let name = valid_name(name_arg(ctx))?;
    let action = if ctx.args.flag("clear") {
        Action::Clear
    } else {
        Action::Set
    };
    let granted = self_service::authorize(
        ctx.db()?,
        &ctx.env,
        scope,
        name,
        action,
        "the user",
        ctx.now,
    )?;
    Ok(Output::Json(to_json(granted)?))
}

/// `secret audit`: every change the main session tried, newest first; never a value.
fn audit(ctx: &Ctx) -> Result<Output, Error> {
    let entries = self_service::audit(ctx.db()?)?;
    if ctx.args.flag("json") {
        return Ok(Output::Json(to_json(&entries)?));
    }
    Ok(Output::Text(
        entries
            .iter()
            .map(|e| {
                format!(
                    "{}  {}/{}  {}  {}  by {}  authorized by {}  {}",
                    when(e.ts),
                    e.scope,
                    e.name,
                    e.action,
                    e.outcome,
                    e.by,
                    e.authorized_by.as_deref().unwrap_or("-"),
                    e.detail
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::edit_hidden;

    fn typed(bytes: &[u8]) -> Result<String, String> {
        edit_hidden(bytes.iter().map(|b| Ok(*b))).map_err(|e| e.message().to_owned())
    }

    #[test]
    fn enter_or_ctrl_d_ends_the_value_and_what_follows_is_not_read() {
        assert_eq!(typed(b"abc\rzz"), Ok("abc".to_owned()));
        assert_eq!(typed(b"abc\nzz"), Ok("abc".to_owned()));
        assert_eq!(typed(b"abc\x04zz"), Ok("abc".to_owned()));
        assert_eq!(typed(b"abc"), Ok("abc".to_owned()));
    }

    #[test]
    fn ctrl_c_cancels_whatever_was_typed() {
        assert_eq!(typed(b"abc\x03\r"), Err("cancelled".to_owned()));
    }

    #[test]
    fn backspace_drops_one_whole_character_and_nothing_at_the_start() {
        assert_eq!(typed("aé\x7f\r".as_bytes()), Ok("a".to_owned()));
        assert_eq!(typed("a😀\x08b\r".as_bytes()), Ok("ab".to_owned()));
        assert_eq!(typed(b"\x7f\x7fx\r"), Ok("x".to_owned()));
    }

    #[test]
    fn a_value_that_is_not_utf8_is_refused() {
        assert_eq!(
            typed(b"\xff\r"),
            Err("the value typed is not UTF-8".to_owned())
        );
    }

    #[test]
    fn a_failed_read_is_the_error() {
        let bytes = [Ok(b'a'), Err(std::io::Error::other("tty gone"))].into_iter();
        assert!(
            edit_hidden(bytes)
                .unwrap_err()
                .message()
                .contains("tty gone")
        );
    }
}
