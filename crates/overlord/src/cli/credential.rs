//! `overlord credential search|run|get` and `overlord vault unlock|lock`: the tools `search_credential`,
//! `with_credentials`, `get_credential`, `unlock_vault` and `lock_vault` (design art-kteplztg). An unlock window is held
//! by a vault node, which the user opens with Touch ID or from an SSH login; the central only asks it
//! ([`crate::node::link::Links::vault_call`]), runs a command with the values filled ([`crate::vault::run`]), or gives a
//! value to the calling session's agent as a `$$SECn$$` its bash fills (`get_credential`, taken back when the window
//! closes). The callers: the user, and the sessions whose role uses the provider ([`crate::roles::vault_providers`]);
//! any other is refused `role_denied`.
//!
//! A window is workspace-wide: every allowed caller finds and reads through it until it closes.
//!
//! Writing (ticket `vault-write-tool`): `credential capture` (`capture_secret`) keeps a value a session's script read
//! (a page in its browser) under a handle ([`crate::vault::capture`]); `credential create` (`create_credential`) asks
//! the window's node to create one item from handles and values the user pastes on the Mac, after a Touch ID approval
//! there. Create only: never an update, never a delete.
//!
//! Every call leaves a `web_audit` row (`vault.search`, `vault.use`, `vault.unlock`, `vault.lock`, `vault.get`,
//! `vault.capture`, `vault.create`): the refs, the command, its directory, the labels and how it ended, through the
//! cleaner; never a value.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::clean::{Cleaner, output_transform};
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_db::Db;
use overlord_node_proto::vault::{
    APPROVE_WITHIN_S, FieldKind, ItemCategory, NewField, Provider, UNLOCK_WITHIN_S, VaultAnswer,
    VaultCall, VaultRefusal, WINDOW_MAX_S, WINDOW_MIN_S,
};
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::audit::{AuditEntry, audit};
use crate::caller::{Gate, profile_in, require_session};
use crate::node::link::{Links, LiveNode};
use crate::node::registry::{self, NodeState};
use crate::profile::Role;
use crate::rpc::backend::{Backend, SecretCommand};
use crate::store::stored::stored_text;
use crate::swarm::panes::{session_dir, session_home};
use crate::vault::route::{NODE_PREFERENCE_SETTING, choose_unlock_node, preference_of};
use crate::vault::run::{Run, TIMEOUT_DEFAULT_S, TIMEOUT_MAX_S};
use crate::vault::template::{
    COMMAND_REFUSAL, Template, check_reason, command_names_ref, parse_entry, parse_provider,
    refs_of,
};
use crate::vault::{CentralWindow, Registered};

/// How long a find or a read waits for the node.
pub const READ_WITHIN: Duration = Duration::from_secs(60);

/// How long `vault unlock` waits for the node: Touch ID, then the password sheet, each up to [`UNLOCK_WITHIN_S`], then
/// a minute for the sign-in.
fn unlock_within() -> Duration {
    Duration::from_secs(u64::from(UNLOCK_WITHIN_S) * 2 + 60)
}
/// The window `vault unlock` opens when the caller names no duration, in seconds: an hour.
pub const WINDOW_DEFAULT_S: u32 = 3600;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("credential search", Handler::async_fn(search_verb))?;
    registry.set("credential run", Handler::async_fn(run_verb))?;
    registry.set("credential get", Handler::async_fn(get_verb))?;
    registry.set("credential capture", Handler::async_fn(capture_verb))?;
    registry.set("credential create", Handler::async_fn(create_verb))?;
    registry.set("vault unlock", Handler::async_fn(unlock_verb))?;
    registry.set("vault lock", Handler::async_fn(lock_verb))
}

const GATE: Gate = Gate {
    does: "uses the vault",
    instead: "a builder or the main session opens a window with unlock_vault, then uses search_credential, get_credential and with_credentials",
};

/// Who calls a vault verb and which providers it may use.
struct Allowance {
    /// The asking session; none for the user.
    session: Option<String>,
    /// Its role's providers ([`crate::roles::vault_providers`]); every one for the user.
    providers: Vec<Provider>,
    /// Its role's name, for a refusal.
    role: String,
}

impl Allowance {
    /// The caller: the asking session, or `user`.
    fn caller(&self) -> String {
        self.session
            .clone()
            .unwrap_or_else(|| USER_PRINCIPAL.to_owned())
    }

