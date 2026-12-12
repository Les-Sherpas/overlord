//! overlord's CLI: merge slots, the main session's verbs and settings, and the verbs a session calls as its MCP
//! tools.
//!
//! Left out (removed with the coordinator and the role subjects): the coordinator's sub-lead bounds
//! (`coordinatorBounds`, `boundDispatch`, `boundHolder`, `ownTicket`, `boundRelaunch`, `COORDINATOR_SUBJECT_VERBS`,
//! `HOLDER_FLAG`, `COORDINATOR_NEVER`) and the subject verbs `set-state`, `waive`, `rewind`, `set-coordinator`, which
//! leave the tree.

use crate::guard::argv::{option_value, positionals};
use crate::guard::{RowRef, Rule};
use crate::json::js_integer;
use crate::main_only::MAIN_ONLY;

use super::context::{Check, Ctx, documentalist, hit};

/// What a session does to its own merge slot: anyone else's is the main session's to touch.
const OWN_VERBS: &[&str] = &["order", "attach", "update", "cancel"];
/// Who works on what: dispatching, staffing and reopening tickets is the main session's alone.
const MAIN_SWARM_VERBS: &[&str] = &["dispatch", "spawn", "retire", "create", "restart", "stop"];
/// Who holds a ticket is the main session's to change.
const MAIN_SUBJECT_VERBS: &[&str] = &["reassign"];
/// The `session` verbs that relaunch another session's agent: restarting it, switching its model. The main session's.
const RELAUNCH_VERBS: &[&str] = &["restart", "set-model"];

/// The merge slot `args` name by `--slot`, `--slug`, `--id`, `--repo` and `--pr`; a number that is no integer names
/// none.
fn row_ref_of(args: &[String]) -> RowRef {
    RowRef {
        slot: option_value(args, "--slot").and_then(|value| js_integer(&value)),
        slug: option_value(args, "--slug"),
        id: option_value(args, "--id"),
        repo: option_value(args, "--repo"),
        pr: option_value(args, "--pr").and_then(|value| js_integer(&value)),
        ..RowRef::default()
    }
}

/// Sessions keep their own merge slots: each orders, attaches, updates and cancels its own. Another session's slot and
/// the main session's settings stay the main session's; the verbs refuse these too, and the guard refuses them here.
/// Calling, extending and revoking are the verbs' to refuse, by who the caller is, not the guard's. A slot whose owner
/// cannot be read is left to the verb.
///
/// First, for every profile, the main session's included: a verb the session calls as one of its MCP tools
/// ([`Probe::overlord_tool`](crate::guard::Probe::overlord_tool)) is refused in the shell, so the tool is
/// the one path.
pub fn overlord(args: &[String], ctx: &Ctx<'_>) -> Check {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(None);
    }
    let mut words = vec!["overlord".to_owned()];
    words.extend(args.iter().cloned());
    let pos = verb_words(args);
    if ctx.probe.overlord_tool(ctx.who.standing(), &pos).is_some() {
        return Ok(Some(hit(Rule::OverlordTool, &words)));
    }
    if ctx.who.main() {
        return Ok(None);
    }
    let at = |n: usize| pos.get(n).map_or("", String::as_str);
    if documentalist(ctx.who) && at(0) == "merge" {
        return Ok(Some(hit(Rule::DocumentalistDelivery, &words)));
    }
    if at(0) == "config" && (at(1) == "set" || at(1) == "unset") {
        let id = option_value(args, "--id").unwrap_or_default();
        return Ok(MAIN_ONLY
            .iter()
            .any(|(prefix, _)| id.starts_with(prefix))
            .then(|| hit(Rule::OverlordSettings, &words)));
    }
    // The guard records an `--admin` merge or a push to a protected branch it let through by calling this itself, outside
    // any shell: a session that types it forges that record, so the verb is the main session's alone to type.
    if at(0) == "guard" && (at(1) == "admin-merge" || at(1) == "push-record") {
        return Ok(Some(hit(Rule::OverlordMainVerb, &words)));
    }
    if MAIN_SWARM_VERBS.contains(&at(0))
        || (at(0) == "subject" && MAIN_SUBJECT_VERBS.contains(&at(1)))
        || (at(0) == "session" && RELAUNCH_VERBS.contains(&at(1)))
        // Enrolling a client mints a token of the user's.
        || (at(0) == "client" && at(1) == "enroll")
    {
        return Ok(Some(hit(Rule::OverlordMainVerb, &words)));
    }
    if at(0) != "merge" {
        return Ok(None);
    }
    if !OWN_VERBS.contains(&at(1)) {
        return Ok(None);
    }
    let owner = ctx.probe.owner(&row_ref_of(args))?;
    if owner.is_some_and(|o| ctx.who.session.as_ref() != Some(&o)) {
        return Ok(Some(hit(Rule::OverlordMergeForeign, &words)));
    }
    Ok(None)
}

/// The words of `overlord <args…>` that name its verb and operands, its options and their values left out.
pub fn verb_words(args: &[String]) -> Vec<String> {
    positionals(args, OVERLORD_VALUES)
}

/// `overlord` options that take a value, so their value is never read as a verb.
const OVERLORD_VALUES: &[&str] = &[
    "--project",
    "--slot",
    "--slug",
    "--id",
    "--repo",
    "--pr",
    "--before",
    "--value",
];
