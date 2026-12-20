//! `overlord credential grant|search|run|get` and `overlord vault unlock|lock`: the tools `credential_grant`,
//! `search_credential`, `with_credentials`, `get_credential`, `unlock_vault` and `lock_vault`
//! (docs/specs/2026-12-06-privileged-access.md sections 2, 4 and 5). A grant or an unlock window is held by a node,
//! which the user opens with Touch ID (a window: or from an SSH login); the central only asks it
//! ([`crate::node::link::Links::vault_call`]), runs a command with the values filled ([`crate::vault::run`]), or gives a
//! value to the calling session's agent as a `$$SECn$$` its bash fills (`get_credential`, taken back when the window
//! closes). The callers: the user, and the sessions whose role uses the provider ([`crate::roles::vault_providers`]);
//! any other is refused `role_denied`.
//!
//! A grant belongs to the caller that asked for it, as the central authenticated it (the session, or `user`), never as
//! a tool argument names it: only that caller searches it, resolves through it or reuses it, and only for the items
//! it names. A window is workspace-wide: a caller with no grant open reads through it.
//!
//! Every call leaves a `web_audit` row (`vault.grant`, `vault.search`, `vault.use`, `vault.unlock`, `vault.lock`,
//! `vault.get`): the refs, the command, its directory and how it ended, through the cleaner; never a value.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::clean::{Cleaner, output_transform};
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_db::Db;
use overlord_node_proto::vault::{
    APPROVAL_WITHIN_S, GRANT_DEFAULT_S, GRANT_REFS_MAX, GrantInfo, Provider, UNLOCK_WITHIN_S,
    VaultAnswer, VaultCall, VaultRefusal, WINDOW_MAX_S, WINDOW_MIN_S, grant_items, items_cover,
    items_problem,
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
use crate::swarm::panes::session_home;
use crate::vault::route::{
    NODE_PREFERENCE_SETTING, choose_node, choose_unlock_node, preference_of,
};
use crate::vault::run::{Run, TIMEOUT_DEFAULT_S, TIMEOUT_MAX_S};
use crate::vault::template::{
    COMMAND_REFUSAL, Template, check_reason, command_names_ref, parse_duration, parse_entry,
    parse_provider, refs_of,
};
use crate::vault::{CentralGrant, CentralWindow, Registered};

/// How long `credential grant` waits for the node: its 120 s for the user, then the sign-in.
pub const GRANT_WITHIN: Duration = Duration::from_secs(180);
/// How long a search or a resolve waits for the node.
pub const READ_WITHIN: Duration = Duration::from_secs(60);
/// What a grant's answer tells the agent to do next.
pub const HOW: &str = "search_credential(query) gives refs of the granted items such as op://Vault/Item/field or bw://<id>/<field>; with_credentials(command, env=[\"NAME=<ref>\"], file=…, stdin=…) runs a command with them filled. Another item needs a new credential_grant naming it.";

/// How long `vault unlock` waits for the node: Touch ID, then the password sheet, each up to [`UNLOCK_WITHIN_S`], then
/// a minute for the sign-in.
fn unlock_within() -> Duration {
    Duration::from_secs(u64::from(UNLOCK_WITHIN_S) * 2 + 60)
}
/// The window `vault unlock` opens when the caller names no duration, in seconds: an hour.
pub const WINDOW_DEFAULT_S: u32 = 3600;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("credential grant", Handler::async_fn(grant_verb))?;
    registry.set("credential search", Handler::async_fn(search_verb))?;
    registry.set("credential run", Handler::async_fn(run_verb))?;
    registry.set("credential get", Handler::async_fn(get_verb))?;
    registry.set("vault unlock", Handler::async_fn(unlock_verb))?;
    registry.set("vault lock", Handler::async_fn(lock_verb))
}