    /// Refused `role_denied` when its role does not use `provider`.
    fn require(&self, provider: Provider) -> Result<(), Error> {
        if self.providers.contains(&provider) {
            return Ok(());
        }
        Err(Error::refused(format!(
            "role_denied: {} is a {} session, whose role does not use {} (it uses {})",
            self.caller(),
            self.role,
            provider.as_str(),
            self.providers
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }
}

/// The caller and the providers it may use: refused `role_denied` for a session whose role uses none (a built-in
/// other than builder and main, a custom role whose row names none).
fn allowance(k: &Keyed) -> Result<Allowance, Error> {
    if k.caller.claimed_session().is_none() {
        return Ok(Allowance {
            session: None,
            providers: Provider::ALL.to_vec(),
            role: USER_PRINCIPAL.to_owned(),
        });
    }
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    let role = Role::of(profile_in(&k.db(), &k.key, &session)?);
    // A custom role (`crate::roles`) uses the providers its row names, whatever its placement's built-in.
    let custom = crate::roles::session_role(&k.db(), &k.key, &session)?;
    let providers = crate::roles::vault_providers(role, custom.as_ref());
    let name = custom
        .as_ref()
        .map_or(role.name(), |c| c.name.as_str())
        .to_owned();
    if providers.is_empty() {
        return Err(Error::refused(format!(
            "role_denied: {session} is a {name} session, and only builders, the main session and the custom roles that use the vault use it"
        )));
    }
    Ok(Allowance {
        session: Some(session),
        providers,
        role: name,
    })
}

/// overlordd's node uplinks: the verbs run there alone.
fn links(ctx: &Ctx) -> Result<Arc<Links>, Error> {
    ctx.rpc()?.links().ok_or_else(|| {
        Error::Unavailable(
            "no node uplinks in this process: the verb runs on overlordd, through POST /api/verb"
                .to_owned(),
        )
    })
}

/// One `web_audit` row of a vault verb: its detail through the cleaner.
fn audit_vault(
    k: &Keyed,
    cleaner: &Cleaner,
    now: f64,
    verb: &str,
    target: Option<String>,
    ran: Result<(), &Error>,
    detail: &Value,
) {
    let outcome = match ran {
        Ok(()) => "ok",
        Err(e) if e.is_refusal() => "refused",
        Err(_) => "error",
    };
    let mut detail = detail.clone();
    if let (Err(e), Value::Object(fields)) = (ran, &mut detail) {
        fields.insert("error".to_owned(), json!(e.message()));
    }
    audit(
        &k.db(),
        &AuditEntry {
            subject: Some(
                k.caller
                    .claimed_session()
                    .map_or_else(|| USER_PRINCIPAL.to_owned(), |s| format!("session:{s}")),
            ),
            verb: verb.to_owned(),
            target,
            ip: None,
            outcome,
            detail: Some(cleaner.clean(&detail.to_string())),
        },
        now,
    );
}

/// A node's refusal of a vault call, in words naming the node.
pub fn refusal_text(node: &str, provider: Provider, code: VaultRefusal, detail: &str) -> String {
    match code {
        VaultRefusal::Cancelled => format!("the unlock on {node} was cancelled"),
        VaultRefusal::TimedOut => format!("no answer on {node} in time"),
        VaultRefusal::SignInFailed => {
            format!(
                "{node} could not sign in to {}: {detail}",
                provider.as_str()
            )
        }
        VaultRefusal::Unavailable => {
            format!("{node} cannot open {} now: {detail}", provider.as_str())
        }
        VaultRefusal::BadRef | VaultRefusal::Invalid => {
            format!("{node} refused: {}: {detail}", code.as_str())
        }
        VaultRefusal::Blacklisted => {
            format!(
                "{node} keeps that item out of reach of every session (its blacklist): {detail}"
            )
        }
        VaultRefusal::NoWindow => format!(
            "no {} window is open on {node} any more: call unlock_vault again",
            provider.as_str()
        ),
        VaultRefusal::Denied
        | VaultRefusal::NoGrant
        | VaultRefusal::OutOfScope
        | VaultRefusal::Exhausted
        | VaultRefusal::Busy => format!("{node} refused: {}: {detail}", code.as_str()),
        VaultRefusal::Rekey => format!(
            "{node} needs its vault set up again (the enrolled fingers changed): the user runs the Mac's vault setup, then unlock_vault again"
        ),
        VaultRefusal::Exists => format!("{node} refused: {detail}"),
    }
}

/// A node's refusal of a window call, its code first (`cancelled: …`), cleaned.
fn window_refusal(
    cleaner: &Cleaner,
    node: &str,
    provider: Provider,
    code: VaultRefusal,
    detail: &str,
) -> Error {
    Error::refused(cleaner.clean(&format!(
        "{}: {}",
        code.as_str(),
        refusal_text(node, provider, code, detail)
    )))
}

/// An answer the call did not ask for.
fn unexpected(node: &str, answer: &VaultAnswer) -> Error {
    let kind = match answer {
        VaultAnswer::Found { .. } => "found",
        VaultAnswer::Created { .. } => "created",
        VaultAnswer::Resolved { .. } => "resolved",
        VaultAnswer::Refused { .. } => "refused",
        VaultAnswer::Unlocked { .. } => "unlocked",
        VaultAnswer::Locked { .. } => "locked",
        VaultAnswer::WindowClosed { .. } => "window_closed",
        VaultAnswer::Granted { .. } => "granted",
        VaultAnswer::Revoked { .. } => "revoked",
        VaultAnswer::Closed { .. } => "closed",
    };
    Error::internal(format!(
        "node {node} answered {kind}, which this call does not take"
    ))
}

/// The nodes an unlock may go to: every node linked since overlordd started (a revoked one is unlinked), and every
/// enrolled node that has not linked, offline.
fn routable(db: &Db, links: &Links) -> Result<Vec<LiveNode>, Error> {
    let mut nodes = links.live();
    let unlinked: Vec<LiveNode> = registry::list(db)?
        .into_iter()
        .filter(|view| view.state == NodeState::Enrolled && !nodes.iter().any(|n| n.id == view.id))
        .map(|view| LiveNode {
            id: view.id,
            name: view.name,
            online: false,
            hello: None,
            load: None,
            load_ts: None,
            on_central_release: true,
        })
        .collect();
    nodes.extend(unlinked);
    Ok(nodes)
}

/// Find refs through the open windows: refs only.
async fn search_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let query = ctx.required("query")?.to_owned();
    let found = search(&links, &k, &query).await;
    let detail = json!({
        "query": query,
        "node": found.as_ref().ok().map(|f| f.nodes.join(",")),
        "items": found.as_ref().ok().and_then(|f| f.answer.get("items").and_then(Value::as_array).map(Vec::len)),
    });
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.search",
        found.as_ref().ok().map(|f| f.target.clone()),
        found.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(found?.answer))
}

/// What a search found, and where: the windows' providers, and the nodes asked.
struct Searched {
    answer: Value,
    target: String,
    nodes: Vec<String>,
}

/// Find through every open window of a provider the caller's role uses; refused when none is open.
async fn search(links: &Links, k: &Keyed, query: &str) -> Result<Searched, Error> {
    let allowed = allowance(k)?;
    let session = allowed.caller();
    let windows: Vec<CentralWindow> = allowed
        .providers
        .iter()
        .filter_map(|p| links.window_node(*p))
        .collect();
    if windows.is_empty() {
        return Err(Error::refused(
            "no_window: no vault window is open on an online node: call unlock_vault first",
        ));
    }
    search_windows(links, &session, &windows, query).await
}

/// `find` on each of `windows`' nodes: every item found, in the windows' order.
async fn search_windows(
    links: &Links,
    session: &str,
    windows: &[CentralWindow],
    query: &str,
) -> Result<Searched, Error> {
    let mut items = Vec::new();
    for window in windows {
        let call = VaultCall::Find {
            provider: window.info.provider,
            query: query.to_owned(),
            session: session.to_owned(),
        };
        match links.vault_call(&window.node, call, READ_WITHIN).await? {
            VaultAnswer::Found { items: found } => items.extend(found),
            VaultAnswer::Refused { code, detail } => {
                return Err(window_refusal(
                    &links.vault.cleaner,
                    &window.node_name,
                    window.info.provider,
                    code,
                    &detail,
                ));
            }
            other => return Err(unexpected(&window.node_name, &other)),
        }
    }
    let providers: Vec<&str> = windows.iter().map(|w| w.info.provider.as_str()).collect();
    Ok(Searched {
        answer: json!({ "windows": providers, "items": items }),
        target: providers.join(","),
        nodes: windows.iter().map(|w| w.node_name.clone()).collect(),
    })
}

/// Refused when `command` names a ref or holds a value handed out, or runs a program that re-encodes or reshapes its
/// output ([`output_transform`]): the cleaner masks literal forms of a value only. Dumping the whole environment
/// (`env`, `printenv`) is allowed: the value it prints is a literal form, masked.
pub fn check_command(command: &str, cleaner: &Cleaner) -> Result<(), Error> {
    if command_names_ref(command) || cleaner.holds_value(command) {
        return Err(Error::refused(COMMAND_REFUSAL));
    }
    if let Some(program) = output_transform(command) {
        return Err(Error::refused(format!(
            "with_credentials runs a command that uses the values, and masks its output only where they appear in a \
             literal form: a command that re-encodes or reshapes output is refused ({program}); drop it and let the \
             program use the value directly"
        )));
    }
    Ok(())
}

/// The run the options describe, before its window and values: refused for a malformed entry or timeout.
fn run_of(ctx: &Ctx, cwd: PathBuf) -> Result<Run, Error> {
    let entries = |key: &str| -> Result<Vec<(String, Template)>, Error> {
        ctx.args
            .strs(key)
            .unwrap_or_default()
            .iter()
            .map(|entry| parse_entry(entry, key).map_err(Error::refused))
            .collect()
    };
    let timeout = ctx
        .args
        .int("timeout")
        .unwrap_or(i64::try_from(TIMEOUT_DEFAULT_S).unwrap_or(300));
    let timeout_s = u64::try_from(timeout)
        .ok()
        .filter(|s| (1..=TIMEOUT_MAX_S).contains(s))
        .ok_or_else(|| {
            Error::refused(format!(
                "timeout {timeout}: it is 1 to {TIMEOUT_MAX_S} seconds"
            ))
        })?;
    Ok(Run {
        command: ctx.required("command")?.to_owned(),
        env: entries("env")?,
        files: entries("file")?,
        stdin: ctx
            .args
            .str("stdin")
            .map(Template::parse)
            .transpose()
            .map_err(Error::refused)?,
        cwd,
        timeout: Duration::from_secs(timeout_s),
    })
}

/// Where the run goes: `cwd` as given (absolute), else the calling session's own directory ([`run_home`]), else the
/// client's directory.
enum RunDir {
    At(PathBuf),
    SessionHome(String),
}

fn run_dir(ctx: &Ctx, session: Option<String>) -> Result<RunDir, Error> {
    if let Some(cwd) = ctx.args.str("cwd") {
        let path = PathBuf::from(cwd);
        if !path.is_absolute() {
            return Err(Error::refused(format!(
                "cwd {cwd}: an absolute directory on the central"
            )));
        }
        return Ok(RunDir::At(path));
    }
    if let Some(session) = session {
        return Ok(RunDir::SessionHome(session));
    }
    ctx.inputs
        .cwd()
        .map(RunDir::At)
        .map_err(|_| Error::refused("no directory to run in: give cwd"))
}

/// The directory on the central a `with_credentials` of `session` runs in when it names none: the session's own
/// ([`session_home`]) when the central hosts it; for a session placed on a node, whose directory is its replica on
/// that node and no path here, the one the central keeps for it by name ([`session_dir`]), so its command runs at all.
async fn run_home(
    rpc: &dyn Backend,
    session: &str,
    env: &overlord_core::Env,
) -> Result<PathBuf, Error> {
    if rpc.node_of(session).is_some() {
        return session_dir(
            session,
            overlord_core::state::StateDir::resolve(env)?.path(),
        );
    }
    session_home(rpc, session, env).await
}

/// Run one command with values filled.
async fn run_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let rpc = ctx.rpc()?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let command = ctx.required("command")?.to_owned();
    let mut detail = json!({
        "command": command,
        "cwd": ctx.args.str("cwd"),
        "env": names_of(ctx.args.strs("env")),
        "file": names_of(ctx.args.strs("file")),
        "stdin": ctx.args.str("stdin").is_some(),
        "timeout_s": ctx.args.int("timeout"),
    });
    let env = ctx.env.clone();
    let prepared = match allowance(&k) {
        Ok(allowed) => {
            let cwd = match run_dir(&ctx, allowed.session.clone()) {
                Ok(RunDir::At(path)) => Ok(path),
                Ok(RunDir::SessionHome(session)) => run_home(rpc.as_ref(), &session, &env).await,
                Err(e) => Err(e),
            };
            cwd.and_then(|cwd| run_of(&ctx, cwd))
                .map(|run| (allowed, run))
        }
        Err(e) => Err(e),
    };
    drop(ctx);
    let ran = match prepared {
        Ok((allowed, run)) => use_credentials(&links, run, &allowed, &env, &mut detail).await,
        Err(e) => Err(e),
    };
    if let (Ok(ran), Value::Object(fields)) = (&ran, &mut detail) {
        fields.insert("exit_code".to_owned(), json!(ran["exit_code"]));
        fields.insert("signal".to_owned(), json!(ran["signal"]));
        fields.insert("timed_out".to_owned(), json!(ran["timed_out"]));
    }
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.use",
        detail
            .get("window")
            .and_then(Value::as_str)
            .map(str::to_owned),
        ran.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(ran?))
}

