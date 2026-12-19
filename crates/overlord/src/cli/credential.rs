//! `overlord credential grant|search|run`: the tools `credential_grant`, `search_credential` and `with_credentials`
//! (docs/specs/2026-12-06-privileged-access.md sections 2, 4 and 5). A grant is held by a node, which the user approves
//! with Touch ID; the central only asks it ([`crate::node::link::Links::vault_call`]) and runs a command with the values
//! filled ([`crate::vault::run`]). The callers: the user, and the Builder and Main sessions (D11).
//!
//! A grant belongs to the caller that asked for it, as the central authenticated it (the session, or `user`), never as
//! a tool argument names it: only that caller searches it, resolves through it or reuses it, and only for the items
//! it names.
//!
//! Every call leaves a `web_audit` row (`vault.grant`, `vault.search`, `vault.use`): the refs, the command, its
//! directory and how it ended, through the cleaner; never a value.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::clean::{Cleaner, output_transform};
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_db::Db;
use overlord_node_proto::vault::{
    APPROVAL_WITHIN_S, GRANT_DEFAULT_S, GRANT_REFS_MAX, GrantInfo, Provider, VaultAnswer,
    VaultCall, VaultRefusal, grant_items, items_cover, items_problem,
};
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::audit::{AuditEntry, audit};
use crate::caller::{Gate, profile_in, require_session};
use crate::node::link::{Links, LiveNode};
use crate::node::registry::{self, NodeState};
use crate::profile::Role;
use crate::store::stored::stored_text;
use crate::swarm::panes::session_home;
use crate::vault::CentralGrant;
use crate::vault::route::{NODE_PREFERENCE_SETTING, choose_node, preference_of};
use crate::vault::run::{Run, TIMEOUT_DEFAULT_S, TIMEOUT_MAX_S};
use crate::vault::template::{
    COMMAND_REFUSAL, Template, check_reason, command_names_ref, parse_duration, parse_entry,
    parse_provider, refs_of,
};

/// How long `credential grant` waits for the node: its 120 s for the user, then the sign-in.
pub const GRANT_WITHIN: Duration = Duration::from_secs(180);
/// How long a search or a resolve waits for the node.
pub const READ_WITHIN: Duration = Duration::from_secs(60);
/// What a grant's answer tells the agent to do next.
pub const HOW: &str = "search_credential(query) gives refs of the granted items such as op://Vault/Item/field or bw://<id>/<field>; with_credentials(command, env=[\"NAME=<ref>\"], file=…, stdin=…) runs a command with them filled. Another item needs a new credential_grant naming it.";

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("credential grant", Handler::async_fn(grant_verb))?;
    registry.set("credential search", Handler::async_fn(search_verb))?;
    registry.set("credential run", Handler::async_fn(run_verb))
}

const GATE: Gate = Gate {
    does: "uses the vault",
    instead: "a builder or the main session asks with credential_grant, search_credential and with_credentials",
};

/// The session that asks, or none for the user: refused for a session that is no builder and not the main session.
fn asker(k: &Keyed) -> Result<Option<String>, Error> {
    if k.caller.claimed_session().is_none() {
        return Ok(None);
    }
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    let role = Role::of(profile_in(&k.db(), &k.key, &session)?);
    // A custom role (`crate::roles`) uses the vault exactly when its row says so, whatever its placement's built-in.
    let custom = crate::roles::session_role(&k.db(), &k.key, &session)?;
    let allowed = custom
        .as_ref()
        .map_or(matches!(role, Role::Builder | Role::Main), |c| c.vault);
    if !allowed {
        let name = custom.as_ref().map_or(role.name(), |c| c.name.as_str());
        return Err(Error::refused(format!(
            "{session} is a {name} session, and only builders, the main session and the custom roles that use the vault use it"
        )));
    }
    Ok(Some(session))
}

/// The caller a grant belongs to: the asking session, or `user` from the user's shell.
fn caller(k: &Keyed) -> Result<String, Error> {
    Ok(asker(k)?.unwrap_or_else(|| USER_PRINCIPAL.to_owned()))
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
    }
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
    let session = caller(k)?;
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
        "node": found.as_ref().ok().map(|(_, g)| g.node_name.clone()),
        "items": found.as_ref().ok().and_then(|(v, _)| v["items"].as_array().map(Vec::len)),
    });
    audit_vault(
        &k,
        &links.vault.cleaner,
        now,
        "vault.search",
        found.as_ref().ok().map(|(_, g)| g.info.grant.clone()),
        found.as_ref().map(|_| ()),
        &detail,
    );
    Ok(Output::Json(found?.0))
}

async fn search(
    links: &Links,
    k: &Keyed,
    grant: Option<&str>,
    query: &str,
) -> Result<(Value, CentralGrant), Error> {
    let session = caller(k)?;
    let grant = pick_grant(links.vault_grants(), &session, grant)?;
    let call = VaultCall::Search {
        grant: grant.info.grant.clone(),
        query: query.to_owned(),
        session: Some(session),
    };
    match links.vault_call(&grant.node, call, READ_WITHIN).await? {
        VaultAnswer::Found { items } => {
            Ok((json!({ "grant": grant.info.grant, "items": items }), grant))
        }
        VaultAnswer::Refused { code, detail } => Err(Error::refused(links.vault.cleaner.clean(
            &refusal_text(&grant.node_name, grant.info.provider, code, &detail),
        ))),
        other => Err(unexpected(&grant.node_name, &other)),
    }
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
    let prepared = match asker(&k) {
        Ok(asked) => {
            let cwd = match run_dir(&ctx, asked.clone()) {
                Ok(RunDir::At(path)) => Ok(path),
                Ok(RunDir::SessionHome(session)) => {
                    session_home(rpc.as_ref(), &session, &env).await
                }
                Err(e) => Err(e),
            };
            cwd.and_then(|cwd| run_of(&ctx, cwd))
                .map(|run| (asked.unwrap_or_else(|| USER_PRINCIPAL.to_owned()), run))
        }
        Err(e) => Err(e),
    };
    let grant = ctx.args.str("grant").map(str::to_owned);
    drop(ctx);
    let ran = match prepared {
        Ok((session, run)) => {
            use_credentials(&links, run, &session, grant.as_deref(), &env, &mut detail).await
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

/// [`run_verb`]'s work once `run` is read: check, resolve on `session`'s grant's node, run with `env` (overlordd's)
/// less the vault's variables. `detail` gains the grant, node, refs and cwd.
async fn use_credentials(
    links: &Links,
    run: Run,
    session: &str,
    grant: Option<&str>,
    env: &overlord_core::Env,
    detail: &mut Value,
) -> Result<Value, Error> {
    let cleaner = &links.vault.cleaner;
    check_command(&run.command, cleaner)?;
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