const GATE: Gate = Gate {
    does: "uses the vault",
    instead: "a builder or the main session asks with credential_grant, search_credential and with_credentials",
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
    /// The caller a grant belongs to: the asking session, or `user`.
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
        VaultRefusal::Denied => format!("the user refused the approval on {node}"),
        VaultRefusal::Cancelled => format!("the approval on {node} was cancelled"),
        VaultRefusal::TimedOut => format!("no answer on {node} within {APPROVAL_WITHIN_S} s"),
        VaultRefusal::SignInFailed => {
            format!(
                "{node} could not sign in to {}: {detail}",
                provider.as_str()
            )
        }
        VaultRefusal::Unavailable => {
            format!("{node} cannot grant {} now: {detail}", provider.as_str())
        }
        VaultRefusal::Busy => {
            format!("another approval waits on the user on {node}: ask again once it is answered")
        }
        VaultRefusal::NoGrant => {
            format!("{node} no longer holds that grant: call credential_grant again ({detail})")
        }
        VaultRefusal::OutOfScope => {
            format!("{node} refused a ref outside the grant's items: {detail}")
        }
        VaultRefusal::Exhausted => {
            format!(
                "the grant has resolved its {GRANT_REFS_MAX} refs on {node} and is closed: call credential_grant again"
            )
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
        VaultRefusal::Rekey => format!(
            "{node} needs its vault set up again (the enrolled fingers changed): the user runs the Mac's vault setup, then unlock_vault again"
        ),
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
        VaultAnswer::Granted { .. } => "granted",
        VaultAnswer::Found { .. } => "found",
        VaultAnswer::Resolved { .. } => "resolved",
        VaultAnswer::Revoked { .. } => "revoked",
        VaultAnswer::Closed { .. } => "closed",
        VaultAnswer::Refused { .. } => "refused",
        VaultAnswer::Unlocked { .. } => "unlocked",
        VaultAnswer::Locked { .. } => "locked",
        VaultAnswer::WindowClosed { .. } => "window_closed",
    };
    Error::internal(format!(
        "node {node} answered {kind}, which this call does not take"
    ))
}

/// The nodes a grant may go to: every node linked since overlordd started (a revoked one is unlinked), and every
/// enrolled node that has not linked, offline.
pub fn routable(db: &Db, links: &Links) -> Result<Vec<LiveNode>, Error> {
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

/// A grant's answer.
fn grant_answer(grant: &GrantInfo, node: &str, reused: bool) -> Value {
    json!({
        "grant": grant.grant,
        "node": node,
        "provider": grant.provider.as_str(),
        "items": grant.items,
        "opened_ts": grant.opened_ts,
        "until_ts": grant.until_ts,
        "reused": reused,
        "how": HOW,
    })
}

/// Open a grant, or reuse one the caller holds open of the provider (any when none named) covering every item asked.
async fn grant_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let provider = parse_provider(ctx.args.str("provider")).map_err(Error::refused);
    let duration = ctx
        .args
        .str("duration")
        .map_or(Ok(GRANT_DEFAULT_S), parse_duration)
        .map_err(Error::refused);
    let reason = ctx.required("reason")?.to_owned();
    let items = grant_items(ctx.args.strs("items").unwrap_or_default());
    let mut detail = json!({
        "provider": ctx.args.str("provider"),
        "duration": ctx.args.str("duration"),
        "reason": reason,
        "items": items,
    });
    let granted = open_grant(&links, &k, provider, duration, &reason, &items).await;
    if let (Ok((answer, _)), Value::Object(fields)) = (&granted, &mut detail) {
        for key in ["grant", "node", "reused", "until_ts"] {
            fields.insert(key.to_owned(), answer[key].clone());
        }
    }
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.grant",
        granted.as_ref().ok().map(|(_, node)| node.clone()),
        granted.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(granted?.0))
}