/// The variable names of `NAME=<template>` entries, never their templates' text beyond the name.
fn names_of(entries: Option<&[String]>) -> Vec<String> {
    entries
        .unwrap_or_default()
        .iter()
        .map(|e| {
            e.split_once('=')
                .map_or(e.as_str(), |(name, _)| name)
                .to_owned()
        })
        .collect()
}

/// [`run_verb`]'s work once `run` is read: check, read the refs through the open window of their provider, run with
/// `env` (overlordd's) less the vault's variables. `detail` gains the window, node, refs and cwd.
async fn use_credentials(
    links: &Links,
    run: Run,
    allowed: &Allowance,
    env: &overlord_core::Env,
    detail: &mut Value,
) -> Result<Value, Error> {
    check_command(&run.command, &links.vault.cleaner)?;
    let provider = run
        .templates()
        .flat_map(Template::refs)
        .find_map(Provider::of_ref)
        .ok_or_else(|| {
            Error::refused(
                "no ref to fill: name op://Vault/Item/field or bw://<id>/<field> refs in env, file or stdin, as search_credential prints them",
            )
        })?;
    allowed.require(provider)?;
    let window = links.window_node(provider).ok_or_else(|| {
        Error::refused(format!(
            "no_window: no {} window is open on an online node: call unlock_vault first",
            provider.as_str()
        ))
    })?;
    let refs = refs_of(run.templates(), window.info.provider).map_err(Error::refused)?;
    if let Value::Object(fields) = detail {
        fields.insert("window".to_owned(), json!(window.info.provider.as_str()));
        fields.insert("node".to_owned(), json!(window.node_name));
        fields.insert("refs".to_owned(), json!(refs));
        fields.insert("cwd".to_owned(), json!(run.cwd));
    }
    let values = read_window(links, &window, refs, &allowed.caller()).await?;
    let ran = crate::vault::run::run(&run, &values, env, &links.vault.cleaner).await?;
    Ok(serde_json::to_value(ran)?)
}