/// [`grant_verb`]'s work: its answer and the node's name.
async fn open_grant(
    links: &Links,
    k: &Keyed,
    provider: Result<Option<Provider>, Error>,
    duration_s: Result<u32, Error>,
    reason: &str,
    items: &[String],
) -> Result<(Value, String), Error> {
    let (provider, duration_s) = (provider?, duration_s?);
    check_reason(reason).map_err(Error::refused)?;
    if let Some(problem) = items_problem(items) {
        return Err(Error::refused(format!("items: {problem}")));
    }
    let allowed = allowance(k)?;
    let provider = match provider {
        Some(p) => {
            allowed.require(p)?;
            Some(p)
        }
        // A role of one provider grants that one.
        None if allowed.providers.len() == 1 => allowed.providers.first().copied(),
        None => None,
    };
    let session = allowed.caller();
    // A grant open already goes back to its node, which reuses it only once its vault session still works there.
    let open = links.vault_grants().into_iter().find(|g| {
        g.info.session == session
            && provider.is_none_or(|p| g.info.provider == p)
            && items_cover(&g.info.items, items)
    });
    let (node_id, node_name, provider) = if let Some(open) = open {
        (open.node, open.node_name, open.info.provider)
    } else {
        let (candidates, preference) = {
            let db = k.db();
            let preference = stored_text(&db, &k.key, NODE_PREFERENCE_SETTING, "")?;
            (routable(&db, links)?, preference_of(&preference))
        };
        let (node, provider) =
            choose_node(&candidates, &preference, provider).map_err(Error::refused)?;
        (node.id.clone(), node.name.clone(), provider)
    };
    let call = VaultCall::Grant {
        provider,
        duration_s,
        reason: reason.to_owned(),
        session,
        items: items.to_vec(),
    };
    match links.vault_call(&node_id, call, GRANT_WITHIN).await? {
        VaultAnswer::Granted { grant, reused } => {
            Ok((grant_answer(&grant, &node_name, reused), node_name))
        }
        VaultAnswer::Refused { code, detail } => Err(Error::refused(
            links
                .vault
                .cleaner
                .clean(&refusal_text(&node_name, provider, code, &detail)),
        )),
        other => Err(unexpected(&node_name, &other)),
    }
}