/// The values `refs` name, read through `window` for `session`: each joins the cleaner before anything else sees it.
pub(crate) async fn read_window(
    links: &Links,
    window: &CentralWindow,
    refs: Vec<String>,
    session: &str,
) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    let cleaner = &links.vault.cleaner;
    let provider = window.info.provider;
    let call = VaultCall::Read {
        refs: refs.clone(),
        session: session.to_owned(),
    };
    let values = match links.vault_call(&window.node, call, READ_WITHIN).await? {
        VaultAnswer::Resolved { values } => values,
        VaultAnswer::Refused { code, detail } => {
            return Err(window_refusal(
                cleaner,
                &window.node_name,
                provider,
                code,
                &detail,
            ));
        }
        other => return Err(unexpected(&window.node_name, &other)),
    };
    let values: BTreeMap<String, Vec<u8>> = values
        .into_iter()
        .map(crate::vault::value_of)
        .collect::<Result<_, _>>()
        .map_err(|why| Error::internal(format!("node {}: {why}", window.node_name)))?;
    for value in values.values() {
        crate::vault::run::hold(cleaner, value);
    }
    if let Some(missing) = refs.iter().find(|r| !values.contains_key(*r)) {
        return Err(Error::internal(format!(
            "node {} answered no value for {missing}",
            window.node_name
        )));
    }
    Ok(values)
}

/// The provider a ref names, refused for one that is no `op://…` or `bw://…` ref.
fn provider_of_ref(reference: &str) -> Result<Provider, Error> {
    Provider::of_ref(reference).ok_or_else(|| {
        Error::refused(format!(
            "{reference} is no vault ref: op://Vault/Item/field or bw://<id>/<field>, as search_credential prints it"
        ))
    })
}

/// `vault unlock`: open `vault`'s window, or return the one open already.
async fn unlock_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let provider = parse_provider(ctx.args.str("vault"))
        .map_err(Error::refused)
        .and_then(|p| p.ok_or_else(|| Error::refused("vault: 1password or bitwarden")));
    let duration = ctx
        .args
        .int("duration-s")
        .unwrap_or(i64::from(WINDOW_DEFAULT_S));
    let reason = ctx.required("reason")?.to_owned();
    let mut detail = json!({
        "provider": ctx.args.str("vault"),
        "duration_s": duration,
        "reason": reason,
    });
    let ssh_fallback = crate::config::daemon::vault_ssh_fallback(&ctx.env);
    let unlocked = match (provider, ssh_fallback) {
        (Ok(provider), Ok(ssh)) => {
            unlock(&links, &k, provider, duration, &reason, ssh.as_deref()).await
        }
        (Err(e), _) | (_, Err(e)) => Err(e),
    };
    if let (Ok(answer), Value::Object(fields)) = (&unlocked, &mut detail) {
        for key in ["node", "via", "until_ts", "reused"] {
            fields.insert(key.to_owned(), answer[key].clone());
        }
    }
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.unlock",
        unlocked
            .as_ref()
            .ok()
            .and_then(|a| a["node"].as_str().map(str::to_owned)),
        unlocked.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(unlocked?))
}

/// A window's answer.
fn window_answer(window: &CentralWindow, reused: bool) -> Value {
    json!({
        "provider": window.info.provider.as_str(),
        "node": window.node_name,
        "via": window.info.via.as_str(),
        "until_ts": window.info.until_ts,
        "reused": reused,
    })
}

/// [`unlock_verb`]'s work.
async fn unlock(
    links: &Links,
    k: &Keyed,
    provider: Provider,
    duration_s: i64,
    reason: &str,
    ssh_fallback: Option<&str>,
) -> Result<Value, Error> {
    let duration_s = u32::try_from(duration_s)
        .ok()
        .filter(|s| (WINDOW_MIN_S..=WINDOW_MAX_S).contains(s))
        .ok_or_else(|| {
            Error::refused(format!(
                "duration_s {duration_s}: a window stays open {WINDOW_MIN_S} to {WINDOW_MAX_S} seconds"
            ))
        })?;
    check_reason(reason).map_err(Error::refused)?;
    let allowed = allowance(k)?;
    allowed.require(provider)?;
    // A window open on any node serves every allowed session: no prompt.
    if let Some(open) = links.window_node(provider) {
        return Ok(window_answer(&open, true));
    }
    let (candidates, preference) = {
        let db = k.db();
        let preference = stored_text(&db, &k.key, NODE_PREFERENCE_SETTING, "")?;
        (routable(&db, links)?, preference_of(&preference))
    };
    let node = choose_unlock_node(&candidates, &preference, provider, ssh_fallback)
        .map_err(Error::refused)?;
    let call = VaultCall::Unlock {
        provider,
        duration_s,
        reason: reason.to_owned(),
        session: allowed.caller(),
    };
    match links.vault_call(&node.id, call, unlock_within()).await {
        Ok(VaultAnswer::Unlocked { window, reused }) => Ok(window_answer(
            &CentralWindow {
                node: node.id.clone(),
                node_name: node.name.clone(),
                info: window,
            },
            reused,
        )),
        Ok(VaultAnswer::Refused { code, detail }) => Err(window_refusal(
            &links.vault.cleaner,
            &node.name,
            provider,
            code,
            &detail,
        )),
        Ok(other) => Err(unexpected(&node.name, &other)),
        Err(Error::Unanswered(why)) => Err(Error::Unanswered(format!("timed_out: {why}"))),
        Err(e) => Err(e),
    }
}

/// `vault lock`: close `vault`'s window on every node holding one; what it gave is taken back.
async fn lock_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let provider = parse_provider(ctx.args.str("vault"))
        .map_err(Error::refused)
        .and_then(|p| p.ok_or_else(|| Error::refused("vault: 1password or bitwarden")));
    let locked = match provider {
        Ok(provider) => lock(&links, &k, provider).await,
        Err(e) => Err(e),
    };
    let detail = json!({
        "provider": ctx.args.str("vault"),
        "nodes": locked.as_ref().ok().map(|a| a["nodes"].clone()),
    });
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.lock",
        ctx.args.str("vault").map(str::to_owned),
        locked.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(locked?))
}

const LOCK_GATE: Gate = Gate {
    does: "locks the vault",
    instead: "the main session or the user locks a window with lock_vault; it closes by itself at its until_ts",
};

/// [`lock_verb`]'s work: `lock` to each node holding a window of `provider`, its `locked` answer closing the window
/// on the central and taking back what it gave ([`crate::vault::CentralVault::answered`]).
async fn lock(links: &Links, k: &Keyed, provider: Provider) -> Result<Value, Error> {
    let who = crate::caller::require_main_or_user(&k.db, &k.key, &LOCK_GATE, &k.caller)?
        .unwrap_or_else(|| USER_PRINCIPAL.to_owned());
    let open: Vec<CentralWindow> = links
        .vault_windows()
        .into_iter()
        .filter(|w| w.info.provider == provider)
        .collect();
    let mut nodes = Vec::with_capacity(open.len());
    for window in open {
        let call = VaultCall::Lock {
            provider,
            session: who.clone(),
        };
        match links.vault_call(&window.node, call, READ_WITHIN).await? {
            VaultAnswer::Locked { .. } => nodes.push(window.node_name),
            VaultAnswer::Refused { code, detail } => {
                return Err(window_refusal(
                    &links.vault.cleaner,
                    &window.node_name,
                    provider,
                    code,
                    &detail,
                ));
            }
            other => return Err(unexpected(&window.node_name, &other)),
        }
    }
    Ok(json!({
        "provider": provider.as_str(),
        "nodes": nodes,
        "locked": !nodes.is_empty(),
    }))
}