/// The grant a search or a run of `session` uses, of the grants `session` holds: `named`, else the only one open.
/// Another session's grant is never picked: named, it is refused as one not open.
pub fn pick_grant(
    open: Vec<CentralGrant>,
    session: &str,
    named: Option<&str>,
) -> Result<CentralGrant, Error> {
    let open: Vec<CentralGrant> = open
        .into_iter()
        .filter(|g| g.info.session == session)
        .collect();
    if let Some(id) = named {
        return open
            .into_iter()
            .find(|g| g.info.grant == id)
            .ok_or_else(|| {
                Error::refused(format!(
                    "no vault grant {id} is open: call credential_grant, which answers the grant's id"
                ))
            });
    }
    match open.len() {
        0 => Err(Error::refused(
            "no vault grant is open: call credential_grant first",
        )),
        1 => open
            .into_iter()
            .next()
            .ok_or_else(|| Error::internal("one grant")),
        _ => Err(Error::refused(format!(
            "several vault grants are open ({}): name one with grant",
            open.iter()
                .map(|g| format!(
                    "{} {} on {}",
                    g.info.grant,
                    g.info.provider.as_str(),
                    g.node_name
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Search the grant's vault: refs only.
async fn search_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let links = links(&ctx)?;
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let query = ctx.required("query")?.to_owned();
    let found = search(&links, &k, ctx.args.str("grant"), &query).await;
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

/// What a search found, and where: the grant's id or the windows' providers, and the nodes asked.
struct Searched {
    answer: Value,
    target: String,
    nodes: Vec<String>,
}

/// Search the caller's grant; with no grant of its open and none named, every open window of a provider its role uses.
async fn search(
    links: &Links,
    k: &Keyed,
    grant: Option<&str>,
    query: &str,
) -> Result<Searched, Error> {
    let allowed = allowance(k)?;
    let session = allowed.caller();
    let windows: Vec<CentralWindow> = allowed
        .providers
        .iter()
        .filter_map(|p| links.window_node(*p))
        .collect();
    if through_window(links, &session, grant) && !windows.is_empty() {
        return search_windows(links, &session, &windows, query).await;
    }
    let grant = pick_grant(links.vault_grants(), &session, grant)?;
    let call = VaultCall::Search {
        grant: grant.info.grant.clone(),
        query: query.to_owned(),
        session: Some(session),
    };
    match links.vault_call(&grant.node, call, READ_WITHIN).await? {
        VaultAnswer::Found { items } => Ok(Searched {
            answer: json!({ "grant": grant.info.grant, "items": items }),
            target: grant.info.grant,
            nodes: vec![grant.node_name],
        }),
        VaultAnswer::Refused { code, detail } => Err(Error::refused(links.vault.cleaner.clean(
            &refusal_text(&grant.node_name, grant.info.provider, code, &detail),
        ))),
        other => Err(unexpected(&grant.node_name, &other)),
    }
}

/// Whether `session`'s call reads through a window rather than a grant: it names no grant and holds none open.
fn through_window(links: &Links, session: &str, grant: Option<&str>) -> bool {
    grant.is_none()
        && !links
            .vault_grants()
            .iter()
            .any(|g| g.info.session == session)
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

/// The run the options describe, before its grant and values: refused for a malformed entry or timeout.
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

/// Where the run goes: `cwd` as given (absolute), else the calling session's own directory (asked of the session host
/// by [`session_home`]), else the client's directory.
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
                Ok(RunDir::SessionHome(session)) => {
                    session_home(rpc.as_ref(), &session, &env).await
                }
                Err(e) => Err(e),
            };
            cwd.and_then(|cwd| run_of(&ctx, cwd))
                .map(|run| (allowed, run))
        }
        Err(e) => Err(e),
    };
    let grant = ctx.args.str("grant").map(str::to_owned);
    drop(ctx);
    let ran = match prepared {
        Ok((allowed, run)) => {
            use_credentials(&links, run, &allowed, grant.as_deref(), &env, &mut detail).await
        }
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
            .get("grant")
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

/// [`run_verb`]'s work once `run` is read: check, resolve on the caller's grant's node (with no grant of its open and
/// none named, through the open window of the refs' provider), run with `env` (overlordd's) less the vault's
/// variables. `detail` gains the grant or window, node, refs and cwd.
async fn use_credentials(
    links: &Links,
    run: Run,
    allowed: &Allowance,
    grant: Option<&str>,
    env: &overlord_core::Env,
    detail: &mut Value,
) -> Result<Value, Error> {
    let cleaner = &links.vault.cleaner;
    check_command(&run.command, cleaner)?;
    let session = allowed.caller();
    let session = session.as_str();
    let provider = run
        .templates()
        .flat_map(Template::refs)
        .find_map(Provider::of_ref);
    if let Some(provider) = provider
        && through_window(links, session, grant)
        && let Some(window) = links.window_node(provider)
    {
        allowed.require(provider)?;
        return run_through_window(links, run, session, &window, env, detail).await;
    }
    let grant = pick_grant(links.vault_grants(), session, grant)?;
    let refs = refs_of(run.templates(), grant.info.provider).map_err(Error::refused)?;
    if let Value::Object(fields) = detail {
        fields.insert("grant".to_owned(), json!(grant.info.grant));
        fields.insert("node".to_owned(), json!(grant.node_name));
        fields.insert("refs".to_owned(), json!(refs));
        fields.insert("cwd".to_owned(), json!(run.cwd));
    }
    let call = VaultCall::Resolve {
        grant: grant.info.grant.clone(),
        refs: refs.clone(),
        session: Some(session.to_owned()),
    };
    let values = match links.vault_call(&grant.node, call, READ_WITHIN).await? {
        VaultAnswer::Resolved { values } => values,
        VaultAnswer::Refused { code, detail } => {
            return Err(Error::refused(cleaner.clean(&refusal_text(
                &grant.node_name,
                grant.info.provider,
                code,
                &detail,
            ))));
        }
        other => return Err(unexpected(&grant.node_name, &other)),
    };
    let values: BTreeMap<String, Vec<u8>> = values
        .into_iter()
        .map(crate::vault::value_of)
        .collect::<Result<_, _>>()
        .map_err(|why| Error::internal(format!("node {}: {why}", grant.node_name)))?;
    for value in values.values() {
        crate::vault::run::hold(cleaner, value);
    }
    if let Some(missing) = refs.iter().find(|r| !values.contains_key(*r)) {
        return Err(Error::internal(format!(
            "node {} answered no value for {missing}",
            grant.node_name
        )));
    }
    let ran = crate::vault::run::run(&run, &values, env, cleaner).await?;
    Ok(serde_json::to_value(ran)?)
}

/// The values `refs` name, read through `window` for `session`: each joins the cleaner before anything else sees it.
async fn read_window(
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

/// [`use_credentials`] through an open window: the refs read on its node, then the run.
async fn run_through_window(
    links: &Links,
    run: Run,
    session: &str,
    window: &CentralWindow,
    env: &overlord_core::Env,
    detail: &mut Value,
) -> Result<Value, Error> {
    let refs = refs_of(run.templates(), window.info.provider).map_err(Error::refused)?;
    if let Value::Object(fields) = detail {
        fields.insert("window".to_owned(), json!(window.info.provider.as_str()));
        fields.insert("node".to_owned(), json!(window.node_name));
        fields.insert("refs".to_owned(), json!(refs));
        fields.insert("cwd".to_owned(), json!(run.cwd));
    }
    let values = read_window(links, window, refs, session).await?;
    let ran = crate::vault::run::run(&run, &values, env, &links.vault.cleaner).await?;
    Ok(serde_json::to_value(ran)?)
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
    use overlord_node_proto::NodeId;
    use overlord_node_proto::vault::{GrantInfo, Provider, VaultRefusal};

    use super::{check_command, pick_grant, refusal_text};
    use crate::vault::CentralGrant;

    fn open(id: &str) -> CentralGrant {
        open_of(id, "Ann")
    }

    fn open_of(id: &str, session: &str) -> CentralGrant {
        CentralGrant {
            node: NodeId("n1".to_owned()),
            node_name: "laptop".to_owned(),
            info: GrantInfo {
                grant: id.to_owned(),
                provider: Provider::OnePassword,
                session: session.to_owned(),
                items: vec!["GitHub".to_owned()],
                reason: "deploy".to_owned(),
                opened_ts: 1.0,
                until_ts: 2.0,
            },
        }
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
    fn the_grant_is_the_one_named_else_the_only_one_open() {
        let none = pick_grant(Vec::new(), "Ann", None).unwrap_err();
        assert_eq!(
            none.message(),
            "no vault grant is open: call credential_grant first"
        );
        assert_eq!(
            pick_grant(vec![open("g1")], "Ann", None)
                .unwrap()
                .info
                .grant,
            "g1"
        );
        let several = pick_grant(vec![open("g1"), open("g2")], "Ann", None).unwrap_err();
        assert!(
            several.message().contains("name one with grant"),
            "{several:?}"
        );
        assert_eq!(
            pick_grant(vec![open("g1"), open("g2")], "Ann", Some("g2"))
                .unwrap()
                .info
                .grant,
            "g2"
        );
        assert!(pick_grant(vec![open("g1")], "Ann", Some("g9")).is_err());
    }

    #[test]
    fn another_session_s_grant_is_never_picked() {
        let held = || vec![open_of("g1", "Ann"), open_of("g2", "Rex")];
        assert_eq!(
            pick_grant(held(), "Rex", None).unwrap().info.grant,
            "g2",
            "Ann's grant does not count as open for Rex"
        );
        let named = pick_grant(held(), "Rex", Some("g1")).unwrap_err();
        assert_eq!(
            named.message(),
            "no vault grant g1 is open: call credential_grant, which answers the grant's id"
        );
        assert!(pick_grant(vec![open_of("g1", "Ann")], "Lead", None).is_err());
    }

    #[test]
    fn each_refusal_names_the_node() {
        let said = |code| refusal_text("laptop", Provider::OnePassword, code, "wrong password");
        assert_eq!(
            said(VaultRefusal::Denied),
            "the user refused the approval on laptop"
        );
        assert_eq!(
            said(VaultRefusal::Cancelled),
            "the approval on laptop was cancelled"
        );
        assert_eq!(
            said(VaultRefusal::TimedOut),
            "no answer on laptop within 120 s"
        );
        assert_eq!(
            said(VaultRefusal::SignInFailed),
            "laptop could not sign in to 1password: wrong password"
        );
    }
}