/// `credential get`: one ref's value, given to the calling session's agent as a `$$SECn$$` its bash tool fills.
async fn get_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let rpc = ctx.rpc()?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let reference = ctx.required("ref")?.trim().to_owned();
    drop(ctx);
    let got = get_credential(&links, rpc.as_ref(), &k, &reference, now).await;
    let detail = json!({
        "ref": reference,
        "node": got.as_ref().ok().map(|(_, node)| node.clone()),
        "until_ts": got.as_ref().ok().map(|(a, _)| a["until_ts"].clone()),
    });
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.get",
        Some(reference),
        got.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(got?.0))
}

/// [`get_verb`]'s work: its answer and the window's node.
pub(crate) async fn get_credential(
    links: &Links,
    rpc: &dyn Backend,
    k: &Keyed,
    reference: &str,
    now: f64,
) -> Result<(Value, String), Error> {
    let provider = provider_of_ref(reference)?;
    let allowed = allowance(k)?;
    allowed.require(provider)?;
    let Some(session) = allowed.session.clone() else {
        return Err(Error::refused(
            "get_credential gives the value to the calling session's agent, and the user has none: run the command with with_credentials",
        ));
    };
    let window = links.window_node(provider).ok_or_else(|| {
        Error::refused(format!(
            "no_window: no {} window is open on an online node: call unlock_vault first",
            provider.as_str()
        ))
    })?;
    let values = read_window(links, &window, vec![reference.to_owned()], &session).await?;
    let value = values
        .into_values()
        .next()
        .ok_or_else(|| Error::internal(format!("node {} answered no value", window.node_name)))?;
    let value = String::from_utf8(value).map_err(|_| {
        Error::refused(format!(
            "{reference} holds bytes that are not text, which a bash placeholder cannot carry: use with_credentials with file="
        ))
    })?;
    let secret = links.vault.next_secret(provider);
    // Epoch milliseconds; a window's `until_ts` is positive and far below u64's range.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::as_conversions,
        reason = "until_ts is a positive epoch time in seconds"
    )]
    let expires_at_ms = (window.info.until_ts * 1000.0).round() as u64;
    let command = SecretCommand::Register {
        secret: secret.clone(),
        value,
        expires_at_ms,
    };
    let data = rpc
        .secret(&session, &command)
        .await
        .map_err(|e| register_refusal(&links.vault.cleaner, &session, &e))?;
    links.vault.hold(
        Registered {
            session: session.clone(),
            secret: secret.clone(),
            node: window.node.clone(),
            provider,
        },
        now,
    );
    let placeholder = data
        .get("placeholder")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            Error::internal(format!(
                "{session}'s agent registered {secret} and named no placeholder"
            ))
        })?;
    Ok((
        json!({
            "ref": reference,
            "placeholder": placeholder,
            "until_ts": window.info.until_ts,
        }),
        window.node_name,
    ))
}

/// `credential capture`: keep the value on stdin (`--value-file -`) under a handle for `credential create`; the
/// answer, the audit row and every output name the handle, never the value.
async fn capture_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let source = ctx.required("source")?.trim().to_owned();
    let bytes = ctx.inputs.file(ctx.required("valueFile")?)?;
    drop(ctx);
    let captured = capture(&links, &k, &source, bytes, now);
    let detail = json!({
        "source": source,
        "handle": captured.as_ref().ok().map(|h| h.handle.clone()),
    });
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.capture",
        captured.as_ref().ok().map(|h| h.handle.clone()),
        captured.as_ref().map(|_| ()),
        &detail,
    );
    let handle = captured?;
    Ok(Output::Json(json!({
        "handle": handle.handle,
        "source": handle.source,
        "expires_ts": handle.expires_ts,
    })))
}

/// The longest `source` a capture takes, in characters.
const SOURCE_MAX_CHARS: usize = 200;

/// [`capture_verb`]'s work.
fn capture(
    links: &Links,
    k: &Keyed,
    source: &str,
    bytes: Vec<u8>,
    now: f64,
) -> Result<crate::vault::capture::Handle, Error> {
    let allowed = allowance(k)?;
    let chars = source.chars().count();
    if chars == 0 || chars > SOURCE_MAX_CHARS || source.contains(char::is_control) {
        return Err(Error::refused(format!(
            "invalid: source says where the value came from in 1 to {SOURCE_MAX_CHARS} plain characters"
        )));
    }
    let mut value = String::from_utf8(bytes).map_err(|_| {
        Error::refused("invalid: the value is not UTF-8 text: nothing was captured")
    })?;
    // A value piped by `echo` ends with one newline that is not the value's.
    if value.ends_with('\n') {
        value.pop();
        if value.ends_with('\r') {
            value.pop();
        }
    }
    links
        .vault
        .captures
        .capture(&links.vault.cleaner, &allowed.caller(), source, value, now)
        .map_err(|why| Error::refused(format!("invalid: {why}")))
}

/// How long `credential create` waits for the node: the approval, then up to two paste windows, each up to
/// [`APPROVE_WITHIN_S`], then two minutes for `op`.
fn create_within() -> Duration {
    Duration::from_secs(u64::from(APPROVE_WITHIN_S) * 3 + 120)
}

/// One `--field` of a create: `<label>=<type>:<source>`, the source a handle from `credential capture` or `paste`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FieldSpec {
    label: String,
    kind: FieldKind,
    /// The handle; none: the user pastes it on the node.
    handle: Option<String>,
}

/// The source word that has the user paste a field's value on the node.
const PASTE: &str = "paste";

/// The `nth` `--field` (from 1) as `<label>=<type>:<source>`. A refusal names the field by its position and quotes none
/// of its text: a spec holding a value where a handle belongs (in its source, or split anywhere by an `=` of its own)
/// must not have it copied into the answer or the audit row.
fn parse_field(nth: usize, spec: &str) -> Result<FieldSpec, String> {
    let shape =
        "it is <label>=<type>:<source>, e.g. client_secret=concealed:cap_… or client_id=text:paste";
    let (label, rest) = spec
        .split_once('=')
        .ok_or_else(|| format!("field {nth}: {shape}"))?;
    let (kind, source) = rest
        .split_once(':')
        .ok_or_else(|| format!("field {nth}: {shape}"))?;
    let kind = FieldKind::parse(kind.trim())
        .ok_or_else(|| format!("field {nth}: the type is concealed, text, url or email"))?;
    let source = source.trim();
    let handle = if source == PASTE {
        None
    } else if crate::vault::capture::is_handle(source) {
        Some(source.to_owned())
    } else {
        return Err(format!(
            "field {nth}: the source is a handle capture_secret printed (cap_…) or paste, never a value"
        ));
    };
    Ok(FieldSpec {
        label: label.trim().to_owned(),
        kind,
        handle,
    })
}

/// `credential create`: one new item through the open window of its provider, approved with Touch ID on the node.
async fn create_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let provider = parse_provider(ctx.args.str("provider").or(Some("1password")))
        .map_err(Error::refused)
        .and_then(|p| p.ok_or_else(|| Error::refused("provider: 1password or bitwarden")));
    let category = ctx.args.str("category").unwrap_or("api_credential");
    let category = ItemCategory::parse(category).ok_or_else(|| {
        Error::refused(format!(
            "invalid: category is one of {}, not {category:?}",
            ItemCategory::ALL
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    });
    let vault = ctx.required("vault")?.trim().to_owned();
    let title = ctx.required("title")?.trim().to_owned();
    let specs: Vec<String> = ctx.args.strs("field").unwrap_or_default().to_vec();
    let tags: Vec<String> = ctx.args.strs("tag").unwrap_or_default().to_vec();
    drop(ctx);
    let fields: Result<Vec<FieldSpec>, Error> = specs
        .iter()
        .enumerate()
        .map(|(at, s)| {
            parse_field(at + 1, s).map_err(|why| Error::refused(format!("invalid: {why}")))
        })
        .collect();
    let mut detail = json!({
        "provider": provider.as_ref().ok().map(|p| p.as_str()),
        "vault": vault,
        "title": title,
        "category": category.as_ref().ok().map(|c| c.as_str()),
        "fields": fields.as_ref().ok().map(|fields| fields.iter().map(|f| json!({
            "label": f.label,
            "type": f.kind.as_str(),
            "source": if f.handle.is_some() { "capture" } else { PASTE },
        })).collect::<Vec<_>>()),
        "tags": tags,
        "tickets": Value::Null,
        "node": Value::Null,
        "item_id": Value::Null,
    });
    let created = match (provider, category, fields) {
        (Ok(provider), Ok(category), Ok(fields)) => {
            let request = CreateAsk {
                provider,
                vault: &vault,
                title: &title,
                category,
                fields: &fields,
                tags: &tags,
            };
            create(&links, &k, &request, now, &mut detail).await
        }
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Err(e),
    };
    if let (Ok(answer), Value::Object(fields)) = (&created, &mut detail) {
        fields.insert("item_id".to_owned(), answer["id"].clone());
    }
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.create",
        Some(title),
        created.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(created?))
}

/// What a create asks, as the verb read it.
struct CreateAsk<'a> {
    provider: Provider,
    vault: &'a str,
    title: &'a str,
    category: ItemCategory,
    fields: &'a [FieldSpec],
    tags: &'a [String],
}

/// [`create_verb`]'s work: the caller may use the provider, its handles give their values, a window is open, then the
/// node's `create`. `detail` gains the tickets and the node. Used handles are dropped once the item exists.
async fn create(
    links: &Links,
    k: &Keyed,
    ask: &CreateAsk<'_>,
    now: f64,
    detail: &mut Value,
) -> Result<Value, Error> {
    let allowed = allowance(k)?;
    allowed.require(ask.provider)?;
    let caller = allowed.caller();
    let tickets: Vec<String> = match &allowed.session {
        Some(session) => crate::store::tickets::ticket_load_of(&k.db(), &k.key, session)?
            .open_slugs
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    if let Value::Object(fields) = detail {
        fields.insert("tickets".to_owned(), json!(tickets));
    }
    let fields: Vec<NewField> = ask
        .fields
        .iter()
        .map(|f| {
            let value = match &f.handle {
                Some(handle) => Some(
                    links
                        .vault
                        .captures
                        .value(handle, &caller, now)
                        .map_err(|why| Error::refused(format!("invalid: {why}")))?,
                ),
                None => None,
            };
            Ok(NewField {
                label: f.label.clone(),
                kind: f.kind,
                value,
            })
        })
        .collect::<Result<_, Error>>()?;
    let window = links.window_node(ask.provider).ok_or_else(|| {
        Error::refused(format!(
            "no_window: no {} window is open on an online node: call unlock_vault first",
            ask.provider.as_str()
        ))
    })?;
    if let Value::Object(fields) = detail {
        fields.insert("node".to_owned(), json!(window.node_name));
    }
    let call = VaultCall::Create {
        provider: ask.provider,
        vault: ask.vault.to_owned(),
        title: ask.title.to_owned(),
        category: ask.category,
        fields,
        tags: ask.tags.to_vec(),
        session: caller,
        tickets,
    };
    let cleaner = &links.vault.cleaner;
    match links
        .vault_call(&window.node, call, create_within())
        .await?
    {
        VaultAnswer::Created { item } => {
            let used: Vec<String> = ask.fields.iter().filter_map(|f| f.handle.clone()).collect();
            links.vault.captures.used(&used);
            Ok(json!({
                "provider": item.provider.as_str(),
                "vault": item.vault,
                "title": item.item,
                "id": item.id,
                "node": window.node_name,
                "fields": item.fields.iter().map(|f| json!({
                    "label": f.label,
                    "type": f.kind,
                    "ref": f.reference,
                })).collect::<Vec<_>>(),
            }))
        }
        VaultAnswer::Refused { code, detail } => Err(Error::refused(
            cleaner.clean(&format!("{}: {detail}", code.as_str())),
        )),
        other => Err(unexpected(&window.node_name, &other)),
    }
}

/// The agent's refusal of a `register_secret`, in words saying what to do: an omp that turned secrets off, one too old
/// to know the command, a value it refused; cleaned, in case its text quotes the value.
fn register_refusal(cleaner: &Cleaner, session: &str, e: &Error) -> Error {
    let said = cleaner.clean(e.message());
    let text = if said.contains("[secrets_disabled]") {
        format!(
            "{session}'s agent has secrets turned off, so it cannot hold the value: use with_credentials ({said})"
        )
    } else if said.contains("[invalid_secret]") {
        format!("{session}'s agent refused the value: {said}")
    } else if said.contains("unknown command") || said.contains("Unknown command") {
        format!(
            "{session}'s omp is too old to hold a secret (no register_secret): upgrade omp, or use with_credentials"
        )
    } else {
        format!("the value could not be given to {session}'s agent: {said}")
    };
    match e {
        Error::Unanswered(_) | Error::Unavailable(_) => Error::Unavailable(text),
        _ => Error::refused(text),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_core::clean::Cleaner;
    use overlord_node_proto::vault::{Provider, VaultRefusal};

    use super::{check_command, parse_field, refusal_text};

    #[test]
    fn a_field_naming_a_value_instead_of_a_handle_is_refused_without_quoting_it() {
        for spec in [
            "client_secret=concealed:sk-live-VALUE-123",
            "client_secret=sk-live-VALUE-123",
            "sk-live-VALUE-123",
            "c2stbGl2ZS1WQUxVRS0xMjM=",
            "https://x.test/?sk-live-VALUE-123=1",
            "s=concealed:cap_sk-live-VALUE-123",
        ] {
            let why = parse_field(2, spec).unwrap_err();
            assert!(why.starts_with("field 2: "), "{why}");
            assert!(
                !why.contains("sk-live-VALUE-123") && !why.contains("c2stbGl2ZS1WQUxVRS0xMjM"),
                "{spec}: {why}"
            );
        }
        let ok = parse_field(1, "client_id = text : paste").unwrap();
        assert_eq!((ok.label.as_str(), ok.handle), ("client_id", None));
        let handle = format!("cap_{}", "0a1b".repeat(6));
        let held = parse_field(1, &format!("s=concealed:{handle}")).unwrap();
        assert_eq!(held.handle, Some(handle));
    }

    #[test]
    fn a_command_holding_a_ref_or_a_value_handed_out_is_refused() {
        let cleaner = Cleaner::new();
        cleaner.add("1234");
        for command in ["op read op://V/I/pw", "echo bw://id/password", "echo 1234"] {
            let refused = check_command(command, &cleaner).unwrap_err();
            assert_eq!(
                refused.message(),
                "refs go in env, file or stdin, never in the command"
            );
        }
        assert!(check_command("curl -H \"Authorization: Bearer $GH_TOKEN\" x", &cleaner).is_ok());
    }

    #[test]
    fn a_command_that_re_encodes_its_output_is_refused() {
        let cleaner = Cleaner::new();
        for command in [
            "printf %s \"$T\" | rev",
            "echo \"$T\" | xxd -p",
            "printf x%s \"$T\" | base64",
            "echo \"$T\" | cut -c1-10",
            "echo \"$T\" | tr a-z A-Z",
            "echo \"$T\" | sed 's/./& /g'",
            "bash -c 'echo $T | rev'",
            "env FOO=1 base64 <<< \"$T\"",
        ] {
            let refused = check_command(command, &cleaner).unwrap_err();
            assert!(
                refused.message().contains("re-encodes or reshapes"),
                "{command}: {refused:?}"
            );
        }
        for command in [
            "gh api user -H \"Authorization: token $T\" | jq .login",
            "curl -sH \"Authorization: Bearer $GH_TOKEN\" x",
            "gh issue comment 1 --body 'use cut and tr'",
        ] {
            assert!(check_command(command, &cleaner).is_ok(), "{command}");
        }
    }

    #[test]
    fn each_refusal_names_the_node() {
        let said = |code| refusal_text("laptop", Provider::OnePassword, code, "wrong password");
        assert_eq!(
            said(VaultRefusal::Cancelled),
            "the unlock on laptop was cancelled"
        );
        assert_eq!(said(VaultRefusal::TimedOut), "no answer on laptop in time");
        assert_eq!(
            said(VaultRefusal::NoWindow),
            "no 1password window is open on laptop any more: call unlock_vault again"
        );
        assert_eq!(
            said(VaultRefusal::SignInFailed),
            "laptop could not sign in to 1password: wrong password"
        );
    }
}
